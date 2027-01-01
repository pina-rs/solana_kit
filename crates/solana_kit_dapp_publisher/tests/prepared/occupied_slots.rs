//! Occupied caller slots are immutable even though core can replace a signature.
use super::checks::{Outcome, require};
use super::{Error, Version, support::*, validate_prepared_transaction};

#[cfg_attr(test, test)]
pub fn conflicting_signature_bytes_are_rejected_for_an_occupied_caller_slot() -> Outcome {
    for version in [Version::Legacy, Version::V0] {
        let mut fixture = RawTransaction::release()?;
        fixture.version = version;
        let message = fixture.message()?;

        let payer_signature = payer().sign(&message);
        let mint_signature = mint().sign(&message);
        let wire = fixture.wire(&[(0, payer_signature), (1, mint_signature)])?;
        let sealed = validate_prepared_transaction(&wire, release_policy(), LIMITS)
            .map_err(|_| "valid occupied caller transaction rejected")?;
        require(
            sealed.transaction().signatures().first().copied() == Some(Some(payer_signature)),
            "occupied caller signature changed before attachment",
        )?;

        // The occupancy rule rejects every differing byte sequence before verification.
        let result = sealed.attach_signature(mint_signature);
        require(
            result.err() == Some(Error::OccupiedSignatureMismatch(payer().address())),
            "conflicting occupied caller signature was not rejected",
        )?;
    }

    Ok(())
}

#[cfg_attr(test, test)]
pub fn identical_occupied_signatures_preserve_the_entire_wire_transaction() -> Outcome {
    for version in [Version::Legacy, Version::V0] {
        let mut fixture = RawTransaction::release()?;
        fixture.version = version;
        let message = fixture.message()?;

        let payer_signature = payer().sign(&message);
        let wire = fixture.wire(&[(0, payer_signature), (1, mint().sign(&message))])?;
        let sealed = validate_prepared_transaction(&wire, release_policy(), LIMITS)
            .map_err(|_| "valid occupied transaction rejected")?;
        let signed = sealed
            .attach_signature(payer_signature)
            .map_err(|_| "identical occupied caller signature rejected")?;
        signed
            .verify()
            .map_err(|_| "identical occupied signatures failed verification")?;

        require(
            signed
                .encode(true)
                .map_err(|_| "occupied transaction encoding failed")?
                == wire,
            "identical occupied signature changed wire bytes",
        )?;
    }

    Ok(())
}

#[cfg_attr(test, test)]
pub fn duplicate_signer_slots_are_rejected_even_with_valid_signatures() -> Outcome {
    let mut fixture = RawTransaction::release()?;
    fixture.accounts.insert(2, payer().address());
    fixture.signers = 3;

    for call in &mut fixture.calls {
        call.program += 1;

        for index in &mut call.accounts {
            if *index >= 2 {
                *index += 1;
            }
        }
    }

    let message = fixture.message()?;
    let wire = fixture.wire(&[(0, payer().sign(&message)), (1, mint().sign(&message))])?;
    assert_rejected(
        &wire,
        release_policy(),
        LIMITS,
        Error::Transaction(solana_kit_core::transaction::Error::InvalidHeader),
    )
}
