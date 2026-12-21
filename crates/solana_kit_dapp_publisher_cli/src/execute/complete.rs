//! Caller-driven mint, verification, attestation and store completion stages.

use super::{
    FileStorage, HttpUploader, PortalTransport, Strict, SystemClock, block_on, mint_of, option,
    random_digits, rank, text,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use solana_kit_core::{Address, Hash, codecs::Limits as CodecLimits, crypto::Keypair};
use solana_kit_dapp_publisher::{
    AttestationMessage, ExpectedTransaction, PublicationPolicy, RequestId,
    portal::{
        Client, GetBlockData, PreparedReleaseTransaction, PreparedVerifyCollectionTransaction,
        StoreAttestation,
    },
    validate_prepared_transaction,
    workflow::{
        HydratedPublication, MintPreparation, MintSave, ResumeTarget, Stage, StoreSubmission,
        TransactionPurpose, Workflow,
    },
};
use std::{string::String, time::Duration};

const TRANSACTION_BYTES: usize = 4096;
const TRANSACTION_ITEMS: usize = 12_288;
const ATTESTATION_BYTES: usize = 4096;
const ATTESTATION_ITEMS: usize = 8192;
const STAGE_ATTEMPTS: usize = 30;
const STAGE_POLL_SECONDS: u64 = 2;

struct Authorities {
    app_mint_text: String,
    publisher_text: String,
    payer_text: String,
    app_mint: Address,
    publisher: Address,
    payer: Address,
    collection_authority: Option<String>,
}

struct ReleaseDetails {
    name: String,
    version: String,
    android_package: String,
    notes: Option<String>,
}

/// Advances one hydrated publication through every unacknowledged stage.
pub(super) fn complete(
    workflow: &mut Workflow<'_, PortalTransport, HttpUploader, FileStorage, SystemClock>,
    mut hydrated: HydratedPublication,
    client: &Client<PortalTransport>,
    keypair: &Keypair,
    whats_new: Option<&str>,
    mut strict: Option<Strict>,
) -> Result<super::Summary, String> {
    if let Some(guard) = &mut strict {
        guard.observe(&hydrated)?;
    }

    let authorities = authorities(&hydrated)?;
    let details = release_details(&hydrated)?;
    let release_mint = advance_release(
        workflow,
        &mut hydrated,
        &details,
        &authorities,
        keypair,
        &mut strict,
    )?;
    let ticket = advance_store(
        workflow,
        &hydrated,
        client,
        keypair,
        whats_new,
        details.notes.as_deref(),
        &mut strict,
    )?;

    Ok(super::Summary {
        release_mint,
        collection_mint: Some(authorities.app_mint.to_string()),
        ticket,
    })
}

fn advance_release(
    workflow: &mut Workflow<'_, PortalTransport, HttpUploader, FileStorage, SystemClock>,
    hydrated: &mut HydratedPublication,
    details: &ReleaseDetails,
    authorities: &Authorities,
    keypair: &Keypair,
    strict: &mut Option<Strict>,
) -> Result<Option<String>, String> {
    let mut release_mint = mint_of(hydrated);

    if rank(hydrated.stage()) < rank(Stage::MintSubmitted) {
        let mint = submit_release_mint(workflow, hydrated, details, authorities, keypair, strict)?;
        *hydrated = wait_for(workflow, Stage::MintSubmitted, strict)?;
        release_mint = Some(mint);
    }

    if rank(hydrated.stage()) < rank(Stage::MintSaved) {
        save_release_data(
            workflow,
            hydrated,
            details,
            authorities,
            release_mint.as_deref(),
        )?;
        *hydrated = wait_for(workflow, Stage::MintSaved, strict)?;
    }

    if rank(hydrated.stage()) < rank(Stage::VerificationSubmitted) {
        verify_collection(
            workflow,
            hydrated,
            authorities,
            keypair,
            release_mint.as_deref(),
            strict,
        )?;
        *hydrated = wait_for(workflow, Stage::VerificationSubmitted, strict)?;
    }

    if rank(hydrated.stage()) < rank(Stage::Verified) {
        mark_verified(workflow, hydrated)?;
        *hydrated = wait_for(workflow, Stage::Verified, strict)?;
    }

    Ok(release_mint)
}

fn advance_store(
    workflow: &mut Workflow<'_, PortalTransport, HttpUploader, FileStorage, SystemClock>,
    hydrated: &HydratedPublication,
    client: &Client<PortalTransport>,
    keypair: &Keypair,
    whats_new: Option<&str>,
    release_notes: Option<&str>,
    strict: &mut Option<Strict>,
) -> Result<Option<String>, String> {
    if rank(hydrated.stage()) >= rank(Stage::Submitted) {
        return Ok(strict
            .as_ref()
            .and_then(|_| text(&hydrated.backend_session().hubspot_ticket_id))
            .map(str::to_owned));
    }

    let attestation = create_attestation(client, keypair)?;

    if let Some(guard) = strict {
        guard.record(
            hydrated,
            Stage::Submitted,
            mint_of(hydrated).as_deref(),
            None,
        )?;
    }

    let ticket = submit_store(workflow, hydrated, attestation, whats_new, release_notes)?;

    if strict.is_some() {
        let submitted = wait_for(workflow, Stage::Submitted, strict)?;
        return Ok(text(&submitted.backend_session().hubspot_ticket_id)
            .map(str::to_owned)
            .or(ticket));
    }

    Ok(ticket)
}

fn authorities(hydrated: &HydratedPublication) -> Result<Authorities, String> {
    let bundle = hydrated.backend_bundle();
    let authority =
        option(&bundle.signer_authority).ok_or("publication bundle lacks a signer authority")?;

    let app_mint_text = text(&authority.app_mint_address)
        .ok_or("publication bundle lacks an app mint")?
        .to_owned();
    let publisher_text = text(&authority.required_signer)
        .or_else(|| text(&authority.dapp_wallet_address))
        .ok_or("publication bundle lacks a publisher")?
        .to_owned();
    let payer_text = text(&authority.fee_payer)
        .unwrap_or(&publisher_text)
        .to_owned();

    let collection_authority = text(&authority.collection_authority).map(str::to_owned);
    let app_mint = app_mint_text
        .parse::<Address>()
        .map_err(|_| "publication bundle has an invalid app mint")?;
    let publisher = publisher_text
        .parse::<Address>()
        .map_err(|_| "publication bundle has an invalid publisher")?;
    let payer = payer_text
        .parse::<Address>()
        .map_err(|_| "publication bundle has an invalid payer")?;

    Ok(Authorities {
        app_mint_text,
        publisher_text,
        payer_text,
        app_mint,
        publisher,
        payer,
        collection_authority,
    })
}

fn release_details(hydrated: &HydratedPublication) -> Result<ReleaseDetails, String> {
    let bundle = hydrated.backend_bundle();
    let release = option(&bundle.release).ok_or("publication bundle lacks a release")?;

    Ok(ReleaseDetails {
        name: option(&bundle.dapp)
            .and_then(|dapp| text(&dapp.dapp_name))
            .unwrap_or("Release update")
            .to_owned(),
        version: text(&release.version_name).unwrap_or("1.0").to_owned(),
        android_package: text(&release.android_package)
            .unwrap_or_default()
            .to_owned(),
        notes: text(&release.new_in_version).map(str::to_owned),
    })
}

fn submit_release_mint(
    workflow: &mut Workflow<'_, PortalTransport, HttpUploader, FileStorage, SystemClock>,
    hydrated: &HydratedPublication,
    details: &ReleaseDetails,
    authorities: &Authorities,
    keypair: &Keypair,
    strict: &mut Option<Strict>,
) -> Result<String, String> {
    let prepared = block_on(workflow.prepare_release_mint(
        hydrated,
        MintPreparation {
            release_name: &details.name,
            app_mint_address: &authorities.app_mint_text,
            publisher_address: &authorities.publisher_text,
            payer_address: &authorities.payer_text,
        },
    ))
    .map_err(|error| format!("release mint preparation failed: {error:?}"))?;
    let mint = prepared.mint_address.clone();

    if strict.is_some() && mint_of(hydrated).is_some_and(|expected| expected != mint) {
        return Err("prepared mint differs from the publication session".into());
    }

    let signed = sign_release_mint(
        &prepared,
        keypair,
        authorities,
        &details.name,
        hydrated.metadata_uri(),
    )?;

    submit_transaction(
        workflow,
        hydrated,
        TransactionPurpose::ReleaseMint,
        &mint,
        signed,
        strict,
    )?;
    Ok(mint)
}

fn save_release_data(
    workflow: &mut Workflow<'_, PortalTransport, HttpUploader, FileStorage, SystemClock>,
    hydrated: &HydratedPublication,
    details: &ReleaseDetails,
    authorities: &Authorities,
    release_mint: Option<&str>,
) -> Result<(), String> {
    let mint = required_mint(release_mint)?;
    let signature = text(&hydrated.backend_session().mint_transaction_signature)
        .ok_or("publication session lacks the mint signature")?;

    block_on(workflow.save_release_nft_data(
        hydrated,
        MintSave {
            mint_address: mint,
            transaction_signature: signature,
            owner_address: &authorities.publisher_text,
            release_name: &details.name,
            release_version: &details.version,
            android_package: &details.android_package,
            app_mint_address: &authorities.app_mint_text,
        },
    ))
    .map_err(|error| format!("release data save failed: {error:?}"))?;

    Ok(())
}

fn verify_collection(
    workflow: &mut Workflow<'_, PortalTransport, HttpUploader, FileStorage, SystemClock>,
    hydrated: &HydratedPublication,
    authorities: &Authorities,
    keypair: &Keypair,
    release_mint: Option<&str>,
    strict: &mut Option<Strict>,
) -> Result<(), String> {
    let prepared =
        block_on(workflow.prepare_collection_verification(hydrated, &authorities.payer_text))
            .map_err(|error| format!("collection verification preparation failed: {error:?}"))?;
    let mint = required_mint(release_mint)?
        .parse::<Address>()
        .map_err(|_| "publication has an invalid release mint")?;
    let authority = authorities
        .collection_authority
        .as_deref()
        .ok_or("publication lacks a collection authority")?
        .parse::<Address>()
        .map_err(|_| "publication has an invalid collection authority")?;
    let signed = sign_verification(
        &prepared,
        keypair,
        authorities.payer,
        authorities.publisher,
        mint,
        authorities.app_mint,
        authority,
    )?;

    submit_transaction(
        workflow,
        hydrated,
        TransactionPurpose::CollectionVerification,
        &mint.to_string(),
        signed,
        strict,
    )
}

fn submit_transaction(
    workflow: &mut Workflow<'_, PortalTransport, HttpUploader, FileStorage, SystemClock>,
    hydrated: &HydratedPublication,
    purpose: TransactionPurpose,
    mint: &str,
    signed: SignedTransaction,
    strict: &mut Option<Strict>,
) -> Result<(), String> {
    let (minimum, label) = match purpose {
        TransactionPurpose::ReleaseMint => (Stage::MintSubmitted, "release mint"),
        TransactionPurpose::CollectionVerification => {
            (Stage::VerificationSubmitted, "collection verification")
        }
    };

    if let Some(guard) = strict {
        guard.record(hydrated, minimum, Some(mint), Some(&signed.signature))?;
    }

    let result = block_on(workflow.submit_signed_transaction(hydrated, purpose, &signed.wire))
        .map_err(|error| format!("{label} submission failed: {error:?}"))?;

    if strict.is_some() && result.transaction_signature != signed.signature {
        return Err(format!(
            "{label} signature mismatch; reconcile before retrying"
        ));
    }

    Ok(())
}

fn mark_verified(
    workflow: &mut Workflow<'_, PortalTransport, HttpUploader, FileStorage, SystemClock>,
    hydrated: &HydratedPublication,
) -> Result<(), String> {
    block_on(workflow.mark_collection_verified(hydrated))
        .map_err(|error| format!("collection verification acknowledgement failed: {error:?}"))?;

    Ok(())
}

fn submit_store(
    workflow: &mut Workflow<'_, PortalTransport, HttpUploader, FileStorage, SystemClock>,
    hydrated: &HydratedPublication,
    attestation: StoreAttestation,
    whats_new: Option<&str>,
    release_notes: Option<&str>,
) -> Result<Option<String>, String> {
    let result = block_on(workflow.submit_to_store(
        hydrated,
        StoreSubmission {
            whats_new: whats_new.or(release_notes).unwrap_or("New version"),
            critical_update: false,
            testing_instructions: None,
            is_resubmission: None,
            attestation,
        },
    ))
    .map_err(|error| format!("store submission failed: {error:?}"))?;

    Ok(match result.hubspot_ticket_id {
        solana_kit_client::Presence::Present(Some(value)) => Some(value),
        _ => None,
    })
}

fn required_mint(release_mint: Option<&str>) -> Result<&str, String> {
    release_mint.ok_or_else(|| "publication did not resolve a release mint".into())
}

/// Check each poll for changes. Only a sufficiently advanced stage can satisfy
/// a persisted submission intent and permit the next signature.
fn wait_for(
    workflow: &mut Workflow<'_, PortalTransport, HttpUploader, FileStorage, SystemClock>,
    minimum: Stage,
    strict: &mut Option<Strict>,
) -> Result<HydratedPublication, String> {
    for _ in 0..STAGE_ATTEMPTS {
        let hydrated = block_on(workflow.resume(ResumeTarget::Snapshot))
            .map_err(|error| format!("publication refresh failed: {error:?}"))?;

        if hydrated.stage() == Stage::Failed {
            return Err("publication reached the failed stage".into());
        }

        if rank(hydrated.stage()) >= rank(minimum) {
            if let Some(guard) = strict {
                guard.observe(&hydrated)?;
            }

            return Ok(hydrated);
        }

        if let Some(guard) = strict {
            guard.validate(&hydrated)?;
        }

        std::thread::sleep(Duration::from_secs(STAGE_POLL_SECONDS));
    }

    Err("publication did not advance to the next stage".into())
}

#[derive(Debug)]
struct SignedTransaction {
    wire: String,
    signature: String,
}

fn sign_release_mint(
    prepared: &PreparedReleaseTransaction,
    keypair: &Keypair,
    authorities: &Authorities,
    name: &str,
    metadata_uri: &str,
) -> Result<SignedTransaction, String> {
    let blockhash = prepared
        .blockhash
        .parse::<Hash>()
        .map_err(|_| "prepared mint has an invalid blockhash")?;
    let mint = prepared
        .mint_address
        .parse::<Address>()
        .map_err(|_| "prepared mint has an invalid address")?;
    sign_prepared(
        &prepared.transaction,
        PublicationPolicy::ReleaseMint {
            expected: ExpectedTransaction {
                blockhash,
                payer: authorities.payer,
                signer: authorities.publisher,
            },
            mint,
            collection: authorities.app_mint,
            name,
            metadata_uri,
        },
        keypair,
    )
}

fn sign_verification(
    prepared: &PreparedVerifyCollectionTransaction,
    keypair: &Keypair,
    payer: Address,
    publisher: Address,
    nft_mint: Address,
    collection: Address,
    authority: Address,
) -> Result<SignedTransaction, String> {
    let blockhash = prepared
        .blockhash
        .parse::<Hash>()
        .map_err(|_| "prepared verification has an invalid blockhash")?;
    sign_prepared(
        &prepared.transaction,
        PublicationPolicy::VerifyCollection {
            expected: ExpectedTransaction {
                blockhash,
                payer,
                signer: publisher,
            },
            nft_mint,
            collection,
            authority,
        },
        keypair,
    )
}

fn sign_prepared(
    prepared: &str,
    policy: PublicationPolicy<'_>,
    keypair: &Keypair,
) -> Result<SignedTransaction, String> {
    if keypair.address() != policy.expected().signer {
        return Err("publication keypair does not match the expected signer".into());
    }

    let bytes = STANDARD
        .decode(prepared)
        .map_err(|_| "prepared transaction is not valid base64")?;
    let sealed = validate_prepared_transaction(
        &bytes,
        policy,
        CodecLimits::new(TRANSACTION_BYTES, TRANSACTION_ITEMS),
    )
    .map_err(|error| format!("prepared transaction policy failed: {error:?}"))?;
    let signature = {
        let request = sealed.signing_request();
        keypair.sign(request.message)
    };
    let signed = sealed
        .attach_signature(signature)
        .map_err(|error| format!("prepared transaction signing failed: {error:?}"))?;
    let wire = signed
        .encode(true)
        .map_err(|error| format!("signed transaction encoding failed: {error:?}"))?;

    Ok(SignedTransaction {
        wire: STANDARD.encode(wire),
        signature: signature.to_string(),
    })
}

fn create_attestation(
    client: &Client<PortalTransport>,
    keypair: &Keypair,
) -> Result<StoreAttestation, String> {
    let block = block_on(client.call(&GetBlockData {}))
        .map_err(|error| format!("attestation block data failed: {error:?}"))?;
    let blockhash = block
        .blockhash
        .parse::<Hash>()
        .map_err(|_| "attestation blockhash is invalid")?;
    let request_id = random_digits(super::REQUEST_ID_DIGITS)?;
    let request =
        RequestId::parse(&request_id).map_err(|_| "attestation request identity is invalid")?;
    let message = AttestationMessage::new(
        block.slot,
        blockhash,
        request,
        CodecLimits::new(ATTESTATION_BYTES, ATTESTATION_ITEMS),
    )
    .map_err(|error| format!("attestation message failed: {error:?}"))?;
    let signature = keypair.sign(message.bytes());
    let payload = message
        .attach_signature(keypair.address(), signature)
        .map_err(|error| format!("attestation signing failed: {error:?}"))?;

    Ok(StoreAttestation {
        payload: payload.payload().to_owned(),
        request_unique_id: request_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_an_unexpected_local_keypair_before_processing_portal_bytes() {
        let keypair = Keypair::from_seed(&[1; 32]);
        let publisher = Keypair::from_seed(&[2; 32]).address();
        let policy = PublicationPolicy::VerifyCollection {
            expected: ExpectedTransaction {
                blockhash: Hash::from_bytes([3; 32]),
                payer: publisher,
                signer: publisher,
            },
            nft_mint: Address::from_bytes([4; 32]),
            collection: Address::from_bytes([5; 32]),
            authority: publisher,
        };

        assert_eq!(
            sign_prepared("invalid base64", policy, &keypair).unwrap_err(),
            "publication keypair does not match the expected signer"
        );
    }
}
