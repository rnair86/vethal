# External review: Spec (SP)

Pinned diff: `origin/main..63d2c966c29807ceb4e24fd7cde6e780b056bc03` (1 commit; `crates/vethal/src/git_project.rs` new, `crates/vethal/src/main.rs` +1). Read in one pass.

## Findings

SP1 [Required][regression] crates/vethal/src/git_project.rs:151: A target inside a Git submodule resolves to Git's internal directory instead of the submodule's files. For a submodule, the first `git worktree list --porcelain` entry is the common Git dir with only a trailing `/.git` removed, so it is `<super>/.git/modules/<name>` and is not marked `bare`. The code accepts that as `main_copy` and sets `worktree_root` to the real submodule folder. Why: every submodule target gets the wrong `main_copy`, Project Key and `worktree_root` with no error, so a later sync would index Git metadata and none of the submodule's source. Any repository made with `git init --separate-git-dir` fails the same way. Fix: detect when the first entry is the Git common dir rather than a working tree (for example, compare it with `git -C <git_root> rev-parse --path-format=absolute --git-common-dir`). When `git_root` is that repository's own main working tree, use `git_root` as `main_copy` with `worktree_root: None`; add a submodule test. Spec: "`main_copy: PathBuf` (canonical path of Main Copy, or target directory for bare/non-Git folders)" and "`Some(canonical_worktree_root)` when invoked inside a linked Worktree". The ticket names submodules only for the missing-`git` case and omits what a successful lookup must return.

Basis for SP1: static reading, not a live run. `get_main_worktree` in git's `worktree.c` (lines 113-139, git/git master b8df996a24bc) builds the path from `repo_get_common_dir` and strips only `/.git`. The installed version is 2.56.1.windows.2; its exact tag was not read, and no submodule was found on this PC to query.

## Problems with the spec itself

- FYI: Implementation Plan step 3 says "canonicalize the first stanza's path as `main_copy`". Followed literally, this produces SP1. The ticket, ADR-0003 and Section 8.1 should say what a submodule target resolves to.
- FYI: The ticket cites `private/phase-1/phase-1-plan.md` Decision P1-3, which is not in Git. It was not opened; the ticket's own restatement in step 4 was used.
- FYI: The ticket says declare `mod git_project;`; the code uses `pub mod`. The evidence explains this as keeping the not-yet-called API free of lint suppressions. No behavior changes.

## Coverage table

| Requirement | Code at 63d2c966 | Result |
|---|---|---|
| Step 1: `ResolvedProject` fields, key and name derivation | `build_resolved` 240, `project_name_for` 256 | Met |
| Step 2: upward `.git` walk; non-Git target returned as is | `find_git_entry` 223 | Met |
| Step 3: first stanza parsing, bare anchor, `worktree_root` | `resolve_git_project` 136, `parse_first_worktree` 168 | Met for normal, linked and bare cases; wrong for submodules (SP1) |
| Step 3: branch, detached SHA, unborn `None` | `query_branch` 193 | Met |
| Step 4: Git missing or failing, `.git` file vs directory | `resolve_project_with_git` 87, warning at 126 | Met |
| Step 5: `NotFound` / `NotDirectory` | `resolve_project_with_git` 87 | Met |
| Step 6: real-Git tests and injected runner | tests from 392 | Met for the listed cases |
| AC1 linked Worktree subdirectory | test 447 | Met |
| AC2 plain directory | test 419 | Met |
| AC3 linked Worktree without Git | test 541 | Met |
| AC4 Worktree of a bare repository | test 497 | Met |
| R21 / 8.1: resolve to Main Copy | `resolve_project` 83 | Partial (SP1) |
| R21: relative paths, CWD move; 8.1 nested Worktree skipping | none | Outside this ticket |

## Proof evidence

- `revision.txt` matches the pinned commit. All recorded exit codes are 0.
- `git-project-tests.log` shows 12 passed, including the tests for AC1 to AC4, and shows the single stderr warning line. The test bodies assert what the evidence table claims.
- `workspace-tests.log` totals 276 passed, 0 failed, matching the claim.
- No evidence row covers a submodule target, so the proof neither shows nor rules out SP1.
- Two rows are `not run` (external review, reviewer panes closed). Both are expected at this stage.

## Declined to judge

- crates/vethal/src/git_project.rs:651: the only non-Worktree `.git` file test uses a broken file; there is no working-submodule test. Owner: Correctness.
- crates/vethal/src/git_project.rs:264: `run_git` inherits `GIT_DIR` and similar variables, so a run started from a Git hook could resolve a different repository. Not verified. Owner: Correctness.
- crates/vethal/src/git_project.rs:264: `run_git` has no timeout. Owner: Correctness.
- `ProjectResolveError::Io` is an extra variant the ticket does not list. Set aside as necessary error reporting, not scope creep.

Verdict: Request changes (1 Required: SP1)
