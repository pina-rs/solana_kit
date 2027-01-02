---
solana_kit_helius: major
---

# Track Helius SDK 5.0.2 heap frames, webhooks and polling

`create_smart_transaction` and `create_smart_transaction_concurrent` now keep a
single caller `RequestHeapFrame` instruction in both the simulation wire and
the final unsigned transaction. Duplicate `RequestHeapFrame` instructions
reject before any RPC call through `SmartTransactionError::DuplicateRequestHeapFrame`.
Other caller Compute Budget instructions stay stripped.

`webhooks::Webhook` no longer declares `auth_header`, because webhook responses
never return that secret. Store the value when you send it on
`CreateWebhookRequest` or `UpdateWebhookParameters`. Legacy responses carrying
`authHeader` still decode.

Checkout and signup provisioning polling now perform one final read after a
capped wait reaches the deadline, without adding an extra wait if a timer fires
early.
