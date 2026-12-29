//! Data directory resolution and validation.

use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Errors returned when resolving or validating Vethal's data directory.
#[derive(Debug)]
pub enum DataDirError {
    /// The chosen data directory does not exist.
    Missing(PathBuf),
    /// The chosen path exists but is not a directory.
    NotDirectory(PathBuf),
    /// The chosen path is a UNC path or is on a network drive.
    NetworkDrive(PathBuf),
    /// The chosen path uses unsupported device-path syntax.
    Unsupported(PathBuf),
    /// The OS did not provide a per-user local data directory.
    OsDataDirUnavailable,
    /// The filesystem could not be accessed or the directory created.
    Io {
        /// Path that could not be accessed.
        path: PathBuf,
        /// Underlying I/O error.
        source: io::Error,
    },
}

impl fmt::Display for DataDirError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(path) => write!(f, "data directory does not exist: {}", path.display()),
            Self::NotDirectory(path) => {
                write!(
                    f,
                    "data directory path is not a directory: {}",
                    path.display()
                )
            }
            Self::NetworkDrive(path) => {
                write!(
                    f,
                    "data directory cannot be on a network drive: {}",
                    path.display()
                )
            }
            Self::Unsupported(path) => {
                write!(f, "unsupported data directory path: {}", path.display())
            }
            Self::OsDataDirUnavailable => {
                f.write_str("could not determine the OS local data directory")
            }
            Self::Io { path, source } => {
                write!(
                    f,
                    "failed to access data directory {}: {source}",
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for DataDirError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Resolves the data directory from the CLI argument, environment variable, or OS default.
///
/// The precedence is `--data-dir`, then a non-empty `VETHAL_DATA_DIR`, then the
/// per-user local data directory with a `vethal` subdirectory. A missing or
/// network path fails without falling back to another source.
pub fn resolve_data_dir(
    cli_arg: Option<&Path>,
    env_var: Option<&OsStr>,
) -> Result<PathBuf, DataDirError> {
    let default_local_data_dir = dirs::data_local_dir();
    resolve_data_dir_with(
        cli_arg,
        env_var,
        default_local_data_dir.as_deref(),
        &is_remote_drive,
    )
}

fn resolve_data_dir_with(
    cli_arg: Option<&Path>,
    env_var: Option<&OsStr>,
    default_local_data_dir: Option<&Path>,
    is_remote_drive: &dyn Fn(&Path) -> bool,
) -> Result<PathBuf, DataDirError> {
    let (selected, explicit) = if let Some(path) = cli_arg {
        (path.to_path_buf(), true)
    } else if let Some(value) = env_var.filter(|value| !value.is_empty()) {
        (PathBuf::from(value), true)
    } else {
        let base = default_local_data_dir.ok_or(DataDirError::OsDataDirUnavailable)?;
        (base.join("vethal"), false)
    };

    validate_path_syntax(&selected)?;

    let path = absolutize(&selected)?;

    validate_local_path(&path, is_remote_drive)?;

    if explicit {
        validate_existing_dir(path, is_remote_drive)
    } else {
        resolve_default_dir(path, is_remote_drive)
    }
}

fn absolutize(path: &Path) -> Result<PathBuf, DataDirError> {
    std::path::absolute(path).map_err(|source| DataDirError::Io {
        path: path.to_path_buf(),
        source,
    })
}

fn validate_path_syntax(path: &Path) -> Result<(), DataDirError> {
    match classify_path(path) {
        PathClass::Local => Ok(()),
        PathClass::Unc => Err(DataDirError::NetworkDrive(path.to_path_buf())),
        PathClass::Device => Err(DataDirError::Unsupported(path.to_path_buf())),
    }
}

fn validate_local_path(
    path: &Path,
    is_remote_drive: &dyn Fn(&Path) -> bool,
) -> Result<(), DataDirError> {
    validate_path_syntax(path)?;
    if is_remote_drive(path) {
        return Err(DataDirError::NetworkDrive(path.to_path_buf()));
    }
    Ok(())
}

fn validate_resolved_target(
    resolved: &Path,
    is_remote_drive: &dyn Fn(&Path) -> bool,
) -> Result<(), DataDirError> {
    validate_local_path(resolved, is_remote_drive)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PathClass {
    Local,
    Unc,
    Device,
}

fn classify_path(path: &Path) -> PathClass {
    let text = path.to_string_lossy().replace('/', "\\");
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        if rest
            .as_bytes()
            .get(..4)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"UNC\\"))
        {
            return PathClass::Unc;
        }
        if is_verbatim_drive_path(rest) {
            return PathClass::Local;
        }
        return PathClass::Device;
    }
    if text.starts_with(r"\\.\") {
        return PathClass::Device;
    }
    if text.starts_with(r"\\") {
        return PathClass::Unc;
    }
    PathClass::Local
}

fn is_verbatim_drive_path(rest: &str) -> bool {
    let bytes = rest.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\'
}

fn canonicalize_existing(path: &Path) -> Result<PathBuf, DataDirError> {
    match fs::canonicalize(path) {
        Ok(resolved) => Ok(resolved),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Err(DataDirError::Missing(path.to_path_buf()))
        }
        Err(source) => Err(DataDirError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

fn resolve_existing_dir(
    path: &Path,
    is_remote_drive: &dyn Fn(&Path) -> bool,
) -> Result<PathBuf, DataDirError> {
    let resolved = canonicalize_existing(path)?;
    validate_resolved_target(&resolved, is_remote_drive)?;
    let metadata = fs::metadata(&resolved).map_err(|source| DataDirError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if !metadata.is_dir() {
        return Err(DataDirError::NotDirectory(path.to_path_buf()));
    }
    Ok(resolved)
}

fn validate_existing_dir(
    path: PathBuf,
    is_remote_drive: &dyn Fn(&Path) -> bool,
) -> Result<PathBuf, DataDirError> {
    resolve_existing_dir(&path, is_remote_drive)
}

fn resolve_default_dir(
    path: PathBuf,
    is_remote_drive: &dyn Fn(&Path) -> bool,
) -> Result<PathBuf, DataDirError> {
    let Some(parent) = path.parent() else {
        return Err(DataDirError::Missing(path));
    };
    let resolved_parent = match fs::canonicalize(parent) {
        Ok(resolved) => resolved,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(DataDirError::Missing(path));
        }
        Err(source) => {
            return Err(DataDirError::Io {
                path: parent.to_path_buf(),
                source,
            });
        }
    };
    validate_resolved_target(&resolved_parent, is_remote_drive)?;
    match fs::metadata(&resolved_parent) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Err(DataDirError::Missing(path)),
        Err(source) => {
            return Err(DataDirError::Io {
                path: parent.to_path_buf(),
                source,
            });
        }
    }

    match fs::symlink_metadata(&path) {
        Ok(_) => resolve_existing_dir(&path, is_remote_drive),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            create_default_dir(&resolved_parent, is_remote_drive)
        }
        Err(source) => Err(DataDirError::Io { path, source }),
    }
}

fn create_default_dir(
    resolved_parent: &Path,
    is_remote_drive: &dyn Fn(&Path) -> bool,
) -> Result<PathBuf, DataDirError> {
    let default_dir = resolved_parent.join("vethal");
    match fs::create_dir(&default_dir) {
        Ok(()) => resolve_existing_dir(&default_dir, is_remote_drive),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            resolve_existing_dir(&default_dir, is_remote_drive)
        }
        Err(source) => Err(DataDirError::Io {
            path: default_dir,
            source,
        }),
    }
}

#[cfg(windows)]
fn is_remote_drive(path: &Path) -> bool {
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    use windows_sys::Win32::System::WindowsProgramming::DRIVE_REMOTE;

    let Some(letter) = drive_letter(path) else {
        return false;
    };
    let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];

    // SAFETY: `root` is a NUL-terminated UTF-16 drive root valid for this call.
    unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_REMOTE }
}

#[cfg(windows)]
fn drive_letter(path: &Path) -> Option<u8> {
    use std::path::{Component, Prefix};

    match path.components().next()? {
        Component::Prefix(prefix) => match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => Some(letter),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(not(windows))]
fn is_remote_drive(_path: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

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
        let path = target.join("test-data").join("vethal-data-dir").join(name);
        std::path::absolute(path).expect("test directory path is absolute")
    }

    fn env_os(path: &Path) -> &OsStr {
        path.as_os_str()
    }

    fn canonical(path: &Path) -> PathBuf {
        fs::canonicalize(path).expect("canonical path")
    }

    #[cfg(windows)]
    fn create_dir_symlink_or_skip(target: &Path, link: &Path) -> bool {
        match std::os::windows::fs::symlink_dir(target, link) {
            Ok(()) => true,
            Err(error)
                if error.kind() == io::ErrorKind::PermissionDenied
                    || error.raw_os_error() == Some(1314) =>
            {
                eprintln!(
                    "skipping symlink test: Windows denied directory symlink creation: {error}"
                );
                false
            }
            Err(error) => panic!("failed to create directory symlink: {error}"),
        }
    }

    fn relative_path(from: &Path, to: &Path) -> PathBuf {
        let from = std::path::absolute(from).expect("absolute base path");
        let to = std::path::absolute(to).expect("absolute target path");
        let from_components: Vec<_> = from.components().collect();
        let to_components: Vec<_> = to.components().collect();
        let common = from_components
            .iter()
            .zip(&to_components)
            .take_while(|(a, b)| a == b)
            .count();

        let mut relative = PathBuf::new();
        for _ in common..from_components.len() {
            relative.push("..");
        }
        for component in &to_components[common..] {
            relative.push(component.as_os_str());
        }
        relative
    }

    #[test]
    fn command_line_data_dir_wins_over_env_and_default() {
        let cli = TestDir::new("precedence-cli");
        let env = TestDir::new("precedence-env");
        let default = TestDir::new("precedence-default");

        let resolved = resolve_data_dir_with(
            Some(cli.path()),
            Some(env_os(env.path())),
            Some(default.path()),
            &|_| false,
        )
        .expect("resolve with all sources present");

        assert_eq!(resolved, canonical(cli.path()));
        assert!(!default.path().join("vethal").exists());
    }

    #[test]
    fn env_data_dir_wins_over_default() {
        let env = TestDir::new("env-over-default");
        let default = TestDir::new("env-over-default-base");

        let resolved = resolve_data_dir_with(
            None,
            Some(env_os(env.path())),
            Some(default.path()),
            &|_| false,
        )
        .expect("resolve from env");

        assert_eq!(resolved, canonical(env.path()));
        assert!(!default.path().join("vethal").exists());
    }

    #[test]
    fn default_data_dir_is_created_when_env_is_missing() {
        let base = TestDir::new("default-create");
        let expected = base.path().join("vethal");

        let resolved = resolve_data_dir_with(None, None, Some(base.path()), &|_| false)
            .expect("create default data directory");

        assert_eq!(resolved, canonical(&expected));
        assert!(expected.is_dir());
    }

    #[test]
    fn default_data_dir_is_created_when_env_is_empty() {
        let base = TestDir::new("default-empty-env");
        let expected = base.path().join("vethal");

        let resolved =
            resolve_data_dir_with(None, Some(OsStr::new("")), Some(base.path()), &|_| false)
                .expect("create default data directory");

        assert_eq!(resolved, canonical(&expected));
        assert!(expected.is_dir());
    }

    #[test]
    fn default_data_dir_reuses_existing_directory() {
        let base = TestDir::new("default-existing");
        let expected = base.path().join("vethal");
        fs::create_dir(&expected).expect("create existing default directory");

        let resolved = resolve_data_dir_with(None, None, Some(base.path()), &|_| false)
            .expect("reuse default data directory");

        assert_eq!(resolved, canonical(&expected));
    }

    #[test]
    fn default_data_dir_requires_existing_parent() {
        let base = TestDir::new("default-missing-parent");
        let missing_parent = base.path().join("missing-parent");
        let expected = missing_parent.join("vethal");

        let error = resolve_data_dir_with(None, None, Some(&missing_parent), &|_| false)
            .expect_err("default data directory must not create its parent");

        assert!(matches!(error, DataDirError::Missing(path) if path == expected));
        assert!(!missing_parent.exists());
    }

    #[test]
    fn default_data_dir_is_unavailable_without_os_base() {
        let error = resolve_data_dir_with(None, None, None, &|_| false)
            .expect_err("missing OS default is an error");

        assert!(matches!(error, DataDirError::OsDataDirUnavailable));
    }

    #[test]
    fn default_data_dir_is_rejected_on_remote_drive() {
        let base = TestDir::new("default-remote");
        let expected = base.path().join("vethal");

        let error = resolve_data_dir_with(None, None, Some(base.path()), &|_| true)
            .expect_err("default data directory must reject remote drives");

        assert!(matches!(error, DataDirError::NetworkDrive(path) if path == expected));
        assert!(!expected.exists());
    }

    #[test]
    fn missing_cli_data_dir_errors_without_falling_back() {
        let base = TestDir::new("missing-cli");
        let missing = base.path().join("missing");
        let env = TestDir::new("missing-cli-env");
        let default = TestDir::new("missing-cli-default");

        let error = resolve_data_dir_with(
            Some(&missing),
            Some(env_os(env.path())),
            Some(default.path()),
            &|_| false,
        )
        .expect_err("missing --data-dir must not fall back");

        assert!(matches!(error, DataDirError::Missing(path) if path == missing));
        assert!(!default.path().join("vethal").exists());
    }

    #[test]
    fn missing_env_data_dir_errors_without_falling_back() {
        let base = TestDir::new("missing-env");
        let missing = base.path().join("missing");
        let default = TestDir::new("missing-env-default");

        let error =
            resolve_data_dir_with(None, Some(env_os(&missing)), Some(default.path()), &|_| {
                false
            })
            .expect_err("missing VETHAL_DATA_DIR must not fall back");

        assert!(matches!(error, DataDirError::Missing(path) if path == missing));
        assert!(!default.path().join("vethal").exists());
    }

    #[test]
    fn path_that_is_a_file_is_not_a_directory() {
        let base = TestDir::new("not-directory");
        let file = base.path().join("data-file");
        fs::write(&file, b"not a directory").expect("create file");

        let error = resolve_data_dir_with(Some(&file), None, None, &|_| false)
            .expect_err("file path must be rejected");

        assert!(matches!(error, DataDirError::NotDirectory(path) if path == file));
    }

    #[test]
    fn relative_cli_data_dir_is_resolved_to_absolute_path() {
        let base = TestDir::new("relative-cli");
        let data = base.path().join("data");
        fs::create_dir(&data).expect("create relative data directory");
        let cwd = std::env::current_dir().expect("current directory");
        let relative = relative_path(&cwd, &data);

        let resolved = resolve_data_dir_with(Some(&relative), None, None, &|_| false)
            .expect("resolve relative --data-dir");

        assert!(resolved.is_absolute());
        assert_eq!(resolved, canonical(&data));
    }

    #[test]
    fn relative_env_data_dir_is_resolved_to_absolute_path() {
        let base = TestDir::new("relative-env");
        let data = base.path().join("data");
        fs::create_dir(&data).expect("create relative data directory");
        let cwd = std::env::current_dir().expect("current directory");
        let relative = relative_path(&cwd, &data);

        let resolved = resolve_data_dir_with(None, Some(env_os(&relative)), None, &|_| false)
            .expect("resolve relative VETHAL_DATA_DIR");

        assert!(resolved.is_absolute());
        assert_eq!(resolved, canonical(&data));
    }

    #[test]
    fn unc_paths_are_rejected_as_network_drives() {
        let unc_paths = [
            Path::new(r"\\fileserver\share\vethal"),
            Path::new("//fileserver/share/vethal"),
            Path::new(r"\\?\UNC\fileserver\share\vethal"),
        ];

        for path in unc_paths {
            let error = resolve_data_dir_with(Some(path), None, None, &|_| false)
                .expect_err("UNC path must be rejected");

            assert!(matches!(error, DataDirError::NetworkDrive(rejected) if rejected == path));
        }
    }

    #[test]
    fn device_path_syntax_is_rejected_as_unsupported() {
        let device_paths = [
            Path::new(r"\\.\C:\vethal"),
            Path::new(r"\\?\Volume{00000000-0000-0000-0000-000000000000}\vethal"),
            Path::new(r"\\?\GLOBALROOT\Device\HarddiskVolume1\vethal"),
        ];

        for path in device_paths {
            let error = resolve_data_dir_with(Some(path), None, None, &|_| false)
                .expect_err("device path syntax must be rejected");

            assert!(matches!(error, DataDirError::Unsupported(rejected) if rejected == path));
        }
    }

    #[cfg(windows)]
    #[test]
    fn explicit_symlink_to_remote_target_is_rejected() {
        let base = TestDir::new("symlink-remote");
        let target = base.path().join("target");
        let link = base.path().join("link");
        fs::create_dir(&target).expect("create target directory");
        if !create_dir_symlink_or_skip(&target, &link) {
            return;
        }
        let resolved_target = canonical(&target);
        let probe = |path: &Path| path == resolved_target;

        let error = resolve_data_dir_with(Some(&link), None, None, &probe)
            .expect_err("symlink to remote target must be rejected");

        assert!(matches!(error, DataDirError::NetworkDrive(path) if path == resolved_target));
    }

    #[cfg(windows)]
    #[test]
    fn explicit_symlink_to_local_target_is_accepted() {
        let base = TestDir::new("symlink-local");
        let target = base.path().join("target");
        let link = base.path().join("link");
        fs::create_dir(&target).expect("create target directory");
        if !create_dir_symlink_or_skip(&target, &link) {
            return;
        }

        let resolved = resolve_data_dir_with(Some(&link), None, None, &|_| false)
            .expect("symlink to local target is accepted");

        assert_eq!(resolved, canonical(&target));
    }

    #[cfg(windows)]
    #[test]
    fn default_existing_symlink_to_local_target_returns_resolved_target() {
        let base = TestDir::new("default-existing-symlink-local");
        let target = base.path().join("target");
        let linked_default = base.path().join("vethal");
        fs::create_dir(&target).expect("create target directory");
        if !create_dir_symlink_or_skip(&target, &linked_default) {
            return;
        }

        let resolved = resolve_data_dir_with(None, None, Some(base.path()), &|_| false)
            .expect("default symlink to local target is accepted");

        assert_eq!(resolved, canonical(&target));
    }

    #[cfg(windows)]
    #[test]
    fn default_parent_symlink_to_remote_target_is_rejected_before_creation() {
        let base = TestDir::new("default-parent-symlink-remote");
        let real_parent = base.path().join("real-parent");
        let linked_parent = base.path().join("linked-parent");
        fs::create_dir(&real_parent).expect("create real parent directory");
        if !create_dir_symlink_or_skip(&real_parent, &linked_parent) {
            return;
        }
        let resolved_parent = canonical(&real_parent);
        let probe = |path: &Path| path == resolved_parent;

        let error = resolve_data_dir_with(None, None, Some(&linked_parent), &probe)
            .expect_err("default parent symlink to remote target must be rejected");

        assert!(matches!(error, DataDirError::NetworkDrive(path) if path == resolved_parent));
        assert!(!real_parent.join("vethal").exists());
    }

    #[cfg(windows)]
    #[test]
    fn default_existing_symlink_to_remote_target_is_rejected() {
        let base = TestDir::new("default-existing-symlink-remote");
        let target = base.path().join("target");
        let linked_default = base.path().join("vethal");
        fs::create_dir(&target).expect("create target directory");
        if !create_dir_symlink_or_skip(&target, &linked_default) {
            return;
        }
        let resolved_target = canonical(&target);
        let probe = |path: &Path| path == resolved_target;

        let error = resolve_data_dir_with(None, None, Some(base.path()), &probe)
            .expect_err("existing default symlink to remote target must be rejected");

        assert!(matches!(error, DataDirError::NetworkDrive(path) if path == resolved_target));
    }

    #[cfg(windows)]
    #[test]
    fn already_existing_default_link_to_remote_target_is_rejected() {
        let base = TestDir::new("already-exists-remote");
        let target = base.path().join("target");
        let default_dir = base.path().join("vethal");
        fs::create_dir(&target).expect("create target directory");
        if !create_dir_symlink_or_skip(&target, &default_dir) {
            return;
        }
        let resolved_parent = canonical(base.path());
        let resolved_target = canonical(&target);
        let probe = |path: &Path| path == resolved_target;

        let error = create_default_dir(&resolved_parent, &probe)
            .expect_err("AlreadyExists link to remote target must be rejected");

        assert!(matches!(error, DataDirError::NetworkDrive(path) if path == resolved_target));
    }

    #[cfg(windows)]
    #[test]
    fn non_unicode_env_value_is_not_dropped() {
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;

        let base = TestDir::new("non-unicode-env");
        let invalid = OsString::from_wide(&[0xD800]);
        let expected =
            std::path::absolute(PathBuf::from(&invalid)).expect("absolute invalid env path");

        let result =
            resolve_data_dir_with(None, Some(invalid.as_os_str()), Some(base.path()), &|_| {
                false
            });

        assert!(
            matches!(&result, Err(DataDirError::Missing(path)) if path == &expected),
            "non-Unicode env must be treated as an explicit missing path: {result:?}"
        );
        assert!(!base.path().join("vethal").exists());
    }

    #[test]
    fn simulated_remote_drive_is_rejected_before_existence_check() {
        let base = TestDir::new("remote-drive");
        let missing = base.path().join("missing");

        let error = resolve_data_dir_with(Some(&missing), None, None, &|_| true)
            .expect_err("remote drive path must be rejected");

        assert!(matches!(error, DataDirError::NetworkDrive(path) if path == missing));
    }

    #[test]
    fn public_resolver_rejects_unc_data_dir() {
        let unc = Path::new(r"\\fileserver\share\vethal");

        let error = resolve_data_dir(Some(unc), None).expect_err("UNC path must be rejected");

        assert!(matches!(error, DataDirError::NetworkDrive(path) if path == unc));
    }

    #[test]
    fn public_resolver_accepts_existing_local_directory() {
        let dir = TestDir::new("public-local");

        let resolved =
            resolve_data_dir(Some(dir.path()), None).expect("existing local directory is accepted");

        assert_eq!(resolved, canonical(dir.path()));
    }

    #[test]
    fn error_messages_are_clear() {
        let path = Path::new("vethal-data");

        assert_eq!(
            DataDirError::Missing(path.to_path_buf()).to_string(),
            "data directory does not exist: vethal-data"
        );
        assert_eq!(
            DataDirError::NotDirectory(path.to_path_buf()).to_string(),
            "data directory path is not a directory: vethal-data"
        );
        assert_eq!(
            DataDirError::NetworkDrive(path.to_path_buf()).to_string(),
            "data directory cannot be on a network drive: vethal-data"
        );
        assert_eq!(
            DataDirError::Unsupported(path.to_path_buf()).to_string(),
            "unsupported data directory path: vethal-data"
        );
        assert_eq!(
            DataDirError::OsDataDirUnavailable.to_string(),
            "could not determine the OS local data directory"
        );
        let io_error = DataDirError::Io {
            path: path.to_path_buf(),
            source: io::Error::new(io::ErrorKind::PermissionDenied, "denied"),
        };
        assert_eq!(
            io_error.to_string(),
            "failed to access data directory vethal-data: denied"
        );
    }
}
