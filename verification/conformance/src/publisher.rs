//! Every original publisher test body runs through five appended portable groups.

#[path = "../../../crates/solana_kit_dapp_publisher/tests/attestation/assertions.rs"]
mod assertions;
#[path = "../../../crates/solana_kit_dapp_publisher/tests/support/checks.rs"]
mod checks;
#[path = "publisher_portal.rs"]
pub(super) mod portal;
#[path = "../../../crates/solana_kit_dapp_publisher/tests/prepared/assertions.rs"]
mod prepared;
#[path = "publisher_publication.rs"]
pub(super) mod publication;
#[path = "../../../crates/solana_kit_dapp_publisher/tests/attestation/signatures.rs"]
mod signatures;
#[path = "publisher_workflow.rs"]
pub(super) mod workflow;

use crate::{CaseResult, case};
use checks::Outcome;
use prepared::{intent, occupied_slots, policy_cases as policies};

type Group = (&'static str, fn() -> Outcome);

/// Reports each named group's actual outcome while retaining later independent groups.
pub(crate) fn cases() -> [CaseResult; 5] {
    let groups: [Group; 5] = [
        (
            "publisher-attestation-exact-json-and-verified-base64",
            attestation,
        ),
        (
            "publisher-prepared-three-envelope-bytes-and-signatures",
            envelopes,
        ),
        (
            "publisher-prepared-policy-invariants-and-rejections",
            policy,
        ),
        ("publisher-occupied-signature-preservation", occupied),
        ("publisher-shared-caller-budgets", budgets),
    ];

    run_groups(groups)
}

/// Each outcome belongs to its own case; one mismatch cannot suppress later groups.
fn run_groups<const N: usize>(groups: [Group; N]) -> [CaseResult; N] {
    groups.map(|(name, body)| case(name, body()))
}

/// Four original bodies retain literal JSON, identifiers and detached-signature checks.
fn attestation() -> Outcome {
    assertions::ordered_json_preserves_full_width_slots_and_leading_request_zeroes()?;
    assertions::request_identifiers_reject_length_unicode_and_injection_before_allocation()?;
    signatures::detached_signature_is_verified_and_prefixed_to_the_original_json()?;
    signatures::wrong_identity_changed_message_and_reserved_zero_signature_are_rejected()
}

/// Three complete bodies retain all message, signature and unsigned-slot assertions.
fn envelopes() -> Outcome {
    prepared::legacy_and_v0_preserve_independent_message_bytes_and_existing_mint_signature()?;
    prepared::incomplete_collections_are_not_reported_as_fully_signed_transactions()?;
    prepared::attached_signatures_do_not_change_the_unsigned_slot_encoding_contract()
}

/// Exercise the complete publication templates and each rejection boundary.
fn policy() -> Outcome {
    prepared::common_expectations_reject_changed_blockhash_payer_and_nonrequired_local_signer()?;
    prepared::invalid_existing_and_new_signatures_cannot_cross_the_seal()?;
    prepared::lookup_descriptors_require_a_future_authenticated_snapshot_contract()?;

    intent::all_account_positions_privileges_and_calls_are_bound()?;
    intent::release_fields_recipient_and_supply_are_exact()?;
    intent::verification_binds_collection_variant_and_readonly_authority()?;
    policies::only_canonical_outer_programs_are_allowed_and_metadata_is_required()?;
    policies::mint_identity_and_collection_must_match_independent_caller_expectations()?;
    policies::missing_truncated_unknown_and_trailing_create_data_reject_before_signing()?;
    policies::a_missing_optional_collection_cannot_match_the_expected_collection()?;
    policies::collection_verification_requires_each_derived_and_explicit_account()?;
    policies::a_changed_existing_signature_is_rejected_even_when_collection_policy_still_matches()
}

/// Preserve occupied signatures and reject duplicate signer slots.
fn occupied() -> Outcome {
    occupied_slots::conflicting_signature_bytes_are_rejected_for_an_occupied_caller_slot()?;
    occupied_slots::identical_occupied_signatures_preserve_the_entire_wire_transaction()?;
    occupied_slots::duplicate_signer_slots_are_rejected_even_with_valid_signatures()
}

/// Enforce compute budget and independent wire, metadata and attestation output limits.
fn budgets() -> Outcome {
    intent::bounded_prefixes_and_reordered_static_keys_preserve_signed_bytes()?;
    intent::only_exact_bounded_compute_budget_prefixes_are_allowed()?;
    prepared::each_transaction_allocation_is_admitted_before_parsing_or_nested_decoding()?;
    prepared::metadata_allocations_cannot_reuse_the_transaction_reservation()?;
    assertions::the_complete_attestation_output_is_admitted_before_json_allocation()
}

#[cfg(test)]
mod continuation {
    use super::*;

    fn changed_expected_json() -> Outcome {
        assertions::ordered_json_matches(b"deliberately incorrect ordered JSON")
    }

    #[test]
    fn a_real_shared_assertion_failure_is_reported_and_later_groups_still_execute() {
        let cases = run_groups([
            ("changed-attestation-oracle", changed_expected_json),
            ("later-envelope-assertions", envelopes),
            ("later-policy-assertions", policy),
            ("later-occupied-assertions", occupied),
            ("later-budget-assertions", budgets),
        ]);
        assert_eq!(cases[0].outcome, Err("ordered attestation JSON mismatch"));
        assert_eq!(cases[1].name, "later-envelope-assertions");
        assert!(cases[1..].iter().all(|case| case.outcome.is_ok()));
    }

    #[test]
    fn a_failed_middle_group_does_not_erase_earlier_or_later_results() {
        let cases = run_groups([
            ("earlier-attestation-assertions", attestation),
            ("changed-attestation-oracle", changed_expected_json),
            ("later-envelope-assertions", envelopes),
        ]);
        assert_eq!(cases.len(), 3);
        assert_eq!(cases[0].name, "earlier-attestation-assertions");
        assert_eq!(cases[0].outcome, Ok(()));
        assert_eq!(cases[1].outcome, Err("ordered attestation JSON mismatch"));
        assert_eq!(cases[2].name, "later-envelope-assertions");
        assert_eq!(cases[2].outcome, Ok(()));
    }
}
