use solana_kit_associated_token_account::*;
use solana_kit_core::{
    AccountMeta, AccountRole, Address, Instruction,
    codecs::{Error, Limits},
};

const SIGNER_START: u8 = 0x20;
const WALLET_INDEX: usize = 5;
const TOKEN_PROGRAM_INDEX: usize = 6;
const NESTED_PROGRAM_INDEX: usize = 7;
const FIRST_SIGNER_INDEX: usize = 8;

const EIGHT_ACCOUNTS: usize = 8;
const ONE_SIGNER_ACCOUNTS: usize = 9;
const TWO_SIGNER_ACCOUNTS: usize = 10;
const MAX_MULTISIG_ACCOUNTS: usize = EIGHT_ACCOUNTS + MAX_MULTISIG_SIGNERS;

const ONE_SIGNER: Limits = Limits::new(1, ONE_SIGNER_ACCOUNTS);
const TWO_SIGNERS: Limits = Limits::new(1, TWO_SIGNER_ACCOUNTS);
const MAX_SIGNERS: Limits = Limits::new(1, MAX_MULTISIG_ACCOUNTS);
const TRAILING: Limits = Limits::new(2, TWO_SIGNER_ACCOUNTS);
const ZERO_BYTES: Limits = Limits::new(0, TWO_SIGNER_ACCOUNTS);
const TOO_FEW_ACCOUNTS: Limits = Limits::new(1, TWO_SIGNER_ACCOUNTS - 1);
const EXTRA_ACCOUNT_LIMIT: Limits = Limits::new(1, TWO_SIGNER_ACCOUNTS + 1);
const OVER_LIMIT: Limits = Limits::new(1, MAX_MULTISIG_ACCOUNTS + 1);

fn base_accounts() -> RecoverNestedAccounts {
    RecoverNestedAccounts {
        nested_associated_token: Address::from_bytes([1; 32]),
        nested_mint: Address::from_bytes([2; 32]),
        destination_associated_token: Address::from_bytes([3; 32]),
        owner_associated_token: Address::from_bytes([4; 32]),
        owner_mint: Address::from_bytes([5; 32]),
        wallet: Address::from_bytes([6; 32]),
        token_program: TOKEN_PROGRAM,
    }
}

fn signers(count: usize) -> Vec<Address> {
    (0..count)
        .map(|offset| Address::from_bytes([SIGNER_START + u8::try_from(offset).unwrap(); 32]))
        .collect()
}

fn multisig(
    base: RecoverNestedAccounts,
    nested_token_program: Option<Address>,
    signer_list: &[Address],
) -> RecoverNestedMultisigAccounts {
    let value = base.with_multisig_signers(signer_list).unwrap();

    match nested_token_program {
        Some(program) => value.with_nested_token_program(program),
        None => value,
    }
}

fn mixed_instruction() -> Instruction {
    let value = multisig(base_accounts(), Some(TOKEN_2022_PROGRAM), &signers(2));
    AssociatedTokenInstruction::RecoverNestedMultisig(value)
        .instruction(TWO_SIGNERS)
        .unwrap()
}

fn addresses(accounts: &[AccountMeta]) -> Vec<Address> {
    accounts.iter().map(|account| account.address).collect()
}

fn roles(accounts: &[AccountMeta]) -> Vec<AccountRole> {
    accounts.iter().map(|account| account.role).collect()
}

#[test]
fn multisig_mixed_program_preserves_order_and_roles() {
    let signer_list = signers(2);
    let value = multisig(base_accounts(), Some(TOKEN_2022_PROGRAM), &signer_list);
    let direct = RecoverNestedMultisigAccounts::new(base_accounts(), &signer_list).unwrap();
    let direct = direct.with_nested_token_program(TOKEN_2022_PROGRAM);
    assert_eq!(value, direct);
    assert_eq!(value.signers(), signer_list);
    assert_eq!(value.nested_token_program, TOKEN_2022_PROGRAM);

    let metadata = value.metadata();
    let mut expected = vec![
        Address::from_bytes([1; 32]),
        Address::from_bytes([2; 32]),
        Address::from_bytes([3; 32]),
        Address::from_bytes([4; 32]),
        Address::from_bytes([5; 32]),
        Address::from_bytes([6; 32]),
        TOKEN_PROGRAM,
        TOKEN_2022_PROGRAM,
    ];
    expected.extend(&signer_list);
    assert_eq!(metadata.len(), TWO_SIGNER_ACCOUNTS);
    assert_eq!(addresses(&metadata), expected);
    assert_eq!(
        roles(&metadata),
        [
            AccountRole::Writable,
            AccountRole::Readonly,
            AccountRole::Writable,
            AccountRole::Readonly,
            AccountRole::Readonly,
            AccountRole::Writable,
            AccountRole::Readonly,
            AccountRole::Readonly,
            AccountRole::ReadonlySigner,
            AccountRole::ReadonlySigner,
        ]
    );
    assert_eq!(metadata[WALLET_INDEX].role, AccountRole::Writable);
    assert!(!metadata[WALLET_INDEX].role.is_signer());
}

#[test]
fn multisig_mixed_program_wire_round_trips() {
    let value = multisig(base_accounts(), Some(TOKEN_2022_PROGRAM), &signers(2));
    let metadata = value.metadata();
    let instruction = AssociatedTokenInstruction::RecoverNestedMultisig(value)
        .instruction(TWO_SIGNERS)
        .unwrap();
    assert_eq!(instruction.program_address, PROGRAM);
    assert_eq!(instruction.data, [2]);
    assert_eq!(instruction.accounts.as_slice(), metadata.as_slice());
    assert_eq!(
        parse_instruction(&instruction, TWO_SIGNERS),
        Ok(AssociatedTokenInstruction::RecoverNestedMultisig(value))
    );
}

#[test]
fn multisig_same_program_defaults_nested_program() {
    let signer_list = signers(2);
    let default = multisig(base_accounts(), None, &signer_list);
    assert_eq!(default.nested_token_program, TOKEN_PROGRAM);
    let metadata = default.metadata();
    assert_eq!(metadata[WALLET_INDEX].role, AccountRole::Writable);
    assert_eq!(metadata[NESTED_PROGRAM_INDEX].address, TOKEN_PROGRAM);
    assert_eq!(metadata[NESTED_PROGRAM_INDEX].role, AccountRole::Readonly);
    assert_eq!(
        metadata[FIRST_SIGNER_INDEX].role,
        AccountRole::ReadonlySigner
    );

    let instruction = AssociatedTokenInstruction::RecoverNestedMultisig(default)
        .instruction(TWO_SIGNERS)
        .unwrap();
    assert_eq!(
        parse_instruction(&instruction, TWO_SIGNERS),
        Ok(AssociatedTokenInstruction::RecoverNestedMultisig(default))
    );

    let base = RecoverNestedAccounts {
        token_program: TOKEN_2022_PROGRAM,
        ..base_accounts()
    };
    let same_2022 = multisig(base, None, &signer_list);
    assert_eq!(same_2022.nested_token_program, TOKEN_2022_PROGRAM);
    let same_metadata = same_2022.metadata();
    assert_eq!(
        same_metadata[TOKEN_PROGRAM_INDEX].address,
        TOKEN_2022_PROGRAM
    );
    assert_eq!(
        same_metadata[NESTED_PROGRAM_INDEX].address,
        TOKEN_2022_PROGRAM
    );
}

#[test]
fn multisig_reversed_programs_respect_explicit_override() {
    let base = RecoverNestedAccounts {
        token_program: TOKEN_2022_PROGRAM,
        ..base_accounts()
    };
    let value = multisig(base, Some(TOKEN_PROGRAM), &signers(2));
    let metadata = value.metadata();
    assert_eq!(metadata[TOKEN_PROGRAM_INDEX].address, TOKEN_2022_PROGRAM);
    assert_eq!(metadata[NESTED_PROGRAM_INDEX].address, TOKEN_PROGRAM);
    assert_eq!(value.nested_token_program, TOKEN_PROGRAM);

    let instruction = AssociatedTokenInstruction::RecoverNestedMultisig(value)
        .instruction(TWO_SIGNERS)
        .unwrap();
    assert_eq!(
        parse_instruction(&instruction, TWO_SIGNERS),
        Ok(AssociatedTokenInstruction::RecoverNestedMultisig(value))
    );
}

#[test]
fn multisig_accepts_one_and_eleven_signers() {
    let one = multisig(base_accounts(), None, &signers(1));
    let one_instruction = AssociatedTokenInstruction::RecoverNestedMultisig(one)
        .instruction(ONE_SIGNER)
        .unwrap();
    assert_eq!(
        parse_instruction(&one_instruction, ONE_SIGNER),
        Ok(AssociatedTokenInstruction::RecoverNestedMultisig(one))
    );

    let max_signers = signers(MAX_MULTISIG_SIGNERS);
    let max = multisig(base_accounts(), Some(TOKEN_2022_PROGRAM), &max_signers);
    assert_eq!(max.signers(), max_signers.as_slice());
    let max_instruction = AssociatedTokenInstruction::RecoverNestedMultisig(max)
        .instruction(MAX_SIGNERS)
        .unwrap();
    assert_eq!(max_instruction.accounts.len(), MAX_MULTISIG_ACCOUNTS);
    assert_eq!(
        max_instruction.accounts[NESTED_PROGRAM_INDEX].address,
        TOKEN_2022_PROGRAM
    );
    assert_eq!(
        parse_instruction(&max_instruction, MAX_SIGNERS),
        Ok(AssociatedTokenInstruction::RecoverNestedMultisig(max))
    );
}

#[test]
fn multisig_rejects_empty_oversized_and_malformed_counts() {
    assert_eq!(
        base_accounts().with_multisig_signers(&[]),
        Err(Error::InvalidValue)
    );
    let too_many = signers(MAX_MULTISIG_SIGNERS + 1);
    assert_eq!(
        base_accounts().with_multisig_signers(&too_many),
        Err(Error::InvalidValue)
    );

    let max_signers = signers(MAX_MULTISIG_SIGNERS);
    let max = multisig(base_accounts(), Some(TOKEN_2022_PROGRAM), &max_signers);
    let mut twelve_signers = AssociatedTokenInstruction::RecoverNestedMultisig(max)
        .instruction(MAX_SIGNERS)
        .unwrap();
    twelve_signers.accounts.push(AccountMeta {
        address: signers(MAX_MULTISIG_SIGNERS + 1)[MAX_MULTISIG_SIGNERS],
        role: AccountRole::ReadonlySigner,
    });
    assert_eq!(
        parse_instruction(&twelve_signers, OVER_LIMIT),
        Err(Error::InvalidValue)
    );

    let mut eighth_without_signers = mixed_instruction();
    eighth_without_signers.accounts.truncate(EIGHT_ACCOUNTS);
    eighth_without_signers.accounts[WALLET_INDEX].role = AccountRole::Writable;
    assert_eq!(
        parse_instruction(&eighth_without_signers, TWO_SIGNERS),
        Err(Error::InvalidValue)
    );

    let mut nine_with_signer_wallet = mixed_instruction();
    nine_with_signer_wallet
        .accounts
        .truncate(ONE_SIGNER_ACCOUNTS);
    nine_with_signer_wallet.accounts[WALLET_INDEX].role = AccountRole::WritableSigner;
    assert_eq!(
        parse_instruction(&nine_with_signer_wallet, TWO_SIGNERS),
        Err(Error::InvalidValue)
    );
}

#[test]
fn multisig_round_trip_after_editing_token_program() {
    let mut value = multisig(base_accounts(), None, &signers(1));
    value.accounts.token_program = TOKEN_2022_PROGRAM;
    let instruction = AssociatedTokenInstruction::RecoverNestedMultisig(value)
        .instruction(ONE_SIGNER)
        .unwrap();
    assert_eq!(
        instruction.accounts[TOKEN_PROGRAM_INDEX].address,
        TOKEN_2022_PROGRAM
    );
    assert_eq!(
        parse_instruction(&instruction, ONE_SIGNER),
        Ok(AssociatedTokenInstruction::RecoverNestedMultisig(value))
    );
}

#[test]
fn multisig_preserves_duplicate_signer_addresses() {
    let first = signers(1)[0];
    let value = multisig(base_accounts(), None, &[first, first]);
    assert_eq!(value.signers(), [first, first]);
    let metadata = value.metadata();
    assert_eq!(metadata[FIRST_SIGNER_INDEX].address, first);
    assert_eq!(metadata[FIRST_SIGNER_INDEX + 1].address, first);
    assert_eq!(
        metadata[FIRST_SIGNER_INDEX].role,
        AccountRole::ReadonlySigner
    );
}

#[test]
fn multisig_every_wrong_role_rejects() {
    let instruction = mixed_instruction();
    let all_roles = [
        AccountRole::Readonly,
        AccountRole::Writable,
        AccountRole::ReadonlySigner,
        AccountRole::WritableSigner,
    ];

    for (index, other) in (0..instruction.accounts.len())
        .flat_map(|index| all_roles.iter().copied().map(move |role| (index, role)))
    {
        if other == instruction.accounts[index].role {
            continue;
        }

        let mut bad = instruction.clone();
        bad.accounts[index].role = other;
        assert_eq!(
            parse_instruction(&bad, TWO_SIGNERS),
            Err(Error::InvalidValue)
        );
    }
}

#[test]
fn multisig_order_missing_and_extra_accounts_reject() {
    let instruction = mixed_instruction();
    let mut swapped_top = instruction.clone();
    swapped_top.accounts.swap(0, 1);
    assert_eq!(
        parse_instruction(&swapped_top, TWO_SIGNERS),
        Err(Error::InvalidValue)
    );

    let mut swapped_signer_slot = instruction.clone();
    swapped_signer_slot
        .accounts
        .swap(NESTED_PROGRAM_INDEX, FIRST_SIGNER_INDEX);
    assert_eq!(
        parse_instruction(&swapped_signer_slot, TWO_SIGNERS),
        Err(Error::InvalidValue)
    );

    let mut missing_nested_program = instruction.clone();
    missing_nested_program.accounts.remove(NESTED_PROGRAM_INDEX);
    assert_eq!(
        parse_instruction(&missing_nested_program, TWO_SIGNERS),
        Err(Error::InvalidValue)
    );

    let mut extra_non_signer = instruction;
    extra_non_signer.accounts.push(AccountMeta {
        address: signers(3)[2],
        role: AccountRole::Readonly,
    });
    assert_eq!(
        parse_instruction(&extra_non_signer, EXTRA_ACCOUNT_LIMIT),
        Err(Error::InvalidValue)
    );
}

#[test]
fn multisig_wire_discriminator_lengths_and_budgets_reject() {
    let instruction = mixed_instruction();
    let mut bad = instruction.clone();
    bad.program_address = SYSTEM_PROGRAM;
    assert_eq!(
        parse_instruction(&bad, TWO_SIGNERS),
        Err(Error::InvalidValue)
    );

    bad = instruction.clone();
    bad.data.clear();
    assert_eq!(parse_instruction(&bad, TWO_SIGNERS), Err(Error::Truncated));

    bad.data = vec![2, 0];
    assert_eq!(parse_instruction(&bad, TRAILING), Err(Error::TrailingBytes));

    for tag in 4..=255 {
        bad.data = vec![tag];
        assert_eq!(
            parse_instruction(&bad, TWO_SIGNERS),
            Err(Error::InvalidDiscriminator)
        );
    }

    let value = multisig(base_accounts(), Some(TOKEN_2022_PROGRAM), &signers(2));
    let value = AssociatedTokenInstruction::RecoverNestedMultisig(value);
    assert_eq!(value.instruction(ZERO_BYTES), Err(Error::LimitExceeded));
    assert_eq!(
        value.instruction(TOO_FEW_ACCOUNTS),
        Err(Error::LimitExceeded)
    );
    assert_eq!(
        parse_instruction(&instruction, ZERO_BYTES),
        Err(Error::LimitExceeded)
    );
    assert_eq!(
        parse_instruction(&instruction, TOO_FEW_ACCOUNTS),
        Err(Error::LimitExceeded)
    );
}
