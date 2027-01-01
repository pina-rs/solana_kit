//! Read only public native accessibility captures saved by NativeTester.
use crate::{Error, Result, require};
use leptoskit_testing::native::{Locator, NativeTester, Platform};
use quick_xml::{
    Reader, XmlVersion,
    events::{BytesStart, Event},
};
use std::{collections::BTreeMap, fs};

/// Android transforms button text; iOS text selectors exclude title children.
pub(crate) fn action(platform: Platform, label: &str) -> Locator {
    match platform {
        Platform::Android => Locator::accessibility_id(label),
        Platform::Ios | Platform::Macos | Platform::Windows | Platform::Linux => {
            Locator::text(label)
        }
    }
}

const SIGNING_REVIEW: &str = "Approve local wallet signature";

/// The local signing review names both the dialog and its live heading.
/// Mac2 text queries match either node, so macOS waits on the heading value.
pub(crate) fn signing_review(platform: Platform) -> Locator {
    match platform {
        Platform::Macos => Locator::Xpath(format!("//*[@value='{SIGNING_REVIEW}']")),
        Platform::Android | Platform::Ios | Platform::Windows | Platform::Linux => {
            Locator::text(SIGNING_REVIEW)
        }
    }
}

/// Select exactly one matching labelled native element in the latest capture.
pub(crate) fn value(tester: &NativeTester, identifier: &str) -> Result<String> {
    let capture = fs::read_dir(tester.artifacts())?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<Vec<_>>>()?
        .into_iter()
        .filter(|path| path.extension().is_some_and(|extension| extension == "xml"))
        .max()
        .ok_or_else(|| Error::Response("no actual native accessibility capture".into()))?;
    let xml = fs::read_to_string(capture)?;
    parse(&xml, identifier)
}

fn parse(xml: &str, identifier: &str) -> Result<String> {
    let mut reader = Reader::from_str(xml);
    let mut values = Vec::new();

    loop {
        let event = reader
            .read_event()
            .map_err(|error| Error::Response(error.to_string()))?;

        match event {
            Event::Start(element) | Event::Empty(element) => {
                values.extend(labelled_value(&element, identifier)?);
            }
            Event::Eof => break,
            _ => {}
        }
    }

    require(
        values.len() == 1,
        format!(
            "expected one native public value for {identifier:?}, found {}",
            values.len()
        ),
    )?;
    Ok(values.remove(0))
}

fn labelled_value(element: &BytesStart<'_>, identifier: &str) -> Result<Option<String>> {
    let attributes = attributes(element)?;
    let selected = ["name", "identifier", "resource-id", "content-desc"]
        .iter()
        .any(|key| {
            attributes
                .get(*key)
                .is_some_and(|value| value == identifier)
        });

    if !selected {
        return Ok(None);
    }

    let text = ["value", "text", "label"]
        .into_iter()
        .find_map(|key| attributes.get(key).filter(|value| !value.is_empty()))
        .ok_or_else(|| Error::Response("labelled native element has no text".into()))?;
    Ok(Some(text.clone()))
}

fn attributes(element: &BytesStart<'_>) -> Result<BTreeMap<String, String>> {
    let mut values = BTreeMap::new();

    for attribute in element.attributes() {
        let attribute = attribute.map_err(|error| Error::Response(error.to_string()))?;
        let name = attribute.key.as_ref().to_owned();
        let value = attribute
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|error| Error::Response(error.to_string()))?
            .into_owned();
        values.insert(name, value);
    }

    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn android_capture_reads_the_named_public_value_and_rejects_duplicates() {
        let control = r#"<android.widget.TextView text="public account" content-desc="Local wallet address"/>"#;
        assert_eq!(
            parse(control, "Local wallet address").unwrap(),
            "public account"
        );
        assert!(
            parse(
                &format!("<hierarchy>{control}{control}</hierarchy>"),
                "Local wallet address"
            )
            .is_err()
        );
    }

    #[test]
    fn macos_signing_review_matches_only_the_live_heading() {
        let tree = r#"
            <XCUIElementTypeGroup label="Approve local wallet signature" identifier="Approve local wallet signature">
              <XCUIElementTypeStaticText value="Approve local wallet signature"/>
              <XCUIElementTypeButton title="Approve signature"/>
            </XCUIElementTypeGroup>
        "#;

        assert_eq!(macos_text_matches(tree, SIGNING_REVIEW).unwrap(), 2);
        assert_eq!(
            macos_signing_review_matches(tree, &signing_review(Platform::Macos)).unwrap(),
            1
        );
        assert!(matches!(
            signing_review(Platform::Ios),
            Locator::Text(label) if label == SIGNING_REVIEW
        ));
    }

    fn macos_text_matches(xml: &str, text: &str) -> Result<usize> {
        count_macos(xml, |attributes| {
            ["title", "label", "value"]
                .iter()
                .any(|key| attributes.get(*key).is_some_and(|value| value == text))
        })
    }

    fn macos_signing_review_matches(xml: &str, locator: &Locator) -> Result<usize> {
        match locator {
            Locator::Text(text) => macos_text_matches(xml, text),
            Locator::Xpath(xpath) => {
                let value = xpath
                    .strip_prefix("//*[@value='")
                    .and_then(|rest| rest.strip_suffix("']"))
                    .ok_or_else(|| Error::Response(format!("unexpected review xpath {xpath}")))?;

                count_macos(xml, |attributes| {
                    attributes.get("value").is_some_and(|found| found == value)
                })
            }
            other => Err(Error::Response(format!(
                "unexpected review locator {other:?}"
            ))),
        }
    }

    fn count_macos(
        xml: &str,
        matches: impl Fn(&BTreeMap<String, String>) -> bool,
    ) -> Result<usize> {
        let mut reader = Reader::from_str(xml);
        let mut count = 0;

        loop {
            let event = reader
                .read_event()
                .map_err(|error| Error::Response(error.to_string()))?;

            match event {
                Event::Start(element) | Event::Empty(element) => {
                    count += usize::from(macos_element_matches(&element, &matches)?);
                }
                Event::Eof => break,
                _ => {}
            }
        }

        Ok(count)
    }

    fn macos_element_matches(
        element: &BytesStart<'_>,
        matches: &impl Fn(&BTreeMap<String, String>) -> bool,
    ) -> Result<bool> {
        let attributes = attributes(element)?;
        Ok(matches(&attributes))
    }
}
