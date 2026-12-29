use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "vethal-data-dir-cli-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create CLI test directory under target");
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

fn vethal() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vethal"));
    command.env_remove("VETHAL_DATA_DIR");
    command
}

fn run(command: &mut Command) -> Output {
    command.output().expect("run vethal binary")
}

#[test]
fn help_lists_data_dir_flag() {
    let output = run(vethal().arg("--help"));

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("--data-dir"), "help was: {stdout}");
}

#[test]
fn data_dir_flag_wins_over_environment() {
    let cli_dir = TestDir::new("cli-wins-cli");
    let env_dir = TestDir::new("cli-wins-env");

    let output = run(vethal()
        .arg("--data-dir")
        .arg(cli_dir.path())
        .env("VETHAL_DATA_DIR", env_dir.path()));

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn missing_data_dir_flag_fails_without_env_fallback() {
    let base = TestDir::new("missing-cli");
    let missing = base.path().join("does-not-exist");
    let env_dir = TestDir::new("missing-cli-env");

    let output = run(vethal()
        .arg("--data-dir")
        .arg(&missing)
        .env("VETHAL_DATA_DIR", env_dir.path()));

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("does not exist"), "stderr: {stderr}");
    assert!(
        stderr.contains(&missing.display().to_string()),
        "stderr: {stderr}"
    );
}

#[test]
fn missing_environment_dir_fails_without_default_fallback() {
    let base = TestDir::new("missing-env");
    let missing = base.path().join("missing-env-dir");

    let output = run(vethal().env("VETHAL_DATA_DIR", &missing));

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("does not exist"), "stderr: {stderr}");
    assert!(
        stderr.contains(&missing.display().to_string()),
        "stderr: {stderr}"
    );
}

#[test]
fn environment_dir_is_used_without_flag() {
    let env_dir = TestDir::new("env-wins");

    let output = run(vethal().env("VETHAL_DATA_DIR", env_dir.path()));

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(windows)]
#[test]
fn unc_data_dir_is_rejected() {
    let env_dir = TestDir::new("unc");

    let output = run(vethal()
        .arg("--data-dir")
        .arg(r"\\fileserver\share\vethal")
        .env("VETHAL_DATA_DIR", env_dir.path()));

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("network drive"), "stderr: {stderr}");
    assert!(
        stderr.contains(r"\\fileserver\share\vethal"),
        "stderr: {stderr}"
    );
}

#[cfg(windows)]
#[test]
fn device_data_dir_is_reported_as_unsupported() {
    let env_dir = TestDir::new("device");

    let output = run(vethal()
        .arg("--data-dir")
        .arg(r"\\.\C:\vethal")
        .env("VETHAL_DATA_DIR", env_dir.path()));

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unsupported"), "stderr: {stderr}");
    assert!(!stderr.contains("network drive"), "stderr: {stderr}");
}

#[test]
fn relative_data_dir_flag_is_accepted() {
    let base = TestDir::new("relative");
    let relative = base.path().join("data");
    fs::create_dir(&relative).expect("create relative test data directory");

    let output = run(vethal()
        .current_dir(base.path())
        .arg("--data-dir")
        .arg("data"));

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}
