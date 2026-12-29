//! Caller budgets are validated before storage, source reads or network effects.

use super::Error;
use solana_kit_client::rest::Budgets;

const MAX_MEDIA_BYTES: usize = 64 * 1024 * 1024;

/// Explicit bounds for a whole invocation in the caller Clock's namespace.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Absolute deadline covering I/O, decoding, hashing and durable writes.
    pub deadline: u64,
    /// Maximum ingestion GET attempts; must be nonzero.
    pub max_polls: usize,
    /// Milliseconds between unsuccessful ingestion polls.
    pub poll_interval_ms: u64,
    /// Maximum local APK bytes, from 1 through [`Limits::MAX_APK_BYTES`].
    pub source_bytes: usize,
    /// Maximum decoded bytes per media file; nonzero and at most 64 MiB.
    pub media_bytes: usize,
    /// Maximum icon/preview/banner/feature-graphic items before fetching any media.
    pub media_items: usize,
    /// Checkpoint encode/decode budgets, including unknown-field rejection.
    pub snapshot: Budgets,
    /// Final typed metadata document serialization budgets.
    pub metadata: Budgets,
}

impl Limits {
    /// Inclusive upper bound for a local APK read and its binary PUT (256 MiB).
    pub const MAX_APK_BYTES: usize = 256 * 1024 * 1024;

    pub(super) fn validate(self) -> Result<(), Error> {
        if self.max_polls == 0
            || self.media_items == 0
            || !(1..=Self::MAX_APK_BYTES).contains(&self.source_bytes)
            || !(1..=MAX_MEDIA_BYTES).contains(&self.media_bytes)
        {
            return Err(Error::Invalid("invalid workflow limits"));
        }

        Ok(())
    }
}

/// Per-invocation local storage identity and caller-issued metadata timestamp.
pub struct Options {
    /// Caller-approved local checkpoint key; never sent in portal request fields.
    pub snapshot_key: String,
    /// Exact UTC ISO-8601 timestamp used for release_details.updated_on.
    pub updated_on: String,
    /// Explicit operation and allocation limits.
    pub limits: Limits,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_apk_and_media_have_independent_inclusive_limits() {
        let limits = Limits {
            deadline: 1,
            max_polls: 1,
            poll_interval_ms: 0,
            source_bytes: 256 * 1024 * 1024,
            media_bytes: 64 * 1024 * 1024,
            media_items: 1,
            snapshot: Budgets::default(),
            metadata: Budgets::default(),
        };
        assert!(limits.validate().is_ok());

        for source_bytes in [0, limits.source_bytes + 1] {
            let invalid = Limits {
                source_bytes,
                ..limits
            };
            assert!(invalid.validate().is_err());
        }

        for media_bytes in [0, limits.media_bytes + 1] {
            let invalid = Limits {
                media_bytes,
                ..limits
            };
            assert!(invalid.validate().is_err());
        }
    }
}
