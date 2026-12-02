//! Locale-independent address text collation from the pinned client contract.

use core::cmp::Ordering;

use crate::{Address, encoding};

const MAX_ADDRESS_BASE58: usize = 44;

const RANK: [u8; 128] = {
    let mut table = [0u8; 128];
    let mut byte = 0usize;

    while byte < 128 {
        if byte >= b'0' as usize && byte <= b'9' as usize {
            table[byte] = (byte - b'0' as usize) as u8;
        } else if byte >= b'a' as usize && byte <= b'z' as usize {
            table[byte] = ((byte - b'a' as usize) * 2 + 10) as u8;
        } else if byte >= b'A' as usize && byte <= b'Z' as usize {
            table[byte] = ((byte - b'A' as usize) * 2 + 11) as u8;
        }

        byte += 1;
    }

    table
};

/// Stack-allocated collation key for an address without heap allocation.
#[derive(Clone, Copy, Eq, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub(crate) struct CollationKey {
    ranks: [u8; MAX_ADDRESS_BASE58],
    len: u8,
}

impl Ord for CollationKey {
    fn cmp(&self, other: &Self) -> Ordering {
        self.ranks[..usize::from(self.len)].cmp(&other.ranks[..usize::from(other.len)])
    }
}

impl PartialOrd for CollationKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Compares canonical address text with digits first and lowercase before the
/// matching uppercase letter. Prefixes sort before their longer extensions.
///
/// This is distinct from `Address`'s byte-wise `Ord`. It encodes on the stack
/// and requires no allocation, locale, JavaScript, or host collator.
#[must_use]
pub fn compare_addresses(left: &Address, right: &Address) -> Ordering {
    if left == right {
        return Ordering::Equal;
    }

    sort_key(*left).cmp(&sort_key(*right))
}

pub(crate) fn sort_key(address: Address) -> CollationKey {
    let mut ranks = [0u8; MAX_ADDRESS_BASE58];
    let len = encoding::encode_fixed(address.as_bytes(), &mut ranks);

    for byte in &mut ranks[..len] {
        *byte = RANK[usize::from(*byte)];
    }

    CollationKey {
        ranks,
        len: len as u8,
    }
}
