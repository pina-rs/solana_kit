---
solana_kit_dapp_publisher: major
solana_kit_dapp_publisher_cli: minor
---

# Pin release evidence before signing a publication

Use `--expect-release FILE` on new and resumed publications to require matching
release metadata, signer identities, and a successful funding check before
spending. Strict publication records submission intent durably and waits for
the portal to confirm store submission. Callers constructing `NewVersionOptions`
or `ResumeOptions` directly can set `expect_release: None` for existing behavior.
