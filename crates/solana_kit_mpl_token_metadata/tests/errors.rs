//! Independent MIT Dart message-map oracle covers each typed public error and unknown codes.
use solana_kit_mpl_token_metadata::MplTokenMetadataError;

#[cfg_attr(test, test)]
pub fn every_error_name_code_and_message() {
    assert_dart_fixture_errors();
    assert_upstream_and_unknown_errors();
}

fn assert_dart_fixture_errors() {
    const DART_ERRORS: u32 = 203;
    const NOT_RENT_EXEMPT_CODE: u32 = 2;
    const CLOSING_CONDITIONS_CODE: u32 = 202;

    let source = include_str!("fixtures/errors.dart.txt");
    let map = source
        .split_once("const Map<int, String> _mplTokenMetadataErrorMessages = {")
        .unwrap()
        .1
        .split_once("};")
        .unwrap()
        .0;
    let mut count = 0;

    for (index, entry) in map.split("mplTokenMetadataError").skip(1).enumerate() {
        let (name, value) = entry.split_once(':').unwrap();
        let message = unescape_dart_message(value);
        let code = u32::try_from(index).unwrap();
        let error = MplTokenMetadataError::from_code(code);

        assert_eq!(error.code(), code);
        assert_eq!(format!("{error:?}"), name.trim());
        assert_eq!(error.message(), Some(message.as_str()));
        count += 1;
    }

    assert_eq!(count, DART_ERRORS);
    assert_eq!(
        MplTokenMetadataError::NotRentExempt.code(),
        NOT_RENT_EXEMPT_CODE
    );
    assert_eq!(
        MplTokenMetadataError::ConditionsForClosingNotMet.code(),
        CLOSING_CONDITIONS_CODE
    );
}

fn unescape_dart_message(value: &str) -> String {
    value
        .trim()
        .strip_prefix('\'')
        .unwrap()
        .strip_suffix("',")
        .unwrap()
        .replace("\\'", "'")
        .replace("\\\\", "\\")
}

fn assert_upstream_and_unknown_errors() {
    const MASTER_EDITION_IMMUTABLE_CODE: u32 = 203;
    const KNOWN_ERRORS: u32 = 204;
    const UNRELATED_CODE: u32 = 4096;

    let error = MplTokenMetadataError::from_code(MASTER_EDITION_IMMUTABLE_CODE);
    assert_eq!(error, MplTokenMetadataError::MasterEditionIsNotMutable);
    assert_eq!(error.code(), MASTER_EDITION_IMMUTABLE_CODE);
    assert_eq!(error.message(), Some("Master edition is not mutable"));

    for code in [KNOWN_ERRORS, UNRELATED_CODE, u32::MAX] {
        let unknown = MplTokenMetadataError::from_code(code);
        assert_eq!(unknown, MplTokenMetadataError::Unknown(code));
        assert_eq!(unknown.code(), code);
        assert_eq!(unknown.message(), None);
    }
}
