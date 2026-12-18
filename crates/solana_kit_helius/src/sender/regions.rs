//! Confidential Sender routing and pinned tip metadata, without automatic dialing.

pub use crate::enums::SenderRegion;

/// Number of lamports in one SOL.
pub const LAMPORTS_PER_SOL: u64 = 1_000_000_000;
/// Pinned Sender Max minimum tip in lamports.
pub const MIN_TIP_LAMPORTS_MAX: u64 = 1_000_000;
/// Pinned SWQOS-only minimum tip in lamports.
pub const MIN_TIP_LAMPORTS_SWQOS: u64 = 5_000;

/// Pinned tip-account strings. The caller selects and validates its payment recipient.
pub const TIP_ACCOUNTS: [&str; 10] = [
    "4ACfpUFoaSD9bfPdeu6DBt89gB6ENTeHBXCAi87NhDEE",
    "D2L6yPZ2FmmmTKPgzaMKdhu6EWZcTpLy1Vhx8uvZe7NZ",
    "9bnz4RShgq1hAnLnZbP8kbgBg1kEmcJBYQq3gQbmnSta",
    "5VY91ws6B2hMmBFRsXkoAAdsPHBJwRfBht4DXox3xkwn",
    "2nyhqdwKcJZR2vcqCyrYsaPVdAnFoJjiksCXJ7hfEYgD",
    "2q5pghRs6arqVjRvT5gfgWfWcHWmw1ZuCzphgd5KfWGJ",
    "wyvPkWjVZz1M8fHQnMMCDTQDbkManefNNhweYk5WkcF",
    "3KCKozbAaF75qEU33jtzozcJ29yJuaLJTy2jFdzUY8bT",
    "4vieeGHPYPG2MmyPRcYjdiDmmhN3ww7hsFNap8pVN3Ey",
    "4TQLFNWK8AovT1gFvda5jfw2oJeRMKEmw7aH6MGBJ3or",
];

impl SenderRegion {
    /// Returns the same mainnet gateway for every legacy region key.
    ///
    /// Sender v5 has no regional selection or ping route. For cluster-aware
    /// discovery use [`crate::Config::sender_origin`].
    pub const fn origin(self) -> &'static str {
        super::MAINNET_ORIGIN
    }

    /// Returns the mainnet fast URL without credentials or routing flags.
    pub fn fast_url(self) -> String {
        format!("{}/fast", self.origin())
    }
}
