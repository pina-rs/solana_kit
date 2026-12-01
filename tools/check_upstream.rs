//! Validates the upstream compatibility inputs, and records a release in them.
//!
//! `docs/planning/references.toml` owns the current pins and the `sources`
//! order, and `docs/planning/upstream-versions.toml` owns the release history.
//! `.templates/upstream.t.md` renders both into `README.md` and
//! `docs/book/reference/upstream-compatibility.md`; run `mdt update` after
//! editing either input. This checker enforces the cross-file invariants that
//! mdt cannot express.
//!
//! `record <YYYY-MM-DD>` pairs the `solana_kit_core` version with the pinned
//! Dart reference, so release preparation cannot leave the history behind the
//! manifests it publishes.

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;

type CheckResult<T> = Result<T, Box<dyn Error>>;

const REFERENCES: &str = "docs/planning/references.toml";
const HISTORY: &str = "docs/planning/upstream-versions.toml";
const CORE_MANIFEST: &str = "crates/solana_kit_core/Cargo.toml";
/// `YYYY-MM-DD` date length and separator offsets.
const DATE_LENGTH: usize = 10;
const DATE_MONTH_SEPARATOR: usize = 4;
const DATE_DAY_SEPARATOR: usize = 7;
/// Month lengths in a common year; February gains a day in a leap year.
const MONTH_DAYS: [u32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
/// The month whose length changes in a leap year.
const FEBRUARY: u32 = 2;
/// Leap years need a century divisible by this interval, not only by four.
const LEAP_CENTURY_INTERVAL: u32 = 400;
const USAGE: &str = "usage: check_upstream [record <YYYY-MM-DD>]";

/// One parsed TOML table. The supported subset covers every value in the three
/// input files: scalars, single-line arrays, and arrays of tables.
struct Table {
    name: String,
    array: bool,
    values: BTreeMap<String, String>,
}

/// One `[[parity]]` row: a workspace release and the upstream it tracks.
struct Parity {
    version: String,
    upstream_kit: String,
    reference: String,
    released: String,
}

fn main() -> CheckResult<()> {
    let mut arguments = std::env::args().skip(1);
    let command = arguments.next();
    let date = arguments.next();
    let unexpected = arguments.next();

    match (command.as_deref(), date.as_deref(), unexpected) {
        (None, None, None) => check(),
        (Some("record"), Some(date), None) => record_release(date),
        _ => Err(USAGE.into()),
    }
}

fn check() -> CheckResult<()> {
    let references = parse_toml(REFERENCES)?;
    let history = parse_toml(HISTORY)?;
    let workspace = parse_toml(CORE_MANIFEST)?;
    let parity = parity_rows(&history)?;
    let dart = table(&references, "dart")?;

    validate(&parity, dart, &workspace)?;
    validate_sources(&references)?;

    println!("upstream compatibility inputs are consistent; run `mdt update` to sync the tables");
    Ok(())
}

/// Records the workspace version in the parity history.
///
/// The tables mdt renders are not touched here; the caller renders them once
/// the history holds the new row.
fn record_release(date: &str) -> CheckResult<()> {
    let references = parse_toml(REFERENCES)?;
    let workspace = parse_toml(CORE_MANIFEST)?;
    let text = fs::read_to_string(HISTORY)?;
    let dart = table(&references, "dart")?;
    let version = required(table(&workspace, "package")?, "version")?;
    let updated = record(
        &text,
        version,
        required(dart, "upstream_kit_reference")?,
        required(dart, "commit")?,
        date,
    )?;

    if updated == text {
        println!("{HISTORY} already records {version}");
    } else {
        fs::write(HISTORY, updated)?;
        println!(
            "recorded {version} in {HISTORY} for {date}; run `mdt update` to render the tables"
        );
    }

    Ok(())
}

/// Returns `text` with `version` recorded in the parity history.
///
/// A version the history does not name is inserted above the newest row. A
/// newest row that is still `unreleased` receives `date`, and an already dated
/// newest row is returned unchanged so the caller can skip the write. The
/// updated history is re-parsed and validated before it is returned.
fn record(
    text: &str,
    version: &str,
    upstream_kit: &str,
    reference: &str,
    date: &str,
) -> CheckResult<String> {
    if !is_date(date) {
        return Err(format!("invalid date {date}; use a real YYYY-MM-DD day").into());
    }

    version_key(version)?;
    let rows = parity_rows(&parse_toml_text(text, HISTORY)?)?;

    let updated = match rows.iter().position(|row| row.version == version) {
        Some(0) if rows[0].released == "unreleased" => set_released(text, date)?,
        Some(0) => text.to_string(),
        Some(_) => {
            return Err(format!("{version} is already recorded before {}", rows[0].version).into());
        }
        None => insert_row(text, version, upstream_kit, reference, date)?,
    };

    validate_history(&parity_rows(&parse_toml_text(&updated, HISTORY)?)?)?;
    Ok(updated)
}

/// Inserts a dated row above the newest one, leaving every other byte alone.
fn insert_row(
    text: &str,
    version: &str,
    upstream_kit: &str,
    reference: &str,
    date: &str,
) -> CheckResult<String> {
    let header = parity_offsets(text)
        .first()
        .copied()
        .ok_or_else(|| format!("{HISTORY} declares no [[parity]] rows"))?;
    let row = format!(
        "[[parity]]\nversion = \"{version}\"\nupstream_kit = \"{upstream_kit}\"\nreference = \"{reference}\"\nreleased = \"{date}\"\n\n"
    );

    Ok(format!("{}{row}{}", &text[..header], &text[header..]))
}

/// Replaces the `unreleased` label of the newest row with `date`.
fn set_released(text: &str, date: &str) -> CheckResult<String> {
    let offsets = parity_offsets(text);
    let start = offsets
        .first()
        .copied()
        .ok_or_else(|| format!("{HISTORY} declares no [[parity]] rows"))?;
    let end = offsets.get(1).copied().unwrap_or(text.len());
    let mut offset = start;

    for line in text[start..end].split_inclusive('\n') {
        if let Some((key, value)) = strip_comment(line).split_once('=') {
            if key.trim() == "released" && scalar(value) == "unreleased" {
                let label = line
                    .find("\"unreleased\"")
                    .ok_or("the newest parity row labels unreleased without a quoted value")?;
                let position = offset + label;
                let mut updated = String::with_capacity(text.len());

                updated.push_str(&text[..position]);
                updated.push_str(&format!("\"{date}\""));
                updated.push_str(&text[position + "\"unreleased\"".len()..]);

                return Ok(updated);
            }
        }

        offset += line.len();
    }

    Err("the newest parity row is not unreleased".into())
}

/// Byte offset of every `[[parity]]` header, in file order.
fn parity_offsets(text: &str) -> Vec<usize> {
    let mut offsets = Vec::new();
    let mut offset = 0;

    for line in text.split_inclusive('\n') {
        if strip_comment(line).trim() == "[[parity]]" {
            offsets.push(offset);
        }

        offset += line.len();
    }

    offsets
}

fn parse_toml(path: &str) -> CheckResult<Vec<Table>> {
    parse_toml_text(&fs::read_to_string(path)?, path)
}

fn parse_toml_text(text: &str, path: &str) -> CheckResult<Vec<Table>> {
    let mut tables = vec![Table::new(String::new(), false)];

    for (number, original) in text.lines().enumerate() {
        let line = strip_comment(original).trim();

        if line.is_empty() {
            continue;
        }

        if let Some(header) = line.strip_prefix('[') {
            tables.push(header_table(header, path, number + 1)?);
        } else {
            insert_value(&mut tables, line, path, number + 1)?;
        }
    }

    Ok(tables)
}

fn strip_comment(line: &str) -> &str {
    let mut quoted = false;

    for (index, character) in line.char_indices() {
        match character {
            '"' => quoted = !quoted,
            '#' if !quoted => return &line[..index],
            _ => {}
        }
    }

    line
}

fn header_table(header: &str, path: &str, line: usize) -> CheckResult<Table> {
    if let Some(name) = header.strip_prefix('[') {
        let name = name
            .strip_suffix("]]")
            .ok_or_else(|| format!("{path}:{line}: malformed array table"))?;

        return Ok(Table::new(name.to_string(), true));
    }

    let name = header
        .strip_suffix(']')
        .ok_or_else(|| format!("{path}:{line}: malformed table header"))?;
    Ok(Table::new(name.to_string(), false))
}

fn insert_value(tables: &mut [Table], line: &str, path: &str, number: usize) -> CheckResult<()> {
    let (key, value) = line
        .split_once('=')
        .ok_or_else(|| format!("{path}:{number}: expected key = value"))?;
    let table = tables
        .last_mut()
        .ok_or_else(|| format!("{path}:{number}: value outside a table"))?;

    table.values.insert(key.trim().to_string(), scalar(value));
    Ok(())
}

impl Table {
    fn new(name: String, array: bool) -> Self {
        Self {
            name,
            array,
            values: BTreeMap::new(),
        }
    }
}

fn scalar(value: &str) -> String {
    let value = value.trim();

    value
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .unwrap_or(value)
        .to_string()
}

fn table<'a>(tables: &'a [Table], name: &str) -> CheckResult<&'a Table> {
    tables
        .iter()
        .find(|table| !table.array && table.name == name)
        .ok_or_else(|| format!("missing [{name}] table").into())
}

fn parity_rows(history: &[Table]) -> CheckResult<Vec<Parity>> {
    let rows: Vec<_> = history
        .iter()
        .filter(|table| table.array && table.name == "parity")
        .map(parity_row)
        .collect::<CheckResult<_>>()?;

    if rows.is_empty() {
        return Err(format!("{HISTORY} declares no [[parity]] rows").into());
    }

    Ok(rows)
}

fn parity_row(table: &Table) -> CheckResult<Parity> {
    Ok(Parity {
        version: required(table, "version")?.to_string(),
        upstream_kit: required(table, "upstream_kit")?.to_string(),
        reference: required(table, "reference")?.to_string(),
        released: required(table, "released")?.to_string(),
    })
}

fn required<'a>(table: &'a Table, key: &str) -> CheckResult<&'a str> {
    table
        .values
        .get(key)
        .map(String::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("[{}] is missing {key}", table.name).into())
}

fn array_field(table: &Table, key: &str) -> CheckResult<Vec<String>> {
    let raw = required(table, key)?;
    let inner = raw
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .ok_or_else(|| format!("[{}] {key} is not an array", table.name))?;
    let values: Vec<_> = inner
        .split(',')
        .map(|value| value.trim().trim_matches('"').to_string())
        .filter(|value| !value.is_empty())
        .collect();

    if values.is_empty() {
        return Err(format!("[{}] {key} is empty", table.name).into());
    }

    Ok(values)
}

fn validate(parity: &[Parity], dart: &Table, workspace: &[Table]) -> CheckResult<()> {
    validate_history(parity)?;

    let newest = &parity[0];
    check_equal(
        "pinned Dart commit",
        &newest.reference,
        required(dart, "commit")?,
    )?;
    check_equal(
        "@solana/kit marker",
        &newest.upstream_kit,
        required(dart, "upstream_kit_reference")?,
    )?;
    check_equal(
        "workspace version",
        &newest.version,
        required(table(workspace, "package")?, "version")?,
    )?;

    Ok(())
}

fn check_equal(label: &str, recorded: &str, expected: &str) -> CheckResult<()> {
    if recorded == expected {
        Ok(())
    } else {
        Err(format!("{label} is {recorded}, expected {expected}").into())
    }
}

/// The `sources` array fixes the rendered table order. Every top-level pin must
/// be listed, every listed name must have a table, and `dart` must be present
/// because it carries the upstream marker.
fn validate_sources(references: &[Table]) -> CheckResult<()> {
    let listed = source_names(references)?;

    validate_listed(references, &listed)?;
    validate_entries(references, &listed)?;
    validate_dart(references, &listed)
}

fn source_names(references: &[Table]) -> CheckResult<Vec<String>> {
    let root = references
        .iter()
        .find(|table| !table.array && table.name.is_empty())
        .ok_or("missing root table")?;

    array_field(root, "sources")
}

fn validate_listed(references: &[Table], listed: &[String]) -> CheckResult<()> {
    for source in references
        .iter()
        .filter(|table| !table.array && !table.name.is_empty())
    {
        if !listed.contains(&source.name) {
            return Err(format!("[{}] is missing from the sources list", source.name).into());
        }
    }

    Ok(())
}

fn validate_entries(references: &[Table], listed: &[String]) -> CheckResult<()> {
    for name in listed {
        validate_source(table(references, name)?, name)?;
    }

    Ok(())
}

fn validate_source(source: &Table, name: &str) -> CheckResult<()> {
    required(source, "repository")?;
    array_field(source, "crates")?;
    validate_pin(source, name)
}

fn validate_pin(source: &Table, name: &str) -> CheckResult<()> {
    let has_release = has_value(source, "release");
    let has_selected = has_value(source, "selected_commit");
    let has_commit = has_value(source, "commit");

    if !has_release && !has_selected && !has_commit {
        return Err(format!("[{name}] has no release or commit pin").into());
    }

    if has_selected && !has_commit {
        return Err(format!("[{name}] has selected_commit without commit").into());
    }

    Ok(())
}

fn validate_dart(references: &[Table], listed: &[String]) -> CheckResult<()> {
    let dart = table(references, "dart")?;
    required(dart, "upstream_kit_repository")?;
    required(dart, "upstream_kit_reference")?;

    if !listed.iter().any(|name| name == "dart") {
        return Err("sources must include dart".into());
    }

    Ok(())
}

fn has_value(table: &Table, key: &str) -> bool {
    table.values.get(key).is_some_and(|value| !value.is_empty())
}

/// Validates release labels and newest-first ordering across the history.
///
/// The newest row is the one compared with the current pins, so every older
/// row must already carry a release date and a larger-to-smaller version.
fn validate_history(rows: &[Parity]) -> CheckResult<()> {
    for row in rows {
        validate_release(&row.released)?;
    }

    validate_unreleased(rows)?;
    validate_order(rows)
}

/// Only the newest row may still be unreleased; older rows record their date.
fn validate_unreleased(rows: &[Parity]) -> CheckResult<()> {
    for row in rows.iter().skip(1) {
        if row.released == "unreleased" {
            return Err(format!(
                "only the newest parity row may be unreleased: {}",
                row.version
            )
            .into());
        }
    }

    Ok(())
}

/// Rejects duplicate or out-of-order rows: each version must be strictly
/// greater than the version after it.
fn validate_order(rows: &[Parity]) -> CheckResult<()> {
    for pair in rows.windows(2) {
        if version_key(&pair[0].version)? <= version_key(&pair[1].version)? {
            return Err(format!(
                "parity rows must be newest first: {} follows {}",
                pair[1].version, pair[0].version
            )
            .into());
        }
    }

    Ok(())
}

fn validate_release(released: &str) -> CheckResult<()> {
    if released == "unreleased" || is_date(released) {
        Ok(())
    } else {
        Err(format!("invalid released value {released}; use a date or unreleased").into())
    }
}

fn is_date(value: &str) -> bool {
    let bytes = value.as_bytes();

    if bytes.len() != DATE_LENGTH
        || bytes[DATE_MONTH_SEPARATOR] != b'-'
        || bytes[DATE_DAY_SEPARATOR] != b'-'
        || !bytes.iter().enumerate().all(|(index, byte)| {
            index == DATE_MONTH_SEPARATOR || index == DATE_DAY_SEPARATOR || byte.is_ascii_digit()
        })
    {
        return false;
    }

    let year = value[..DATE_MONTH_SEPARATOR].parse::<u32>().unwrap_or(0);
    let month = value[DATE_MONTH_SEPARATOR + 1..DATE_DAY_SEPARATOR]
        .parse::<u32>()
        .unwrap_or(0);
    let day = value[DATE_DAY_SEPARATOR + 1..].parse::<u32>().unwrap_or(0);

    (1..=days_in_month(year, month)).contains(&day)
}

fn days_in_month(year: u32, month: u32) -> u32 {
    let Some(index) = usize::try_from(month)
        .ok()
        .and_then(|month| month.checked_sub(1))
    else {
        return 0;
    };
    let Some(days) = MONTH_DAYS.get(index).copied() else {
        return 0;
    };

    if month == FEBRUARY && is_leap_year(year) {
        days + 1
    } else {
        days
    }
}

fn is_leap_year(year: u32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % LEAP_CENTURY_INTERVAL == 0)
}

fn version_key(version: &str) -> CheckResult<(u32, u32, u32)> {
    let parts: Vec<u32> = version
        .split('.')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .map_err(|_| format!("invalid version {version}"))?;

    match parts.as_slice() {
        [major, minor, patch] => Ok((*major, *minor, *patch)),
        _ => Err(format!("invalid version {version}").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REFERENCE: &str = "0138bb956d2d81ccc0c56edc602401c0df2f2b46";
    const HEADER: &str = "# Historical upstream parity for the workspace.\n#\n# Do not edit the tables by hand; run `mdt update`.\n\n";
    const RELEASED: &str = "[[parity]]
version = \"0.2.1\"
upstream_kit = \"8.5.0\"
reference = \"0138bb956d2d81ccc0c56edc602401c0df2f2b46\"
released = \"2026-11-09\"

[[parity]]
version = \"0.2.0\"
upstream_kit = \"8.5.0\"
reference = \"0138bb956d2d81ccc0c56edc602401c0df2f2b46\"
released = \"2026-11-08\"
";
    const UNRELEASED: &str = "[[parity]]
version = \"0.2.2\"
upstream_kit = \"8.5.0\"
reference = \"0138bb956d2d81ccc0c56edc602401c0df2f2b46\"
released = \"unreleased\"

[[parity]]
version = \"0.2.1\"
upstream_kit = \"8.5.0\"
reference = \"0138bb956d2d81ccc0c56edc602401c0df2f2b46\"
released = \"2026-11-09\"
";

    #[test]
    fn records_a_newer_version_above_the_newest_row() {
        let text = format!("{HEADER}{RELEASED}");
        let updated = record(&text, "0.2.2", "8.5.0", REFERENCE, "2026-12-01").unwrap();
        let row = format!(
            "[[parity]]\nversion = \"0.2.2\"\nupstream_kit = \"8.5.0\"\nreference = \"{REFERENCE}\"\nreleased = \"2026-12-01\"\n\n"
        );

        assert!(updated.starts_with(HEADER), "the header comment changed");
        assert_eq!(updated.matches("[[parity]]").count(), 3);
        assert_eq!(updated.find(&row), updated.find("[[parity]]"));
        assert!(updated.ends_with(RELEASED), "an existing row changed");
    }

    #[test]
    fn dates_the_unreleased_row_and_stays_idempotent() {
        let text = format!("{HEADER}{UNRELEASED}");
        let updated = record(&text, "0.2.2", "8.5.0", REFERENCE, "2026-12-01").unwrap();

        assert_eq!(updated, text.replace("unreleased", "2026-12-01"));
        assert_eq!(
            record(&updated, "0.2.2", "8.5.0", REFERENCE, "2026-12-01").unwrap(),
            updated
        );
    }

    #[test]
    fn keeps_a_dated_row_unchanged() {
        let text = format!("{HEADER}{RELEASED}");

        assert_eq!(
            record(&text, "0.2.1", "8.5.0", REFERENCE, "2026-12-01").unwrap(),
            text
        );
    }

    #[test]
    fn rejects_a_version_older_than_the_newest_row() {
        let text = format!("{HEADER}{RELEASED}");
        let error = record(&text, "0.1.0", "8.5.0", REFERENCE, "2026-12-01").unwrap_err();

        assert!(error.to_string().contains("newest first"), "{error}");
    }

    #[test]
    fn rejects_a_version_recorded_below_the_newest_row() {
        let text = format!("{HEADER}{RELEASED}");
        let error = record(&text, "0.2.0", "8.5.0", REFERENCE, "2026-12-01").unwrap_err();

        assert!(error.to_string().contains("already recorded"), "{error}");
    }

    #[test]
    fn rejects_an_invalid_date() {
        let text = format!("{HEADER}{RELEASED}");

        for date in [
            "2026-13-01",
            "2026-02-30",
            "2027-02-29",
            "2026-12-1",
            "today",
        ] {
            let error = record(&text, "0.2.2", "8.5.0", REFERENCE, date).unwrap_err();

            assert!(
                error.to_string().contains("invalid date"),
                "{date}: {error}"
            );
        }
    }

    #[test]
    fn accepts_a_leap_day() {
        let text = format!("{HEADER}{RELEASED}");

        assert!(record(&text, "0.2.2", "8.5.0", REFERENCE, "2028-02-29").is_ok());
    }
}
