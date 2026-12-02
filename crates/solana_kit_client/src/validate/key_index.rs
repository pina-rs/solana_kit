//! Compact per-object open-addressed duplicate-key index for large JSON objects.

use super::Key;

const LINEAR_KEY_THRESHOLD: usize = 16;
const EMPTY_SLOT: u32 = u32::MAX;
const INITIAL_BUCKETS: usize = 64;
const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;

/// Per-object duplicate tracker that stays zero-allocation for small objects and switches to
/// O(1) open-addressed hashing once an object exceeds `LINEAR_KEY_THRESHOLD` keys.
pub(super) struct ObjectKeyIndex {
    buckets: Vec<u32>,
}

impl ObjectKeyIndex {
    pub(super) const fn new() -> Self {
        Self {
            buckets: Vec::new(),
        }
    }

    /// Checks whether `needle` duplicates an earlier key in `object_keys`, then inserts its index.
    pub(super) fn check_and_record(&mut self, object_keys: &[Key<'_>], needle: &[u8]) -> bool {
        let count = object_keys.len();

        if self.buckets.is_empty() {
            if object_keys.iter().any(|entry| entry.as_bytes() == needle) {
                return true;
            }

            if count + 1 >= LINEAR_KEY_THRESHOLD {
                self.build_table(object_keys, needle);
            }

            return false;
        }

        if self.contains(object_keys, needle) {
            return true;
        }

        self.ensure_capacity(object_keys, count + 1);
        self.insert_slot(fnv1a(needle), count as u32);
        false
    }

    fn build_table(&mut self, object_keys: &[Key<'_>], needle: &[u8]) {
        self.buckets = vec![EMPTY_SLOT; INITIAL_BUCKETS];

        for (index, entry) in object_keys.iter().enumerate() {
            self.insert_slot(fnv1a(entry.as_bytes()), index as u32);
        }

        self.insert_slot(fnv1a(needle), object_keys.len() as u32);
    }

    fn ensure_capacity(&mut self, object_keys: &[Key<'_>], next_count: usize) {
        if next_count * 2 <= self.buckets.len() {
            return;
        }

        let new_len = (self.buckets.len() * 2).max(INITIAL_BUCKETS);
        self.buckets = vec![EMPTY_SLOT; new_len];

        for (index, entry) in object_keys.iter().enumerate() {
            self.insert_slot(fnv1a(entry.as_bytes()), index as u32);
        }
    }

    fn contains(&self, object_keys: &[Key<'_>], needle: &[u8]) -> bool {
        let mask = self.buckets.len() - 1;
        let mut slot = (fnv1a(needle) as usize) & mask;

        loop {
            let entry = self.buckets[slot];

            if entry == EMPTY_SLOT {
                return false;
            }

            if object_keys[entry as usize].as_bytes() == needle {
                return true;
            }

            slot = (slot + 1) & mask;
        }
    }

    fn insert_slot(&mut self, hash: u64, key_index: u32) {
        let mask = self.buckets.len() - 1;
        let mut slot = (hash as usize) & mask;

        while self.buckets[slot] != EMPTY_SLOT {
            slot = (slot + 1) & mask;
        }

        self.buckets[slot] = key_index;
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET_BASIS;

    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }

    hash
}
