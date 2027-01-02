# Standards and Design (ST) review: issue #25

Commit: `4733ce23e9fee6a9192f634587f19ba6278e5f7d` against `origin/main` (5 files, +1029/-16). Reviewed by reading only; no build, test or lint was run.

**Verdict: Approve on the ST axis.** No Critical or Required findings; 3 Optional, 2 Nit.

## Findings

ST1 [Optional][regression] crates/vethal-sqlite/src/search.rs:27: possible Duplicated Code: the `fts_scores` CTE is pasted four times (lines 27, 63, 99, 139), the NULLS-LAST ordering four times in window clauses (37, 73, 109, 150) and again at 165, and the `bm25(chunks_fts, 2.0, 10.0, 1.0)` weights now occur five times in this file (23, 28, 64, 100, 140), up from one. Why: the R12/R13 weights are still Proposed/Unproven and likely to be tuned, and a missed copy would silently rank one tier differently. Fix: define the CTE and ordering once (for example a `macro_rules!` literal used through `concat!`, which keeps the SQL `&'static str`) and build all four queries from it.

ST2 [Optional][regression] crates/vethal-core/src/store_contract/names.rs:203: the engine-agnostic contract requires `Different::run` (b.rs) and `Tie::run` (a.rs, z.rs) to be equally relevant, which holds only because the FTS5 BM25 setup gives them equal token counts. Why: R1 (docs/vethal_system_design.md:90) asks for an engine-agnostic contract, and `IndexStore::find_name` promises path order only for tied matches without defining relevance; an engine whose score uses, say, name length could honour the trait and fail this check. Fix: give the tie fixtures the same symbol name and same-shaped paths, and keep cases that depend on FTS5 scoring in `crates/vethal-sqlite/tests/sqlite_search.rs`.

ST3 [Optional][regression] crates/vethal-sqlite/tests/sqlite_search.rs:876: the change grows this file from 874 to 1,530 lines, past the smell baseline's roughly 1,000-line boundary, without a split. Why: word search, tier selection, ranking, other names and concurrency now share one file; the ticket names this file as the target, so this is a judgement call and not a blocker. Fix: move the new `find_name` ranking and `other_names` tests to a sibling test file, with the shared `piece`/`file_record`/`insert_file` helpers in `tests/support`.

ST4 [Nit][regression] crates/vethal-core/src/store_contract.rs:4: the header drops "four" from "four mandatory Vethal storage promises", but docs/vethal_system_design.md:211-215 still lists exactly four promises and none covers name ordering or `other_names`. Why: the suite now enforces a promise the design does not list, so an engine author reading the design would miss it. Fix: add the `find_name` ordering/other-names promise to that list, or describe it in the header as an additional interface check.

ST5 [Nit][regression] crates/vethal-sqlite/src/search.rs:359: dead code: the `let Some(symbol_name) ... else { continue }` branch cannot run because `OTHER_NAMES_SQL` already filters `c.symbol_name IS NOT NULL` (line 158). Why: it is a second, silent guard for one invariant. Fix: keep only one of the two guards; listed only, not deleted.

## Checked, no finding

- Dependency boundaries: no `Cargo.toml` change; the new core module imports only core types and the standard library. All SQL stays in `vethal-sqlite`.
- No trait, domain type or schema DDL change.
- ADRs 0001, 0002 and 0005: storage engine, tier order and the other-matching-names list are consistent. No ADR conflict found.
- Trap 2 (quoting): every `MATCH` value comes from `escape_fts5_term`.
- Trap 3 (read consistency): metadata and code still come from one statement, and the extra `other_names` statement runs in the existing deferred read transaction.
- Glossary: no drift found in new names or comments.
- Evidence labels: R13 and Section 7.2 remain "Proposed, Unproven"; the change makes no ranking-quality claim that would require relabelling.

## Declined to judge

- crates/vethal-sqlite/src/search.rs:138: `OTHER_NAMES_SQL` has no limit and Rust reads every distinct matching name to count the remainder; each attempted tier also runs its own BM25 query. Possible cost on common substrings, not measured. Owner: Security (performance).
- crates/vethal-sqlite/src/search.rs:339: with `code_limit = 0` and `list_limit = 0` nothing is shown, so the exclusion set is empty and `other_names_more` also counts the winning name. Matches the ticket's literal exclusion wording, but may surprise callers. Owner: Spec.
- crates/vethal-sqlite/tests/sqlite_search.rs:1426: the snapshot test relies on thread timing and does not force a write between the tier query and the `other_names` query, so a pass does not guarantee that interleaving was exercised. Owner: Correctness (tests).
- Set aside as outside the spec: `language` and `kind` scope filters are not applied by `find_name` (Milestone 2.2).
- Set aside as outside the spec: Short Reply token-budget packing and `WordSearch` orchestration.
