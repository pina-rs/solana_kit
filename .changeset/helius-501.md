---
solana_kit_helius: patch
---

# Track Helius SDK 5.0.1 request and simulation rules

`create_smart_transaction` now simulates the same price-then-limit prefix the
final unsigned transaction uses. Small batches no longer under-count the two
maintained Compute Budget instructions.

`rpc_v2::GetTransfersByAddressConfig` accepts `min_context_slot`. DAS assets
already retain JSON `null` for `royalty.target`, `ownership.delegate` and
`supply.edition_nonce`.
