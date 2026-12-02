//! Bounded, zero-dependency RFC 1952 gzip + RFC 1951 deflate decompression.

mod bit_reader;
mod crc32;
mod huffman;

use bit_reader::BitReader;
use crc32::crc32;
use huffman::{HuffTable, fixed_tables, read_dynamic_tables};
use solana_kit_client::{TransportError, TransportFailureKind as Kind};

const MIN_GZIP_BYTES: usize = 18;
const GZIP_HEADER_LEN: usize = 10;
const GZIP_TRAILER_LEN: usize = 8;
const TRAILER_FIELD_LEN: usize = 4;
const GZIP_ID1: u8 = 0x1f;
const GZIP_ID2: u8 = 0x8b;
const GZIP_METHOD_DEFLATE: u8 = 8;

const FLG_FHCRC: u8 = 0x02;
const FLG_FEXTRA: u8 = 0x04;
const FLG_FNAME: u8 = 0x08;
const FLG_FCOMMENT: u8 = 0x10;
const FLG_RESERVED: u8 = 0xe0;
const EXTRA_LEN_BYTES: usize = 2;
const HEADER_CRC_LEN: usize = 2;

const MAX_INITIAL_ALLOC: usize = 262_144;
const ESTIMATED_EXPANSION_FACTOR: usize = 64;

const STORED_HEADER_LEN: usize = 4;
const END_OF_BLOCK: u16 = 256;
const FIRST_LENGTH_SYM: u16 = 257;

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];

const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];

const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];

const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

/// Decompresses one or more concatenated RFC 1952 gzip members, enforcing `limit`
/// before writing any output bytes so compressed bombs cannot exhaust memory.
#[inline(never)]
pub(crate) fn decompress(input: &[u8], limit: usize) -> Result<Vec<u8>, TransportError> {
    if input.len() < MIN_GZIP_BYTES {
        return Err(invalid());
    }

    let trailer_bytes = input
        .last_chunk::<TRAILER_FIELD_LEN>()
        .ok_or_else(invalid)?;
    let trailer_isize = u32::from_le_bytes(*trailer_bytes) as usize;
    let safe_upper = input
        .len()
        .saturating_mul(ESTIMATED_EXPANSION_FACTOR)
        .min(limit)
        .min(MAX_INITIAL_ALLOC);
    let mut output = Vec::with_capacity(trailer_isize.min(safe_upper));
    let mut pos = 0usize;

    while pos < input.len() {
        pos = decompress_member(input, pos, limit, &mut output)?;
    }

    Ok(output)
}

/// Decompresses a single RFC 1952 member and verifies its CRC-32 and ISIZE trailer.
fn decompress_member(
    input: &[u8],
    start: usize,
    limit: usize,
    output: &mut Vec<u8>,
) -> Result<usize, TransportError> {
    let header_end = parse_header(input, start)?;
    let member_out_start = output.len();
    let mut reader = BitReader::new(input, header_end);

    loop {
        let bfinal = reader.read_bits(1)?;
        let btype = reader.read_bits(2)?;
        decode_block(&mut reader, btype, output, member_out_start, limit)?;

        if bfinal != 0 {
            break;
        }
    }

    reader.align_byte();
    verify_trailer(input, reader.byte_pos(), &output[member_out_start..])
}

fn decode_block(
    reader: &mut BitReader<'_>,
    btype: u32,
    output: &mut Vec<u8>,
    member_out_start: usize,
    limit: usize,
) -> Result<(), TransportError> {
    match btype {
        0 => decode_stored(reader, output, limit),
        1 => {
            let (lit, dist) = fixed_tables();
            decode_huffman(reader, &lit, &dist, output, member_out_start, limit)
        }
        2 => {
            let (lit, dist) = read_dynamic_tables(reader)?;
            decode_huffman(reader, &lit, &dist, output, member_out_start, limit)
        }
        _ => Err(invalid()),
    }
}

fn verify_trailer(
    input: &[u8],
    trailer_pos: usize,
    member_bytes: &[u8],
) -> Result<usize, TransportError> {
    let end = trailer_pos
        .checked_add(GZIP_TRAILER_LEN)
        .ok_or_else(invalid)?;
    let trailer = input.get(trailer_pos..end).ok_or_else(invalid)?;
    let (crc_bytes, isize_bytes) = trailer.split_at(TRAILER_FIELD_LEN);
    let expected_crc = u32::from_le_bytes(crc_bytes.try_into().map_err(|_| invalid())?);
    let expected_isize = u32::from_le_bytes(isize_bytes.try_into().map_err(|_| invalid())?);
    let actual_isize = member_bytes.len() as u32;

    if actual_isize != expected_isize || crc32(member_bytes) != expected_crc {
        return Err(invalid());
    }

    Ok(end)
}

/// Validates the RFC 1952 member header and returns the byte offset of the deflate stream.
#[inline(never)]
fn parse_header(input: &[u8], start: usize) -> Result<usize, TransportError> {
    let header_end = start.checked_add(GZIP_HEADER_LEN).ok_or_else(invalid)?;
    let header = input.get(start..header_end).ok_or_else(invalid)?;

    if header[0] != GZIP_ID1 || header[1] != GZIP_ID2 || header[2] != GZIP_METHOD_DEFLATE {
        return Err(invalid());
    }

    let flags = header[3];

    if (flags & FLG_RESERVED) != 0 {
        return Err(invalid());
    }

    skip_optional_header_fields(input, header_end, flags)
}

fn skip_optional_header_fields(
    input: &[u8],
    mut pos: usize,
    flags: u8,
) -> Result<usize, TransportError> {
    if (flags & FLG_FEXTRA) != 0 {
        pos = skip_extra_field(input, pos)?;
    }

    if (flags & FLG_FNAME) != 0 {
        pos = skip_cstr(input, pos)?;
    }

    if (flags & FLG_FCOMMENT) != 0 {
        pos = skip_cstr(input, pos)?;
    }

    if (flags & FLG_FHCRC) != 0 {
        pos = skip_fixed_bytes(input, pos, HEADER_CRC_LEN)?;
    }

    Ok(pos)
}

fn skip_extra_field(input: &[u8], pos: usize) -> Result<usize, TransportError> {
    let len_end = pos.checked_add(EXTRA_LEN_BYTES).ok_or_else(invalid)?;
    let len_bytes = input.get(pos..len_end).ok_or_else(invalid)?;
    let xlen = usize::from(u16::from_le_bytes([len_bytes[0], len_bytes[1]]));
    skip_fixed_bytes(input, len_end, xlen)
}

fn skip_fixed_bytes(input: &[u8], pos: usize, len: usize) -> Result<usize, TransportError> {
    let end = pos.checked_add(len).ok_or_else(invalid)?;

    if end > input.len() {
        return Err(invalid());
    }

    Ok(end)
}

fn skip_cstr(input: &[u8], mut pos: usize) -> Result<usize, TransportError> {
    while pos < input.len() {
        let byte = input[pos];
        pos += 1;

        if byte == 0 {
            return Ok(pos);
        }
    }

    Err(invalid())
}

fn decode_stored(
    reader: &mut BitReader<'_>,
    output: &mut Vec<u8>,
    limit: usize,
) -> Result<(), TransportError> {
    let header = reader.read_aligned_slice(STORED_HEADER_LEN)?;
    let len = u16::from_le_bytes([header[0], header[1]]);
    let nlen = u16::from_le_bytes([header[2], header[3]]);

    if len != !nlen {
        return Err(invalid());
    }

    let count = usize::from(len);

    if count > limit.saturating_sub(output.len()) {
        return Err(TransportError::new(Kind::BodyLimit));
    }

    let data = reader.read_aligned_slice(count)?;
    output
        .try_reserve(count)
        .map_err(|error| TransportError::with_source(Kind::BodyLimit, error))?;
    output.extend_from_slice(data);
    Ok(())
}

/// Decodes a Huffman-coded deflate block into `output` while enforcing `limit`.
fn decode_huffman(
    reader: &mut BitReader<'_>,
    lit_table: &HuffTable,
    dist_table: &HuffTable,
    output: &mut Vec<u8>,
    member_out_start: usize,
    limit: usize,
) -> Result<(), TransportError> {
    loop {
        let sym = lit_table.decode(reader)?;

        if sym < END_OF_BLOCK {
            push_literal(output, sym as u8, limit)?;

            continue;
        }

        if sym == END_OF_BLOCK {
            return Ok(());
        }

        let length = read_match_length(reader, sym)?;
        let distance = read_match_distance(reader, dist_table)?;
        copy_match(output, member_out_start, distance, length, limit)?;
    }
}

#[inline]
fn push_literal(output: &mut Vec<u8>, byte: u8, limit: usize) -> Result<(), TransportError> {
    if output.len() >= limit {
        return Err(TransportError::new(Kind::BodyLimit));
    }

    output.push(byte);
    Ok(())
}

#[inline]
fn read_match_length(reader: &mut BitReader<'_>, sym: u16) -> Result<usize, TransportError> {
    let len_idx = usize::from(sym - FIRST_LENGTH_SYM);

    if len_idx >= LEN_BASE.len() {
        return Err(invalid());
    }

    let extra = read_optional_extra(reader, LEN_EXTRA[len_idx])?;
    Ok(usize::from(LEN_BASE[len_idx]) + extra)
}

#[inline]
fn read_match_distance(
    reader: &mut BitReader<'_>,
    dist_table: &HuffTable,
) -> Result<usize, TransportError> {
    let dist_sym = usize::from(dist_table.decode(reader)?);

    if dist_sym >= DIST_BASE.len() {
        return Err(invalid());
    }

    let extra = read_optional_extra(reader, DIST_EXTRA[dist_sym])?;
    Ok(usize::from(DIST_BASE[dist_sym]) + extra)
}

#[inline]
fn read_optional_extra(
    reader: &mut BitReader<'_>,
    extra_bits: u8,
) -> Result<usize, TransportError> {
    let bits = u32::from(extra_bits);

    if bits == 0 {
        return Ok(0);
    }

    Ok(reader.read_bits(bits)? as usize)
}

/// Copies an LZ77 back-reference match into `output`, fast-pathing non-overlapping and RLE runs.
#[inline]
fn copy_match(
    output: &mut Vec<u8>,
    member_out_start: usize,
    distance: usize,
    length: usize,
    limit: usize,
) -> Result<(), TransportError> {
    if distance == 0 || distance > output.len() - member_out_start {
        return Err(invalid());
    }

    if length > limit.saturating_sub(output.len()) {
        return Err(TransportError::new(Kind::BodyLimit));
    }

    output
        .try_reserve(length)
        .map_err(|error| TransportError::with_source(Kind::BodyLimit, error))?;

    let start = output.len() - distance;

    if distance >= length {
        output.extend_from_within(start..start + length);
    } else if distance == 1 {
        let byte = output[start];
        output.resize(output.len() + length, byte);
    } else {
        copy_overlapping(output, start, length);
    }

    Ok(())
}

fn copy_overlapping(output: &mut Vec<u8>, start: usize, mut remaining: usize) {
    while remaining > 0 {
        let avail = output.len() - start;
        let step = avail.min(remaining);
        output.extend_from_within(start..start + step);
        remaining -= step;
    }
}

fn invalid() -> TransportError {
    TransportError::new(Kind::InvalidResponse)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::process::{Command, Stdio};

    const LARGE_CAPACITY: usize = 65_536;
    const TEST_LIMIT: usize = 1024;

    fn system_gzip(input: &[u8], level: &str) -> Vec<u8> {
        let mut child = Command::new("gzip")
            .args([level, "-c"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("gzip binary available in test env");
        child.stdin.take().unwrap().write_all(input).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        output.stdout
    }

    #[test]
    fn roundtrips_empty_small_and_large_payloads() {
        let empty = system_gzip(b"", "-6");
        assert_eq!(decompress(&empty, 0).unwrap(), b"");

        let small =
            b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"context\":{\"slot\":1},\"value\":42}}";
        let gz_small = system_gzip(small, "-9");
        assert_eq!(decompress(&gz_small, small.len()).unwrap(), small);
        assert_eq!(
            decompress(&gz_small, small.len() - 1).unwrap_err().kind,
            Kind::BodyLimit
        );

        let mut large = Vec::with_capacity(LARGE_CAPACITY);

        for index in 0..TEST_LIMIT {
            large.extend_from_slice(
                format!("{{\"slot\":{index},\"data\":\"AAAAAAAAAAAAAAAAAAAA\"}},").as_bytes(),
            );
        }

        let gz_large = system_gzip(&large, "-6");
        assert!(gz_large.len() < large.len() / 5);
        assert_eq!(decompress(&gz_large, large.len()).unwrap(), large);
    }

    #[test]
    fn supports_stored_blocks_and_concatenated_members() {
        let payload = b"hello stored deflate world";
        let len = payload.len() as u16;
        let nlen = !len;
        let mut gz_stored = vec![
            GZIP_ID1,
            GZIP_ID2,
            GZIP_METHOD_DEFLATE,
            0,
            0,
            0,
            0,
            0,
            0,
            255,  // RFC 1952 header
            0x01, // BFINAL=1, BTYPE=00 (stored)
        ];

        gz_stored.extend_from_slice(&len.to_le_bytes());
        gz_stored.extend_from_slice(&nlen.to_le_bytes());
        gz_stored.extend_from_slice(payload);
        gz_stored.extend_from_slice(&crc32(payload).to_le_bytes());
        gz_stored.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        assert_eq!(decompress(&gz_stored, TEST_LIMIT).unwrap(), payload);

        let mut concat = system_gzip(b"first-part-", "-9");
        concat.extend_from_slice(&system_gzip(b"second-part", "-9"));
        assert_eq!(
            decompress(&concat, TEST_LIMIT).unwrap(),
            b"first-part-second-part"
        );
    }

    #[test]
    fn rejects_corrupt_crc_truncated_and_zip_bomb_before_allocating() {
        let mut bad_crc = system_gzip(b"integrity check payload", "-6");
        let crc_byte = bad_crc.len() - GZIP_TRAILER_LEN;
        bad_crc[crc_byte] ^= 0xff;
        assert_eq!(
            decompress(&bad_crc, TEST_LIMIT).unwrap_err().kind,
            Kind::InvalidResponse
        );

        let truncated = &bad_crc[..bad_crc.len() - TRAILER_FIELD_LEN];
        assert_eq!(
            decompress(truncated, TEST_LIMIT).unwrap_err().kind,
            Kind::InvalidResponse
        );

        let bomb = system_gzip(&vec![b'A'; 128 * TEST_LIMIT], "-9");
        assert!(bomb.len() < TEST_LIMIT);
        assert_eq!(decompress(&bomb, 4096).unwrap_err().kind, Kind::BodyLimit);
    }
}
