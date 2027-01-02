---
solana_kit_loader: patch
---

# Mark Loader v3 close program accounts writable

`v3::CloseAccounts::instruction` now emits `AccountRole::Writable` for
`program_account` when present, matching the on-chain BPF Upgradeable Loader v3
and the upstream `solana-program/loader-v3` Codama IDL at `dab80b6b2a`.
