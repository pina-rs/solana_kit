---
solana_kit_surfpool: minor
solana_kit_native: patch
---

# Qualify Surfpool 1.10 and TPU QUIC port isolation

Update the Surfpool CLI pin to `v1.10.0` (commit `49dac22bc93f`) across the
portable crate, native CLI locator, and `devenv` shell. `SurfnetConfig::start_args`
now emits `--tpu-quic-port 0` so concurrent local instances do not collide on
UDP 8004, and `SurfnetConfig::start_args_with_tpu_quic_port` accepts an explicit
non-colliding TPU QUIC port. `OwnedSurfpool` delegates `--tpu-quic-port` to
`SurfnetConfig::start_args` so the flag is never duplicated.
