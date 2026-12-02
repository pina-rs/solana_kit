//! Minimum feature-version checks for Wallet Standard capabilities.
//!
//! `@solana/kit` 8.6.0 reports `SOLANA_ERROR__WALLET__FEATURE_VERSION_UNSUPPORTED`
//! when a wallet's advertised feature version is older than the version an app
//! requires. Versions are dotted numeric `major.minor.patch` values. A missing
//! component is zero. A version that is not numeric fails closed.

use alloc::string::String;
use core::fmt;

/// A wallet feature version that does not satisfy the caller's requirement.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeatureVersionMismatch {
    /// Feature identifier the caller asked for.
    pub feature_name: String,
    /// Version the wallet advertised.
    pub actual_version: String,
    /// Minimum version the caller accepts.
    pub required_version: String,
}

impl fmt::Display for FeatureVersionMismatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} supports {}, {} or newer is required",
            self.feature_name, self.actual_version, self.required_version
        )
    }
}

impl core::error::Error for FeatureVersionMismatch {}

/// Accepts `actual_version` when it is the required version or newer.
///
/// # Errors
/// Returns [`FeatureVersionMismatch`] when `actual_version` is older, or when
/// either text is not a dotted numeric version.
pub fn require_feature_version(
    feature_name: &str,
    actual_version: &str,
    required_version: &str,
) -> Result<(), FeatureVersionMismatch> {
    let compatible = parse_version(actual_version)
        .zip(parse_version(required_version))
        .is_some_and(|(actual, required)| actual >= required);

    if compatible {
        Ok(())
    } else {
        Err(FeatureVersionMismatch {
            feature_name: String::from(feature_name),
            actual_version: String::from(actual_version),
            required_version: String::from(required_version),
        })
    }
}

/// Parses up to three numeric components. Further components are rejected.
fn parse_version(text: &str) -> Option<[u64; 3]> {
    let mut parts = [0; 3];
    let mut count = 0;

    for part in text.split('.') {
        if count == 3 || part.is_empty() || part.len() > 20 {
            return None;
        }

        if !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }

        parts[count] = part.parse().ok()?;
        count += 1;
    }

    (count > 0).then_some(parts)
}

#[cfg(test)]
mod tests {
    use super::require_feature_version;

    #[test]
    fn equal_and_newer_versions_pass_and_older_versions_fail() {
        assert!(require_feature_version("solana:signIn", "1.0.0", "1.0.0").is_ok());
        assert!(require_feature_version("solana:signIn", "1.1.0", "1.0.0").is_ok());
        assert!(require_feature_version("solana:signIn", "1", "1.0.0").is_ok());

        let mismatch =
            require_feature_version("solana:signIn", "1.0.0", "1.1.0").expect_err("older feature");
        assert_eq!(mismatch.actual_version, "1.0.0");
        assert_eq!(mismatch.required_version, "1.1.0");
        assert!(require_feature_version("solana:signIn", "v1.0.0", "1.0.0").is_err());
    }
}
