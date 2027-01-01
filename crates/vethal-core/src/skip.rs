//! Pure file skip policy: path-based exclusions and content validation.

/// Maximum file size accepted for indexing (512 KiB).
pub const MAX_INDEXABLE_BYTES: u64 = 512 * 1024;

/// Number of leading bytes checked for a NUL byte when detecting binary files.
pub const BINARY_PROBE_BYTES: usize = 8 * 1024;

/// Machine-readable reason why a file was excluded from the index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    GitIgnored,
    NestedWorktree,
    Secret,
    Lockfile,
    Minified,
    TooLarge,
    Binary,
    InvalidUtf8,
}

impl SkipReason {
    /// Stable snake_case code for JSON responses.
    pub fn code(self) -> &'static str {
        match self {
            Self::GitIgnored => "gitignored",
            Self::NestedWorktree => "nested_worktree",
            Self::Secret => "secret",
            Self::Lockfile => "lockfile",
            Self::Minified => "minified",
            Self::TooLarge => "too_large",
            Self::Binary => "binary",
            Self::InvalidUtf8 => "invalid_utf8",
        }
    }

    /// Plain-language explanation for `file_outline` and `doctor`.
    pub fn message(self) -> &'static str {
        match self {
            Self::GitIgnored => "file is ignored by .gitignore",
            Self::NestedWorktree => "file is inside a nested Git worktree",
            Self::Secret => "file matches a secret-protection rule",
            Self::Lockfile => "file is a dependency lockfile",
            Self::Minified => "file is a minified bundle or source map",
            Self::TooLarge => "file is larger than 512 KiB",
            Self::Binary => "file contains a NUL byte in its first 8 KiB",
            Self::InvalidUtf8 => "file is not valid UTF-8",
        }
    }
}

/// Fast path-only skip check for secrets, lockfiles, and minified files.
pub fn check_path(rel_path: &str) -> Option<SkipReason> {
    let basename = rel_path.rsplit(['/', '\\']).next().unwrap_or("");
    let name = basename.to_ascii_lowercase();
    if is_secret(&name) {
        Some(SkipReason::Secret)
    } else if is_lockfile(&name) {
        Some(SkipReason::Lockfile)
    } else if is_minified(&name) {
        Some(SkipReason::Minified)
    } else {
        None
    }
}

fn is_lockfile(name: &str) -> bool {
    const LOCKFILES: [&str; 14] = [
        "cargo.lock",
        "package-lock.json",
        "pnpm-lock.yaml",
        "yarn.lock",
        "bun.lock",
        "bun.lockb",
        "poetry.lock",
        "uv.lock",
        "pipfile.lock",
        "go.sum",
        "packages.lock.json",
        "gemfile.lock",
        "composer.lock",
        "flake.lock",
    ];
    LOCKFILES.contains(&name)
}

fn is_minified(name: &str) -> bool {
    const MINIFIED_SUFFIXES: [&str; 6] = [
        ".min.js",
        ".min.css",
        ".min.mjs",
        ".bundle.js",
        ".js.map",
        ".css.map",
    ];
    MINIFIED_SUFFIXES
        .iter()
        .any(|suffix| name.ends_with(suffix))
}

fn is_secret(name: &str) -> bool {
    const SECRET_EXTENSIONS: [&str; 6] = [".pem", ".key", ".p12", ".pfx", ".jks", ".keystore"];
    const KEY_STEMS: [&str; 3] = ["id_rsa", "id_ed25519", "id_ecdsa"];
    const SECRET_DOTFILES: [&str; 4] = [".npmrc", ".pypirc", ".netrc", ".htpasswd"];
    const ENV_ALLOWLIST: [&str; 3] = [".env.example", ".env.sample", ".env.template"];
    const APPSETTINGS_ALLOWLIST: [&str; 3] = [
        "appsettings.example.json",
        "appsettings.sample.json",
        "appsettings.template.json",
    ];

    if name == ".env" {
        return true;
    }
    if name.starts_with(".env.") && !ENV_ALLOWLIST.contains(&name) {
        return true;
    }
    if SECRET_EXTENSIONS
        .iter()
        .any(|extension| name.ends_with(extension))
    {
        return true;
    }
    if KEY_STEMS.iter().any(|stem| {
        name == *stem
            || name
                .strip_prefix(stem)
                .is_some_and(|rest| rest.starts_with('.'))
    }) {
        return true;
    }
    if name.starts_with("credentials") && name.ends_with(".json") {
        return true;
    }
    if name
        .strip_suffix(".json")
        .is_some_and(|stem| stem.contains("secret"))
    {
        return true;
    }
    if name
        .strip_prefix("appsettings.")
        .is_some_and(|rest| rest.ends_with(".json"))
        && !APPSETTINGS_ALLOWLIST.contains(&name)
    {
        return true;
    }
    SECRET_DOTFILES.contains(&name)
}

/// Content skip check for size, NUL bytes, and UTF-8 validity.
///
/// Checks run in a fixed order: files over [`MAX_INDEXABLE_BYTES`] are
/// `TooLarge`, then a NUL byte within the first [`BINARY_PROBE_BYTES`] is
/// `Binary`, then invalid UTF-8 is `InvalidUtf8`. Valid bytes are returned
/// unchanged as `&str`.
pub fn validate_content(bytes: &[u8]) -> Result<&str, SkipReason> {
    if bytes.len() as u64 > MAX_INDEXABLE_BYTES {
        return Err(SkipReason::TooLarge);
    }
    let probe_len = bytes.len().min(BINARY_PROBE_BYTES);
    if bytes[..probe_len].contains(&0) {
        return Err(SkipReason::Binary);
    }
    std::str::from_utf8(bytes).map_err(|_| SkipReason::InvalidUtf8)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_REASONS: [SkipReason; 8] = [
        SkipReason::GitIgnored,
        SkipReason::NestedWorktree,
        SkipReason::Secret,
        SkipReason::Lockfile,
        SkipReason::Minified,
        SkipReason::TooLarge,
        SkipReason::Binary,
        SkipReason::InvalidUtf8,
    ];

    #[test]
    fn constants_match_the_policy_limits() {
        assert_eq!(MAX_INDEXABLE_BYTES, 524_288);
        assert_eq!(BINARY_PROBE_BYTES, 8_192);
    }

    #[test]
    fn reason_codes_are_stable_snake_case() {
        let expected = [
            (SkipReason::GitIgnored, "gitignored"),
            (SkipReason::NestedWorktree, "nested_worktree"),
            (SkipReason::Secret, "secret"),
            (SkipReason::Lockfile, "lockfile"),
            (SkipReason::Minified, "minified"),
            (SkipReason::TooLarge, "too_large"),
            (SkipReason::Binary, "binary"),
            (SkipReason::InvalidUtf8, "invalid_utf8"),
        ];
        for (reason, code) in expected {
            assert_eq!(reason.code(), code);
        }
    }

    #[test]
    fn every_reason_has_a_nonempty_plain_message() {
        for reason in ALL_REASONS {
            let message = reason.message();
            assert!(!message.is_empty(), "{reason:?} has an empty message");
            assert_ne!(message, reason.code());
        }
    }

    #[test]
    fn secret_files_are_skipped() {
        let secret_paths = [
            // Acceptance criteria examples.
            ".env",
            ".env.local",
            "certs/server.pem",
            "config/credentials.prod.json",
            "appsettings.Production.json",
            "keys/id_ed25519",
            // Environment files.
            ".env.production",
            "nested/dir/.env.staging",
            // Certificate and key containers.
            "tls/cert.pem",
            "tls/private.key",
            "certs/bundle.p12",
            "certs/bundle.pfx",
            "java/app.jks",
            "java/release.keystore",
            // SSH key pairs.
            "keys/id_rsa",
            "keys/id_rsa.pub",
            "keys/id_ed25519.pub",
            "keys/id_ecdsa",
            "keys/id_ecdsa.pub",
            // Credential and secret JSON files.
            "credentials.json",
            "config/credentials.json",
            "config/credentials.dev.json",
            "secret.json",
            "config/client_secret.json",
            "config/my-secret-settings.json",
            // ASP.NET environment settings.
            "appsettings.Development.json",
            "web/appsettings.Staging.json",
            // Dotfile credentials.
            ".npmrc",
            ".pypirc",
            ".netrc",
            ".htpasswd",
            "home/.netrc",
        ];
        for path in secret_paths {
            assert_eq!(
                check_path(path),
                Some(SkipReason::Secret),
                "expected secret skip for {path}"
            );
        }
    }

    #[test]
    fn secret_matching_is_case_insensitive_and_uses_both_path_separators() {
        let secret_paths = [
            ".ENV",
            ".Env.Production",
            "SECRET_KEY.PEM",
            "KEYS/ID_RSA.PUB",
            "Keys/Id_Ed25519",
            "CONFIG/CREDENTIALS.PROD.JSON",
            "CONFIG/CLIENT_SECRET.JSON",
            "APPSETTINGS.PRODUCTION.JSON",
            "java/APP.JKS",
            ".NPMRC",
            "certs\\server.pem",
            "config\\credentials.prod.json",
            "keys\\id_ed25519",
            "mixed\\dir/.env.local",
        ];
        for path in secret_paths {
            assert_eq!(
                check_path(path),
                Some(SkipReason::Secret),
                "expected secret skip for {path}"
            );
        }
    }

    #[test]
    fn secret_matching_checks_only_the_basename() {
        let non_secret_paths = [
            "secrets/README.md",
            "credentials/notes.txt",
            "keys/config.yaml",
            "src/id_rsa_backup.rs",
            "certs/README.md",
        ];
        for path in non_secret_paths {
            assert_eq!(check_path(path), None, "{path} is not a secret basename");
        }
    }

    #[test]
    fn template_allowlisted_files_are_not_skipped() {
        let allowed_paths = [
            ".env.example",
            ".env.sample",
            ".env.template",
            "config/.env.example",
            "appsettings.Example.json",
            "config/appsettings.Sample.json",
            "appsettings.Template.json",
            "src/main.rs",
            // Allowlist matching is case-insensitive too.
            ".ENV.EXAMPLE",
            "appsettings.EXAMPLE.json",
        ];
        for path in allowed_paths {
            assert_eq!(check_path(path), None, "{path} should be allowed");
        }
    }

    #[test]
    fn allowlist_exceptions_are_exact_and_do_not_shadow_other_variants() {
        let secret_paths = [
            ".env.example.local",
            ".env.production.example",
            "config/.env.example.bak",
            "appsettings.Example.Production.json",
            "appsettings.Production.template.json",
            "appsettings.secret.json",
        ];
        for path in secret_paths {
            assert_eq!(
                check_path(path),
                Some(SkipReason::Secret),
                "{path} should still be treated as secret"
            );
        }
    }

    #[test]
    fn overlapping_secret_patterns_still_report_secret() {
        let secret_paths = [
            "credentials.secret.json",
            "config/credentials-prod.secret.json",
            "appsettings.secret.json",
        ];
        for path in secret_paths {
            assert_eq!(check_path(path), Some(SkipReason::Secret), "{path}");
        }
    }

    #[test]
    fn appsettings_without_a_profile_segment_does_not_match_the_wildcard() {
        assert_eq!(check_path("appsettings.json"), None);
        assert_eq!(check_path("config/appsettings.json"), None);
    }

    #[test]
    fn lockfiles_are_skipped() {
        let lockfile_paths = [
            "Cargo.lock",
            "package-lock.json",
            "pnpm-lock.yaml",
            "yarn.lock",
            "bun.lock",
            "bun.lockb",
            "poetry.lock",
            "uv.lock",
            "Pipfile.lock",
            "go.sum",
            "packages.lock.json",
            "Gemfile.lock",
            "composer.lock",
            "flake.lock",
            "crates/app/Cargo.lock",
            "nested\\dir\\yarn.lock",
            "CARGO.LOCK",
            "config/Package-Lock.JSON",
            "tools/PIPFILE.LOCK",
        ];
        for path in lockfile_paths {
            assert_eq!(
                check_path(path),
                Some(SkipReason::Lockfile),
                "expected lockfile skip for {path}"
            );
        }
    }

    #[test]
    fn minified_bundles_and_source_maps_are_skipped() {
        let minified_paths = [
            "dist/app.min.js",
            "dist/app.min.css",
            "dist/app.min.mjs",
            "dist/app.bundle.js",
            "dist/app.js.map",
            "dist/app.css.map",
            "web/static/vendor.min.js",
            "static\\site.css.map",
            "APP.MIN.JS",
            "dist/App.Bundle.JS",
        ];
        for path in minified_paths {
            assert_eq!(
                check_path(path),
                Some(SkipReason::Minified),
                "expected minified skip for {path}"
            );
        }
    }

    #[test]
    fn lockfile_and_minified_rules_do_not_overmatch() {
        let non_skipped_paths = [
            "Cargo.lock.bak",
            "config/yarn.lock.old",
            "package-lock.yaml",
            "my-package-lock.json",
            "go.sum.txt",
            "dist/app.min.jsx",
            "dist/app.min.ts",
            "dist/app.js.map.txt",
            "dist/app.css",
            "dist/min.js",
            "dist/bundle.js",
            "lockfiles/README.md",
        ];
        for path in non_skipped_paths {
            assert_eq!(check_path(path), None, "{path} should not match");
        }
    }

    #[test]
    fn content_at_or_below_the_size_limit_is_accepted() {
        assert_eq!(validate_content(b""), Ok(""));
        assert_eq!(
            validate_content(b"fn main() {}\r\n"),
            Ok("fn main() {}\r\n")
        );

        let at_limit = vec![b'a'; 524_288];
        let text = validate_content(&at_limit).expect("exactly 512 KiB is allowed");
        assert_eq!(text.len(), 524_288);
        assert!(text.bytes().all(|byte| byte == b'a'));

        let mut multibyte_at_limit = vec![b'a'; 524_286];
        multibyte_at_limit.extend_from_slice("é".as_bytes());
        assert_eq!(multibyte_at_limit.len(), 524_288);
        let text = validate_content(&multibyte_at_limit).expect("exact UTF-8 limit is allowed");
        assert_eq!(text.len(), 524_288);
        assert!(text.ends_with('é'));
    }

    #[test]
    fn content_over_the_size_limit_is_too_large() {
        let over_limit = vec![b'a'; 524_289];
        assert_eq!(validate_content(&over_limit), Err(SkipReason::TooLarge));

        let mut multibyte_over_limit = vec![b'a'; 524_287];
        multibyte_over_limit.extend_from_slice("é".as_bytes());
        assert_eq!(multibyte_over_limit.len(), 524_289);
        assert_eq!(
            validate_content(&multibyte_over_limit),
            Err(SkipReason::TooLarge)
        );
    }

    #[test]
    fn nul_byte_within_the_probe_is_binary() {
        assert_eq!(validate_content(b"\0"), Err(SkipReason::Binary));
        assert_eq!(
            validate_content(b"visible\0hidden"),
            Err(SkipReason::Binary)
        );

        let mut nul_at_last_probed_byte = vec![b'a'; 8_192];
        nul_at_last_probed_byte[8_191] = 0;
        assert_eq!(
            validate_content(&nul_at_last_probed_byte),
            Err(SkipReason::Binary)
        );
    }

    #[test]
    fn nul_byte_beyond_the_probe_is_accepted() {
        let mut nul_at_8192 = vec![b'a'; 8_193];
        nul_at_8192[8_192] = 0;
        let text = validate_content(&nul_at_8192).expect("index 8192 is beyond the 8 KiB probe");
        assert_eq!(text.len(), 8_193);
        assert_eq!(text.as_bytes()[8_192], 0);

        let mut nul_far_beyond_probe = vec![b'a'; 16_384];
        nul_far_beyond_probe[16_383] = 0;
        assert_eq!(
            validate_content(&nul_far_beyond_probe).map(str::len),
            Ok(16_384)
        );
    }

    #[test]
    fn invalid_utf8_content_is_rejected() {
        let invalid_inputs: &[&[u8]] = &[
            &[0xFF, 0xFE],
            &[0x80],
            &[0xE2, 0x82],
            &[0xC0, 0xAF],
            &[0xED, 0xA0, 0x80],
            b"valid prefix \xFF",
        ];
        for bytes in invalid_inputs {
            assert_eq!(
                validate_content(bytes),
                Err(SkipReason::InvalidUtf8),
                "expected invalid UTF-8 for {bytes:?}"
            );
        }

        let mut invalid_just_beyond_probe = vec![b'a'; 8_193];
        invalid_just_beyond_probe[8_192] = 0xFF;
        assert_eq!(
            validate_content(&invalid_just_beyond_probe),
            Err(SkipReason::InvalidUtf8)
        );
    }

    #[test]
    fn valid_multibyte_utf8_is_returned_unchanged() {
        let source = "\u{feff}café 世界 🦀\r\nsecond line\n";
        assert_eq!(validate_content(source.as_bytes()), Ok(source));
    }

    #[test]
    fn content_failure_precedence_is_size_then_binary_then_utf8() {
        let mut oversize_binary_invalid = vec![0xFF; 524_289];
        oversize_binary_invalid[0] = 0;
        assert_eq!(
            validate_content(&oversize_binary_invalid),
            Err(SkipReason::TooLarge)
        );

        assert_eq!(
            validate_content(&[0x00, 0xFF, 0xFE]),
            Err(SkipReason::Binary)
        );

        let mut nul_beyond_probe_and_invalid_utf8 = vec![0xFF; 8_193];
        nul_beyond_probe_and_invalid_utf8[8_192] = 0;
        assert_eq!(
            validate_content(&nul_beyond_probe_and_invalid_utf8),
            Err(SkipReason::InvalidUtf8)
        );

        let invalid_at_exact_limit = vec![0xFF; 524_288];
        assert_eq!(
            validate_content(&invalid_at_exact_limit),
            Err(SkipReason::InvalidUtf8)
        );
    }
}
