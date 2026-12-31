# Standards and Design re-review ΓÇö Issue #26

**Verdict: Approve**

- **Previous revision:** `c307f2400bce437bf2dd231b2d43638f00c4f967`
- **Reviewed revision:** `3455ae49f6a3d359158701389ca140f4cf7f4263`
- **Scope:** Delta since the previous review, checked against the full pinned diff.
- **Evidence status:** Static inspection. Runtime behavior remains independently unproven. No code was installed, built, executed, or modified.

## Previous findings

| ID | Severity | Status | Evidence at reviewed revision |
|---|---|---|---|
| ST1 | Required | **Resolved** | `crates/vethal-core/Cargo.toml:12-13` pins both parser and grammar dependencies to exact versions. |
| ST2 | Required | **Resolved** | `split/normalize.rs:78` exposes the existing line offsets. `split/mod.rs:69` passes them into the Rust splitter. |
| ST3 | Required | **Resolved** | `split/rust.rs:865-866` delegates tests to `split/rust/tests.rs`. The production module is now 866 lines. |
| ST4 | Optional | **Resolved** | `split/rust.rs:414` introduces `emit_container`, shared by implementation and trait processing at lines 452 and 461. |
| ST5 | Optional | **Resolved** | `split/rust.rs:138` combines comment and error collection into `collect_line_masks`, called once at line 849. |
| ST7 | Nit | **Resolved** | `split/rust.rs:212-220` removes the impossible zero-based start-line check. |
| ST8 | Nit | **Resolved** | `split/rust.rs:597-601` removes the redundant empty-input return from error-gap processing. |
| ST9 | Nit | **Unresolved** | `split/rust.rs:784-786` retains the empty-input branch. The entry-point guard at line 834 still makes it unreachable through the sole construction path at line 848. |

ST6 was optional and excluded from the requested resolution checks.

## New findings

**None.** No new Standards and Design finding warrants ST10.

The shared fallback-window assembly also removes the previously identified duplication between Rust and ordinary fallback processing. No new ADR conflict or glossary drift was identified in the delta.

## Evidence assessment

The supplied `20261231T191510Z/rust_splitter_tests.log` reports **30 passed, 0 failed**. This is author-supplied evidence and was not independently reproduced.

## Summary

| Classification | Count |
|---|---:|
| Previous required findings resolved | 3/3 |
| Previous optional findings requested for verification resolved | 2/2 |
| Previous nits resolved | 2/3 |
| Remaining nits | 1 |
| New findings | 0 |
| Outstanding merge-blocking ST findings | 0 |

## Declined to judge

- `crates/vethal-sqlite/src/schema.rs:15` ΓÇö `SPLITTER_VERSION` remains `"1"` despite changed splitting rules and the version-bump requirement in `docs/vethal_system_design.md:329`. Previously referred to Spec (SP).
- `crates/vethal-core/src/split/rust.rs:375` ΓÇö Macro invocation bodies remain anonymous blocks without structural re-parsing. Explicitly outside issue #26 and deferred to issue #29. Owner: Spec (SP).

**Final ST verdict: Approve.** All three required findings are resolved. ST9 remains a non-blocking nit.
