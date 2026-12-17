---
solana_kit_anchor: patch
---

# Reject empty Anchor IDL discriminators

Instructions, accounts and events now require a nonempty array of integer bytes.
Custom lengths and all-zero prefixes remain valid. Empty prefixes in manually
built IDLs can no longer match arbitrary payloads or produce untagged instructions
and accounts.
