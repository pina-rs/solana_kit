//! Wire-only account representation becomes owned core metadata at the boundary.
use crate::{
    Error,
    methods::{Context, Contextual},
    serde_wire,
};
use serde::Deserialize;
use solana_kit_core::{Address, Hash, accounts::MaybeAccount};
#[cfg(test)]
use std::borrow::Cow;

pub(crate) fn hash<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Hash, D::Error> {
    serde_wire::deserialize_hash(d)
}

#[cfg(test)]
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Account<'a> {
    pub executable: bool,
    pub lamports: u64,
    #[serde(deserialize_with = "serde_wire::deserialize_address")]
    pub owner: Address,
    pub rent_epoch: u64,
    pub space: u64,
    #[serde(borrow)]
    pub data: (Cow<'a, str>, Base64),
}

#[cfg(test)]
#[derive(Debug, Deserialize, PartialEq, Eq)]
pub(crate) enum Base64 {
    #[serde(rename = "base64")]
    Base64,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
pub(crate) struct NullableContext<T> {
    pub context: Context,
    #[serde(deserialize_with = "crate::json::required_nullable")]
    pub value: Option<T>,
}

pub(crate) fn account(
    address: Address,
    result: &str,
) -> Result<Contextual<MaybeAccount<Vec<u8>>>, Error> {
    crate::validate::decode::decode_base64_account(address, result)
}
