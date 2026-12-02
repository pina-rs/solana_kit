//! Bounded, zero-dependency RFC 1952 gzip + RFC 1951 deflate decompression.

use solana_kit_client::{TransportError, TransportFailureKind as Kind};
use std::sync::OnceLock;

const FAST_BITS: usize = 9;
const FAST_SIZE: usize = 1 << FAST_BITS;
const FAST_MASK: u64 = (FAST_SIZE as u64) - 1;
const MAX_BITS: usize = 15;

const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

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
    if input.len() < 18 {
        return Err(invalid());
    }

    let trailer_isize = u32::from_le_bytes([
        input[input.len() - 4],
        input[input.len() - 3],
        input[input.len() - 2],
        input[input.len() - 1],
    ]) as usize;
    let safe_upper = input.len().saturating_mul(64).min(limit).min(262_144);
    let initial_cap = trailer_isize.min(safe_upper);
    let mut output = Vec::with_capacity(initial_cap);
    let mut pos = 0usize;

    while pos < input.len() {
        pos = decompress_member(input, pos, limit, &mut output)?;
    }

    Ok(output)
}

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

        match btype {
            0 => decode_stored(&mut reader, output, limit)?,
            1 => {
                let (lit, dist) = fixed_tables();
                decode_huffman(&mut reader, &lit, &dist, output, limit)?;
            }
            2 => {
                let (lit, dist) = read_dynamic_tables(&mut reader)?;
                decode_huffman(&mut reader, &lit, &dist, output, limit)?;
            }
            _ => return Err(invalid()),
        }

        if bfinal != 0 {
            break;
        }
    }

    reader.align_byte();
    let trailer_pos = reader.byte_pos();

    if trailer_pos + 8 > input.len() {
        return Err(invalid());
    }

    let expected_crc = u32::from_le_bytes([
        input[trailer_pos],
        input[trailer_pos + 1],
        input[trailer_pos + 2],
        input[trailer_pos + 3],
    ]);
    let expected_isize = u32::from_le_bytes([
        input[trailer_pos + 4],
        input[trailer_pos + 5],
        input[trailer_pos + 6],
        input[trailer_pos + 7],
    ]);

    let member_bytes = &output[member_out_start..];
    let actual_isize = member_bytes.len() as u32;

    if actual_isize != expected_isize || crc32(member_bytes) != expected_crc {
        return Err(invalid());
    }

    Ok(trailer_pos + 8)
}

#[inline(never)]
fn parse_header(input: &[u8], start: usize) -> Result<usize, TransportError> {
    if start + 10 > input.len() {
        return Err(invalid());
    }

    if input[start] != 0x1f || input[start + 1] != 0x8b || input[start + 2] != 8 {
        return Err(invalid());
    }

    let flg = input[start + 3];

    if (flg & 0xe0) != 0 {
        return Err(invalid());
    }

    let mut pos = start + 10;

    if (flg & 0x04) != 0 {
        if pos + 2 > input.len() {
            return Err(invalid());
        }

        let xlen = usize::from(u16::from_le_bytes([input[pos], input[pos + 1]]));
        pos += 2;

        if pos + xlen > input.len() {
            return Err(invalid());
        }

        pos += xlen;
    }

    if (flg & 0x08) != 0 {
        pos = skip_cstr(input, pos)?;
    }

    if (flg & 0x10) != 0 {
        pos = skip_cstr(input, pos)?;
    }

    if (flg & 0x02) != 0 {
        if pos + 2 > input.len() {
            return Err(invalid());
        }

        pos += 2;
    }

    Ok(pos)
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

struct BitReader<'a> {
    src: &'a [u8],
    pos: usize,
    buf: u64,
    bits: u32,
}

impl<'a> BitReader<'a> {
    fn new(src: &'a [u8], pos: usize) -> Self {
        Self {
            src,
            pos,
            buf: 0,
            bits: 0,
        }
    }

    #[inline]
    fn fill(&mut self) {
        if self.pos + 8 <= self.src.len() {
            let chunk = u64::from_le_bytes([
                self.src[self.pos],
                self.src[self.pos + 1],
                self.src[self.pos + 2],
                self.src[self.pos + 3],
                self.src[self.pos + 4],
                self.src[self.pos + 5],
                self.src[self.pos + 6],
                self.src[self.pos + 7],
            ]);
            self.buf |= chunk << self.bits;
            let bytes_consumed = (63 - self.bits) >> 3;
            self.pos += bytes_consumed as usize;
            self.bits += bytes_consumed << 3;

            return;
        }

        while self.bits <= 56 && self.pos < self.src.len() {
            self.buf |= u64::from(self.src[self.pos]) << self.bits;
            self.pos += 1;
            self.bits += 8;
        }
    }

    #[inline]
    fn read_bits(&mut self, count: u32) -> Result<u32, TransportError> {
        if self.bits < count {
            self.fill();

            if self.bits < count {
                return Err(invalid());
            }
        }

        let mask = (1u64 << count) - 1;
        let value = (self.buf & mask) as u32;
        self.buf >>= count;
        self.bits -= count;
        Ok(value)
    }

    fn align_byte(&mut self) {
        let drop = self.bits & 7;
        self.buf >>= drop;
        self.bits -= drop;
    }

    fn byte_pos(&self) -> usize {
        self.pos - (self.bits as usize / 8)
    }

    fn read_aligned_slice(&mut self, len: usize) -> Result<&'a [u8], TransportError> {
        self.align_byte();
        let start = self.byte_pos();
        let end = start.checked_add(len).ok_or_else(invalid)?;

        if end > self.src.len() {
            return Err(invalid());
        }

        self.pos = end;
        self.buf = 0;
        self.bits = 0;
        Ok(&self.src[start..end])
    }
}

struct HuffTable {
    fast: [u16; FAST_SIZE],
    counts: [u16; MAX_BITS + 1],
    symbols: [u16; 288],
    max_len: u8,
}

impl HuffTable {
    fn build(lengths: &[u8]) -> Result<Self, TransportError> {
        let mut counts = [0u16; MAX_BITS + 1];
        let mut max_len = 0u8;

        for &len in lengths {
            if usize::from(len) > MAX_BITS {
                return Err(invalid());
            }

            if len > 0 {
                counts[usize::from(len)] += 1;
                max_len = max_len.max(len);
            }
        }

        if max_len == 0 {
            return Ok(Self {
                fast: [0; FAST_SIZE],
                counts,
                symbols: [0; 288],
                max_len: 0,
            });
        }

        // Verify Kraft inequality (not over-subscribed).
        let mut left = 1i32;

        for &count in &counts[1..=MAX_BITS] {
            left = (left << 1) - i32::from(count);

            if left < 0 {
                return Err(invalid());
            }
        }

        let mut offsets = [0u16; MAX_BITS + 1];

        for bits in 1..MAX_BITS {
            offsets[bits + 1] = offsets[bits] + counts[bits];
        }

        let mut symbols = [0u16; 288];
        let mut next_code = [0u32; MAX_BITS + 1];
        let mut code = 0u32;

        for bits in 1..=MAX_BITS {
            code = (code + u32::from(counts[bits - 1])) << 1;
            next_code[bits] = code;
        }

        let mut fast = [0u16; FAST_SIZE];

        for (sym, &len) in lengths.iter().enumerate() {
            if len == 0 {
                continue;
            }

            let bits = usize::from(len);
            let idx = usize::from(offsets[bits]);
            offsets[bits] += 1;
            symbols[idx] = sym as u16;

            let canonical = next_code[bits];
            next_code[bits] += 1;

            if bits <= FAST_BITS {
                let rev = reverse_bits(canonical, bits);
                let step = 1usize << bits;
                let entry = ((len as u16) << 12) | (sym as u16);
                let mut slot = rev;

                while slot < FAST_SIZE {
                    fast[slot] = entry;
                    slot += step;
                }
            }
        }

        Ok(Self {
            fast,
            counts,
            symbols,
            max_len,
        })
    }

    #[inline]
    fn decode(&self, reader: &mut BitReader<'_>) -> Result<u16, TransportError> {
        if reader.bits < MAX_BITS as u32 {
            reader.fill();
        }

        let entry = self.fast[(reader.buf & FAST_MASK) as usize];
        let len = u32::from(entry >> 12);

        if len != 0 && reader.bits >= len {
            reader.buf >>= len;
            reader.bits -= len;

            return Ok(entry & 0x0fff);
        }

        self.decode_slow(reader)
    }

    #[cold]
    fn decode_slow(&self, reader: &mut BitReader<'_>) -> Result<u16, TransportError> {
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0usize;

        for len in 1..=usize::from(self.max_len) {
            code |= reader.read_bits(1)? as i32;
            let count = i32::from(self.counts[len]);

            if code - count < first {
                return Ok(self.symbols[index + (code - first) as usize]);
            }

            index += count as usize;
            first = (first + count) << 1;
            code <<= 1;
        }

        Err(invalid())
    }
}

fn reverse_bits(mut value: u32, bits: usize) -> usize {
    let mut result = 0usize;

    for _ in 0..bits {
        result = (result << 1) | ((value & 1) as usize);
        value >>= 1;
    }

    result
}

fn fixed_tables() -> (HuffTable, HuffTable) {
    let mut lit_lengths = [0u8; 288];
    lit_lengths[..144].fill(8);
    lit_lengths[144..256].fill(9);
    lit_lengths[256..280].fill(7);
    lit_lengths[280..288].fill(8);

    let dist_lengths = [5u8; 32];
    let lit = HuffTable::build(&lit_lengths).expect("static RFC 1951 fixed literal table");
    let dist = HuffTable::build(&dist_lengths).expect("static RFC 1951 fixed distance table");
    (lit, dist)
}

#[inline(never)]
fn read_dynamic_tables(
    reader: &mut BitReader<'_>,
) -> Result<(HuffTable, HuffTable), TransportError> {
    let hlit = reader.read_bits(5)? as usize + 257;
    let hdist = reader.read_bits(5)? as usize + 1;
    let hclen = reader.read_bits(4)? as usize + 4;

    if hlit > 286 || hdist > 30 {
        return Err(invalid());
    }

    let mut cl_lengths = [0u8; 19];

    for &slot in &CL_ORDER[..hclen] {
        cl_lengths[slot] = reader.read_bits(3)? as u8;
    }

    let cl_table = HuffTable::build(&cl_lengths)?;
    let total = hlit + hdist;
    let mut lengths = [0u8; 316];
    let mut i = 0usize;

    while i < total {
        let sym = cl_table.decode(reader)?;

        match sym {
            0..=15 => {
                lengths[i] = sym as u8;
                i += 1;
            }
            16 => {
                if i == 0 {
                    return Err(invalid());
                }

                let repeat = reader.read_bits(2)? as usize + 3;
                let prev = lengths[i - 1];

                if i + repeat > total {
                    return Err(invalid());
                }

                lengths[i..i + repeat].fill(prev);
                i += repeat;
            }
            17 => {
                let repeat = reader.read_bits(3)? as usize + 3;

                if i + repeat > total {
                    return Err(invalid());
                }

                lengths[i..i + repeat].fill(0);
                i += repeat;
            }
            18 => {
                let repeat = reader.read_bits(7)? as usize + 11;

                if i + repeat > total {
                    return Err(invalid());
                }

                lengths[i..i + repeat].fill(0);
                i += repeat;
            }
            _ => return Err(invalid()),
        }
    }

    if lengths[256] == 0 {
        return Err(invalid());
    }

    let lit = HuffTable::build(&lengths[..hlit])?;
    let dist = HuffTable::build(&lengths[hlit..total])?;
    Ok((lit, dist))
}

fn decode_stored(
    reader: &mut BitReader<'_>,
    output: &mut Vec<u8>,
    limit: usize,
) -> Result<(), TransportError> {
    let header = reader.read_aligned_slice(4)?;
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

fn decode_huffman(
    reader: &mut BitReader<'_>,
    lit_table: &HuffTable,
    dist_table: &HuffTable,
    output: &mut Vec<u8>,
    limit: usize,
) -> Result<(), TransportError> {
    loop {
        let sym = lit_table.decode(reader)?;

        if sym < 256 {
            if output.len() >= limit {
                return Err(TransportError::new(Kind::BodyLimit));
            }

            output.push(sym as u8);

            continue;
        }

        if sym == 256 {
            return Ok(());
        }

        let len_idx = usize::from(sym - 257);

        if len_idx >= LEN_BASE.len() {
            return Err(invalid());
        }

        let extra_len = u32::from(LEN_EXTRA[len_idx]);
        let length = usize::from(LEN_BASE[len_idx])
            + if extra_len > 0 {
                reader.read_bits(extra_len)? as usize
            } else {
                0
            };

        let dist_sym = usize::from(dist_table.decode(reader)?);

        if dist_sym >= DIST_BASE.len() {
            return Err(invalid());
        }

        let extra_dist = u32::from(DIST_EXTRA[dist_sym]);
        let distance = usize::from(DIST_BASE[dist_sym])
            + if extra_dist > 0 {
                reader.read_bits(extra_dist)? as usize
            } else {
                0
            };

        if distance == 0 || distance > output.len() {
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
            let mut remaining = length;

            while remaining > 0 {
                let avail = output.len() - start;
                let step = avail.min(remaining);
                output.extend_from_within(start..start + step);
                remaining -= step;
            }
        }
    }
}

fn crc32_tables() -> &'static [[u32; 256]; 4] {
    static TABLES: OnceLock<Box<[[u32; 256]; 4]>> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut tables = Box::new([[0u32; 256]; 4]);

        for (i, slot) in tables[0].iter_mut().enumerate() {
            let mut crc = i as u32;

            for _ in 0..8 {
                crc = if (crc & 1) != 0 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }

            *slot = crc;
        }

        for t in 1..4 {
            for j in 0..256 {
                let prev = tables[t - 1][j];
                tables[t][j] = tables[0][(prev & 0xff) as usize] ^ (prev >> 8);
            }
        }

        tables
    })
}

fn crc32(bytes: &[u8]) -> u32 {
    let tables = crc32_tables();
    let mut crc = 0xffff_ffffu32;
    let (chunks, remainder) = bytes.as_chunks::<4>();

    for &chunk in chunks {
        crc ^= u32::from_le_bytes(chunk);
        crc = tables[3][(crc & 0xff) as usize]
            ^ tables[2][((crc >> 8) & 0xff) as usize]
            ^ tables[1][((crc >> 16) & 0xff) as usize]
            ^ tables[0][(crc >> 24) as usize];
    }

    for &byte in remainder {
        crc = tables[0][((crc ^ u32::from(byte)) & 0xff) as usize] ^ (crc >> 8);
    }

    !crc
}

fn invalid() -> TransportError {
    TransportError::new(Kind::InvalidResponse)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::process::{Command, Stdio};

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

        let mut large = Vec::with_capacity(65_536);
        for i in 0..1024usize {
            large.extend_from_slice(
                format!("{{\"slot\":{i},\"data\":\"AAAAAAAAAAAAAAAAAAAA\"}},").as_bytes(),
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
            0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255,  // RFC 1952 header
            0x01, // BFINAL=1, BTYPE=00 (stored)
        ];
        gz_stored.extend_from_slice(&len.to_le_bytes());
        gz_stored.extend_from_slice(&nlen.to_le_bytes());
        gz_stored.extend_from_slice(payload);
        gz_stored.extend_from_slice(&crc32(payload).to_le_bytes());
        gz_stored.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        assert_eq!(decompress(&gz_stored, 1024).unwrap(), payload);

        let mut concat = system_gzip(b"first-part-", "-9");
        concat.extend_from_slice(&system_gzip(b"second-part", "-9"));
        assert_eq!(
            decompress(&concat, 1024).unwrap(),
            b"first-part-second-part"
        );
    }

    #[test]
    fn rejects_corrupt_crc_truncated_and_zip_bomb_before_allocating() {
        let mut gz = system_gzip(b"integrity check payload", "-6");
        let last = gz.len() - 1;
        gz[last] ^= 0xff;
        assert_eq!(
            decompress(&gz, 1024).unwrap_err().kind,
            Kind::InvalidResponse
        );

        let truncated = &gz[..gz.len() - 4];
        assert_eq!(
            decompress(truncated, 1024).unwrap_err().kind,
            Kind::InvalidResponse
        );

        let bomb = system_gzip(&vec![b'A'; 128 * 1024], "-9");
        assert!(bomb.len() < 1024);
        assert_eq!(decompress(&bomb, 4096).unwrap_err().kind, Kind::BodyLimit);
    }
}
