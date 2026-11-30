---
solana_kit_core: patch
solana_kit_wallet: patch
---

# Update SDK cryptography dependencies for wallet consumers

Upgrade core's Ed25519 and Curve25519 dependencies and the Mobile Wallet Adapter's P-256 dependency to resolve patched versions for RUSTSEC-2026-0620 and RUSTSEC-2026-0387. Solana address derivation, signature handling, and Mobile Wallet Adapter wire formats retain their existing behavior.
