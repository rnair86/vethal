//! Multi-process recovery tests for versioned SQLite indexes.
//!
//! Each test invokes this test binary as a helper process so OS file handles
//! and the OS sync lock are exercised across real Windows processes.

use std::collections::BTreeMap;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use vethal_core::store::IndexStore;
use vethal_sqlite::{SqliteIndexStore, discover_active_index};

const HELPER_ENV: &str = "VETHAL_RECOVERY_HELPER";
const HELPER_TEST: &str = "recovery_helper_entry";

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = target_test_root(&format!("{name}-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).expect("create test directory under target");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn target_test_root(name: &str) -> PathBuf {
    let target = match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("target"),
    };
    let path = target
        .join("test-data")
        .join("vethal-sqlite-recovery")
        .join(name);
    std::path::absolute(path).expect("test directory path is absolute")
}

#[test]
fn corrupt_index_held_open_by_process_recovers_without_sharing_violation() {
    let dir = TestDir::new("open-handle-recovery");
    let project_dir = dir.path();
    let old_path = project_dir.join("index-v1.db");
    let lock_path = project_dir.join("sync.lock");
    let corrupt = b"not a sqlite database; process A keeps this corrupt index open".to_vec();
    fs::write(&old_path, &corrupt).expect("write corrupt index");

    let ready = project_dir.join("holder.ready");
    let stop = project_dir.join("holder.stop");
    let mut holder = HelperProcess::spawn(
        "holder",
        project_dir,
        "hold-file",
        &[
            ("VETHAL_RECOVERY_TARGET", old_path.display().to_string()),
            ("VETHAL_RECOVERY_READY", ready.display().to_string()),
            ("VETHAL_RECOVERY_STOP", stop.display().to_string()),
        ],
    );
    wait_for_path(&ready, Duration::from_secs(10), "holder ready marker");

    #[cfg(windows)]
    {
        let moved_path = project_dir.join("moved-index.db");
        match fs::rename(&old_path, &moved_path) {
            Ok(()) => {
                let _ = fs::rename(&moved_path, &old_path);
                panic!("holder handle must block moving index-v1.db on Windows");
            }
            Err(error) => assert_eq!(
                error.raw_os_error(),
                Some(32),
                "expected ERROR_SHARING_VIOLATION, got {error:?}"
            ),
        }
    }

    let b_result = project_dir.join("process-b.result");
    let mut process_b = HelperProcess::spawn(
        "process-b",
        project_dir,
        "open",
        &[
            ("VETHAL_RECOVERY_DIR", project_dir.display().to_string()),
            ("VETHAL_RECOVERY_LOCK", lock_path.display().to_string()),
            (
                "VETHAL_RECOVERY_PROJECT_ROOT",
                "/project/vethal".to_string(),
            ),
            ("VETHAL_RECOVERY_RESULT", b_result.display().to_string()),
        ],
    );
    process_b.wait_for_success(Duration::from_secs(20));
    let b = read_open_result(&b_result);
    assert!(b.recovered, "process B must report recovery");
    assert_eq!(b.path, "index-v1-1.db");
    assert_eq!(b.files, 0);
    assert_eq!(
        fs::read(&old_path).expect("read old index"),
        corrupt,
        "old corrupt index must remain untouched"
    );
    assert_eq!(
        discover_active_index(project_dir),
        Some((1, project_dir.join("index-v1-1.db")))
    );

    let c_result = project_dir.join("process-c.result");
    let mut process_c = HelperProcess::spawn(
        "process-c",
        project_dir,
        "open",
        &[
            ("VETHAL_RECOVERY_DIR", project_dir.display().to_string()),
            ("VETHAL_RECOVERY_LOCK", lock_path.display().to_string()),
            (
                "VETHAL_RECOVERY_PROJECT_ROOT",
                "/project/vethal".to_string(),
            ),
            ("VETHAL_RECOVERY_RESULT", c_result.display().to_string()),
        ],
    );
    process_c.wait_for_success(Duration::from_secs(20));
    let c = read_open_result(&c_result);
    assert!(
        !c.recovered,
        "process C must open the recovered index directly"
    );
    assert_eq!(c.path, "index-v1-1.db");
    assert_eq!(c.files, 0);
    assert!(!project_dir.join("index-v1-2.db").exists());
    assert_eq!(
        index_db_names(project_dir),
        vec!["index-v1-1.db", "index-v1.db"]
    );
    assert_eq!(fs::read(&old_path).unwrap(), corrupt);

    fs::write(&stop, b"stop").expect("release holder");
    holder.wait_for_success(Duration::from_secs(10));
}

#[test]
fn competing_recovery_processes_create_only_one_new_sequenced_file() {
    let dir = TestDir::new("competing-recovery");
    let project_dir = dir.path();
    let old_path = project_dir.join("index-v1.db");
    let lock_path = project_dir.join("sync.lock");
    let corrupt = b"corrupt index opened by competing processes".to_vec();
    fs::write(&old_path, &corrupt).expect("write corrupt index");
    let start = project_dir.join("start");

    let mut helpers = Vec::new();
    let mut result_paths = Vec::new();
    for index in 0..4 {
        let ready = project_dir.join(format!("ready-{index}"));
        let result_path = project_dir.join(format!("result-{index}"));
        result_paths.push(result_path.clone());
        let helper = HelperProcess::spawn(
            &format!("competing-{index}"),
            project_dir,
            "open",
            &[
                ("VETHAL_RECOVERY_DIR", project_dir.display().to_string()),
                ("VETHAL_RECOVERY_LOCK", lock_path.display().to_string()),
                (
                    "VETHAL_RECOVERY_PROJECT_ROOT",
                    "/project/vethal".to_string(),
                ),
                ("VETHAL_RECOVERY_RESULT", result_path.display().to_string()),
                ("VETHAL_RECOVERY_READY", ready.display().to_string()),
                ("VETHAL_RECOVERY_START", start.display().to_string()),
            ],
        );
        helpers.push((helper, ready));
    }

    for (_, ready) in &helpers {
        wait_for_path(ready, Duration::from_secs(10), "competing helper ready");
    }
    fs::write(&start, b"go").expect("release competing helpers");

    for (mut helper, _) in helpers {
        helper.wait_for_success(Duration::from_secs(25));
    }

    let results: Vec<OpenResult> = result_paths
        .iter()
        .map(|path| read_open_result(path))
        .collect();
    let recovered_count = results.iter().filter(|result| result.recovered).count();
    assert_eq!(
        recovered_count, 1,
        "exactly one process must create the new sequence: {results:?}"
    );
    for result in &results {
        assert_eq!(result.path, "index-v1-1.db");
        assert_eq!(result.files, 0);
    }
    assert_eq!(
        fs::read(&old_path).unwrap(),
        corrupt,
        "old corrupt index must remain untouched"
    );
    assert!(!project_dir.join("index-v1-2.db").exists());
    assert_eq!(
        index_db_names(project_dir),
        vec!["index-v1-1.db", "index-v1.db"]
    );
}

#[test]
fn recovery_waits_for_os_sync_lock_held_by_another_process() {
    let dir = TestDir::new("lock-wait-recovery");
    let project_dir = dir.path();
    let old_path = project_dir.join("index-v1.db");
    let lock_path = project_dir.join("sync.lock");
    let corrupt = b"corrupt index while sync lock is held".to_vec();
    fs::write(&old_path, &corrupt).expect("write corrupt index");

    let ready = project_dir.join("lock-holder.ready");
    let stop = project_dir.join("lock-holder.stop");
    let mut holder = HelperProcess::spawn(
        "lock-holder",
        project_dir,
        "hold-lock",
        &[
            ("VETHAL_RECOVERY_TARGET", lock_path.display().to_string()),
            ("VETHAL_RECOVERY_READY", ready.display().to_string()),
            ("VETHAL_RECOVERY_STOP", stop.display().to_string()),
        ],
    );
    wait_for_path(&ready, Duration::from_secs(10), "lock holder ready");

    let waiter_ready = project_dir.join("waiter.ready");
    let waiter_result = project_dir.join("waiter.result");
    let mut waiter = HelperProcess::spawn(
        "lock-waiter",
        project_dir,
        "open",
        &[
            ("VETHAL_RECOVERY_DIR", project_dir.display().to_string()),
            ("VETHAL_RECOVERY_LOCK", lock_path.display().to_string()),
            (
                "VETHAL_RECOVERY_PROJECT_ROOT",
                "/project/vethal".to_string(),
            ),
            (
                "VETHAL_RECOVERY_RESULT",
                waiter_result.display().to_string(),
            ),
            ("VETHAL_RECOVERY_READY", waiter_ready.display().to_string()),
        ],
    );
    wait_for_path(&waiter_ready, Duration::from_secs(10), "waiter ready");
    thread::sleep(Duration::from_millis(300));

    assert!(
        waiter.try_wait().is_none(),
        "recovery must still wait while another process holds the sync lock"
    );
    assert!(
        !project_dir.join("index-v1-1.db").exists(),
        "no recovered file may be created before acquiring the sync lock"
    );
    assert_eq!(fs::read(&old_path).unwrap(), corrupt);

    fs::write(&stop, b"release").expect("release lock holder");
    holder.wait_for_success(Duration::from_secs(10));
    waiter.wait_for_success(Duration::from_secs(20));

    let result = read_open_result(&waiter_result);
    assert!(result.recovered);
    assert_eq!(result.path, "index-v1-1.db");
    assert_eq!(result.files, 0);
    assert_eq!(fs::read(&old_path).unwrap(), corrupt);
    assert_eq!(
        index_db_names(project_dir),
        vec!["index-v1-1.db", "index-v1.db"]
    );
}

#[test]
fn recovery_helper_entry() {
    let Ok(mode) = env::var(HELPER_ENV) else {
        return;
    };
    match mode.as_str() {
        "hold-file" => helper_hold_file(),
        "hold-lock" => helper_hold_lock(),
        "open" => helper_open(),
        other => panic!("unknown helper mode: {other}"),
    }
}

fn helper_hold_file() {
    let target = env_path("VETHAL_RECOVERY_TARGET");
    let ready = env_path("VETHAL_RECOVERY_READY");
    let stop = env_path("VETHAL_RECOVERY_STOP");
    let handle = open_without_delete_sharing(&target);
    fs::write(&ready, b"ready").expect("write holder ready file");
    wait_for_file(&stop);
    drop(handle);
}

#[cfg(windows)]
fn open_without_delete_sharing(path: &Path) -> File {
    use std::os::windows::fs::OpenOptionsExt;

    const FILE_SHARE_READ: u32 = 0x1;
    const FILE_SHARE_WRITE: u32 = 0x2;
    OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .open(path)
        .expect("hold open target file without delete sharing")
}

#[cfg(not(windows))]
fn open_without_delete_sharing(path: &Path) -> File {
    File::open(path).expect("hold open target file")
}

fn helper_hold_lock() {
    let target = env_path("VETHAL_RECOVERY_TARGET");
    let ready = env_path("VETHAL_RECOVERY_READY");
    let stop = env_path("VETHAL_RECOVERY_STOP");
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&target)
        .expect("open sync lock file");
    file.lock().expect("acquire exclusive sync lock");
    fs::write(&ready, b"ready").expect("write lock holder ready file");
    wait_for_file(&stop);
    let _ = file.unlock();
    drop(file);
}

fn helper_open() {
    let project_dir = env_path("VETHAL_RECOVERY_DIR");
    let lock_path = env_path("VETHAL_RECOVERY_LOCK");
    let project_root =
        env::var("VETHAL_RECOVERY_PROJECT_ROOT").unwrap_or_else(|_| "/project/vethal".to_string());
    let result_path = env_path("VETHAL_RECOVERY_RESULT");
    if let Some(ready) = env::var_os("VETHAL_RECOVERY_READY") {
        fs::write(PathBuf::from(ready), b"ready").expect("write waiter ready file");
    }
    if let Some(start) = env::var_os("VETHAL_RECOVERY_START") {
        wait_for_file(&PathBuf::from(start));
    }
    let text = match SqliteIndexStore::open_in_dir(&project_dir, &project_root, &lock_path) {
        Ok(outcome) => {
            let path_name = outcome
                .index_path()
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            match outcome.store().all_files() {
                Ok(files) => format!(
                    "ok\nrecovered={}\npath={path_name}\nfiles={}\n",
                    outcome.recovered(),
                    files.len()
                ),
                Err(error) => format!("store_error={error:?}\n"),
            }
        }
        Err(error) => format!("open_error={error:?}\n"),
    };
    fs::write(&result_path, text).expect("write helper result file");
}

fn env_path(key: &str) -> PathBuf {
    PathBuf::from(env::var_os(key).unwrap_or_else(|| panic!("missing env var {key}")))
}

fn wait_for_file(path: &Path) {
    while !path.exists() {
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_for_path(path: &Path, timeout: Duration, what: &str) {
    let deadline = Instant::now() + timeout;
    while !path.exists() {
        if Instant::now() >= deadline {
            panic!("timed out waiting for {what}: {}", path.display());
        }
        thread::sleep(Duration::from_millis(5));
    }
}

struct HelperProcess {
    label: String,
    child: Child,
    stdout_path: PathBuf,
    stderr_path: PathBuf,
}

impl HelperProcess {
    fn spawn(label: &str, dir: &Path, mode: &str, envs: &[(&str, String)]) -> Self {
        let stdout_path = dir.join(format!("{label}.stdout.log"));
        let stderr_path = dir.join(format!("{label}.stderr.log"));
        let stdout = File::create(&stdout_path).expect("create helper stdout log");
        let stderr = File::create(&stderr_path).expect("create helper stderr log");
        let mut command = Command::new(env::current_exe().expect("test executable path"));
        command
            .arg("--exact")
            .arg(HELPER_TEST)
            .arg("--nocapture")
            .arg("--test-threads=1")
            .env(HELPER_ENV, mode)
            .stdin(Stdio::null())
            .stdout(stdout)
            .stderr(stderr);
        for (key, value) in envs {
            command.env(key, value);
        }
        let child = command.spawn().expect("spawn helper test process");
        Self {
            label: label.to_string(),
            child,
            stdout_path,
            stderr_path,
        }
    }

    fn try_wait(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().expect("poll helper process")
    }

    fn wait_for_success(&mut self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.try_wait() {
                assert!(
                    status.success(),
                    "helper {} failed with {status}\n{}",
                    self.label,
                    self.logs()
                );
                return;
            }
            if Instant::now() >= deadline {
                let _ = self.child.kill();
                let _ = self.child.wait();
                panic!(
                    "helper {} timed out after {timeout:?}\n{}",
                    self.label,
                    self.logs()
                );
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn logs(&self) -> String {
        format!(
            "stdout:\n{}\nstderr:\n{}",
            fs::read_to_string(&self.stdout_path).unwrap_or_default(),
            fs::read_to_string(&self.stderr_path).unwrap_or_default()
        )
    }
}

impl Drop for HelperProcess {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[derive(Debug)]
struct OpenResult {
    recovered: bool,
    path: String,
    files: usize,
}

fn read_open_result(path: &Path) -> OpenResult {
    let text = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("read helper result {}: {error}", path.display()));
    assert!(
        text.starts_with("ok\n"),
        "helper failed to open index: {text}"
    );
    let fields: BTreeMap<String, String> = text
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    OpenResult {
        recovered: fields.get("recovered").map(String::as_str) == Some("true"),
        path: fields
            .get("path")
            .cloned()
            .unwrap_or_else(|| panic!("missing path in helper result: {text}")),
        files: fields
            .get("files")
            .and_then(|value| value.parse().ok())
            .unwrap_or_else(|| panic!("missing files in helper result: {text}")),
    }
}

fn index_db_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("read project dir")
        .map(|entry| {
            entry
                .expect("dir entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name.ends_with(".db"))
        .collect();
    names.sort();
    names
}
