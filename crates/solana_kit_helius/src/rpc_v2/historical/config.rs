//! The token filter shares the config object with the account options.

use super::super::DataSlice;
use crate::{enums::EnhancedCommitment, models::deserialize_object};
use serde::{Deserialize, Deserializer, Serialize, de::IntoDeserializer};

/// Supported historical representations. The provider defaults to Base64.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HistoricalAccountEncoding {
    /// Base64 account bytes.
    #[serde(rename = "base64")]
    Base64,
    /// Base64-wrapped Zstandard bytes.
    #[serde(rename = "base64+zstd")]
    Base64Zstd,
    /// Parsed JSON with Base64 fallback for unrecognized accounts.
    #[serde(rename = "jsonParsed")]
    JsonParsed,
}

/// Options shared by both historical reads.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GetHistoricalAccountInfoConfig {
    /// Encoding for the returned account.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoding: Option<HistoricalAccountEncoding>,
    /// Byte range, incompatible with parsed JSON.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_slice: Option<DataSlice>,
    /// Confirmed or finalized.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commitment: Option<EnhancedCommitment>,
    /// Minimum context slot for the read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_context_slot: Option<u64>,
}

impl GetHistoricalAccountInfoConfig {
    pub(super) fn validate(&self) -> Result<(), &'static str> {
        if self.encoding == Some(HistoricalAccountEncoding::JsonParsed) && self.data_slice.is_some()
        {
            return Err("jsonParsed cannot be combined with dataSlice");
        }
        Ok(())
    }
}

/// Select one mint or one token program. Omit the filter to include both token programs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum HistoricalTokenFilter {
    /// Match this mint.
    Mint(String),
    /// Match this token program.
    ProgramId(String),
}

/// Settings for a single historical owner page.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GetHistoricalTokenAccountsByOwnerConfig {
    /// Representation and context options.
    #[serde(flatten)]
    pub account: GetHistoricalAccountInfoConfig,
    /// An optional mint or program selector.
    #[serde(flatten)]
    pub filter: Option<HistoricalTokenFilter>,
    /// Page size from 1 through 25,000. Defaults to 25,000.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
    /// Opaque continuation key from the previous page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pagination_key: Option<String>,
}

impl GetHistoricalTokenAccountsByOwnerConfig {
    pub(super) fn validate(&self) -> Result<(), &'static str> {
        const MAX_PAGE_SIZE: u64 = 25_000;

        if let Some(limit) = self.limit
            && !(1..=MAX_PAGE_SIZE).contains(&limit)
        {
            return Err("historical page limit must be between 1 and 25000");
        }
        self.account.validate()
    }
}

// An optional key may be omitted, but a present key must carry its declared value.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

pub(super) fn string<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    T::deserialize(String::deserialize(d)?.into_deserializer())
}

fn tag<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    string(d).map(Some)
}

fn slice<'de, D: Deserializer<'de>>(d: D) -> Result<Option<DataSlice>, D::Error> {
    deserialize_object(d).map(Some)
}

// Read one map so duplicate and conflicting filters cannot disappear during flattening.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct Options {
    #[serde(deserialize_with = "tag")]
    encoding: Option<HistoricalAccountEncoding>,
    #[serde(deserialize_with = "slice")]
    data_slice: Option<DataSlice>,
    #[serde(deserialize_with = "tag")]
    commitment: Option<EnhancedCommitment>,
    #[serde(deserialize_with = "present")]
    min_context_slot: Option<u64>,
    #[serde(deserialize_with = "present")]
    mint: Option<String>,
    #[serde(deserialize_with = "present")]
    program_id: Option<String>,
    #[serde(deserialize_with = "present")]
    limit: Option<u64>,
    #[serde(deserialize_with = "present")]
    pagination_key: Option<String>,
}

impl Options {
    fn account(self) -> GetHistoricalAccountInfoConfig {
        GetHistoricalAccountInfoConfig {
            encoding: self.encoding,
            data_slice: self.data_slice,
            commitment: self.commitment,
            min_context_slot: self.min_context_slot,
        }
    }
}

impl<'de> Deserialize<'de> for GetHistoricalAccountInfoConfig {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        let options: Options = deserialize_object(decoder)?;
        if options.mint.is_some()
            || options.program_id.is_some()
            || options.limit.is_some()
            || options.pagination_key.is_some()
        {
            return Err(serde::de::Error::custom("unexpected token account options"));
        }
        let config = options.account();
        config.validate().map_err(serde::de::Error::custom)?;
        Ok(config)
    }
}

impl<'de> Deserialize<'de> for GetHistoricalTokenAccountsByOwnerConfig {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        let mut options: Options = deserialize_object(decoder)?;

        let filter = match (options.mint.take(), options.program_id.take()) {
            (Some(mint), None) => Some(HistoricalTokenFilter::Mint(mint)),
            (None, Some(id)) => Some(HistoricalTokenFilter::ProgramId(id)),
            (None, None) => None,
            _ => return Err(serde::de::Error::custom("mint and programId are exclusive")),
        };

        let config = Self {
            filter,
            limit: options.limit,
            pagination_key: options.pagination_key.take(),
            account: options.account(),
        };
        config.validate().map_err(serde::de::Error::custom)?;
        Ok(config)
    }
}
