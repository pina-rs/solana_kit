//! Slicing-by-4 IEEE CRC-32 with runtime-initialized `OnceLock` lookup tables.

use std::sync::OnceLock;

const CRC32_POLY: u32 = 0xedb8_8320;
const CRC32_INIT: u32 = 0xffff_ffff;
const TABLE_LANES: usize = 4;
const TABLE_ENTRIES: usize = 256;

const BYTE_MASK: u32 = 0xff;
const BITS_PER_BYTE: u32 = 8;
const SHIFT_BYTE_1: u32 = 8;
const SHIFT_BYTE_2: u32 = 16;
const SHIFT_BYTE_3: u32 = 24;

fn crc32_byte_entry(mut crc: u32) -> u32 {
    for _ in 0..BITS_PER_BYTE {
        crc = if (crc & 1) != 0 {
            (crc >> 1) ^ CRC32_POLY
        } else {
            crc >> 1
        };
    }

    crc
}

fn build_tables() -> Box<[[u32; TABLE_ENTRIES]; TABLE_LANES]> {
    let mut tables = Box::new([[0u32; TABLE_ENTRIES]; TABLE_LANES]);

    for (index, slot) in tables[0].iter_mut().enumerate() {
        *slot = crc32_byte_entry(index as u32);
    }

    for lane in 1..TABLE_LANES {
        for entry in 0..TABLE_ENTRIES {
            let prev = tables[lane - 1][entry];
            tables[lane][entry] = tables[0][(prev & BYTE_MASK) as usize] ^ (prev >> BITS_PER_BYTE);
        }
    }

    tables
}

fn crc32_tables() -> &'static [[u32; TABLE_ENTRIES]; TABLE_LANES] {
    static TABLES: OnceLock<Box<[[u32; TABLE_ENTRIES]; TABLE_LANES]>> = OnceLock::new();
    TABLES.get_or_init(build_tables)
}

/// Computes the IEEE 802.3 CRC-32 checksum of `bytes`.
pub(super) fn crc32(bytes: &[u8]) -> u32 {
    let tables = crc32_tables();
    let mut crc = CRC32_INIT;
    let (chunks, remainder) = bytes.as_chunks::<TABLE_LANES>();

    for &chunk in chunks {
        crc ^= u32::from_le_bytes(chunk);
        crc = tables[3][(crc & BYTE_MASK) as usize]
            ^ tables[2][((crc >> SHIFT_BYTE_1) & BYTE_MASK) as usize]
            ^ tables[1][((crc >> SHIFT_BYTE_2) & BYTE_MASK) as usize]
            ^ tables[0][(crc >> SHIFT_BYTE_3) as usize];
    }

    for &byte in remainder {
        crc = tables[0][((crc ^ u32::from(byte)) & BYTE_MASK) as usize] ^ (crc >> BITS_PER_BYTE);
    }

    !crc
}
