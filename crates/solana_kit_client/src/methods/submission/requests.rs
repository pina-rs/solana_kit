//! Typed submission requests keep wire encoding explicit.
use super::{SignatureStatus, SignedWire};
use crate::methods::history::parse;
use crate::{
    Error,
    methods::{Commitment, Contextual, Method, ReadConfig},
};
use serde::{Serialize, Serializer, ser::SerializeSeq};
use solana_kit_core::{Address, Hash, Signature};

/// Wire encoding selected by the caller; independent of message version.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum WireEncoding {
    /// Bitcoin base58 alphabet.
    Base58,
    /// Canonical padded standard base64.
    Base64,
}

/// Submits exact signed wire and binds the acknowledgement to its primary signature.
///
/// Supports legacy/v0/v1 wire, including the larger V1 packet limit. The caller
/// owns signing and lifetime metadata. A matching acknowledgement proves neither
/// broadcast nor confirmation; a hostile node can still withhold the transaction.
#[derive(Debug)]
pub struct SendTransaction<'a> {
    /// Exact signed wire bytes, including any supported V1 envelope.
    pub wire: SignedWire<'a>,
    /// Explicit canonical wire encoding.
    pub encoding: WireEncoding,
    /// Optional node preflight/retry policy; the client itself never retries.
    pub config: SendConfig,
}

/// Node-side submission options; absent fields preserve node defaults.
#[derive(Debug, Default, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SendConfig {
    /// Skip the node's preflight verification/simulation when true.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skip_preflight: Option<bool>,
    /// Commitment for the node's preflight simulation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preflight_commitment: Option<Commitment>,
    /// Maximum node-side retries, encoded as an exact integer on all targets.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_retries: Option<u64>,
    /// Minimum evaluation slot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_context_slot: Option<u64>,
}
impl Serialize for SendTransaction<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Config {
            encoding: WireEncoding,
            #[serde(skip_serializing_if = "Option::is_none")]
            skip_preflight: Option<bool>,
            #[serde(skip_serializing_if = "Option::is_none")]
            preflight_commitment: Option<Commitment>,
            #[serde(skip_serializing_if = "Option::is_none")]
            max_retries: Option<u64>,
            #[serde(skip_serializing_if = "Option::is_none")]
            min_context_slot: Option<u64>,
        }
        let encoded = match self.encoding {
            WireEncoding::Base58 => bs58::encode(self.wire.bytes()).into_string(),
            WireEncoding::Base64 => crate::serde_wire::encode_base64(self.wire.bytes()),
        };
        (
            encoded,
            Config {
                encoding: self.encoding,
                skip_preflight: self.config.skip_preflight,
                preflight_commitment: self.config.preflight_commitment,
                max_retries: self.config.max_retries,
                min_context_slot: self.config.min_context_slot,
            },
        )
            .serialize(s)
    }
}
impl Method for SendTransaction<'_> {
    type Response = Signature;
    const NAME: &'static str = "sendTransaction";
    fn decode(&self, json: &str) -> Result<Self::Response, Error> {
        let actual = decode_signature(json)?;
        let expected = self.wire.signature();

        if actual != expected {
            return Err(Error::SubmissionSignatureMismatch {
                expected,
                actual: Box::new(actual),
            });
        }

        Ok(actual)
    }
}
fn decode_signature(json: &str) -> Result<Signature, Error> {
    crate::validate::decode::decode_signature(json)
}

/// Estimates fees for the exact message bytes encoded canonically as base64.
#[derive(Debug)]
pub struct FeeForMessage<'a>(pub &'a [u8], pub Option<ReadConfig>);
impl Serialize for FeeForMessage<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(1 + usize::from(self.1.is_some())))?;
        seq.serialize_element(&crate::serde_wire::encode_base64(self.0))?;

        if let Some(config) = self.1 {
            seq.serialize_element(&config)?;
        }

        seq.end()
    }
}
impl Method for FeeForMessage<'_> {
    type Response = Contextual<Option<u64>>;
    const NAME: &'static str = "getFeeForMessage";
    fn decode(&self, json: &str) -> Result<Self::Response, Error> {
        parse::<crate::wire::NullableContext<u64>>(json).map(|wire| Contextual {
            context: wire.context,
            value: wire.value,
        })
    }
}

/// Optional commitment for an airdrop request.
#[derive(Debug, Default, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AirdropConfig {
    /// Required commitment, or node default when omitted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commitment: Option<Commitment>,
    /// Recent blockhash used to evaluate the airdrop.
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::serde_wire::serialize_optional_hash"
    )]
    pub recent_blockhash: Option<Hash>,
}

/// Requests an airdrop; never automatically retried by the client.
#[derive(Debug)]
pub struct RequestAirdrop(pub Address, pub u64, pub Option<AirdropConfig>);
impl Serialize for RequestAirdrop {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(2 + usize::from(self.2.is_some())))?;
        seq.serialize_element(&crate::serde_wire::SerializeAddress(self.0))?;
        seq.serialize_element(&self.1)?;

        if let Some(config) = self.2 {
            seq.serialize_element(&config)?;
        }

        seq.end()
    }
}
impl Method for RequestAirdrop {
    type Response = Signature;
    const NAME: &'static str = "requestAirdrop";
    fn decode(&self, json: &str) -> Result<Self::Response, Error> {
        decode_signature(json)
    }
}

/// Optional historical-storage search for signature statuses.
#[derive(Debug, Default, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StatusesConfig {
    /// False stays explicit; absence preserves the node default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_transaction_history: Option<bool>,
    /// Confirmation level. The node default is processed; helpers must not inject one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commitment: Option<Commitment>,
    /// Minimum acceptable evaluation slot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_context_slot: Option<u64>,
}

/// Reads positional statuses for at most 256 validated signatures.
#[derive(Debug)]
pub struct SignatureStatuses<'a>(pub &'a [Signature], pub Option<StatusesConfig>);
impl Serialize for SignatureStatuses<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if self.0.len() > 256 {
            return Err(serde::ser::Error::custom(
                "at most 256 signatures are allowed",
            ));
        }

        let mut seq = s.serialize_seq(Some(1 + usize::from(self.1.is_some())))?;
        seq.serialize_element(&crate::serde_wire::SerializeSignatures(self.0))?;

        if let Some(config) = self.1 {
            seq.serialize_element(&config)?;
        }

        seq.end()
    }
}
impl Method for SignatureStatuses<'_> {
    type Response = Contextual<Vec<Option<SignatureStatus>>>;
    const NAME: &'static str = "getSignatureStatuses";
    fn decode(&self, json: &str) -> Result<Self::Response, Error> {
        let result: Self::Response = parse(json)?;

        if result.value.len() != self.0.len() {
            return Err(super::responses::schema(
                "status result cardinality differs from request",
            ));
        }

        for status in result.value.iter().flatten() {
            status.validate()?;
        }

        Ok(result)
    }
}
