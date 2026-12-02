//! Pinned Dart's tolerant Base64 input with canonical padded output.
use super::{Decoder, Encoder, Error, Reader, Writer, output};
use alloc::string::String;
use base64::{Engine, engine::general_purpose::STANDARD};

const SYMBOL_BITS: usize = 6;
const BYTE_BITS: usize = 8;
const LOW_NIBBLE: u8 = 15;
const SHIFT_FIRST_SEXTET: u32 = 18;
const SHIFT_SECOND_SEXTET: u32 = 12;
const SHIFT_THIRD_SEXTET: u32 = 6;

const ALPHABET_LEN: usize = 64;
const ASCII_TABLE_LEN: usize = 128;
const INVALID_SYMBOL: u8 = 0xff;
const ALPHABET: &[u8; ALPHABET_LEN] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

const DECODE_TABLE: [u8; ASCII_TABLE_LEN] = {
    let mut table = [INVALID_SYMBOL; ASCII_TABLE_LEN];
    let mut index = 0;

    while index < ALPHABET_LEN {
        table[ALPHABET[index] as usize] = index as u8;
        index += 1;
    }

    table
};

/// Base64 text encodes to bytes. All '=' symbols are ignored; missing padding is accepted.
/// A lone trailing symbol is discarded. Invalid alphabet and nonzero unused bits reject.
#[derive(Clone, Copy, Debug, Default)]
pub struct Base64;

/// Validates without allocating, returning significant symbols and exact byte length.
fn dimensions(value: &str) -> Result<(usize, usize), Error> {
    let mut count = 0usize;
    let mut last = 0u8;

    for &byte in value.as_bytes() {
        if byte == b'=' {
            continue;
        }

        last = digit(byte)?;
        count = count.checked_add(1).ok_or(Error::Overflow)?;
    }

    let effective = count - usize::from(count % 4 == 1);

    if count % 4 != 1
        && ((count % 4 == 2 && last & LOW_NIBBLE != 0) || (count % 4 == 3 && last & 3 != 0))
    {
        return Err(Error::InvalidValue);
    }

    Ok((
        effective,
        effective.checked_mul(SYMBOL_BITS).ok_or(Error::Overflow)? / BYTE_BITS,
    ))
}

/// Maps the standard alphabet only; URL-safe and whitespace input reject.
#[inline]
fn digit(byte: u8) -> Result<u8, Error> {
    let value = *DECODE_TABLE
        .get(usize::from(byte))
        .ok_or(Error::InvalidValue)?;

    if value == INVALID_SYMBOL {
        return Err(Error::InvalidValue);
    }

    Ok(value)
}

#[inline(always)]
fn pack_quad(sextets: [u8; 4]) -> [u8; 3] {
    let packed = (u32::from(sextets[0]) << SHIFT_FIRST_SEXTET)
        | (u32::from(sextets[1]) << SHIFT_SECOND_SEXTET)
        | (u32::from(sextets[2]) << SHIFT_THIRD_SEXTET)
        | u32::from(sextets[3]);
    let [_, high, mid, low] = packed.to_be_bytes();

    [high, mid, low]
}

impl Encoder<str> for Base64 {
    fn encoded_len(&self, value: &str) -> Result<usize, Error> {
        Ok(dimensions(value)?.1)
    }

    fn write(&self, value: &str, writer: &mut Writer<'_>) -> Result<(), Error> {
        let raw = value.as_bytes();

        // Fast path: canonical base64 without internal '=' symbols or trailing lone symbol.
        let trimmed = raw
            .strip_suffix(b"==")
            .or_else(|| raw.strip_suffix(b"="))
            .unwrap_or(raw);

        if !trimmed.contains(&b'=') && trimmed.len() % 4 != 1 {
            return write_direct(trimmed, writer);
        }

        let (effective, _) = dimensions(value)?;
        write_filtered(raw, effective, writer)
    }
}

fn write_direct(bytes: &[u8], writer: &mut Writer<'_>) -> Result<(), Error> {
    let mut out = [0u8; 48];
    let (chunks, rem) = bytes.as_chunks::<64>();

    for chunk in chunks {
        for index in 0..16 {
            let base = index * 4;
            let decoded = pack_quad([
                digit(chunk[base])?,
                digit(chunk[base + 1])?,
                digit(chunk[base + 2])?,
                digit(chunk[base + 3])?,
            ]);
            out[index * 3..index * 3 + 3].copy_from_slice(&decoded);
        }

        writer.put(&out)?;
    }

    let (rem_chunks, tail) = rem.as_chunks::<4>();

    for quad in rem_chunks {
        let decoded = pack_quad([
            digit(quad[0])?,
            digit(quad[1])?,
            digit(quad[2])?,
            digit(quad[3])?,
        ]);
        writer.put(&decoded)?;
    }

    write_tail(tail, writer)
}

// Nonzero trailing pad bits must reject here because missing `=` padding is
// accepted on input, so canonical validation cannot depend on pad markers.
fn write_tail(tail: &[u8], writer: &mut Writer<'_>) -> Result<(), Error> {
    match tail.len() {
        0 => Ok(()),
        2 => write_two_symbol_tail(tail[0], tail[1], writer),
        3 => write_three_symbol_tail(tail[0], tail[1], tail[2], writer),
        _ => Err(Error::InvalidValue),
    }
}

#[inline]
fn write_two_symbol_tail(first: u8, second: u8, writer: &mut Writer<'_>) -> Result<(), Error> {
    let first = digit(first)?;
    let second = digit(second)?;

    if second & LOW_NIBBLE != 0 {
        return Err(Error::InvalidValue);
    }

    writer.put(&[(first << 2) | (second >> 4)])
}

#[inline]
fn write_three_symbol_tail(
    first: u8,
    second: u8,
    third: u8,
    writer: &mut Writer<'_>,
) -> Result<(), Error> {
    let first = digit(first)?;
    let second = digit(second)?;
    let third = digit(third)?;

    if third & 3 != 0 {
        return Err(Error::InvalidValue);
    }

    writer.put(&[(first << 2) | (second >> 4), (second << 4) | (third >> 2)])
}

// Slow path for inputs containing internal `=` symbols or a lone trailing
// symbol, avoiding an intermediate allocation by filtering symbols in place.
fn write_filtered(raw: &[u8], effective: usize, writer: &mut Writer<'_>) -> Result<(), Error> {
    let mut group = [0u8; 4];
    let mut filled = 0usize;

    for byte in raw
        .iter()
        .copied()
        .filter(|&byte| byte != b'=')
        .take(effective)
    {
        group[filled] = digit(byte)?;
        filled += 1;

        if filled == 4 {
            writer.put(&pack_quad(group))?;
            filled = 0;
        }
    }

    write_filtered_tail(&group[..filled], writer)
}

#[inline]
fn write_filtered_tail(group: &[u8], writer: &mut Writer<'_>) -> Result<(), Error> {
    match group {
        [] => Ok(()),
        [first, second] => writer.put(&[(first << 2) | (second >> 4)]),
        [first, second, third] => {
            writer.put(&[(first << 2) | (second >> 4), (second << 4) | (third >> 2)])
        }
        _ => Err(Error::InvalidValue),
    }
}

impl Decoder<String> for Base64 {
    fn read(&self, reader: &mut Reader<'_>) -> Result<String, Error> {
        let bytes = reader.remaining();
        let size = bytes
            .len()
            .checked_add(2)
            .and_then(|n| (n / 3).checked_mul(4))
            .ok_or(Error::Overflow)?;
        let mut text = output(reader, size)?;
        let input = reader.take(bytes.len())?;
        STANDARD.encode_string(input, &mut text);
        Ok(text)
    }
}
