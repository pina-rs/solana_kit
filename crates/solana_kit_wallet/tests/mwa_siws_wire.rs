#![cfg(feature = "mwa")]

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use solana_kit_core::crypto::Keypair;
use solana_kit_wallet::mwa::*;

fn wire_payload() -> Value {
    json!({
        "domain":"app.example", "address":"11111111111111111111111111111111",
        "statement":"Sign in to this application.", "uri":"https://app.example/login",
        "version":"1", "chainId":"solana:mainnet", "nonce":"abcdefgh",
        "issuedAt":"2026-10-23T00:00:00Z", "expirationTime":"2026-10-24T00:00:00Z",
        "notBefore":"2026-10-22T00:00:00Z", "requestId":"request-42",
        "resources":["https://app.example/read", "https://app.example/write"]
    })
}

fn expected_payload() -> SignInPayload {
    SignInPayload {
        domain: Some("app.example".into()),
        address: Some("11111111111111111111111111111111".into()),
        statement: Some("Sign in to this application.".into()),
        uri: Some("https://app.example/login".into()),
        version: Some("1".into()),
        chain_id: Some("solana:mainnet".into()),
        nonce: Some("abcdefgh".into()),
        issued_at: Some("2026-10-23T00:00:00Z".into()),
        expiration_time: Some("2026-10-24T00:00:00Z".into()),
        not_before: Some("2026-10-22T00:00:00Z".into()),
        request_id: Some("request-42".into()),
        resources: Some(vec![
            "https://app.example/read".into(),
            "https://app.example/write".into(),
        ]),
    }
}

#[test]
fn siws_wire_keys_preserve_full_payload_message_and_authorize_envelope() {
    let wire = wire_payload();
    let expected = expected_payload();
    let incoming: SignInPayload = serde_json::from_value(wire.clone()).unwrap();
    assert!(incoming == expected);
    assert_eq!(serde_json::to_value(&expected).unwrap(), wire);
    assert_eq!(
        incoming.message().unwrap(),
        concat!(
            "app.example wants you to sign in with your Solana account:\n",
            "11111111111111111111111111111111\n\n",
            "Sign in to this application.\n\n",
            "URI: https://app.example/login\nVersion: 1\nChain ID: solana:mainnet\n",
            "Nonce: abcdefgh\nIssued At: 2026-10-23T00:00:00Z\n",
            "Expiration Time: 2026-10-24T00:00:00Z\nNot Before: 2026-10-22T00:00:00Z\n",
            "Request ID: request-42\nResources:\n",
            "- https://app.example/read\n- https://app.example/write"
        )
    );

    for absent in [
        json!({}),
        json!({"chainId":null, "issuedAt":null, "expirationTime":null,
            "notBefore":null, "requestId":null}),
    ] {
        let payload: SignInPayload = serde_json::from_value(absent).unwrap();
        assert!(payload == SignInPayload::default());
        assert_eq!(serde_json::to_value(payload).unwrap(), json!({}));
    }

    let params = json!({
        "chain":"solana:mainnet", "auth_token":"opaque",
        "sign_in_payload":serde_json::to_value(expected).unwrap()
    });
    let request = Request::new(
        7,
        Method::Authorize,
        params.as_object().unwrap().clone(),
        ProtocolVersion::V1,
    )
    .unwrap();
    let encoded: Value = serde_json::from_str(&request.to_json().unwrap()).unwrap();
    assert_eq!(
        encoded,
        json!({"id":7, "jsonrpc":"2.0", "method":"authorize", "params":{
            "chain":"solana:mainnet", "auth_token":"opaque", "sign_in_payload":wire
        }})
    );
    let nested: SignInPayload =
        serde_json::from_value(encoded["params"]["sign_in_payload"].clone()).unwrap();
    assert!(nested == incoming);
}

#[test]
fn siws_preserves_whitespace_in_the_last_challenge_value() {
    let header = "app.example wants you to sign in with your Solana account:";
    for (field, prefix) in [
        ("address", "\n"),
        ("statement", "\n\n\n"),
        ("uri", "\n\n\nURI: "),
        ("version", "\n\n\nVersion: "),
        ("chainId", "\n\n\nChain ID: "),
        ("nonce", "\n\n\nNonce: "),
        ("issuedAt", "\n\n\nIssued At: "),
        ("expirationTime", "\n\n\nExpiration Time: "),
        ("notBefore", "\n\n\nNot Before: "),
        ("requestId", "\n\n\nRequest ID: "),
    ] {
        let value = "value \t\u{a0}";
        let wire = json!({"domain": "app.example", (field): value});
        let payload: SignInPayload = serde_json::from_value(wire).unwrap();
        assert_eq!(
            payload.message().unwrap(),
            format!("{header}{prefix}{value}")
        );
    }
}

#[test]
fn siws_omits_framing_newlines_but_keeps_empty_fields_and_resources() {
    let mut payload = SignInPayload {
        address: Some("account".into()),
        statement: Some(String::new()),
        resources: Some(vec![]),
        ..Default::default()
    };
    let header = " wants you to sign in with your Solana account:\naccount";
    assert_eq!(payload.message().unwrap(), header);

    payload.request_id = Some(String::new());
    let with_id = format!("{header}\n\n\n\nRequest ID: ");
    assert_eq!(payload.message().unwrap(), with_id);

    payload.resources = Some(vec![String::new(), "read \t".into()]);
    assert_eq!(
        payload.message().unwrap(),
        format!("{with_id}\nResources:\n- \n- read \t")
    );
}

#[test]
fn siws_verification_rejects_a_challenge_with_added_trailing_whitespace() {
    let signer = Keypair::from_seed(&[9; 32]);
    let mut payload = SignInPayload {
        domain: Some("app.example".into()),
        address: Some(signer.address().to_string()),
        nonce: Some("abcdefgh".into()),
        ..Default::default()
    };
    let message = payload.message().unwrap();
    let result = SignInResult {
        address: STANDARD.encode(signer.address().as_bytes()),
        signed_message: STANDARD.encode(&message),
        signature: STANDARD.encode(signer.sign(message.as_bytes()).as_bytes()),
        signature_type: None,
    };
    result.verify(&payload, signer.address()).unwrap();

    payload.nonce = Some("abcdefgh \t".into());
    assert_eq!(
        result.verify(&payload, signer.address()),
        Err(Error::SignIn)
    );
}
