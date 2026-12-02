//! Deterministic cryptography without entropy sources or host imports.

mod pda;

use core::fmt;

mod backup;
mod grind;
mod small_order;

pub use backup::{Entropy, ExportableKeypair, KeypairBackup};
pub use grind::{
    GrindBudget, GrindError, GrindPattern, GrindPatternError, grind_keypairs, grind_keypairs_with,
};

use ed25519_dalek::Signer;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::{Address, Hash, Signature};

pub use pda::{
    MAX_SEED_LENGTH, MAX_SEEDS, PdaError, ProgramDerivedAddress, create_address_with_seed,
    create_program_address, find_program_address, is_on_curve,
};

/// Computes SHA-256 over the concatenation of the supplied byte slices.
#[must_use]
pub fn hash(slices: &[&[u8]]) -> Hash {
    let mut hasher = Sha256::new();

    for slice in slices {
        hasher.update(slice);
    }

    Hash::from_bytes(hasher.finalize().into())
}

/// A deterministic Ed25519 signer that zeroizes its owned secret on drop.
///
/// This type intentionally has no secret-export or `Debug` implementation.
/// Supplying a seed requires no host entropy; protecting and erasing the caller's
/// seed storage remains the caller's responsibility.
pub struct Keypair(ed25519_dalek::SigningKey);

impl Keypair {
    /// Derives an Ed25519 keypair from a caller-owned 32-byte seed.
    #[must_use]
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        Self(ed25519_dalek::SigningKey::from_bytes(seed))
    }

    /// Imports a caller-owned 64-byte keypair: seed followed by Ed25519 public key.
    ///
    /// The public half must exactly match the key derived from the first 32 bytes.
    /// The input is unchanged; protecting and erasing it remains the caller's
    /// responsibility. The owned signer has the same zeroizing, non-exporting
    /// contract as [`Self::from_seed`].
    ///
    /// # Errors
    /// Returns [`KeypairImportError::InvalidLength`] unless the input is exactly
    /// 64 bytes, or [`KeypairImportError::PublicKeyMismatch`] if the public half
    /// is invalid or differs from the seed-derived public key.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, KeypairImportError> {
        let bytes: &[u8; 64] = bytes
            .try_into()
            .map_err(|_| KeypairImportError::InvalidLength {
                actual: bytes.len(),
            })?;

        ed25519_dalek::SigningKey::from_keypair_bytes(bytes)
            .map(Self)
            .map_err(|_| KeypairImportError::PublicKeyMismatch)
    }

    /// Returns the public verification key as a Kit address.
    ///
    /// The address is the raw public-key bytes. Verification can always read
    /// them, which is the extractable-key contract of upstream
    /// `getPublicKeyFromPrivateKey`: there is no flag that hides the bytes.
    #[must_use]
    pub fn address(&self) -> Address {
        Address::from_bytes(self.0.verifying_key().to_bytes())
    }

    /// Signs these exact bytes using deterministic, unprehashed Ed25519.
    #[must_use]
    pub fn sign(&self, message: &[u8]) -> Signature {
        Signature::from_bytes(self.0.sign(message).to_bytes())
    }
}

/// A rejected 64-byte keypair import, without any input key material.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeypairImportError {
    /// The input was not exactly 64 bytes, including the 32-byte seed and public key.
    InvalidLength {
        /// The supplied byte count, without any input bytes.
        actual: usize,
    },
    /// The public half is invalid or differs from the seed-derived public key.
    PublicKeyMismatch,
}

impl fmt::Display for KeypairImportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLength { actual } => {
                write!(
                    formatter,
                    "expected 64 Ed25519 keypair bytes, received {actual}"
                )
            }
            Self::PublicKeyMismatch => {
                formatter.write_str("Ed25519 public key does not match the seed")
            }
        }
    }
}

impl core::error::Error for KeypairImportError {}

/// Compares two byte slices without leaking content through comparison timing.
///
/// The contents comparison delegates to the audited `subtle` constant-time slice
/// implementation. A differing length returns `false` immediately, so the length
/// itself is not treated as secret.
#[must_use]
pub fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len() && bool::from(left.ct_eq(right))
}

/// The address is not a valid key, or strict Ed25519 verification failed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VerificationError;

impl fmt::Display for VerificationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("invalid Ed25519 key, signature, or message")
    }
}

impl core::error::Error for VerificationError {}

/// Verifies unprehashed Ed25519 while rejecting weak keys and malleable signatures.
///
/// Returns an error when the public key or the signature's R component is a
/// small-order point, including the all-zero address
/// `11111111111111111111111111111111` and non-canonical encodings of those
/// points. Every [`Address`] is raw bytes, so verification does not have a
/// hidden-key failure.
///
/// # Errors
/// Returns [`VerificationError`] for a small-order point, an invalid public
/// key, a noncanonical signature, or any signature/message mismatch.
pub fn verify(
    address: &Address,
    message: &[u8],
    signature: &Signature,
) -> Result<(), VerificationError> {
    let mut nonce = [0; 32];
    nonce.copy_from_slice(&signature.as_bytes()[..32]);

    if small_order::is_small_order_point(address.as_bytes())
        || small_order::is_small_order_point(&nonce)
    {
        return Err(VerificationError);
    }

    let key = ed25519_dalek::VerifyingKey::from_bytes(address.as_bytes())
        .map_err(|_| VerificationError)?;
    let signature = ed25519_dalek::Signature::from_bytes(signature.as_bytes());

    key.verify_strict(message, &signature)
        .map_err(|_| VerificationError)
}

#[cfg(test)]
mod tests {
    use super::{Keypair, verify};
    use crate::{
        Address, Hash, Signature,
        transaction::{Lifetime, Message, Transaction, Version},
    };

    const RFC_SEED: [u8; 32] = [
        0x9d, 0x61, 0xb1, 0x9d, 0xef, 0xfd, 0x5a, 0x60, 0xba, 0x84, 0x4a, 0xf4, 0x92, 0xec, 0x2c,
        0xc4, 0x44, 0x49, 0xc5, 0x69, 0x7b, 0x32, 0x69, 0x19, 0x70, 0x3b, 0xac, 0x03, 0x1c, 0xae,
        0x7f, 0x60,
    ];

    fn forged_with_small_order_r() -> Signature {
        let mut bytes = [0; 64];
        bytes[32] = 1;
        Signature::from_bytes(bytes)
    }

    #[test]
    fn small_order_public_keys_and_nonces_reject_forged_signatures() {
        let zero = Address::from_bytes([0; 32]);
        let parsed: Address = "11111111111111111111111111111111"
            .parse()
            .expect("all-zero address text");
        assert_eq!(parsed, zero);
        assert!(verify(&parsed, b"forged", &Signature::from_bytes([0; 64])).is_err());
        assert!(verify(&zero, b"forged", &forged_with_small_order_r()).is_err());

        let mut identity = [0; 32];
        identity[0] = 1;
        assert!(
            verify(
                &Address::from_bytes(identity),
                b"",
                &forged_with_small_order_r()
            )
            .is_err()
        );

        let signer = Keypair::from_seed(&RFC_SEED);
        let message = b"not a weak key";
        let signature = signer.sign(message);
        assert!(verify(&signer.address(), message, &signature).is_ok());
        assert!(verify(&signer.address(), message, &forged_with_small_order_r()).is_err());
    }

    #[test]
    fn a_transaction_signed_by_the_zero_address_does_not_verify() {
        let payer = Address::from_bytes([0; 32]);
        let message = Message::compile(
            Version::Legacy,
            payer,
            Lifetime::Blockhash {
                blockhash: Hash::from_bytes([2; 32]),
                last_valid_block_height: 1,
            },
            &[],
            &[],
        )
        .expect("payer-only legacy message");
        let transaction = Transaction::new(message.clone())
            .with_signature(payer, message.bytes(), forged_with_small_order_r())
            .expect("slot accepts a nonzero signature");

        assert!(transaction.verify().is_err());
    }
}
