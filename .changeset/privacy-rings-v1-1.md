---
solana_kit_privacy_rings: minor
---

# Sync Privacy Rings with v1.1 wire, keys, RPC, and public withdraw

Updated `solana_kit_privacy_rings` to match Helius `privacy-rings` `v0.11.1`,
`shielded-pool-v1.1.0`, and `shielded-pool-devnet-v1.2.0` (`718cdda468`).

- Updated the 93 rotated EdDSA and ring SHA-256 hashes from `proving-keys.lock`
  (`proving-keys/db72024bf9791588`). Core confidential keys stay unchanged.
- Added `ProofAttestation`, `ATTESTER_DOMAIN`, published attester keys,
  `is_low_s`, and `attester_digest`. Added `attestation: Option<ProofAttestation>`
  to `TransactBody`. Ring circuits reject trailing attestations.
- Added `ProverProofResponse`, `parse_prover_response`, `prove_response`, and
  `prove_indexed_response` to retain optional `attestation` and `Bsb22` fields.
- Lowered `GetMerkleProofs` and `GetNonInclusionProofs` validation from 1,000
  to 64 leaves (`MAX_PROOF_LEAVES`).
- Added `ShieldedAddress`, `RegisteredAddress`, and `check_shielded_address`.
- Accepted all-dummy deposit frames in `indexed_proof_request`.
- Added `PUBLIC_WITHDRAW_TAG` (`24`) and `PublicWithdraw` for SOL and SPL
  withdrawals (enabled on devnet `v1.2.0`, disabled on mainnet `v1.1.0`).

Add `attestation: None` to exhaustive `TransactBody` literals. TEE Wire v2
signed prover policy remains follow-up work.
