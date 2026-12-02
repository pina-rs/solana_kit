//! Zero-copy JSON-RPC 2.0 HTTP response envelope and WebSocket frame parsers.

use std::borrow::Cow;

use super::{ScanError, Scanner};
use crate::{Error, Limits};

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

enum ResponseField {
    JsonRpc,
    Id,
    Result,
    Error,
}

impl ResponseField {
    fn parse(bytes: &[u8]) -> Result<Self, ScanError> {
        match bytes {
            b"jsonrpc" => Ok(Self::JsonRpc),
            b"id" => Ok(Self::Id),
            b"result" => Ok(Self::Result),
            b"error" => Ok(Self::Error),
            _ => Err(ScanError::Syntax("unknown field in JSON-RPC envelope")),
        }
    }
}

#[derive(Default)]
struct ResponseFields<'a> {
    jsonrpc: Option<Cow<'a, str>>,
    id: Option<u64>,
    result: Option<&'a str>,
    error: Option<&'a str>,
}

impl<'a> ResponseFields<'a> {
    fn read_field(
        &mut self,
        field: ResponseField,
        scanner: &mut Scanner<'a, '_>,
        text: &'a str,
    ) -> Result<(), ScanError> {
        match field {
            ResponseField::JsonRpc => {
                reject_duplicate(self.jsonrpc.is_some())?;
                self.jsonrpc = Some(scanner.read_str_value()?);
            }
            ResponseField::Id => {
                reject_duplicate(self.id.is_some())?;
                self.id = Some(scanner.read_u64_value()?);
            }
            ResponseField::Result => {
                reject_duplicate(self.result.is_some())?;
                let range = scanner.scan_value()?;
                self.result = Some(&text[range]);
            }
            ResponseField::Error => {
                reject_duplicate(self.error.is_some())?;
                let range = scanner.scan_value()?;
                self.error = Some(&text[range]);
            }
        }

        Ok(())
    }

    fn finish(self) -> Result<ResponseEnvelope<'a>, ScanError> {
        Ok(ResponseEnvelope {
            jsonrpc: self
                .jsonrpc
                .ok_or(ScanError::Syntax("missing field `jsonrpc`"))?,
            id: self.id.ok_or(ScanError::Syntax("missing field `id`"))?,
            result: self.result,
            error: self.error,
        })
    }
}

enum WsField {
    JsonRpc,
    Id,
    Result,
    Error,
    Method,
    Params,
}

impl WsField {
    fn parse(bytes: &[u8]) -> Result<Self, ScanError> {
        match bytes {
            b"jsonrpc" => Ok(Self::JsonRpc),
            b"id" => Ok(Self::Id),
            b"result" => Ok(Self::Result),
            b"error" => Ok(Self::Error),
            b"method" => Ok(Self::Method),
            b"params" => Ok(Self::Params),
            _ => Err(ScanError::Syntax("unknown field in WebSocket frame")),
        }
    }
}

#[derive(Default)]
struct WsFrameFields<'a> {
    jsonrpc: Option<Cow<'a, str>>,
    id: Option<u32>,
    result: Option<&'a str>,
    error: Option<&'a str>,
    method: Option<Cow<'a, str>>,
    params: Option<(u64, &'a str)>,
}

impl<'a> WsFrameFields<'a> {
    fn read_field(
        &mut self,
        field: WsField,
        scanner: &mut Scanner<'a, '_>,
        text: &'a str,
    ) -> Result<(), ScanError> {
        match field {
            WsField::JsonRpc => {
                reject_duplicate(self.jsonrpc.is_some())?;
                self.jsonrpc = Some(scanner.read_str_value()?);
            }
            WsField::Id => {
                reject_duplicate(self.id.is_some())?;
                let raw_id = scanner.read_u64_value()?;
                let id = u32::try_from(raw_id).map_err(|_| ScanError::Syntax("id exceeds u32"))?;
                self.id = Some(id);
            }
            WsField::Result => {
                reject_duplicate(self.result.is_some())?;
                let range = scanner.scan_value()?;
                self.result = Some(&text[range]);
            }
            WsField::Error => {
                reject_duplicate(self.error.is_some())?;
                let range = scanner.scan_value()?;
                self.error = Some(&text[range]);
            }
            WsField::Method => {
                reject_duplicate(self.method.is_some())?;
                self.method = Some(scanner.read_str_value()?);
            }
            WsField::Params => {
                reject_duplicate(self.params.is_some())?;
                self.params = Some(parse_ws_params(scanner, text)?);
            }
        }

        Ok(())
    }

    fn finish(self) -> Result<WsFrame<'a>, ScanError> {
        if let Some(id) = self.id {
            return self.finish_ack(id);
        }

        if self.result.is_some() || self.error.is_some() {
            return Err(ScanError::Syntax("unexpected field in notification frame"));
        }

        let (subscription, notif_result) = self
            .params
            .ok_or(ScanError::Syntax("missing field `params`"))?;

        Ok(WsFrame::Notification {
            jsonrpc: self
                .jsonrpc
                .ok_or(ScanError::Syntax("missing field `jsonrpc`"))?,
            method: self
                .method
                .ok_or(ScanError::Syntax("missing field `method`"))?,
            subscription,
            result: notif_result,
        })
    }

    fn finish_ack(self, id: u32) -> Result<WsFrame<'a>, ScanError> {
        if self.method.is_some() || self.params.is_some() {
            return Err(ScanError::Syntax("unexpected field in ack frame"));
        }

        Ok(WsFrame::Ack {
            id,
            jsonrpc: self
                .jsonrpc
                .ok_or(ScanError::Syntax("missing field `jsonrpc`"))?,
            result: self.result,
            error: self.error,
        })
    }
}

enum WsParamField {
    Subscription,
    Result,
}

impl WsParamField {
    fn parse(bytes: &[u8]) -> Result<Self, ScanError> {
        match bytes {
            b"subscription" => Ok(Self::Subscription),
            b"result" => Ok(Self::Result),
            _ => Err(ScanError::Syntax("unknown field in notification params")),
        }
    }
}

fn reject_duplicate(present: bool) -> Result<(), ScanError> {
    if present {
        return Err(ScanError::Syntax("duplicate JSON object key"));
    }

    Ok(())
}

fn begin_envelope_object(
    scanner: &mut Scanner<'_, '_>,
    expected_msg: &'static str,
) -> Result<(), ScanError> {
    scanner.skip_ws();

    if scanner.peek() != Some(b'{') {
        scanner.scan_value()?;
        scanner.finish()?;

        return Err(ScanError::Syntax(expected_msg));
    }

    scanner.enter_container()?;
    scanner.pos += 1;
    Ok(())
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
    begin_envelope_object(scanner, "expected JSON-RPC response object")?;

    let mut fields = ResponseFields::default();
    let mut first = true;

    while let Some(key) = scanner.next_object_field(&mut first)? {
        let field = ResponseField::parse(key.as_bytes())?;
        drop(key);
        fields.read_field(field, scanner, text)?;
    }

    scanner.depth -= 1;
    scanner.finish()?;
    fields.finish()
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
    begin_envelope_object(scanner, "expected JSON-RPC frame object")?;

    let mut fields = WsFrameFields::default();
    let mut first = true;

    while let Some(key) = scanner.next_object_field(&mut first)? {
        let field = WsField::parse(key.as_bytes())?;
        drop(key);
        fields.read_field(field, scanner, text)?;
    }

    scanner.depth -= 1;
    scanner.finish()?;
    fields.finish()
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
        let field = WsParamField::parse(key.as_bytes())?;
        drop(key);

        match field {
            WsParamField::Subscription => {
                reject_duplicate(subscription.is_some())?;
                subscription = Some(scanner.read_u64_value()?);
            }
            WsParamField::Result => {
                reject_duplicate(result.is_some())?;
                let range = scanner.scan_value()?;
                result = Some(&text[range]);
            }
        }
    }

    scanner.depth -= 1;

    Ok((
        subscription.ok_or(ScanError::Syntax("missing field `subscription`"))?,
        result.ok_or(ScanError::Syntax("missing field `result`"))?,
    ))
}
