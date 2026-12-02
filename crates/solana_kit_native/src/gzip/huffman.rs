//! Canonical RFC 1951 Huffman tables with 9-bit fast lookup and dynamic tree parsing.

use super::{bit_reader::BitReader, invalid};
use solana_kit_client::TransportError;

const FAST_BITS: usize = 9;
const FAST_SIZE: usize = 1 << FAST_BITS;
const FAST_MASK: u64 = (FAST_SIZE as u64) - 1;
const MAX_BITS: usize = 15;
const MAX_SYMBOLS: usize = 288;
const FAST_LEN_SHIFT: u32 = 12;
const FAST_SYM_MASK: u16 = 0x0fff;

const CL_ALPHABET_SIZE: usize = 19;
const CL_ORDER: [usize; CL_ALPHABET_SIZE] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

const FIXED_LIT_RANGE_1: usize = 144;
const FIXED_LIT_RANGE_2: usize = 256;
const FIXED_LIT_RANGE_3: usize = 280;
const FIXED_BITS_7: u8 = 7;
const FIXED_BITS_8: u8 = 8;
const FIXED_BITS_9: u8 = 9;
const FIXED_DIST_COUNT: usize = 32;
const FIXED_DIST_BITS: u8 = 5;

const HLIT_BITS: u32 = 5;
const HLIT_BASE: usize = 257;
const MAX_HLIT: usize = 286;
const HDIST_BITS: u32 = 5;
const HDIST_BASE: usize = 1;
const MAX_HDIST: usize = 32;

const HCLEN_BITS: u32 = 4;
const HCLEN_BASE: usize = 4;
const CL_LEN_BITS: u32 = 3;
const MAX_COMBINED_CODES: usize = MAX_HLIT + MAX_HDIST;
const END_OF_BLOCK_SYM: usize = 256;

const MAX_LITERAL_LEN: u16 = 15;
const REPEAT_PREV_SYM: u16 = 16;
const REPEAT_ZERO_SHORT_SYM: u16 = 17;
const REPEAT_ZERO_LONG_SYM: u16 = 18;

const REPEAT_PREV_BITS: u32 = 2;
const REPEAT_PREV_BASE: usize = 3;
const REPEAT_ZERO_SHORT_BITS: u32 = 3;
const REPEAT_ZERO_SHORT_BASE: usize = 3;
const REPEAT_ZERO_LONG_BITS: u32 = 7;
const REPEAT_ZERO_LONG_BASE: usize = 11;

pub(super) struct HuffTable {
    fast: [u16; FAST_SIZE],
    counts: [u16; MAX_BITS + 1],
    symbols: [u16; MAX_SYMBOLS],
    max_len: u8,
}

impl HuffTable {
    /// Builds a canonical Huffman table and 9-bit fast lookup table from bit lengths.
    fn build(lengths: &[u8]) -> Result<Self, TransportError> {
        let (counts, max_len) = count_code_lengths(lengths)?;

        if max_len == 0 {
            return Ok(Self::empty(counts));
        }

        verify_kraft(&counts)?;
        let (symbols, fast) = populate_tables(lengths, &counts);

        Ok(Self {
            fast,
            counts,
            symbols,
            max_len,
        })
    }

    fn empty(counts: [u16; MAX_BITS + 1]) -> Self {
        Self {
            fast: [0; FAST_SIZE],
            counts,
            symbols: [0; MAX_SYMBOLS],
            max_len: 0,
        }
    }

    #[inline]
    pub(super) fn decode(&self, reader: &mut BitReader<'_>) -> Result<u16, TransportError> {
        if reader.bits < MAX_BITS as u32 {
            reader.fill();
        }

        let entry = self.fast[(reader.buf & FAST_MASK) as usize];
        let len = u32::from(entry >> FAST_LEN_SHIFT);

        if len != 0 && reader.bits >= len {
            reader.buf >>= len;
            reader.bits -= len;

            return Ok(entry & FAST_SYM_MASK);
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

fn count_code_lengths(lengths: &[u8]) -> Result<([u16; MAX_BITS + 1], u8), TransportError> {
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

    Ok((counts, max_len))
}

/// Verifies the Kraft inequality so over-subscribed trees reject cleanly.
fn verify_kraft(counts: &[u16; MAX_BITS + 1]) -> Result<(), TransportError> {
    let mut left = 1i32;

    for &count in &counts[1..=MAX_BITS] {
        left = (left << 1) - i32::from(count);

        if left < 0 {
            return Err(invalid());
        }
    }

    Ok(())
}

fn compute_offsets(counts: &[u16; MAX_BITS + 1]) -> [u16; MAX_BITS + 1] {
    let mut offsets = [0u16; MAX_BITS + 1];

    for bits in 1..MAX_BITS {
        offsets[bits + 1] = offsets[bits] + counts[bits];
    }

    offsets
}

fn compute_first_codes(counts: &[u16; MAX_BITS + 1]) -> [u32; MAX_BITS + 1] {
    let mut next_code = [0u32; MAX_BITS + 1];
    let mut code = 0u32;

    for bits in 1..=MAX_BITS {
        code = (code + u32::from(counts[bits - 1])) << 1;
        next_code[bits] = code;
    }

    next_code
}

fn populate_tables(
    lengths: &[u8],
    counts: &[u16; MAX_BITS + 1],
) -> ([u16; MAX_SYMBOLS], [u16; FAST_SIZE]) {
    let mut offsets = compute_offsets(counts);
    let mut next_code = compute_first_codes(counts);
    let mut symbols = [0u16; MAX_SYMBOLS];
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
            fill_fast_slots(&mut fast, canonical, len, sym as u16);
        }
    }

    (symbols, fast)
}

fn fill_fast_slots(fast: &mut [u16; FAST_SIZE], canonical: u32, len: u8, sym: u16) {
    let bits = usize::from(len);
    let step = 1usize << bits;
    let entry = (u16::from(len) << FAST_LEN_SHIFT) | sym;
    let mut slot = reverse_bits(canonical, bits);

    while slot < FAST_SIZE {
        fast[slot] = entry;
        slot += step;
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

pub(super) fn fixed_tables() -> (HuffTable, HuffTable) {
    let mut lit_lengths = [0u8; MAX_SYMBOLS];
    lit_lengths[..FIXED_LIT_RANGE_1].fill(FIXED_BITS_8);
    lit_lengths[FIXED_LIT_RANGE_1..FIXED_LIT_RANGE_2].fill(FIXED_BITS_9);
    lit_lengths[FIXED_LIT_RANGE_2..FIXED_LIT_RANGE_3].fill(FIXED_BITS_7);
    lit_lengths[FIXED_LIT_RANGE_3..MAX_SYMBOLS].fill(FIXED_BITS_8);

    let dist_lengths = [FIXED_DIST_BITS; FIXED_DIST_COUNT];
    let lit = HuffTable::build(&lit_lengths).expect("static RFC 1951 fixed literal table");
    let dist = HuffTable::build(&dist_lengths).expect("static RFC 1951 fixed distance table");
    (lit, dist)
}

/// Parses dynamic RFC 1951 literal/length and distance Huffman tables from `reader`.
#[inline(never)]
pub(super) fn read_dynamic_tables(
    reader: &mut BitReader<'_>,
) -> Result<(HuffTable, HuffTable), TransportError> {
    let hlit = reader.read_bits(HLIT_BITS)? as usize + HLIT_BASE;
    let hdist = reader.read_bits(HDIST_BITS)? as usize + HDIST_BASE;
    let hclen = reader.read_bits(HCLEN_BITS)? as usize + HCLEN_BASE;

    if hlit > MAX_HLIT || hdist > MAX_HDIST {
        return Err(invalid());
    }

    let cl_table = read_code_length_table(reader, hclen)?;
    let total = hlit + hdist;
    let mut lengths = [0u8; MAX_COMBINED_CODES];
    decode_rle_lengths(reader, &cl_table, &mut lengths[..total])?;

    if lengths[END_OF_BLOCK_SYM] == 0 {
        return Err(invalid());
    }

    let lit = HuffTable::build(&lengths[..hlit])?;
    let dist = HuffTable::build(&lengths[hlit..total])?;
    Ok((lit, dist))
}

fn read_code_length_table(
    reader: &mut BitReader<'_>,
    hclen: usize,
) -> Result<HuffTable, TransportError> {
    let mut cl_lengths = [0u8; CL_ALPHABET_SIZE];

    for &slot in &CL_ORDER[..hclen] {
        cl_lengths[slot] = reader.read_bits(CL_LEN_BITS)? as u8;
    }

    HuffTable::build(&cl_lengths)
}

fn decode_rle_lengths(
    reader: &mut BitReader<'_>,
    cl_table: &HuffTable,
    lengths: &mut [u8],
) -> Result<(), TransportError> {
    let mut pos = 0usize;

    while pos < lengths.len() {
        let sym = cl_table.decode(reader)?;
        let (value, repeat) = decode_rle_run(reader, sym, lengths, pos)?;

        if pos + repeat > lengths.len() {
            return Err(invalid());
        }

        lengths[pos..pos + repeat].fill(value);
        pos += repeat;
    }

    Ok(())
}

fn decode_rle_run(
    reader: &mut BitReader<'_>,
    sym: u16,
    lengths: &[u8],
    pos: usize,
) -> Result<(u8, usize), TransportError> {
    match sym {
        0..=MAX_LITERAL_LEN => Ok((sym as u8, 1)),
        REPEAT_PREV_SYM => {
            let prev = pos
                .checked_sub(1)
                .map(|idx| lengths[idx])
                .ok_or_else(invalid)?;
            let repeat = reader.read_bits(REPEAT_PREV_BITS)? as usize + REPEAT_PREV_BASE;
            Ok((prev, repeat))
        }
        REPEAT_ZERO_SHORT_SYM => {
            let repeat =
                reader.read_bits(REPEAT_ZERO_SHORT_BITS)? as usize + REPEAT_ZERO_SHORT_BASE;
            Ok((0, repeat))
        }
        REPEAT_ZERO_LONG_SYM => {
            let repeat = reader.read_bits(REPEAT_ZERO_LONG_BITS)? as usize + REPEAT_ZERO_LONG_BASE;
            Ok((0, repeat))
        }
        _ => Err(invalid()),
    }
}
