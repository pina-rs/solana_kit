---
solana_kit_helius: major
---

# Use the Helius v5 mainnet Sender gateway

Configure the Sender adapter to add a project API key at
`https://mainnet.helius-rpc.com/fast` or use a trusted HTTPS proxy.
`Config::sender_origin()` now returns an optional origin and yields
`None` on devnet. Legacy regions share the gateway. Remove calls to
`ping_url()` because the gateway has no ping route.

Handle `Route::FastWithMevProtection` in exhaustive matches to support
MEV protection with either Sender tier. Add `top_level_instruction: None`
to existing transfer query configs or set it to `Some(true)` to exclude
inner transfers.
