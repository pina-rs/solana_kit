# Notices and provenance

The public reuse boundary is the complete MIT Dart package
`solana_kit_attestation_service` at revision
`0138bb956d2d81ccc0c56edc602401c0df2f2b46` from the pinned Dart reference.
`DART-LICENSE` retains its complete MIT copyright and permission notice.
Original Rust source is Unlicense. Both licenses are declared in Cargo metadata.

Independent verification uses Solana Attestation Service `ts-client-v2.1.0`
at `3164299aac2c74c4925aada8643cb4531b5dbb55`. The
[root LICENSE](https://github.com/solana-foundation/solana-attestation-service/blob/3164299aac2c74c4925aada8643cb4531b5dbb55/LICENSE)
is MIT, copyright (c) 2025 Solana Foundation. The SHA-256 digests are

- [Codama IDL](https://github.com/solana-foundation/solana-attestation-service/blob/3164299aac2c74c4925aada8643cb4531b5dbb55/idl/solana_attestation_service.json) (58,438 bytes)
  `f0526b4ffe636c5d7be94a02bc05973682da170147c956aab3496548229e68de`
- [Commit archive](https://codeload.github.com/solana-foundation/solana-attestation-service/tar.gz/3164299aac2c74c4925aada8643cb4531b5dbb55)
  `d0fed5e2f4ff6262eec1d03bc079a9f57c34d035836804a28385c53dc312e98a`
- Root LICENSE
  `f2a8b3d63de983c0fbb16e2f64955cc0b7b0ce558f6ab14efb02b07083b2509a`

The historical Dart inventory in `docs/parity/program-inputs.tsv` records the
earlier Shank input and its own license evidence. Neither the new IDL nor the
upstream implementation is shipped or required to regenerate this client.

The Rust API makes account/instruction discriminators immutable codec prefixes.
It also validates instruction identity and exact privileges, whereas the Dart
parser inspects data only. Account decoders reject trailing bytes and invalid
headers. Structural Rust equality/hash/display replace Dart identity-sensitive
byte-list operations and presentation; exact Dart hashes or formatting are not
promised. Typed schema maps reject duplicate names rather than accepting their
ambiguous map projection. These differences stay explicit in the source parity
receipt. Error display uses exact enum labels because the Dart enum defines no
message strings; this is not a claim of upstream error-message equivalence.

The event payload codec retains its explicit discriminator field. The source's
internal CPI envelope has an additional eight-byte event prefix and is a distinct
representation. The public `EmitEvent` operation preserves the Dart first-byte
228 contract, which the pinned primary entrypoint also dispatches by first byte.
