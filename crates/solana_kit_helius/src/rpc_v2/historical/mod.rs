//! Historical state reads are beta on mainnet, Business plans and above, from slot 444959999.

mod config;
mod response;

pub use config::*;
pub use response::*;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Read the latest indexed state, the end of a slot or the state just after a transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum HistoricalAccountQuery {
    /// Latest indexed slot, sent as an empty object.
    Latest {},
    /// End of the specified slot.
    EndOfSlot {
        /// Slot to read.
        slot: u64,
    },
    /// State immediately after a transaction in the specified slot.
    AfterTransaction {
        /// Slot containing the transaction.
        slot: u64,
        /// Transaction position within that slot.
        #[serde(rename = "transactionIndex")]
        transaction_index: u64,
    },
}

impl Default for HistoricalAccountQuery {
    fn default() -> Self {
        Self::Latest {}
    }
}

macro_rules! historical_request {
    ($doc:literal, $name:ident, $address:ident, $config:ty) => {
        #[doc = $doc]
        #[derive(Debug, Clone, PartialEq)]
        pub struct $name {
            /// Address in the first positional argument.
            pub $address: String,
            /// Position to read. The default selects the latest indexed slot.
            pub query: HistoricalAccountQuery,
            /// Options in the third positional argument, empty by default.
            pub config: $config,
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
                let ($address, query, config) = Deserialize::deserialize(decoder)?;
                Ok(Self {
                    $address,
                    query,
                    config,
                })
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                self.config.validate().map_err(serde::ser::Error::custom)?;
                (&self.$address, self.query, &self.config).serialize(serializer)
            }
        }
    };
}

historical_request!(
    "Read one historical account. A successful lookup can return an absent account.",
    GetHistoricalAccountInfoRequest,
    address,
    GetHistoricalAccountInfoConfig
);
historical_request!(
    "Read one page of historical SPL Token and Token-2022 accounts. Pin the slot across pages.",
    GetHistoricalTokenAccountsByOwnerRequest,
    owner_address,
    GetHistoricalTokenAccountsByOwnerConfig
);

method!(
    GetHistoricalAccountInfoRequest,
    "getHistoricalAccountInfo",
    GetHistoricalAccountInfoResponse,
    |request, result| result
        .value
        .as_ref()
        .is_none_or(|account| account.data.matches(request.config.encoding))
);
method!(
    GetHistoricalTokenAccountsByOwnerRequest,
    "getHistoricalTokenAccountsByOwner",
    GetHistoricalTokenAccountsByOwnerResponse,
    |request, result| result
        .value
        .accounts
        .iter()
        .all(|entry| entry.account.data.matches(request.config.account.encoding))
);
