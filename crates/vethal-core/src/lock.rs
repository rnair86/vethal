//! Cross-process exclusive OS file lock for serializing Index writes and recovery.

use std::fmt;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const BASE_RETRY_DELAY_MS: u64 = 10;
const MAX_RETRY_JITTER_MS: u64 = 10;

static JITTER_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Errors returned when acquiring a [`SyncLock`].
#[derive(Debug)]
pub enum LockError {
    /// Another handle or process held the lock without releasing it in time.
    Busy,
    /// Underlying OS I/O error opening or locking the lock file.
    Io(std::io::Error),
}

impl fmt::Display for LockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy => f.write_str("sync lock is busy"),
            Self::Io(error) => write!(f, "sync lock I/O error: {error}"),
        }
    }
}

impl std::error::Error for LockError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Busy => None,
            Self::Io(error) => Some(error),
        }
    }
}

impl From<std::io::Error> for LockError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// Cross-process exclusive OS file lock on `<project_dir>/sync.lock`.
///
/// Dropping the guard unlocks the file; OS process exit releases it automatically.
/// Readers never acquire this lock.
#[derive(Debug)]
pub struct SyncLock {
    file: File,
}

impl SyncLock {
    /// Attempts a single non-blocking exclusive lock acquisition.
    ///
    /// Returns `Err(LockError::Busy)` immediately when another handle or process
    /// holds the lock.
    pub fn try_acquire(path: &Path) -> Result<Self, LockError> {
        let file = open_lock_file(path)?;
        match file.try_lock() {
            Ok(()) => Ok(Self { file }),
            Err(TryLockError::WouldBlock) => Err(LockError::Busy),
            Err(TryLockError::Error(error)) => Err(LockError::Io(error)),
        }
    }

    /// Acquires the exclusive lock, retrying with 10-20 ms jittered backoff
    /// until `timeout` elapses.
    pub fn acquire(path: &Path, timeout: Duration) -> Result<Self, LockError> {
        let mut jitter = SplitMix64::seeded();
        Self::acquire_with(path, timeout, || jitter.next_retry_delay(), thread::sleep)
    }

    fn acquire_with<F, S>(
        path: &Path,
        timeout: Duration,
        mut next_delay: F,
        mut sleep: S,
    ) -> Result<Self, LockError>
    where
        F: FnMut() -> Duration,
        S: FnMut(Duration),
    {
        let file = open_lock_file(path)?;
        let deadline = Instant::now().checked_add(timeout);
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Self { file }),
                Err(TryLockError::WouldBlock) => {
                    let sleep_for = match deadline {
                        Some(deadline) => {
                            let now = Instant::now();
                            if now >= deadline {
                                return Err(LockError::Busy);
                            }
                            let remaining = deadline.saturating_duration_since(now);
                            next_delay().min(remaining)
                        }
                        None => next_delay(),
                    };
                    sleep(sleep_for);
                    if let Some(deadline) = deadline
                        && Instant::now() >= deadline
                    {
                        return Err(LockError::Busy);
                    }
                }
                Err(TryLockError::Error(error)) => return Err(LockError::Io(error)),
            }
        }
    }
}

impl Drop for SyncLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

fn open_lock_file(path: &Path) -> Result<File, LockError> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(LockError::Io)
}

struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn seeded() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let time_mix = (nanos as u64) ^ ((nanos >> 64) as u64);
        let pid = u64::from(std::process::id());
        let counter = JITTER_COUNTER.fetch_add(1, Ordering::Relaxed);
        let seed = time_mix
            ^ pid.wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ counter.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_retry_delay(&mut self) -> Duration {
        let jitter_ms = self.next_u64() % (MAX_RETRY_JITTER_MS + 1);
        Duration::from_millis(BASE_RETRY_DELAY_MS + jitter_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::env;
    use std::fs::{self, File};
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;
    use std::time::Instant;

    const HELPER_ENV: &str = "VETHAL_CORE_LOCK_HELPER";
    const HELPER_TEST: &str = "lock::tests::lock_helper_entry";

    static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(0);

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(name: &str) -> Self {
            let id = NEXT_DIR_ID.fetch_add(1, Ordering::Relaxed);
            let target = match env::var_os("CARGO_TARGET_DIR") {
                Some(dir) => PathBuf::from(dir),
                None => Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("..")
                    .join("..")
                    .join("target"),
            };
            let path = std::path::absolute(
                target
                    .join("test-data")
                    .join("vethal-core-lock")
                    .join(format!("{name}-{}-{id}", std::process::id())),
            )
            .expect("absolute test dir path");
            fs::create_dir_all(&path).expect("create lock test directory under target");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }

        fn lock_path(&self) -> PathBuf {
            self.path.join("sync.lock")
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn try_acquire_returns_busy_immediately_when_held_and_succeeds_after_drop() {
        let dir = TestDir::new("try-acquire-exclusivity");
        let lock_path = dir.lock_path();

        let held = SyncLock::try_acquire(&lock_path).expect("initial try_acquire");
        let started = Instant::now();
        let contended = SyncLock::try_acquire(&lock_path);
        assert!(
            matches!(contended, Err(LockError::Busy)),
            "expected Busy while lock is held, got {contended:?}"
        );
        assert!(
            started.elapsed() < Duration::from_millis(50),
            "try_acquire should not block, took {:?}",
            started.elapsed()
        );

        drop(held);

        let reacquired =
            SyncLock::acquire(&lock_path, Duration::from_millis(50)).expect("acquire after drop");
        drop(reacquired);
    }

    #[test]
    fn acquire_times_out_as_busy_and_succeeds_when_released_before_deadline() {
        let dir = TestDir::new("acquire-timeout-and-release");
        let lock_path = dir.lock_path();

        let held = SyncLock::acquire(&lock_path, Duration::from_secs(1)).expect("initial acquire");
        let started = Instant::now();
        let timed_out = SyncLock::acquire(&lock_path, Duration::from_millis(120));
        let elapsed = started.elapsed();
        assert!(
            matches!(timed_out, Err(LockError::Busy)),
            "expected Busy on timeout, got {timed_out:?}"
        );
        assert!(
            elapsed >= Duration::from_millis(120),
            "acquire returned before 120 ms timeout: {elapsed:?}"
        );
        assert!(
            elapsed < Duration::from_millis(500),
            "acquire overshot timeout badly: {elapsed:?}"
        );

        let releaser = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            drop(held);
        });
        let wait_started = Instant::now();
        let acquired = SyncLock::acquire(&lock_path, Duration::from_secs(2))
            .expect("acquire after concurrent release");
        assert!(
            wait_started.elapsed() < Duration::from_secs(1),
            "acquire waited too long after release: {:?}",
            wait_started.elapsed()
        );
        drop(acquired);
        releaser.join().expect("releaser thread");
    }

    #[test]
    fn acquire_loop_uses_jittered_delays_and_clamps_final_sleep() {
        let dir = TestDir::new("acquire-loop-jitter-clamp");
        let lock_path = dir.lock_path();
        let held = SyncLock::try_acquire(&lock_path).expect("hold lock");

        let mut prng = SplitMix64::seeded();
        let mut sleeps = Vec::new();
        let started = Instant::now();
        let result = SyncLock::acquire_with(
            &lock_path,
            Duration::from_millis(120),
            || prng.next_retry_delay(),
            |delay| {
                sleeps.push(delay);
                thread::sleep(delay);
            },
        );
        let elapsed = started.elapsed();

        assert!(matches!(result, Err(LockError::Busy)));
        assert!(
            elapsed >= Duration::from_millis(120),
            "acquire returned before 120 ms timeout: {elapsed:?}"
        );
        assert!(
            sleeps.len() >= 3,
            "expected multiple retry sleeps over 120 ms, got {sleeps:?}"
        );
        for &delay in &sleeps[..sleeps.len() - 1] {
            assert!(
                (Duration::from_millis(10)..=Duration::from_millis(20)).contains(&delay),
                "non-final retry sleep {delay:?} outside [10ms, 20ms]: {sleeps:?}"
            );
        }
        let last = *sleeps.last().expect("at least one sleep");
        assert!(
            last <= Duration::from_millis(20),
            "final retry sleep {last:?} exceeded 20 ms cap: {sleeps:?}"
        );
        let distinct: BTreeSet<Duration> = sleeps[..sleeps.len() - 1].iter().copied().collect();
        assert!(
            distinct.len() >= 2,
            "expected jittered retry sleeps to vary, got {sleeps:?}"
        );
        eprintln!("AC2 contended sleeps={sleeps:?} elapsed={elapsed:?}");

        let mut clamped_sleeps = Vec::new();
        let clamped_result = SyncLock::acquire_with(
            &lock_path,
            Duration::from_millis(5),
            || Duration::from_millis(20),
            |delay| {
                clamped_sleeps.push(delay);
                thread::sleep(delay);
            },
        );
        assert!(matches!(clamped_result, Err(LockError::Busy)));
        assert!(
            !clamped_sleeps.is_empty(),
            "expected at least one clamped sleep for 5 ms timeout"
        );
        for &delay in &clamped_sleeps {
            assert!(
                delay <= Duration::from_millis(5),
                "expected sleep clamped to 5 ms remaining budget, got {clamped_sleeps:?}"
            );
        }
        drop(held);
    }

    #[test]
    fn acquire_with_zero_timeout_returns_busy_immediately_when_held() {
        let dir = TestDir::new("zero-timeout");
        let lock_path = dir.lock_path();

        let held = SyncLock::try_acquire(&lock_path).expect("hold lock");
        let started = Instant::now();
        let result = SyncLock::acquire(&lock_path, Duration::ZERO);
        assert!(matches!(result, Err(LockError::Busy)));
        assert!(
            started.elapsed() < Duration::from_millis(50),
            "zero-timeout acquire should not sleep, took {:?}",
            started.elapsed()
        );
        drop(held);
    }

    #[test]
    fn retry_backoff_jitter_stays_within_10_to_20_ms_and_varies() {
        let mut prng = SplitMix64::seeded();
        let mut observed_ms = BTreeSet::new();
        for _ in 0..512 {
            let delay = prng.next_retry_delay();
            assert!(
                (Duration::from_millis(10)..=Duration::from_millis(20)).contains(&delay),
                "retry delay {delay:?} fell outside [10ms, 20ms]"
            );
            observed_ms.insert(delay.as_millis());
        }
        let expected: BTreeSet<u128> = (10..=20).collect();
        assert_eq!(
            observed_ms, expected,
            "expected jitter to cover every millisecond in 10..=20"
        );

        let mut first = SplitMix64::seeded();
        let mut second = SplitMix64::seeded();
        let seq_a: Vec<u64> = (0..4).map(|_| first.next_u64()).collect();
        let seq_b: Vec<u64> = (0..4).map(|_| second.next_u64()).collect();
        assert_ne!(
            seq_a, seq_b,
            "independent callers must get distinct jitter streams"
        );
    }

    #[test]
    fn missing_parent_directory_returns_io_error() {
        let dir = TestDir::new("missing-parent");
        let missing = dir.path().join("no-such-dir").join("sync.lock");

        let try_err = SyncLock::try_acquire(&missing).expect_err("missing parent must fail");
        assert!(
            matches!(&try_err, LockError::Io(io_err) if io_err.kind() == std::io::ErrorKind::NotFound),
            "unexpected try_acquire error: {try_err:?}"
        );

        let acq_err = SyncLock::acquire(&missing, Duration::from_millis(20))
            .expect_err("missing parent must fail");
        assert!(
            matches!(&acq_err, LockError::Io(io_err) if io_err.kind() == std::io::ErrorKind::NotFound),
            "unexpected acquire error: {acq_err:?}"
        );
    }

    #[test]
    fn lock_error_implements_display_source_and_from_io() {
        let busy = LockError::Busy;
        assert!(!busy.to_string().is_empty());
        assert!(std::error::Error::source(&busy).is_none());

        let io_err = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied");
        let wrapped: LockError = io_err.into();
        assert!(matches!(wrapped, LockError::Io(_)));
        assert!(wrapped.to_string().contains("denied"));
        assert!(std::error::Error::source(&wrapped).is_some());
    }

    #[test]
    fn child_process_contention_blocks_try_acquire_and_unblocks_acquire_on_release() {
        let dir = TestDir::new("child-process-contention");
        let lock_path = dir.lock_path();
        let ready = dir.path().join("holder.ready");
        let stop = dir.path().join("holder.stop");

        let mut holder = HelperProcess::spawn(
            "lock-holder",
            dir.path(),
            "hold-lock",
            &[
                ("VETHAL_LOCK_TARGET", lock_path.display().to_string()),
                ("VETHAL_LOCK_READY", ready.display().to_string()),
                ("VETHAL_LOCK_STOP", stop.display().to_string()),
            ],
        );
        holder.wait_for_ready(&ready, Duration::from_secs(10));

        let try_started = Instant::now();
        assert!(
            matches!(SyncLock::try_acquire(&lock_path), Err(LockError::Busy)),
            "try_acquire must report Busy while child process holds lock"
        );
        assert!(
            try_started.elapsed() < Duration::from_millis(50),
            "try_acquire blocked under child contention: {:?}",
            try_started.elapsed()
        );
        let started = Instant::now();
        assert!(
            matches!(
                SyncLock::acquire(&lock_path, Duration::from_millis(120)),
                Err(LockError::Busy)
            ),
            "acquire must time out as Busy while child process holds lock"
        );
        let elapsed = started.elapsed();
        assert!(
            elapsed >= Duration::from_millis(120),
            "acquire returned before 120 ms timeout: {elapsed:?}"
        );

        let stop_for_thread = stop.clone();
        let releaser = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            fs::write(&stop_for_thread, b"release").expect("signal child lock holder to stop");
        });

        let wait_started = Instant::now();
        let acquired = SyncLock::acquire(&lock_path, Duration::from_secs(5))
            .expect("acquire succeeds once child process releases lock");
        assert!(
            wait_started.elapsed() < Duration::from_secs(2),
            "acquire did not wake promptly after child release: {:?}",
            wait_started.elapsed()
        );
        drop(acquired);
        releaser.join().expect("releaser thread");
        holder.wait_for_success(Duration::from_secs(10));
    }

    #[test]
    fn lock_helper_entry() {
        let Ok(mode) = env::var(HELPER_ENV) else {
            return;
        };
        match mode.as_str() {
            "hold-lock" => {
                let target = env_path("VETHAL_LOCK_TARGET");
                let ready = env_path("VETHAL_LOCK_READY");
                let stop = env_path("VETHAL_LOCK_STOP");
                let held = SyncLock::try_acquire(&target).expect("child acquire sync lock");
                fs::write(&ready, b"ready").expect("write child ready marker");
                let helper_deadline = Instant::now() + Duration::from_secs(30);
                while !stop.exists() && Instant::now() < helper_deadline {
                    thread::sleep(Duration::from_millis(5));
                }
                drop(held);
            }
            other => panic!("unknown lock helper mode: {other}"),
        }
    }

    fn env_path(key: &str) -> PathBuf {
        PathBuf::from(env::var_os(key).unwrap_or_else(|| panic!("missing env var {key}")))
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
            let child = command.spawn().expect("spawn lock helper process");
            Self {
                label: label.to_string(),
                child,
                stdout_path,
                stderr_path,
            }
        }

        fn wait_for_ready(&mut self, ready_path: &Path, timeout: Duration) {
            let deadline = Instant::now() + timeout;
            while !ready_path.exists() {
                if let Some(status) = self.child.try_wait().expect("poll lock helper") {
                    panic!(
                        "helper {} exited early with {status} before ready marker\n{}",
                        self.label,
                        self.logs()
                    );
                }
                if Instant::now() >= deadline {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    panic!(
                        "helper {} timed out waiting for ready marker: {}\n{}",
                        self.label,
                        ready_path.display(),
                        self.logs()
                    );
                }
                thread::sleep(Duration::from_millis(5));
            }
        }

        fn wait_for_success(&mut self, timeout: Duration) {
            let deadline = Instant::now() + timeout;
            loop {
                if let Some(status) = self.child.try_wait().expect("poll lock helper") {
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
}
