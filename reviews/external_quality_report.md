# External review: Quality (QA) — re-review 3

## Pinned diff
`d42a3169fee1b491829487541150c8839bff07d0` .. `dd7bcff926753b613dd22ea79883800992c34d63` (1 commit, 1 file, +167/-25). External: no. Re-review: since `d42a3169`. Line numbers are from the file at `dd7bcff9`.

## Status of previous findings
- QA4: fixed. The `git_root` shortcut is now taken only when `--git-dir` and `--git-common-dir` canonicalize to the same directory (lines 180-188). A linked worktree of a submodule resolves through `core.worktree`; a linked worktree of a `--separate-git-dir` repository returns `GitUnavailableForWorktree`. Each layout has a real `git worktree add` test.
- QA5: fixed. The helper prints a newline before its first marker (line 1037), and the child always runs with `--test-threads=1` (line 1004), so the formerly failing path is exercised on every run.
- QA6: fixed. The fixture helper `git()` uses the same `strip_git_location_env` as the product code (line 429).

## Findings

QA7 [Optional][regression] crates/vethal/src/git_project.rs:233: `core.worktree` is read from the linked worktree, so it is not found once Git has moved it into the main tree's private `config.worktree`. Why: `git sparse-checkout` (set or init) enables per-worktree config and moves `core.worktree` out of the common config, so every linked worktree of a sparse submodule gets `GitUnavailableForWorktree` although its Main Copy is recorded and findable; it fails closed, so no wrong index is created, and the layout is uncommon. Fix: read the value from the common directory, `run_git(common_dir, &["config", "--get", "core.worktree"])`, which sees both files, and add a sparse-submodule case to the linked-worktree test.

## Coverage/checks
- Opened: the full diff, all production code in `git_project.rs`, the shared test helpers, the submodule, separate-git-dir and inherited-env tests, the `main.rs` diff, issue #24, and both previous-round status lists as recorded in the round 2 report.
- QA7 basis: code reading plus Git source (`worktree.c:1073-1084`, `builtin/sparse-checkout.c:382`, `builtin/worktree.c:384-388`, git/git master at `b8df996a`). Not reproduced live.
- Checked and clear: relative and absolute `core.worktree` (relative is joined to the common directory, as Git defines it), missing, empty or stale values (typed error), relative `--git-dir` output, ordinary linked worktrees (unchanged path), bare repositories (skip the new branch), and branch lookup, which runs in the resolved Main Copy.
- Error path: the new branch needs a linked worktree, which always has a `.git` file, so its errors become `GitUnavailableForWorktree` and never reach the warning fallback.
- Tests: the new tests assert path, worktree root, branch, key and name, or the exact error variant, path and reason. They use real Git and would fail on the round 2 code, which returned the linked worktree as its own Main Copy.
- Cheat patterns: floor guard clean, confirmed by reading. No assertion, test or config was removed or weakened. The `--test-threads=1` child flag fixes output parsing and hides no race, because the child runs one test.
- Trust boundaries: caller path, `.git` contents, repository config (`core.worktree`, newly read), inherited environment, and `git` output. Arguments are passed as an array, so there is no shell injection. A repository's `core.worktree` can name any existing directory as Main Copy; Git trusts the same value, and this module only returns the path.
- Performance: at most two more short `git` processes than before, only for submodule and separate-git-dir layouts. No finding.
- Documented standards: `AGENTS.md`, `CLAUDE.md`, `GLOSSARY.md`, ADR-0003 and design Section 8.1/R21 read. No breach found.

## Proof evidence
`20270101T232117Z/revision.txt` matches `dd7bcff9`. `git-project-tests.log` shows 18 passed, 0 failed, 26 filtered out, including both new linked-worktree tests. `inherited-env-single-thread.log` shows 1 passed. The workspace suites add up to 282 passed, 0 failed, matching `evidence.md`, and all exit files are 0. I ran no builds or tests.

## Declined to judge
- `crates/vethal/src/git_project.rs:185`: a submodule target resolves to the submodule's own working tree, which the ticket and docs do not specify; `evidence.md` notes a docs follow-up. Owner: Spec.
- `crates/vethal/src/git_project.rs:310`: a submodule checked out inside a linked worktree of the superproject stops at the submodule's own `.git` file, so it gets a Project Key separate from the same submodule in the superproject's Main Copy. The docs do not cover it. Pre-existing. Owner: Spec.

## Verdict
Verdict: Approve (0 Critical, 0 Required, 0 Nit, 1 Optional)
