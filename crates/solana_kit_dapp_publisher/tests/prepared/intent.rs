//! Mutations are signed after editing, so a stale signature cannot mask an intent failure.
use super::checks::{Outcome, require};
use super::{
    Address, Error, PublicationPolicy, Version, support::*, validate_prepared_transaction,
};
use alloc::{vec, vec::Vec};
use solana_kit_core::crypto::Keypair;

const MAX_UNITS: u32 = 1_400_000;
const DEFAULT_MAX_PRICE: u64 = 71_428;
const MILLION_UNIT_MAX_PRICE: u64 = 100_000;

fn templates() -> Result<[(RawTransaction, PublicationPolicy<'static>); 2], &'static str> {
    Ok([
        (RawTransaction::release()?, release_policy()),
        (
            RawTransaction::verification()?,
            verification_policy(payer().address()),
        ),
    ])
}

fn wire(fixture: &RawTransaction, policy: PublicationPolicy<'_>) -> Result<Vec<u8>, &'static str> {
    match policy {
        PublicationPolicy::ReleaseMint { .. } => fixture.signed_mint(),
        PublicationPolicy::VerifyCollection { .. } => fixture.wire(&[]),
    }
}

fn reject(fixture: &RawTransaction, policy: PublicationPolicy<'_>) -> Outcome {
    let bytes = wire(fixture, policy)?;
    require(
        validate_prepared_transaction(&bytes, policy, LIMITS).is_err(),
        "altered transaction sealed",
    )
}

fn limit(units: u32) -> Vec<u8> {
    let mut data = vec![2];
    data.extend_from_slice(&units.to_le_bytes());
    data
}

fn price(micro_lamports: u64) -> Vec<u8> {
    let mut data = vec![3];
    data.extend_from_slice(&micro_lamports.to_le_bytes());
    data
}

fn reorder_writable_accounts(fixture: &mut RawTransaction) {
    let first = fixture.signers;
    fixture
        .accounts
        .swap(usize::from(first), usize::from(first + 1));

    for index in fixture.calls.iter_mut().flat_map(|call| &mut call.accounts) {
        if *index == first {
            *index += 1;
        } else if *index == first + 1 {
            *index -= 1;
        }
    }
}

#[cfg_attr(test, test)]
pub fn bounded_prefixes_and_reordered_static_keys_preserve_signed_bytes() -> Outcome {
    for (mut fixture, policy) in templates()? {
        reorder_writable_accounts(&mut fixture);

        for prefix in [
            vec![],
            vec![limit(MAX_UNITS)],
            vec![price(DEFAULT_MAX_PRICE)],
            vec![limit(1_000_000), price(MILLION_UNIT_MAX_PRICE)],
            vec![limit(1), price(100_000_000_000)],
        ] {
            let mut candidate = fixture.clone();
            candidate.version = Version::V0;

            if !prefix.is_empty() {
                candidate.budget(prefix)?;
            }

            let bytes = wire(&candidate, policy)?;
            let sealed = validate_prepared_transaction(&bytes, policy, LIMITS)
                .map_err(|_| "valid prefix or remapping rejected")?;
            let message = candidate.message()?;
            let signed = sealed
                .attach_signature(payer().sign(&message))
                .map_err(|_| "valid prefixed transaction failed signing")?;
            require(
                signed.message().bytes() == message,
                "remapped bytes changed",
            )?;
        }
    }

    Ok(())
}

#[cfg_attr(test, test)]
pub fn only_exact_bounded_compute_budget_prefixes_are_allowed() -> Outcome {
    for (fixture, policy) in templates()? {
        for prefix in [
            vec![vec![]],
            vec![vec![1]],
            vec![vec![4, 0, 0, 0, 0]],
            vec![vec![2, 0]],
            vec![vec![3; 10]],
            vec![limit(0)],
            vec![limit(MAX_UNITS + 1)],
            vec![price(DEFAULT_MAX_PRICE + 1)],
            vec![price(u64::MAX)],
            vec![limit(1), price(100_000_000_001)],
            vec![limit(1_000_000), price(MILLION_UNIT_MAX_PRICE + 1)],
            vec![price(0), limit(1)],
            vec![limit(1), limit(2)],
            vec![price(1), price(2)],
        ] {
            let mut changed = fixture.clone();
            changed.budget(prefix)?;
            assert_rejected(
                &wire(&changed, policy)?,
                policy,
                LIMITS,
                Error::InvalidComputeBudget,
            )?;
        }
        let mut changed = fixture.clone();
        changed.budget(vec![limit(1)])?;
        changed.calls[0].accounts.push(0);
        assert_rejected(
            &wire(&changed, policy)?,
            policy,
            LIMITS,
            Error::InvalidComputeBudget,
        )?;
        changed.calls[0].accounts.clear();
        changed.calls.swap(0, 1);

        assert_rejected(
            &wire(&changed, policy)?,
            policy,
            LIMITS,
            Error::InvalidComputeBudget,
        )?;
    }

    Ok(())
}

#[cfg_attr(test, test)]
pub fn all_account_positions_privileges_and_calls_are_bound() -> Outcome {
    for (fixture, policy) in templates()? {
        let mut changed = fixture.clone();
        changed.version = Version::V1;
        assert_rejected(
            &wire(&changed, policy)?,
            policy,
            LIMITS,
            Error::UnsupportedVersion,
        )?;

        let mut changed = fixture.clone();
        changed.accounts.push(Address::from_bytes([9; 32]));
        changed.readonly += 1;
        reject(&changed, policy)?;
        changed.accounts.pop();
        reject(&changed, policy)?;
        changed.readonly -= 2;
        reject(&changed, policy)?;

        for index in usize::from(fixture.signers)..fixture.accounts.len() {
            let mut changed = fixture.clone();
            changed.accounts[index] = Address::from_bytes([9; 32]);
            reject(&changed, policy)?;
            changed.accounts[index] = fixture.accounts[0];
            reject(&changed, policy)?;
        }

        reject_changed_calls(&fixture, policy)?;
    }

    Ok(())
}

fn reject_changed_calls(fixture: &RawTransaction, policy: PublicationPolicy<'_>) -> Outcome {
    for (index, call) in fixture.calls.iter().enumerate() {
        let mut changed = fixture.clone();
        changed.calls.push(call.clone());
        reject(&changed, policy)?;
        changed.calls.pop();
        changed.calls.remove(index);
        reject(&changed, policy)?;

        for position in 0..call.accounts.len() {
            let mut changed = fixture.clone();
            let account = &mut changed.calls[index].accounts[position];
            *account = u8::from(*account == 0);
            reject(&changed, policy)?;
        }

        let mut changed = fixture.clone();
        changed.calls[index].accounts.push(0);
        reject(&changed, policy)?;

        changed.calls[index].accounts[0] = u8::MAX;
        changed.calls[index].accounts.pop();
        reject(&changed, policy)?;
        changed.calls[index].program = u8::MAX;
        changed.calls[index].accounts[0] = call.accounts[0];
        reject(&changed, policy)?;
    }

    Ok(())
}

#[cfg_attr(test, test)]
pub fn release_fields_recipient_and_supply_are_exact() -> Outcome {
    let fixture = RawTransaction::release()?;
    let mut changed = fixture.clone();
    changed.calls.swap(0, 1);
    reject(&changed, release_policy())?;
    changed = fixture.clone();
    changed.readonly_signers = 1;
    reject(&changed, release_policy())?;

    // Name, URI, fees, creator identity/verification/share, sale, mutability,
    // token standard, collection verification/key and print supply.
    for offset in [6, 17, 27, 34, 66, 67, 68, 69, 70, 72, 73, 110] {
        let mut changed = fixture.clone();
        changed.calls[0].data[offset] ^= 1;
        reject(&changed, release_policy())?;
    }

    const SYMBOL: core::ops::Range<usize> = 9..13;
    const DECIMALS: core::ops::Range<usize> = 108..109;
    const PRINT_SUPPLY: core::ops::Range<usize> = 109..111;

    for (range, replacement) in [
        (SYMBOL, vec![1, 0, 0, 0, b'S']),
        (DECIMALS, vec![1, 0]),
        (PRINT_SUPPLY, vec![0]),
    ] {
        let mut changed = fixture.clone();
        changed.calls[0].data.splice(range, replacement);
        reject(&changed, release_policy())?;
    }

    for offset in [0, 1, 2, 10] {
        let mut changed = fixture.clone();
        changed.calls[1].data[offset] ^= 1;

        reject(&changed, release_policy())?;
    }

    let mut changed = fixture.clone();
    changed.calls[1].data.push(0);
    reject(&changed, release_policy())
}

#[cfg_attr(test, test)]
pub fn verification_binds_collection_variant_and_readonly_authority() -> Outcome {
    let mut fixture = RawTransaction::verification()?;
    let authority = Keypair::from_seed(&[5; 32]);
    fixture.separate_authority(authority.address());
    let policy = verification_policy(authority.address());
    let bytes = fixture.wire(&[(1, authority.sign(&fixture.message()?))])?;
    let sealed = validate_prepared_transaction(&bytes, policy, LIMITS)
        .map_err(|_| "distinct authority rejected")?;
    let signature = payer().sign(sealed.signing_request().message);
    require(
        sealed.attach_signature(signature).is_ok(),
        "distinct authority signing failed",
    )?;

    fixture.readonly_signers = 0;
    reject(&fixture, policy)?;
    fixture.readonly_signers = 1;

    for data in [vec![18], vec![52, 0], vec![52, 1, 0], vec![52]] {
        fixture.calls[0].data = data;
        reject(&fixture, policy)?;
    }

    Ok(())
}
