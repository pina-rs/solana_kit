//! Shared zero-allocation serde helpers and outlined base64 wrappers to minimize WASM size.

use std::fmt::{self, Write as _};
use std::str::FromStr;

#[cfg(any(not(target_arch = "wasm32"), test))]
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use solana_kit_core::{Address, Hash, Signature};
use std::collections::BTreeMap;

use crate::Error;

/// Stack-backed UTF-8 buffer for formatting fixed-length values without heap allocation.
pub(crate) struct StackStr<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> StackStr<N> {
    pub(crate) fn new() -> Self {
        Self {
            buf: [0u8; N],
            len: 0,
        }
    }

    pub(crate) fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}

impl<const N: usize> fmt::Write for StackStr<N> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let bytes = text.as_bytes();
        let end = self.len.checked_add(bytes.len()).ok_or(fmt::Error)?;

        if end > N {
            return Err(fmt::Error);
        }

        self.buf[self.len..end].copy_from_slice(bytes);
        self.len = end;
        Ok(())
    }
}

/// Formats an [`Address`] into a stack buffer with zero heap allocation.
#[inline]
pub(crate) fn format_address(address: Address) -> StackStr<44> {
    let mut stack = StackStr::<44>::new();
    let _ = write!(&mut stack, "{address}");
    stack
}

/// Formats a [`Signature`] into a stack buffer with zero heap allocation.
#[inline]
pub(crate) fn format_signature(signature: Signature) -> StackStr<88> {
    let mut stack = StackStr::<88>::new();
    let _ = write!(&mut stack, "{signature}");
    stack
}

/// Zero-allocation serializer wrapper for an [`Address`].
pub(crate) struct SerializeAddress(pub(crate) Address);

impl Serialize for SerializeAddress {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(format_address(self.0).as_str())
    }
}

/// Zero-allocation serializer wrapper for a [`Signature`].
pub(crate) struct SerializeSignature(pub(crate) Signature);

impl Serialize for SerializeSignature {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(format_signature(self.0).as_str())
    }
}

/// Zero-allocation serializer wrapper for a slice of addresses.
pub(crate) struct SerializeAddresses<'a>(pub(crate) &'a [Address]);

impl Serialize for SerializeAddresses<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(self.0.len()))?;

        for &address in self.0 {
            seq.serialize_element(&SerializeAddress(address))?;
        }

        seq.end()
    }
}

/// Zero-allocation serializer wrapper for a slice of signatures.
pub(crate) struct SerializeSignatures<'a>(pub(crate) &'a [Signature]);

impl Serialize for SerializeSignatures<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(self.0.len()))?;

        for &signature in self.0 {
            seq.serialize_element(&SerializeSignature(signature))?;
        }

        seq.end()
    }
}

/// Serializes an optional [`Address`] without heap allocation.
pub(crate) fn serialize_optional_address<S: Serializer>(
    address: &Option<Address>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match address {
        Some(address) => serializer.serialize_str(format_address(*address).as_str()),
        None => serializer.serialize_none(),
    }
}

/// Serializes an optional [`Signature`] without heap allocation.
pub(crate) fn serialize_optional_signature<S: Serializer>(
    signature: &Option<Signature>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match signature {
        Some(signature) => serializer.serialize_str(format_signature(*signature).as_str()),
        None => serializer.serialize_none(),
    }
}

/// Formats a [`Hash`] into a stack buffer with zero heap allocation.
#[inline]
pub(crate) fn format_hash(hash: Hash) -> StackStr<44> {
    let mut stack = StackStr::<44>::new();
    let _ = write!(&mut stack, "{hash}");
    stack
}

/// Serializes an optional [`Hash`] without heap allocation.
pub(crate) fn serialize_optional_hash<S: Serializer>(
    hash: &Option<Hash>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match hash {
        Some(hash) => serializer.serialize_str(format_hash(*hash).as_str()),
        None => serializer.serialize_none(),
    }
}

struct ParseStrVisitor<T>(core::marker::PhantomData<T>);

impl<'de, T> Visitor<'de> for ParseStrVisitor<T>
where
    T: FromStr,
    T::Err: fmt::Display,
{
    type Value = T;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a canonical base58 string")
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        value.parse().map_err(de::Error::custom)
    }
}

/// Deserializes an [`Address`] directly from a borrowed JSON string without heap allocation.
pub(crate) fn deserialize_address<'de, D: Deserializer<'de>>(d: D) -> Result<Address, D::Error> {
    d.deserialize_str(ParseStrVisitor::<Address>(core::marker::PhantomData))
}

/// Deserializes a [`Hash`] directly from a borrowed JSON string without heap allocation.
pub(crate) fn deserialize_hash<'de, D: Deserializer<'de>>(d: D) -> Result<Hash, D::Error> {
    d.deserialize_str(ParseStrVisitor::<Hash>(core::marker::PhantomData))
}

/// Deserializes a [`Signature`] directly from a borrowed JSON string without heap allocation.
pub(crate) fn deserialize_signature<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Signature, D::Error> {
    d.deserialize_str(ParseStrVisitor::<Signature>(core::marker::PhantomData))
}

struct ParsedElement<T>(T);

impl<'de, T> Deserialize<'de> for ParsedElement<T>
where
    T: FromStr,
    T::Err: fmt::Display,
{
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer
            .deserialize_str(ParseStrVisitor::<T>(core::marker::PhantomData))
            .map(Self)
    }
}

fn deserialize_parsed_vec<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: FromStr,
    T::Err: fmt::Display,
{
    struct VecVisitor<T>(core::marker::PhantomData<T>);

    impl<'de, T> Visitor<'de> for VecVisitor<T>
    where
        T: FromStr,
        T::Err: fmt::Display,
    {
        type Value = Vec<T>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a sequence of base58 strings")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut items = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(1024));

            while let Some(ParsedElement(item)) = seq.next_element::<ParsedElement<T>>()? {
                items.push(item);
            }

            Ok(items)
        }
    }

    d.deserialize_seq(VecVisitor(core::marker::PhantomData))
}

/// Deserializes a `Vec<Address>` without intermediate `String` allocations.
pub(crate) fn deserialize_addresses<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Vec<Address>, D::Error> {
    deserialize_parsed_vec(d)
}

/// Deserializes a `Vec<Signature>` without intermediate `String` allocations.
pub(crate) fn deserialize_signatures<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Vec<Signature>, D::Error> {
    deserialize_parsed_vec(d)
}

/// Deserializes an optional [`Address`] without intermediate `String` allocation.
#[allow(dead_code)]
pub(crate) fn deserialize_optional_address<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Address>, D::Error> {
    Option::<ParsedElement<Address>>::deserialize(d).map(|opt| opt.map(|e| e.0))
}

/// Deserializes a map keyed by [`Address`] without intermediate `String` allocations.
pub(crate) fn deserialize_address_map<'de, D, T>(d: D) -> Result<BTreeMap<Address, T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct MapVisitor<T>(core::marker::PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for MapVisitor<T> {
        type Value = BTreeMap<Address, T>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a map keyed by base58 addresses")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut output = BTreeMap::new();

            while let Some((ParsedElement(key), value)) =
                map.next_entry::<ParsedElement<Address>, T>()?
            {
                output.insert(key, value);
            }

            Ok(output)
        }
    }

    d.deserialize_map(MapVisitor(core::marker::PhantomData))
}

/// Deserializes an unsigned base-10 integer string into `u64` without heap allocation.
pub(crate) fn deserialize_u64_decimal<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    struct DecimalVisitor;

    impl Visitor<'_> for DecimalVisitor {
        type Value = u64;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("an unsigned decimal string")
        }

        fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
            parse_unsigned_decimal(value).map_err(de::Error::custom)
        }
    }

    d.deserialize_str(DecimalVisitor)
}

/// Deserializes an optional unsigned base-10 integer string without heap allocation.
#[allow(dead_code)]
pub(crate) fn deserialize_optional_u64_decimal<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<u64>, D::Error> {
    struct OptDecimal(u64);

    impl<'de> Deserialize<'de> for OptDecimal {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            deserialize_u64_decimal(deserializer).map(Self)
        }
    }

    Option::<OptDecimal>::deserialize(d).map(|opt| opt.map(|v| v.0))
}

fn parse_unsigned_decimal(text: &str) -> Result<u64, &'static str> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("unsigned decimal integer required");
    }

    text.parse()
        .map_err(|_| "unsigned decimal integer exceeds u64")
}

/// Outlined standard base64 decode so LLVM emits one shared copy in WASM.
#[inline(never)]
pub(crate) fn decode_base64(text: &str) -> Result<Vec<u8>, Error> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        STANDARD.decode(text).map_err(|_| Error::AccountData)
    }
    #[cfg(target_arch = "wasm32")]
    {
        decode_base64_compact(text).ok_or(Error::AccountData)
    }
}

/// Outlined standard base64 encode so LLVM emits one shared copy in WASM.
#[inline(never)]
pub(crate) fn encode_base64(bytes: &[u8]) -> String {
    #[cfg(not(target_arch = "wasm32"))]
    {
        STANDARD.encode(bytes)
    }
    #[cfg(target_arch = "wasm32")]
    {
        encode_base64_compact(bytes)
    }
}

#[cfg(any(target_arch = "wasm32", test))]
const BASE64_LOWER_OFFSET: u8 = 26;
#[cfg(any(target_arch = "wasm32", test))]
const BASE64_DIGIT_OFFSET: u8 = 52;

#[cfg(any(target_arch = "wasm32", test))]
const BASE64_PLUS_VALUE: u8 = 62;
#[cfg(any(target_arch = "wasm32", test))]
const BASE64_SLASH_VALUE: u8 = 63;

#[cfg(any(target_arch = "wasm32", test))]
const BASE64_TOP_TWO_BITS_SHIFT: u8 = 6;

#[cfg(any(target_arch = "wasm32", test))]
fn decode_base64_char(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + BASE64_LOWER_OFFSET),
        b'0'..=b'9' => Some(byte - b'0' + BASE64_DIGIT_OFFSET),
        b'+' => Some(BASE64_PLUS_VALUE),
        b'/' => Some(BASE64_SLASH_VALUE),
        _ => None,
    }
}

#[cfg(any(target_arch = "wasm32", test))]
fn decode_base64_full_quad(chunk: &[u8; 4], out: &mut Vec<u8>) -> Option<()> {
    let first = decode_base64_char(chunk[0])?;
    let second = decode_base64_char(chunk[1])?;
    let third = decode_base64_char(chunk[2])?;
    let fourth = decode_base64_char(chunk[3])?;

    out.push((first << 2) | (second >> 4));
    out.push((second << 4) | (third >> 2));
    out.push((third << BASE64_TOP_TWO_BITS_SHIFT) | fourth);
    Some(())
}

/// Validates RFC 4648 canonical padding and zeroed trailing bits on the final quad.
#[cfg(any(target_arch = "wasm32", test))]
fn decode_base64_final_quad(chunk: &[u8; 4], out: &mut Vec<u8>) -> Option<()> {
    if chunk[2] == b'=' {
        let first = decode_base64_char(chunk[0])?;
        let second = decode_base64_char(chunk[1])?;

        if chunk[3] != b'=' || (second & 0x0f) != 0 {
            return None;
        }

        out.push((first << 2) | (second >> 4));

        return Some(());
    }

    if chunk[3] == b'=' {
        let first = decode_base64_char(chunk[0])?;
        let second = decode_base64_char(chunk[1])?;
        let third = decode_base64_char(chunk[2])?;

        if (third & 0x03) != 0 {
            return None;
        }

        out.push((first << 2) | (second >> 4));
        out.push((second << 4) | (third >> 2));

        return Some(());
    }

    decode_base64_full_quad(chunk, out)
}

/// Exact canonical padded RFC 4648 standard base64 decoder (~250 B in WASM).
#[cfg(any(target_arch = "wasm32", test))]
fn decode_base64_compact(text: &str) -> Option<Vec<u8>> {
    let input = text.as_bytes();

    if input.is_empty() {
        return Some(Vec::new());
    }

    if !input.len().is_multiple_of(4) {
        return None;
    }

    let (chunks, _) = input.as_chunks::<4>();
    let (last, leading) = chunks.split_last()?;
    let mut out = Vec::with_capacity(chunks.len() * 3);

    for chunk in leading {
        decode_base64_full_quad(chunk, &mut out)?;
    }

    decode_base64_final_quad(last, &mut out)?;
    Some(out)
}

/// Exact canonical padded RFC 4648 standard base64 encoder (~200 B in WASM).
#[cfg(any(target_arch = "wasm32", test))]
fn encode_base64_compact(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(bytes.len().div_ceil(3) * 4);

    for chunk in bytes.chunks(3) {
        let first = chunk[0];
        out.push(TABLE[usize::from(first >> 2)]);

        match chunk.len() {
            1 => {
                out.push(TABLE[usize::from((first & 0x03) << 4)]);
                out.push(b'=');
                out.push(b'=');
            }
            2 => {
                let second = chunk[1];
                out.push(TABLE[usize::from(((first & 0x03) << 4) | (second >> 4))]);
                out.push(TABLE[usize::from((second & 0x0f) << 2)]);
                out.push(b'=');
            }
            _ => {
                let second = chunk[1];
                let third = chunk[2];
                out.push(TABLE[usize::from(((first & 0x03) << 4) | (second >> 4))]);
                out.push(
                    TABLE[usize::from(
                        ((second & 0x0f) << 2) | (third >> BASE64_TOP_TWO_BITS_SHIFT),
                    )],
                );
                out.push(TABLE[usize::from(third & 0x3f)]);
            }
        }
    }

    String::from_utf8(out).expect("base64 alphabet is ASCII")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_base64_matches_standard_crate_across_edge_cases() {
        for len in 0..=67usize {
            let data: Vec<u8> = (0..len).map(|i| ((i * 73 + 19) & 0xff) as u8).collect();
            let encoded = encode_base64_compact(&data);
            assert_eq!(encoded, STANDARD.encode(&data));
            assert_eq!(decode_base64_compact(&encoded).unwrap(), data);
        }

        // Reject non-canonical trailing bits, bad padding, bad length, invalid chars.
        for bad in ["A", "AA", "AAA", "AB==", "AAB=", "AA=A", "====AAAA", "A!AA"] {
            assert!(STANDARD.decode(bad).is_err(), "STANDARD accepted {bad}");
            assert!(decode_base64_compact(bad).is_none(), "accepted {bad}");
        }
    }
}
