use solana_kit_associated_token_account::*;
use solana_kit_core::{
    AccountMeta, AccountRole, Address, Instruction,
    codecs::{Error, Limits},
};

const SEVEN_ACCOUNTS: usize = 7;
const EIGHT_ACCOUNTS: usize = 8;
const SHORT_ACCOUNTS: usize = 6;
const NESTED_PROGRAM_INDEX: usize = 7;

const SEVEN: Limits = Limits::new(1, 7);
const EIGHT: Limits = Limits::new(1, 8);
const TRAILING: Limits = Limits::new(2, 8);
const EXTRA: Limits = Limits::new(1, 9);
const ZERO_BYTES: Limits = Limits::new(0, 8);

fn accounts() -> RecoverNestedAccounts {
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

fn addresses() -> Vec<Address> {
    let mut expected: Vec<_> = (1..=6)
        .map(|byte| Address::from_bytes([byte; 32]))
        .collect();
    expected.push(TOKEN_PROGRAM);
    expected
}

fn roles(accounts: &[AccountMeta]) -> Vec<AccountRole> {
    accounts.iter().map(|account| account.role).collect()
}

#[test]
fn seven_account_recovery_api_and_wire_stay_unchanged() {
    let value = accounts();
    let metadata = value.metadata();
    let expected = addresses();
    assert_eq!(metadata.len(), SEVEN_ACCOUNTS);
    assert_eq!(
        metadata
            .iter()
            .map(|account| account.address)
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(
        roles(&metadata),
        [
            AccountRole::Writable,
            AccountRole::Readonly,
            AccountRole::Writable,
            AccountRole::Readonly,
            AccountRole::Readonly,
            AccountRole::WritableSigner,
            AccountRole::Readonly,
        ]
    );

    let instruction = AssociatedTokenInstruction::RecoverNested(value)
        .instruction(SEVEN)
        .unwrap();
    assert_eq!(instruction.program_address, PROGRAM);
    assert_eq!(instruction.data, [2]);
    assert_eq!(instruction.accounts.as_slice(), &metadata);
    assert_eq!(
        parse_instruction(&instruction, SEVEN),
        Ok(AssociatedTokenInstruction::RecoverNested(value))
    );
    assert_eq!(
        parse_instruction(&instruction, EIGHT),
        Ok(AssociatedTokenInstruction::RecoverNested(value))
    );
}

#[test]
fn mixed_program_wire_preserves_positions_and_roles() {
    let value = accounts().with_nested_token_program(TOKEN_2022_PROGRAM);
    let direct = RecoverNestedWithProgramAccounts {
        accounts: accounts(),
        nested_token_program: TOKEN_2022_PROGRAM,
    };
    assert_eq!(value, direct);

    let metadata = value.metadata();
    let mut expected = addresses();
    expected.push(TOKEN_2022_PROGRAM);
    assert_eq!(metadata.len(), EIGHT_ACCOUNTS);
    assert_eq!(
        metadata
            .iter()
            .map(|account| account.address)
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(
        roles(&metadata),
        [
            AccountRole::Writable,
            AccountRole::Readonly,
            AccountRole::Writable,
            AccountRole::Readonly,
            AccountRole::Readonly,
            AccountRole::WritableSigner,
            AccountRole::Readonly,
            AccountRole::Readonly,
        ]
    );
    assert_eq!(
        metadata[NESTED_PROGRAM_INDEX],
        AccountMeta {
            address: TOKEN_2022_PROGRAM,
            role: AccountRole::Readonly,
        }
    );

    let instruction = AssociatedTokenInstruction::RecoverNestedWithProgram(value)
        .instruction(EIGHT)
        .unwrap();
    assert_eq!(instruction.program_address, PROGRAM);
    assert_eq!(instruction.data, [2]);
    assert_eq!(instruction.accounts.as_slice(), &metadata);
    assert_eq!(
        parse_instruction(&instruction, EIGHT),
        Ok(AssociatedTokenInstruction::RecoverNestedWithProgram(value))
    );
}

#[test]
fn reversed_and_redundant_nested_programs_round_trip() {
    let reversed = RecoverNestedAccounts {
        token_program: TOKEN_2022_PROGRAM,
        ..accounts()
    }
    .with_nested_token_program(TOKEN_PROGRAM);
    let reversed_instruction = AssociatedTokenInstruction::RecoverNestedWithProgram(reversed)
        .instruction(EIGHT)
        .unwrap();
    assert_eq!(
        reversed_instruction.accounts[NESTED_PROGRAM_INDEX - 1].address,
        TOKEN_2022_PROGRAM
    );
    assert_eq!(
        reversed_instruction.accounts[NESTED_PROGRAM_INDEX].address,
        TOKEN_PROGRAM
    );
    assert_eq!(
        parse_instruction(&reversed_instruction, EIGHT),
        Ok(AssociatedTokenInstruction::RecoverNestedWithProgram(
            reversed
        ))
    );

    let redundant = accounts().with_nested_token_program(TOKEN_PROGRAM);
    let redundant_instruction = AssociatedTokenInstruction::RecoverNestedWithProgram(redundant)
        .instruction(EIGHT)
        .unwrap();
    assert_eq!(redundant_instruction.accounts.len(), EIGHT_ACCOUNTS);
    assert_eq!(
        redundant_instruction.accounts[NESTED_PROGRAM_INDEX].address,
        TOKEN_PROGRAM
    );
    assert_eq!(
        parse_instruction(&redundant_instruction, EIGHT),
        Ok(AssociatedTokenInstruction::RecoverNestedWithProgram(
            redundant
        ))
    );
}

fn mixed_instruction() -> Instruction {
    AssociatedTokenInstruction::RecoverNestedWithProgram(
        accounts().with_nested_token_program(TOKEN_2022_PROGRAM),
    )
    .instruction(EIGHT)
    .unwrap()
}

#[test]
fn invalid_roles_and_extras_reject() {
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
        assert_eq!(parse_instruction(&bad, EIGHT), Err(Error::InvalidValue));
    }

    let mut bad = instruction.clone();
    bad.accounts.swap(0, 1);
    assert_eq!(parse_instruction(&bad, EIGHT), Err(Error::InvalidValue));

    for extra in [AccountRole::Readonly, AccountRole::ReadonlySigner] {
        let mut bad = instruction.clone();
        bad.accounts.push(AccountMeta {
            address: Address::from_bytes([8; 32]),
            role: extra,
        });
        assert_eq!(parse_instruction(&bad, EXTRA), Err(Error::InvalidValue));
    }

    let mut six = instruction.clone();
    six.accounts.truncate(SHORT_ACCOUNTS);
    assert_eq!(parse_instruction(&six, EIGHT), Err(Error::InvalidValue));

    let mut seven = instruction;
    seven.accounts.truncate(SEVEN_ACCOUNTS);
    assert_eq!(
        parse_instruction(&seven, EIGHT),
        Ok(AssociatedTokenInstruction::RecoverNested(accounts()))
    );
}

#[test]
fn discriminator_lengths_and_extras_reject() {
    let instruction = mixed_instruction();

    let mut bad = instruction.clone();
    bad.program_address = SYSTEM_PROGRAM;
    assert_eq!(parse_instruction(&bad, EIGHT), Err(Error::InvalidValue));

    bad = instruction.clone();
    bad.data.clear();
    assert_eq!(parse_instruction(&bad, EIGHT), Err(Error::Truncated));

    bad.data = vec![2, 0];
    assert_eq!(parse_instruction(&bad, TRAILING), Err(Error::TrailingBytes));

    for tag in 4..=255 {
        bad.data = vec![tag];
        assert_eq!(
            parse_instruction(&bad, EIGHT),
            Err(Error::InvalidDiscriminator)
        );
    }

    bad = instruction.clone();
    bad.data = vec![2];
    bad.accounts.push(AccountMeta {
        address: Address::from_bytes([9; 32]),
        role: AccountRole::Readonly,
    });
    assert_eq!(parse_instruction(&bad, EXTRA), Err(Error::InvalidValue));
}

#[test]
fn budgets_reject() {
    let instruction = mixed_instruction();
    let value = AssociatedTokenInstruction::RecoverNestedWithProgram(
        accounts().with_nested_token_program(TOKEN_2022_PROGRAM),
    );
    assert_eq!(value.instruction(ZERO_BYTES), Err(Error::LimitExceeded));
    assert_eq!(value.instruction(SEVEN), Err(Error::LimitExceeded));
    assert_eq!(
        parse_instruction(&instruction, ZERO_BYTES),
        Err(Error::LimitExceeded)
    );
    assert_eq!(
        parse_instruction(&instruction, SEVEN),
        Err(Error::LimitExceeded)
    );
}
