//! Project path normalization and deterministic Project Key derivation.

use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

const PROJECT_KEY_LEN: usize = 16;
const DIGEST_BYTES_FOR_KEY: usize = PROJECT_KEY_LEN / 2;
const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

/// Normalizes a canonical project path into the string form used for Project Keys.
///
/// The input must already be canonical: absolute, with `.`/`..` segments and
/// symlinks/junctions resolved (see [`canonical_project_path`]). This pure
/// helper strips a Windows extended-length `\\?\` prefix (turning an extended
/// UNC path back into `\\server\share`), converts separators to `/`, removes a
/// trailing slash except for roots such as `D:/`, and lowercases the path on
/// Windows.
pub fn normalize_project_path(path: &Path) -> String {
    let raw = path.as_os_str().to_string_lossy();
    let mut normalized = strip_extended_prefix(&raw).replace('\\', "/");

    while normalized.len() > 1 && normalized.ends_with('/') {
        let trimmed_len = normalized.len() - 1;
        if is_root(&normalized[..trimmed_len]) {
            break;
        }
        normalized.truncate(trimmed_len);
    }

    if cfg!(windows) {
        normalized = normalized.to_lowercase();
    }

    normalized
}

fn strip_extended_prefix(path: &str) -> String {
    let Some(rest) = path.strip_prefix(r"\\?\") else {
        return path.to_owned();
    };

    if rest
        .as_bytes()
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"UNC\\"))
    {
        return format!(r"\\{}", &rest[4..]);
    }

    rest.to_owned()
}

fn is_root(path: &str) -> bool {
    if path == "/" {
        return true;
    }

    let bytes = path.as_bytes();
    bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Canonicalizes a project path on disk before Project Key derivation.
///
/// Resolves relative paths, `.`/`..` segments, symlinks and junctions. This is
/// a filesystem boundary only; it does not perform Git discovery or resolve
/// worktrees to a Main Copy.
pub fn canonical_project_path(path: &Path) -> io::Result<PathBuf> {
    std::fs::canonicalize(path)
}

/// Canonicalizes a project path on disk and derives its Project Key.
///
/// Use this for raw filesystem paths. Call [`project_key_from_canonical_path`]
/// directly only when the path is already canonical.
pub fn project_key_for_path(path: &Path) -> io::Result<String> {
    canonical_project_path(path).map(|canonical| project_key_from_canonical_path(&canonical))
}

/// Derives the deterministic Project Key for a project's canonical Main Copy path.
///
/// The input must already be canonical (see [`canonical_project_path`]). The key
/// is the first 16 lowercase hexadecimal characters of the SHA-256 digest of the
/// normalized path. Different Windows spellings of the same canonical path
/// produce the same key.
pub fn project_key_from_canonical_path(canonical_path: &Path) -> String {
    let normalized = normalize_project_path(canonical_path);
    let digest = Sha256::digest(normalized.as_bytes());

    let mut key = String::with_capacity(PROJECT_KEY_LEN);
    for &byte in digest.iter().take(DIGEST_BYTES_FOR_KEY) {
        key.push(HEX_DIGITS[usize::from(byte >> 4)] as char);
        key.push(HEX_DIGITS[usize::from(byte & 0x0f)] as char);
    }
    key
}

/// Short name for [`project_key_from_canonical_path`].
pub fn project_key(canonical_path: &Path) -> String {
    project_key_from_canonical_path(canonical_path)
}

/// Returns the directory holding one Project's Index: `<data_dir>/<project_key>`.
pub fn index_dir(data_dir: &Path, project_key: &str) -> PathBuf {
    data_dir.join(project_key)
}

/// Longer alias for [`index_dir`].
pub fn project_index_dir(data_dir: &Path, project_key: &str) -> PathBuf {
    index_dir(data_dir, project_key)
}

/// Returns the path of the OS sync lock for one Project's Index directory.
pub fn sync_lock_path(project_dir: &Path) -> PathBuf {
    project_dir.join("sync.lock")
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
        let path = target
            .join("test-data")
            .join("vethal-core-paths")
            .join(name);
        std::path::absolute(path).expect("test directory path is absolute")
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
    fn project_key_for_path_canonicalizes_relative_and_parent_segments() {
        let base = TestDir::new("relative-and-dotdot");
        let project = base.path().join("project");
        let child = project.join("child");
        fs::create_dir_all(&child).expect("create project directory");

        let expected = project_key_for_path(&project).expect("key for absolute project path");
        let cwd = std::env::current_dir().expect("current directory");
        let relative = relative_path(&cwd, &project);

        assert_eq!(
            project_key_for_path(&relative).expect("key for relative project path"),
            expected
        );
        assert_eq!(
            project_key_for_path(&child.join("..")).expect("key for path with parent segment"),
            expected
        );
    }

    #[cfg(windows)]
    #[test]
    fn project_key_for_path_resolves_symlink() {
        let base = TestDir::new("symlink");
        let project = base.path().join("project");
        let link = base.path().join("link");
        fs::create_dir(&project).expect("create project directory");
        if !create_dir_symlink_or_skip(&project, &link) {
            return;
        }

        assert_eq!(
            project_key_for_path(&link).expect("key for symlink path"),
            project_key_for_path(&project).expect("key for target path")
        );
    }

    #[test]
    fn project_key_for_path_reports_missing_path() {
        let base = TestDir::new("missing");
        let missing = base.path().join("missing");

        let error = project_key_for_path(&missing).expect_err("missing path must fail");

        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }

    #[cfg(windows)]
    #[test]
    fn windows_path_spellings_share_one_project_key() {
        let paths = [
            r"\\?\D:\Projects\Vethal",
            r"d:/projects/vethal/",
            r"D:\Projects\Vethal",
        ];

        let keys: Vec<_> = paths
            .iter()
            .map(|path| project_key(Path::new(path)))
            .collect();

        assert_eq!(keys, vec!["df0e8a4ffea0a4e4"; 3]);
        for key in keys {
            assert_eq!(key.len(), 16);
            assert!(
                key.chars()
                    .all(|ch| ch.is_ascii_digit() || ('a'..='f').contains(&ch))
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn normalize_project_path_handles_prefixes_slashes_and_case() {
        assert_eq!(
            normalize_project_path(Path::new(r"\\?\D:\Projects\Vethal")),
            "d:/projects/vethal"
        );
        assert_eq!(
            normalize_project_path(Path::new(r"D:\Projects\Vethal\")),
            "d:/projects/vethal"
        );
        assert_eq!(normalize_project_path(Path::new(r"D:\")), "d:/");
        assert_eq!(normalize_project_path(Path::new(r"\\?\D:\")), "d:/");
        assert_eq!(
            normalize_project_path(Path::new(r"\\?\UNC\FileServer\Share\Project")),
            "//fileserver/share/project"
        );
        assert_eq!(
            normalize_project_path(Path::new("//FileServer/Share/Project/")),
            "//fileserver/share/project"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn normalize_project_path_strips_trailing_slash_and_keeps_root() {
        assert_eq!(
            normalize_project_path(Path::new("/Projects/Vethal/")),
            "/Projects/Vethal"
        );
        assert_eq!(normalize_project_path(Path::new("/")), "/");
    }

    #[test]
    fn project_key_matches_known_digest_prefix() {
        #[cfg(windows)]
        {
            let path = Path::new(r"D:\Projects\Vethal");
            assert_eq!(project_key(path), "df0e8a4ffea0a4e4");
            assert_eq!(project_key_from_canonical_path(path), "df0e8a4ffea0a4e4");
        }

        #[cfg(not(windows))]
        {
            let key = project_key(Path::new("/projects/vethal"));
            assert_eq!(key.len(), PROJECT_KEY_LEN);
            assert!(
                key.chars()
                    .all(|ch| ch.is_ascii_digit() || ('a'..='f').contains(&ch))
            );
        }
    }

    #[test]
    fn different_project_paths_have_different_keys() {
        let first = project_key(Path::new("/projects/vethal"));
        let second = project_key(Path::new("/projects/other"));

        assert_ne!(first, second);
    }

    #[test]
    fn index_dir_and_sync_lock_path_follow_data_dir_layout() {
        let data_dir = Path::new("data");
        let key = "0123456789abcdef";

        let expected_project_dir = data_dir.join(key);

        assert_eq!(index_dir(data_dir, key), expected_project_dir);
        assert_eq!(project_index_dir(data_dir, key), expected_project_dir);
        assert_eq!(
            sync_lock_path(&expected_project_dir),
            expected_project_dir.join("sync.lock")
        );
    }
}
