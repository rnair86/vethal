//! Git Main Copy and Worktree resolution for a requested target directory.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use vethal_core::paths::{canonical_project_path, project_key_from_canonical_path};

type GitRunner<'a> = &'a dyn Fn(&Path, &[&str]) -> Result<String, String>;

const GIT_LOCATION_ENV_VARS: &[&str] = &[
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_OBJECT_DIRECTORY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_COMMON_DIR",
    "GIT_REFS_PREFIX",
    "GIT_ABSENT_OBJECTS",
];

/// A project resolved to its canonical Main Copy and optional caller Worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedProject {
    /// Canonical path of the Main Copy (or the target for bare/non-Git folders).
    pub main_copy: PathBuf,
    /// Canonical linked Worktree root when invoked inside one, otherwise `None`.
    pub worktree_root: Option<PathBuf>,
    /// Current branch of the Main Copy, short commit SHA when detached, else `None`.
    pub branch: Option<String>,
    /// Deterministic Project Key derived from `main_copy`.
    pub project_key: String,
    /// Final path component of `main_copy`, or `"project"`.
    pub project_name: String,
}

/// Errors returned while resolving a project directory.
#[derive(Debug)]
pub enum ProjectResolveError {
    /// The requested target path does not exist.
    NotFound(PathBuf),
    /// The requested target path exists but is not a directory.
    NotDirectory(PathBuf),
    /// A linked Worktree or submodule could not be resolved because `git` failed.
    GitUnavailableForWorktree {
        /// Root directory containing the `.git` file.
        path: PathBuf,
        /// Description of why Git could not resolve the Worktree.
        reason: String,
    },
    /// A filesystem operation failed while resolving the project.
    Io {
        /// Path that could not be accessed.
        path: PathBuf,
        /// Underlying I/O error.
        source: io::Error,
    },
}

impl fmt::Display for ProjectResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(path) => write!(f, "project path does not exist: {}", path.display()),
            Self::NotDirectory(path) => {
                write!(f, "project path is not a directory: {}", path.display())
            }
            Self::GitUnavailableForWorktree { path, reason } => write!(
                f,
                "git is unavailable for linked worktree at {}: {reason}",
                path.display()
            ),
            Self::Io { path, source } => {
                write!(
                    f,
                    "failed to access project path {}: {source}",
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for ProjectResolveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Resolves a target directory to its canonical Main Copy, branch, and Project Key.
pub fn resolve_project(target_dir: &Path) -> Result<ResolvedProject, ProjectResolveError> {
    resolve_project_with_git(target_dir, &run_git)
}

fn resolve_project_with_git(
    target_dir: &Path,
    run_git: GitRunner<'_>,
) -> Result<ResolvedProject, ProjectResolveError> {
    let metadata = match std::fs::metadata(target_dir) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(ProjectResolveError::NotFound(target_dir.to_path_buf()));
        }
        Err(source) => {
            return Err(ProjectResolveError::Io {
                path: target_dir.to_path_buf(),
                source,
            });
        }
    };
    if !metadata.is_dir() {
        return Err(ProjectResolveError::NotDirectory(target_dir.to_path_buf()));
    }

    let canonical_target = canonical_project_path(target_dir)
        .map_err(|source| map_canonicalize_error(target_dir, source))?;

    let Some((git_root, is_git_file)) = find_git_entry(&canonical_target)? else {
        return Ok(build_resolved(canonical_target, None, None));
    };

    match resolve_git_project(&git_root, run_git) {
        Ok((main_copy, worktree_root, branch)) => {
            Ok(build_resolved(main_copy, worktree_root, branch))
        }
        Err(reason) => {
            if is_git_file {
                Err(ProjectResolveError::GitUnavailableForWorktree {
                    path: git_root,
                    reason,
                })
            } else {
                let single_line_reason = reason.replace(['\r', '\n'], " ");
                eprintln!(
                    "warning: git is unavailable; indexing {} without branch information: {single_line_reason}",
                    git_root.display()
                );
                Ok(build_resolved(git_root, None, None))
            }
        }
    }
}

fn resolve_git_project(
    git_root: &Path,
    run_git: GitRunner<'_>,
) -> Result<(PathBuf, Option<PathBuf>, Option<String>), String> {
    let output = run_git(git_root, &["worktree", "list", "--porcelain"])?;
    let (first_worktree, bare) = parse_first_worktree(&output)?;
    let canonical_git_root = canonical_project_path(git_root).map_err(|error| {
        format!(
            "failed to canonicalize Git root {}: {error}",
            git_root.display()
        )
    })?;
    let main_copy = if bare {
        canonical_git_root.clone()
    } else {
        let canonical_first = canonical_project_path(&first_worktree).map_err(|error| {
            format!(
                "failed to canonicalize Main Copy {}: {error}",
                first_worktree.display()
            )
        })?;
        if canonical_first == canonical_git_root {
            canonical_git_root.clone()
        } else {
            let common_dir =
                canonical_git_path(git_root, &["rev-parse", "--git-common-dir"], run_git)?;
            if canonical_first == common_dir {
                let git_dir = canonical_git_path(git_root, &["rev-parse", "--git-dir"], run_git)?;
                if git_dir == common_dir {
                    canonical_git_root.clone()
                } else {
                    main_worktree_from_common_dir(git_root, &common_dir, run_git)?
                }
            } else {
                canonical_first
            }
        }
    };
    let worktree_root = if main_copy != canonical_git_root {
        Some(canonical_git_root)
    } else {
        None
    };
    let branch = query_branch(&main_copy, run_git);

    Ok((main_copy, worktree_root, branch))
}

fn canonical_git_path(
    git_root: &Path,
    args: &[&str],
    run_git: GitRunner<'_>,
) -> Result<PathBuf, String> {
    let output = run_git(git_root, args)?;
    let path_text = output.trim();
    if path_text.is_empty() {
        return Err(format!("git {} returned an empty path", args.join(" ")));
    }
    let path = Path::new(path_text);
    let resolved = if path.is_absolute() {
        path.to_path_buf()
    } else {
        git_root.join(path)
    };
    canonical_project_path(&resolved).map_err(|error| {
        format!(
            "failed to canonicalize Git path {}: {error}",
            resolved.display()
        )
    })
}

fn main_worktree_from_common_dir(
    git_root: &Path,
    common_dir: &Path,
    run_git: GitRunner<'_>,
) -> Result<PathBuf, String> {
    let output = run_git(git_root, &["config", "--get", "core.worktree"])
        .map_err(|error| format!("cannot locate Main Copy from core.worktree: {error}"))?;
    let worktree = output.trim();
    if worktree.is_empty() {
        return Err("cannot locate Main Copy from core.worktree: value is empty".to_owned());
    }
    let path = Path::new(worktree);
    let resolved = if path.is_absolute() {
        path.to_path_buf()
    } else {
        common_dir.join(path)
    };
    canonical_project_path(&resolved).map_err(|error| {
        format!(
            "cannot locate Main Copy from core.worktree {}: {error}",
            resolved.display()
        )
    })
}

fn parse_first_worktree(output: &str) -> Result<(PathBuf, bool), String> {
    let mut lines = output.lines().map(|line| line.trim_end_matches('\r'));
    let first = lines
        .next()
        .ok_or_else(|| "git worktree list returned no worktree entries".to_owned())?;
    let worktree_path = first
        .strip_prefix("worktree ")
        .ok_or_else(|| format!("unexpected first line from git worktree list: {first}"))?;
    if worktree_path.is_empty() {
        return Err("git worktree list returned an empty worktree path".to_owned());
    }

    let mut bare = false;
    for line in lines {
        if line.is_empty() || line.starts_with("worktree ") {
            break;
        }
        if line == "bare" {
            bare = true;
        }
    }

    Ok((PathBuf::from(worktree_path), bare))
}

fn query_branch(main_copy: &Path, run_git: GitRunner<'_>) -> Option<String> {
    let output = run_git(main_copy, &["rev-parse", "--abbrev-ref", "HEAD"]).ok()?;
    let name = output.trim();
    if name.is_empty() {
        return None;
    }
    if name == "HEAD" {
        let short = run_git(main_copy, &["rev-parse", "--short", "HEAD"]).ok()?;
        let short = short.trim();
        if short.is_empty() {
            None
        } else {
            Some(short.to_owned())
        }
    } else {
        Some(name.to_owned())
    }
}

fn map_canonicalize_error(path: &Path, source: io::Error) -> ProjectResolveError {
    if source.kind() == io::ErrorKind::NotFound {
        ProjectResolveError::NotFound(path.to_path_buf())
    } else {
        ProjectResolveError::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}

fn find_git_entry(canonical_target: &Path) -> Result<Option<(PathBuf, bool)>, ProjectResolveError> {
    for dir in canonical_target.ancestors() {
        let candidate = dir.join(".git");
        match std::fs::metadata(&candidate) {
            Ok(metadata) => return Ok(Some((dir.to_path_buf(), metadata.is_file()))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(source) => {
                return Err(ProjectResolveError::Io {
                    path: candidate,
                    source,
                });
            }
        }
    }
    Ok(None)
}

fn build_resolved(
    main_copy: PathBuf,
    worktree_root: Option<PathBuf>,
    branch: Option<String>,
) -> ResolvedProject {
    let project_key = project_key_from_canonical_path(&main_copy);
    let project_name = project_name_for(&main_copy);
    ResolvedProject {
        main_copy,
        worktree_root,
        branch,
        project_key,
        project_name,
    }
}

fn project_name_for(main_copy: &Path) -> String {
    main_copy
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "project".to_owned())
}

fn strip_git_location_env(command: &mut Command) {
    for variable in GIT_LOCATION_ENV_VARS {
        command.env_remove(variable);
    }
}

fn run_git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new("git");
    strip_git_location_env(&mut command);
    let output = command
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .map_err(|error| format!("failed to run git: {error}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr = stderr.trim();
        if stderr.is_empty() {
            return Err(format!(
                "git {} exited with status {}",
                args.join(" "),
                output.status
            ));
        }
        return Err(format!("git {} failed: {stderr}", args.join(" ")));
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);
    const GIT_ENV_HELPER_TEST: &str = "git_project::tests::git_env_helper_entry";
    const GIT_ENV_TARGET_VAR: &str = "VETHAL_TEST_GIT_ENV_TARGET";

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(name: &str) -> Self {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path = target_test_root().join(format!("{name}-{}-{id}", std::process::id()));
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

    fn target_test_root() -> PathBuf {
        let target = match std::env::var_os("CARGO_TARGET_DIR") {
            Some(dir) => PathBuf::from(dir),
            None => Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("..")
                .join("target"),
        };
        let path = target.join("test-data").join("vethal-git-project");
        std::path::absolute(path).expect("test directory path is absolute")
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let mut command = Command::new("git");
        strip_git_location_env(&mut command);
        let output = command
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .expect("run git for test fixture");
        assert!(
            output.status.success(),
            "git {args:?} failed in {}:\nstdout: {}\nstderr: {}",
            dir.display(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn init_repo(repo: &Path) {
        fs::create_dir_all(repo).expect("create repository directory");
        git(repo, &["init", "--initial-branch=main"]);
        git(repo, &["config", "user.name", "Vethal Test"]);
        git(
            repo,
            &["config", "user.email", "vethal-test@example.invalid"],
        );
        git(repo, &["config", "commit.gpgsign", "false"]);
        git(repo, &["config", "core.autocrlf", "false"]);
    }

    fn commit_file(repo: &Path, name: &str, contents: &str, message: &str) {
        fs::write(repo.join(name), contents).expect("write fixture file");
        git(repo, &["add", name]);
        git(repo, &["commit", "-m", message]);
    }

    fn ancestor_has_git(dir: &Path) -> bool {
        dir.ancestors()
            .any(|ancestor| fs::symlink_metadata(ancestor.join(".git")).is_ok())
    }

    fn plain_directory_without_git_ancestor() -> PathBuf {
        let mut candidate = target_test_root();
        while !candidate.exists() {
            candidate = candidate
                .parent()
                .expect("target test root has an existing ancestor")
                .to_path_buf();
        }
        loop {
            if !ancestor_has_git(&candidate) {
                return candidate;
            }
            candidate = candidate
                .parent()
                .expect("filesystem root has no .git ancestor for this test")
                .to_path_buf();
        }
    }

    #[test]
    fn missing_target_returns_not_found() {
        let fixture = TestDir::new("missing-target");
        let missing = fixture.path().join("does-not-exist");

        let error = resolve_project(&missing).expect_err("missing target must fail");

        match error {
            ProjectResolveError::NotFound(path) => assert_eq!(path, missing),
            other => panic!("expected NotFound, got {other:?}"),
        }
    }

    #[test]
    fn file_target_returns_not_directory() {
        let fixture = TestDir::new("file-target");
        let file = fixture.path().join("not-a-directory.txt");
        fs::write(&file, "contents").expect("write fixture file");

        let error = resolve_project(&file).expect_err("file target must fail");

        match error {
            ProjectResolveError::NotDirectory(path) => assert_eq!(path, file),
            other => panic!("expected NotDirectory, got {other:?}"),
        }
    }

    #[test]
    fn plain_non_git_directory_resolves_without_branch_or_worktree() {
        let plain = plain_directory_without_git_ancestor();
        let canonical = canonical_project_path(&plain).expect("canonicalize plain directory");
        let calls = Cell::new(0);
        let runner = |_: &Path, _: &[&str]| -> Result<String, String> {
            calls.set(calls.get() + 1);
            Err("git must not be invoked for a non-Git directory".to_owned())
        };

        let resolved =
            resolve_project_with_git(&plain.join("."), &runner).expect("resolve plain directory");

        assert_eq!(calls.get(), 0);
        assert_eq!(resolved.main_copy, canonical);
        assert_eq!(resolved.worktree_root, None);
        assert_eq!(resolved.branch, None);
        assert_eq!(
            resolved.project_key,
            project_key_from_canonical_path(&canonical)
        );
        let expected_name = canonical
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "project".to_owned());
        assert_eq!(resolved.project_name, expected_name);
    }

    #[test]
    fn linked_worktree_subdirectory_resolves_to_main_copy() {
        let fixture = TestDir::new("linked-worktree");
        let main = fixture.path().join("main repo");
        init_repo(&main);
        commit_file(&main, "lib.rs", "pub fn work() {}\n", "initial");
        let main_canonical = canonical_project_path(&main).expect("canonicalize main copy");
        let linked = fixture.path().join("linked worktree");
        git(
            &main,
            &[
                "worktree",
                "add",
                "-b",
                "feature-branch",
                linked.to_str().expect("fixture path is UTF-8"),
            ],
        );
        let nested = linked.join("crates").join("nested dir");
        fs::create_dir_all(&nested).expect("create nested worktree directory");

        let resolved = resolve_project(&nested).expect("resolve linked worktree subdirectory");

        assert_eq!(resolved.main_copy, main_canonical);
        assert_eq!(
            resolved.worktree_root,
            Some(canonical_project_path(&linked).expect("canonicalize linked worktree"))
        );
        assert_eq!(resolved.branch.as_deref(), Some("main"));
        assert_eq!(
            resolved.project_key,
            project_key_from_canonical_path(&main_canonical)
        );
        assert_eq!(resolved.project_name, "main repo");

        let on_main = resolve_project(&main).expect("resolve main copy root");
        assert_eq!(resolved.project_key, on_main.project_key);
        assert_eq!(on_main.main_copy, main_canonical);
        assert_eq!(on_main.worktree_root, None);
        assert_eq!(on_main.branch.as_deref(), Some("main"));

        let main_subdir = main.join("crates").join("inside main");
        fs::create_dir_all(&main_subdir).expect("create main subdirectory");
        let on_main_subdir = resolve_project(&main_subdir).expect("resolve main subdirectory");
        assert_eq!(on_main_subdir.main_copy, main_canonical);
        assert_eq!(on_main_subdir.worktree_root, None);
        assert_eq!(on_main_subdir.branch.as_deref(), Some("main"));
        assert_eq!(on_main_subdir.project_key, on_main.project_key);
    }

    #[test]
    fn worktree_attached_to_bare_repository_anchors_at_worktree_folder() {
        let fixture = TestDir::new("bare-worktree");
        let source = fixture.path().join("source");
        init_repo(&source);
        commit_file(&source, "README.md", "hello\n", "initial");
        let bare = fixture.path().join("bare.git");
        git(
            fixture.path(),
            &[
                "clone",
                "--bare",
                source.to_str().expect("fixture path is UTF-8"),
                bare.to_str().expect("fixture path is UTF-8"),
            ],
        );
        let linked = fixture.path().join("bare linked");
        git(
            &bare,
            &[
                "worktree",
                "add",
                "-b",
                "bare-branch",
                linked.to_str().expect("fixture path is UTF-8"),
                "main",
            ],
        );
        let nested = linked.join("nested");
        fs::create_dir_all(&nested).expect("create nested bare-worktree directory");

        let resolved = resolve_project(&nested).expect("resolve worktree attached to bare repo");

        let linked_canonical = canonical_project_path(&linked).expect("canonicalize linked folder");
        assert_eq!(resolved.main_copy, linked_canonical);
        assert_eq!(resolved.worktree_root, None);
        assert_eq!(resolved.branch.as_deref(), Some("bare-branch"));
        assert_eq!(
            resolved.project_key,
            project_key_from_canonical_path(&linked_canonical)
        );
        assert_eq!(resolved.project_name, "bare linked");
    }

    #[test]
    fn missing_git_fails_for_linked_worktree() {
        let fixture = TestDir::new("missing-git-worktree");
        let main = fixture.path().join("main");
        init_repo(&main);
        commit_file(&main, "lib.rs", "pub fn work() {}\n", "initial");
        let linked = fixture.path().join("linked");
        git(
            &main,
            &[
                "worktree",
                "add",
                "-b",
                "feature",
                linked.to_str().expect("fixture path is UTF-8"),
            ],
        );
        let nested = linked.join("nested");
        fs::create_dir_all(&nested).expect("create nested directory");
        let linked_canonical = canonical_project_path(&linked).expect("canonicalize linked root");

        for reason in [
            "git executable not found (simulated)",
            "git command failed (simulated)",
        ] {
            let calls = Cell::new(0);
            let runner = |_: &Path, _: &[&str]| -> Result<String, String> {
                calls.set(calls.get() + 1);
                Err(reason.to_owned())
            };

            let error = resolve_project_with_git(&nested, &runner)
                .expect_err("git failure on a linked worktree must not silently index it");

            assert_eq!(calls.get(), 1);
            match error {
                ProjectResolveError::GitUnavailableForWorktree { path, reason: got } => {
                    assert_eq!(path, linked_canonical);
                    assert_eq!(got, reason);
                }
                other => panic!("expected GitUnavailableForWorktree, got {other:?}"),
            }
        }
    }

    #[test]
    fn missing_git_falls_back_to_main_repository_root() {
        let fixture = TestDir::new("missing-git-main");
        let main = fixture.path().join("main fallback");
        init_repo(&main);
        commit_file(&main, "lib.rs", "pub fn work() {}\n", "initial");
        let nested = main.join("src");
        fs::create_dir_all(&nested).expect("create nested directory");
        let main_canonical = canonical_project_path(&main).expect("canonicalize main repository");
        let calls = Cell::new(0);
        let runner = |_: &Path, _: &[&str]| -> Result<String, String> {
            calls.set(calls.get() + 1);
            Err("git executable not found (simulated)".to_owned())
        };

        let resolved =
            resolve_project_with_git(&nested, &runner).expect("standard repo must still resolve");

        assert_eq!(calls.get(), 1);
        assert_eq!(resolved.main_copy, main_canonical);
        assert_eq!(resolved.worktree_root, None);
        assert_eq!(resolved.branch, None);
        assert_eq!(
            resolved.project_key,
            project_key_from_canonical_path(&main_canonical)
        );
        assert_eq!(resolved.project_name, "main fallback");
    }

    #[test]
    fn detached_head_reports_short_commit_sha() {
        let fixture = TestDir::new("detached-head");
        let main = fixture.path().join("detached repo");
        init_repo(&main);
        commit_file(&main, "lib.rs", "pub fn work() {}\n", "initial");
        let short_sha = git(&main, &["rev-parse", "--short", "HEAD"])
            .trim()
            .to_owned();
        git(&main, &["checkout", "--detach", "HEAD"]);

        let resolved = resolve_project(&main).expect("resolve detached repository");

        assert_eq!(
            resolved.main_copy,
            canonical_project_path(&main).expect("canonicalize")
        );
        assert_eq!(resolved.worktree_root, None);
        assert_eq!(resolved.branch.as_deref(), Some(short_sha.as_str()));
    }

    #[test]
    fn unborn_repository_reports_no_branch() {
        let fixture = TestDir::new("unborn-repo");
        let repo = fixture.path().join("unborn repo");
        init_repo(&repo);
        let repo_canonical = canonical_project_path(&repo).expect("canonicalize unborn repo");

        let resolved = resolve_project(&repo).expect("resolve unborn repository");

        assert_eq!(resolved.main_copy, repo_canonical);
        assert_eq!(resolved.worktree_root, None);
        assert_eq!(resolved.branch, None);
        assert_eq!(resolved.project_name, "unborn repo");
    }

    #[test]
    fn broken_git_file_returns_git_unavailable_for_worktree() {
        let fixture = TestDir::new("broken-git-file");
        let broken = fixture.path().join("broken worktree");
        fs::create_dir_all(&broken).expect("create broken worktree directory");
        fs::write(broken.join(".git"), "gitdir: missing-gitdir\n").expect("write broken .git file");
        let broken_canonical = canonical_project_path(&broken).expect("canonicalize broken root");

        let error = resolve_project(&broken).expect_err("broken .git file must fail");

        match error {
            ProjectResolveError::GitUnavailableForWorktree { path, reason } => {
                assert_eq!(path, broken_canonical);
                assert!(!reason.is_empty());
            }
            other => panic!("expected GitUnavailableForWorktree, got {other:?}"),
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_forward_slash_and_dot_segments_resolve_same_project() {
        let fixture = TestDir::new("windows-paths");
        let main = fixture.path().join("windows path repo");
        init_repo(&main);
        commit_file(&main, "lib.rs", "pub fn work() {}\n", "initial");
        let nested = main.join("src").join("nested");
        fs::create_dir_all(&nested).expect("create nested directory");
        let canonical = canonical_project_path(&main).expect("canonicalize main repo");
        assert!(
            canonical.to_string_lossy().starts_with(r"\\?\"),
            "Windows canonical paths should carry the extended prefix: {}",
            canonical.display()
        );
        let forward = PathBuf::from(main.to_string_lossy().replace('\\', "/"));
        let nested_forward = forward.join("src").join("nested").join(".");

        let resolved = resolve_project(&nested_forward).expect("resolve forward-slash path");
        let from_canonical = resolve_project(&canonical).expect("resolve verbatim path");

        assert_eq!(resolved.main_copy, canonical);
        assert_eq!(resolved.project_key, from_canonical.project_key);
        assert_eq!(resolved.worktree_root, None);
        assert_eq!(resolved.branch.as_deref(), Some("main"));
        assert_eq!(resolved.project_name, "windows path repo");
    }

    #[test]
    fn project_name_falls_back_to_project_for_root_path() {
        #[cfg(windows)]
        let root = Path::new(r"\\?\D:\");
        #[cfg(not(windows))]
        let root = Path::new("/");

        assert_eq!(project_name_for(root), "project");
    }

    #[test]
    fn submodule_target_resolves_to_submodule_working_tree() {
        let fixture = TestDir::new("submodule");
        let source = fixture.path().join("submodule-source");
        init_repo(&source);
        commit_file(&source, "lib.rs", "pub fn sub() {}\n", "initial");
        let superproject = fixture.path().join("superproject-with-submodule");
        init_repo(&superproject);
        commit_file(&superproject, "main.rs", "fn main() {}\n", "initial");
        git(
            &superproject,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                source.to_str().expect("fixture path is UTF-8"),
                "libs/sub",
            ],
        );
        let submodule = superproject.join("libs").join("sub");
        let submodule_canonical =
            canonical_project_path(&submodule).expect("canonicalize submodule root");
        let nested = submodule.join("nested dir");
        fs::create_dir_all(&nested).expect("create nested submodule directory");

        let resolved = resolve_project(&nested).expect("resolve submodule target");

        assert_eq!(resolved.main_copy, submodule_canonical);
        assert_eq!(resolved.worktree_root, None);
        assert_eq!(resolved.branch.as_deref(), Some("main"));
        assert_eq!(
            resolved.project_key,
            project_key_from_canonical_path(&submodule_canonical)
        );
        assert_eq!(resolved.project_name, "sub");
    }

    #[test]
    fn separate_git_dir_resolves_to_working_tree_not_git_metadata_dir() {
        let fixture = TestDir::new("separate-git-dir");
        let git_dir = fixture.path().join("separate git data");
        let work = fixture.path().join("separate work tree");
        git(
            fixture.path(),
            &[
                "init",
                "--initial-branch=main",
                "--separate-git-dir",
                git_dir.to_str().expect("fixture path is UTF-8"),
                work.to_str().expect("fixture path is UTF-8"),
            ],
        );
        git(&work, &["config", "user.name", "Vethal Test"]);
        git(
            &work,
            &["config", "user.email", "vethal-test@example.invalid"],
        );
        git(&work, &["config", "commit.gpgsign", "false"]);
        git(&work, &["config", "core.autocrlf", "false"]);
        commit_file(&work, "lib.rs", "pub fn work() {}\n", "initial");
        let work_canonical = canonical_project_path(&work).expect("canonicalize work tree");
        let nested = work.join("src");
        fs::create_dir_all(&nested).expect("create nested work directory");

        let resolved = resolve_project(&nested).expect("resolve separate-git-dir target");

        assert_eq!(resolved.main_copy, work_canonical);
        assert_eq!(resolved.worktree_root, None);
        assert_eq!(resolved.branch.as_deref(), Some("main"));
        assert_eq!(
            resolved.project_key,
            project_key_from_canonical_path(&work_canonical)
        );
        assert_eq!(resolved.project_name, "separate work tree");
    }

    #[test]
    fn linked_worktree_of_submodule_resolves_to_main_submodule_tree() {
        let fixture = TestDir::new("submodule-linked-worktree");
        let source = fixture.path().join("submodule-source");
        init_repo(&source);
        commit_file(&source, "lib.rs", "pub fn sub() {}\n", "initial");
        let superproject = fixture.path().join("superproject");
        init_repo(&superproject);
        commit_file(&superproject, "main.rs", "fn main() {}\n", "initial");
        git(
            &superproject,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                source.to_str().expect("fixture path is UTF-8"),
                "libs/sub",
            ],
        );
        let submodule = superproject.join("libs").join("sub");
        let linked = fixture.path().join("submodule-linked");
        git(
            &submodule,
            &[
                "worktree",
                "add",
                "-b",
                "sub-feature",
                linked.to_str().expect("fixture path is UTF-8"),
            ],
        );
        let nested = linked.join("nested");
        fs::create_dir_all(&nested).expect("create nested linked-worktree directory");
        let submodule_canonical =
            canonical_project_path(&submodule).expect("canonicalize submodule main tree");
        let linked_canonical =
            canonical_project_path(&linked).expect("canonicalize linked worktree root");

        let resolved = resolve_project(&nested).expect("resolve submodule linked worktree");

        assert_eq!(resolved.main_copy, submodule_canonical);
        assert_eq!(resolved.worktree_root, Some(linked_canonical));
        assert_eq!(resolved.branch.as_deref(), Some("main"));
        assert_eq!(
            resolved.project_key,
            project_key_from_canonical_path(&submodule_canonical)
        );
        assert_eq!(resolved.project_name, "sub");
    }

    #[test]
    fn linked_worktree_of_separate_git_dir_repository_returns_worktree_error() {
        let fixture = TestDir::new("separate-git-dir-linked-worktree");
        let git_dir = fixture.path().join("separate git data");
        let work = fixture.path().join("separate work tree");
        git(
            fixture.path(),
            &[
                "init",
                "--initial-branch=main",
                "--separate-git-dir",
                git_dir.to_str().expect("fixture path is UTF-8"),
                work.to_str().expect("fixture path is UTF-8"),
            ],
        );
        git(&work, &["config", "user.name", "Vethal Test"]);
        git(
            &work,
            &["config", "user.email", "vethal-test@example.invalid"],
        );
        git(&work, &["config", "commit.gpgsign", "false"]);
        git(&work, &["config", "core.autocrlf", "false"]);
        commit_file(&work, "lib.rs", "pub fn work() {}\n", "initial");
        let linked = fixture.path().join("separate linked");
        git(
            &work,
            &[
                "worktree",
                "add",
                "-b",
                "separate-feature",
                linked.to_str().expect("fixture path is UTF-8"),
            ],
        );
        let nested = linked.join("nested");
        fs::create_dir_all(&nested).expect("create nested linked-worktree directory");
        let linked_canonical =
            canonical_project_path(&linked).expect("canonicalize linked worktree root");

        let error =
            resolve_project(&nested).expect_err("unlocatable separate-git-dir Main Copy must fail");

        match error {
            ProjectResolveError::GitUnavailableForWorktree { path, reason } => {
                assert_eq!(path, linked_canonical);
                assert!(reason.contains("core.worktree"), "reason was: {reason}");
            }
            other => panic!("expected GitUnavailableForWorktree, got {other:?}"),
        }
    }

    #[test]
    fn inherited_git_location_env_does_not_override_target_repository() {
        let fixture = TestDir::new("inherited-git-env");
        let target_repo = fixture.path().join("target repo");
        init_repo(&target_repo);
        commit_file(&target_repo, "lib.rs", "pub fn work() {}\n", "initial");
        let target_nested = target_repo.join("src");
        fs::create_dir_all(&target_nested).expect("create nested directory");
        let target_canonical =
            canonical_project_path(&target_repo).expect("canonicalize target repo");

        let other_repo = fixture.path().join("other repo");
        init_repo(&other_repo);
        commit_file(&other_repo, "other.rs", "pub fn other() {}\n", "initial");
        git(&other_repo, &["checkout", "-b", "other-branch"]);
        let other_git_dir = other_repo.join(".git");

        let output = Command::new(std::env::current_exe().expect("current test executable"))
            .arg("--exact")
            .arg(GIT_ENV_HELPER_TEST)
            .arg("--nocapture")
            .arg("--test-threads=1")
            .env(GIT_ENV_TARGET_VAR, &target_nested)
            .env("GIT_DIR", &other_git_dir)
            .env("GIT_COMMON_DIR", &other_git_dir)
            .env("GIT_WORK_TREE", &other_repo)
            .output()
            .expect("run helper test process");
        assert!(
            output.status.success(),
            "helper test failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        let main_copy = stdout
            .lines()
            .find_map(|line| line.strip_prefix("VETHAL_TEST_MAIN_COPY="))
            .expect("helper printed main copy");
        let branch = stdout
            .lines()
            .find_map(|line| line.strip_prefix("VETHAL_TEST_BRANCH="))
            .expect("helper printed branch");
        assert_eq!(Path::new(main_copy), target_canonical.as_path());
        assert_eq!(branch, "main");
    }

    #[test]
    fn git_env_helper_entry() {
        let Some(target) = std::env::var_os(GIT_ENV_TARGET_VAR) else {
            return;
        };
        let resolved =
            resolve_project(Path::new(&target)).expect("resolve target under inherited Git env");
        println!("\nVETHAL_TEST_MAIN_COPY={}", resolved.main_copy.display());
        println!(
            "VETHAL_TEST_BRANCH={}",
            resolved.branch.as_deref().unwrap_or("")
        );
    }
}
