//! Existing outcomes bypass observation; confirmed payments provision exactly once.

use super::*;

/// All non-pending outcomes are idempotent and do not evaluate clocks or make requests.
pub fn terminal_exits() {
    let outcomes = [
        SignupAndPayResult::AlreadySubscribed {
            identity: identity(),
            project: provisioned_project(),
        },
        SignupAndPayResult::UpgradeRequired {
            identity: identity(),
            current_plan: "developer_v4".into(),
            requested_plan: "business".into(),
        },
        SignupAndPayResult::Completed {
            identity: identity(),
            project: provisioned_project(),
            tx_signature: SIGNATURE,
            payment_intent_id: "intent/opaque".into(),
        },
        SignupAndPayResult::Expired {
            identity: identity(),
            payment_intent_id: "intent/opaque".into(),
        },
        SignupAndPayResult::Failed {
            identity: identity(),
            payment_intent_id: "intent/opaque".into(),
            reason: "previous failure".into(),
        },
    ];

    for input in outcomes {
        let (client, trace) = client(Vec::new());
        let actual = futures::executor::block_on(resume_signup_and_pay(
            &client,
            &input,
            policy(),
            || panic!("terminal outcome read the clock"),
            |_| -> std::future::Ready<Result<(), ()>> {
                panic!("terminal outcome started a timer")
            },
        ))
        .expect("terminal passthrough");
        assert_eq!(actual, input);
        assert!(trace.borrow().is_empty());
    }
}

/// Checkout timeout retains the exact submitted receipt; expired and failed intents stop early.
pub fn completion_outcomes() {
    let mut budget = policy();
    budget.checkout.max_polls = 1;
    let input = pending();
    let (actual, calls) = execute(&input, vec![reply(PENDING)], budget);
    assert_eq!(actual.expect("nonterminal checkout is pending"), input);
    assert_eq!(calls.len(), 1);
    assert_read(&calls[0], &["checkout", "intent/opaque", "status"]);

    budget = policy();
    budget.checkout.timeout_ms = 0;
    let (actual, calls) = execute(&input, Vec::new(), budget);
    assert_eq!(
        actual.expect("expired observation window stays pending"),
        input
    );
    assert!(calls.is_empty());
    terminal_outcomes();

    let gone = Reply {
        status: 410,
        body: b"gone".to_vec(),
    };
    let (actual, calls) = execute(&input, vec![gone], policy());
    assert!(matches!(actual, Ok(SignupAndPayResult::Expired { .. })));
    assert_eq!(calls.len(), 1);
}

fn terminal_outcomes() {
    let cases = [
        (
            "expired",
            SignupAndPayResult::Expired {
                identity: identity(),
                payment_intent_id: "intent/opaque".into(),
            },
        ),
        (
            "failed",
            SignupAndPayResult::Failed {
                identity: identity(),
                payment_intent_id: "intent/opaque".into(),
                reason: "provider reason".into(),
            },
        ),
    ];

    for (phase, expected) in cases {
        let status = serde_json::json!({"status":"pending", "phase":phase,
            "subscriptionActive":false,"readyToRedirect":false,"message":"provider reason"})
        .to_string();
        let (actual, calls) = execute(&pending(), vec![reply(&status)], policy());
        assert_eq!(actual.expect("terminal checkout outcome"), expected);
        assert_eq!(calls.len(), 1);
    }
}

/// Delayed discovery reads project details once, even when no credentials exist.
pub fn completed_provisioning() {
    for (details, has_key) in [(EXISTING_KEY, true), (EMPTY_KEYS, false), ("{}", false)] {
        let replies = vec![
            reply(COMPLETE),
            reply("[]"),
            reply("[]"),
            reply(PROJECTS),
            reply(details),
        ];
        let (actual, calls) = execute(&pending(), replies, policy());

        let mut project = provisioned_project();

        if !has_key {
            project.credentials = None;
        }

        assert_eq!(
            actual.expect("confirmed payment provisioned"),
            SignupAndPayResult::Completed {
                identity: identity(),
                project,
                tx_signature: SIGNATURE,
                payment_intent_id: "intent/opaque".into(),
            }
        );
        assert_eq!(calls.len(), 5);
        assert_read(&calls[0], &["checkout", "intent/opaque", "status"]);

        for call in &calls[1..4] {
            assert_read(call, &["projects"]);
        }

        assert_read(&calls[4], &["projects", "project/opaque"]);
    }

    provisioning_final_read_at_deadline();
}

fn provisioning_final_read_at_deadline() {
    let mut budget = policy();
    budget.provisioning = checkout::PollPolicy {
        timeout_ms: 25,
        interval_ms: 20,
        max_polls: 10,
    };
    let (actual, calls) = execute(
        &pending(),
        vec![reply(COMPLETE), reply("[]"), reply("[]"), reply("[]")],
        budget,
    );
    assert!(matches!(
        actual,
        Err(SignupCompletionError::ProvisioningTimeout)
    ));
    assert_eq!(calls.len(), 4);

    let (actual, calls) = execute(
        &pending(),
        vec![
            reply(COMPLETE),
            reply("[]"),
            reply("[]"),
            reply(PROJECTS),
            reply(EXISTING_KEY),
        ],
        budget,
    );
    assert!(matches!(actual, Ok(SignupAndPayResult::Completed { .. })));
    assert_eq!(calls.len(), 5);
}
