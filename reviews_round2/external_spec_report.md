# External review: Spec (SP) — re-review

Pinned diff: `63d2c966c29807ceb4e24fd7cde6e780b056bc03..d42a3169fee1b491829487541150c8839bff07d0` (1 commit; `crates/vethal/src/git_project.rs` +199/-2, `crates/vethal/src/main.rs` +3/-1). Read in one pass.

Previous finding: **SP1 is fixed for the cases it reported.** A target in a submodule's or `--separate-git-dir` repository's own working tree now resolves to that tree with `worktree_root: None`. The fix left out SP1's condition that `git_root` must be the repository's own main working tree, which causes SP2.

## Findings

SP2 [Required][regression] crates/vethal/src/git_project.rs:178: A linked Worktree of a submodule or `--separate-git-dir` repository is treated as its own Main Copy. `first_worktree_is_common_dir` only checks that Git's first entry is the common directory. That is equally true from the main working tree and from every linked Worktree of such a repository, so line 180 returns the linked Worktree's root. Why: after `git -C libs/sub worktree add ../../sub-wt`, a target in `sub-wt` returns `main_copy = sub-wt`, `worktree_root: None`, the Worktree's own branch and a separate Project Key, with no error. Each such Worktree would be indexed separately, and later `worktree_modified` checks would have no caller Worktree to compare. At 63d2c966 this case was also wrong (it returned the metadata directory), but it did set `worktree_root`. Ordinary repositories and bare repositories are unaffected. Fix: take the `canonical_git_root` branch only when `rev-parse --git-dir` and `--git-common-dir` canonicalize to the same path. When they differ, find the main tree from the common directory's `core.worktree` (set for submodules), and return `GitUnavailableForWorktree` if it cannot be found; add a test for each. Spec: "`Some(canonical_worktree_root)` when invoked inside a linked Worktree whose root differs from `main_copy`"; R21: "Resolve any **Worktree** startup folder or `projectPath` to its **Main Copy**"; step 4: "so Vethal never silently indexes a linked worktree under a separate Project Key".

Basis for SP2: static reading, not a live run. `get_main_worktree` in git v2.56.1 (`worktree.c:113-139`) builds the first path from the common directory and strips only `/.git`, whichever worktree calls it. The installed build is 2.56.1.windows.2.

SP3 [Nit][regression] D:\tmp\vethal-proof\24\evidence.md: The focused-test row claims "14 passed, 0 failed, 28 filtered out" and the workspace row says "including 14 git_project tests", but `git-project-tests.log` shows 16 passed and 26 filtered out. Why: the recorded observation does not match its artifact; the pass result itself is unaffected. Fix: correct both rows to 16 (15 scenarios plus the `git_env_helper_entry` helper, which returns immediately in a normal run) and 26 filtered. Spec: ticket Verification, "`cargo test -p vethal`".

## Problems with the spec itself

- FYI: Step 3, ADR-0003 and R21 all equate the Main Copy with the first `git worktree list` entry. That is false for submodules and `--separate-git-dir` repositories. The docs should define the result for both their main tree and their linked Worktrees.
- FYI: The spec does not say what a submodule inside a superproject's linked Worktree resolves to. Git normally gives it its own repository data, so this code would treat it as a separate project.
- FYI: The ticket cites `private/phase-1/phase-1-plan.md` Decision P1-3, which is not in Git. It was not opened; the ticket's restatement in step 4 was used.

## Coverage table

| Requirement | Code at d42a3169 | Result |
|---|---|---|
| Step 1: `ResolvedProject` fields, key and name | `build_resolved` 292, `project_name_for` 308 | Met |
| Step 2: upward `.git` walk; non-Git target | `find_git_entry` 275 | Met |
| Step 3: first stanza, bare anchor, `worktree_root` | `resolve_git_project` 156, `parse_first_worktree` 220 | Met for ordinary, bare and submodule main trees; wrong for linked Worktrees of submodule/separate-git-dir repositories (SP2) |
| Step 3: branch, detached SHA, unborn `None` | `query_branch` 245 | Met |
| Step 4: Git missing or failing | `resolve_project_with_git` 138-152 | Met; a failure of the new `rev-parse` call follows the same path |
| Step 5: `NotFound` / `NotDirectory` | `resolve_project_with_git` 111-125 | Met |
| Step 6: real-Git tests and injected runner | tests from 450 | Met for the listed cases |
| `mod git_project;` in `main.rs` | `main.rs` 6 | Met; now private as the ticket says |
| AC1 linked Worktree subdirectory | test 505 | Met for ordinary repositories (SP2 otherwise) |
| AC2 plain directory | test 477 | Met |
| AC3 linked Worktree without Git | test 599 | Met |
| AC4 Worktree of a bare repository | test 555 | Met |
| SP1: submodule and separate Git dir | tests 766, 804 | Fixed |
| R21 relative paths and CWD move; 8.1 nested Worktree skipping | none | Outside this ticket |

## Proof evidence

- `revision.txt` matches the pinned commit, and all five recorded exit codes are 0.
- `git-project-tests.log` shows every named AC test passing, plus the submodule, separate-git-dir and inherited-environment tests. Their assertions match the evidence table. The counts do not (SP3).
- `workspace-tests.log` totals 280 passed, 0 failed, matching the claim.
- No row covers a linked Worktree of a submodule or separate-git-dir repository, so the proof does not rule out SP2.
- Two rows are `not run` (external re-review, reviewer panes closed). Both are expected at this stage.

## Declined to judge

- crates/vethal/src/git_project.rs:766 and :804: neither new test adds a linked Worktree, so SP2's case is untested. Owner: Correctness.
- crates/vethal/src/git_project.rs:316: `run_git` still has no timeout. Owner: Correctness.
- crates/vethal/src/git_project.rs:12: clearing inherited Git variables is not in the ticket. Set aside as needed to resolve the requested target, not scope creep.
- crates/vethal/src/git_project.rs:62: `ProjectResolveError::Io` is not in the ticket. Set aside as necessary error reporting.

Verdict: Request changes (1 Required: SP2; 1 Nit: SP3)
