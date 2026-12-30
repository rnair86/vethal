//! SQLite storage adapter for Vethal's [`vethal_core::store::IndexStore`] contract.

mod error;
mod schema;
mod search;
mod store;

pub use schema::{MIN_SQLITE_VERSION_NUMBER, SCHEMA_VERSION, SPLITTER_VERSION};
pub use store::SqliteIndexStore;
