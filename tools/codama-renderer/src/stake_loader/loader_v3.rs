//! Closed Loader v3 Codama IDL projection with explicit program identity binding.
use crate::schema::Error;
use serde_json::{Value, json};

const EXPECTED_SOURCE_NAME: &str = "solanaLoaderV3Program";
const EXPECTED_SOURCE_ADDRESS: &str = "CoreBPFLoaderUpgradeab1e1111111111111111111";

/// Validates the pinned Codama Loader v3 root and applies upstream program identity overrides.
pub(super) fn project(original: &Value, name: &str, address: &str) -> Result<Value, Error> {
    validate_root(original)?;
    validate_program(&original["program"])?;
    validate_instructions(&original["program"])?;

    let mut root = original.clone();
    let program = root["program"]
        .as_object_mut()
        .ok_or("missing Loader v3 program object")?;
    program.insert("name".to_owned(), json!(name));
    program.insert("publicKey".to_owned(), json!(address));

    for collection in ["pdas", "accounts", "definedTypes", "errors"] {
        program.insert(collection.to_owned(), json!([]));
    }

    Ok(root)
}

/// Ensures the root document matches the exact pinned Codama 1.9.2 schema envelope.
fn validate_root(root: &Value) -> Result<(), Error> {
    keys(root, &["kind", "standard", "version", "program"])?;

    if root["kind"] != "rootNode" || root["standard"] != "codama" || root["version"] != "1.9.2" {
        return Err("unsupported Loader v3 Codama root".into());
    }

    Ok(())
}

/// Verifies the upstream Shank-originated program identity before overriding name and address.
fn validate_program(program: &Value) -> Result<(), Error> {
    keys(
        program,
        &[
            "kind",
            "name",
            "publicKey",
            "version",
            "origin",
            "instructions",
        ],
    )?;

    let valid = program["kind"] == "programNode"
        && program["name"] == EXPECTED_SOURCE_NAME
        && program["publicKey"] == EXPECTED_SOURCE_ADDRESS
        && program["version"] == "0.0.0"
        && program["origin"] == "shank";

    if !valid {
        return Err("unsupported Loader v3 program identity".into());
    }

    Ok(())
}

/// Requires every Loader v3 instruction to omit absent optional accounts on the wire.
fn validate_instructions(program: &Value) -> Result<(), Error> {
    let instructions = program["instructions"]
        .as_array()
        .ok_or("missing Loader v3 instructions")?;

    if instructions.is_empty()
        || instructions
            .iter()
            .any(|instruction| instruction["optionalAccountStrategy"] != "omitted")
    {
        return Err("unsupported Loader v3 optional account strategy".into());
    }

    Ok(())
}

fn keys(node: &Value, allowed: &[&str]) -> Result<(), Error> {
    if node
        .as_object()
        .ok_or("expected Loader v3 object")?
        .keys()
        .any(|key| !allowed.contains(&key.as_str()))
    {
        return Err("unsupported Loader v3 source property".into());
    }

    Ok(())
}
