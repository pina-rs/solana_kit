---
solana_kit_token: minor
---

# Check a token transfer destination before planning

With `plans` enabled, call `assert_valid_token_transfer_destination` on recipient
and destination snapshots to detect a wrong wallet, mint, authority or frozen
token account. The check supports Token-2022 account prefixes and explicit
program overrides. Existing plan builders keep their behavior.
