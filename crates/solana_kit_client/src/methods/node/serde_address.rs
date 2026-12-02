//! JSON strings become validated Kit addresses at the response boundary.
use crate::serde_wire;
use serde::{Deserialize, Deserializer, Serializer};
use solana_kit_core::Address;
use std::collections::BTreeMap;

pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Address, D::Error> {
    serde_wire::deserialize_address(d)
}

pub fn optional<S: Serializer>(address: &Option<Address>, s: S) -> Result<S::Ok, S::Error> {
    serde_wire::serialize_optional_address(address, s)
}

pub fn map<'de, D, T>(d: D) -> Result<BTreeMap<Address, T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    serde_wire::deserialize_address_map(d)
}

pub fn list<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Address>, D::Error> {
    serde_wire::deserialize_addresses(d)
}
