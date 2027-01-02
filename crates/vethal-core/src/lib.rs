//! Engine-agnostic domain model and storage contracts for Vethal.

pub mod domain;
pub mod error;
pub mod freshness;
pub mod lock;
pub mod outline;
pub mod paths;
pub mod query;
pub mod search;
pub mod skip;
pub mod split;
pub mod store;
#[cfg(any(test, feature = "contract-tests"))]
pub mod store_contract;
pub mod sync;
