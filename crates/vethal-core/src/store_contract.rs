//! Engine-agnostic storage contract assertions for [`crate::store::IndexStore`].
//!
//! The assertions exercise only the public `IndexStore` interface and
//! standard-library types, so any storage engine can prove the four mandatory
//! Vethal storage promises without depending on SQLite. The name-search
//! assertion additionally checks `find_name` tie-breaking and `other_names`.
//!
//! Every assertion takes a store factory `Fn(&Path) -> S` plus a `temp_root`
//! directory supplied by the engine harness (typically Cargo's
//! `CARGO_TARGET_TMPDIR`). Temporary index and coordination directories are
//! created under `temp_root` and removed when each assertion finishes.

mod atomic;
mod fixtures;
mod names;
mod observation;
mod processes;
mod rebuild;

pub use atomic::assert_atomic_replace_and_remove;
pub use names::assert_name_tie_breaks_and_other_names;
pub use processes::{
    assert_concurrent_read_write_consistency, assert_killed_writer_crash_safety, run_child_worker,
};
pub use rebuild::assert_delete_and_rebuild_equivalence;
