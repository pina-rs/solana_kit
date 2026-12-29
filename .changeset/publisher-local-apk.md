---
solana_kit_dapp_publisher: minor
solana_kit_dapp_publisher_cli: patch
---

# Publish local APKs up to 256 MiB

The CLI accepts local APKs up to 256 MiB with `--apk-file`. Library callers
can set `Limits::source_bytes` up to `Limits::MAX_APK_BYTES` for the read and
presigned PUT. Media, metadata and response limits stay the same.
