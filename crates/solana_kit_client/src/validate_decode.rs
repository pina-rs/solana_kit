//! Direct zero-copy decoders over `validate::Scanner` for core JSON-RPC types.
//!
//! Uses non-generic object iteration helpers (`begin_object`, `next_object_field`,
//! `next_known_field`) so LLVM emits one compact shared parser loop across every core RPC type.

use std::borrow::Cow;
use std::str::FromStr;

use serde_json::value::RawValue;
use solana_kit_core::{
    Address, Hash, Signature,
    accounts::{Account as OwnedAccount, MaybeAccount},
};

use super::{Key, ScanError, Scanner, parse_u64_digits};
use crate::{
    Error, Presence, RemoteError,
    methods::{
        BlockhashValue, Context, Contextual,
        accounts::{AccountConfig, AccountData, AccountEncoding, ParsedAccount, data},
    },
    serde_wire,
    subscriptions::SlotInfo,
};

#[inline(never)]
fn schema_error(error: ScanError) -> Error {
    Error::Schema(error.into_serde_error())
}

#[inline(never)]
fn syntax_schema(msg: &'static str) -> Error {
    schema_error(ScanError::Syntax(msg))
}

impl<'a, 'k> Scanner<'a, 'k> {
    #[inline(never)]
    pub(crate) fn read_i64_value(&mut self) -> Result<i64, ScanError> {
        let range = self.scan_value()?;
        let slice = &self.src[range];

        if let Some(digits) = slice.strip_prefix(b"-") {
            return parse_negative_i64(digits);
        }

        let mag = parse_u64_digits(slice)?;
        i64::try_from(mag).map_err(|_| ScanError::Syntax("i64 overflow"))
    }

    #[inline(never)]
    pub(crate) fn read_bool_value(&mut self) -> Result<bool, ScanError> {
        self.skip_ws();

        match self.peek() {
            Some(b't') => {
                self.expect_literal(b"true")?;
                Ok(true)
            }
            Some(b'f') => {
                self.expect_literal(b"false")?;
                Ok(false)
            }
            _ => Err(ScanError::Syntax("expected boolean")),
        }
    }

    #[inline(never)]
    pub(crate) fn try_read_null(&mut self) -> Result<bool, ScanError> {
        self.skip_ws();

        if self.peek() == Some(b'n') {
            self.expect_literal(b"null")?;

            return Ok(true);
        }

        Ok(false)
    }

    #[inline(never)]
    pub(crate) fn begin_object(&mut self) -> Result<(), ScanError> {
        self.skip_ws();

        if self.peek() != Some(b'{') {
            return Err(ScanError::Syntax("expected JSON object"));
        }

        self.pos += 1;
        Ok(())
    }

    /// Advances to the next `"key":` inside an open JSON object, or returns `Ok(None)` at `}`.
    #[inline(never)]
    pub(crate) fn next_object_field(
        &mut self,
        first: &mut bool,
    ) -> Result<Option<Key<'a>>, ScanError> {
        self.skip_ws();

        if *first {
            *first = false;

            if self.peek() == Some(b'}') {
                self.pos += 1;

                return Ok(None);
            }
        } else {
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    self.skip_ws();
                }
                Some(b'}') => {
                    self.pos += 1;

                    return Ok(None);
                }
                _ => return Err(ScanError::Syntax("expected ',' or '}'")),
            }
        }

        if self.peek() != Some(b'"') {
            return Err(ScanError::Syntax("expected object key"));
        }

        let key = self.scan_key()?;
        self.skip_ws();

        if self.peek() != Some(b':') {
            return Err(ScanError::Syntax("expected ':'"));
        }

        self.pos += 1;
        Ok(Some(key))
    }

    /// Advances to the next field matching `names`, skipping unknown fields automatically.
    #[inline(never)]
    fn next_known_field(
        &mut self,
        first: &mut bool,
        names: &[&[u8]],
    ) -> Result<Option<usize>, ScanError> {
        while let Some(key) = self.next_object_field(first)? {
            let found = names.iter().position(|&name| name == key.as_bytes());
            drop(key);

            if let Some(index) = found {
                return Ok(Some(index));
            }

            self.scan_value()?;
        }

        Ok(None)
    }
}

fn parse_negative_i64(digits: &[u8]) -> Result<i64, ScanError> {
    let mag = parse_u64_digits(digits)?;

    if mag == (i64::MAX as u64) + 1 {
        return Ok(i64::MIN);
    }

    if mag <= i64::MAX as u64 {
        return Ok(-(mag as i64));
    }

    Err(ScanError::Syntax("i64 overflow"))
}

/// Decodes a JSON-RPC 2.0 `error` object directly via `Scanner`.
#[inline(never)]
pub(crate) fn decode_remote_error(raw: &str) -> Result<RemoteError, Error> {
    let (code, message, data_raw) =
        decode_remote_error_scan(raw).map_err(ScanError::into_client_error)?;

    let data = match data_raw {
        None => Presence::Missing,
        Some(slice) => {
            let boxed = RawValue::from_string(slice.to_owned()).map_err(Error::Json)?;
            Presence::Present(boxed)
        }
    };

    Ok(RemoteError {
        code,
        message,
        data,
    })
}

fn decode_remote_error_scan(raw: &str) -> Result<(i64, String, Option<&str>), ScanError> {
    const FIELDS: &[&[u8]] = &[b"code", b"message", b"data"];
    let mut scanner = Scanner::new(raw.as_bytes(), usize::MAX, None);
    let mut code: Option<i64> = None;
    let mut message: Option<String> = None;
    let mut data_raw: Option<&str> = None;

    scanner.begin_object()?;
    let mut first = true;

    while let Some(idx) = scanner.next_known_field(&mut first, FIELDS)? {
        match idx {
            0 => code = Some(scanner.read_i64_value()?),
            1 => message = Some(scanner.read_str_value()?.into_owned()),
            _ => {
                let range = scanner.scan_value()?;
                data_raw = Some(&raw[range]);
            }
        }
    }

    scanner.finish()?;

    Ok((
        code.ok_or(ScanError::Syntax("missing field `code`"))?,
        message.ok_or(ScanError::Syntax("missing field `message`"))?,
        data_raw,
    ))
}

#[inline(never)]
fn decode_context(scanner: &mut Scanner<'_, '_>) -> Result<Context, ScanError> {
    const FIELDS: &[&[u8]] = &[b"slot", b"apiVersion"];
    let mut slot: Option<u64> = None;
    let mut api_version = Presence::Missing;

    scanner.begin_object()?;
    let mut first = true;

    while let Some(idx) = scanner.next_known_field(&mut first, FIELDS)? {
        if idx == 0 {
            slot = Some(scanner.read_u64_value()?);
        } else {
            api_version = Presence::Present(scanner.read_str_value()?.into_owned());
        }
    }

    Ok(Context {
        slot: slot.ok_or(ScanError::Syntax("missing field `slot`"))?,
        api_version,
    })
}

/// Extracts `(Context, raw_value_slice)` from any `{"context": ..., "value": ...}` envelope
/// with zero generic monomorphization.
#[inline(never)]
fn split_contextual(raw: &str) -> Result<(Context, &str), Error> {
    split_contextual_scan(raw).map_err(schema_error)
}

fn split_contextual_scan(raw: &str) -> Result<(Context, &str), ScanError> {
    const FIELDS: &[&[u8]] = &[b"context", b"value"];
    let mut scanner = Scanner::new(raw.as_bytes(), usize::MAX, None);
    let mut context: Option<Context> = None;
    let mut value: Option<&str> = None;

    scanner.begin_object()?;
    let mut first = true;

    while let Some(idx) = scanner.next_known_field(&mut first, FIELDS)? {
        if idx == 0 {
            context = Some(decode_context(&mut scanner)?);
        } else {
            let range = scanner.scan_value()?;
            value = Some(&raw[range]);
        }
    }

    scanner.finish()?;

    Ok((
        context.ok_or(ScanError::Syntax("missing field `context`"))?,
        value.ok_or(ScanError::Syntax("missing field `value`"))?,
    ))
}

/// Decodes `getBalance` (`Contextual<u64>`) without `serde_json::de`.
#[inline(never)]
pub(crate) fn decode_balance(raw: &str) -> Result<Contextual<u64>, Error> {
    let (context, value_raw) = split_contextual(raw)?;
    let value = decode_u64(value_raw)?;
    Ok(Contextual { context, value })
}

/// Decodes `getLatestBlockhash` (`Contextual<BlockhashValue>`) without `serde_json::de`.
#[inline(never)]
pub(crate) fn decode_blockhash(raw: &str) -> Result<Contextual<BlockhashValue>, Error> {
    let (context, value_raw) = split_contextual(raw)?;
    let value = decode_blockhash_value(value_raw).map_err(schema_error)?;
    Ok(Contextual { context, value })
}

fn decode_blockhash_value(raw: &str) -> Result<BlockhashValue, ScanError> {
    const FIELDS: &[&[u8]] = &[b"blockhash", b"lastValidBlockHeight"];
    let mut scanner = Scanner::new(raw.as_bytes(), usize::MAX, None);
    let mut blockhash: Option<Hash> = None;
    let mut last_valid_block_height: Option<u64> = None;

    scanner.begin_object()?;
    let mut first = true;

    while let Some(idx) = scanner.next_known_field(&mut first, FIELDS)? {
        if idx == 0 {
            let text = scanner.read_str_value()?;
            let hash = Hash::from_str(&text).map_err(|_| ScanError::Syntax("invalid blockhash"))?;
            blockhash = Some(hash);
        } else {
            last_valid_block_height = Some(scanner.read_u64_value()?);
        }
    }

    scanner.finish()?;

    Ok(BlockhashValue {
        blockhash: blockhash.ok_or(ScanError::Syntax("missing field `blockhash`"))?,
        last_valid_block_height: last_valid_block_height
            .ok_or(ScanError::Syntax("missing field `lastValidBlockHeight`"))?,
    })
}

#[inline(never)]
fn read_str_pair<'a>(
    scanner: &mut Scanner<'a, '_>,
) -> Result<(Cow<'a, str>, Cow<'a, str>), ScanError> {
    scanner.skip_ws();

    if scanner.peek() != Some(b'[') {
        return Err(ScanError::Syntax("expected 2-element string array"));
    }

    scanner.pos += 1;
    let first = scanner.read_str_value()?;
    scanner.skip_ws();

    if scanner.peek() != Some(b',') {
        return Err(ScanError::Syntax("expected ',' in string pair"));
    }

    scanner.pos += 1;
    let second = scanner.read_str_value()?;
    scanner.skip_ws();

    if scanner.peek() != Some(b']') {
        return Err(ScanError::Syntax("expected ']' after string pair"));
    }

    scanner.pos += 1;
    Ok((first, second))
}

struct BorrowedAccount<'a> {
    executable: bool,
    lamports: u64,
    owner: Address,
    rent_epoch: Presence<u64>,
    space: u64,
    data_raw: &'a str,
}

#[derive(Default)]
struct BorrowedAccountBuilder<'a> {
    executable: Option<bool>,
    lamports: Option<u64>,
    owner: Option<Address>,
    rent_epoch: Option<u64>,
    space: Option<u64>,
    data_raw: Option<&'a str>,
}

impl<'a> BorrowedAccountBuilder<'a> {
    fn read_field(
        &mut self,
        idx: usize,
        raw: &'a str,
        scanner: &mut Scanner<'_, '_>,
    ) -> Result<(), ScanError> {
        match idx {
            0 => self.executable = Some(scanner.read_bool_value()?),
            1 => self.lamports = Some(scanner.read_u64_value()?),
            2 => {
                let text = scanner.read_str_value()?;
                self.owner =
                    Some(Address::from_str(&text).map_err(|_| ScanError::Syntax("invalid owner"))?);
            }
            3 => self.rent_epoch = Some(scanner.read_u64_value()?),
            4 => self.space = Some(scanner.read_u64_value()?),
            _ => {
                let range = scanner.scan_value()?;
                self.data_raw = Some(&raw[range]);
            }
        }

        Ok(())
    }

    fn finish(self) -> Result<BorrowedAccount<'a>, ScanError> {
        let rent_epoch = match self.rent_epoch {
            Some(epoch) => Presence::Present(epoch),
            None => Presence::Missing,
        };

        Ok(BorrowedAccount {
            executable: self
                .executable
                .ok_or(ScanError::Syntax("missing field `executable`"))?,
            lamports: self
                .lamports
                .ok_or(ScanError::Syntax("missing field `lamports`"))?,
            owner: self
                .owner
                .ok_or(ScanError::Syntax("missing field `owner`"))?,
            rent_epoch,
            space: self
                .space
                .ok_or(ScanError::Syntax("missing field `space`"))?,
            data_raw: self
                .data_raw
                .ok_or(ScanError::Syntax("missing field `data`"))?,
        })
    }
}

#[inline(never)]
fn decode_borrowed_account(raw: &str) -> Result<Option<BorrowedAccount<'_>>, Error> {
    decode_borrowed_account_scan(raw).map_err(schema_error)
}

fn decode_borrowed_account_scan(raw: &str) -> Result<Option<BorrowedAccount<'_>>, ScanError> {
    const FIELDS: &[&[u8]] = &[
        b"executable",
        b"lamports",
        b"owner",
        b"rentEpoch",
        b"space",
        b"data",
    ];
    let mut scanner = Scanner::new(raw.as_bytes(), usize::MAX, None);

    if scanner.try_read_null()? {
        scanner.finish()?;

        return Ok(None);
    }

    let mut builder = BorrowedAccountBuilder::default();
    scanner.begin_object()?;
    let mut first = true;

    while let Some(idx) = scanner.next_known_field(&mut first, FIELDS)? {
        builder.read_field(idx, raw, &mut scanner)?;
    }

    scanner.finish()?;
    builder.finish().map(Some)
}

/// Decodes strict base64 `getAccountInfo` (`Contextual<MaybeAccount<Vec<u8>>>`) without
/// `serde_json::de`.
#[inline(never)]
pub(crate) fn decode_base64_account(
    address: Address,
    raw: &str,
) -> Result<Contextual<MaybeAccount<Vec<u8>>>, Error> {
    let (context, value_raw) = split_contextual(raw)?;

    let value = match decode_borrowed_account(value_raw)? {
        None => MaybeAccount::Missing(address),
        Some(acc) => {
            let Presence::Present(rent_epoch) = acc.rent_epoch else {
                return Err(syntax_schema("missing field `rentEpoch`"));
            };
            let (encoded, tag) = decode_pair(acc.data_raw).map_err(schema_error)?;

            if tag != "base64" {
                return Err(syntax_schema("expected `base64` account encoding"));
            }

            let data = serde_wire::decode_base64(&encoded)?;

            if u64::try_from(data.len()).ok() != Some(acc.space) {
                return Err(Error::AccountData);
            }

            MaybeAccount::Present(OwnedAccount {
                address,
                owner: acc.owner,
                lamports: acc.lamports,
                executable: acc.executable,
                space: acc.space,
                rent_epoch: Some(rent_epoch),
                data,
            })
        }
    };

    Ok(Contextual { context, value })
}

#[inline(never)]
fn decode_pair(raw: &str) -> Result<(Cow<'_, str>, Cow<'_, str>), ScanError> {
    let mut scanner = Scanner::new(raw.as_bytes(), usize::MAX, None);
    let pair = read_str_pair(&mut scanner)?;
    scanner.finish()?;
    Ok(pair)
}

/// Decodes `AccountInfoWithConfig` directly without `serde_json::de` or `Box<RawValue>` copies.
#[inline(never)]
pub(crate) fn decode_account_with_config(
    address: Address,
    config: AccountConfig,
    raw: &str,
) -> Result<Contextual<MaybeAccount<AccountData>>, Error> {
    let (context, value_raw) = split_contextual(raw)?;

    let value = match decode_borrowed_account(value_raw)? {
        None => MaybeAccount::Missing(address),
        Some(acc) => {
            let Presence::Present(rent_epoch) = acc.rent_epoch else {
                return Err(Error::AccountData);
            };
            let decoded = data::decode_raw_data(acc.data_raw, config, Some(acc.space))?;

            MaybeAccount::Present(OwnedAccount {
                address,
                owner: acc.owner,
                lamports: acc.lamports,
                executable: acc.executable,
                space: acc.space,
                rent_epoch: Some(rent_epoch),
                data: decoded,
            })
        }
    };

    Ok(Contextual { context, value })
}

struct ScannedParsedAccount<'a> {
    program: Option<String>,
    parsed_slice: &'a str,
    space: Option<Option<u64>>,
}

/// Decodes `ParsedAccount` (`{"program": ..., "parsed": ..., "space": ...}`) via `Scanner`.
#[inline(never)]
pub(crate) fn decode_parsed_account(
    raw: &str,
    expected_space: Option<u64>,
) -> Result<ParsedAccount, Error> {
    let scanned =
        decode_parsed_account_scan(raw, expected_space.is_none()).map_err(schema_error)?;
    let parsed = RawValue::from_string(scanned.parsed_slice.to_owned()).map_err(Error::Schema)?;

    if let Some(expected) = expected_space {
        let program = scanned
            .program
            .ok_or_else(|| syntax_schema("missing field `program`"))?;
        let Some(Some(actual_space)) = scanned.space else {
            return Err(syntax_schema("missing field `space`"));
        };

        if actual_space != expected {
            return Err(Error::AccountData);
        }

        return Ok(ParsedAccount {
            program,
            parsed,
            space: Some(actual_space),
        });
    }

    Ok(ParsedAccount {
        program: scanned.program.unwrap_or_default(),
        parsed,
        space: scanned.space.flatten(),
    })
}

fn read_nullable_program(
    scanner: &mut Scanner<'_, '_>,
    allow_null: bool,
) -> Result<String, ScanError> {
    if allow_null && scanner.try_read_null()? {
        return Ok(String::new());
    }

    Ok(scanner.read_str_value()?.into_owned())
}

fn read_nullable_space(
    scanner: &mut Scanner<'_, '_>,
    allow_null: bool,
) -> Result<Option<u64>, ScanError> {
    if allow_null && scanner.try_read_null()? {
        return Ok(None);
    }

    scanner.read_u64_value().map(Some)
}

fn decode_parsed_account_scan(
    raw: &str,
    allow_null: bool,
) -> Result<ScannedParsedAccount<'_>, ScanError> {
    const FIELDS: &[&[u8]] = &[b"program", b"parsed", b"space"];
    let mut scanner = Scanner::new(raw.as_bytes(), usize::MAX, None);
    let mut program: Option<String> = None;
    let mut parsed_raw: Option<&str> = None;
    let mut space: Option<Option<u64>> = None;

    scanner.begin_object()?;
    let mut first = true;

    while let Some(idx) = scanner.next_known_field(&mut first, FIELDS)? {
        match idx {
            0 => program = Some(read_nullable_program(&mut scanner, allow_null)?),
            1 => {
                let range = scanner.scan_value()?;
                parsed_raw = Some(&raw[range]);
            }
            _ => space = Some(read_nullable_space(&mut scanner, allow_null)?),
        }
    }

    scanner.finish()?;
    let parsed_slice = parsed_raw.ok_or(ScanError::Syntax("missing field `parsed`"))?;

    Ok(ScannedParsedAccount {
        program,
        parsed_slice,
        space,
    })
}

/// Decodes a standalone JSON string value via `Scanner`.
#[inline(never)]
pub(crate) fn decode_json_str(raw: &str) -> Result<Cow<'_, str>, Error> {
    decode_json_str_scan(raw).map_err(schema_error)
}

fn decode_json_str_scan(raw: &str) -> Result<Cow<'_, str>, ScanError> {
    let mut scanner = Scanner::new(raw.as_bytes(), usize::MAX, None);
    let text = scanner.read_str_value()?;
    scanner.finish()?;
    Ok(text)
}

/// Decodes a tagged `[text, encoding]` account data pair via `Scanner`.
#[inline(never)]
pub(crate) fn decode_tagged_account_data(
    raw: &str,
) -> Result<(Cow<'_, str>, AccountEncoding), Error> {
    let (text, tag) = decode_pair(raw).map_err(schema_error)?;

    let encoding = match tag.as_ref() {
        "binary" => AccountEncoding::Binary,
        "base58" => AccountEncoding::Base58,
        "base64" => AccountEncoding::Base64,
        "jsonParsed" => AccountEncoding::JsonParsed,
        "base64+zstd" => AccountEncoding::Base64Zstd,
        _ => return Err(syntax_schema("unknown account data encoding")),
    };

    Ok((text, encoding))
}

/// Decodes a standalone JSON `u64` integer without `serde_json::de`.
#[inline(never)]
pub(crate) fn decode_u64(raw: &str) -> Result<u64, Error> {
    let mut scanner = Scanner::new(raw.as_bytes(), usize::MAX, None);
    let value = scanner
        .read_u64_value()
        .and_then(|v| {
            scanner.finish()?;
            Ok(v)
        })
        .map_err(schema_error)?;
    Ok(value)
}

/// Decodes a standalone JSON `bool` without `serde_json::de`.
#[inline(never)]
pub(crate) fn decode_bool(raw: &str) -> Result<bool, Error> {
    let mut scanner = Scanner::new(raw.as_bytes(), usize::MAX, None);
    let value = scanner
        .read_bool_value()
        .and_then(|v| {
            scanner.finish()?;
            Ok(v)
        })
        .map_err(schema_error)?;
    Ok(value)
}

/// Decodes a standalone JSON base58 [`Signature`] without `serde_json::de`.
#[inline(never)]
pub(crate) fn decode_signature(raw: &str) -> Result<Signature, Error> {
    let text = decode_json_str(raw)?;
    Signature::from_str(&text).map_err(|_| syntax_schema("invalid signature"))
}

/// Decodes a `slotNotification` payload (`SlotInfo`) without `serde_json::de`.
#[inline(never)]
pub(crate) fn decode_slot_info(raw: &str) -> Result<SlotInfo, Error> {
    decode_slot_info_scan(raw).map_err(schema_error)
}

fn decode_slot_info_scan(raw: &str) -> Result<SlotInfo, ScanError> {
    const FIELDS: &[&[u8]] = &[b"slot", b"parent", b"root"];
    let mut scanner = Scanner::new(raw.as_bytes(), usize::MAX, None);
    let mut slot: Option<u64> = None;
    let mut parent: Option<u64> = None;
    let mut root: Option<u64> = None;

    scanner.begin_object()?;
    let mut first = true;

    while let Some(idx) = scanner.next_known_field(&mut first, FIELDS)? {
        let value = scanner.read_u64_value()?;

        match idx {
            0 => slot = Some(value),
            1 => parent = Some(value),
            _ => root = Some(value),
        }
    }

    scanner.finish()?;

    Ok(SlotInfo {
        slot: slot.ok_or(ScanError::Syntax("missing field `slot`"))?,
        parent: parent.ok_or(ScanError::Syntax("missing field `parent`"))?,
        root: root.ok_or(ScanError::Syntax("missing field `root`"))?,
    })
}
