use std::env;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use super::fixtures::{
    CONCURRENT_FILES, CONCURRENT_ITERATIONS, CONCURRENT_READER_COUNT, CONCURRENT_SHAPE,
    CONCURRENT_WRITER_COUNT, ContractDir, KILLED_RELS, KILLED_SHAPE, classify_file_record,
    concurrent_allowed_generations, concurrent_generation, concurrent_last_generations,
    fixture_file, fixture_pieces,
};
use super::observation::{
    check_concurrent_all_files, check_cycle, require_generation_allowed, validate_store_at_rest,
};
use crate::store::IndexStore;

const WORKER_ENV: &str = "VETHAL_CONTRACT_HELPER";
const DIR_ENV: &str = "VETHAL_CONTRACT_DIR";
const CONTROL_ENV: &str = "VETHAL_CONTRACT_CONTROL";
const WRITER_ID_ENV: &str = "VETHAL_CONTRACT_WRITER_ID";
const READER_ID_ENV: &str = "VETHAL_CONTRACT_READER_ID";
const KILLED_START_GEN_ENV: &str = "VETHAL_CONTRACT_START_GEN";

const ROLE_CONCURRENT_READER: &str = "concurrent-reader";
const ROLE_CONCURRENT_WRITER: &str = "concurrent-writer";
const ROLE_KILLED_WRITER: &str = "killed-writer";

const KILLED_PROGRESS_FILE: &str = ".contract-killed-progress";
const KILLED_ROUND_DELAYS_MS: [u64; 12] = [0, 4, 8, 12, 15, 18, 22, 26, 30, 35, 40, 45];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProgressMarker {
    Start(u64),
    Commit(u64),
}

pub fn assert_concurrent_read_write_consistency<S, F, C>(
    open: F,
    temp_root: &Path,
    child_command: C,
) where
    S: IndexStore,
    F: Fn(&Path) -> S,
    C: Fn() -> Command,
{
    let dir = ContractDir::new(temp_root, "concurrent-processes");
    let seed_store = open(dir.path());
    for fixture in CONCURRENT_FILES {
        seed_store
            .replace_file(
                &fixture_file(fixture.rel, 0),
                &fixture_pieces(fixture.rel, 0, CONCURRENT_SHAPE),
            )
            .expect("seed concurrent fixture");
    }
    drop(seed_store);

    let mut children = Vec::new();
    for writer_id in 0..CONCURRENT_WRITER_COUNT {
        let command = configure_worker_command(
            child_command(),
            ROLE_CONCURRENT_WRITER,
            dir.path(),
            dir.control_path(),
            &[(WRITER_ID_ENV, writer_id.to_string())],
        );
        children.push(ManagedChild::spawn(
            format!("writer-{writer_id}"),
            command,
            dir.control_path(),
        ));
    }
    for reader_id in 0..CONCURRENT_READER_COUNT {
        let command = configure_worker_command(
            child_command(),
            ROLE_CONCURRENT_READER,
            dir.path(),
            dir.control_path(),
            &[(READER_ID_ENV, reader_id.to_string())],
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

    let store = open(dir.path());
    for fixture in CONCURRENT_FILES {
        let generation = validate_store_at_rest(&store, fixture.rel, CONCURRENT_SHAPE)
            .unwrap_or_else(|error| panic!("final concurrent state for {}: {error}", fixture.rel));
        let expected = concurrent_last_generations(&fixture);
        assert!(
            expected.contains(&generation),
            "final generation {generation} for {} should be one of {expected:?}",
            fixture.rel
        );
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

pub fn assert_killed_writer_crash_safety<S, F, C>(open: F, temp_root: &Path, child_command: C)
where
    S: IndexStore,
    F: Fn(&Path) -> S,
    C: Fn() -> Command,
{
    let dir = ContractDir::new(temp_root, "killed-writer");
    let seed_store = open(dir.path());
    for rel in KILLED_RELS {
        seed_store
            .replace_file(&fixture_file(rel, 0), &fixture_pieces(rel, 0, KILLED_SHAPE))
            .expect("seed killed writer fixture");
    }
    drop(seed_store);

    let progress_path = dir.control_path().join(KILLED_PROGRESS_FILE);
    for (round, delay_ms) in KILLED_ROUND_DELAYS_MS.into_iter().enumerate() {
        let start_generation = (round as u64) * 1000 + 1;
        if progress_path.exists() {
            fs::remove_file(&progress_path).expect("clear killed writer progress marker");
        }
        let command = configure_worker_command(
            child_command(),
            ROLE_KILLED_WRITER,
            dir.path(),
            dir.control_path(),
            &[(KILLED_START_GEN_ENV, start_generation.to_string())],
        );
        let mut writer = ManagedChild::spawn(
            format!("killed-writer-{round}"),
            command,
            dir.control_path(),
        );
        let start_deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(status) = writer.try_wait_status() {
                panic!(
                    "killed writer round {round} exited before being killed: {status}\n{}",
                    writer.logs()
                );
            }
            if let Ok(text) = fs::read_to_string(&progress_path)
                && let Some(ProgressMarker::Start(generation)) = parse_progress_marker(&text)
                && generation > start_generation
            {
                break;
            }
            if Instant::now() >= start_deadline {
                let logs = writer.logs();
                writer.terminate();
                panic!(
                    "timed out waiting for killed writer round {round} to start its second generation\n{logs}"
                );
            }
            thread::sleep(Duration::from_millis(1));
        }
        if delay_ms > 0 {
            thread::sleep(Duration::from_millis(delay_ms));
        }
        if let Some(status) = writer.try_wait_status() {
            panic!(
                "killed writer round {round} exited before scheduled kill after {delay_ms} ms: {status}\n{}",
                writer.logs()
            );
        }
        let status = writer.kill_and_wait();
        assert!(
            !status.success(),
            "killed writer round {round} unexpectedly exited successfully with {status}\n{}",
            writer.logs()
        );
        let marker_text = fs::read_to_string(&progress_path).unwrap_or_else(|error| {
            panic!("read progress marker after killed writer round {round}: {error}")
        });
        let marker = parse_progress_marker(&marker_text).unwrap_or_else(|| {
            panic!("invalid progress marker after killed writer round {round}: {marker_text:?}")
        });
        let allowed_generations: Vec<u64> = match marker {
            ProgressMarker::Start(generation) => {
                let previous = generation.checked_sub(1).unwrap_or_else(|| {
                    panic!("start marker below 1 in killed writer round {round}: {marker:?}")
                });
                vec![previous, generation]
            }
            ProgressMarker::Commit(generation) => vec![generation],
        };

        let store = open(dir.path());
        let all_files = store
            .all_files()
            .unwrap_or_else(|error| panic!("all_files after killed writer round {round}: {error}"));
        assert_eq!(
            all_files.len(),
            KILLED_RELS.len(),
            "all seeded files must survive killed writer round {round}"
        );
        for (rel, record) in KILLED_RELS.iter().zip(all_files.iter()) {
            assert_eq!(
                record.rel_path, *rel,
                "all_files must list surviving files in path order in round {round}"
            );
        }
        for rel in KILLED_RELS {
            let generation =
                validate_store_at_rest(&store, rel, KILLED_SHAPE).unwrap_or_else(|error| {
                    panic!(
                        "post-kill state for {rel} in round {round} (delay {delay_ms} ms): {error}"
                    )
                });
            assert!(
                allowed_generations.contains(&generation),
                "post-kill state for {rel} in round {round} (delay {delay_ms} ms, marker {marker:?}) has generation {generation}; expected one of {allowed_generations:?}"
            );
            assert!(
                generation >= start_generation,
                "killed writer round {round} regressed below start generation {start_generation} for {rel}"
            );
            let listed = all_files
                .iter()
                .find(|record| record.rel_path == rel)
                .expect("surviving file listed by all_files");
            assert_eq!(
                classify_file_record(rel, Some(listed.clone())).expect("classify all_files record"),
                Some(generation),
                "all_files record disagrees with file() for {rel} in round {round}"
            );
            let repeated =
                validate_store_at_rest(&store, rel, KILLED_SHAPE).unwrap_or_else(|error| {
                    panic!("post-kill repeated read for {rel} in round {round}: {error}")
                });
            assert_eq!(
                repeated, generation,
                "post-kill reads for {rel} changed without a writer in round {round}"
            );
        }
        drop(store);
    }

    let store = open(dir.path());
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
        ROLE_KILLED_WRITER => {
            let start_generation = parse_env_u64(KILLED_START_GEN_ENV);
            run_killed_writer(&store, &control, start_generation);
        }
        other => panic!("unknown contract worker role {other:?}"),
    }
}

fn parse_env_id(key: &str) -> usize {
    let value = env::var(key).unwrap_or_else(|_| panic!("missing env var {key}"));
    value
        .parse::<usize>()
        .unwrap_or_else(|_| panic!("invalid {key}={value:?}"))
}

fn parse_env_u64(key: &str) -> u64 {
    let value = env::var(key).unwrap_or_else(|_| panic!("missing env var {key}"));
    value
        .parse::<u64>()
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
        for fixture in CONCURRENT_FILES {
            if fixture.writers.contains(&writer_id) {
                store
                    .replace_file(
                        &fixture_file(fixture.rel, generation),
                        &fixture_pieces(fixture.rel, generation, CONCURRENT_SHAPE),
                    )
                    .unwrap_or_else(|error| {
                        panic!(
                            "concurrent writer {writer_id} iteration {iteration} replace {}: {error}",
                            fixture.rel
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
    let done_paths: Vec<PathBuf> = (0..CONCURRENT_WRITER_COUNT)
        .map(|writer_id| control.join(format!(".contract-writer-{writer_id}.done")))
        .collect();
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut cycles = 0usize;
    loop {
        let writers_done = done_paths.iter().all(|path| path.exists());
        if writers_done && cycles >= 3 {
            break;
        }
        for fixture in CONCURRENT_FILES {
            let allowed = concurrent_allowed_generations(&fixture);
            let observation =
                check_cycle(store, fixture.rel, CONCURRENT_SHAPE).unwrap_or_else(|error| {
                    panic!("reader {reader_id} cycle {cycles} {}: {error}", fixture.rel)
                });
            require_generation_allowed(
                observation,
                &allowed,
                &format!("reader {reader_id} cycle {cycles} {}", fixture.rel),
            )
            .unwrap_or_else(|error| panic!("{error}"));
        }
        check_concurrent_all_files(store)
            .unwrap_or_else(|error| panic!("reader {reader_id} cycle {cycles}: {error}"));
        cycles += 1;
        if cycles == 1 {
            fs::write(
                control.join(format!(".contract-reader-{reader_id}.active")),
                b"active",
            )
            .expect("write reader active marker");
        }
        assert!(
            Instant::now() < deadline,
            "reader {reader_id} timed out waiting for writers after {cycles} cycles"
        );
        thread::yield_now();
    }
}

fn run_killed_writer<S: IndexStore>(store: &S, control: &Path, start_generation: u64) {
    let mut generation = start_generation;
    loop {
        write_progress_marker(control, ProgressMarker::Start(generation));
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
        write_progress_marker(control, ProgressMarker::Commit(generation));
        generation = generation
            .checked_add(1)
            .expect("killed writer generation overflow");
    }
}

fn write_progress_marker(control: &Path, marker: ProgressMarker) {
    let temp_path = control.join(".contract-killed-progress.tmp");
    let progress_path = control.join(KILLED_PROGRESS_FILE);
    let content = match marker {
        ProgressMarker::Start(generation) => format!("start {generation}\n"),
        ProgressMarker::Commit(generation) => format!("commit {generation}\n"),
    };
    fs::write(&temp_path, content).expect("write killed writer temp progress marker");
    fs::rename(&temp_path, &progress_path).expect("publish killed writer progress marker");
}

fn parse_progress_marker(text: &str) -> Option<ProgressMarker> {
    let line = text.lines().next()?.trim();
    let (kind, value) = line.split_once(' ')?;
    let generation = value.trim().parse::<u64>().ok()?;
    match kind {
        "start" => Some(ProgressMarker::Start(generation)),
        "commit" => Some(ProgressMarker::Commit(generation)),
        _ => None,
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
    fn spawn(label: String, mut command: Command, control: &Path) -> Self {
        let stdout_path = control.join(format!(".contract-{label}.stdout.log"));
        let stderr_path = control.join(format!(".contract-{label}.stderr.log"));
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
    extra_env: &[(&str, String)],
) -> Command {
    command
        .env_remove(WRITER_ID_ENV)
        .env_remove(READER_ID_ENV)
        .env_remove(KILLED_START_GEN_ENV)
        .env(WORKER_ENV, role)
        .env(DIR_ENV, dir)
        .env(CONTROL_ENV, control);
    for (key, value) in extra_env {
        command.env(key, value);
    }
    command
}
