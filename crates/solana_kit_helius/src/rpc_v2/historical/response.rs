//! Historical results distinguish the index watermark from the last write.

use super::HistoricalAccountEncoding;
use serde::{Deserialize, Serialize};

model!(
    "The latest slot indexed when Helius served the read.",
    HistoricalContext { slot: u64 => "slot" } optional {}
);

model!(
    "The write that produced this state. Non-transaction writes have a null index.",
    HistoricalAccountWritePosition {
        slot: u64 => "slot",
        #[serde(deserialize_with = "serde::Deserialize::deserialize")]
        transaction_index: Option<u64> => "transactionIndex",
    } optional {}
);

model!(
    "Program-defined parsed data with its parser name and full allocation size.",
    HistoricalParsedAccountData {
        program: String => "program",
        parsed: serde_json::Value => "parsed",
        space: u64 => "space",
    } optional {}
);

/// Tag on the encoded bytes. Compressed data stays compressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HistoricalBinaryEncoding {
    /// Base64 account bytes.
    #[serde(rename = "base64")]
    Base64,
    /// Base64-wrapped Zstandard bytes.
    #[serde(rename = "base64+zstd")]
    Base64Zstd,
}

/// The original encoded pair or parsed data. A parsed read can fall back to Base64.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum HistoricalAccountData {
    /// Exact provider text and encoding tag, without decoding or decompression.
    Encoded(
        String,
        #[serde(deserialize_with = "super::config::string")] HistoricalBinaryEncoding,
    ),
    /// Program-defined JSON and parser metadata.
    Parsed(HistoricalParsedAccountData),
}

impl HistoricalAccountData {
    pub(super) fn matches(&self, encoding: Option<HistoricalAccountEncoding>) -> bool {
        use HistoricalAccountEncoding::{Base64, Base64Zstd, JsonParsed};
        matches!(
            (self, encoding.unwrap_or(Base64)),
            (Self::Parsed(_), JsonParsed)
                | (
                    Self::Encoded(_, HistoricalBinaryEncoding::Base64),
                    Base64 | JsonParsed
                )
                | (
                    Self::Encoded(_, HistoricalBinaryEncoding::Base64Zstd),
                    Base64Zstd
                )
        )
    }
}

model!(
    "Historical account state. The v5 SDK fixture's rentEpoch exceeds u64::MAX.",
    HistoricalAccount {
        lamports: u64 => "lamports",
        owner: String => "owner",
        data: HistoricalAccountData => "data",
        executable: bool => "executable",
        rent_epoch: u128 => "rentEpoch",
        space: u64 => "space",
        last_updated_at: HistoricalAccountWritePosition => "lastUpdatedAt",
    } optional {}
);

model!(
    "A historical lookup. An explicit null value means the account did not exist.",
    GetHistoricalAccountInfoResponse {
        context: HistoricalContext => "context",
        #[serde(deserialize_with = "serde::Deserialize::deserialize")]
        value: Option<HistoricalAccount> => "value",
    } optional {}
);

model!(
    "A historical token account and its address.",
    HistoricalKeyedAccount {
        pubkey: String => "pubkey",
        account: HistoricalAccount => "account",
    } optional {}
);

model!(
    "One page. Only a null paginationKey ends the scan, even when accounts is empty.",
    HistoricalTokenAccountPage {
        accounts: Vec<HistoricalKeyedAccount> => "accounts",
        #[serde(deserialize_with = "serde::Deserialize::deserialize")]
        pagination_key: Option<String> => "paginationKey",
    } optional {}
);

model!(
    "One historical owner page and the latest indexed slot.",
    GetHistoricalTokenAccountsByOwnerResponse {
        context: HistoricalContext => "context",
        value: HistoricalTokenAccountPage => "value",
    } optional {}
);
