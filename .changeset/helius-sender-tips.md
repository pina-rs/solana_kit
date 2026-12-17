---
solana_kit_helius: minor
---

# Bound automatic Helius Sender tips

Use `sender::tip::determine_tip_lamports` with a caller-provided Jito floor.
It applies the Sender Max or SWQOS-only minimum and a default ceiling of
10,000,000 lamports. A lower ceiling than the tier minimum fails before
feed access. An unavailable or invalid floor falls back to the minimum.
