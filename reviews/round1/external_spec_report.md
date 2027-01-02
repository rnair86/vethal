# External Spec review: issue #25 @ 4733ce23e9fee6a9192f634587f19ba6278e5f7d vs origin/main

Reviewer: Claude Code, `claude-opus-5-6`, low effort. Axis: Spec (SP). Whole diff read in one pass.

**Verdict: Approve.** No Critical or Required findings. One Nit (proof provenance) and two FYIs (spec wording).

## Findings

SP1 [Nit][regression] D:\tmp\vethal-proof\25\evidence.md:5: the evidence says every run was on `4733ce2` with a clean tree before the run, but the red, green, fmt, clippy and workspace-test logs were written 19:27:15 to 19:30:56 and the commit was created at 19:31:00 (reflog); also, the linked `fmt-check.log` (19:28:36) contains a formatting diff, not a pass, while `fmt-exit.txt` (19:30:56, value 0) comes from a later run whose log was not kept. Why: the cited artifacts do not prove the pinned revision, and the fmt artifact contradicts its own "pass" row; the code itself is unaffected, because I re-ran all three gates at the SHA and they pass (see below). Fix: re-capture the green, fmt, clippy and test logs at `4733ce2`, or state that they came from the pre-commit working tree, and replace `fmt-check.log`. Spec: "Commands: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`."

## Problems with the spec itself (for the user, no code change requested)

SP2 [FYI][regression] crates/vethal-sqlite/src/search.rs:339: exclusion covers only names shown in `top_pieces`/`overflow`, exactly as specified, so when the winning tier has more rows than the two limits, its unshown names reappear in `other_names`. Why: for a common tail such as `new` with 312 matches and limits 5/5, the unshown `X::new` names compete with, and can crowd out, longer names such as `new_with`, and are counted in both `total_matches` and `other_names_more`; for `PartialName`, `other_names` is always just the unshown remainder of the same tier. Fix: decide whether `other_names` should exclude the whole winning tier; if so, change the issue and design Section 7.2 first. Spec: "Exclude any row whose `c.symbol_name` already appears in the winning tier's `top_pieces` or `overflow`."

SP3 [FYI][regression] crates/vethal-sqlite/src/search.rs:392: with `code_limit = 0` and `list_limit = 0` nothing is shown, so nothing is excluded and `other_names_more` counts the winning exact name itself (by reading: the AC3 fixture would give 8, not 7). Why: literal to the spec, but surprising for a field documented as "additional matching names"; only count-only callers are affected, and no product caller passes 0/0 at this commit (only a test does). Fix: define the count-only case in the spec, or also exclude the winning exact name. Spec: same line as SP2; it omits the case where both limits are 0.

## Requirement coverage

| Item | Result |
|---|---|
| Plan 1: CTE, `LEFT JOIN`, NULLS LAST, path/line/chunk ties in all three tiers | Met, search.rs:26-53, 62-89, 98-126 |
| Plan 2: `?5` from `escape_fts5_term`; bodies gated by `m.rn <= ?3` | Met, search.rs:273, 51, 87, 124 |
| Plan 3: same Deferred snapshot, scope, exclusion, dedupe, limit, count | Met, search.rs:138-165, 257-261, 322-373 |
| Plan 4: fewer than 3 characters skips `other_names` | Met, search.rs:323 |
| Plan 5: existing tests kept, new tests added | Met; the test diff is additions only |
| Contract check for `other_names` and tie-breaks | Met, store_contract/names.rs, wired in tests/contract.rs:40 |
| AC1 | Met, all three tiers tested |
| AC2 | Met; the mixed scored/unscored case needs a raw `chunks_fts` row delete, which evidence.md discloses |
| AC3 | Met; 5 names, `other_names_more` = 2, `parse_low` absent |
| AC4 | Met; `ab`, `NOT`, `A::b` tested, plus quotes and `:::` |
| Out of scope | Respected: no trait, schema, packing, `language` or `kind` change |

Scope creep: none.

## Checks I ran at the pinned SHA (HEAD = SHA, clean tree before and after)

- `cargo fmt --all --check`: exit 0.
- `cargo clippy --all-targets --offline -- -D warnings`: finished with no warnings.
- `cargo test --offline`: 291 passed, 0 failed.
- Red logs show 8 search failures and 1 contract failure, all on behavior assertions. The three mutation logs show the failures evidence.md claims. I did not repeat the mutations.

## Declined to judge

- crates/vethal-sqlite/src/search.rs:161: `OTHER_NAMES_SQL` has no `LIMIT`, so every distinct matching name is sorted and sent to Rust to get the count; cost on a large index is unmeasured. Owner: Security (performance).
- crates/vethal-sqlite/src/search.rs:26, 62, 98: the `fts_scores` CTE and ranking text are repeated in several SQL constants. Owner: Standards.
- Ranking `other_names` by `chunks_fts` rather than `names_fts` BM25: the issue does not name the table for this step; evidence.md records the choice and it matches the CTE in Plan 1. Set aside as outside the spec.
