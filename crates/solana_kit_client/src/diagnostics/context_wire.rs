//! Pinned context URI/base64 representation at the optional JSON boundary.
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Serialize, Serializer};
use serde_json::value::RawValue;
use solana_kit_core::errors::{Context, ContextError, ContextValue};
use std::collections::BTreeMap;
const MAX_QUERY: usize = 16384;
const MAX_ENCODING: usize = 32768;
const MAX_DEPTH: usize = 8;
const HEX_RADIX: u32 = 16;

/// Encodes public context using the source's percent-encoded query and base64 form.
/// List items retain the source's nested percent escaping rather than round-trip typing.
pub fn encode_context(context: &Context) -> Result<String, ContextError> {
    let mut parts = Vec::new();

    for (key, value) in context.iter() {
        parts.push(format!("{}={}", percent(key), encode_value(value)?));
    }

    let query = parts.join("&");

    if query.len() > MAX_QUERY {
        return Err(ContextError::Limit);
    }

    Ok(STANDARD.encode(query))
}

/// Decodes bounded context; malformed encodings and overflowing integers are errors.
pub fn decode_context(encoded: &str) -> Result<Context, ContextError> {
    if encoded.len() > MAX_ENCODING {
        return Err(ContextError::Limit);
    }

    let bytes = STANDARD
        .decode(encoded)
        .map_err(|_| ContextError::Encoding)?;
    let query = String::from_utf8(bytes).map_err(|_| ContextError::Encoding)?;
    let mut context = Context::default();

    if query.is_empty() {
        return Ok(context);
    }

    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let key = unpercent(key)?;
        let value = unpercent(value)?;
        context.insert(&key, decode_value(&value)?)?;
    }

    Ok(context)
}

fn encode_value(value: &ContextValue) -> Result<String, ContextError> {
    match value {
        ContextValue::List(values) => {
            let parts: Result<Vec<_>, _> = values.iter().map(encode_value).collect();
            Ok(percent(&parts?.join(",")))
        }
        ContextValue::Object(_) => serde_json::to_string(&JsonContext(value))
            .map(|json| percent(&json))
            .map_err(|_| ContextError::Encoding),
        _ => Ok(percent(&value.to_string())),
    }
}
/// Pinned decoding tries null, exact integers, structured JSON, then public text.
fn decode_value(value: &str) -> Result<ContextValue, ContextError> {
    if value == "null" {
        return Ok(ContextValue::Null);
    }

    if !value.is_empty()
        && value
            .strip_prefix('-')
            .unwrap_or(value)
            .bytes()
            .all(|byte| byte.is_ascii_digit())
    {
        return value
            .parse::<i128>()
            .map(ContextValue::Integer)
            .map_err(|_| ContextError::Number);
    }

    if (value.starts_with('{') || value.starts_with('['))
        && let Ok(raw) = serde_json::from_str::<&RawValue>(value)
        && crate::validate::syntax(raw).is_ok()
    {
        return from_json(raw, 0);
    }

    Ok(ContextValue::Text(value.into()))
}
struct JsonContext<'a>(&'a ContextValue);

impl Serialize for JsonContext<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            ContextValue::Null => serializer.serialize_unit(),
            ContextValue::Boolean(value) => serializer.serialize_bool(*value),
            ContextValue::Integer(value) => serializer.serialize_i128(*value),
            ContextValue::Unsigned(value) => serializer.serialize_u128(*value),
            ContextValue::Text(value) => serializer.serialize_str(value),
            ContextValue::List(values) => serializer.collect_seq(values.iter().map(JsonContext)),
            ContextValue::Object(values) => {
                serializer.collect_map(values.iter().map(|(key, value)| (key, JsonContext(value))))
            }
        }
    }
}

pub(super) type RawObject<'a> = BTreeMap<String, &'a RawValue>;

pub(super) fn from_json(raw: &RawValue, depth: usize) -> Result<ContextValue, ContextError> {
    if depth > MAX_DEPTH {
        return Err(ContextError::Limit);
    }
    let text = raw.get();
    let encoding = |_| ContextError::Encoding;

    Ok(match text {
        "null" => ContextValue::Null,
        "true" => ContextValue::Boolean(true),
        "false" => ContextValue::Boolean(false),
        _ => match text.as_bytes()[0] {
            b'"' => ContextValue::Text(serde_json::from_str(text).map_err(encoding)?),
            b'[' => ContextValue::List(
                serde_json::from_str::<Vec<&RawValue>>(text)
                    .map_err(encoding)?
                    .into_iter()
                    .map(|value| from_json(value, depth + 1))
                    .collect::<Result<_, _>>()?,
            ),
            b'{' => ContextValue::Object(
                serde_json::from_str::<RawObject<'_>>(text)
                    .map_err(encoding)?
                    .into_iter()
                    .map(|(key, value)| Ok((key, from_json(value, depth + 1)?)))
                    .collect::<Result<_, ContextError>>()?,
            ),
            _ => ContextValue::Integer(text.parse().map_err(|_| ContextError::Number)?),
        },
    })
}
fn percent(text: &str) -> String {
    let mut encoded = String::new();

    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }

    encoded
}
fn unpercent(text: &str) -> Result<String, ContextError> {
    let mut bytes = Vec::new();
    let mut input = text.bytes();

    while let Some(byte) = input.next() {
        match byte {
            b'%' => {
                let high = char::from(input.next().ok_or(ContextError::Encoding)?)
                    .to_digit(HEX_RADIX)
                    .ok_or(ContextError::Encoding)?;
                let low = char::from(input.next().ok_or(ContextError::Encoding)?)
                    .to_digit(HEX_RADIX)
                    .ok_or(ContextError::Encoding)?;
                bytes.push(
                    u8::try_from(high * HEX_RADIX + low).map_err(|_| ContextError::Encoding)?,
                );
            }
            b'+' => bytes.push(b' '),
            _ => bytes.push(byte),
        }
    }

    String::from_utf8(bytes).map_err(|_| ContextError::Encoding)
}
