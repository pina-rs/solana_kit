---
solana_kit_wallet: patch
---

# Preserve trailing whitespace in SIWS challenges

`SignInPayload::message` keeps trailing whitespace in the final field or resource.
`SignInResult::verify` now rejects a signature for a challenge that differs only
in that whitespace.
