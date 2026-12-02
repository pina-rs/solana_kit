//! LSB-first deflate bit reader with 64-bit buffer refill.

use super::invalid;
use solana_kit_client::TransportError;

const U64_BYTES: usize = 8;
const MAX_BUFFERED_BIT_INDEX: u32 = 63;
const REFILL_THRESHOLD_BITS: u32 = 56;
const BITS_PER_BYTE: u32 = 8;
const BYTE_SHIFT: u32 = 3;
const BYTE_BIT_MASK: u32 = 7;

pub(super) struct BitReader<'a> {
    src: &'a [u8],
    pos: usize,
    pub(super) buf: u64,
    pub(super) bits: u32,
}

impl<'a> BitReader<'a> {
    pub(super) fn new(src: &'a [u8], pos: usize) -> Self {
        Self {
            src,
            pos,
            buf: 0,
            bits: 0,
        }
    }

    #[inline]
    pub(super) fn fill(&mut self) {
        if let Some(&chunk) = self.src[self.pos..].first_chunk::<U64_BYTES>() {
            self.buf |= u64::from_le_bytes(chunk) << self.bits;
            let bytes_consumed = (MAX_BUFFERED_BIT_INDEX - self.bits) >> BYTE_SHIFT;
            self.pos += bytes_consumed as usize;
            self.bits += bytes_consumed << BYTE_SHIFT;

            return;
        }

        while self.bits <= REFILL_THRESHOLD_BITS && self.pos < self.src.len() {
            self.buf |= u64::from(self.src[self.pos]) << self.bits;
            self.pos += 1;
            self.bits += BITS_PER_BYTE;
        }
    }

    #[inline]
    pub(super) fn read_bits(&mut self, count: u32) -> Result<u32, TransportError> {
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

    pub(super) fn align_byte(&mut self) {
        let drop = self.bits & BYTE_BIT_MASK;
        self.buf >>= drop;
        self.bits -= drop;
    }

    pub(super) fn byte_pos(&self) -> usize {
        self.pos - (self.bits as usize / BITS_PER_BYTE as usize)
    }

    pub(super) fn read_aligned_slice(&mut self, len: usize) -> Result<&'a [u8], TransportError> {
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
