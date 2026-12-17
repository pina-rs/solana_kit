//! Generated SPL Token codecs and explicit invocation builders for off-chain clients.
//! On-chain programs should use Pina or official Solana program libraries.
#![no_std]
extern crate alloc;
mod generated;
pub use generated::*;
#[cfg(feature = "plans")]
mod plans;
#[cfg(feature = "plans")]
pub use plans::*;
#[cfg(feature = "plans")]
mod destination;
#[cfg(feature = "plans")]
pub use destination::*;
