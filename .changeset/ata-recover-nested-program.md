---
solana_kit_associated_token_account: major
---

# Recover nested ATAs across token programs

`RecoverNestedWithProgram` and `RecoverNestedWithProgramAccounts` add the
optional eighth readonly `nested_token_program` account for mixed Token and
Token-2022 nested recovery. `RecoverNestedAccounts::with_nested_token_program`
builds the extended form. Parsing accepts seven accounts exactly as before or
eight with the readonly nested token program at index seven, rejecting wrong
roles, ordering, missing or extra accounts, trailing bytes and unknown tags.

`RecoverNestedMultisig` and `RecoverNestedMultisigAccounts` model multisig wire
recovery: the wallet is a writable non-signer, the readonly nested token program
is required at index seven (defaulting to the owner token program), and one to
eleven ordered readonly signers follow. `RecoverNestedAccounts::with_multisig_signers`
builds it and `with_nested_token_program` overrides the nested program.

The existing seven-account `RecoverNested` API and one-byte tag 2 wire remain
unchanged. The `CreateWithArgs` SIMD-0567 seven-byte payload and account layout
match the same upstream IDLs.

## Migration

`AssociatedTokenInstruction` gains the `RecoverNestedWithProgram` and
`RecoverNestedMultisig` variants. Update exhaustive matches to handle both
variants or add a wildcard arm.
