//! Engine-agnostic storage contract assertions for [`IndexStore`].
//!
//! These assertions exercise only the public [`IndexStore`] interface and
//! standard-library types, so any storage engine can prove the four mandatory
//! Vethal storage promises without depending on SQLite.

use std::env;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Barrier;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::domain::{FileRecord, MatchTier, NameSearchResult, Piece, PieceInfo, PieceInput, Scope};
use crate::store::IndexStore;

const WORKER_ENV: &str = "VETHAL_CONTRACT_HELPER";
const DIR_ENV: &str = "VETHAL_CONTRACT_DIR";
const CONTROL_ENV: &str = "VETHAL_CONTRACT_CONTROL";
const WRITER_ID_ENV: &str = "VETHAL_CONTRACT_WRITER_ID";
const READER_ID_ENV: &str = "VETHAL_CONTRACT_READER_ID";

const ROLE_CONCURRENT_READER: &str = "concurrent-reader";
const ROLE_CONCURRENT_WRITER: &str = "concurrent-writer";
const ROLE_KILLED_WRITER: &str = "killed-writer";

const ATOMIC_REL: &str = "src/atomic.rs";
const CONCURRENT_RELS: [&str; 3] = ["src/conc_a.rs", "src/conc_b.rs", "src/conc_shared.rs"];
const CONCURRENT_ITERATIONS: u64 = 30;
const CONCURRENT_WRITER_COUNT: usize = 2;
const CONCURRENT_READER_COUNT: usize = 2;
const KILLED_RELS: [&str; 2] = ["src/killed_a.rs", "src/killed_b.rs"];
const KILLED_PROGRESS_FILE: &str = ".contract-killed-progress";
const KILLED_LOOP_LIMIT: u64 = 1_000_000_000;

static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
struct FixtureShape {
    piece_count: usize,
    padding_bytes: usize,
}

const ATOMIC_SHAPE: FixtureShape = FixtureShape {
    piece_count: 3,
    padding_bytes: 0,
};
const CONCURRENT_SHAPE: FixtureShape = FixtureShape {
    piece_count: 3,
    padding_bytes: 0,
};
const KILLED_SHAPE: FixtureShape = FixtureShape {
    piece_count: 24,
    padding_bytes: 4096,
};

struct ContractDir {
    root: PathBuf,
    index: PathBuf,
}

impl ContractDir {
    fn new(name: &str) -> Self {
        let id = NEXT_DIR_ID.fetch_add(1, Ordering::Relaxed);
        let base = contract_temp_root();
        let root = base.join(format!(
            "vethal-contract-{name}-{}-{id}",
            std::process::id()
        ));
        let index = root.join("index");
        if root.exists() {
            let _ = fs::remove_dir_all(&root);
        }
        fs::create_dir_all(&index)
            .unwrap_or_else(|error| panic!("create contract dir {}: {error}", index.display()));
        Self { root, index }
    }

    fn path(&self) -> &Path {
        &self.index
    }

    fn control_path(&self) -> &Path {
        &self.root
    }

    fn reset(&self) {
        if self.index.exists() {
            fs::remove_dir_all(&self.index)
                .unwrap_or_else(|error| panic!("remove {}: {error}", self.index.display()));
        }
        fs::create_dir_all(&self.index)
            .unwrap_or_else(|error| panic!("recreate {}: {error}", self.index.display()));
    }
}

impl Drop for ContractDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn contract_temp_root() -> PathBuf {
    if let Some(dir) = env::var_os("CARGO_TARGET_TMPDIR") {
        return PathBuf::from(dir);
    }
    if let Some(dir) = env::var_os("CARGO_TARGET_DIR") {
        return PathBuf::from(dir).join("tmp");
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("tmp")
}

/// Asserts that replacing and removing a file is atomic.
pub fn assert_atomic_replace_and_remove<S, F>(open: F)
where
    S: IndexStore,
    F: Fn(&Path) -> S,
{
    assert_basic_lifecycle(&open);
    assert_edit_sequence_matches_fresh(&open);
    assert_concurrent_replace(&open);
    assert_concurrent_remove(&open);
}

fn assert_concurrent_replace<S, F>(open: &F)
where
    S: IndexStore,
    F: Fn(&Path) -> S,
{
    let dir = ContractDir::new("atomic-replace");
    let rel = ATOMIC_REL;
    let shape = ATOMIC_SHAPE;
    let seed_store = open(dir.path());
    seed_store
        .replace_file(&fixture_file(rel, 0), &fixture_pieces(rel, 0, shape))
        .expect("seed atomic replace fixture");
    drop(seed_store);

    let reader_count = 3usize;
    let min_generations = 10u64;
    let min_observations = 60usize;
    let max_generations = 2_000u64;
    let writer_done = AtomicBool::new(false);
    let reader_stopped = AtomicBool::new(false);
    let observations = AtomicUsize::new(0);
    let barrier = Barrier::new(reader_count + 1);
    let writer_store = open(dir.path());
    let reader_stores: Vec<S> = (0..reader_count).map(|_| open(dir.path())).collect();

    thread::scope(|scope| {
        let _done_guard = DoneOnDrop(&writer_done);
        let mut handles = Vec::new();
        for (reader_id, store) in reader_stores.into_iter().enumerate() {
            let barrier_ref = &barrier;
            let writer_done_ref = &writer_done;
            let reader_stopped_ref = &reader_stopped;
            let observations_ref = &observations;
            handles.push(scope.spawn(move || {
                let _stopped_guard = FlagOnDrop(reader_stopped_ref);
                barrier_ref.wait();
                let mut cycles = 0usize;
                let mut previous = None;
                while !writer_done_ref.load(Ordering::Acquire) {
                    let observation = check_cycle(&store, rel, shape).unwrap_or_else(|error| {
                        panic!("atomic replace reader {reader_id} cycle {cycles}: {error}")
                    });
                    let context = format!("atomic replace reader {reader_id} cycle {cycles}");
                    require_present(observation, &context).unwrap_or_else(|error| panic!("{error}"));
                    if let Some(previous) = previous {
                        require_non_decreasing(previous, observation, &context)
                            .unwrap_or_else(|error| panic!("{error}"));
                    }
                    previous = Some(observation);
                    cycles += 1;
                    observations_ref.fetch_add(1, Ordering::Relaxed);
                    thread::yield_now();
                }
                let final_observation =
                    check_cycle(&store, rel, shape).unwrap_or_else(|error| {
                        panic!("atomic replace reader {reader_id} final observation: {error}")
                    });
                assert!(
                    final_observation.at_rest_generation().is_some(),
                    "atomic replace reader {reader_id} final observation is not a stable generation: {final_observation:?}"
                );
                assert!(
                    cycles > 0,
                    "atomic replace reader {reader_id} completed zero concurrent checks"
                );
            }));
        }

        barrier.wait();
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut generation = 1u64;
        while generation <= max_generations {
            assert!(
                !reader_stopped.load(Ordering::Acquire),
                "atomic replace reader stopped unexpectedly while writer was active"
            );
            writer_store
                .replace_file(
                    &fixture_file(rel, generation),
                    &fixture_pieces(rel, generation, shape),
                )
                .expect("atomic replace");
            generation += 1;
            if generation > min_generations
                && observations.load(Ordering::Acquire) >= min_observations
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for atomic replace readers to observe concurrent states"
            );
            thread::yield_now();
        }
        writer_done.store(true, Ordering::Release);
        for handle in handles {
            handle
                .join()
                .expect("atomic replace reader thread panicked");
        }
        assert!(
            observations.load(Ordering::Acquire) >= min_observations,
            "writer stopped before readers observed enough replacement states"
        );
    });

    drop(writer_store);
    let store = open(dir.path());
    let final_observation =
        check_cycle(&store, rel, shape).expect("final atomic replacement observation");
    assert!(
        final_observation.at_rest_generation().is_some(),
        "final atomic replacement state is not a stable complete generation: {final_observation:?}"
    );
}

fn assert_concurrent_remove<S, F>(open: &F)
where
    S: IndexStore,
    F: Fn(&Path) -> S,
{
    let dir = ContractDir::new("atomic-remove");
    let rel = ATOMIC_REL;
    let shape = ATOMIC_SHAPE;
    let seed_store = open(dir.path());
    seed_store
        .replace_file(&fixture_file(rel, 0), &fixture_pieces(rel, 0, shape))
        .expect("seed atomic remove fixture");
    drop(seed_store);

    let reader_count = 3usize;
    let writer_done = AtomicBool::new(false);
    let reader_stopped = AtomicBool::new(false);
    let observed_once: Vec<AtomicBool> =
        (0..reader_count).map(|_| AtomicBool::new(false)).collect();
    let barrier = Barrier::new(reader_count + 1);
    let writer_store = open(dir.path());
    let reader_stores: Vec<S> = (0..reader_count).map(|_| open(dir.path())).collect();

    thread::scope(|scope| {
        let _done_guard = DoneOnDrop(&writer_done);
        let mut handles = Vec::new();
        for (reader_id, store) in reader_stores.into_iter().enumerate() {
            let barrier_ref = &barrier;
            let writer_done_ref = &writer_done;
            let reader_stopped_ref = &reader_stopped;
            let observed_once_ref = &observed_once;
            handles.push(scope.spawn(move || {
                let _stopped_guard = FlagOnDrop(reader_stopped_ref);
                barrier_ref.wait();
                let mut cycles = 0usize;
                let mut saw_absent = false;
                while !writer_done_ref.load(Ordering::Acquire) {
                    let observation = check_cycle(&store, rel, shape).unwrap_or_else(|error| {
                        panic!("atomic remove reader {reader_id} cycle {cycles}: {error}")
                    });
                    if saw_absent && !observation.is_absent() {
                        panic!(
                            "atomic remove reader {reader_id} observed data after absence in cycle {cycles}: {observation:?}"
                        );
                    }
                    saw_absent |= observation.has_any_absent();
                    observed_once_ref[reader_id].store(true, Ordering::Release);
                    cycles += 1;
                    thread::yield_now();
                }
                let final_observation =
                    check_cycle(&store, rel, shape).unwrap_or_else(|error| {
                        panic!("atomic remove reader {reader_id} final observation: {error}")
                    });
                assert!(
                    final_observation.is_absent(),
                    "atomic remove reader {reader_id} observed non-absent state after remove: {final_observation:?}"
                );
                assert!(
                    cycles > 0,
                    "atomic remove reader {reader_id} completed zero concurrent checks"
                );
            }));
        }

        barrier.wait();
        let deadline = Instant::now() + Duration::from_secs(15);
        while !observed_once
            .iter()
            .all(|flag| flag.load(Ordering::Acquire))
        {
            assert!(
                !reader_stopped.load(Ordering::Acquire),
                "atomic remove reader stopped before remove"
            );
            assert!(
                Instant::now() < deadline,
                "timed out waiting for atomic remove readers"
            );
            thread::yield_now();
        }
        writer_store.remove_file(rel).expect("atomic remove");
        writer_done.store(true, Ordering::Release);
        for handle in handles {
            handle.join().expect("atomic remove reader thread panicked");
        }
    });

    drop(writer_store);
    let store = open(dir.path());
    let final_observation =
        check_cycle(&store, rel, shape).expect("final atomic remove observation");
    assert!(
        final_observation.is_absent(),
        "file must be absent after atomic remove: {final_observation:?}"
    );
    assert!(
        store
            .all_files()
            .expect("all_files after atomic remove")
            .is_empty()
    );
    assert!(
        store
            .search_words(&["sharedword".to_string()], &Scope::default(), 10)
            .expect("unscoped search after atomic remove")
            .is_empty()
    );
}

fn require_present(observation: CycleObservation, context: &str) -> Result<(), String> {
    for (label, generation) in [
        ("file", observation.file),
        ("outline", observation.outline),
        ("words", observation.words),
        ("name", observation.name),
    ] {
        if generation.is_none() {
            return Err(format!(
                "{context}: {label} observed absent state during atomic replace"
            ));
        }
    }
    Ok(())
}

fn require_non_decreasing(
    previous: CycleObservation,
    current: CycleObservation,
    context: &str,
) -> Result<(), String> {
    for (label, previous, current) in [
        ("file", previous.file, current.file),
        ("outline", previous.outline, current.outline),
        ("words", previous.words, current.words),
        ("name", previous.name, current.name),
    ] {
        if let (Some(previous), Some(current)) = (previous, current)
            && current < previous
        {
            return Err(format!(
                "{context}: {label} generation went backwards from {previous} to {current}"
            ));
        }
    }
    Ok(())
}

/// Asserts that deleting the index and rebuilding from the same inputs
/// reproduces identical outputs.
pub fn assert_delete_and_rebuild_equivalence<S, F>(open: F)
where
    S: IndexStore,
    F: Fn(&Path) -> S,
{
    let items = delete_fixture();
    let dir = ContractDir::new("delete-rebuild");
    let store = open(dir.path());
    for (file, pieces) in &items {
        store
            .replace_file(file, pieces)
            .expect("seed rebuild fixture");
    }
    let before = capture_delete_state(&store);
    assert_eq!(
        before.all_files.len(),
        items.len(),
        "all_files must list every indexed file"
    );
    let listed_rels: Vec<&str> = before
        .all_files
        .iter()
        .map(|record| record.rel_path.as_str())
        .collect();
    assert_eq!(
        listed_rels,
        vec!["nested/helpers.rs", "src/policy.rs", "src/util.rs"],
        "all_files must be sorted by relative path"
    );
    for (file, pieces) in &items {
        let lookup = before
            .file_lookups
            .iter()
            .find(|(rel, _)| rel == &file.rel_path)
            .and_then(|(_, record)| record.as_ref());
        assert_eq!(
            lookup,
            Some(file),
            "file lookup mismatch for {}",
            file.rel_path
        );
        let outline = &before
            .outlines
            .iter()
            .find(|(rel, _)| rel == &file.rel_path)
            .expect("outline captured")
            .1;
        let expected_infos: Vec<PieceInfo> =
            pieces.iter().map(|piece| piece.info.clone()).collect();
        assert_eq!(
            outline, &expected_infos,
            "outline mismatch for {}",
            file.rel_path
        );
    }
    assert_eq!(
        before.file_lookups.last().expect("missing lookup").0,
        "missing.rs"
    );
    assert_eq!(before.file_lookups.last().expect("missing lookup").1, None);
    assert!(
        before
            .outlines
            .last()
            .expect("missing outline")
            .1
            .is_empty()
    );

    assert_eq!(before.name_results[0].tier, MatchTier::ExactFull);
    assert_eq!(before.name_results[0].total_matches, 1);
    assert_eq!(before.name_results[1].tier, MatchTier::ExactShort);
    assert_eq!(before.name_results[1].total_matches, 1);
    assert_eq!(before.name_results[2].tier, MatchTier::PartialName);
    assert_eq!(before.name_results[2].total_matches, 2);
    assert!(is_empty_name_result(&before.name_results[3]));
    assert_eq!(
        before.word_results[0].len(),
        4,
        "shared word search should find all four matching pieces"
    );
    assert_eq!(before.word_results[1].len(), 3);
    assert!(
        before.word_results[1]
            .iter()
            .all(|piece| piece.info.rel_path.starts_with("src/")),
        "scope path_prefix must filter word search hits"
    );
    assert_eq!(before.word_results[2].len(), 1);
    assert!(before.word_results[3].is_empty());
    assert!(before.word_results[4].is_empty());

    drop(store);
    let entries_before_delete = fs::read_dir(dir.path())
        .expect("read index directory")
        .count();
    assert!(
        entries_before_delete > 0,
        "index directory must contain data before deletion"
    );
    dir.reset();
    assert_eq!(
        fs::read_dir(dir.path())
            .expect("read reset directory")
            .count(),
        0,
        "deleted index directory must be empty"
    );

    let rebuilt = open(dir.path());
    for (file, pieces) in &items {
        rebuilt.replace_file(file, pieces).expect("rebuild fixture");
    }
    let after = capture_delete_state(&rebuilt);
    assert_eq!(
        before, after,
        "delete-and-rebuild outputs must be identical"
    );
}

/// Asserts that separate OS processes can read and write the same index
/// concurrently without errors or mixed reads.
pub fn assert_concurrent_read_write_consistency<S, F, C>(open: F, child_command: C)
where
    S: IndexStore,
    F: Fn(&Path) -> S,
    C: Fn(&Path) -> Command,
{
    let dir = ContractDir::new("concurrent-processes");
    let seed_store = open(dir.path());
    for rel in CONCURRENT_RELS {
        seed_store
            .replace_file(
                &fixture_file(rel, 0),
                &fixture_pieces(rel, 0, CONCURRENT_SHAPE),
            )
            .expect("seed concurrent fixture");
    }
    drop(seed_store);

    let mut children = Vec::new();
    for writer_id in 0..CONCURRENT_WRITER_COUNT {
        let command = configure_worker_command(
            child_command(dir.path()),
            ROLE_CONCURRENT_WRITER,
            dir.path(),
            dir.control_path(),
            Some((WRITER_ID_ENV, writer_id)),
        );
        children.push(ManagedChild::spawn(
            format!("writer-{writer_id}"),
            command,
            dir.control_path(),
        ));
    }
    for reader_id in 0..CONCURRENT_READER_COUNT {
        let command = configure_worker_command(
            child_command(dir.path()),
            ROLE_CONCURRENT_READER,
            dir.path(),
            dir.control_path(),
            Some((READER_ID_ENV, reader_id)),
        );
        children.push(ManagedChild::spawn(
            format!("reader-{reader_id}"),
            command,
            dir.control_path(),
        ));
    }
    wait_for_all(
        &mut children,
        Duration::from_secs(60),
        "concurrent read/write contract",
    );

    for reader_id in 0..CONCURRENT_READER_COUNT {
        let result_path = dir
            .control_path()
            .join(format!(".contract-reader-{reader_id}.result"));
        let text = fs::read_to_string(&result_path).unwrap_or_else(|error| {
            panic!(
                "read reader {reader_id} result {}: {error}",
                result_path.display()
            )
        });
        let cycles = text
            .lines()
            .find_map(|line| line.strip_prefix("cycles="))
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or_else(|| panic!("invalid reader {reader_id} result: {text:?}"));
        let writers_done = text
            .lines()
            .find_map(|line| line.strip_prefix("writers_done="))
            .map(|value| value == "true")
            .unwrap_or(false);
        assert!(
            writers_done,
            "reader {reader_id} exited before observing both writer completion markers"
        );
        assert!(
            cycles > 0,
            "reader {reader_id} completed zero concurrent read cycles"
        );
    }
    for writer_id in 0..CONCURRENT_WRITER_COUNT {
        let done_path = dir
            .control_path()
            .join(format!(".contract-writer-{writer_id}.done"));
        assert!(
            done_path.exists(),
            "writer {writer_id} did not publish its completion marker"
        );
    }

    let store = open(dir.path());
    for rel in CONCURRENT_RELS {
        let generation = validate_store_at_rest(&store, rel, CONCURRENT_SHAPE)
            .unwrap_or_else(|error| panic!("final concurrent state for {rel}: {error}"));
        let allowed = concurrent_allowed_generations(rel);
        assert!(
            allowed.contains(&generation),
            "final generation {generation} for {rel} is not an allowed complete generation"
        );
        if rel == "src/conc_a.rs" {
            assert_eq!(generation, concurrent_generation(0, CONCURRENT_ITERATIONS));
        }
        if rel == "src/conc_b.rs" {
            assert_eq!(generation, concurrent_generation(1, CONCURRENT_ITERATIONS));
        }
        if rel == "src/conc_shared.rs" {
            let last_zero = concurrent_generation(0, CONCURRENT_ITERATIONS);
            let last_one = concurrent_generation(1, CONCURRENT_ITERATIONS);
            assert!(
                generation == last_zero || generation == last_one,
                "shared final generation {generation} should be {last_zero} or {last_one}"
            );
        }
    }

    let after_rel = "src/conc_after.rs";
    let after_generation = 77;
    store
        .replace_file(
            &fixture_file(after_rel, after_generation),
            &fixture_pieces(after_rel, after_generation, CONCURRENT_SHAPE),
        )
        .expect("write after concurrent processes");
    assert_eq!(
        validate_store_at_rest(&store, after_rel, CONCURRENT_SHAPE)
            .expect("validate write after concurrent processes"),
        after_generation
    );
}

/// Asserts that killing a writer child process mid-save leaves the index
/// readable, consistent, and writable.
pub fn assert_killed_writer_crash_safety<S, F, C>(open: F, child_command: C)
where
    S: IndexStore,
    F: Fn(&Path) -> S,
    C: Fn(&Path) -> Command,
{
    let dir = ContractDir::new("killed-writer");
    let seed_store = open(dir.path());
    for rel in KILLED_RELS {
        seed_store
            .replace_file(&fixture_file(rel, 0), &fixture_pieces(rel, 0, KILLED_SHAPE))
            .expect("seed killed writer fixture");
    }
    drop(seed_store);

    let command = configure_worker_command(
        child_command(dir.path()),
        ROLE_KILLED_WRITER,
        dir.path(),
        dir.control_path(),
        None,
    );
    let mut writer = ManagedChild::spawn("killed-writer".to_string(), command, dir.control_path());
    let progress_path = dir.control_path().join(KILLED_PROGRESS_FILE);
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut committed_one = false;
    loop {
        if let Some(status) = writer.try_wait_status() {
            panic!(
                "killed writer exited before being killed: {status}\n{}",
                writer.logs()
            );
        }
        if let Ok(text) = fs::read_to_string(&progress_path) {
            if let Some(generation) = parse_progress_generation(&text, "commit") {
                committed_one |= generation >= 1;
            }
            if committed_one && parse_progress_generation(&text, "start").is_some() {
                break;
            }
        }
        if Instant::now() >= deadline {
            let logs = writer.logs();
            writer.terminate();
            panic!("timed out waiting for killed writer to begin a second save\n{logs}");
        }
        thread::yield_now();
    }

    let status = writer.kill_and_wait();
    assert!(
        !status.success(),
        "killed writer unexpectedly exited successfully with {status}\n{}",
        writer.logs()
    );

    let store = open(dir.path());
    let all_files = store.all_files().expect("all_files after killed writer");
    assert_eq!(
        all_files.len(),
        KILLED_RELS.len(),
        "all seeded files must survive a killed writer"
    );
    for (rel, record) in KILLED_RELS.iter().zip(all_files.iter()) {
        assert_eq!(
            record.rel_path, *rel,
            "all_files must list surviving files in path order"
        );
    }

    for rel in KILLED_RELS {
        let generation = validate_store_at_rest(&store, rel, KILLED_SHAPE)
            .unwrap_or_else(|error| panic!("post-kill state for {rel}: {error}"));
        assert!(
            generation >= 1,
            "killed writer survived only at seed generation for {rel}; kill happened too early"
        );
        let listed = all_files
            .iter()
            .find(|record| record.rel_path == rel)
            .expect("surviving file listed by all_files");
        assert_eq!(
            classify_file_record(rel, Some(listed.clone())).expect("classify all_files record"),
            Some(generation),
            "all_files record disagrees with file() for {rel}"
        );
        for read in 0..3 {
            let repeated =
                validate_store_at_rest(&store, rel, KILLED_SHAPE).unwrap_or_else(|error| {
                    panic!("post-kill repeated read {read} for {rel}: {error}")
                });
            assert_eq!(
                repeated, generation,
                "post-kill reads for {rel} changed without a writer"
            );
        }
    }

    let after_rel = "src/killed_after.rs";
    let after_generation = 900_000u64;
    store
        .replace_file(
            &fixture_file(after_rel, after_generation),
            &fixture_pieces(after_rel, after_generation, KILLED_SHAPE),
        )
        .expect("write new file after killed writer");
    assert_eq!(
        validate_store_at_rest(&store, after_rel, KILLED_SHAPE)
            .expect("validate new file after killed writer"),
        after_generation
    );

    let replaced_rel = KILLED_RELS[0];
    let replaced_generation = 900_001u64;
    store
        .replace_file(
            &fixture_file(replaced_rel, replaced_generation),
            &fixture_pieces(replaced_rel, replaced_generation, KILLED_SHAPE),
        )
        .expect("replace surviving file after killed writer");
    assert_eq!(
        validate_store_at_rest(&store, replaced_rel, KILLED_SHAPE)
            .expect("validate replaced survivor after killed writer"),
        replaced_generation
    );
}

/// Runs the child-process worker role requested through the contract test
/// environment. Returns immediately when not launched as a contract worker.
pub fn run_child_worker<S, F>(open: F)
where
    S: IndexStore,
    F: Fn(&Path) -> S,
{
    let Ok(role) = env::var(WORKER_ENV) else {
        return;
    };
    let dir = env::var_os(DIR_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("{DIR_ENV} is missing for contract worker"));
    let control = env::var_os(CONTROL_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("{CONTROL_ENV} is missing for contract worker"));
    let store = open(&dir);
    match role.as_str() {
        ROLE_CONCURRENT_WRITER => {
            let writer_id = parse_env_id(WRITER_ID_ENV);
            assert!(
                writer_id < CONCURRENT_WRITER_COUNT,
                "writer id {writer_id} out of range"
            );
            run_concurrent_writer(&store, &control, writer_id);
        }
        ROLE_CONCURRENT_READER => {
            let reader_id = parse_env_id(READER_ID_ENV);
            assert!(
                reader_id < CONCURRENT_READER_COUNT,
                "reader id {reader_id} out of range"
            );
            run_concurrent_reader(&store, &control, reader_id);
        }
        ROLE_KILLED_WRITER => run_killed_writer(&store, &control),
        other => panic!("unknown contract worker role {other:?}"),
    }
}

fn parse_env_id(key: &str) -> usize {
    let value = env::var(key).unwrap_or_else(|_| panic!("missing env var {key}"));
    value
        .parse::<usize>()
        .unwrap_or_else(|_| panic!("invalid {key}={value:?}"))
}

fn run_concurrent_writer<S: IndexStore>(store: &S, control: &Path, writer_id: usize) {
    let deadline = Instant::now() + Duration::from_secs(30);
    for reader_id in 0..CONCURRENT_READER_COUNT {
        let active_path = control.join(format!(".contract-reader-{reader_id}.active"));
        while !active_path.exists() {
            assert!(
                Instant::now() < deadline,
                "writer {writer_id} timed out waiting for reader {reader_id}"
            );
            thread::sleep(Duration::from_millis(2));
        }
    }

    for iteration in 1..=CONCURRENT_ITERATIONS {
        let generation = concurrent_generation(writer_id, iteration);
        for rel in CONCURRENT_RELS {
            if concurrent_owns(writer_id, rel) {
                store
                    .replace_file(
                        &fixture_file(rel, generation),
                        &fixture_pieces(rel, generation, CONCURRENT_SHAPE),
                    )
                    .unwrap_or_else(|error| {
                        panic!(
                            "concurrent writer {writer_id} iteration {iteration} replace {rel}: {error}"
                        )
                    });
            }
        }
        thread::yield_now();
    }
    fs::write(
        control.join(format!(".contract-writer-{writer_id}.done")),
        b"done",
    )
    .expect("write writer done marker");
}

fn run_concurrent_reader<S: IndexStore>(store: &S, control: &Path, reader_id: usize) {
    fs::write(
        control.join(format!(".contract-reader-{reader_id}.ready")),
        b"ready",
    )
    .expect("write reader ready marker");
    let done_paths: Vec<PathBuf> = (0..CONCURRENT_WRITER_COUNT)
        .map(|writer_id| control.join(format!(".contract-writer-{writer_id}.done")))
        .collect();
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut cycles = 0usize;
    let mut active_marker_written = false;
    let writers_done_at_exit = loop {
        let writers_done = done_paths.iter().all(|path| path.exists());
        if writers_done && cycles >= 3 {
            break writers_done;
        }
        for rel in CONCURRENT_RELS {
            let allowed = concurrent_allowed_generations(rel);
            let observation = check_cycle(store, rel, CONCURRENT_SHAPE)
                .unwrap_or_else(|error| panic!("reader {reader_id} cycle {cycles} {rel}: {error}"));
            require_generation_allowed(
                observation,
                &allowed,
                &format!("reader {reader_id} cycle {cycles} {rel}"),
            )
            .unwrap_or_else(|error| panic!("{error}"));
        }
        check_concurrent_all_files(store)
            .unwrap_or_else(|error| panic!("reader {reader_id} cycle {cycles}: {error}"));
        cycles += 1;
        if !active_marker_written {
            fs::write(
                control.join(format!(".contract-reader-{reader_id}.active")),
                b"active",
            )
            .expect("write reader active marker");
            active_marker_written = true;
        }
        assert!(
            Instant::now() < deadline,
            "reader {reader_id} timed out waiting for writers after {cycles} cycles"
        );
        thread::yield_now();
    };
    fs::write(
        control.join(format!(".contract-reader-{reader_id}.result")),
        format!("cycles={cycles}\nwriters_done={writers_done_at_exit}\n"),
    )
    .expect("write reader result marker");
}

fn run_killed_writer<S: IndexStore>(store: &S, control: &Path) {
    let progress_path = control.join(KILLED_PROGRESS_FILE);
    for generation in 1..=KILLED_LOOP_LIMIT {
        fs::write(&progress_path, format!("start {generation}\n"))
            .expect("write killed writer progress marker");
        for rel in KILLED_RELS {
            store
                .replace_file(
                    &fixture_file(rel, generation),
                    &fixture_pieces(rel, generation, KILLED_SHAPE),
                )
                .unwrap_or_else(|error| {
                    panic!("killed writer replace {rel} generation {generation}: {error}")
                });
        }
        fs::write(&progress_path, format!("commit {generation}\n"))
            .expect("write killed writer commit marker");
    }
}

fn parse_progress_generation(text: &str, prefix: &str) -> Option<u64> {
    let line = text.lines().next()?.trim();
    let value = line.strip_prefix(prefix)?.trim();
    value.parse().ok()
}

struct DoneOnDrop<'a>(&'a AtomicBool);

impl Drop for DoneOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

struct FlagOnDrop<'a>(&'a AtomicBool);

impl Drop for FlagOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

struct ManagedChild {
    label: String,
    child: Child,
    stdout_path: PathBuf,
    stderr_path: PathBuf,
    done: bool,
}

impl ManagedChild {
    fn spawn(label: String, mut command: Command, dir: &Path) -> Self {
        let stdout_path = dir.join(format!(".contract-{label}.stdout.log"));
        let stderr_path = dir.join(format!(".contract-{label}.stderr.log"));
        let stdout = File::create(&stdout_path)
            .unwrap_or_else(|error| panic!("create {}: {error}", stdout_path.display()));
        let stderr = File::create(&stderr_path)
            .unwrap_or_else(|error| panic!("create {}: {error}", stderr_path.display()));
        command
            .stdin(Stdio::null())
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr));
        let child = command
            .spawn()
            .unwrap_or_else(|error| panic!("spawn {label}: {error}"));
        Self {
            label,
            child,
            stdout_path,
            stderr_path,
            done: false,
        }
    }

    fn logs(&self) -> String {
        format!(
            "stdout:\n{}\nstderr:\n{}",
            fs::read_to_string(&self.stdout_path).unwrap_or_default(),
            fs::read_to_string(&self.stderr_path).unwrap_or_default()
        )
    }

    fn try_wait_status(&mut self) -> Option<ExitStatus> {
        let status = self.child.try_wait().expect("poll child process");
        if status.is_some() {
            self.done = true;
        }
        status
    }

    fn kill_and_wait(&mut self) -> ExitStatus {
        self.child
            .kill()
            .unwrap_or_else(|error| panic!("kill {}: {error}", self.label));
        let status = self.child.wait().expect("wait for killed child");
        self.done = true;
        status
    }

    fn terminate(&mut self) {
        if !self.done {
            let _ = self.child.kill();
            let _ = self.child.wait();
            self.done = true;
        }
    }
}

impl Drop for ManagedChild {
    fn drop(&mut self) {
        self.terminate();
    }
}

fn wait_for_all(children: &mut [ManagedChild], timeout: Duration, context: &str) {
    let deadline = Instant::now() + timeout;
    loop {
        let mut pending = false;
        let mut failures = Vec::new();
        for child in children.iter_mut() {
            if child.done {
                continue;
            }
            match child.try_wait_status() {
                Some(status) if status.success() => {}
                Some(status) => failures.push(format!(
                    "{} exited with {status}\n{}",
                    child.label,
                    child.logs()
                )),
                None => pending = true,
            }
        }
        if !failures.is_empty() {
            for child in children.iter_mut() {
                child.terminate();
            }
            panic!("{context}: child process failed:\n{}", failures.join("\n"));
        }
        if !pending {
            return;
        }
        if Instant::now() >= deadline {
            let details: Vec<String> = children
                .iter()
                .filter(|child| !child.done)
                .map(|child| format!("{} still running\n{}", child.label, child.logs()))
                .collect();
            for child in children.iter_mut() {
                child.terminate();
            }
            panic!(
                "{context}: timed out after {timeout:?}\n{}",
                details.join("\n")
            );
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn configure_worker_command(
    mut command: Command,
    role: &str,
    dir: &Path,
    control: &Path,
    id_env: Option<(&str, usize)>,
) -> Command {
    command
        .env_remove(WRITER_ID_ENV)
        .env_remove(READER_ID_ENV)
        .env(WORKER_ENV, role)
        .env(DIR_ENV, dir)
        .env(CONTROL_ENV, control);
    if let Some((key, value)) = id_env {
        command.env(key, value.to_string());
    }
    command
}

fn concurrent_generation(writer_id: usize, iteration: u64) -> u64 {
    1 + (writer_id as u64) * 1000 + iteration
}

fn concurrent_owns(writer_id: usize, rel: &str) -> bool {
    if rel == "src/conc_shared.rs" {
        return true;
    }
    match writer_id {
        0 => rel == "src/conc_a.rs",
        1 => rel == "src/conc_b.rs",
        _ => false,
    }
}

fn concurrent_allowed_generations(rel: &str) -> Vec<u64> {
    let mut generations = vec![0];
    for writer_id in 0..CONCURRENT_WRITER_COUNT {
        if concurrent_owns(writer_id, rel) {
            for iteration in 1..=CONCURRENT_ITERATIONS {
                generations.push(concurrent_generation(writer_id, iteration));
            }
        }
    }
    generations.sort_unstable();
    generations
}

fn check_concurrent_all_files<S: IndexStore>(store: &S) -> Result<(), String> {
    let files = store
        .all_files()
        .map_err(|error| format!("all_files failed: {error}"))?;
    if files.len() != CONCURRENT_RELS.len() {
        return Err(format!(
            "all_files returned {} files, expected {}",
            files.len(),
            CONCURRENT_RELS.len()
        ));
    }
    for (record, expected_rel) in files.into_iter().zip(CONCURRENT_RELS) {
        if record.rel_path != expected_rel {
            return Err(format!(
                "all_files returned {} where {expected_rel} was expected",
                record.rel_path
            ));
        }
        let generation = classify_file_record(expected_rel, Some(record))?
            .ok_or_else(|| format!("all_files omitted a record for {expected_rel}"))?;
        let allowed = concurrent_allowed_generations(expected_rel);
        if !allowed.contains(&generation) {
            return Err(format!(
                "all_files record for {expected_rel} has disallowed generation {generation}"
            ));
        }
    }
    Ok(())
}

fn require_generation_allowed(
    observation: CycleObservation,
    allowed: &[u64],
    context: &str,
) -> Result<(), String> {
    for (label, generation) in [
        ("file", observation.file),
        ("outline", observation.outline),
        ("words", observation.words),
        ("name", observation.name),
    ] {
        match generation {
            Some(value) if allowed.contains(&value) => {}
            Some(value) => {
                return Err(format!(
                    "{context}: {label} observed disallowed generation {value}"
                ));
            }
            None => {
                return Err(format!(
                    "{context}: {label} observed missing data while process was running"
                ));
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CycleObservation {
    file: Option<u64>,
    outline: Option<u64>,
    words: Option<u64>,
    name: Option<u64>,
}

impl CycleObservation {
    fn is_absent(self) -> bool {
        self.file.is_none() && self.outline.is_none() && self.words.is_none() && self.name.is_none()
    }

    fn has_any_absent(self) -> bool {
        self.file.is_none() || self.outline.is_none() || self.words.is_none() || self.name.is_none()
    }

    fn at_rest_generation(self) -> Option<u64> {
        match (self.file, self.outline, self.words, self.name) {
            (Some(file), Some(outline), Some(words), Some(name))
                if file == outline && outline == words && words == name =>
            {
                Some(file)
            }
            _ => None,
        }
    }
}

fn check_cycle<S: IndexStore>(
    store: &S,
    rel: &str,
    shape: FixtureShape,
) -> Result<CycleObservation, String> {
    let file = classify_file_record(
        rel,
        store
            .file(rel)
            .map_err(|error| format!("file({rel}) failed: {error}"))?,
    )?;
    let outline = store
        .outline(rel)
        .map_err(|error| format!("outline({rel}) failed: {error}"))?;
    let outline = classify_outline(rel, &outline, shape)?;
    let scope = scope_for(rel);
    let pieces = store
        .search_words(&["sharedword".to_string()], &scope, shape.piece_count)
        .map_err(|error| format!("search_words({rel}) failed: {error}"))?;
    let words = classify_pieces(rel, &pieces, shape)?;
    let name = store
        .find_name("gen", &scope, shape.piece_count, shape.piece_count)
        .map_err(|error| format!("find_name({rel}) failed: {error}"))?;
    let name = classify_name_result(rel, &name, shape)?;
    Ok(CycleObservation {
        file,
        outline,
        words,
        name,
    })
}

fn validate_store_at_rest<S: IndexStore>(
    store: &S,
    rel: &str,
    shape: FixtureShape,
) -> Result<u64, String> {
    let observation = check_cycle(store, rel, shape)?;
    observation.at_rest_generation().ok_or_else(|| {
        format!("store is not at a stable complete generation for {rel}: {observation:?}")
    })
}

fn scope_for(rel: &str) -> Scope {
    Scope {
        path_prefix: Some(rel.to_string()),
        language: None,
        kind: None,
    }
}

fn fixture_file(rel: &str, generation: u64) -> FileRecord {
    FileRecord {
        rel_path: rel.to_string(),
        sha256: format!("sha256-{generation}"),
        size: 1024 + generation,
        mtime_ns: 1_700_000_000_000_000_000i64 + generation as i64,
        language: Some("Rust".to_string()),
        generated: false,
        indexed_at: generation as i64,
    }
}

fn fixture_pieces(rel: &str, generation: u64, shape: FixtureShape) -> Vec<PieceInput> {
    (0..shape.piece_count)
        .map(|index| {
            let symbol = format!("mod::gen_{generation}_piece_{index}");
            let start_line = 1 + (index as u32) * 4;
            let end_line = start_line + 2;
            let mut code = format!("fn gen_{generation}_piece_{index}() {{\n    sharedword();\n");
            if shape.padding_bytes > 0 {
                let pattern = format!("// {generation}:{index}:");
                let mut remaining = shape.padding_bytes;
                while remaining > 0 {
                    let chunk = pattern.len().min(remaining);
                    code.push_str(&pattern[..chunk]);
                    remaining -= chunk;
                }
                code.push('\n');
            }
            code.push_str("}\n");
            let tokenized = format!("mod gen_{generation}_piece_{index} fn sharedword");
            make_piece_input(rel, Some(&symbol), start_line, end_line, code, tokenized)
        })
        .collect()
}

fn fixture_infos(rel: &str, generation: u64, shape: FixtureShape) -> Vec<PieceInfo> {
    fixture_pieces(rel, generation, shape)
        .into_iter()
        .map(|piece| piece.info)
        .collect()
}

fn fixture_expected_pieces(rel: &str, generation: u64, shape: FixtureShape) -> Vec<Piece> {
    fixture_pieces(rel, generation, shape)
        .into_iter()
        .map(|piece| Piece {
            info: piece.info,
            code: piece.code,
        })
        .collect()
}

fn make_piece_input(
    rel: &str,
    symbol_name: Option<&str>,
    start_line: u32,
    end_line: u32,
    code: String,
    tokenized_code: String,
) -> PieceInput {
    let symbol_tail = symbol_name
        .and_then(|name| name.rsplit("::").next())
        .map(str::to_string);
    let token_count = (code.len() as f64 / 3.5).ceil() as u32;
    PieceInput {
        info: PieceInfo {
            rel_path: rel.to_string(),
            symbol_name: symbol_name.map(str::to_string),
            symbol_tail,
            trait_name: None,
            chunk_kind: "function".to_string(),
            start_line,
            end_line,
            def_line: Some(start_line),
            part: None,
            part_count: None,
            token_count,
        },
        code,
        tokenized_code,
    }
}

fn generation_from_symbol(info: &PieceInfo) -> Result<u64, String> {
    let symbol = info.symbol_name.as_deref().ok_or_else(|| {
        format!(
            "piece at {}:{} has no symbol name",
            info.rel_path, info.start_line
        )
    })?;
    let rest = symbol
        .strip_prefix("mod::gen_")
        .ok_or_else(|| format!("unexpected symbol name {symbol:?}"))?;
    let (digits, tail) = rest
        .split_once("_piece_")
        .ok_or_else(|| format!("unexpected symbol name {symbol:?}"))?;
    if tail.is_empty() || !tail.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("unexpected symbol name {symbol:?}"));
    }
    digits
        .parse::<u64>()
        .map_err(|_| format!("invalid generation in symbol name {symbol:?}"))
}

fn classify_file_record(rel: &str, record: Option<FileRecord>) -> Result<Option<u64>, String> {
    let Some(record) = record else {
        return Ok(None);
    };
    let generation = record
        .sha256
        .strip_prefix("sha256-")
        .and_then(|value| value.parse::<u64>().ok())
        .ok_or_else(|| {
            format!(
                "file record for {rel} has unexpected sha256 {:?}",
                record.sha256
            )
        })?;
    let expected = fixture_file(rel, generation);
    if record != expected {
        return Err(format!(
            "file record for {rel} does not match complete generation {generation}: got {record:?}"
        ));
    }
    Ok(Some(generation))
}

fn summarize_infos(infos: &[PieceInfo]) -> String {
    let sample: Vec<String> = infos
        .iter()
        .take(4)
        .map(|info| {
            format!(
                "{:?}@{}..{}",
                info.symbol_name, info.start_line, info.end_line
            )
        })
        .collect();
    format!("len={} sample={sample:?}", infos.len())
}

fn classify_outline(
    rel: &str,
    outline: &[PieceInfo],
    shape: FixtureShape,
) -> Result<Option<u64>, String> {
    let Some(first) = outline.first() else {
        return Ok(None);
    };
    let generation = generation_from_symbol(first)?;
    let expected = fixture_infos(rel, generation, shape);
    if outline != expected.as_slice() {
        return Err(format!(
            "outline for {rel} does not match complete generation {generation}: expected {}, got {}",
            summarize_infos(&expected),
            summarize_infos(outline)
        ));
    }
    Ok(Some(generation))
}

fn summarize_pieces(pieces: &[Piece]) -> String {
    let sample: Vec<String> = pieces
        .iter()
        .take(4)
        .map(|piece| {
            format!(
                "{:?}@{} code_len={}",
                piece.info.symbol_name,
                piece.info.start_line,
                piece.code.len()
            )
        })
        .collect();
    format!("len={} sample={sample:?}", pieces.len())
}

fn classify_pieces(
    rel: &str,
    pieces: &[Piece],
    shape: FixtureShape,
) -> Result<Option<u64>, String> {
    let Some(first) = pieces.first() else {
        return Ok(None);
    };
    let generation = generation_from_symbol(&first.info)?;
    let expected = fixture_expected_pieces(rel, generation, shape);
    if pieces != expected.as_slice() {
        return Err(format!(
            "word search for {rel} does not match complete generation {generation}: expected {}, got {}",
            summarize_pieces(&expected),
            summarize_pieces(pieces)
        ));
    }
    Ok(Some(generation))
}

fn is_empty_name_result(result: &NameSearchResult) -> bool {
    result.total_matches == 0
        && result.top_pieces.is_empty()
        && result.overflow.is_empty()
        && result.other_names.is_empty()
        && result.other_names_more == 0
}

fn classify_name_result(
    rel: &str,
    result: &NameSearchResult,
    shape: FixtureShape,
) -> Result<Option<u64>, String> {
    if is_empty_name_result(result) {
        return Ok(None);
    }
    if result.tier != MatchTier::PartialName {
        return Err(format!(
            "name result for {rel} has unexpected tier {:?}",
            result.tier
        ));
    }
    let Some(first) = result.top_pieces.first() else {
        return Err(format!(
            "name result for {rel} has no top pieces despite reporting matches"
        ));
    };
    let generation = generation_from_symbol(&first.info)?;
    let expected = NameSearchResult {
        tier: MatchTier::PartialName,
        total_matches: shape.piece_count as u64,
        top_pieces: fixture_expected_pieces(rel, generation, shape),
        overflow: Vec::new(),
        other_names: Vec::new(),
        other_names_more: 0,
    };
    if result != &expected {
        return Err(format!(
            "name result for {rel} does not match complete generation {generation}: expected total={} top={} overflow={} other_names={} other_names_more={}, got total={} top={} overflow={} other_names={} other_names_more={}",
            expected.total_matches,
            expected.top_pieces.len(),
            expected.overflow.len(),
            expected.other_names.len(),
            expected.other_names_more,
            result.total_matches,
            result.top_pieces.len(),
            result.overflow.len(),
            result.other_names.len(),
            result.other_names_more
        ));
    }
    Ok(Some(generation))
}

fn assert_basic_lifecycle<S, F>(open: &F)
where
    S: IndexStore,
    F: Fn(&Path) -> S,
{
    let dir = ContractDir::new("basic-lifecycle");
    let z_rel = "src/z.rs";
    let a_rel = "src/a.rs";
    let z_file = fixture_file(z_rel, 0);
    let a_file = fixture_file(a_rel, 0);
    {
        let store = open(dir.path());
        store
            .replace_file(&z_file, &fixture_pieces(z_rel, 0, ATOMIC_SHAPE))
            .expect("seed z");
        store
            .replace_file(&a_file, &fixture_pieces(a_rel, 0, ATOMIC_SHAPE))
            .expect("seed a");
        assert_eq!(store.file("missing.rs").expect("read missing file"), None);
        assert!(
            store
                .outline("missing.rs")
                .expect("read missing outline")
                .is_empty()
        );
        assert_eq!(
            store.all_files().expect("list files"),
            vec![a_file.clone(), z_file.clone()],
            "all_files must be sorted by relative path"
        );
        assert_eq!(store.file(a_rel).expect("read a"), Some(a_file.clone()));
        assert_eq!(
            store.outline(a_rel).expect("read a outline"),
            fixture_infos(a_rel, 0, ATOMIC_SHAPE)
        );

        let updated = fixture_file(a_rel, 1);
        store
            .replace_file(&updated, &fixture_pieces(a_rel, 1, ATOMIC_SHAPE))
            .expect("replace a");
        assert_eq!(
            store.file(a_rel).expect("read updated a"),
            Some(updated.clone())
        );
        assert_eq!(
            store.outline(a_rel).expect("read updated outline"),
            fixture_infos(a_rel, 1, ATOMIC_SHAPE)
        );

        let empty_file = fixture_file(a_rel, 2);
        store
            .replace_file(&empty_file, &[])
            .expect("replace a with no pieces");
        assert_eq!(
            store.file(a_rel).expect("read empty-pieces file"),
            Some(empty_file)
        );
        assert!(
            store
                .outline(a_rel)
                .expect("read empty-pieces outline")
                .is_empty()
        );

        store
            .replace_file(&updated, &fixture_pieces(a_rel, 1, ATOMIC_SHAPE))
            .expect("restore a");
        store.remove_file(a_rel).expect("remove a");
        assert_eq!(store.file(a_rel).expect("read removed a"), None);
        assert!(
            store
                .outline(a_rel)
                .expect("read removed outline")
                .is_empty()
        );
        assert!(
            store
                .search_words(&["sharedword".to_string()], &scope_for(a_rel), 10)
                .expect("search removed a")
                .is_empty()
        );
        assert_eq!(
            store.all_files().expect("list files after remove"),
            vec![z_file.clone()]
        );
        store
            .remove_file("missing.rs")
            .expect("removing a missing path is a no-op");
    }
    let reopened = open(dir.path());
    assert_eq!(
        reopened.file(z_rel).expect("read reopened file"),
        Some(z_file)
    );
    assert_eq!(
        reopened.outline(z_rel).expect("read reopened outline"),
        fixture_infos(z_rel, 0, ATOMIC_SHAPE)
    );
}

fn assert_edit_sequence_matches_fresh<S, F>(open: &F)
where
    S: IndexStore,
    F: Fn(&Path) -> S,
{
    let edited_dir = ContractDir::new("sequence-edited");
    let fresh_dir = ContractDir::new("sequence-fresh");
    let edited = open(edited_dir.path());
    let fresh = open(fresh_dir.path());
    let one_rel = "src/one.rs";
    let two_rel = "src/two.rs";
    let moved_two_rel = "src/moved/two.rs";
    let old_rel = "src/old.rs";

    for (rel, generation) in [(one_rel, 0), (two_rel, 0), (old_rel, 0)] {
        edited
            .replace_file(
                &fixture_file(rel, generation),
                &fixture_pieces(rel, generation, ATOMIC_SHAPE),
            )
            .expect("seed edited index");
    }
    edited
        .replace_file(
            &fixture_file(one_rel, 1),
            &fixture_pieces(one_rel, 1, ATOMIC_SHAPE),
        )
        .expect("edit one");
    edited.remove_file(two_rel).expect("remove moved source");
    edited
        .replace_file(
            &fixture_file(moved_two_rel, 1),
            &fixture_pieces(moved_two_rel, 1, ATOMIC_SHAPE),
        )
        .expect("insert moved file");
    edited.remove_file(old_rel).expect("delete old file");
    edited
        .replace_file(
            &fixture_file(one_rel, 2),
            &fixture_pieces(one_rel, 2, ATOMIC_SHAPE),
        )
        .expect("replace one finally");

    fresh
        .replace_file(
            &fixture_file(one_rel, 2),
            &fixture_pieces(one_rel, 2, ATOMIC_SHAPE),
        )
        .expect("seed fresh one");
    fresh
        .replace_file(
            &fixture_file(moved_two_rel, 1),
            &fixture_pieces(moved_two_rel, 1, ATOMIC_SHAPE),
        )
        .expect("seed fresh moved file");

    assert_eq!(
        edited.all_files().expect("edited files"),
        fresh.all_files().expect("fresh files"),
        "edited index files must match a fresh index"
    );
    for rel in [one_rel, moved_two_rel] {
        assert_eq!(
            edited.outline(rel).expect("edited outline"),
            fresh.outline(rel).expect("fresh outline"),
            "outline differs from fresh index for {rel}"
        );
    }
    for rel in [two_rel, old_rel] {
        assert_eq!(edited.file(rel).expect("removed file lookup"), None);
        assert!(edited.outline(rel).expect("removed outline").is_empty());
    }
}

fn delete_fixture() -> Vec<(FileRecord, Vec<PieceInput>)> {
    let policy_rel = "src/policy.rs";
    let util_rel = "src/util.rs";
    let helper_rel = "nested/helpers.rs";
    let policy_pieces = vec![
        make_piece_input(
            policy_rel,
            Some("PolicyEngine::evaluate"),
            1,
            8,
            "fn evaluate(&self) -> bool {\n    self.check_policy()\n}\n".to_string(),
            "PolicyEngine evaluate fn self check_policy sharedtoken".to_string(),
        ),
        make_piece_input(
            policy_rel,
            Some("PolicyEngine::allow"),
            10,
            14,
            "fn allow(&self) -> bool {\n    true\n}\n".to_string(),
            "PolicyEngine allow fn self sharedtoken".to_string(),
        ),
    ];
    let util_pieces = vec![
        make_piece_input(
            util_rel,
            Some("Parser::parse_header"),
            1,
            5,
            "fn parse_header(input: &str) -> String {\n    input.to_string()\n}\n".to_string(),
            "Parser parse_header fn input String sharedtoken".to_string(),
        ),
        make_piece_input(
            util_rel,
            None,
            7,
            9,
            "// module constants\nconst LIMIT: usize = 8;\n".to_string(),
            "module constants const LIMIT usize".to_string(),
        ),
        make_piece_input(
            util_rel,
            Some("render_output"),
            11,
            15,
            "fn render_output() -> String {\n    String::new()\n}\n".to_string(),
            "render_output fn String format".to_string(),
        ),
    ];
    let helper_pieces = vec![
        make_piece_input(
            helper_rel,
            Some("helper_parse"),
            1,
            6,
            "fn helper_parse(text: &str) -> bool {\n    !text.is_empty()\n}\n".to_string(),
            "helper_parse fn text bool sharedtoken".to_string(),
        ),
        make_piece_input(
            helper_rel,
            Some("helper_format"),
            8,
            12,
            "fn helper_format() -> String {\n    String::new()\n}\n".to_string(),
            "helper_format fn String format".to_string(),
        ),
    ];
    vec![
        (delete_file(policy_rel, "policy", 100), policy_pieces),
        (delete_file(util_rel, "util", 200), util_pieces),
        (delete_file(helper_rel, "helper", 300), helper_pieces),
    ]
}

fn delete_file(rel: &str, marker: &str, indexed_at: i64) -> FileRecord {
    FileRecord {
        rel_path: rel.to_string(),
        sha256: format!("sha256-{marker}"),
        size: marker.len() as u64,
        mtime_ns: 1_700_000_000_000_000_000 + indexed_at,
        language: Some("Rust".to_string()),
        generated: false,
        indexed_at,
    }
}

#[derive(Debug, PartialEq, Eq)]
struct DeleteState {
    all_files: Vec<FileRecord>,
    file_lookups: Vec<(String, Option<FileRecord>)>,
    outlines: Vec<(String, Vec<PieceInfo>)>,
    name_results: Vec<NameSearchResult>,
    word_results: Vec<Vec<Piece>>,
}

fn capture_delete_state<S: IndexStore>(store: &S) -> DeleteState {
    let all_files = store.all_files().expect("all_files");
    let rels = [
        "src/policy.rs",
        "src/util.rs",
        "nested/helpers.rs",
        "missing.rs",
    ];
    let file_lookups = rels
        .iter()
        .map(|rel| ((*rel).to_string(), store.file(rel).expect("file lookup")))
        .collect();
    let outlines = rels
        .iter()
        .map(|rel| {
            (
                (*rel).to_string(),
                store.outline(rel).expect("outline lookup"),
            )
        })
        .collect();
    let default = Scope::default();
    let name_results = vec![
        store
            .find_name("PolicyEngine::evaluate", &default, 5, 5)
            .expect("exact full name lookup"),
        store
            .find_name("parse_header", &default, 5, 5)
            .expect("exact short name lookup"),
        store
            .find_name("parse", &default, 5, 5)
            .expect("partial name lookup"),
        store
            .find_name(
                "policy",
                &Scope {
                    path_prefix: Some("nested/".to_string()),
                    language: None,
                    kind: None,
                },
                5,
                5,
            )
            .expect("scoped missing name lookup"),
    ];
    let src_scope = Scope {
        path_prefix: Some("src/".to_string()),
        language: None,
        kind: None,
    };
    let word_results = vec![
        store
            .search_words(&["sharedtoken".to_string()], &default, 10)
            .expect("shared word search"),
        store
            .search_words(&["sharedtoken".to_string()], &src_scope, 10)
            .expect("scoped word search"),
        store
            .search_words(
                &["module".to_string(), "constants".to_string()],
                &default,
                10,
            )
            .expect("two-term word search"),
        store
            .search_words(&["nonexistentterm".to_string()], &default, 10)
            .expect("missing word search"),
        store
            .search_words(&[], &default, 10)
            .expect("empty word search"),
    ];
    DeleteState {
        all_files,
        file_lookups,
        outlines,
        name_results,
        word_results,
    }
}
