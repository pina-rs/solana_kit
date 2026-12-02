//! Owned payload kinds retain exact byte accounting for both provider representations.

use crate::{Error, subscriptions::SubscriptionMethod};

pub(super) enum Payload {
    Json(Box<str>),
    Binary(Vec<u8>),
}

impl Payload {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Json(raw) => raw.len(),
            Self::Binary(bytes) => bytes.len(),
        }
    }

    pub(super) fn decode<R: SubscriptionMethod>(&self, request: &R) -> Result<R::Response, Error> {
        match self {
            Self::Json(raw) => request.decode(raw),
            Self::Binary(bytes) => request.decode_binary(bytes),
        }
    }
}
