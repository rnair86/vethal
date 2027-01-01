//! Engine-agnostic domain model and storage contracts for Vethal.

pub mod domain;
pub mod error;
pub mod lock;
pub mod paths;
pub mod query;
pub mod skip;
pub mod split;
pub mod store;
#[cfg(any(test, feature = "contract-tests"))]
pub mod store_contract;
pub mod sync;
