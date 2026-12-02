---
solana_kit_native: patch
---

# Start local Surfpool through the devenv CLI

Locate Surfpool 1.8.0 from `SOLANA_KIT_SURFPOOL` or `PATH` instead of linking
`surfpool-sdk`. `OwnedSurfpool` passes `--tpu-quic-port 0` so the 1.8 CLI does
not bind UDP 8004. `devenv shell` installs that CLI. Tests that start it skip
when the binary is absent.
