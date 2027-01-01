## Review: rnair86/issue-24-main-copy @ dd7bcff926753b613dd22ea79883800992c34d63 vs origin/main (Level: Low, reason: 2 story points; self-review mode single pass across Spec and Quality axes)

Floor guard: clean (exit 0)
Mutation check: not run (Low level).
Reviewers: single pass own review over Spec (SP) and Quality (QA) axes.

## Spec

SP findings: None.

Coverage checked against GitHub issue #24 and `docs/vethal_system_design.md` Section 8.1 / R21, `docs/adr/0003-index-main-copy-only-for-worktrees.md`, and Decision P1-3:

- `ResolvedProject` has `main_copy`, `worktree_root`, `branch`, `project_key`, `project_name`; `ProjectResolveError` has `NotFound`, `NotDirectory`, `GitUnavailableForWorktree { path, reason }` plus `Io` for filesystem failures; `resolve_project(target_dir)` public; internal `resolve_project_with_git` seam accepts an injected Git runner; `vethal_core::paths::{canonical_project_path, project_key_from_canonical_path}` reused.
- Target validation returns `NotFound` for missing paths and `NotDirectory` for files, then canonicalizes the target.
- Upward ancestor walk finds the nearest `.git` entry and records whether it is a file or directory. No `.git` returns canonical target with no worktree root and no branch, without invoking Git.
- Git resolution invokes `git -C <git_root> worktree list --porcelain`, parses the first stanza including `bare`, canonicalizes the first worktree path as Main Copy, derives `worktree_root` only when it differs from the Git root, anchors a bare first stanza at the caller's worktree folder, and queries `main_copy` branch via `--abbrev-ref HEAD` with `--short HEAD` fallback for detached HEAD and `None` for unborn/failure.
- When the first worktree entry is the Git common directory (submodule or `--separate-git-dir` repository), the resolver compares canonical `--git-dir` and `--git-common-dir`: equal means the target is that repository's own main working tree (anchor at `git_root`); different means the target is a linked worktree, whose Main Copy is read from `core.worktree` relative to the common directory, returning `GitUnavailableForWorktree` when missing/unresolvable. Ordinary linked worktrees use the first entry as Main Copy with `worktree_root` Some(linked root).
- Missing/failing Git on a `.git` file returns `GitUnavailableForWorktree` with the canonical Git root and reason; on a `.git` directory falls back to the repository root with branch `None` and emits one single-line stderr warning.
- `run_git` removes Git's repository-location environment variables (the `git rev-parse --local-env-vars` set) so inherited `GIT_DIR`, `GIT_COMMON_DIR`, and `GIT_WORK_TREE` cannot redirect resolution.
- `main.rs` declares `mod git_project;` with a commented non-test `expect(dead_code)` until CLI wiring, and makes no CLI behavior change.

## Quality

QA findings: None.

- Tests-first sequence was followed: initial validation/non-Git tests failed on the `todo!()` stub, linked-worktree and bare-worktree tests failed on the unresolved Git branch, main-repo git-missing fallback failed on its `todo!()`, submodule and separate-git-dir tests failed against the metadata-path bug, inherited-Git-env child test failed by resolving the other repository before the environment fix, and linked-submodule/linked-separate-git-dir tests plus single-thread helper parsing failed on `d42a3169` before the round-2 fix.
- Tests cover every acceptance criterion plus error, detached/unborn branch, injected missing/failing Git, real broken `.git` failure, real submodule, separate Git dir, linked worktree of submodule, linked worktree of separate-git-dir (typed failure), inherited `GIT_DIR`/`GIT_COMMON_DIR`/`GIT_WORK_TREE` (including single-thread child parsing), spaces in paths, forward-slash/dot Windows spellings, verbatim canonical paths, project-name root fallback, and non-Git no-Git-invocation check. Assertions compare exact canonical paths, error variants/paths/reasons, branch names/SHAs, keys, and names; no weakened checks or skips; floor guard clean.
- Security/performance: no shell invocation or untrusted command interpolation (`Command::new("git")` with fixed arguments and path arg), environment isolation, no new dependencies, no cloud calls, canonical path comparison before deciding worktree root, and safe fail-fast for ambiguous `.git` file situations. Git subprocess is only invoked when a `.git` entry exists, with at most two short extra config/rev-parse calls in the rare special layouts.
- Standards: module and public items have doc comments using glossary vocabulary (Main Copy, Worktree, Project Key), errors implement `Display`/`Error` with path context, style matches `data_dir.rs`, no unrelated refactor, no tracked private text.

Fix-round reconciliation:
- Round 1 on `63d2c966..d42a3169`: SP1/QA1 fixed main-tree submodule and separate-git-dir resolution; QA2 fixed inherited Git env isolation; QA3 restricted `pub mod` to `mod` with non-test expectation.
- Round 2 on `d42a3169..dd7bcff9`: SP2/QA4 fixed linked worktrees of submodules (resolve to `core.worktree` main tree with `worktree_root` Some) and separate-git-dir repositories (typed `GitUnavailableForWorktree`); SP3 corrected evidence counts; QA5 fixed single-thread helper output parsing; QA6 applied env isolation to the test fixture helper.

Declined to judge: None.

Verdict: Approve
