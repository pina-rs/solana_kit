---
solana_kit_surfpool: patch
solana_kit_native: patch
---

# Qualify Surfpool 1.12.0

Update the Surfpool CLI pin to `v1.12.0` (commit `da7dbcd8d5d6`) across the
portable crate, native CLI locator, and `devenv` shell. The optional secret
RPC path stays unused, so default start arguments and the 28 cheatcode
methods remain the same. The HTTP request-body cap stays 15 MiB.
