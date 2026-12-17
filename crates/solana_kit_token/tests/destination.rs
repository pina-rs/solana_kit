//! Snapshot validation is independent of plan construction and network access.
use solana_kit_associated_token_account::AssociatedTokenSeeds;
use solana_kit_core::{
    Address,
    accounts::{Account, MaybeEncodedAccount as Snapshot},
    address_constants::{SYSTEM_PROGRAM, TOKEN2022_PROGRAM},
    codecs::Encoder,
};
use solana_kit_token::{
    AccountState, InvalidTokenTransferDestinationReason as Reason, PROGRAM, Token, TokenCodec,
    TokenTransferDestination as Input, TokenTransferDestinationConfig as Config,
    TokenTransferDestinationError as Error, assert_valid_token_transfer_destination as validate,
};

const WALLET: Address = Address::from_bytes([3; 32]);
const MINT: Address = Address::from_bytes([4; 32]);
const OTHER: Address = Address::from_bytes([5; 32]);
const TOKEN_SIZE: usize = 165;
const MULTISIG_SIZE: usize = 355;
const STATE_OFFSET: usize = 108;
const DELEGATE_TAG: usize = 72;
const ACCOUNT_TYPE: u8 = 2;

fn transfer() -> Input {
    Input {
        mint: MINT,
        recipient: WALLET,
        // Independent destination from the transfer plan fixture.
        destination: "CxX9kqQpBX4PczGhFTxU4WmHjknEgpNtUAR9LbJCSw8u"
            .parse()
            .unwrap(),
    }
}

fn associated(recipient: Address, config: Config) -> Input {
    let destination = AssociatedTokenSeeds {
        owner: recipient,
        mint: MINT,
        token_program: config.token_program,
    }
    .find_with_program(config.associated_token_program)
    .unwrap()
    .address();
    Input {
        recipient,
        destination,
        mint: MINT,
    }
}

fn present(address: Address, owner: Address, data: Vec<u8>) -> Snapshot {
    Snapshot::Present(Account {
        address,
        owner,
        space: data.len() as u64,
        data,
        lamports: 1,
        executable: false,
        rent_epoch: None,
    })
}

fn wallet() -> Snapshot {
    present(WALLET, SYSTEM_PROGRAM, vec![])
}

fn token(mint: Address, owner: Address, state: AccountState) -> Vec<u8> {
    TokenCodec
        .encode(
            &Token {
                mint,
                owner,
                state,
                amount: 0,
                delegate: None,
                is_native: None,
                delegated_amount: 0,
                close_authority: None,
            },
            TOKEN_SIZE,
        )
        .unwrap()
}

fn initialized() -> Vec<u8> {
    token(MINT, WALLET, AccountState::Initialized)
}

fn rejection(input: Input, recipient: &Snapshot, destination: &Snapshot, config: Config) -> Reason {
    let error = validate(input, recipient, destination, config).unwrap_err();

    let Error::Invalid {
        recipient,
        destination,
        reason,
        ..
    } = error
    else {
        panic!("unexpected input failure: {error}");
    };
    assert_eq!(
        (recipient, destination),
        (input.recipient, input.destination)
    );
    reason
}

#[test]
fn default_accepts_existing_and_missing_atas() {
    let input = transfer();
    let existing = present(input.destination, PROGRAM, initialized());
    let missing = Snapshot::Missing(input.destination);
    validate(input, &wallet(), &existing, Config::default()).unwrap();
    validate(input, &wallet(), &missing, Config::default()).unwrap();

    let strict = Config {
        allow_missing_associated_token_account: false,
        ..Config::default()
    };
    assert_eq!(
        rejection(input, &wallet(), &missing, strict),
        Reason::MissingTokenAccount
    );
    let error = validate(input, &wallet(), &missing, strict).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("{ allowMissingAssociatedTokenAccount: true }")
    );
}

#[test]
fn snapshot_substitution_precedes_all_policy_exceptions() {
    let input = transfer();
    let config = Config {
        allow_non_associated_token_account: true,
        allow_unfunded_recipient: true,
        ..Config::default()
    };
    let missing = Snapshot::Missing(input.destination);

    for wrong in [
        Snapshot::Missing(OTHER),
        present(OTHER, SYSTEM_PROGRAM, vec![]),
    ] {
        assert_eq!(
            validate(input, &wrong, &missing, config),
            Err(Error::SnapshotMismatch {
                expected: WALLET,
                actual: OTHER
            })
        );
    }

    for wrong in [
        Snapshot::Missing(OTHER),
        present(OTHER, PROGRAM, initialized()),
    ] {
        assert_eq!(
            validate(input, &wallet(), &wrong, config),
            Err(Error::SnapshotMismatch {
                expected: input.destination,
                actual: OTHER
            })
        );
    }
}

#[test]
fn recipient_checks_precede_curve_then_association() {
    let pda = transfer().destination;
    let input = Input {
        recipient: pda,
        destination: OTHER,
        mint: MINT,
    };
    let absent = Snapshot::Missing(pda);
    let missing = Snapshot::Missing(OTHER);
    let wrong = present(pda, PROGRAM, vec![]);
    let strict = Config {
        allow_off_curve: false,
        ..Config::default()
    };

    assert_eq!(
        rejection(input, &wrong, &missing, strict),
        Reason::UnexpectedOwner { owner: PROGRAM }
    );
    assert_eq!(
        rejection(input, &absent, &missing, strict),
        Reason::UnfundedRecipient
    );
    let funded = present(pda, SYSTEM_PROGRAM, vec![]);
    assert_eq!(
        rejection(input, &funded, &missing, strict),
        Reason::OffCurve
    );
    let allow_new = Config {
        allow_unfunded_recipient: true,
        ..strict
    };
    assert_eq!(
        rejection(input, &absent, &missing, allow_new),
        Reason::OffCurve
    );
    assert_eq!(
        rejection(input, &funded, &missing, Config::default()),
        Reason::AtaMismatch
    );

    let ata = associated(pda, Config::default());
    let missing_ata = Snapshot::Missing(ata.destination);
    validate(ata, &funded, &missing_ata, Config::default()).unwrap();
    let allow_both = Config {
        allow_off_curve: true,
        ..allow_new
    };
    validate(ata, &absent, &missing_ata, allow_both).unwrap();
}

#[test]
fn non_associated_override_still_requires_an_existing_valid_token() {
    let input = Input {
        destination: OTHER,
        ..transfer()
    };
    let existing = present(OTHER, PROGRAM, initialized());
    assert_eq!(
        rejection(input, &wallet(), &existing, Config::default()),
        Reason::AtaMismatch
    );
    let config = Config {
        allow_non_associated_token_account: true,
        ..Config::default()
    };
    validate(input, &wallet(), &existing, config).unwrap();

    let absent = Snapshot::Missing(OTHER);
    assert_eq!(
        rejection(input, &wallet(), &absent, config),
        Reason::MissingTokenAccount
    );
    let error = validate(input, &wallet(), &absent, config).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!(
            "Refusing to transfer tokens to {OTHER}: it has no account on-chain, and only an \
             associated token account can be created as part of the transfer."
        )
    );
}

#[test]
fn token_checks_apply_in_order_even_at_the_correct_ata() {
    let cases = [
        (
            OTHER,
            OTHER,
            AccountState::Uninitialized,
            Reason::NotTokenAccount,
        ),
        (
            OTHER,
            OTHER,
            AccountState::Frozen,
            Reason::MintMismatch { mint: OTHER },
        ),
        (
            MINT,
            OTHER,
            AccountState::Frozen,
            Reason::TokenOwnerMismatch { token_owner: OTHER },
        ),
        (MINT, WALLET, AccountState::Frozen, Reason::Frozen),
    ];

    for (mint, owner, state, expected) in cases {
        let data = token(mint, owner, state);
        let input = transfer();
        let account = present(input.destination, PROGRAM, data.clone());
        assert_eq!(
            rejection(input, &wallet(), &account, Config::default()),
            expected
        );

        let config = Config {
            allow_non_associated_token_account: true,
            ..Config::default()
        };
        let other = Input {
            destination: OTHER,
            ..input
        };
        assert_eq!(
            rejection(other, &wallet(), &present(OTHER, PROGRAM, data), config),
            expected
        );
    }
}

#[test]
fn malformed_base_and_wrong_program_are_not_token_accounts() {
    let input = transfer();
    let invalid = |owner, data| {
        let account = present(input.destination, owner, data);
        assert_eq!(
            rejection(input, &wallet(), &account, Config::default()),
            Reason::NotTokenAccount
        );
    };
    invalid(TOKEN2022_PROGRAM, initialized());
    invalid(PROGRAM, vec![]);
    invalid(PROGRAM, initialized()[..TOKEN_SIZE - 1].to_vec());
    invalid(PROGRAM, extended(ACCOUNT_TYPE));

    for offset in [STATE_OFFSET, DELEGATE_TAG] {
        let mut data = initialized();
        data[offset] = u8::MAX;
        invalid(PROGRAM, data);
    }
}

fn extended(marker: u8) -> Vec<u8> {
    let mut data = initialized();
    data.push(marker);
    data
}

#[test]
fn token_2022_checks_account_type_and_excludes_multisig_sizes() {
    let config = Config {
        token_program: TOKEN2022_PROGRAM,
        ..Config::default()
    };
    let input = associated(WALLET, config);
    assert_ne!(input.destination, transfer().destination);
    let account = |data| present(input.destination, TOKEN2022_PROGRAM, data);
    let mut long = extended(ACCOUNT_TYPE);
    long.resize(MULTISIG_SIZE + 1, 0);

    for data in [initialized(), extended(ACCOUNT_TYPE), long] {
        validate(input, &wallet(), &account(data), config).unwrap();
    }

    let mut multisig = extended(ACCOUNT_TYPE);
    multisig.resize(MULTISIG_SIZE, 0);

    for data in [multisig, extended(0), extended(1), extended(3)] {
        assert_eq!(
            rejection(input, &wallet(), &account(data), config),
            Reason::NotTokenAccount
        );
    }

    let classic = present(input.destination, PROGRAM, initialized());
    assert_eq!(
        rejection(input, &wallet(), &classic, config),
        Reason::NotTokenAccount
    );
    let mut reassigned = token(MINT, OTHER, AccountState::Initialized);
    reassigned.push(ACCOUNT_TYPE);
    assert_eq!(
        rejection(input, &wallet(), &account(reassigned), config),
        Reason::TokenOwnerMismatch { token_owner: OTHER }
    );
}

#[test]
fn custom_programs_bind_recipient_derivation_and_token_owner_independently() {
    let config = Config {
        program_owner: OTHER,
        token_program: Address::from_bytes([7; 32]),
        associated_token_program: Address::from_bytes([9; 32]),
        ..Config::default()
    };
    let input = Input {
        destination: "AWuSAwMmNtEny1hf4BitXHcJQBHBr2G8QsM15t2D37Sj"
            .parse()
            .unwrap(),
        ..transfer()
    };
    let recipient = present(WALLET, OTHER, vec![]);
    let existing = present(
        input.destination,
        config.token_program,
        extended(ACCOUNT_TYPE),
    );
    validate(input, &recipient, &existing, config).unwrap();
    let canonical = Config {
        associated_token_program: Config::default().associated_token_program,
        ..config
    };
    assert_eq!(
        rejection(input, &recipient, &existing, canonical),
        Reason::AtaMismatch
    );
}

#[test]
fn recipient_program_override_is_independent_of_the_destination_program() {
    let config = Config {
        program_owner: TOKEN2022_PROGRAM,
        allow_unfunded_recipient: true,
        ..Config::default()
    };
    let input = transfer();
    let recipient = present(WALLET, TOKEN2022_PROGRAM, vec![]);
    let destination = present(input.destination, PROGRAM, initialized());
    validate(input, &recipient, &destination, config).unwrap();

    let wrong_owner = rejection(input, &wallet(), &destination, config);
    assert_eq!(
        wrong_owner,
        Reason::UnexpectedOwner {
            owner: SYSTEM_PROGRAM
        }
    );
    assert_eq!(wrong_owner.as_str(), "unexpected-owner");

    let wrong_token = present(input.destination, TOKEN2022_PROGRAM, initialized());
    assert_eq!(
        rejection(input, &recipient, &wrong_token, config),
        Reason::NotTokenAccount
    );
}

#[test]
fn strict_curve_policy_accepts_an_on_curve_recipient() {
    let mut basepoint = [0x66; 32];
    basepoint[0] = 0x58;
    let config = Config {
        allow_off_curve: false,
        ..Config::default()
    };
    let input = associated(Address::from_bytes(basepoint), config);
    let recipient = present(input.recipient, SYSTEM_PROGRAM, vec![]);
    validate(
        input,
        &recipient,
        &Snapshot::Missing(input.destination),
        config,
    )
    .unwrap();
}
