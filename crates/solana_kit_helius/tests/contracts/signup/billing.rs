//! Existing subscriptions retain first-project and whole-hour billing semantics.

use super::*;

const START: &str = "2024-01-01T00:00:00Z";
const WINDOWS: &[(BillingPeriod, &str, bool)] = &[
    (BillingPeriod::Monthly, "2024-01-25T23:59:59Z", false),
    (BillingPeriod::Monthly, "2024-01-26T00:00:00Z", true),
    (BillingPeriod::Monthly, "2024-02-05T00:59:59Z", true),
    (BillingPeriod::Monthly, "2024-02-05T01:00:00Z", false),
    (BillingPeriod::Yearly, "2024-12-15T23:59:59Z", false),
    (BillingPeriod::Yearly, "2024-12-16T00:00:00Z", true),
    (BillingPeriod::Yearly, "2025-01-15T00:59:59Z", true),
    (BillingPeriod::Yearly, "2025-01-15T01:00:00Z", false),
    (BillingPeriod::Monthly, "2024-01-26T01:00:00+01:00", true),
    (BillingPeriod::Monthly, START, false),
    (BillingPeriod::Monthly, "2023-12-01T00:00:00Z", false),
    (BillingPeriod::Monthly, "malformed", false),
];

fn first_project() {
    let first = project("business_v4", START, "2024-02-01T00:00:00Z");
    let second = project("developer_v4", START, "2024-02-01T00:00:00Z");
    let summaries = format!(
        "{},{}",
        first.trim_end_matches(']'),
        second.trim_start_matches('[')
    );
    let (result, calls) = execute(request(Plan::Developer), vec![reply(&summaries)]);
    assert!(matches!(result,
        Ok(SignupResult::UpgradeRequired { current_plan, requested_plan, .. })
        if current_plan=="business_v4" && requested_plan=="developer"));
    assert_eq!(calls.len(), 1);
}

/// Boundary fixtures include truncated fractional hours, offsets and malformed windows.
pub fn billing_windows() {
    for &(period, end, expected) in WINDOWS {
        billing_case(period, end, expected);
    }

    let summary = project("agent_v4", "not a date", "not a date");
    let (result, _) = execute(
        request(Plan::Agent),
        vec![reply(&summary), reply(r#"{"apiKeys":[{"keyId":"k"}]}"#)],
    );
    assert!(matches!(result, Ok(SignupResult::AlreadySubscribed { .. })));
}

fn billing_case(period: BillingPeriod, end: &str, expected: bool) {
    let mut options = request(Plan::Developer);
    options.period = period;
    let summary = project("developer_v4", START, end);
    let (result, calls) = execute(
        options,
        vec![reply(&summary), reply(r#"{"apiKeys":[{"keyId":"k"}]}"#)],
    );
    assert_eq!(
        matches!(result, Ok(SignupResult::AlreadySubscribed { .. })),
        expected,
        "{end}"
    );

    assert_eq!(calls.len(), if expected { 2 } else { 1 });
}

/// Matching subscriptions expose only the first key and never add one.
pub fn existing_projects() {
    existing_key(
        r#"{"apiKeys":[{"keyId":"existing-key"},{"keyId":"unused"}]}"#,
        Some("existing-key"),
    );
    existing_key(r#"{"apiKeys":[]}"#, None);
    existing_key("{}", None);
    existing_key(r#"{"apiKeys":[{"keyId":""},{"keyId":"unused"}]}"#, None);
    first_project();
}

fn existing_key(details: &str, expected: Option<&str>) {
    let summary = project("developer_v4", START, "2024-02-01T00:00:00Z");
    let (result, calls) = execute(
        request(Plan::Developer),
        vec![reply(&summary), reply(details)],
    );
    let SignupResult::AlreadySubscribed { identity, project } = result.expect("matching plan")
    else {
        panic!("existing matching subscription");
    };

    assert_eq!(identity.jwt.expose(), "fixture-jwt");
    assert_eq!(project.project_id, "project/opaque");
    assert_eq!(calls.len(), 2);
    assert!(calls.iter().all(|call| call.method == Verb::Get));
    assert_eq!(calls[1].path_segments, ["projects", "project/opaque"]);
    assert_eq!(
        project.credentials.as_ref().map(|c| c.api_key.expose()),
        expected
    );

    if let Some(credentials) = project.credentials {
        assert_eq!(
            credentials.endpoints.mainnet.expose(),
            "https://mainnet.helius-rpc.com/?api-key=existing-key"
        );
        assert_eq!(
            credentials.endpoints.devnet.expose(),
            "https://devnet.helius-rpc.com/?api-key=existing-key"
        );
    }
}
