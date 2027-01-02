//! Proof attestation types, published attester keys, and digest derivation.
//!
//! Matches `program-libs/interface/src/attester.rs` in `helius-labs/privacy-rings`
//! (`v0.11.1` / `shielded-pool-v1.1.0`, commit `718cdda468`).

use sha2::{Digest, Sha256};

use crate::Error;
use crate::encode::{Bsb22, Proof, Writer};

/// Domain prefix for attestation digests.
pub const ATTESTER_DOMAIN: &[u8] = b"zolana/attester/v1";

/// Prefix preceding the 64-byte exported attester public key in program binaries.
pub const ATTESTER_MARKER_PREFIX: [u8; 16] = *b"spr-attester-v1\0";

/// Encoded byte length of a [`ProofAttestation::Secp256k1`] value (`1 + 64 + 1`).
pub const PROOF_ATTESTATION_LEN: usize = 66;

/// Encoded byte length of a raw secp256k1 signature plus recovery id (`64 + 1`).
const SECP256K1_RAW_LEN: usize = 65;

/// Encoded byte length of a secp256k1 signature (`r || s`).
const SECP256K1_SIGNATURE_LEN: usize = 64;

/// Length of one secp256k1 scalar half (`r` or `s`).
const SCALAR_LEN: usize = 32;

/// Wire discriminant for [`ProofAttestation::Secp256k1`].
const SECP256K1_SCHEME_TAG: u8 = 0;

/// Mainnet prover secp256k1 attester public key (`x || y`, big-endian).
///
/// Source: `ATTESTER` under `mainnet-attester` in `spr-interface`.
pub const MAINNET_ATTESTER: [u8; 64] = [
    0x0e, 0x01, 0xc5, 0x6f, 0x9f, 0x21, 0xba, 0xc1, 0x5c, 0x80, 0x59, 0x58, 0x49, 0x5a, 0xfa, 0xd0,
    0x69, 0x34, 0x28, 0x04, 0xff, 0x82, 0x48, 0x2f, 0x8d, 0x87, 0x8a, 0xce, 0x51, 0xd1, 0xc6, 0x1c,
    0xce, 0x56, 0x40, 0x2f, 0xbe, 0xf6, 0xc8, 0xb3, 0x6d, 0x2c, 0xa1, 0x5c, 0x02, 0xe9, 0x97, 0x9d,
    0xaa, 0x72, 0x5b, 0xd7, 0x4a, 0xef, 0x52, 0xca, 0xc0, 0xe2, 0x39, 0x4f, 0x2d, 0x1d, 0x1f, 0x7b,
];

/// Devnet prover secp256k1 attester public key (`x || y`, big-endian).
///
/// Source: `ATTESTER` under `devnet-attester` in `spr-interface`.
pub const DEVNET_ATTESTER: [u8; 64] = [
    0xd6, 0x50, 0x43, 0x07, 0x9b, 0x46, 0x53, 0x3d, 0xfc, 0x9a, 0xa5, 0xd9, 0x0c, 0x31, 0x96, 0x87,
    0x04, 0x44, 0xe7, 0x19, 0xfa, 0x3a, 0xdc, 0x35, 0x07, 0x7e, 0x81, 0x07, 0x40, 0xc1, 0x02, 0x49,
    0x65, 0xa4, 0x3a, 0x09, 0x89, 0xf3, 0xe2, 0x4f, 0xad, 0x7d, 0x20, 0x38, 0x3c, 0x56, 0xeb, 0xe3,
    0x9e, 0x74, 0x61, 0xb9, 0xe0, 0x88, 0xfe, 0x6e, 0xe0, 0x82, 0xf0, 0x06, 0x5c, 0x86, 0x12, 0x4b,
];

/// Local test attester public key (`x || y`, big-endian) from `test-vectors/attester.json`.
///
/// Its secret key is public. Use only in local test builds.
pub const TEST_ATTESTER: [u8; 64] = [
    0x5f, 0xd4, 0x14, 0xe0, 0xbe, 0x14, 0x89, 0xe9, 0x8d, 0x4d, 0x0b, 0x0d, 0xb4, 0x05, 0xd3, 0xfb,
    0x1e, 0xdf, 0xcb, 0x65, 0xb7, 0x28, 0xa7, 0xfd, 0x69, 0xf1, 0x76, 0x38, 0xdd, 0xaf, 0x80, 0x30,
    0xe7, 0xa8, 0xcc, 0xd1, 0xdc, 0xf4, 0xc4, 0x0c, 0x91, 0xa1, 0x39, 0x9c, 0x0b, 0x58, 0x3a, 0x89,
    0x52, 0x1a, 0x1a, 0x9c, 0x69, 0xfe, 0x3f, 0xb5, 0xce, 0x24, 0xb0, 0x57, 0x69, 0x24, 0x12, 0x2a,
];

/// Half of the secp256k1 curve order `(n - 1) / 2`, big-endian, for BIP-62 low-s checks.
const SECP256K1_HALF_ORDER: [u8; SCALAR_LEN] = [
    0x7f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0x5d, 0x57, 0x6e, 0x73, 0x57, 0xa4, 0x50, 0x1d, 0xdf, 0xe9, 0x2f, 0x46, 0x68, 0x1b, 0x20, 0xa0,
];

/// Prover attester signature carried at the tail of `transact` instruction data.
///
/// The leading byte selects the signature scheme (`0x00` for secp256k1), followed
/// by the 64-byte `r || s` signature and 1-byte recovery id (66 bytes total).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofAttestation {
    /// Secp256k1 signature `r || s` over [`attester_digest`] and its recovery id.
    Secp256k1 {
        /// Big-endian 64-byte `r || s` signature.
        signature: [u8; SECP256K1_SIGNATURE_LEN],
        /// Recovery id byte.
        recovery_id: u8,
    },
}

impl ProofAttestation {
    /// Constructs a secp256k1 attestation from `r || s || recovery_id` (65 bytes).
    #[must_use]
    pub const fn secp256k1(attestation: [u8; SECP256K1_RAW_LEN]) -> Self {
        let [signature @ .., recovery_id] = attestation;
        Self::Secp256k1 {
            signature,
            recovery_id,
        }
    }

    /// An all-zero placeholder attestation for transaction sizing before signing.
    #[must_use]
    pub const fn zeroed() -> Self {
        Self::secp256k1([0; SECP256K1_RAW_LEN])
    }

    /// Encodes the attestation in its 66-byte wire format: `0x00 || signature || recovery_id`.
    #[must_use]
    pub fn to_bytes(self) -> [u8; PROOF_ATTESTATION_LEN] {
        match self {
            Self::Secp256k1 {
                signature,
                recovery_id,
            } => {
                let mut out = [0u8; PROOF_ATTESTATION_LEN];
                out[0] = SECP256K1_SCHEME_TAG;
                out[1..=SECP256K1_SIGNATURE_LEN].copy_from_slice(&signature);
                out[SECP256K1_RAW_LEN] = recovery_id;
                out
            }
        }
    }

    /// Decodes a 66-byte wire attestation (`0x00 || signature[64] || recovery_id[1]`).
    ///
    /// # Errors
    /// Rejects any slice whose length is not 66 bytes or whose scheme tag is unknown.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() != PROOF_ATTESTATION_LEN {
            return Err(Error::Attestation("proof attestation length"));
        }

        if bytes[0] != SECP256K1_SCHEME_TAG {
            return Err(Error::Attestation("proof attestation scheme"));
        }

        let mut raw = [0u8; SECP256K1_RAW_LEN];
        raw.copy_from_slice(&bytes[1..]);
        Ok(Self::secp256k1(raw))
    }

    pub(crate) fn write(self, writer: &mut Writer) {
        writer.raw(&self.to_bytes());
    }
}

/// Reports whether the `s` half of `r || s` is nonzero and at most `(n - 1) / 2`
/// (BIP-62 low-s), preventing malleable twin signatures.
#[must_use]
pub fn is_low_s(signature: &[u8; SECP256K1_SIGNATURE_LEN]) -> bool {
    let (_, scalar_s) = signature.split_at(SCALAR_LEN);
    scalar_s != [0u8; SCALAR_LEN] && scalar_s <= SECP256K1_HALF_ORDER.as_slice()
}

/// Canonical SHA-256 digest the prover attester signs over a Groth16 proof.
///
/// Computes `SHA-256("zolana/attester/v1" || vk_delta_g2[128] ||
/// public_input_hash[32] || a[32] || b[128] || c[32] [|| commitment[32] ||
/// commitment_pok[32]])`.
#[must_use]
pub fn attester_digest(
    vk_delta_g2: &[u8; 128],
    public_input_hash: &[u8; 32],
    proof: &Proof,
    bsb22: Option<&Bsb22>,
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(ATTESTER_DOMAIN);
    hasher.update(vk_delta_g2);
    hasher.update(public_input_hash);
    hasher.update(proof.a);
    hasher.update(proof.b);
    hasher.update(proof.c);

    if let Some(commitment) = bsb22 {
        hasher.update(commitment.commitment);
        hasher.update(commitment.commitment_pok);
    }

    hasher.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prover::{hex_decode, hex_encode};

    // Exact values from upstream `test-vectors/attester.json` (718cdda468).
    const TEST_PUBLIC_KEY_HEX: &str = "5fd414e0be1489e98d4d0b0db405d3fb1edfcb65b728a7fd69f17638ddaf8030e7a8ccd1dcf4c40c91a1399c0b583a89521a1a9c69fe3fb5ce24b0576924122a";
    const VK_DELTA_G2_HEX: &str = "194c6bc18030618388fe0f60c5e1b557da056c4ecf3a0d8b295cdd94154d1b341b420c49f78398ac7bcb8e2f0b9b50c7a81e299178bb6be71f6fa537e0bb3035271c65a5186c711c0967366c27f436466f7ca92195b6b65283b097e438b1f62604e0540b963e2b92c2204ec026ce8e4c41873f7ed4ea7aa93b2ebeff9ea9a06d";
    const PUBLIC_INPUT_HASH_HEX: &str =
        "0102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f20";
    const PROOF_HEX: &str = "0102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0";
    const EXPECTED_DIGEST_HEX: &str =
        "3722448e122471acd061fd6dea2962b833e65c85785c92777d4a53205913b86d";
    const SIGNATURE_HEX: &str = "cdef84cb7e20308bea6a943c03feddbc7619316bff04d14e9e0f0c06a5a62d066324e528362d68d23f944ce17e9fd97cc8e386bdc800257e4546a368310e235600";

    const MAINNET_HEX: &str = "0e01c56f9f21bac15c805958495afad069342804ff82482f8d878ace51d1c61cce56402fbef6c8b36d2ca15c02e9979daa725bd74aef52cac0e2394f2d1d1f7b";
    const DEVNET_HEX: &str = "d65043079b46533dfc9aa5d90c3196870444e719fa3adc35077e810740c1024965a43a0989f3e24fad7d20383c56ebe39e7461b9e088fe6ee082f0065c86124b";

    const PROOF_B_START: usize = 32;
    const PROOF_C_START: usize = 160;

    fn decode_array<const N: usize>(hex: &str) -> [u8; N] {
        hex_decode(hex)
            .expect("valid hex")
            .try_into()
            .expect("exact length")
    }

    #[test]
    fn upstream_attester_vector_matches_digest_low_s_and_encoding() {
        assert_eq!(hex_encode(&TEST_ATTESTER), TEST_PUBLIC_KEY_HEX);
        assert_eq!(hex_encode(&MAINNET_ATTESTER), MAINNET_HEX);
        assert_eq!(hex_encode(&DEVNET_ATTESTER), DEVNET_HEX);

        let vk_delta_g2: [u8; 128] = decode_array(VK_DELTA_G2_HEX);
        let public_input_hash: [u8; 32] = decode_array(PUBLIC_INPUT_HASH_HEX);
        let proof_bytes: [u8; 192] = decode_array(PROOF_HEX);
        let proof = Proof {
            a: proof_bytes[..PROOF_B_START].try_into().expect("proof a"),
            b: proof_bytes[PROOF_B_START..PROOF_C_START]
                .try_into()
                .expect("proof b"),
            c: proof_bytes[PROOF_C_START..].try_into().expect("proof c"),
        };

        let digest = attester_digest(&vk_delta_g2, &public_input_hash, &proof, None);
        assert_eq!(hex_encode(&digest), EXPECTED_DIGEST_HEX);

        // Including BSB22 commitments binds both points into the digest tail.
        let bsb22 = Bsb22 {
            commitment: [0xaa; 32],
            commitment_pok: [0xbb; 32],
        };
        let committed_digest =
            attester_digest(&vk_delta_g2, &public_input_hash, &proof, Some(&bsb22));
        assert_ne!(committed_digest, digest);

        let sig_65: [u8; SECP256K1_RAW_LEN] = decode_array(SIGNATURE_HEX);
        let attestation = ProofAttestation::secp256k1(sig_65);
        let ProofAttestation::Secp256k1 {
            signature,
            recovery_id,
        } = attestation;
        assert!(is_low_s(&signature));
        assert_eq!(recovery_id, 0);

        let wire = attestation.to_bytes();
        assert_eq!(wire.len(), PROOF_ATTESTATION_LEN);
        assert_eq!(wire[0], SECP256K1_SCHEME_TAG);
        assert_eq!(&wire[1..], &sig_65);
        assert_eq!(
            ProofAttestation::from_bytes(&wire).expect("round-trip"),
            attestation
        );
    }

    #[test]
    fn low_s_and_wire_decoding_reject_boundary_violations() {
        // Zero s is rejected.
        assert!(!is_low_s(&[0u8; SECP256K1_SIGNATURE_LEN]));

        // Exact half-order is accepted; half-order + 1 is rejected.
        let mut at_half = [0u8; SECP256K1_SIGNATURE_LEN];
        at_half[SCALAR_LEN..].copy_from_slice(&SECP256K1_HALF_ORDER);
        assert!(is_low_s(&at_half));

        let mut above_half = at_half;
        above_half[SECP256K1_SIGNATURE_LEN - 1] += 1;
        assert!(!is_low_s(&above_half));

        // Wrong wire length or unknown scheme tag fails closed.
        let zeroed = ProofAttestation::zeroed().to_bytes();
        assert!(ProofAttestation::from_bytes(&zeroed[..SECP256K1_RAW_LEN]).is_err());

        let mut extended = zeroed.to_vec();
        extended.push(0);
        assert!(ProofAttestation::from_bytes(&extended).is_err());

        let mut bad_scheme = zeroed;
        bad_scheme[0] = 1;
        assert!(ProofAttestation::from_bytes(&bad_scheme).is_err());
    }
}
