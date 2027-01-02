# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## solana_kit_loader [0.1.6](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_loader/v0.1.6) (2027-01-02)

### Fixes

#### Mark Loader v3 close program accounts writable

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #248](https://github.com/pina-rs/solana_kit/pull/248)

`v3::CloseAccounts::instruction` now emits `AccountRole::Writable` for
`program_account` when present, matching the on-chain BPF Upgradeable Loader v3
and the upstream `solana-program/loader-v3` Codama IDL at `dab80b6b2a`.

## solana_kit_loader [0.1.5](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_loader/v0.1.5) (2026-12-11)

### Changed

- **No package-specific changes were recorded; `solana_kit_loader` was updated to 0.1.5.**

## solana_kit_loader [0.1.4](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_loader/v0.1.4) (2026-12-01)

### Changed

- **No package-specific changes were recorded; `solana_kit_loader` was updated to 0.1.4.**

## solana_kit_loader [0.1.3](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_loader/v0.1.3) (2026-11-09)

### Changed

- **No package-specific changes were recorded; `solana_kit_loader` was updated to 0.1.3.**

## solana_kit_loader [0.1.2](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_loader/v0.1.2) (2026-11-08)

### Changed

- **No package-specific changes were recorded; `solana_kit_loader` was updated to 0.1.2.**

## solana_kit_loader [0.1.1](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_loader/v0.1.1) (2026-11-05)

### Features

#### Add portable off-chain Address Lookup Table, Config, Stake and Loader program

_Owner:_ Ifiok Jr. · _Introduced in:_ [846ed7f](https://github.com/pina-rs/solana_kit/commit/846ed7f0a23f4a01675a07c54919efc65b2a04ca)

builders and account codecs. Keep normal publication disabled while the SDK's
complete runtime and downstream-consumer requirements are verified.
