//! Validate JSON without converting numeric tokens.
use serde::{
    Deserializer,
    de::{self, MapAccess, SeqAccess, Visitor},
};
use serde_json::value::RawValue;
use std::{collections::BTreeSet, fmt};

// Match serde_json's container limit even though each raw container is parsed separately.
const MAX_CONTAINERS: u8 = 127;

#[derive(Clone, Copy)]
struct Validator {
    remaining: u8,
    reject_duplicates: bool,
}

impl Validator {
    fn check(self, raw: &RawValue) -> serde_json::Result<()> {
        let text = raw.get();
        let first = text.as_bytes()[0];

        // RawValue validates number syntax without converting to a machine number.
        // Decode strings as well to retain validation of escaped surrogate pairs.
        if first == b'"' {
            return serde_json::from_str::<String>(text).map(drop);
        }

        if !matches!(first, b'{' | b'[') {
            return Ok(());
        }

        let remaining = self
            .remaining
            .checked_sub(1)
            .ok_or_else(|| de::Error::custom("JSON recursion limit exceeded"))?;
        let mut parser = serde_json::Deserializer::from_str(text);
        let nested = Self { remaining, ..self };

        if first == b'{' {
            parser.deserialize_map(nested)
        } else {
            parser.deserialize_seq(nested)
        }
    }
}

impl<'de> Visitor<'de> for Validator {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON container")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while let Some(raw) = seq.next_element::<&RawValue>()? {
            self.check(raw).map_err(de::Error::custom)?;
        }

        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let mut keys = BTreeSet::new();

        while let Some(key) = map.next_key::<String>()? {
            if self.reject_duplicates && !keys.insert(key) {
                return Err(de::Error::custom("duplicate JSON object key"));
            }

            self.check(map.next_value::<&RawValue>()?)
                .map_err(de::Error::custom)?;
        }

        Ok(())
    }
}

pub(crate) fn unique(body: &[u8]) -> Result<(), serde_json::Error> {
    Validator {
        remaining: MAX_CONTAINERS,
        reject_duplicates: true,
    }
    .check(serde_json::from_slice(body)?)
}

pub(crate) fn syntax(raw: &RawValue) -> Result<(), serde_json::Error> {
    Validator {
        remaining: MAX_CONTAINERS,
        reject_duplicates: false,
    }
    .check(raw)
}
