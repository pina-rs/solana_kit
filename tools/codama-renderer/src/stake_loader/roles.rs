//! Exact source account metadata and typed optional inputs.
use crate::schema::Error;
use serde_json::Value;

pub(super) type Role = (String, String, bool);

pub(super) fn roles(node: &Value, owner: &str) -> Result<Vec<Role>, Error> {
    let empty = Vec::new();

    let accounts = match node.get("accounts").and_then(Value::as_array) {
        Some(accounts) => accounts,
        // Stake `getMinimumDelegation` omits the accounts array in the pinned IDL.
        None if owner == "stake" => &empty,
        None => return Err("missing accounts".into()),
    };

    accounts
        .iter()
        .map(|role| {
            let name = role["name"]
                .as_str()
                .ok_or("missing account name")?
                .to_owned();
            let writable = role["isWritable"]
                .as_bool()
                .ok_or("missing writable role")?;
            let signer = role["isSigner"].as_bool().ok_or("missing signer role")?;
            let role_name = match (signer, writable) {
                (true, true) => "WritableSigner",
                (true, false) => "ReadonlySigner",
                (false, true) => "Writable",
                (false, false) => "Readonly",
            };

            Ok((
                name,
                role_name.to_owned(),
                role["isOptional"]
                    .as_bool()
                    .ok_or("missing optional role")?,
            ))
        })
        .collect()
}
