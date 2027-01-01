# External review: Quality (QA) — re-review

## Pinned diff
`63d2c966c29807ceb4e24fd7cde6e780b056bc03` .. `d42a3169fee1b491829487541150c8839bff07d0` (1 commit, 2 files, +201/-4). External: no. Re-review: since `63d2c966`. Line numbers are from the files at `d42a3169`.

## Status of previous findings
- QA1: partly fixed. A submodule or separate-git-dir working tree now resolves to itself, with real-Git tests. The linked-worktree half of the finding is still open and continues as QA4.
- QA2: fixed. `run_git` removes every variable that `git rev-parse --local-env-vars` prints on the installed Git, and a child-process test covers `GIT_DIR`, `GIT_COMMON_DIR` and `GIT_WORK_TREE`.
- QA3: fixed. The module is private, with a commented `expect(dead_code)` limited to non-test builds.

## Findings

QA4 [Required][regression] crates/vethal/src/git_project.rs:178: a linked worktree of a submodule or of a `--separate-git-dir` repository is silently returned as its own Main Copy. `first_worktree_is_common_dir` only checks that the first listed path is the common directory, which is equally true from the real working tree and from every linked worktree of that repository, so line 180 returns the caller's root in both cases. Why: each such worktree gets `Ok` with its own Project Key, `worktree_root: None` and its own branch, which is the separate indexing that ADR-0003 and the issue's safety invariant forbid, with no error or warning; no test covers it. Fix: take the `git_root` shortcut only when `rev-parse --git-dir` and `--git-common-dir` canonicalize to the same directory; otherwise find the real working tree from the common directory's `core.worktree` (set for submodules), or return an error, which already maps to `GitUnavailableForWorktree`, when it is not recorded; add a `git worktree add` test for both layouts.

QA5 [Nit][regression] crates/vethal/src/git_project.rs:877: the inherited-env test parses helper output with `strip_prefix` at the start of a line, but libtest prints `test <name> ... ` without a newline before running a test when it uses one thread, so the first marker is not at the start of its line. Why: with `RUST_TEST_THREADS=1`, or on a single-CPU machine, the child inherits that setting and the test panics at "helper printed main copy" although the product code is correct; `--test-threads=1` on the parent does not trigger it, so the proof run could not show it. Fix: print a newline before the first marker in `git_env_helper_entry`, or have the helper write its result to a file in the fixture.

QA6 [Optional][pre-existing] crates/vethal/src/git_project.rs:391: the fixture helper `git()` still inherits the `GIT_*` location variables that `run_git` now removes. Why: if `cargo test` runs where `GIT_DIR` is exported, such as a Git hook in a linked worktree, the fixture's `init`, `config user.name`, `add` and `commit` calls act on the developer's real repository instead of the fixture. No hook in this repository does this today. Fix: apply the same `GIT_LOCATION_ENV_VARS` removal loop in the helper.

## Coverage/checks
- Opened: the full diff, all production code in `git_project.rs`, the shared test helpers and new tests, the `main.rs` diff, issue #24, ADR-0003, the design lines on worktrees and submodules, and the previous Quality report.
- QA4 basis: code reading plus Git v2.56.1 `worktree.c:119-120`, which builds the first entry from the common directory alone. Not reproduced live, because that needs a new repository or worktree.
- QA5 basis: libtest source (`formatters/pretty.rs`, `write_test_start`, and `console.rs`). Not run.
- Checked and clear: relative and absolute `--git-common-dir` output, an empty result, ordinary linked worktrees, bare repositories (they skip the new check), and failure of the new `rev-parse` call (typed error for a `.git` file, warning and fallback for a `.git` directory).
- Cheat patterns: floor guard clean, confirmed by reading. No test was removed or weakened. `git_env_helper_entry` returns early when run alone, but the parent test asserts on its output, so it is not a hollow pass. The `expect(dead_code)` is commented and will itself fail the lint once nothing in the module is unused.
- Trust boundaries: caller path, `.git` contents, inherited environment, and `git` output. Arguments are passed as an array, so there is no shell injection. No secrets or destructive paths in product code.
- Performance: at most one extra short `git` process per resolution, and only when the first entry differs from the Git root. No finding.
- Documented standards: QA4 conflicts with ADR-0003. No other breach found.

## Proof evidence
`20270101T231548Z/revision.txt` matches `d42a3169`. `git-project-tests.log` shows 16 passed and 0 failed, including the submodule, separate-git-dir and inherited-env tests, and `floor-guard.log` is clean. These support the QA2 fix and the covered half of QA1. Nothing in the proof exercises QA4. I ran no builds or tests.

## Declined to judge
- `D:\tmp\vethal-proof\24\evidence.md`: it reports 14 `git_project` tests passed and 28 filtered out, but the linked log shows 16 passed and 26 filtered out. Owner: Spec.
- `crates/vethal/src/git_project.rs:180`: the ticket and docs do not say what a direct submodule target should resolve to; the author chose the submodule working tree and says so in the evidence. Owner: Spec.

## Verdict
Verdict: Request changes (0 Critical, 1 Required, 1 Nit, 1 Optional)
