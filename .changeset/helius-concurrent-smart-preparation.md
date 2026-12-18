---
solana_kit_helius: minor
---

# Overlap smart transaction reads

Use `transactions::create_smart_transaction_concurrent` to simulate, estimate
priority fees and fetch a fresh blockhash concurrently. The existing
`create_smart_transaction` still runs each step in order and stops on failure.
