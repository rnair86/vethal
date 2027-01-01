# External review: Spec (SP) — re-review 3

Pinned diff: `d42a3169fee1b491829487541150c8839bff07d0..dd7bcff926753b613dd22ea79883800992c34d63` (1 commit; `crates/vethal/src/git_project.rs` +167/-25). Read in one pass.

Previous findings:
- **SP2 is fixed.** A linked Worktree of a submodule now resolves to the submodule's main tree, with `worktree_root` set and the main tree's branch and Project Key. For a `--separate-git-dir` repository, whose main tree Git does not record, it returns `GitUnavailableForWorktree`.
- **SP3 is fixed.** The evidence counts now match the logs (18 passed, 26 filtered out).
- SP1 stays fixed: the repository's own main tree has equal `--git-dir` and `--git-common-dir`, so line 185 still returns `git_root`.

## Findings

No blocking defects found.

SP4 [Optional][pre-existing] crates/vethal/src/git_project.rs:190: A `--separate-git-dir` repository whose metadata directory is itself named `.git` still resolves to the wrong folder. For `git init --separate-git-dir /store/proj/.git work`, Git strips the trailing `/.git` and lists `/store/proj` first. That differs from the common directory, so the check at line 182 misses it and line 190 returns `/store/proj`. Why: a target in `work` gets `main_copy = /store/proj`, `worktree_root = Some(work)` and the wrong Project Key, with no error. The layout is rare; submodules, ordinary linked Worktrees and the separate-git-dir layout already tested are unaffected. Fix: when `git_root` differs from the first entry, compare `--git-dir` with `--git-common-dir` before trusting that entry, and return `git_root` when they are equal. Spec: "`main_copy: PathBuf` (canonical path of Main Copy, or target directory for bare/non-Git folders)"; the spec omits separate Git directories.

SP5 [Optional][regression] crates/vethal/src/git_project.rs:233: A submodule's linked Worktree fails to resolve when the submodule uses per-worktree config. Enabling it through Git (for example with `git sparse-checkout set`) moves `core.worktree` from the common `config` to the main tree's `config.worktree`, which `git config --get` does not read from a linked Worktree. Why: the user gets `GitUnavailableForWorktree` although the main tree can be found. This fails safely: nothing is indexed under a wrong key. Fix: if the first lookup finds nothing, read `core.worktree` from `<common_dir>/config.worktree`. Spec: R21 "Resolve any **Worktree** startup folder or `projectPath` to its **Main Copy**".

SP6 [Nit][pre-existing] D:\tmp\vethal-proof\24\evidence.md: The rows for external review rounds 1 and 2 expect "Both axes Approve", observe "Request changes", and are marked `pass`. Why: two of the 25 rows counted as passed did not meet their own expected result. Fix: mark them `fail (superseded)`, or change the expectation to "findings addressed in the next revision", and adjust the totals. Spec: ticket Verification section, which does not define review rows.

Basis for SP4 and SP5: static reading, not a live run. Checked against `worktree.c` in git v2.56.1: `get_main_worktree` lines 113-139 and `init_worktree_config` lines 1043-1103. The installed build is 2.56.1.windows.2.

## Problems with the spec itself

- FYI: Step 3, ADR-0003, Section 8.1 and R21 equate the Main Copy with the first `git worktree list` entry. That is false for submodules and separate Git directories. The docs should record the behavior now implemented, including the error when the main tree cannot be located.
- FYI: The spec does not say what a submodule inside a superproject's linked Worktree resolves to. Git normally gives it its own repository data, so this code would treat it as a separate project.
- FYI: The ticket cites `private/phase-1/phase-1-plan.md` Decision P1-3, which is not in Git. It was not opened; the ticket's restatement in step 4 was used.

## Coverage table

| Requirement | Code at dd7bcff9 | Result |
|---|---|---|
| Step 1: `ResolvedProject` fields, key and name | `build_resolved` 325, `project_name_for` 341 | Met |
| Step 2: upward `.git` walk; non-Git target | `find_git_entry` 308 | Met |
| Step 3: first stanza, bare anchor, `worktree_root` | `resolve_git_project` 156, `parse_first_worktree` 253 | Met; rare layouts in SP4 and SP5 |
| Step 3: branch, detached SHA, unborn `None` | `query_branch` 278 | Met |
| Step 4: Git missing or failing | `resolve_project_with_git` 138-152 | Met; failures of the new lookups follow the same path |
| Step 5: `NotFound` / `NotDirectory` | `resolve_project_with_git` 111-125 | Met |
| Step 6: real-Git tests and injected runner | tests from 489 | Met |
| `mod git_project;` in `main.rs` | `main.rs` 6 | Met |
| AC1 linked Worktree subdirectory | test 544 | Met |
| AC2 plain directory | test 516 | Met |
| AC3 linked Worktree without Git | test 638 | Met |
| AC4 Worktree of a bare repository | test 594 | Met |
| SP1: submodule and separate Git dir main trees | tests 805, 843 | Fixed |
| SP2: linked Worktrees of those repositories | tests 882, 933 | Fixed |
| R21 relative paths and CWD move; 8.1 nested Worktree skipping | none | Outside this ticket |

## Proof evidence

- `revision.txt` matches the pinned commit, and all six recorded exit codes are 0.
- `git-project-tests.log` shows 18 passed, including both new linked-Worktree tests and every AC test. The new tests' assertions match the evidence table.
- `workspace-tests.log` totals 282 passed, 0 failed, matching the claim.
- `inherited-env-single-thread.log` shows 1 passed.
- No row covers the SP4 or SP5 layouts.
- Two rows are `not run` (this re-review, reviewer panes closed). Both are expected at this stage.

## Declined to judge

- crates/vethal/src/git_project.rs:355: `run_git` still has no timeout. Owner: Correctness.
- crates/vethal/src/git_project.rs:79: the error text says "git is unavailable" even when Git ran and only the Main Copy lookup failed; the appended reason is accurate. Owner: Standards.
- crates/vethal/src/git_project.rs:228: reading `core.worktree` is not in the ticket. Set aside as needed to find the Main Copy, not scope creep.

Verdict: Approve (0 Critical, 0 Required; 2 Optional: SP4, SP5; 1 Nit: SP6)
