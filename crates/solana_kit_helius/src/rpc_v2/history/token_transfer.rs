//! Token transfers refine the existing history request without adding required struct fields.

use super::{
    GetTransactionsForAddressConfig, GetTransactionsForAddressRequest,
    GetTransactionsForAddressResponse, TransactionFilters,
};
use serde::{Deserialize, Serialize};
use solana_kit_client::methods::Method;

/// Direction relative to the address whose history is being queried.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TransferDirection {
    /// Received by the address.
    In,
    /// Sent by the address.
    Out,
    /// Either direction.
    Any,
}

filter_request!(
    #[derive(Default)]
    "Bounds on raw on-chain amounts. The provider accepts no equality operator here.",
    TransferComparisonFilter {} optional {
        gt: u64 => "gt", gte: u64 => "gte", lt: u64 => "lt", lte: u64 => "lte",
    }
);

filter_request!(
    #[derive(Default)]
    "All supplied constraints must match the same transfer.",
    TokenTransferFilter {} optional {
        with_address: String => "with",
        direction: TransferDirection => "direction",
        mint: String => "mint",
        amount: TransferComparisonFilter => "amount",
    }
);

/// A positional history request with a required `filters.tokenTransfer` predicate.
///
/// Construct with [`GetTransactionsForAddressRequest::with_token_transfer`].
#[derive(Debug, Clone, PartialEq)]
pub struct TokenTransferHistory {
    request: GetTransactionsForAddressRequest,
    filters: Filters,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Filters {
    #[serde(rename = "tokenTransfer")]
    token_transfer: TokenTransferFilter,
    #[serde(flatten)]
    other: TransactionFilters,
}

#[derive(Serialize, Deserialize)]
struct Config<C, F> {
    filters: F,
    #[serde(flatten)]
    settings: C,
}

impl GetTransactionsForAddressRequest {
    /// Adds a token transfer predicate alongside any existing history filters.
    #[must_use]
    pub fn with_token_transfer(
        mut self,
        token_transfer: TokenTransferFilter,
    ) -> TokenTransferHistory {
        let config = self.config.get_or_insert_default();
        let other = config.filters.take().unwrap_or_default();

        TokenTransferHistory {
            request: self,
            filters: Filters {
                token_transfer,
                other,
            },
        }
    }
}

impl Serialize for TokenTransferHistory {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let config = Config {
            settings: &self.request.config,
            filters: &self.filters,
        };
        (&self.request.address, config).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for TokenTransferHistory {
    fn deserialize<D: serde::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        let (address, config): (String, Config<GetTransactionsForAddressConfig, Filters>) =
            Deserialize::deserialize(decoder)?;
        let request = GetTransactionsForAddressRequest {
            address,
            config: Some(config.settings),
        };

        Ok(Self {
            request,
            filters: config.filters,
        })
    }
}

impl Method for TokenTransferHistory {
    type Response = GetTransactionsForAddressResponse;
    const NAME: &'static str = GetTransactionsForAddressRequest::NAME;

    fn decode(&self, result: &str) -> Result<Self::Response, solana_kit_client::Error> {
        self.request.decode(result)
    }
}
