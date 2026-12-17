# Memo and Associated Token Account clients

These handwritten off-chain clients use Kit-owned types and `no_std + alloc`.
They are not generated. On-chain programs should use Pina or official Solana
program libraries. Component publication remains disabled.

## Pinned contracts

Dart source is `0138bb956d2d81ccc0c56edc602401c0df2f2b46`. Memo's Codama IDL is
from `4a487432a7a57cc3739db43c6e7ac12fc96ff338`, SHA256
`13e1cd43277ec47113900e964087cc3627b9e83f3ca8eab9c8c5bf02114b571c`.
ATA's handwritten official interface is from
`0b867b5340cd001e5980d8ca7928effc4e10015c`, SHA256
`033191cb1316fe2370fb9f694b0a0f9f140f647ca44661f07cb661ed4aa8c56d`.
Both crates retain the original Dart MIT and program Apache notices.

Memo emits raw UTF-8 without a discriminator or length prefix. All valid suffixes
belong to the memo. Strict decoding rejects malformed UTF-8, removes one leading
BOM and preserves null characters. Extraction retains original bytes, historical
identity and source index. Builders retain duplicate readonly signer positions.
Full parsing accepts readonly and writable signers. Extraction ignores metadata.
The actual Dart low-level builder accepts arbitrary program identities. Rust
builders accept the three supported Memo identities and full parsing checks them.
Rust strings exclude the source's possible unpaired surrogate inputs.

ATA create, idempotent create and nested recovery stay one byte (tags 0, 1 and 2).
`CreateWithArgs` (SIMD-0567, tag 3) is exactly seven bytes: mode, bump hint and a
little-endian account-length hint. Zero means the hint is absent. Its accounts
match create, plus an optional trailing readonly rent sysvar. Nested recovery
keeps its seven-account `RecoverNested` API and wire, and adds
`RecoverNestedWithProgram` for the optional eighth readonly nested token program
at index seven. `RecoverNestedMultisig` models the multisig wire form: the wallet
is a writable non-signer, the readonly nested token program is required at index
seven (defaulting to the owner token program), and one to eleven ordered
readonly signer accounts follow. Empty signer lists, more than eleven signers
and malformed extra roles are rejected. Canonical parsing checks identity, count,
roles, tag and trailing bytes. Source low-level parsers decode only data and
permit mutable discriminator values. Those permissive standalone codecs are not
implemented. System and token account identities remain caller-supplied.
Associated addresses use owner, token program and mint seeds under the selected
ATA program. Optional `crypto` reuses the existing core implementation without
new runtime dependencies.

## RecoverNested mixed-program and CreateWithArgs upstream evidence

`solana-program/token` tag `js@v0.19.0` (commit
`a33cf713bb4372a7fdfd530deb43d72db6c5b939`, `idl.json` SHA256
`abbbac3d218884396dc7915ed12dea29362cde2f229b738c8308070e9d4813da`) and
`solana-program/token-2022` tag `js@v0.21.0` (commit
`1fffe42e6531fc4863b79d6681f87a979ea483c8`, `idl.json` SHA256
`8ab5002283f879c79531e6f8b78aceb5a35d5fbfc4d0330d6ead138ba3fc5f43`) both list
the same `additionalPrograms` `associatedToken` layouts. `recoverNestedAssociatedToken`
has the seven canonical accounts followed by optional readonly `nestedTokenProgram`
at index seven, with discriminator `2`. Its generated TypeScript builder
(`clients/js/src/generated/instructions/recoverNestedAssociatedToken.ts` lines
509-555) makes `multiSigners` wire-visible: they become appended readonly signer
accounts, while `walletAddress` is writable and either a signer or a non-signer.
`createAssociatedTokenWithArgs` has discriminator `3`, `mode`
(`always = 0`, `idempotent = 1`), `bump: u8`, and little-endian `accountLen: u32`,
with six create accounts plus optional readonly rent sysvar; Rust's
`CreateWithArgs` wire matches those bytes and account roles.

The p-ATA source in `solana-program/associated-token-account` main commit
`efac70a21530802adc55b61259469d8c309b5d09` (`pinocchio/interface/src/instruction.rs`
SHA256 `37227244d5a5acfbdfd16c194870c3fc066c1f2a5cece5899b8f4d01c75d11c2`,
`pinocchio/program/src/recover.rs` SHA256
`2cb059f5875e273e3b9a881fe035f307292697eef83a0f4c18b780ce418a664a`) consumes
the first remaining account as the nested token program, defaulting to the owner
token program, and uses it for the nested and destination PDA derivations. It
also accepts an explicit eighth account matching the owner token program, and
treats a token-program-owned multisig-length wallet as multisig authorized by
the following readonly signer accounts. The legacy non-pinocchio processor at
the pinned interface commit reads only the seven canonical accounts. This Rust
client follows the IDL/p-ATA layouts, including multisig signers, while keeping
the original seven/eight-account single-owner forms unchanged.

## Reproducible receipt and evidence

The [declaration receipt](../parity/memo-associated-token.tsv) contains every
canonical source ID for these two packages exactly once. Its Rust tool validates
each complete source hash against the canonical ledger before writing.

```sh
rustc --edition 2024 -Dwarnings tools/memo_ata_receipt.rs -o target/memo_ata_receipt
target/memo_ata_receipt "$DART_SOURCE"
cargo test -p solana_kit_memo -p solana_kit_associated_token_account --all-features --offline --locked
cargo test -p solana_kit_conformance --test memo_associated_token --offline --locked
```

The receipt distinguishes actual bounded behavior from missing source wrappers,
mutable data classes and wider capabilities. The global ledger remains unchanged.
The independent source tests and literal probes are retained by the coordinator
in ignored Unit115 evidence. All 32 original Dart Memo and ATA tests execute.
Public Rust tests cover literal payloads, nulls, BOMs, malformed UTF-8, metadata,
the original three ATA tags, `CreateWithArgs`, the seven- and eight-account
recovery wires, mixed-program `RecoverNestedWithProgram` in both directions plus
a redundant matching program, multisig mixed and same-program defaults with one
to eleven ordered signers, every wrong role, extra and missing accounts, unknown
tags from 4, trailing and empty data, foreign programs, budgets and both Token
and Token-2022 PDA literals.

Two isolated conformance functions execute natively. They are not registered in
the central suite, and its identity and case counts remain unchanged. The same
integration test target adds an isolated mixed-program recovery round-trip
without changing the central suite registry. Wasm checks are compilation
evidence. No browser, WASI host, interpreted guest, validator, RPC, wallet,
device or registry-consumer runtime proof is claimed for this unit.

## Remaining finite renderer work

The finite generator is unchanged. It accepts tagged numeric and linked layouts
with no account metadata. Actual Memo's `remainingAccounts` property rejects
before output creation. Removing that property still leaves an untagged UTF-8
argument outside its discriminator and numeric/link contracts. ATA's pinned
artifact is Rust source rather than a Codama IDL.

A future bounded extension needs a typed `Discriminator` with `U8` and `None`
variants, a remainder field with explicit terminal placement, and an account
contract with ordered required accounts and typed remaining signer accounts.
Validation must prevent ambiguous untagged dispatch, nonterminal remainder
fields, unknown metadata properties and unsupported optional/default/PDA forms
before the existing atomic writer runs. ATA normalization must be explicit and
proven against the handwritten source. No second generator or invented IDL is
part of this unit. Full renderer, Token, Token-2022 and package parity remain open.
