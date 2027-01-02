//! Stake initialization, excess withdrawal, staker authorization, delegation to
//! an owned vote fixture and deactivation.

use crate::util;
use solana_kit_core::{
    AccountMeta, AccountRole, Address, Instruction,
    crypto::Keypair,
    plans::{InstructionLeaf, InstructionPlan},
    sysvars::{CLOCK_ADDRESS, RENT_ADDRESS},
};
use solana_kit_program_integration::{CODEC_LIMITS, Error, IntegrationEnv, expect_custom_error};
use solana_kit_stake::{
    Authorize, AuthorizeAccounts, Authorized, Deactivate, DeactivateAccounts, PROGRAM,
    StakeAuthorize, StakeStateV2, Withdraw, WithdrawAccounts, create_stake_account_plan,
    decode_account, delegate_stake_plan,
};
use solana_kit_system::{CreateAccount, CreateAccountAccounts};

const VOTE_PROGRAM: Address = Address::from_bytes([
    7, 97, 72, 29, 53, 116, 116, 187, 124, 77, 118, 36, 235, 211, 189, 179, 216, 53, 94, 115, 209,
    16, 67, 252, 13, 163, 83, 128, 0, 0, 0, 0,
]);
const VOTE_STATE_SIZE: u64 = 3_762;
const STAKE_STATE_SIZE: u64 = 200;
const DELEGATED_LAMPORTS: u64 = 5_000_000_000;
const WITHDRAW_LAMPORTS: u64 = 1_000_000_000;
const ADDRESS_BYTES: usize = 32;
const COMMISSION: u8 = 0;

pub async fn run(env: &mut IntegrationEnv) -> Result<(), Error> {
    let vote = env.new_key().await?;
    create_vote_fixture(env, &vote).await?;

    let stake = env.new_key().await?;
    let stake_rent = env.rent(STAKE_STATE_SIZE).await?;
    initialize_stake(env, &stake, stake_rent).await?;
    withdraw_excess(env, stake.address(), stake_rent).await?;

    let staker = env.new_key().await?;
    authorize_staker(env, stake.address(), &staker).await?;
    delegate_stake(env, stake.address(), vote.address(), &staker).await?;
    deactivate_stake(env, stake.address(), &staker).await?;

    expect_second_deactivation_rejection(env, stake.address(), &staker).await
}

async fn initialize_stake(
    env: &IntegrationEnv,
    stake: &Keypair,
    stake_rent: u64,
) -> Result<(), Error> {
    let payer = env.payer_address();
    let plan = create_stake_account_plan(
        payer,
        stake.address(),
        stake_rent + DELEGATED_LAMPORTS + WITHDRAW_LAMPORTS,
        Authorized {
            staker: payer,
            withdrawer: payer,
        },
        None,
        CODEC_LIMITS,
    )?;
    let create = instructions(plan)?;
    env.submit(&create, &[env.payer(), stake]).await?;

    let initialized = decode_stake(env, stake.address()).await?;
    let StakeStateV2::Initialized(meta) = initialized.state else {
        panic!("expected an initialized stake account");
    };
    assert_eq!(meta.authorized.staker, payer);
    assert_eq!(meta.authorized.withdrawer, payer);
    assert_eq!(meta.rent_exempt_reserve, stake_rent);

    Ok(())
}

async fn withdraw_excess(
    env: &IntegrationEnv,
    stake: Address,
    stake_rent: u64,
) -> Result<(), Error> {
    let payer = env.payer_address();
    let withdraw = WithdrawAccounts {
        stake,
        recipient: payer,
        withdraw_authority: payer,
        lockup_authority: None,
    }
    .instruction(
        PROGRAM,
        &Withdraw {
            args: WITHDRAW_LAMPORTS,
        },
        &[],
        CODEC_LIMITS,
    )?;
    let signature = env.submit(&[withdraw], &[env.payer()]).await?;
    assert_eq!(env.balance(stake).await?, stake_rent + DELEGATED_LAMPORTS);
    println!("stake: {signature} withdrew {WITHDRAW_LAMPORTS} excess lamports");

    Ok(())
}

async fn authorize_staker(
    env: &IntegrationEnv,
    stake: Address,
    staker: &Keypair,
) -> Result<(), Error> {
    let payer = env.payer_address();
    let authorize = AuthorizeAccounts {
        stake,
        authority: payer,
        lockup_authority: None,
    }
    .instruction(
        PROGRAM,
        &Authorize {
            arg0: staker.address(),
            arg1: StakeAuthorize::Staker,
        },
        &[],
        CODEC_LIMITS,
    )?;
    let signature = env.submit(&[authorize], &[env.payer()]).await?;

    let authorized = decode_stake(env, stake).await?;
    let StakeStateV2::Initialized(meta) = authorized.state else {
        panic!("expected an initialized stake account after authorization");
    };
    assert_eq!(meta.authorized.staker, staker.address());
    assert_eq!(meta.authorized.withdrawer, payer);
    println!("stake: {signature} authorized staker {}", staker.address());

    Ok(())
}

async fn delegate_stake(
    env: &IntegrationEnv,
    stake: Address,
    vote: Address,
    staker: &Keypair,
) -> Result<(), Error> {
    let plan = delegate_stake_plan(stake, vote, staker.address(), CODEC_LIMITS)?;
    let delegate = instructions(plan)?;
    let signature = env.submit(&delegate, &[env.payer(), staker]).await?;

    let delegated = decode_stake(env, stake).await?;
    let StakeStateV2::Stake(payload) = delegated.state else {
        panic!("expected a delegated stake account");
    };
    assert_eq!(payload.item1.delegation.voter_pubkey, vote);
    assert_eq!(payload.item1.delegation.stake, DELEGATED_LAMPORTS);
    assert_eq!(payload.item1.delegation.deactivation_epoch.value, u64::MAX);
    println!("stake: {signature} delegated {DELEGATED_LAMPORTS} lamports to vote {vote}");

    Ok(())
}

async fn deactivate_stake(
    env: &IntegrationEnv,
    stake: Address,
    staker: &Keypair,
) -> Result<(), Error> {
    let deactivate = DeactivateAccounts {
        stake,
        stake_authority: staker.address(),
    }
    .instruction(PROGRAM, &Deactivate {}, &[], CODEC_LIMITS)?;
    let signature = env.submit(&[deactivate], &[env.payer(), staker]).await?;

    let deactivated = decode_stake(env, stake).await?;
    let StakeStateV2::Stake(payload) = deactivated.state else {
        panic!("expected a deactivating stake account");
    };
    assert_ne!(payload.item1.delegation.deactivation_epoch.value, u64::MAX);
    println!(
        "stake: {signature} deactivated at epoch {}",
        payload.item1.delegation.deactivation_epoch.value
    );

    Ok(())
}

async fn create_vote_fixture(env: &IntegrationEnv, vote: &Keypair) -> Result<(), Error> {
    let payer = env.payer_address();
    let create = CreateAccount {
        lamports: env.rent(VOTE_STATE_SIZE).await?,
        space: VOTE_STATE_SIZE,
        program_address: VOTE_PROGRAM,
    }
    .instruction(
        CreateAccountAccounts {
            payer,
            new_account: vote.address(),
        },
        CODEC_LIMITS,
    )?;
    let initialize = Instruction {
        program_address: VOTE_PROGRAM,
        accounts: vec![
            AccountMeta {
                address: vote.address(),
                role: AccountRole::Writable,
            },
            AccountMeta {
                address: RENT_ADDRESS,
                role: AccountRole::Readonly,
            },
            AccountMeta {
                address: CLOCK_ADDRESS,
                role: AccountRole::Readonly,
            },
            AccountMeta {
                address: payer,
                role: AccountRole::ReadonlySigner,
            },
        ],
        data: vote_initialize_data(payer, payer, payer),
    };
    env.submit(&[create, initialize], &[env.payer(), vote])
        .await?;

    let account = env.account(vote.address()).await?.expect("vote exists");
    assert_eq!(account.owner, VOTE_PROGRAM);
    assert_eq!(account.space, VOTE_STATE_SIZE);
    println!(
        "stake: created a {VOTE_STATE_SIZE}-byte vote fixture at {}",
        vote.address()
    );

    Ok(())
}

fn vote_initialize_data(node: Address, voter: Address, withdrawer: Address) -> Vec<u8> {
    let mut data = Vec::with_capacity(4 + ADDRESS_BYTES + ADDRESS_BYTES + ADDRESS_BYTES + 1);
    data.extend_from_slice(&0_u32.to_le_bytes());
    data.extend_from_slice(node.as_bytes());
    data.extend_from_slice(voter.as_bytes());
    data.extend_from_slice(withdrawer.as_bytes());
    data.push(COMMISSION);

    data
}

fn instructions(plan: InstructionPlan) -> Result<Vec<Instruction>, Error> {
    plan.flatten()
        .into_iter()
        .map(|leaf| match leaf {
            InstructionLeaf::Instruction(instruction) => Ok(instruction.clone()),
            InstructionLeaf::Packer(_) => Err(Error::Client(
                "stake plan unexpectedly contained a packer leaf",
            )),
        })
        .collect()
}

async fn decode_stake(
    env: &IntegrationEnv,
    address: Address,
) -> Result<solana_kit_stake::StakeStateAccount, Error> {
    let account = env.account(address).await?.expect("stake account exists");
    let decoded = decode_account(account, CODEC_LIMITS)?;

    Ok(decoded.data)
}

async fn expect_second_deactivation_rejection(
    env: &IntegrationEnv,
    stake: Address,
    staker: &Keypair,
) -> Result<(), Error> {
    let deactivate = DeactivateAccounts {
        stake,
        stake_authority: staker.address(),
    }
    .instruction(PROGRAM, &Deactivate {}, &[], CODEC_LIMITS)?;
    let error = env
        .submit(&[deactivate], &[env.payer(), staker])
        .await
        .expect_err("an already deactivating stake account cannot deactivate twice");

    expect_custom_error(&error, 0, 2);
    println!("stake: second deactivation rejected with custom error 2 (AlreadyDeactivated)");

    Ok(())
}

#[tokio::test]
async fn creates_delegates_and_deactivates_stake_with_a_vote_fixture() {
    let mut env = util::start().await;
    let result = run(&mut env).await;
    let cleanup = env.close().await;

    util::finish(result, cleanup);
}
