# External review: Quality (QA)

## Pinned diff
`origin/main` .. `63d2c966c29807ceb4e24fd7cde6e780b056bc03` (1 commit, 2 files, +707). External: no. Re-review: no. Line numbers are from the files at the pinned revision.

## Findings

QA1 [Required][regression] crates/vethal/src/git_project.rs:151: for a submodule (and any `git init --separate-git-dir` repository), the first `git worktree list --porcelain` entry is the Git metadata directory, not a working tree, and it is accepted as `main_copy`. Git builds that path from the common dir and only strips a trailing `/.git` (git v2.56.1 `worktree.c:119-120`), so a submodule yields `<super>/.git/modules/<name>`, which exists, canonicalizes, and is not marked `bare`. Why: `resolve_project` returns `Ok` with `main_copy` inside `.git/modules`, the real submodule root mislabelled as `worktree_root`, and the wrong Project Key, so a sync would walk Git internals instead of the submodule's source, with no error. No test covers a working submodule; the only non-worktree `.git` file test uses a broken file (line 651). Fix: when `rev-parse --git-dir` and `--git-common-dir` resolve to the same directory, this is not a linked worktree, so use `git_root` as `main_copy` with `worktree_root: None`; for a linked worktree, reject or resolve a first entry that is a Git directory; add real submodule and separate-git-dir tests.

QA2 [Required][regression] crates/vethal/src/git_project.rs:265: `run_git` inherits `GIT_DIR`, `GIT_COMMON_DIR` and `GIT_WORK_TREE`, and an inherited `GIT_DIR` overrides the repository discovery that `-C <dir>` is relied on for. Why: when Vethal is started from a Git hook or another process that exports these, it can silently resolve a different project, or report the caller worktree's branch as the Main Copy's branch. Both were reproduced with read-only git commands (see Coverage). Fix: call `env_remove` for Git's repository-location variables (the list printed by `git rev-parse --local-env-vars`) on this command, and add a test that runs with `GIT_DIR` pointing at another repository.

QA3 [Nit][regression] crates/vethal/src/main.rs:4: `pub mod git_project;` in a binary crate has no external consumer, and nothing in the crate calls `resolve_project` yet; the evidence file says `pub` was chosen to keep the API reachable without lint suppressions. Why: it hides the unused code from the dead-code lint without a visible marker, so the floor guard cannot see it, and it will keep hiding unused items after wiring. The neighbouring `data_dir` is a plain `mod`. Fix: use `mod git_project;` with a narrowly scoped, commented `#[expect(dead_code)]` until the CLI is wired.

## Coverage/checks
- Opened: all of `git_project.rs`, the `main.rs` diff, the relevant parts of `vethal-core/src/paths.rs` and `data_dir.rs`, issue #24, `AGENTS.md`, `GLOSSARY.md` (opening sections), ADR-0003, and the matching design sections.
- QA1 basis: Git source at the same version as the installed one (2.56.1). Not reproduced live, because no submodule was found on disk and this review may not create one.
- QA2 basis: reproduced. `git -C D:/Projects/Kalari worktree list --porcelain` lists Kalari; with `GIT_DIR` set to this worktree's Git directory it lists `D:/Projects/Vethal`. Likewise, `rev-parse --abbrev-ref HEAD` in the Vethal main copy changes from `main` to `rnair86/issue-24-main-copy`.
- Tests: behavior-based, with real Git fixtures and exact assertions. AC1 to AC4, missing and file targets, missing-git fallback, detached HEAD, unborn repository, and Windows path spellings are covered. Gaps are the QA1 and QA2 cases.
- Cheat patterns: floor guard clean. No skipped or weakened tests, stubs, or test special-casing. QA3 is the only item found by reading.
- Trust boundaries: the caller's path, `.git` contents, inherited environment, and `git` output. Arguments go to `Command` as an array, so there is no shell injection. Warnings go to `stderr`, which keeps MCP `stdout` clean.
- Performance: two or three short `git` processes per resolution and no loops over repository size. No finding.
- Documented standards: no breach found. `vethal-core` gains no dependency and no cloud calls are added.
- Considered and dropped: swallowed branch-query errors (the ticket allows `None`), and falling back with a warning for a `.git` directory (Decision P1-3).

## Proof evidence
Logs in `20270101T230647Z` are pinned to the reviewed revision. `git-project-tests.log` shows 12 passed, 0 failed, and `floor-guard.log` shows `floor-guard: clean`. They do not exercise a working submodule, a separate Git directory, or inherited `GIT_*` variables, so they do not contradict QA1 or QA2. I ran no builds or tests.

## Declined to judge
- `crates/vethal/src/main.rs:4`: the ticket asks for `mod git_project;`, the diff has `pub mod`. Owner: Spec. QA3 covers only the lint effect.
- `crates/vethal/src/git_project.rs:194`: `--abbrev-ref` can print `heads/<name>` when a tag shares the branch name; the ticket prescribes this exact command. Owner: Spec.
- `crates/vethal/src/git_project.rs:111`: a subdirectory of a bare repository resolves to that subdirectory, not the bare root; the ticket prescribes this for paths with no `.git` ancestor. Owner: Spec.

## Verdict
Verdict: Request changes (0 Critical, 2 Required, 1 Nit)
