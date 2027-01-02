//! The authenticated MIT Dart constants and quoted messages are the base input,
//! extended with post-Dart upstream mainnet error definitions.
use crate::schema::{Error, identifier};
use serde_json::{Value, json};

const SOURCE: &str = include_str!("../../fixtures/mpl-token-metadata/errors.dart.txt");
const PREFIX: &str = "mplTokenMetadataError";
const DART_COUNT: usize = 203;
/// Post-Dart error codes synced from `metaplex-foundation/mpl-token-metadata` (`99fe7d181c`).
const UPSTREAM_ADDITIONS: &[(u32, &str, &str)] = &[(
    203,
    "MasterEditionIsNotMutable",
    "Master edition is not mutable",
)];

pub(super) fn errors() -> Result<Vec<Value>, Error> {
    let mut result = parse(SOURCE)?;
    append_upstream(&mut result, UPSTREAM_ADDITIONS)?;
    Ok(result)
}

/// Keep pending Dart declarations until their terminator, then enforce contiguous wire codes.
fn parse(source: &str) -> Result<Vec<Value>, Error> {
    let constants = source
        .split_once("/// Map of error codes")
        .ok_or("missing Dart error-map boundary")?
        .0;
    let mut result = Vec::new();
    let mut message = String::new();
    let mut declaration = String::new();

    for line in constants.lines().map(str::trim) {
        if let Some(quoted) = line.strip_prefix("/// Message: ") {
            message = serde_json::from_str(quoted)?;
        }

        if !line.starts_with("const int") && declaration.is_empty() {
            continue;
        }

        declaration.push_str(line);

        if !declaration.contains(';') {
            continue;
        }

        result.push(error(&declaration, &message, result.len())?);
        declaration.clear();
        message.clear();
    }

    if !declaration.is_empty() || result.len() != DART_COUNT {
        return Err("incomplete Dart Token Metadata error constants".into());
    }

    Ok(result)
}

/// Append post-Dart upstream errors while enforcing valid names and contiguous wire codes.
fn append_upstream(result: &mut Vec<Value>, additions: &[(u32, &str, &str)]) -> Result<(), Error> {
    for &(code, name, message) in additions {
        identifier(name)?;

        if code != u32::try_from(result.len())? {
            return Err("upstream error codes must remain contiguous after Dart codes".into());
        }

        result.push(json!({"kind":"errorNode","name":name,"code":code,"message":message}));
    }

    Ok(())
}

fn error(source: &str, message: &str, index: usize) -> Result<Value, Error> {
    let statement = source
        .strip_prefix("const int")
        .ok_or("unexpected Dart error declaration")?
        .split_once(';')
        .ok_or("unterminated Dart error declaration")?
        .0;
    let (name, value) = statement
        .split_once('=')
        .ok_or("missing Dart error value")?;
    let name = name
        .trim()
        .strip_prefix(PREFIX)
        .ok_or("unknown Dart error owner")?;
    identifier(name)?;
    let code = u32::from_str_radix(
        value
            .trim()
            .strip_prefix("0x")
            .ok_or("Dart error requires a hexadecimal literal")?,
        16,
    )?;

    if code != u32::try_from(index)? {
        return Err("Dart error codes must retain complete contiguous source order".into());
    }

    Ok(json!({"kind":"errorNode","name":name,"code":code,"message":message}))
}

#[cfg(all(test, feature = "verification"))]
mod tests {
    use super::*;

    #[test]
    fn complete_error_input_and_literal_escape_failures_are_explicit() {
        const INVALID_METADATA_KEY_INDEX: usize = 5;
        const CLOSING_CONDITIONS_INDEX: usize = 202;
        const MASTER_EDITION_IMMUTABLE_INDEX: usize = 203;
        const TOTAL_ERRORS: usize = 204;
        const NON_CONTIGUOUS_CODE: u32 = 205;

        let rows = errors().unwrap();
        assert_eq!(rows.len(), TOTAL_ERRORS);
        assert_eq!(
            rows[INVALID_METADATA_KEY_INDEX]["name"],
            "InvalidMetadataKey"
        );
        assert_eq!(
            rows[INVALID_METADATA_KEY_INDEX]["message"],
            " Metadata's key must match seed of ['metadata', program id, mint] provided"
        );
        assert_eq!(
            rows[CLOSING_CONDITIONS_INDEX]["name"],
            "ConditionsForClosingNotMet"
        );

        assert_eq!(
            rows[MASTER_EDITION_IMMUTABLE_INDEX]["name"],
            "MasterEditionIsNotMutable"
        );
        assert_eq!(
            rows[MASTER_EDITION_IMMUTABLE_INDEX]["code"],
            MASTER_EDITION_IMMUTABLE_INDEX
        );
        assert_eq!(
            rows[MASTER_EDITION_IMMUTABLE_INDEX]["message"],
            "Master edition is not mutable"
        );

        assert!(parse(&SOURCE.replace("= 0x0;", "= 0x1;")).is_err());
        assert!(parse(&SOURCE.replace("/// Map of error codes", "/// changed")).is_err());
        assert!(parse(&SOURCE.replace("= 0xca;", "= 0xcb;")).is_err());
        assert!(
            append_upstream(
                &mut parse(SOURCE).unwrap(),
                &[(NON_CONTIGUOUS_CODE, "UnexpectedGap", "Unexpected gap")],
            )
            .is_err()
        );
    }
}
