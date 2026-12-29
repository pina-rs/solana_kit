# Solana Kit dApp Publisher CLI

Native publishing CLI for the Solana dApp Store, built on
[`solana_kit_dapp_publisher`](../solana_kit_dapp_publisher).

## Install

From the repository:

<!-- {=publisherInstall|trim|codeBlock:"sh"} -->

```sh
cargo install --git https://github.com/pina-rs/solana_kit solana_kit_dapp_publisher_cli
```

<!-- {/publisherInstall} -->

From a checkout:

<!-- {=publisherInstallLocal|trim|codeBlock:"sh"} -->

```sh
cargo install --path crates/solana_kit_dapp_publisher_cli
```

<!-- {/publisherInstallLocal} -->

Prebuilt archives are published on GitHub Releases for macOS (arm64/x86_64),
Linux (arm64/x86_64, glibc and musl) and Windows (arm64/x86_64). `cargo-binstall`
uses the `[package.metadata.binstall]` entry in `Cargo.toml`.

The crate is not yet on crates.io because the SDK crates it depends on remain
unpublished. `cargo install --git` and the prebuilt archives are the supported
install paths until that dependency chain is released.

## Usage

```sh
export DAPP_STORE_API_KEY=...
solana-kit-publisher \
  --apk-file ./app-release.apk \
  --whats-new "First release" \
  --keypair ~/.config/solana/id.json
```

`--apk-file` accepts a nonempty APK up to 256 MiB (268,435,456 bytes). The CLI
keeps one copy in memory for SHA-256 and the presigned PUT. Each decoded
media file still has a 16 MiB limit.

Resume an interrupted publication:

```sh
solana-kit-publisher resume --release-id <RELEASE_ID> --keypair ~/.config/solana/id.json
```

The API key defaults to `DAPP_STORE_API_KEY`; use `--api-key-env` to select a
different variable or `--api-key-stdin` to pipe it. `--local-dev` restricts the
portal to localhost. See `solana-kit-publisher --help` for every flag.

## Strict release checks

Add `--expect-release release.json` to a new publication or `resume`. Provide
all seven fields from a trusted build and publisher configuration. Replace
the example values with your own public data.

```json
{
  "package": "example.app",
  "version_name": "2.0",
  "version_code": 42,
  "apk_sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
  "certificate_sha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
  "app_mint": "11111111111111111111111111111111",
  "publisher": "11111111111111111111111111111111"
}
```

Use a positive integer version code, 64 hex digits per digest, and base58
addresses. Text comparisons are case-sensitive. Duplicate and unknown fields
are rejected. The CLI compares the portal's reported digest and certificate
fingerprint against your file on every refresh. It does not inspect the APK
certificate or verify the contents of hosted files independently.

The required signer, collection authority, fee payer, loaded signer and any
reported wallet or mint signer must match the publisher. The balance check
must succeed before starting and when resuming with paid work remaining.
With `--local-dev`, supply `--rpc-url` for those checks.

Keep the same working directory and expectations when resuming. Alongside
`checkpoint.json`, `.solana-kit-publisher/strict.json` records the expected
release, session and release IDs, mint, signature, and minimum stage. A minimum
stage of `Submitted` can indicate a pending request. Only `submitted: true`
means the CLI observed the portal's explicit `Submitted` stage. A ticket ID
is optional. If progress is uncertain, reconcile with the portal and check
the recorded signature before attempting recovery. Keep both files intact.

Strict resume requires both checkpoints from the same directory. Their release
and publication session IDs must agree, and the selected ID must match. If the
first run stops before writing `strict.json`, or either file is missing or
damaged, reconcile the publication manually with the portal. The CLI cannot
recover the last attempted submission from portal state alone.

## Behavior

The CLI starts or resumes the caller-owned workflow, uploads a local APK through
one presigned PUT, validates and signs prepared mint and collection-verification
transactions with the supplied keypair, creates the attestation from portal block
data, and submits store review. Checkpoints are stored at
`.solana-kit-publisher/checkpoint.json` in the working directory.

Before signing, the CLI checks the keypair and matches the entire transaction to
the requested release name, metadata URI, mint and collection or to the expected
collection verification. Only legacy and v0 messages without lookup tables are
accepted. Extra instructions, incorrect accounts or privileges and priority
fees above 100,000 lamports stop signing and submission.

The CLI does not retry mutations. Signing keys and API keys are never printed
or written to the checkpoint.
