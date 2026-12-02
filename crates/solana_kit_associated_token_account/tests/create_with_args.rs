use solana_kit_associated_token_account::*;
use solana_kit_core::{
    AccountRole, Address,
    codecs::{Error, Limits},
};

const DATA_LIMIT: usize = 7;
const ACCOUNT_LIMIT: usize = 7;
const LIMITS: Limits = Limits::new(DATA_LIMIT, ACCOUNT_LIMIT);
const BUMP: u8 = 253;
const LENGTH: u32 = 0x0403_0201;
const RENT_MARK: u8 = 9;
const UNKNOWN_MODE: u8 = 2;
const UNKNOWN_TAG: u8 = 4;

fn accounts() -> CreateAccounts {
    CreateAccounts {
        payer: Address::from_bytes([1; 32]),
        associated_token: Address::from_bytes([2; 32]),
        owner: Address::from_bytes([3; 32]),
        mint: Address::from_bytes([4; 32]),
        system_program: SYSTEM_PROGRAM,
        token_program: TOKEN_PROGRAM,
    }
}

fn value(
    mode: CreateMode,
    bump: Option<u8>,
    account_len: Option<u32>,
    rent: bool,
) -> CreateWithArgs {
    CreateWithArgs {
        accounts: accounts(),
        rent_sysvar: rent.then_some(Address::from_bytes([RENT_MARK; 32])),
        mode,
        bump,
        account_len,
    }
}

fn payload(mode: u8, bump: u8, length: u32) -> [u8; DATA_LIMIT] {
    let mut data = [0; DATA_LIMIT];
    data[0] = 3;
    data[1] = mode;
    data[2] = bump;
    data[3..].copy_from_slice(&length.to_le_bytes());
    data
}

#[test]
fn wire_vectors_round_trip() {
    let cases = [
        (
            value(CreateMode::Always, None, None, false),
            payload(0, 0, 0),
        ),
        (
            value(CreateMode::Idempotent, Some(BUMP), None, false),
            payload(1, BUMP, 0),
        ),
        (
            value(CreateMode::Always, None, Some(LENGTH), false),
            payload(0, 0, LENGTH),
        ),
        (
            value(CreateMode::Idempotent, Some(BUMP), Some(LENGTH), true),
            payload(1, BUMP, LENGTH),
        ),
    ];

    for (value, data) in cases {
        let built = AssociatedTokenInstruction::CreateWithArgs(value)
            .instruction(LIMITS)
            .unwrap();
        assert_eq!(built.data, data);
        assert_eq!(
            parse_instruction(&built, LIMITS).unwrap(),
            AssociatedTokenInstruction::CreateWithArgs(value)
        );
    }
}

#[test]
fn rent_sysvar_is_an_optional_readonly_account() {
    let built =
        AssociatedTokenInstruction::CreateWithArgs(value(CreateMode::Always, None, None, true))
            .instruction(LIMITS)
            .unwrap();

    assert_eq!(built.accounts.len(), ACCOUNT_LIMIT);
    assert_eq!(
        built.accounts[ACCOUNT_LIMIT - 1].role,
        AccountRole::Readonly
    );
    assert_eq!(
        parse_instruction(&built, LIMITS).unwrap(),
        AssociatedTokenInstruction::CreateWithArgs(value(CreateMode::Always, None, None, true))
    );
}

fn rented() -> solana_kit_core::Instruction {
    AssociatedTokenInstruction::CreateWithArgs(value(CreateMode::Always, None, None, true))
        .instruction(LIMITS)
        .unwrap()
}

#[test]
fn zero_hints_and_short_budgets_reject() {
    let zero_bump = value(CreateMode::Always, Some(0), None, false);
    assert_eq!(
        AssociatedTokenInstruction::CreateWithArgs(zero_bump).instruction(LIMITS),
        Err(Error::InvalidValue)
    );

    let zero_length = value(CreateMode::Always, None, Some(0), false);
    assert_eq!(
        AssociatedTokenInstruction::CreateWithArgs(zero_length).instruction(LIMITS),
        Err(Error::InvalidValue)
    );

    let valid = value(CreateMode::Always, None, None, false);
    assert_eq!(
        AssociatedTokenInstruction::CreateWithArgs(valid)
            .instruction(Limits::new(DATA_LIMIT - 1, ACCOUNT_LIMIT)),
        Err(Error::LimitExceeded)
    );
}

#[test]
fn short_and_trailing_payloads_reject() {
    let mut bad = rented();
    bad.data = vec![3];
    assert_eq!(parse_instruction(&bad, LIMITS), Err(Error::Truncated));

    bad.data = payload(0, 0, 0)[..DATA_LIMIT - 1].to_vec();
    assert_eq!(parse_instruction(&bad, LIMITS), Err(Error::Truncated));

    bad.data = payload(0, 0, 0).to_vec();
    bad.data.push(1);
    assert_eq!(
        parse_instruction(&bad, Limits::new(DATA_LIMIT + 1, ACCOUNT_LIMIT)),
        Err(Error::TrailingBytes)
    );
}

#[test]
fn unknown_mode_tag_and_rent_role_reject() {
    let mut bad = rented();
    bad.data = payload(UNKNOWN_MODE, 0, 0).to_vec();
    assert_eq!(parse_instruction(&bad, LIMITS), Err(Error::InvalidValue));

    bad.data = vec![UNKNOWN_TAG];
    assert_eq!(
        parse_instruction(&bad, LIMITS),
        Err(Error::InvalidDiscriminator)
    );

    bad.data = payload(0, 0, 0).to_vec();
    bad.accounts.push(bad.accounts[ACCOUNT_LIMIT - 1]);
    assert_eq!(
        parse_instruction(&bad, Limits::new(DATA_LIMIT, ACCOUNT_LIMIT + 1)),
        Err(Error::InvalidValue)
    );

    bad.accounts.pop();
    bad.accounts[ACCOUNT_LIMIT - 1].role = AccountRole::Writable;
    assert_eq!(parse_instruction(&bad, LIMITS), Err(Error::InvalidValue));
}
