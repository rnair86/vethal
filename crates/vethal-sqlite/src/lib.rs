//! SQLite storage adapter for Vethal's [`vethal_core::store::IndexStore`] contract.

mod error;
mod recovery;
mod schema;
mod search;
mod store;

pub use recovery::{OpenOutcome, discover_active_index};
pub use schema::{MIN_SQLITE_VERSION_NUMBER, SCHEMA_VERSION, SPLITTER_VERSION};
pub use store::SqliteIndexStore;
