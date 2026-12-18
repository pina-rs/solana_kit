---
solana_kit_dapp_publisher: major
solana_kit_dapp_publisher_cli: patch
---

# Validate publication transaction intent before signing

Supply the original preparation request's `name` and `metadata_uri` when
constructing `PublicationPolicy::ReleaseMint`. Both `PublicationPolicy<'a>` and
`ValidatedPreparedTransaction<'a>` borrow those strings.

The CLI and library accept only the complete release and collection verification
templates in legacy or v0 messages without lookups. They reject extra calls,
unexpected accounts or privileges, altered metadata and priority fees above
100,000 lamports. The CLI also checks the local keypair before signing.
