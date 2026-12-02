//! Strict framing and bounded parsing shared by both executable designs.

use std::fmt;

#[cfg(test)]
use serde::de::DeserializeOwned;
use serde::de::Visitor;
use serde::{Deserialize, Deserializer};

use crate::methods::Method;
use crate::{Error, Reply, Request};

mod request_buffer;

/// Explicit JSON body and nesting budgets.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Maximum request and reply bytes, also applied while buffering request JSON.
    pub bytes: usize,
    /// Maximum nested JSON containers, checked before value allocation.
    pub depth: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            bytes: 8192,
            depth: 32,
        }
    }
}

/// Missing and explicit JSON null differ, including for a nullable success result.
#[derive(Debug, Default, PartialEq, Eq)]
pub enum Presence<T> {
    #[default]
    /// The field was absent.
    Missing,
    /// The field was present; T decides whether null is valid.
    Present(T),
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Presence<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(Self::Present)
    }
}

pub fn request<R: Method>(id: u64, method: &R, limits: Limits) -> Result<Request, Error> {
    let body = request_buffer::encode_request(id, R::NAME, method, limits)?;

    Ok(Request {
        body,
        max_reply_bytes: limits.bytes,
    })
}

/// This lexical guard bounds nested containers before allocating parsed values.
pub(crate) fn check_limits(body: &[u8], limits: Limits) -> Result<(), Error> {
    if body.len() > limits.bytes {
        return Err(Error::BodyLimit);
    }

    let mut depth = 0_usize;
    let mut state = ScanState::Outside;

    for byte in body {
        depth = match state.container_delta(*byte) {
            1 => depth + 1,
            -1 => depth.saturating_sub(1),
            _ => depth,
        };

        if depth > limits.depth {
            return Err(Error::DepthLimit);
        }
    }

    Ok(())
}

#[derive(Clone, Copy)]
enum ScanState {
    Outside,
    String,
    Escape,
}

impl ScanState {
    fn container_delta(&mut self, byte: u8) -> i8 {
        match (*self, byte) {
            (Self::Outside, b'{' | b'[') => return 1,
            (Self::Outside, b'}' | b']') => return -1,
            (Self::Outside, b'"') | (Self::Escape, _) => *self = Self::String,
            (Self::String, b'\\') => *self = Self::Escape,
            (Self::String, b'"') => *self = Self::Outside,
            _ => {}
        }

        0
    }
}

/// Zero-copy non-generic JSON-RPC 2.0 response validation returning the raw `result` JSON slice.
#[inline(never)]
pub(crate) fn extract_result(id: u64, reply: &Reply, limits: Limits) -> Result<&str, Error> {
    if !(200..300).contains(&reply.status) {
        return Err(Error::Status(reply.status));
    }

    let envelope = crate::validate::parse_response_envelope(&reply.body, limits)?;

    if envelope.jsonrpc != "2.0" {
        return Err(Error::Envelope);
    }

    if envelope.id != id {
        return Err(Error::Correlation);
    }

    match (envelope.result, envelope.error) {
        (Some(result), None) => Ok(result),
        (None, Some(error)) => Err(Error::Remote(crate::validate::decode::decode_remote_error(
            error,
        )?)),
        _ => Err(Error::Envelope),
    }
}

#[cfg(test)]
pub(crate) fn decode_response<T>(
    id: u64,
    reply: &Reply,
    limits: Limits,
    decode: impl FnOnce(&str) -> Result<T, Error>,
) -> Result<T, Error> {
    let result = extract_result(id, reply, limits)?;
    decode(result)
}

#[cfg(test)]
pub fn response<R: DeserializeOwned>(id: u64, reply: Reply, limits: Limits) -> Result<R, Error> {
    let result = extract_result(id, &reply, limits)?;
    serde_json::from_str(result).map_err(Error::Schema)
}

/// Required nullable field: serde's ordinary Option also accepts a missing field.
pub fn required_nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Nullable<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for Nullable<T> {
        type Value = Option<T>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a present nullable value")
        }
        fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            T::deserialize(d).map(Some)
        }
    }
    deserializer.deserialize_option(Nullable(std::marker::PhantomData))
}
