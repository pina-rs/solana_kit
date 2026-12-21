//! Check raw portal evidence before accepting a stage or authorizing another signature.

use super::{FileStorage, HydratedPublication, Stage, mint_of, option, rank, text};
use serde_json::{Value, json};
use solana_kit_client::rest::Budgets;
use solana_kit_core::{Address, Signature};
use solana_kit_dapp_publisher::{
    portal::{
        BackendPublicationBundle, BackendPublicationSession, BackendRelease, BackendSignerAuthority,
    },
    workflow::{ResumeTarget, Snapshot},
};
use std::{fs::File, io::Read};

const FILE_LIMIT: usize = 16 * 1024;
const SHA256_HEX_DIGITS: usize = 64;
const CHECKPOINT_FIELDS: usize = 7;
const INVALID: &str = "invalid --expect-release JSON";
const UNCERTAIN: &str =
    "publication outcome is uncertain; reconcile the strict checkpoint before retrying";

// The JSON uses portal wire names, independent of the Rust Debug representation.
const STAGES: &[(Stage, &str)] = &[
    (Stage::PreparedForMint, "PreparedForMint"),
    (Stage::MintSubmitted, "MintSubmitted"),
    (Stage::MintSaved, "MintSaved"),
    (Stage::VerificationSubmitted, "VerificationSubmitted"),
    (Stage::Verified, "Verified"),
    (Stage::Attested, "Attested"),
    (Stage::Submitted, "Submitted"),
];

fn stage_name(stage: Stage) -> Option<&'static str> {
    STAGES
        .iter()
        .find(|(candidate, _)| *candidate == stage)
        .map(|(_, name)| *name)
}

pub(super) struct Strict {
    expected: Value,
    storage: FileStorage,
    checkpoint: Option<Value>,
}

impl Strict {
    pub fn load(
        workflow: &FileStorage,
        path: Option<&str>,
        signer: Address,
        target: Option<&ResumeTarget>,
    ) -> Result<Option<Self>, String> {
        let storage = workflow.strict_checkpoint();

        let prior = storage
            .read_checkpoint(Budgets::default().bytes)
            .map_err(|_| UNCERTAIN)?;

        if prior.is_some() && (target.is_none() || path.is_none()) {
            return Err("strict checkpoint requires resume with --expect-release".into());
        }

        let Some(path) = path else { return Ok(None) };
        let mut bytes = Vec::new();
        File::open(path)
            .and_then(|file| file.take(FILE_LIMIT as u64 + 1).read_to_end(&mut bytes))
            .map_err(|_| "cannot read --expect-release file")?;
        let expected = parse(&bytes, signer)?;

        let checkpoint = match target {
            Some(target) => Some(resume_checkpoint(
                workflow,
                &prior.ok_or(UNCERTAIN)?,
                target,
                &expected,
            )?),
            None => None,
        };

        Ok(Some(Self {
            expected,
            storage,
            checkpoint,
        }))
    }

    pub fn validate(&self, publication: &HydratedPublication) -> Result<(), String> {
        validate_bundle(&self.expected, publication.backend_bundle())?;
        validate_session(
            publication.backend_session(),
            publication.stage(),
            publication.backend_bundle(),
        )
    }

    /// Keep the floor even after observation. A stale resume must never resubmit.
    pub fn observe(&mut self, publication: &HydratedPublication) -> Result<(), String> {
        self.validate(publication)?;
        let session = publication.backend_session();
        let mint = mint_of(publication);

        if let Some(prior) = &self.checkpoint {
            reconcile(
                prior,
                &self.expected,
                session,
                publication.stage(),
                mint.as_deref(),
            )?;
        }

        let stage = publication.stage();
        let signature = receipt(session, stage);
        self.record(publication, stage, mint.as_deref(), signature)
    }

    /// Persist intent before dispatch, spanning the workflow's response-to-refresh gap.
    pub fn record(
        &mut self,
        publication: &HydratedPublication,
        minimum: Stage,
        mint: Option<&str>,
        signature: Option<&str>,
    ) -> Result<(), String> {
        let checkpoint = record(
            &self.expected,
            publication.backend_session(),
            minimum,
            mint,
            signature,
        );
        validate_floor(&checkpoint)?;
        let bytes = Budgets::default()
            .serialize(&checkpoint)
            .map_err(|_| UNCERTAIN)?;
        self.storage
            .write_checkpoint(&bytes, Budgets::default().bytes)
            .map_err(|_| UNCERTAIN)?;
        self.checkpoint = Some(checkpoint);
        Ok(())
    }
}

/// Bind both local records to the explicit selector before workflow hydration can
/// create a new snapshot, fetch portal state or upload metadata.
fn resume_checkpoint(
    workflow: &FileStorage,
    bytes: &[u8],
    target: &ResumeTarget,
    expected: &Value,
) -> Result<Value, &'static str> {
    let budgets = Budgets::default();
    let data = workflow
        .read_checkpoint(budgets.bytes)
        .map_err(|_| UNCERTAIN)?
        .ok_or(UNCERTAIN)?;
    let snapshot = Snapshot::decode(&data, budgets).map_err(|_| UNCERTAIN)?;
    let release = snapshot.release_id().ok_or(UNCERTAIN)?;
    let publication = snapshot.publication_session_id().ok_or(UNCERTAIN)?;

    let matches = match target {
        ResumeTarget::Release(id) => id == release,
        ResumeTarget::Session(id) => id == publication,
        ResumeTarget::Snapshot => false,
    };

    if !matches
        || snapshot.pending().is_some()
        || snapshot.ingestion_id().is_none()
        || snapshot.metadata_uri().is_none()
    {
        return Err(UNCERTAIN);
    }

    budgets.validate_json(bytes).map_err(|_| UNCERTAIN)?;
    let prior: Value = serde_json::from_slice(bytes).map_err(|_| UNCERTAIN)?;

    if prior["expected"] != *expected
        || prior["release_id"] != release
        || prior["publication_id"] != publication
    {
        return Err(UNCERTAIN);
    }

    validate_floor(&prior)?;
    Ok(prior)
}

/// An intent may precede its portal receipt. Its local stage and transaction
/// identity must still be complete even when no backend result was observed.
fn validate_floor(prior: &Value) -> Result<Stage, &'static str> {
    let &(minimum, _) = STAGES
        .iter()
        .find(|(_, name)| prior["minimum_stage"] == *name)
        .ok_or(UNCERTAIN)?;
    let submitted = prior["submitted"].as_bool().ok_or(UNCERTAIN)?;
    let mint = prior.get("mint").ok_or(UNCERTAIN)?;
    let signature = prior.get("signature").ok_or(UNCERTAIN)?;

    if prior
        .as_object()
        .is_none_or(|object| object.len() != CHECKPOINT_FIELDS)
        || (submitted && minimum != Stage::Submitted)
    {
        return Err(UNCERTAIN);
    }

    if minimum != Stage::PreparedForMint || !mint.is_null() {
        mint.as_str()
            .ok_or(UNCERTAIN)?
            .parse::<Address>()
            .map_err(|_| UNCERTAIN)?;
    }

    match minimum {
        Stage::PreparedForMint | Stage::Submitted if signature.is_null() => {}
        Stage::PreparedForMint | Stage::Submitted | Stage::Failed => return Err(UNCERTAIN),
        _ => {
            signature
                .as_str()
                .ok_or(UNCERTAIN)?
                .parse::<Signature>()
                .map_err(|_| UNCERTAIN)?;
        }
    }

    Ok(minimum)
}

/// Admit only a flat, duplicate-free object. Keep the exact values to bind future resumes.
fn parse(bytes: &[u8], signer: Address) -> Result<Value, String> {
    let limits = Budgets {
        bytes: FILE_LIMIT,
        depth: 1,
        ..Budgets::default()
    };
    limits.validate_json(bytes).map_err(|_| INVALID)?;
    let expected: Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;

    if expected.as_object().is_none_or(|map| map.len() != 7)
        || expected["version_code"].as_u64().is_none_or(|n| n == 0)
    {
        return Err(INVALID.into());
    }

    for key in [
        "package",
        "version_name",
        "apk_sha256",
        "certificate_sha256",
        "app_mint",
        "publisher",
    ] {
        let value = expected[key].as_str().ok_or(INVALID)?;

        if !valid_release_field(key, value) {
            return Err(format!("invalid --expect-release field {key}"));
        }
    }

    if expected["publisher"] != signer.to_string() {
        return Err("--expect-release publisher differs from the loaded signer".into());
    }

    Ok(expected)
}

fn valid_release_field(key: &str, value: &str) -> bool {
    match key {
        "apk_sha256" | "certificate_sha256" => {
            value.len() == SHA256_HEX_DIGITS && value.bytes().all(|b| b.is_ascii_hexdigit())
        }
        "app_mint" | "publisher" => value.parse::<Address>().is_ok(),
        "package" | "version_name" => !value.is_empty() && value.trim() == value,
        _ => false,
    }
}

/// Require the primary evidence and reject contradictions in any secondary source.
/// Both installFile.sha256 and release.releaseFileHash can supply the APK digest.
fn validate_bundle(expected: &Value, bundle: &BackendPublicationBundle) -> Result<(), String> {
    let release = option(&bundle.release).ok_or("missing release evidence")?;
    let authority = option(&bundle.signer_authority).ok_or("missing signer evidence")?;
    let dapp = option(&bundle.dapp);
    let install_hash = option(&bundle.install_file).and_then(|file| option(&file.sha256));
    let hash = option(&release.release_file_hash).or(install_hash);
    require_evidence(expected, release, authority, hash)?;

    for (key, value) in [
        ("apk_sha256", install_hash),
        ("package", dapp.and_then(|d| option(&d.android_package))),
        ("app_mint", dapp.and_then(|d| option(&d.nft_mint_address))),
        ("publisher", dapp.and_then(|d| option(&d.wallet_address))),
        ("publisher", option(&authority.dapp_wallet_address)),
        ("publisher", option(&authority.mint_signer)),
    ] {
        if value.is_some_and(|actual| expected[key] != actual.as_str()) {
            return Err(format!("conflicting release evidence for {key}"));
        }
    }

    Ok(())
}

fn require_evidence(
    expected: &Value,
    release: &BackendRelease,
    authority: &BackendSignerAuthority,
    hash: Option<&String>,
) -> Result<(), String> {
    if option(&release.version_code).and_then(serde_json::Number::as_u64)
        != expected["version_code"].as_u64()
    {
        return Err("missing or mismatched version_code".into());
    }

    for (key, value) in [
        ("package", option(&release.android_package)),
        ("version_name", option(&release.version_name)),
        ("apk_sha256", hash),
        (
            "certificate_sha256",
            option(&release.certificate_fingerprint),
        ),
        ("app_mint", option(&authority.app_mint_address)),
        ("publisher", option(&authority.required_signer)),
        ("publisher", option(&authority.fee_payer)),
        ("publisher", option(&authority.collection_authority)),
    ] {
        if value.map(String::as_str) != expected[key].as_str() {
            return Err(format!("missing or mismatched release evidence for {key}"));
        }
    }

    Ok(())
}

/// Receipt fallbacks in the workflow cannot authorize a strict stage transition.
fn validate_session(
    session: &BackendPublicationSession,
    stage: Stage,
    bundle: &BackendPublicationBundle,
) -> Result<(), String> {
    if stage == Stage::Failed || text(&session.stage) != stage_name(stage) {
        return Err(UNCERTAIN.into());
    }

    let mint = text(&session.expected_mint_address);
    let release_mint = option(&bundle.release).and_then(|release| text(&release.nft_mint_address));
    validate_release_mint(stage, mint, release_mint)?;

    for (minimum, field) in [
        (Stage::MintSubmitted, &session.mint_transaction_signature),
        (
            Stage::VerificationSubmitted,
            &session.verification_transaction_signature,
        ),
        (Stage::Attested, &session.attestation_request_unique_id),
        (Stage::Submitted, &session.hubspot_ticket_id),
    ] {
        if rank(stage) < rank(minimum) && option(field).is_some() {
            return Err(UNCERTAIN.into());
        }
    }

    Ok(())
}

fn validate_release_mint(
    stage: Stage,
    mint: Option<&str>,
    release_mint: Option<&str>,
) -> Result<(), String> {
    if mint.zip(release_mint).is_some_and(|(a, b)| a != b)
        || (stage == Stage::PreparedForMint && release_mint.is_some())
        || (stage != Stage::PreparedForMint
            && mint
                .or(release_mint)
                .is_none_or(|address| address.parse::<Address>().is_err()))
    {
        return Err(UNCERTAIN.into());
    }

    Ok(())
}

fn receipt(session: &BackendPublicationSession, stage: Stage) -> Option<&str> {
    match stage {
        Stage::MintSubmitted | Stage::MintSaved => text(&session.mint_transaction_signature),
        Stage::VerificationSubmitted | Stage::Verified | Stage::Attested => {
            text(&session.verification_transaction_signature)
        }
        _ => None,
    }
}

fn record(
    expected: &Value,
    session: &BackendPublicationSession,
    minimum: Stage,
    mint: Option<&str>,
    signature: Option<&str>,
) -> Value {
    json!({
        "expected": expected,
        "release_id": text(&session.release_id),
        "publication_id": text(&session.id),
        "minimum_stage": stage_name(minimum),
        "submitted": text(&session.stage) == Some("Submitted"),
        "mint": mint,
        "signature": signature,
    })
}

fn reconcile(
    prior: &Value,
    expected: &Value,
    session: &BackendPublicationSession,
    stage: Stage,
    mint: Option<&str>,
) -> Result<(), String> {
    let minimum = validate_floor(prior)?;
    let mut observed = record(expected, session, minimum, mint, receipt(session, minimum));
    // A pending store intent and a confirmed submission share a floor.
    if prior["submitted"] == false {
        observed["submitted"] = false.into();
    }

    if rank(stage) < rank(minimum) || *prior != observed {
        return Err(UNCERTAIN.into());
    }

    Ok(())
}

#[cfg(test)]
mod tests;
