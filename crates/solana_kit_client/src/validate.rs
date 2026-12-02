//! Single-pass RFC 8259 JSON validation and zero-copy envelope slicing without numeric coercion.

use serde::de;
use serde_json::value::RawValue;
use std::borrow::Cow;
use std::ops::Range;

use crate::{Error, Limits};

#[path = "validate_decode.rs"]
pub(crate) mod decode;

// Match serde_json's container limit even though we scan iteratively/recursively without serde.
const MAX_CONTAINERS: usize = 127;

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
    Syntax(&'static str),
}

impl ScanError {
    #[inline(never)]
    fn into_serde_error(self) -> serde_json::Error {
        let message = match self {
            Self::DepthLimit => "JSON nesting depth exceeded",
            Self::Syntax(msg) => msg,
        };
        <serde_json::Error as de::Error>::custom(message)
    }

    #[inline(never)]
    pub(crate) fn into_client_error(self) -> Error {
        match self {
            Self::DepthLimit => Error::DepthLimit,
            Self::Syntax(_) => Error::Json(self.into_serde_error()),
        }
    }
}

/// Top-level fields extracted from a validated JSON-RPC 2.0 response envelope.
pub(crate) struct ResponseEnvelope<'a> {
    pub(crate) jsonrpc: Cow<'a, str>,
    pub(crate) id: u64,
    pub(crate) result: Option<&'a str>,
    pub(crate) error: Option<&'a str>,
}

/// Top-level dispatch extracted from a validated WebSocket subscription frame.
pub(crate) enum WsFrame<'a> {
    Ack {
        id: u32,
        jsonrpc: Cow<'a, str>,
        result: Option<&'a str>,
        error: Option<&'a str>,
    },
    Notification {
        jsonrpc: Cow<'a, str>,
        method: Cow<'a, str>,
        subscription: u64,
        result: &'a str,
    },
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
        while let Some(&b) = self.src.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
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

    fn scan_object_members(&mut self, keys_base: usize) -> Result<(), ScanError> {
        loop {
            self.skip_ws();

            if self.peek() != Some(b'"') {
                return Err(ScanError::Syntax("expected object key string"));
            }

            if self.keys.is_some() {
                let key = self.scan_key()?;

                if let Some(keys) = self.keys.as_deref_mut() {
                    if has_duplicate(&keys[keys_base..], key.as_bytes()) {
                        return Err(ScanError::Syntax("duplicate JSON object key"));
                    }

                    keys.push(key);
                }
            } else {
                self.skip_string()?;
            }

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

    fn unescape_rest(&mut self, out: &mut String) -> Result<(), ScanError> {
        while let Some(&byte) = self.src.get(self.pos) {
            if byte == b'"' {
                self.pos += 1;

                return Ok(());
            }

            if byte == b'\\' {
                let ch = self.parse_escape()?;
                out.push(ch);

                continue;
            }

            if byte < 0x20 {
                return Err(ScanError::Syntax("unescaped control character in string"));
            }

            let start = self.pos;
            self.pos += 1;

            while let Some(&next) = self.src.get(self.pos) {
                if next == b'"' || next == b'\\' || next < 0x20 {
                    break;
                }

                self.pos += 1;
            }

            let chunk = core::str::from_utf8(&self.src[start..self.pos])
                .map_err(|_| ScanError::Syntax("invalid UTF-8"))?;
            out.push_str(chunk);
        }

        Err(ScanError::Syntax("unterminated string"))
    }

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

        for &b in bytes {
            let digit = match b {
                b'0'..=b'9' => u16::from(b - b'0'),
                b'a'..=b'f' => u16::from(b - b'a' + 10),
                b'A'..=b'F' => u16::from(b - b'A' + 10),
                _ => return Err(ScanError::Syntax("invalid hex digit in escape")),
            };
            value = (value << 4) | digit;
        }

        self.pos += 4;
        Ok(value)
    }

    fn skip_number(&mut self) -> Result<(), ScanError> {
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }

        match self.peek() {
            Some(b'0') => {
                self.pos += 1;

                if self.peek().is_some_and(|b| b.is_ascii_digit()) {
                    return Err(ScanError::Syntax("leading zero in number"));
                }
            }
            Some(b'1'..=b'9') => {
                self.pos += 1;

                while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                    self.pos += 1;
                }
            }
            _ => return Err(ScanError::Syntax("invalid number")),
        }

        if self.peek() == Some(b'.') {
            self.pos += 1;

            if !self.peek().is_some_and(|b| b.is_ascii_digit()) {
                return Err(ScanError::Syntax("missing fraction digits"));
            }

            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.pos += 1;
            }
        }

        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;

            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }

            if !self.peek().is_some_and(|b| b.is_ascii_digit()) {
                return Err(ScanError::Syntax("missing exponent digits"));
            }

            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.pos += 1;
            }
        }

        Ok(())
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

    let mut acc = 0u64;

    for &b in slice {
        let digit = b.wrapping_sub(b'0');

        if digit > 9 {
            return Err(ScanError::Syntax("expected unsigned integer"));
        }

        acc = acc
            .checked_mul(10)
            .and_then(|v| v.checked_add(u64::from(digit)))
            .ok_or(ScanError::Syntax("u64 overflow"))?;
    }

    Ok(acc)
}

#[inline]
fn has_duplicate(existing: &[Key<'_>], needle: &[u8]) -> bool {
    existing.iter().any(|k| k.as_bytes() == needle)
}

/// Validates complete RFC 8259 JSON syntax and rejects duplicate object keys in one pass.
pub(crate) fn unique(body: &[u8]) -> Result<(), serde_json::Error> {
    if core::str::from_utf8(body).is_err() {
        return Err(<serde_json::Error as de::Error>::custom("invalid UTF-8"));
    }

    let mut keys = Vec::new();
    let mut scanner = Scanner::new(body, usize::MAX, Some(&mut keys));
    scanner.scan_value().map_err(ScanError::into_serde_error)?;
    scanner.finish().map_err(ScanError::into_serde_error)
}

/// Validates RFC 8259 JSON syntax without converting numeric tokens or allocating strings.
pub(crate) fn syntax(raw: &RawValue) -> Result<(), serde_json::Error> {
    let mut scanner = Scanner::new(raw.get().as_bytes(), usize::MAX, None);
    scanner.scan_value().map_err(ScanError::into_serde_error)?;
    scanner.finish().map_err(ScanError::into_serde_error)
}

#[inline(never)]
fn validate_utf8_and_limits(body: &[u8], limits: Limits) -> Result<&str, Error> {
    if body.len() > limits.bytes {
        return Err(Error::BodyLimit);
    }

    match core::str::from_utf8(body) {
        Ok(text) => Ok(text),
        Err(_) => {
            crate::json::check_limits(body, limits)?;
            Err(ScanError::Syntax("invalid UTF-8").into_client_error())
        }
    }
}

#[inline(never)]
fn map_scan_error(body: &[u8], limits: Limits, error: ScanError) -> Error {
    if matches!(error, ScanError::DepthLimit) {
        return Error::DepthLimit;
    }

    if let Err(limit_err) = crate::json::check_limits(body, limits) {
        return limit_err;
    }

    error.into_client_error()
}

/// Validates limits, UTF-8, RFC 8259 syntax, duplicate keys, and extracts the JSON-RPC 2.0
/// response envelope in a single zero-copy pass over `body`.
#[inline(never)]
pub(crate) fn parse_response_envelope<'a>(
    body: &'a [u8],
    limits: Limits,
) -> Result<ResponseEnvelope<'a>, Error> {
    let text = validate_utf8_and_limits(body, limits)?;
    let mut keys = Vec::new();
    let mut scanner = Scanner::new(text.as_bytes(), limits.depth, Some(&mut keys));

    parse_response_inner(&mut scanner, text).map_err(|error| map_scan_error(body, limits, error))
}

fn parse_response_inner<'a>(
    scanner: &mut Scanner<'a, '_>,
    text: &'a str,
) -> Result<ResponseEnvelope<'a>, ScanError> {
    scanner.skip_ws();

    if scanner.peek() != Some(b'{') {
        scanner.scan_value()?;
        scanner.finish()?;

        return Err(ScanError::Syntax("expected JSON-RPC response object"));
    }

    scanner.enter_container()?;
    scanner.pos += 1;

    let mut jsonrpc: Option<Cow<'a, str>> = None;
    let mut id: Option<u64> = None;
    let mut result: Option<&'a str> = None;
    let mut error: Option<&'a str> = None;
    let mut first = true;

    while let Some(key) = scanner.next_object_field(&mut first)? {
        let field = match key.as_bytes() {
            b"jsonrpc" => 0u8,
            b"id" => 1,
            b"result" => 2,
            b"error" => 3,
            _ => return Err(ScanError::Syntax("unknown field in JSON-RPC envelope")),
        };
        drop(key);

        match field {
            0 => {
                if jsonrpc.is_some() {
                    return Err(ScanError::Syntax("duplicate JSON object key"));
                }
                jsonrpc = Some(scanner.read_str_value()?);
            }
            1 => {
                if id.is_some() {
                    return Err(ScanError::Syntax("duplicate JSON object key"));
                }
                id = Some(scanner.read_u64_value()?);
            }
            2 => {
                if result.is_some() {
                    return Err(ScanError::Syntax("duplicate JSON object key"));
                }
                let range = scanner.scan_value()?;
                result = Some(&text[range]);
            }
            _ => {
                if error.is_some() {
                    return Err(ScanError::Syntax("duplicate JSON object key"));
                }
                let range = scanner.scan_value()?;
                error = Some(&text[range]);
            }
        }
    }

    scanner.depth -= 1;
    scanner.finish()?;

    Ok(ResponseEnvelope {
        jsonrpc: jsonrpc.ok_or(ScanError::Syntax("missing field `jsonrpc`"))?,
        id: id.ok_or(ScanError::Syntax("missing field `id`"))?,
        result,
        error,
    })
}

/// Validates limits, UTF-8, syntax, duplicate keys, and parses either a subscription Ack
/// or Notification frame in a single pass.
#[inline(never)]
pub(crate) fn parse_ws_frame<'a>(body: &'a [u8], limits: Limits) -> Result<WsFrame<'a>, Error> {
    let text = validate_utf8_and_limits(body, limits)?;
    let mut keys = Vec::new();
    let mut scanner = Scanner::new(text.as_bytes(), limits.depth, Some(&mut keys));

    parse_ws_frame_inner(&mut scanner, text).map_err(|error| map_scan_error(body, limits, error))
}

fn parse_ws_frame_inner<'a>(
    scanner: &mut Scanner<'a, '_>,
    text: &'a str,
) -> Result<WsFrame<'a>, ScanError> {
    scanner.skip_ws();

    if scanner.peek() != Some(b'{') {
        scanner.scan_value()?;
        scanner.finish()?;

        return Err(ScanError::Syntax("expected JSON-RPC frame object"));
    }

    scanner.enter_container()?;
    scanner.pos += 1;

    let mut jsonrpc: Option<Cow<'a, str>> = None;
    let mut id: Option<u32> = None;
    let mut result: Option<&'a str> = None;
    let mut error: Option<&'a str> = None;
    let mut method: Option<Cow<'a, str>> = None;
    let mut params: Option<(u64, &'a str)> = None;
    let mut first = true;

    while let Some(key) = scanner.next_object_field(&mut first)? {
        let field = match key.as_bytes() {
            b"jsonrpc" => 0u8,
            b"id" => 1,
            b"result" => 2,
            b"error" => 3,
            b"method" => 4,
            b"params" => 5,
            _ => return Err(ScanError::Syntax("unknown field in WebSocket frame")),
        };
        drop(key);

        match field {
            0 => {
                if jsonrpc.is_some() {
                    return Err(ScanError::Syntax("duplicate JSON object key"));
                }
                jsonrpc = Some(scanner.read_str_value()?);
            }
            1 => {
                if id.is_some() {
                    return Err(ScanError::Syntax("duplicate JSON object key"));
                }
                let raw_id = scanner.read_u64_value()?;
                id = Some(u32::try_from(raw_id).map_err(|_| ScanError::Syntax("id exceeds u32"))?);
            }
            2 => {
                if result.is_some() {
                    return Err(ScanError::Syntax("duplicate JSON object key"));
                }
                let range = scanner.scan_value()?;
                result = Some(&text[range]);
            }
            3 => {
                if error.is_some() {
                    return Err(ScanError::Syntax("duplicate JSON object key"));
                }
                let range = scanner.scan_value()?;
                error = Some(&text[range]);
            }
            4 => {
                if method.is_some() {
                    return Err(ScanError::Syntax("duplicate JSON object key"));
                }
                method = Some(scanner.read_str_value()?);
            }
            _ => {
                if params.is_some() {
                    return Err(ScanError::Syntax("duplicate JSON object key"));
                }
                params = Some(parse_ws_params(scanner, text)?);
            }
        }
    }

    scanner.depth -= 1;
    scanner.finish()?;

    if let Some(id) = id {
        if method.is_some() || params.is_some() {
            return Err(ScanError::Syntax("unexpected field in ack frame"));
        }

        return Ok(WsFrame::Ack {
            id,
            jsonrpc: jsonrpc.ok_or(ScanError::Syntax("missing field `jsonrpc`"))?,
            result,
            error,
        });
    }

    if result.is_some() || error.is_some() {
        return Err(ScanError::Syntax("unexpected field in notification frame"));
    }

    let (subscription, notif_result) = params.ok_or(ScanError::Syntax("missing field `params`"))?;

    Ok(WsFrame::Notification {
        jsonrpc: jsonrpc.ok_or(ScanError::Syntax("missing field `jsonrpc`"))?,
        method: method.ok_or(ScanError::Syntax("missing field `method`"))?,
        subscription,
        result: notif_result,
    })
}

fn parse_ws_params<'a>(
    scanner: &mut Scanner<'a, '_>,
    text: &'a str,
) -> Result<(u64, &'a str), ScanError> {
    scanner.begin_object()?;
    scanner.enter_container()?;

    let mut subscription: Option<u64> = None;
    let mut result: Option<&'a str> = None;
    let mut first = true;

    while let Some(key) = scanner.next_object_field(&mut first)? {
        let field = match key.as_bytes() {
            b"subscription" => 0u8,
            b"result" => 1,
            _ => return Err(ScanError::Syntax("unknown field in notification params")),
        };
        drop(key);

        if field == 0 {
            if subscription.is_some() {
                return Err(ScanError::Syntax("duplicate JSON object key"));
            }
            subscription = Some(scanner.read_u64_value()?);
        } else {
            if result.is_some() {
                return Err(ScanError::Syntax("duplicate JSON object key"));
            }
            let range = scanner.scan_value()?;
            result = Some(&text[range]);
        }
    }

    scanner.depth -= 1;

    Ok((
        subscription.ok_or(ScanError::Syntax("missing field `subscription`"))?,
        result.ok_or(ScanError::Syntax("missing field `result`"))?,
    ))
}
