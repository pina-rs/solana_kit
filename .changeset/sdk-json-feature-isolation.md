---
solana_kit_browser: patch
solana_kit_client: patch
solana_kit_native: patch
---

# Let wallet consumers opt out of arbitrary-precision JSON

Set `default-features = false` on SDK client, native, and browser dependencies to
leave `serde_json/arbitrary_precision` out of the consumer graph. RPC validation
and opaque payloads retain exact JSON numbers. Transaction metadata keeps its
`serde_json::Number` type by default and exposes the original number token when
default features are disabled.
