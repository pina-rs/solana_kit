//! Inert portal records only. No signing material or external service is used.
use super::*;

fn signer() -> Address {
    Address::from_bytes([1; 32])
}

fn expected() -> Value {
    json!({
        "package": "test.fixture", "version_name": "1.0", "version_code": 9007199254740993u64,
        "apk_sha256": "a".repeat(64), "certificate_sha256": "b".repeat(64),
        "app_mint": Address::from_bytes([2; 32]).to_string(), "publisher": signer().to_string()
    })
}

fn bundle() -> Value {
    let release = expected();
    json!({
        "release": {
            "androidPackage": release["package"],
            "versionName": release["version_name"],
            "versionCode": release["version_code"],
            "releaseFileHash": release["apk_sha256"],
            "certificateFingerprint": release["certificate_sha256"]
        },
        "signerAuthority": {
            "requiredSigner": release["publisher"],
            "feePayer": release["publisher"],
            "appMintAddress": release["app_mint"],
            "collectionAuthority": release["publisher"]
        }
    })
}

fn decode(value: &Value) -> BackendPublicationBundle {
    serde_json::from_str(&value.to_string()).unwrap()
}

#[test]
fn strict_json_requires_exact_fields_types_and_loaded_publisher() {
    let bytes = expected().to_string();
    assert_eq!(parse(bytes.as_bytes(), signer()).unwrap(), expected());
    assert!(parse(bytes.as_bytes(), Address::from_bytes([9; 32])).is_err());
    let duplicate = bytes.replacen('{', r#"{"package":"test.fixture","#, 1);
    assert!(parse(duplicate.as_bytes(), signer()).is_err());

    for (field, value) in [
        ("version_code", json!(0)),
        ("version_code", json!(1.1)),
        ("version_code", json!("1")),
        ("package", json!("  ")),
        ("version_name", Value::Null),
        ("apk_sha256", json!("f".repeat(SHA256_HEX_DIGITS - 1))),
        ("certificate_sha256", json!("z".repeat(SHA256_HEX_DIGITS))),
        ("app_mint", json!("?")),
        ("other", json!("ignored")),
    ] {
        let mut invalid = expected();
        invalid[field] = value;
        assert!(
            parse(invalid.to_string().as_bytes(), signer()).is_err(),
            "{field}"
        );
    }

    let mut incomplete = expected();
    incomplete.as_object_mut().unwrap().remove("package");
    assert!(parse(incomplete.to_string().as_bytes(), signer()).is_err());
}

#[test]
fn strict_bundle_rejects_missing_or_changed_evidence_on_refetch() {
    let expected = expected();
    assert!(validate_bundle(&expected, &decode(&bundle())).is_ok());
    for (record, field) in [
        ("release", "androidPackage"),
        ("release", "versionName"),
        ("release", "versionCode"),
        ("release", "releaseFileHash"),
        ("release", "certificateFingerprint"),
        ("signerAuthority", "requiredSigner"),
        ("signerAuthority", "appMintAddress"),
        ("signerAuthority", "feePayer"),
        ("signerAuthority", "collectionAuthority"),
    ] {
        let mut other = bundle();
        other[record][field] = Value::Null;
        assert!(
            validate_bundle(&expected, &decode(&other)).is_err(),
            "{field}"
        );
        other[record][field] = if field == "versionCode" {
            json!(9007199254740992u64)
        } else {
            json!("changed")
        };

        assert!(
            validate_bundle(&expected, &decode(&other)).is_err(),
            "{field}"
        );
    }
}

#[test]
fn strict_bundle_rejects_contradictory_secondary_evidence() {
    let expected = expected();

    for (record, field) in [
        ("dapp", "walletAddress"),
        ("dapp", "nftMintAddress"),
        ("dapp", "androidPackage"),
        ("signerAuthority", "dappWalletAddress"),
        ("signerAuthority", "mintSigner"),
        ("installFile", "sha256"),
    ] {
        let mut other = bundle();
        other[record][field] = json!("conflict");
        assert!(
            validate_bundle(&expected, &decode(&other)).is_err(),
            "{field}"
        );
    }
    let mut install = bundle();
    install["release"]["releaseFileHash"] = Value::Null;
    install["installFile"]["sha256"] = expected["apk_sha256"].clone();
    assert!(validate_bundle(&expected, &decode(&install)).is_ok());
}

fn session(stage: Stage) -> BackendPublicationSession {
    serde_json::from_str(
        &json!({
            "id":"pub", "releaseId":"rel", "stage":stage_name(stage),
            "expectedMintAddress":Address::from_bytes([3;32]).to_string(),
            "mintTransactionSignature":Signature::from_bytes([4;64]).to_string(),
            "verificationTransactionSignature":Signature::from_bytes([5;64]).to_string()
        })
        .to_string(),
    )
    .unwrap()
}

#[test]
fn strict_intent_survives_an_acknowledgement_followed_by_stale_resume() {
    let expected = expected();
    for (before, minimum) in [
        (Stage::PreparedForMint, Stage::MintSubmitted),
        (Stage::MintSaved, Stage::VerificationSubmitted),
        (Stage::Verified, Stage::Submitted),
    ] {
        let stale = session(before);
        let mint = text(&stale.expected_mint_address);
        let intent = record(&expected, &stale, minimum, mint, receipt(&stale, minimum));
        assert_eq!(intent["submitted"], false);
        assert!(reconcile(&intent, &expected, &stale, before, mint).is_err());
        let current = session(minimum);
        assert!(reconcile(&intent, &expected, &current, minimum, mint).is_ok());
        assert!(reconcile(&intent, &expected, &current, minimum, Some("other")).is_err());
        for field in [
            "publication_id",
            "release_id",
            "minimum_stage",
            "signature",
            "expected",
        ] {
            let mut other = intent.clone();
            other[field] = "different".into();
            assert!(reconcile(&other, &expected, &current, minimum, mint).is_err());
        }
    }
}

#[test]
fn strict_store_needs_explicit_submitted_stage_even_without_a_ticket() {
    let bundle = decode(&bundle());
    let submitted = session(Stage::Submitted);
    assert!(validate_session(&submitted, Stage::Submitted, &bundle).is_ok());
    let confirmed = record(
        &expected(),
        &submitted,
        Stage::Submitted,
        text(&submitted.expected_mint_address),
        None,
    );
    assert_eq!(confirmed["submitted"], true);
    assert!(validate_session(&session(Stage::Verified), Stage::Submitted, &bundle).is_err());
    assert!(validate_session(&session(Stage::MintSaved), Stage::MintSaved, &bundle).is_err());
    assert!(
        validate_session(
            &BackendPublicationSession::default(),
            Stage::PreparedForMint,
            &bundle
        )
        .is_err()
    );
}

struct PortalFixture(Stage);

impl solana_kit_client::rest::Transport<solana_kit_dapp_publisher::portal::PortalService>
    for PortalFixture
{
    type Exchange<'a> =
        std::future::Ready<Result<solana_kit_client::Reply, solana_kit_client::TransportError>>;

    fn exchange(
        &self,
        request: solana_kit_client::rest::Request<solana_kit_dapp_publisher::portal::PortalService>,
    ) -> Self::Exchange<'_> {
        let payload = match request.path_segments.last().map(String::as_str) {
            Some("publication.getPublicationSession") => json!({
                "id":"pub", "ingestionSessionId":"ing", "releaseId":"rel",
                "stage":stage_name(self.0), "metadataUri":"https://fixture.invalid/meta.json",
                "expectedMintAddress":Address::from_bytes([3;32]).to_string(),
                "verificationTransactionSignature":Signature::from_bytes([5;64]).to_string()
            }),
            Some("publication.getPublicationBundle") => bundle(),
            _ => panic!("unexpected portal operation"),
        };

        std::future::ready(Ok(solana_kit_client::Reply {
            status: 200,
            body: json!({"result":{"data":payload}}).to_string().into_bytes(),
        }))
    }
}

fn hydrate(storage: &mut FileStorage, stage: Stage) -> HydratedPublication {
    use crate::execute::{HttpUploader, SystemClock, block_on, limits, workflow_options};
    use solana_kit_dapp_publisher::{
        portal::Client,
        workflow::{ResumeTarget, Workflow},
    };

    let client = Client::new(PortalFixture(stage), Budgets::default());
    let uploader = HttpUploader::new();
    let clock = SystemClock::new();
    let options = workflow_options(limits().unwrap()).unwrap();
    let mut workflow = Workflow::new(&client, &uploader, storage, &clock, options).unwrap();
    block_on(workflow.resume(ResumeTarget::Release("rel".into()))).unwrap()
}

fn checkpoint_fixture(name: &str) -> (std::path::PathBuf, std::path::PathBuf, FileStorage) {
    let dir = std::env::temp_dir().join(format!("publisher-{name}-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let manifest = dir.join("release.json");
    std::fs::write(&manifest, expected().to_string()).unwrap();
    let storage = FileStorage::new(dir.join("checkpoint.json"));
    (dir, manifest, storage)
}

#[test]
fn strict_store_intent_blocks_stale_resume_across_checkpoint_reload() {
    let (dir, manifest, mut storage) = checkpoint_fixture("strict");
    let lock = storage.lock().unwrap();
    let target = ResumeTarget::Release("rel".into());
    let load = |storage: &FileStorage| {
        Strict::load(storage, manifest.to_str(), signer(), Some(&target))
            .unwrap()
            .unwrap()
    };

    let mut guard = Strict::load(&storage, manifest.to_str(), signer(), None)
        .unwrap()
        .unwrap();
    let verified = hydrate(&mut storage, Stage::Verified);
    guard.observe(&verified).unwrap();
    guard
        .record(
            &verified,
            Stage::Submitted,
            mint_of(&verified).as_deref(),
            None,
        )
        .unwrap();
    drop(guard);
    drop(lock);

    let lock = storage.lock().unwrap();
    assert!(Strict::load(&storage, None, signer(), Some(&target)).is_err());
    let mut changed = expected();
    changed["version_name"] = "different".into();
    std::fs::write(&manifest, changed.to_string()).unwrap();
    assert!(Strict::load(&storage, manifest.to_str(), signer(), Some(&target)).is_err());
    std::fs::write(&manifest, expected().to_string()).unwrap();

    let mut resumed = load(&storage);
    assert!(
        resumed
            .observe(&hydrate(&mut storage, Stage::Verified))
            .is_err()
    );
    assert_eq!(load(&storage).checkpoint.unwrap()["submitted"], false);
    resumed
        .observe(&hydrate(&mut storage, Stage::Submitted))
        .unwrap();
    assert_eq!(load(&storage).checkpoint.unwrap()["submitted"], true);

    drop(lock);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn strict_resume_requires_both_local_records_and_the_selected_identity() {
    let (dir, manifest, mut storage) = checkpoint_fixture("pair");
    let workflow = dir.join("checkpoint.json");
    let strict = dir.join("strict.json");
    let lock = storage.lock().unwrap();

    let target = ResumeTarget::Session("pub".into());
    let resume = |storage: &FileStorage, selector: &ResumeTarget| {
        Strict::load(storage, manifest.to_str(), signer(), Some(selector))
    };

    assert!(
        Strict::load(&storage, None, signer(), Some(&target))
            .unwrap()
            .is_none()
    );
    assert!(resume(&storage, &target).is_err());
    let mut guard = Strict::load(&storage, manifest.to_str(), signer(), None)
        .unwrap()
        .unwrap();
    let verified = hydrate(&mut storage, Stage::Verified);
    assert!(resume(&storage, &target).is_err());
    assert!(!strict.exists());

    guard.observe(&verified).unwrap();
    assert!(resume(&storage, &target).is_ok());

    for invalid in [
        ResumeTarget::Session("other".into()),
        ResumeTarget::Release("other".into()),
        ResumeTarget::Snapshot,
    ] {
        assert!(resume(&storage, &invalid).is_err());
    }

    for path in [&workflow, &strict] {
        check_damaged_record(path, || resume(&storage, &target).is_err());
    }

    let mut snapshot: Value = serde_json::from_slice(&std::fs::read(&workflow).unwrap()).unwrap();
    snapshot["pending"] = "SubmitTransaction".into();
    std::fs::write(&workflow, snapshot.to_string()).unwrap();
    assert!(resume(&storage, &target).is_err());
    drop(lock);
    std::fs::remove_dir_all(dir).unwrap();
}

fn check_damaged_record(path: &std::path::Path, rejected: impl Fn() -> bool) {
    let bytes = std::fs::read(path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(rejected());
    assert!(!path.exists());
    std::fs::write(path, b"{").unwrap();
    assert!(rejected());

    for field in ["release_id", "publication_id"] {
        let mut record: Value = serde_json::from_slice(&bytes).unwrap();
        record[field] = "another".into();
        std::fs::write(path, record.to_string()).unwrap();
        assert!(rejected());
    }

    std::fs::write(path, bytes).unwrap();
}

#[test]
fn strict_paid_stage_requires_a_complete_transaction_receipt() {
    let current = session(Stage::VerificationSubmitted);
    let saved = record(
        &expected(),
        &current,
        Stage::VerificationSubmitted,
        text(&current.expected_mint_address),
        text(&current.verification_transaction_signature),
    );
    assert!(validate_floor(&saved).is_ok());

    for field in [
        "publication_id",
        "minimum_stage",
        "mint",
        "signature",
        "submitted",
    ] {
        let mut damaged = saved.clone();
        damaged.as_object_mut().unwrap().remove(field);
        assert!(validate_floor(&damaged).is_err(), "{field}");
    }

    for field in ["minimum_stage", "mint", "signature", "submitted"] {
        let mut damaged = saved.clone();
        damaged[field] = Value::Null;
        assert!(validate_floor(&damaged).is_err(), "{field}");
    }
}
