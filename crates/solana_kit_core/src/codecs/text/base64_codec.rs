//! Pinned Dart's tolerant Base64 input with canonical padded output.
use super::{Decoder, Encoder, Error, Reader, Writer, output};
use alloc::string::String;
use base64::{Engine, engine::general_purpose::STANDARD};

const SYMBOL_BITS: usize = 6;
const BYTE_BITS: usize = 8;
const LOW_NIBBLE: u8 = 15;
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

const DECODE_TABLE: [u8; 128] = {
    let mut table = [0xff; 128];
    let mut index = 0;

    while index < 64 {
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
    if byte < 128 {
        let value = DECODE_TABLE[usize::from(byte)];

        if value != 0xff {
            return Ok(value);
        }
    }

    Err(Error::InvalidValue)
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
            let a = digit(chunk[base])?;
            let b = digit(chunk[base + 1])?;
            let c = digit(chunk[base + 2])?;
            let d = digit(chunk[base + 3])?;
            let packed =
                (u32::from(a) << 18) | (u32::from(b) << 12) | (u32::from(c) << 6) | u32::from(d);
            out[index * 3] = (packed >> 16) as u8;
            out[index * 3 + 1] = (packed >> 8) as u8;
            out[index * 3 + 2] = packed as u8;
        }

        writer.put(&out)?;
    }

    let (rem_chunks, tail) = rem.as_chunks::<4>();

    for quad in rem_chunks {
        let packed = (u32::from(digit(quad[0])?) << 18)
            | (u32::from(digit(quad[1])?) << 12)
            | (u32::from(digit(quad[2])?) << 6)
            | u32::from(digit(quad[3])?);
        writer.put(&[(packed >> 16) as u8, (packed >> 8) as u8, packed as u8])?;
    }

    write_tail(tail, writer)
}

fn write_tail(tail: &[u8], writer: &mut Writer<'_>) -> Result<(), Error> {
    match tail.len() {
        0 => Ok(()),
        2 => {
            let a = digit(tail[0])?;
            let b = digit(tail[1])?;

            if b & LOW_NIBBLE != 0 {
                return Err(Error::InvalidValue);
            }

            writer.put(&[(a << 2) | (b >> 4)])
        }
        3 => {
            let a = digit(tail[0])?;
            let b = digit(tail[1])?;
            let c = digit(tail[2])?;

            if c & 3 != 0 {
                return Err(Error::InvalidValue);
            }

            writer.put(&[(a << 2) | (b >> 4), (b << 4) | (c >> 2)])
        }
        _ => Err(Error::InvalidValue),
    }
}

fn write_filtered(raw: &[u8], effective: usize, writer: &mut Writer<'_>) -> Result<(), Error> {
    let mut group = [0u8; 4];
    let mut filled = 0usize;
    let mut seen = 0usize;

    for &byte in raw {
        if byte == b'=' {
            continue;
        }

        if seen == effective {
            break;
        }

        group[filled] = digit(byte)?;
        filled += 1;
        seen += 1;

        if filled == 4 {
            let packed = (u32::from(group[0]) << 18)
                | (u32::from(group[1]) << 12)
                | (u32::from(group[2]) << 6)
                | u32::from(group[3]);
            writer.put(&[(packed >> 16) as u8, (packed >> 8) as u8, packed as u8])?;
            filled = 0;
        }
    }

    match filled {
        0 => Ok(()),
        2 => writer.put(&[(group[0] << 2) | (group[1] >> 4)]),
        3 => writer.put(&[
            (group[0] << 2) | (group[1] >> 4),
            (group[1] << 4) | (group[2] >> 2),
        ]),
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
