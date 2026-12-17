---
solana_kit_helius: minor
---

# Filter address history and preconfirmation streams

Call `with_token_transfer` to narrow transaction history by counterparty,
direction, mint and raw amount. Deserialize filtered requests as
`TokenTransferHistory`. The original history filter now rejects unknown keys
so it cannot silently drop a transfer constraint.

Use `Subscribe::dedicated` to send server filters on a separate connection
and opt into slot creation and freeze events locally. Existing unfiltered
subscriptions keep their transaction response type and byte limit.
