//! Project path normalization and deterministic Project Key derivation.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

const PROJECT_KEY_LEN: usize = 16;
const DIGEST_BYTES_FOR_KEY: usize = PROJECT_KEY_LEN / 2;
const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

/// Normalizes a project path into the canonical string form used for Project Keys.
///
/// This strips a Windows extended-length `\\?\` prefix (turning an extended UNC
/// path back into `\\server\share`), converts separators to `/`, removes a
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

/// Derives the deterministic Project Key for a project's Main Copy path.
///
/// The key is the first 16 lowercase hexadecimal characters of the SHA-256
/// digest of the normalized path. Different Windows spellings of the same path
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
