//! Domain lookup failures occupy their original slots in a successful batch.

use super::{GetBatchIdentityRequest, Identity};
use crate::{
    Field,
    service::{Body, Error, Operation, Service, Verb},
};
use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

/// One wallet or domain lookup, in request order.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum BatchIdentityResult {
    /// A known identity, optionally resolved from a domain.
    Resolved(ResolvedBatchIdentity),
    /// A domain that could not be resolved.
    Unresolved(UnresolvedBatchIdentity),
}

impl BatchIdentityResult {
    fn input(&self) -> &str {
        match self {
            Self::Resolved(entry) => entry
                .input_domain
                .as_deref()
                .unwrap_or(&entry.identity.address),
            Self::Unresolved(entry) => &entry.input_domain,
        }
    }
}

/// An address and its classification, with the queried domain when supplied.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedBatchIdentity {
    /// The same complete identity returned by a single lookup.
    #[serde(flatten)]
    pub identity: Identity,
    /// The original domain when this was a domain lookup.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_domain: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    unresolved: Option<bool>,
}

/// An unresolved domain has no wallet address or classification.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnresolvedBatchIdentity {
    /// The original domain.
    pub input_domain: String,
    address: (),
    #[serde(rename = "type")]
    entity_type: &'static str,
    unresolved: bool,
}

mod wire {
    model!("Batch identity fields.", Entry {
        #[serde(deserialize_with = "serde::Deserialize::deserialize")]
        address: Option<String> => "address",
        entity_type: String => "type",
    } optional {
        input_domain: String => "inputDomain",
        unresolved: bool => "unresolved",
        name: String => "name",
        category: String => "category",
        tags: Vec<String> => "tags",
    });
}

impl<'de> Deserialize<'de> for BatchIdentityResult {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        let entry = wire::Entry::deserialize(decoder)?;
        let input_domain = parse_input_domain(entry.input_domain).map_err(D::Error::custom)?;

        match (
            entry.unresolved,
            entry.address,
            input_domain,
            entry.name,
            entry.category,
            entry.tags,
        ) {
            (
                Field::Value(true),
                None,
                Some(input_domain),
                Field::Missing,
                Field::Missing,
                Field::Missing,
            ) if entry.entity_type == "unknown" => Ok(Self::Unresolved(UnresolvedBatchIdentity {
                input_domain,
                address: (),
                entity_type: "unknown",
                unresolved: true,
            })),

            (
                flag @ (Field::Missing | Field::Value(false)),
                Some(address),
                input_domain,
                Field::Value(name),
                Field::Value(category),
                Field::Value(tags),
            ) => Ok(Self::Resolved(ResolvedBatchIdentity {
                identity: Identity {
                    address,
                    entity_type: entry.entity_type,
                    name,
                    category,
                    tags,
                },
                input_domain,
                unresolved: flag.value().copied(),
            })),

            _ => Err(D::Error::custom("inconsistent batch identity")),
        }
    }
}

fn parse_input_domain(field: Field<String>) -> Result<Option<String>, &'static str> {
    match field {
        Field::Missing => Ok(None),

        Field::Value(domain) if !domain.is_empty() => Ok(Some(domain)),
        _ => Err("invalid inputDomain"),
    }
}

impl Operation for GetBatchIdentityRequest {
    type Response = Vec<BatchIdentityResult>;
    const SERVICE: Service = Service::Wallet;
    const VERB: Verb = Verb::Post;
    const BODY: Body = Body::Json;

    fn path(&self) -> Vec<String> {
        vec!["v1".into(), "wallet".into(), "batch-identity".into()]
    }

    fn decode(&self, bytes: &[u8]) -> Result<Self::Response, Error> {
        crate::models::checked_json(bytes, |entries: &Self::Response| {
            entries
                .iter()
                .map(BatchIdentityResult::input)
                .eq(&self.addresses)
        })
        .map_err(Error::Schema)
    }
}
