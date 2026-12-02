//! Single-pass RFC 8259 JSON validation and zero-copy envelope slicing without numeric coercion.

use serde::de;
use serde_json::value::RawValue;
use std::borrow::Cow;
use std::ops::Range;

use crate::Error;

#[path = "validate_decode.rs"]
pub(crate) mod decode;
mod envelope;
mod key_index;

pub(crate) use envelope::{WsFrame, parse_response_envelope, parse_ws_frame};
use key_index::ObjectKeyIndex;

// Match serde_json's container limit even though we scan iteratively/recursively without serde.
const MAX_CONTAINERS: usize = 127;
const MAX_DECIMAL_DIGIT: u8 = 9;
const INVALID_U64_MESSAGE_OVERHEAD: usize = 32;

enum Key<'a> {
    Borrowed(&'a [u8]),
    Owned(String),
}

impl Key<'_> {
    fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Borrowed(bytes) => bytes,
            Self::Owned(text) => text.as_bytes(),
        }
    }
}

pub(crate) enum ScanError {
    DepthLimit,
    DuplicateKey,
    Syntax(&'static str),
    InvalidValue(String),
}

impl ScanError {
    #[inline(never)]
    fn into_serde_error(self) -> serde_json::Error {
        match self {
            Self::DepthLimit => {
                <serde_json::Error as de::Error>::custom("JSON nesting depth exceeded")
            }
            Self::DuplicateKey => {
                <serde_json::Error as de::Error>::custom("duplicate JSON object key")
            }
            Self::Syntax(message) => <serde_json::Error as de::Error>::custom(message),
            Self::InvalidValue(message) => <serde_json::Error as de::Error>::custom(message),
        }
    }

    #[inline(never)]
    pub(crate) fn into_client_error(self) -> Error {
        match self {
            Self::DepthLimit => Error::DepthLimit,
            other => Error::Json(other.into_serde_error()),
        }
    }
}

struct Scanner<'a, 'k> {
    src: &'a [u8],
    pos: usize,
    depth: usize,
    max_depth: usize,
    keys: Option<&'k mut Vec<Key<'a>>>,
}

impl<'a, 'k> Scanner<'a, 'k> {
    fn new(src: &'a [u8], max_depth: usize, keys: Option<&'k mut Vec<Key<'a>>>) -> Self {
        Self {
            src,
            pos: 0,
            depth: 0,
            max_depth,
            keys,
        }
    }

    #[inline]
    fn skip_ws(&mut self) {
        while self
            .src
            .get(self.pos)
            .is_some_and(|&byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
        {
            self.pos += 1;
        }
    }

    #[inline]
    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    #[inline(never)]
    fn scan_value(&mut self) -> Result<Range<usize>, ScanError> {
        self.skip_ws();
        let start = self.pos;
        let byte = self.peek().ok_or(ScanError::Syntax("unexpected EOF"))?;

        match byte {
            b'{' => self.scan_object()?,
            b'[' => self.scan_array()?,
            b'"' => self.skip_string()?,
            b'-' | b'0'..=b'9' => self.skip_number()?,
            b't' => self.expect_literal(b"true")?,
            b'f' => self.expect_literal(b"false")?,
            b'n' => self.expect_literal(b"null")?,
            _ => return Err(ScanError::Syntax("invalid JSON value")),
        }

        Ok(start..self.pos)
    }

    fn enter_container(&mut self) -> Result<(), ScanError> {
        self.depth += 1;

        if self.depth > self.max_depth {
            return Err(ScanError::DepthLimit);
        }

        if self.depth > MAX_CONTAINERS {
            return Err(ScanError::Syntax("JSON recursion limit exceeded"));
        }

        Ok(())
    }

    fn scan_array(&mut self) -> Result<(), ScanError> {
        self.enter_container()?;
        self.pos += 1;
        self.skip_ws();

        if self.peek() == Some(b']') {
            self.pos += 1;
            self.depth -= 1;

            return Ok(());
        }

        loop {
            self.scan_value()?;
            self.skip_ws();

            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    self.depth -= 1;

                    return Ok(());
                }
                _ => return Err(ScanError::Syntax("expected ',' or ']'")),
            }
        }
    }

    fn scan_object(&mut self) -> Result<(), ScanError> {
        self.enter_container()?;
        self.pos += 1;
        self.skip_ws();

        if self.peek() == Some(b'}') {
            self.pos += 1;
            self.depth -= 1;

            return Ok(());
        }

        let keys_base = self.keys.as_deref().map_or(0, Vec::len);
        let result = self.scan_object_members(keys_base);

        if let Some(keys) = self.keys.as_deref_mut() {
            keys.truncate(keys_base);
        }

        self.depth -= 1;
        result
    }

    fn scan_object_key(
        &mut self,
        keys_base: usize,
        index: &mut ObjectKeyIndex,
    ) -> Result<(), ScanError> {
        if self.peek() != Some(b'"') {
            return Err(ScanError::Syntax("expected object key string"));
        }

        if self.keys.is_none() {
            return self.skip_string();
        }

        let key = self.scan_key()?;

        let Some(keys) = self.keys.as_deref_mut() else {
            return Ok(());
        };

        if index.check_and_record(&keys[keys_base..], key.as_bytes()) {
            return Err(ScanError::DuplicateKey);
        }

        keys.push(key);
        Ok(())
    }

    fn scan_object_members(&mut self, keys_base: usize) -> Result<(), ScanError> {
        let mut index = ObjectKeyIndex::new();

        loop {
            self.skip_ws();
            self.scan_object_key(keys_base, &mut index)?;
            self.skip_ws();

            if self.peek() != Some(b':') {
                return Err(ScanError::Syntax("expected ':' after key"));
            }

            self.pos += 1;
            self.scan_value()?;
            self.skip_ws();

            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;

                    return Ok(());
                }
                _ => return Err(ScanError::Syntax("expected ',' or '}'")),
            }
        }
    }

    /// Borrows unescaped keys directly from `self.src` and only allocates on `\`.
    #[inline(never)]
    fn scan_key(&mut self) -> Result<Key<'a>, ScanError> {
        self.pos += 1;
        let content_start = self.pos;

        while let Some(&byte) = self.src.get(self.pos) {
            if byte == b'"' {
                let slice = &self.src[content_start..self.pos];
                self.pos += 1;

                return Ok(Key::Borrowed(slice));
            }

            if byte == b'\\' {
                let mut unescaped =
                    String::from_utf8_lossy(&self.src[content_start..self.pos]).into_owned();
                self.unescape_rest(&mut unescaped)?;

                return Ok(Key::Owned(unescaped));
            }

            if byte < 0x20 {
                return Err(ScanError::Syntax("unescaped control character in string"));
            }

            self.pos += 1;
        }

        Err(ScanError::Syntax("unterminated string"))
    }

    /// Appends the remainder of a JSON string once the first escape sequence is encountered.
    fn unescape_rest(&mut self, out: &mut String) -> Result<(), ScanError> {
        while let Some(&byte) = self.src.get(self.pos) {
            if byte == b'"' {
                self.pos += 1;

                return Ok(());
            }

            if byte == b'\\' {
                let decoded = self.parse_escape()?;
                out.push(decoded);

                continue;
            }

            if byte < 0x20 {
                return Err(ScanError::Syntax("unescaped control character in string"));
            }

            self.append_plain_str_run(out)?;
        }

        Err(ScanError::Syntax("unterminated string"))
    }

    fn append_plain_str_run(&mut self, out: &mut String) -> Result<(), ScanError> {
        let start = self.pos;
        self.pos += 1;

        while self
            .src
            .get(self.pos)
            .is_some_and(|&next| next != b'"' && next != b'\\' && next >= 0x20)
        {
            self.pos += 1;
        }

        let chunk = core::str::from_utf8(&self.src[start..self.pos])
            .map_err(|_| ScanError::Syntax("invalid UTF-8"))?;
        out.push_str(chunk);
        Ok(())
    }

    /// Validates a JSON string token and its escape sequences without allocating.
    fn skip_string(&mut self) -> Result<(), ScanError> {
        self.pos += 1;

        while let Some(&byte) = self.src.get(self.pos) {
            if byte == b'"' {
                self.pos += 1;

                return Ok(());
            }

            if byte == b'\\' {
                self.parse_escape()?;

                continue;
            }

            if byte < 0x20 {
                return Err(ScanError::Syntax("unescaped control character in string"));
            }

            self.pos += 1;
        }

        Err(ScanError::Syntax("unterminated string"))
    }

    fn parse_escape(&mut self) -> Result<char, ScanError> {
        self.pos += 1;
        let esc = self
            .peek()
            .ok_or(ScanError::Syntax("unexpected EOF in escape"))?;
        self.pos += 1;

        match esc {
            b'"' => Ok('"'),
            b'\\' => Ok('\\'),
            b'/' => Ok('/'),
            b'b' => Ok('\u{0008}'),
            b'f' => Ok('\u{000c}'),
            b'n' => Ok('\n'),
            b'r' => Ok('\r'),
            b't' => Ok('\t'),
            b'u' => self.parse_unicode_escape(),
            _ => Err(ScanError::Syntax("invalid escape sequence")),
        }
    }

    /// Decodes a `\uXXXX` escape and combines UTF-16 surrogate pairs per RFC 8259.
    fn parse_unicode_escape(&mut self) -> Result<char, ScanError> {
        let code = self.parse_hex4()?;

        if (0xD800..=0xDBFF).contains(&code) {
            if self.src.get(self.pos..self.pos + 2) != Some(b"\\u") {
                return Err(ScanError::Syntax("unpaired high surrogate"));
            }

            self.pos += 2;
            let low = self.parse_hex4()?;

            if !(0xDC00..=0xDFFF).contains(&low) {
                return Err(ScanError::Syntax("invalid low surrogate"));
            }

            let combined =
                0x1_0000 + ((u32::from(code) - 0xD800) << 10) + (u32::from(low) - 0xDC00);

            return char::from_u32(combined)
                .ok_or(ScanError::Syntax("invalid unicode scalar value"));
        }

        if (0xDC00..=0xDFFF).contains(&code) {
            return Err(ScanError::Syntax("lone low surrogate"));
        }

        char::from_u32(u32::from(code)).ok_or(ScanError::Syntax("invalid unicode scalar"))
    }

    fn parse_hex4(&mut self) -> Result<u16, ScanError> {
        let bytes = self
            .src
            .get(self.pos..self.pos + 4)
            .ok_or(ScanError::Syntax("truncated unicode escape"))?;
        let mut value = 0u16;

        for &byte in bytes {
            let digit = match byte {
                b'0'..=b'9' => u16::from(byte - b'0'),
                b'a'..=b'f' => u16::from(byte - b'a' + 10),
                b'A'..=b'F' => u16::from(byte - b'A' + 10),
                _ => return Err(ScanError::Syntax("invalid hex digit in escape")),
            };

            value = (value << 4) | digit;
        }

        self.pos += 4;
        Ok(value)
    }

    fn skip_digits(&mut self) {
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.pos += 1;
        }
    }

    fn skip_integer_part(&mut self) -> Result<(), ScanError> {
        if self.peek() == Some(b'0') {
            self.pos += 1;

            if self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                return Err(ScanError::Syntax("leading zero in number"));
            }

            return Ok(());
        }

        if matches!(self.peek(), Some(b'1'..=b'9')) {
            self.pos += 1;
            self.skip_digits();

            return Ok(());
        }

        Err(ScanError::Syntax("invalid number"))
    }

    fn skip_fraction_part(&mut self) -> Result<(), ScanError> {
        if self.peek() != Some(b'.') {
            return Ok(());
        }

        self.pos += 1;

        if !self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            return Err(ScanError::Syntax("missing fraction digits"));
        }

        self.skip_digits();
        Ok(())
    }

    fn skip_exponent_part(&mut self) -> Result<(), ScanError> {
        if !matches!(self.peek(), Some(b'e' | b'E')) {
            return Ok(());
        }

        self.pos += 1;

        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.pos += 1;
        }

        if !self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            return Err(ScanError::Syntax("missing exponent digits"));
        }

        self.skip_digits();
        Ok(())
    }

    fn skip_number(&mut self) -> Result<(), ScanError> {
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }

        self.skip_integer_part()?;
        self.skip_fraction_part()?;
        self.skip_exponent_part()
    }

    fn expect_literal(&mut self, literal: &[u8]) -> Result<(), ScanError> {
        if self.src.get(self.pos..self.pos + literal.len()) == Some(literal) {
            self.pos += literal.len();

            Ok(())
        } else {
            Err(ScanError::Syntax("invalid JSON literal"))
        }
    }

    #[inline(never)]
    fn read_str_value(&mut self) -> Result<Cow<'a, str>, ScanError> {
        self.skip_ws();

        if self.peek() != Some(b'"') {
            return Err(ScanError::Syntax("expected JSON string"));
        }

        match self.scan_key()? {
            Key::Borrowed(bytes) => {
                let text =
                    core::str::from_utf8(bytes).map_err(|_| ScanError::Syntax("invalid UTF-8"))?;
                Ok(Cow::Borrowed(text))
            }
            Key::Owned(owned) => Ok(Cow::Owned(owned)),
        }
    }

    #[inline(never)]
    fn read_u64_value(&mut self) -> Result<u64, ScanError> {
        let range = self.scan_value()?;
        parse_u64_digits(&self.src[range])
    }

    #[inline(never)]
    fn finish(&mut self) -> Result<(), ScanError> {
        self.skip_ws();

        if self.pos != self.src.len() {
            return Err(ScanError::Syntax("trailing characters"));
        }

        Ok(())
    }
}

#[inline(never)]
pub(crate) fn parse_u64_digits(slice: &[u8]) -> Result<u64, ScanError> {
    if slice.is_empty() {
        return Err(ScanError::Syntax("expected unsigned integer"));
    }

    let mut accumulator = 0u64;

    for &byte in slice {
        let digit = byte.wrapping_sub(b'0');

        if digit > MAX_DECIMAL_DIGIT {
            return Err(invalid_u64_error(slice));
        }

        accumulator = accumulator
            .checked_mul(10)
            .and_then(|value| value.checked_add(u64::from(digit)))
            .ok_or(ScanError::Syntax("u64 overflow"))?;
    }

    Ok(accumulator)
}

#[inline(never)]
fn invalid_u64_error(slice: &[u8]) -> ScanError {
    let found = core::str::from_utf8(slice).unwrap_or("<non-utf8>");
    let mut message = String::with_capacity(found.len() + INVALID_U64_MESSAGE_OVERHEAD);
    message.push_str("invalid type: ");
    message.push_str(found);
    message.push_str(", expected u64");
    ScanError::InvalidValue(message)
}

fn fallback_unique_error(text: &str, error: ScanError) -> serde_json::Error {
    match RawValue::from_string(text.to_owned()) {
        Err(serde_err) => serde_err,
        Ok(_) => error.into_serde_error(),
    }
}

/// Validates complete RFC 8259 JSON syntax and rejects duplicate object keys in one pass.
pub(crate) fn unique(body: &[u8]) -> Result<(), serde_json::Error> {
    let Ok(text) = core::str::from_utf8(body) else {
        return serde_json::from_slice::<Box<RawValue>>(body).map(|_| ());
    };

    let mut keys = Vec::new();
    let mut scanner = Scanner::new(body, usize::MAX, Some(&mut keys));
    let result = scanner.scan_value().and_then(|_| scanner.finish());

    match result {
        Ok(()) => Ok(()),
        Err(ScanError::DuplicateKey) => Err(ScanError::DuplicateKey.into_serde_error()),
        Err(error) => Err(fallback_unique_error(text, error)),
    }
}

/// Validates RFC 8259 JSON syntax without converting numeric tokens or allocating strings.
pub(crate) fn syntax(raw: &RawValue) -> Result<(), serde_json::Error> {
    let mut scanner = Scanner::new(raw.get().as_bytes(), usize::MAX, None);
    scanner.scan_value().map_err(ScanError::into_serde_error)?;
    scanner.finish().map_err(ScanError::into_serde_error)
}
