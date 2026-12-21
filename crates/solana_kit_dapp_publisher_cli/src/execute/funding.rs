//! SOL funding preflight for strict and ordinary publication.

use solana_kit_dapp_publisher::{
    FundingCheck, check_signer_balance, format_sol_amount, resolve_funding_rpc_url,
};
use std::time::Duration;

const RPC_TIMEOUT_SECONDS: u64 = 15;

pub(super) fn funding_preflight(
    address: &str,
    local_dev: bool,
    rpc_url: Option<&str>,
    strict: bool,
) -> Result<(), String> {
    let Some(url) = resolve_funding_rpc_url(local_dev, rpc_url) else {
        if strict {
            return Err("strict funding preflight requires an RPC URL".into());
        }

        return Ok(());
    };
    check_balance(address, fetch_balance(url, address, strict), strict)
}

fn check_balance(address: &str, result: Result<u64, String>, strict: bool) -> Result<(), String> {
    match result {
        Ok(balance) => validate_balance(address, balance, strict),

        Err(_) if strict => Err("strict funding preflight could not confirm the balance".into()),
        Err(_) => {
            warn_balance();

            Ok(())
        }
    }
}

fn validate_balance(address: &str, balance: u64, strict: bool) -> Result<(), String> {
    match check_signer_balance(address, balance) {
        Ok(FundingCheck::Sufficient { .. }) => Ok(()),

        Ok(FundingCheck::Insufficient { .. }) if strict => {
            Err("insufficient SOL for strict funding preflight".into())
        }

        Ok(FundingCheck::Insufficient { balance, required }) => Err(format!(
            "signer {address} has {} SOL, but publishing needs at least {} SOL before it starts",
            format_sol_amount(balance),
            format_sol_amount(required)
        )),

        Err(_) if strict => Err("invalid signer for strict funding preflight".into()),
        Err(_) => {
            warn_address();

            Ok(())
        }
    }
}

fn warn_address() {
    eprintln!("Warning: unable to validate the signer address for funding preflight.");
}

fn warn_balance() {
    eprintln!(
        "Warning: unable to confirm the signer balance; continuing without a SOL preflight check."
    );
}

fn fetch_balance(url: &str, address: &str, strict: bool) -> Result<u64, String> {
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getBalance",
        "params": [address],
    })
    .to_string();
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(RPC_TIMEOUT_SECONDS)))
        .http_status_as_error(false)
        .build()
        .new_agent();
    let response = agent
        .post(url)
        .header("content-type", "application/json")
        .header("accept", "application/json")
        .send(body.as_str())
        .map_err(|_| "RPC request failed".to_owned())?;

    if !(200..300).contains(&response.status().as_u16()) {
        return Err("RPC returned a non-success status".into());
    }

    let mut response = response;
    let bytes = response
        .body_mut()
        .read_to_vec()
        .map_err(|_| "RPC response failed".to_owned())?;
    parse_balance(&bytes, strict)
}

fn parse_balance(bytes: &[u8], strict: bool) -> Result<u64, String> {
    if strict {
        solana_kit_client::rest::Budgets::default()
            .validate_json(bytes)
            .map_err(|_| "invalid RPC response")?;
    }

    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| "RPC response was not JSON".to_owned())?;

    if strict && (value["jsonrpc"] != "2.0" || value["id"] != 1) {
        return Err("mismatched RPC balance response".into());
    }

    if value.get("error").is_some() {
        return Err("RPC returned an error".into());
    }

    value
        .get("result")
        .and_then(|result| result.get("value"))
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| "RPC balance was missing or invalid".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_kit_dapp_publisher::MIN_PUBLICATION_SIGNER_BALANCE_LAMPORTS as MINIMUM;

    #[test]
    fn strict_funding_requires_a_valid_balance_even_in_local_development() {
        let signer = "11111111111111111111111111111111";
        assert!(funding_preflight(signer, true, None, true).is_err());
        assert!(funding_preflight(signer, true, None, false).is_ok());
        let failure = check_balance(signer, Err("private RPC detail".into()), true).unwrap_err();
        assert!(!failure.contains("private RPC detail"));
        assert!(check_balance(signer, Err("offline".into()), false).is_ok());
        assert!(check_balance("invalid", Ok(MINIMUM), true).is_err());
        assert!(check_balance("invalid", Ok(MINIMUM), false).is_ok());

        let insufficient = check_balance(signer, Ok(MINIMUM - 1), true).unwrap_err();
        assert!(!insufficient.contains(signer));
        assert!(check_balance(signer, Ok(MINIMUM - 1), false).is_err());
        assert!(check_balance(signer, Ok(MINIMUM), true).is_ok());
    }

    #[test]
    fn strict_rpc_rejects_ambiguous_or_unrelated_replies() {
        for body in [
            r#"{"jsonrpc":"2.0","id":2,"result":{"value":100}}"#,
            r#"{"jsonrpc":"2.0","id":1,"error":{},"result":{"value":100}}"#,
            r#"{"jsonrpc":"2.0","id":1,"result":{"value":1,"value":100}}"#,
            r#"{"jsonrpc":"2.0","id":1,"result":{"value":1.2}}"#,
            r#"{"result":{"value":100}}"#,
        ] {
            assert!(parse_balance(body.as_bytes(), true).is_err());
        }
        assert_eq!(
            parse_balance(br#"{"jsonrpc":"2.0","id":1,"result":{"value":100}}"#, true),
            Ok(100)
        );
    }
}
