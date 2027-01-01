# Vethal System Design

* **Status:** Design only. No Vethal code has been written yet. Phase 0 validation is next (2026-12-27).
* **About the evidence:** the figures here come from prototypes and throwaway test programs. The test data is not published yet, so readers cannot check them.
* **Licence:** Apache 2.0
* **Domain Glossary:** [GLOSSARY.md](../GLOSSARY.md)
* **Architecture Decisions:** [docs/adr/](adr/)

| Label | Meaning |
|---|---|
| **Decided** | Agreed architectural or product decision |
| **Proposed** | Recommended design, not yet confirmed in implementation |
| **Unproven** | Requires a test or benchmark before relying on it |

---

## 1. Executive Summary

Vethal is a planned local Model Context Protocol (MCP) code search server, to be written in Rust, for AI coding agents. It is designed to run on the developer's machine, keep all indexed source code local, and make no cloud calls.

Without a dedicated code index, coding agents rely on `grep` and repeated file reads to locate definitions. With Vethal, an agent will query a symbol by full name, short name, or partial name (for example `PolicyEngine::evaluate`) and receive the relevant code **Pieces** within a **Token Budget**, along with compact metadata for alternative matches.

### 1.1 Delivery Stages (Decided)

| Stage | Scope | Model Required? |
|---|---|---|
| **v1: Word and Symbol Search** | `symbol_search`, `file_outline`, `sync_index`, `list_projects` (proposed), local watcher, multi-project opt-in | No |
| **Post-v1: Optional Semantic Search** | Plain-language conceptual question tool backed by an embedded local model (CPU default, optional DirectML GPU) | Yes, opt-in |
| **v2: Code Graph** | Structural reference lookup ("what uses this?") stored in SQLite | No |

### 1.2 v1 Goals and Non-Goals

**v1 Goal (Decided):** Vethal is a learning-oriented engineering project targeting measurable improvements in agent token consumption and answer accuracy, particularly for named-code searches. Final numeric shipping cutoffs are set by the project owner before the full v1 agent trial (Milestone 2.3).

| Goal | Verification Method |
|---|---|
| Zero external runtime dependencies in v1 (single binary, no Ollama or external server) | v1 builds and runs standalone with no external services |
| Safe concurrent access while multiple agent processes share one **Index** | Multi-process shared-store contract tests on Windows, including killed writers |
| Never return lines for a modified file without marking them `stale` or `worktree_modified` | Stale-file and worktree test suites (Milestones 1.5 and 2.2) |
| Imperceptible search and save latency | Typical name search < 5 ms, single-file save < 20 ms on a local data drive (reconsider storage engine if typical search exceeds 50 ms) |
| Engine-agnostic storage boundary | Shared contract test suite passes without referencing SQLite |
| User-controlled data directory location (no silent fallback) | `--data-dir` and `VETHAL_DATA_DIR` validation tests |

**Explicit Non-Goals for v1:**
- Single query across multiple **Projects** simultaneously
- Network-exposed server or remote/cloud hosting
- Cloud model calls or user-supplied API keys
- Neural reranking
- Plain-language conceptual question tool (deferred to Phase 3 with the embedded model)
- **Code Graph** / "where is this used?" reference resolution (deferred to v2; tool descriptions direct agents to `grep`)
- Separate indexing of Git **Worktrees**

### 1.3 Evidence Boundaries and Existing Tools

To keep design claims grounded in measured evidence:

- **Word-search-only token savings are unproven.** In internal agent tests, name search alone used 26% to 45% more tokens than baseline tools on tasks that named no function, and roughly 5% fewer tokens on tasks that named one. The 18% token reduction measured in later agent tests required the embedded semantic model (Phase 3), and its confidence interval (31% fewer to 11% more) still includes no saving.
- **Plain-language questions are excluded from v1.** Word search alone found 2 of 13 plain-language answers on an initial 40-question set and 0 of 12 on a fresh 24-question set, whereas exact-first name lookup found 13 of 13 named-code answers on the initial set.
- **Comparison with `open-codebase-index`:** On 20 fresh questions, `open-codebase-index` found 11 answers against 8 for Vethal's word search alone. Vethal does not claim superiority over `open-codebase-index` on conceptual questions.
- **Comparison with ctags and editor LSPs:** Untested. Vethal's hypothesized advantages (zero language-server setup, token-budgeted **Short Replies**, **Shortened Containers**, and lexical fallback) remain **unproven** until Milestone 1.6 and Milestone 2.3.

---

## 2. Domain Model

All canonical terms are defined in [GLOSSARY.md](../GLOSSARY.md). Implementation specs, tickets, and code should use these terms consistently (for example **Piece** in domain code and prose rather than mixing "chunk", "snippet", and "block"; SQLite table names retain `chunks` as an internal storage detail).

```mermaid
erDiagram
    PROJECT ||--|| MAIN_COPY : "anchored to"
    PROJECT ||--o{ WORKTREE : "may have"
    MAIN_COPY ||--|| INDEX : "indexed into"
    INDEX ||--o{ FILE_RECORD : "tracks"
    FILE_RECORD ||--o{ PIECE : "split into"
    PIECE ||--|| CHUNK_BODY : "stores normalized text"
```

Key domain invariants:
1. A **Project** is uniquely identified by its **Project Key**, hashed from the canonicalized path of its **Main Copy**.
2. An **Index** is disposable and rebuildable from source files at any time.
3. Every **Worktree** query resolves to its **Main Copy**'s **Index** and returns project-relative paths with explicit staleness or divergence markers.

---

## 3. Requirements Catalogue

Every requirement is numbered (`R1` to `R26`) so downstream slicing (`slicer`) and ticket generation (`write-ticket`) can trace full coverage.

### 3.1 Storage and Concurrency
- **R1 [Decided]:** Provide an engine-agnostic `IndexStore` trait in `vethal-core` with zero SQLite, MCP, or model imports, validated by an engine-agnostic contract test suite.
- **R2 [Decided; changed-piece saving tested on Linux and Windows, multi-agent gains unproven]:** Implement `vethal-sqlite` using bundled SQLite (>= 3.54) in WAL mode with atomic per-file replacement that rewrites only changed **Pieces** (Section 5.4), explicit FTS5 cleanup in the same transaction, and crash safety if a writer is killed mid-save.
- **R3 [Proposed, Unproven; automatic checkpoints decided 2026-12-30]:** Use one dedicated writer connection (behind a mutex) for sync/watcher operations and short-lived reader connections for searches. Use SQLite normal automatic checkpoints (no manual `wal_checkpoint`); whether this bounds WAL growth on long-running servers is unproven and tested in Milestone 1.1.
- **R4 [Decided, Unproven]:** Resolve the data directory strictly in order `--data-dir`, `VETHAL_DATA_DIR`, then OS per-user local data directory; reject missing or network-drive paths with a clear error and no silent fallback.
- **R5 [Decided, Unproven]:** On index corruption or schema/splitter version mismatch, acquire the OS sync lock and auto-rebuild into a new sequenced file (`index-v<N>-<seq>.db`) without overwriting open files on Windows.

### 3.2 Indexing, Splitting, and Token Estimation
- **R6 [Decided]:** Walk files respecting `.gitignore`, skipping nested Git worktrees (`.git` file pointing to `.git/worktrees/`), preserving submodules (`.git/modules/`), and applying **Skip Rules** (secrets, lockfiles, minified files, binaries with null bytes in first 8 KB, files > 512 KB).
- **R7 [Decided]:** Split Rust source files via `tree-sitter` according to the canonical splitting rules (49 fixture files, 221 expected pieces total), including re-parsing code inside Rust macro blocks (such as `cfg_net! { ... }`), **Shortened Containers** (`{ ... }`), attached docs/attributes with `def_line`, splitting over 200 lines / 7,000 bytes, and fallback 80-line / 15-overlap windows for syntax errors or unsupported files.
- **R8 [Decided]:** Split C#, TypeScript, Python, and Go files to pass all 221 fixture pieces across all five languages. Also split `.tsx`, `.js`, `.jsx`, and the script section of `.svelte` files (Section 6.2) **[Decided, Unproven]**; these need new fixtures beyond the 221 pieces.
- **R9 [Decided]:** Estimate tokens using `bytes / 3.5` for general files and `bytes / 3` for Go files.
- **R10 [Decided]:** Normalize **Symbol Names** to `Type::member` (NFC-normalized, no namespace/module prefix), extract **Symbol Tail**, and tokenize search text with whole names plus split identifier parts, relative paths, and trait names.
- **R11 [Decided]:** Store normalized code bodies (BOM stripped, `\n` line endings, shortened containers) in `chunk_bodies` so queries read metadata and code in a single SQL statement.

### 3.3 Search, Ranking, and Reply Formatting
- **R12 [Decided]:** Execute `symbol_search` through four ordered **Match Tiers** (ExactFull -> ExactShort -> PartialName for queries >= 3 chars via trigram FTS5 -> WordSearch via `unicode61` FTS5 with weights path=2, name=10, code=1), stopping at the first tier with matches.
- **R13 [Proposed, Unproven]:** Rank matches within exact and partial tiers using full FTS5 BM25 scores (via CTE `LEFT JOIN` with `NULLS LAST`), breaking ties by relative path then start line, without dropping exact matches that lack an FTS hit.
- **R14 [Decided]:** Return **Short Replies** capped by `maxTokens` (default 3,000) as a ceiling: up to 5 top matches with code, up to 5 metadata-only overflow matches with total match count, and (after exact or partial matches) up to 5 other matching names containing the query text with remaining count. If the first match alone exceeds the budget, truncate at a line boundary with `truncated: true` and full line range.
- **R15 [Decided]:** Escape all user-supplied FTS5 query terms by double-quoting each term and doubling internal quotes; return empty results for empty term lists.
- **R16 [Decided, Unproven]:** Support optional `pathPrefix`, `language`, and `kind` **Scope** filters inside every **Match Tier** of `symbol_search`, returning an error listing allowed values on invalid inputs.

### 3.4 MCP Server, CLI, and Multi-Project Support
- **R17 [Decided]:** In `vethal-mcp`, expose `symbol_search`, `file_outline` (including skip reasons for excluded files), and `sync_index` over MCP `stdio` using `rmcp`, keeping `stdout` strictly protocol-only and setting MCP safety hints (`readOnlyHint`, `destructiveHint`, `idempotentHint`).
- **R18 [Decided]:** Answer MCP `initialize` and `tools/list` immediately (target < 50 ms, unproven) while running initial indexing in the background and marking interim responses `partial_index: true`.
- **R19 [Decided]:** Provide CLI commands `vethal serve`, `vethal sync [--force]`, `vethal doctor`, and `vethal clean [--yes]`, all accepting `--data-dir`.
- **R20 [Proposed, Unproven]:** Support multi-project search via `vethal add <folder>` and MCP tool `list_projects`; reject unregistered `projectPath` values with an error naming `vethal add`; label every reply with project identity and main-copy branch; check non-current projects on demand.

### 3.5 Worktrees, Freshness, and File Watching
- **R21 [Decided]:** Resolve any **Worktree** startup folder or `projectPath` to its **Main Copy** (`git worktree list` first entry, or folder itself if bare), emit project-relative paths, and move `vethal serve`'s current working directory to the data directory at startup so Windows `git worktree remove` is never blocked.
- **R22 [Decided, Accepted with known risk]:** Guard every **Sync Pass** with an OS file lock (never acquired by readers); `sync_index` waits up to 5 s then returns `in_progress`; a watcher encountering a held lock retains pending changes and retries after 10 ms + random 0 to 10 ms jitter. Vethal uses SQLite's normal automatic checkpoints and never issues manual `wal_checkpoint` calls; the benchmark's checkpoint-in-parent option remains evidence only. Collisions with the short retry passed 2 of 3 runs with normal checkpoints and 3 of 4 runs with parent checkpoints. The two failures (p99 498 ms, and p99 2,753 ms with a 5.6 s save) are unexplained. Follow-up issue [#9](https://github.com/rnair86/vethal/issues/9) repeats the collision test on the real storage code and requires that if a save passes the 5 s wait, the agent gets the location with an out-of-date warning, never old code.
- **R23 [Decided, Unproven]:** When a returned file in the **Main Copy** changed on disk since indexing, return `stale: true` with location metadata, omit outdated code, and queue a background refresh; drop deleted files from results.
- **R24 [Decided, Unproven]:** When a returned file differs in the caller's **Worktree**, return main-copy code and line numbers with `worktree_modified: true` (using content comparison such as `size` + `sha256` or `git diff --name-only`, never `mtime`).
- **R25 [Decided]:** Run a filesystem watcher (`vethal-watcher`, using `notify`) by default during `vethal serve` (disable with `--no-watch`), indexing incrementally using `size` + `mtime_ns` fast checks confirmed by SHA-256 (`--force` always checks SHA-256). After acquiring the sync lock, read and hash the file again. Skip it if the hash matches the stored one. Never save pieces split from bytes that no longer match the file on disk.

### 3.6 Validation and Post-v1 Extensibility
- **R26 [Decided]:** Validate contention (Phase 0), search quality (old 40-question regression + 24 new questions + fresh named-code set), real-project speed (`rust-analyzer`), and real-agent token/accuracy impact (Milestones 1.6 and 2.3).

---

## 4. System Architecture

Vethal uses a strict clean architecture where all dependencies point inward toward `vethal-core`. The workspace has five crates (**Decided**), built into one program with no background service. The other crates depend on `vethal-core`, `vethal-core` depends on none of them, and only `vethal` knows about all of them. Anything `vethal-mcp` needs from the program, such as starting a sync, goes through an interface in `vethal-core` that `vethal` provides (**Proposed**).

```mermaid
flowchart TD
    Agent["AI Coding Agent (MCP Client)"] -->|MCP over stdio| Bin["vethal (Binary: CLI and Wiring)"]
    Bin --> Mcp["vethal-mcp (MCP Server)"]
    Bin --> Watch["vethal-watcher (File Changes)"]
    Bin --> SQLite["vethal-sqlite (v1 IndexStore Adapter)"]
    Bin --> Core["vethal-core (Domain Rules, Splitting, Ranking, Budget, Sync)"]
    Mcp --> Core
    Watch --> Core
    SQLite -->|implements IndexStore| Core
    LocalModel["vethal-local (Phase 3 Embedder Adapter)"] -.->|implements Embedder| Core
```

### 4.1 Workspace Crate Responsibilities

| Crate | Responsibility | Forbidden Dependencies |
|---|---|---|
| `vethal-core` | Domain types (`FileRecord`, `Piece`, `PieceInfo`, `Scope`, `NameSearchResult`), splitting, tokenization, ranking logic, token budget packing, sync orchestration, `IndexStore` trait, future `Embedder` trait | SQLite, `rusqlite`, MCP/`rmcp`, Tokio, ONNX, Ollama, `notify` |
| `vethal-sqlite` | `IndexStore` implementation, SQLite DDL, FTS5/trigram queries, writer/reader connection management, versioned rebuild recovery | MCP/`rmcp`, Tokio, model libraries |
| `vethal-watcher` | Filesystem watching (`notify`), debounce, passing changed paths on | SQLite, MCP/`rmcp`, Tokio, model libraries |
| `vethal-mcp` | MCP `stdio` server (`rmcp`), tool definitions and replies | SQLite, `notify`, model libraries |
| `vethal` | CLI (`clap`), project/worktree resolution, file walking, CWD relocation, OS sync lock, adapter wiring | Direct SQL queries (must go through `IndexStore`) |
| `vethal-local` *(Phase 3)* | `Embedder` implementation using local ONNX Runtime (`fastembed` / DirectML), model download verification, vector file management | MCP/`rmcp`, SQLite |

**Async stays inside `vethal-mcp` (Decided 2027-01-01; not built yet, so unproven here).** `rmcp` is async and runs on Tokio, so `vethal-mcp` owns the Tokio runtime. Every other crate stays ordinary blocking Rust, with no `async` functions in their interfaces, including `IndexStore`. SQLite calls, file reads and parsing block anyway, so async would not make them faster.

MCP tools call core through Tokio's `spawn_blocking`, so a slow sync or a wait for a lock does not stall the server's async threads. Once started, a `spawn_blocking` call cannot be aborted: if a client cancels a request, work already running in core still finishes.

### 4.2 Core Storage Interface (`IndexStore`) (Proposed, Unproven)

`IndexStore` speaks exclusively in domain types with no SQL, transactions, or row IDs exposed. `find_name` returns `NameSearchResult` so common names (for example 312 `new` methods in `tokio`) never load hundreds of code bodies.

```rust
// Every tier, PartialName included, returns code for its top pieces.
pub enum MatchTier {
    ExactFull,
    ExactShort,
    PartialName,
    WordSearch,
}

pub struct NameSearchResult {
    pub tier: MatchTier,
    pub total_matches: u64,
    pub top_pieces: Vec<Piece>,       // up to code_limit (5), with code
    pub overflow: Vec<PieceInfo>,     // up to list_limit (5), metadata only
    pub other_names: Vec<PieceInfo>,  // after exact/partial: other names containing query, up to list_limit (5)
    pub other_names_more: u64,        // count of additional matching names beyond other_names
}

pub trait IndexStore: Send + Sync {
    /// Atomically replace all pieces for one file.
    fn replace_file(&self, file: &FileRecord, pieces: &[PieceInput]) -> Result<(), StoreError>;
    fn remove_file(&self, path: &str) -> Result<(), StoreError>;

    fn file(&self, path: &str) -> Result<Option<FileRecord>, StoreError>;
    fn all_files(&self) -> Result<Vec<FileRecord>, StoreError>;
    fn outline(&self, path: &str) -> Result<Vec<PieceInfo>, StoreError>;

    /// Exact full names, then exact short names, then partial names (ranked).
    fn find_name(
        &self,
        name: &str,
        scope: &Scope,
        code_limit: usize,
        list_limit: usize,
    ) -> Result<NameSearchResult, StoreError>;

    /// Best lexical word matches first. Terms are plain words, never engine syntax.
    fn search_words(
        &self,
        terms: &[String],
        scope: &Scope,
        limit: usize,
    ) -> Result<Vec<Piece>, StoreError>;
}
```

**Mandatory Storage Engine Promises** (verified by an engine-agnostic contract test suite):
1. Replacing a file is atomic: readers see either the previous version or the new version, never a mix.
2. Multiple Vethal processes can read and write the same **Index** concurrently.
3. Killing a writer mid-save leaves the **Index** intact and usable.
4. Deleting the **Index** and re-syncing from source reproduces identical search behavior.

### 4.3 Planned Dependencies (Proposed)

| Concern | Crate | Notes |
|---|---|---|
| MCP Server | `rmcp` (`stdio` transport) | Strict `stdout` protocol separation |
| SQLite | `rusqlite` 0.41+ (bundled SQLite >= 3.54) | Needs `contentless_delete=1` FTS5 support; earlier SQLite versions do not lower FTS5 BM25 totals when rows are deleted from `contentless_delete` tables |
| File Walking | `ignore` | Respects `.gitignore` |
| Parsing | `tree-sitter` + 5 language grammars | Rust, C#, TypeScript, Python, Go. `tree-sitter-typescript` also includes the TSX grammar, planned for `.tsx`, `.js`, and `.jsx` (unproven); no Svelte grammar is needed |
| Watching | `notify` | The Windows calls it uses did not block `git worktree remove` in a test; `notify` itself is untested |
| Hashing | `sha2` | File content and project-key hashing |

### 4.4 Architecture Decision Records

Key irreversible or non-obvious decisions are recorded in `docs/adr/`:
- [ADR-0001: Use SQLite with FTS5 and Trigram Indexing for v1 Storage](adr/0001-sqlite-with-fts5-for-v1-storage.md)
- [ADR-0002: Ship Word and Symbol Search in v1 Before Optional Embedded Semantic Search](adr/0002-word-and-symbol-search-before-semantic-search.md)
- [ADR-0003: Index Only the Git Main Copy for Worktrees](adr/0003-index-main-copy-only-for-worktrees.md)
- [ADR-0004: Store Normalized Code Bodies in the Index](adr/0004-store-normalized-code-in-index.md)
- [ADR-0005: Use Short Tiered Replies and Non-Blocking Stale Marking](adr/0005-short-tiered-replies-and-stale-marking.md)
- [ADR-0006: Auto-Rebuild Corrupted Indexes into New Versioned Files](adr/0006-versioned-rebuild-for-corruption-recovery.md)

---

## 5. Storage Design (`vethal-sqlite`)

### 5.1 Engine Benchmark Summary (Decided)

Multi-process benchmarks on a local Windows data drive under normal and 24-thread CPU load established SQLite as the v1 engine (see [ADR-0001](adr/0001-sqlite-with-fts5-for-v1-storage.md)):

| Metric (local Windows data drive, 3 rounds) | SQLite | Tantivy 0.27 | Turso 0.9.0 preview | LanceDB 0.42.1 |
|---|---|---|---|---|
| Concurrent multi-process on Windows | **Yes** | Yes, with custom locks | **No** | Yes |
| Save (index kept open) | **0.5 to 0.6 ms** | 37 to 42 ms | 15 to 18 ms | 48 to 49 ms |
| Save while 8+ processes share index | **2 ms** (p95: 17 to 19 ms) | 154 to 174 ms | Not possible | 106 to 117 ms |
| Retries per shared round | **0** | 98 to 120 | N/A | 18 to 39 |
| Single-file name lookup | **0.3 ms** | **0.3 ms** | 0.8 to 1.1 ms | 4.2 to 4.4 ms |
| Worst-case common word (synthetic) | 68 to 76 ms (~15 ms real code) | **0.06 to 0.07 ms** | 1.1 to 1.6 ms | 3.3 ms |
| Test binary size | **2 MB** | 6 MB | 28 MB | 293 MB |

### 5.2 Data Directory and Project Key (Decided)

1. Resolution order: `--data-dir` -> `VETHAL_DATA_DIR` -> OS per-user local data directory (for example `%LOCALAPPDATA%\vethal` on Windows).
2. If the selected directory does not exist or resides on a network drive, Vethal exits with a clear error and never falls back silently; only the OS per-user default folder may be created when its parent exists on a local drive.
3. **Project Key canonicalization (Proposed):** Before hashing the **Main Copy** path on Windows, resolve junctions/symlinks, strip extended-length `\\?\` prefixes, normalize separators to `/`, and lowercase the path so differing path spellings never split an **Index**.
4. **Index path:** `<data-dir>/<project-key>/index-v1.db` (or `index-v<N>-<seq>.db` after corruption recovery).

### 5.3 Connection Model and Schema

`vethal-sqlite` holds one dedicated writer connection behind a mutex (used exclusively by sync and watcher tasks) and opens short-lived reader connections for queries so searches never block behind background indexing. SQLite normal automatic checkpoints are used and Vethal never issues manual `wal_checkpoint` calls (**decided 2026-12-30**); whether this bounds WAL growth on long-running servers remains **unproven** and is tested in Milestone 1.1.

```sql
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA busy_timeout = 5000;
PRAGMA foreign_keys = ON;

CREATE TABLE index_meta (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
); -- stores schema_version, splitter_version, project_root

CREATE TABLE files (
  file_id    INTEGER PRIMARY KEY,
  rel_path   TEXT NOT NULL UNIQUE,   -- forward slashes, relative to project root
  sha256     TEXT NOT NULL,          -- SHA-256 of original file bytes
  size       INTEGER NOT NULL,
  mtime_ns   INTEGER NOT NULL,
  language   TEXT,
  generated  INTEGER NOT NULL DEFAULT 0,
  indexed_at INTEGER NOT NULL
);

CREATE TABLE chunks (
  chunk_id    INTEGER PRIMARY KEY AUTOINCREMENT,
  file_id     INTEGER NOT NULL REFERENCES files(file_id) ON DELETE CASCADE,
  symbol_name TEXT,                  -- 'Type::member', NFC-normalized
  symbol_tail TEXT,                  -- 'member', for exact short-name lookup
  trait_name  TEXT,
  chunk_kind  TEXT NOT NULL,
  start_line  INTEGER NOT NULL,      -- 1-based, inclusive
  end_line    INTEGER NOT NULL,
  def_line    INTEGER,
  part        INTEGER,
  part_count  INTEGER,
  token_count INTEGER NOT NULL,
  fingerprint BLOB NOT NULL          -- 32-byte SHA-256, see Section 5.4
);
CREATE INDEX idx_chunks_file   ON chunks(file_id);
CREATE INDEX idx_chunks_symbol ON chunks(symbol_name);
CREATE INDEX idx_chunks_tail   ON chunks(symbol_tail);

-- Separated from chunks so metadata-only queries (outlines, overflow lists) stay fast
CREATE TABLE chunk_bodies (
  chunk_id INTEGER PRIMARY KEY REFERENCES chunks(chunk_id) ON DELETE CASCADE,
  code     TEXT NOT NULL             -- BOM removed, \n line endings, shortened containers
);

-- Word search index; rowid = chunks.chunk_id
CREATE VIRTUAL TABLE chunks_fts USING fts5(
  rel_path, symbol_name, tokenized_code,
  content='', contentless_delete=1,
  tokenize="unicode61 remove_diacritics 2 tokenchars '_'"
);

-- Partial symbol-name index; rowid = chunks.chunk_id
CREATE VIRTUAL TABLE names_fts USING fts5(
  symbol_name,
  content='', contentless_delete=1,
  tokenize='trigram'
);
```

### 5.4 Saving Only Changed Pieces (Decided, single-writer tested on Linux and Windows)

The `IndexStore` interface does not change. `replace_file` still receives every **Piece** in the file, and `vethal-sqlite` works out what to write.

1. **Fingerprint:** SHA-256 of `symbol_name`, `code` and `tokenized_code`. Prefix each field with its length, and encode a missing name differently from an empty one. Any change to splitting, normalization or search-word rules must bump `splitter_version`.
2. **Matching:** Inside the write transaction, read the file's stored fingerprints and match them to the new pieces. Pair identical fingerprints in `start_line` order.
3. **Matched pieces:** Keep `chunk_id`, `chunk_bodies` and both FTS5 rows. Update other `chunks` columns only if they differ.
4. **Unmatched pieces:** Delete old ones, including their FTS5 rows, and insert new ones.
5. **File row:** Update it in place and keep `file_id`. Never use `INSERT OR REPLACE` on `files`, because it deletes the row and cascades to every piece.

Vectors (Milestone 3.1) need their own key, because this fingerprint leaves out the path.

Evidence: in a throwaway Linux test of 182 one-line edits (one writer, no readers), the median save fell from about 2.1 ms to 0.6 ms and log writes from 292 KB to 101 KB. In two throwaway Windows runs using SQLite 3.55.0 (93 Rust files, 3,127 pieces, 219 one-line edits; one writer, no readers, rough splitter), files with 30 or more pieces (n=102) had median save 13.05 ms whole vs 2.33 ms changed pieces in run 1, and 11.75 ms vs 2.38 ms in run 2. Both indexes matched a fresh index on matches, line numbers, code, 10/10 top-10 order and BM25 scores. Multi-agent gains and Vethal's real splitter are unproven.

---

## 6. Indexing, Splitting, and Token Estimation

```mermaid
flowchart LR
    Change["File Added or Changed"] --> Skip{"Matches Skip Rule?"}
    Skip -->|Yes| RecordSkip["Exclude; file_outline reports reason"]
    Skip -->|No| Split["Split into Pieces (tree-sitter or 80-line window)"]
    Split --> Tok["Tokenize Search Words & Estimate Tokens"]
    Tok --> Tx["Atomic replace_file (chunks + chunk_bodies + FTS5)"]
```

### 6.1 Skip Rules (Decided)

In addition to `.gitignore` and nested Git worktrees:
- **Secrets:** `.env*` (excluding `.env.example`, `.env.sample`, `.env.template`), `*.pem`, `*.key`, `*.p12`, `id_rsa*`. Expand before Milestone 1.3 to cover additional credential patterns (such as `*.pfx`, `credentials*.json`, `appsettings.*.json`).
- **Noise:** lockfiles and minified files.
- **Large or binary:** files larger than 512 KB, or containing a null byte (`0x00`) within the first 8 KB.

`file_outline` reports when and why a file was skipped so agents do not mistake skipped files for empty files.

### 6.2 Splitting Rules (Decided)

The canonical behavioral specification for code splitting is the 49-file, 221-piece fixture suite (if prose and fixtures disagree, the fixtures win):
- **Supported languages (v1):** Rust, C#, TypeScript, Python, Go. All other text files use 80-line windows with 15 lines of overlap.
- **TSX and JavaScript (Decided, Unproven):** Split `.tsx`, `.js`, and `.jsx` files with the TSX grammar from `tree-sitter-typescript`. How well it reads plain `.js` is untested.
- **Svelte (Decided, Unproven):** Find each `<script>` section in a `.svelte` file and split it with the TypeScript grammar, keeping line numbers from the original file. Cover the rest of the file (markup and styles) with 80-line windows.
- **Symbol naming:** Normalize to `Type::member` across all languages without module or namespace prefixes.
- **Shortened Containers:** Classes, structs, traits, and similar containers receive their own **Piece** with member bodies collapsed to `{ ... }`.
- **Metadata & line boundaries:** Attached doc comments, attributes, and decorators belong to the **Piece**; `def_line` marks the definition line itself.
- **Size ceiling:** Any single **Piece** exceeding 200 lines or 7,000 bytes is split into numbered parts (`part`, `part_count`).
- **Rust macro re-parsing:** Re-parse code inside Rust macro invocations (such as `cfg_net! { ... }`); without this, standard parsing missed 549 of 4,612 functions in `tokio`.
- **Syntax error recovery:** Keep every named definition recovered by `tree-sitter` and cover unparsed regions with 80-line fallback windows.

### 6.3 Token Estimation and Search Word Tokenization (Decided)

- **Token Estimate:** `bytes / 3.5` for general files; `bytes / 3` for Go (at `3.5`, 42% of Go packs overflowed a 4,000-token budget vs 1.8% at `3`; Go fixture token counts must be regenerated before Milestone 2.1).
- **Search words:** Preserve each identifier intact and append split sub-words (`parseAuthHeader` -> `parseAuthHeader parse auth header`). Index the relative file path and trait name (when present). Apply Unicode NFC normalization to all indexed names, text, and queries.

---

## 7. Search, Ranking, and Interfaces

### 7.1 MCP Tools

| Tool | Read-Only? | Inputs | Returns | MCP Safety Hints |
|---|---|---|---|---|
| `symbol_search` | Yes | `symbol`, `pathPrefix?`, `language?`, `kind?`, `maxTokens?` (default 3000), `projectPath?` | Tiered **Short Reply** within **Token Budget**, plus project/branch header and freshness flags | `readOnlyHint: true`, `destructiveHint: false`, `idempotentHint: true` |
| `file_outline` | Yes | `relPath`, `projectPath?` | **Symbol Names**, kinds, line ranges, **Token Estimates** (no code), or skip reason | `readOnlyHint: true`, `destructiveHint: false`, `idempotentHint: true` |
| `sync_index` | No (index only) | `force?`, `projectPath?` | Counts of added/updated/removed files, or `in_progress` | `readOnlyHint: false` |
| `list_projects` *(Proposed)* | Yes | None | Registered **Allowed Projects**, main-copy paths, branches, and index status | `readOnlyHint: true`, `destructiveHint: false`, `idempotentHint: true` |

Tool descriptions explicitly instruct agents to:
1. Open the corresponding relative path in their own working directory before editing (because results come from the **Main Copy**).
2. Use `grep` for "where is this used?" queries until the v2 **Code Graph** ships.

### 7.2 Tiered Search Execution and Short Replies

```mermaid
flowchart LR
    Q["Query"] --> T1["1. ExactFull (symbol_name)"]
    T1 -->|0 hits| T2["2. ExactShort (symbol_tail)"]
    T2 -->|0 hits| T3["3. PartialName (trigram, len >= 3)"]
    T3 -->|0 hits| T4["4. WordSearch (FTS5 BM25)"]
    T1 -->|hits| Fresh["Freshness & Worktree Check"]
    T2 -->|hits| Fresh
    T3 -->|hits| Fresh
    T4 -->|hits| Fresh
    Fresh --> Pack["Fit Token Budget & Short Reply"]
```

1. **Stop at first non-empty tier:** Only the winning tier returns code bodies. Optional **Scope** filters (`pathPrefix`, `language`, `kind`) apply inside every tier before deciding whether a tier matched.
2. **Ranking within tiers (Proposed, Unproven):** Rank matches by FTS5 BM25 score (`path=2`, `name=10`, `code=1`) via a CTE `LEFT JOIN` (`NULLS LAST`), breaking ties by `rel_path` then `start_line`. Common words are never stripped (stop-word removal reduced recall below 50% document frequency and never improved total score).
3. **Short Reply structure (Decided):**
   - **Code section:** Top 5 matches from the winning tier that fit within `maxTokens` (for `WordSearch`, continue filling up to `maxTokens`). If the first match alone exceeds `maxTokens`, return its prefix cut at a line boundary with `truncated: true` and its full `start_line..=end_line`.
   - **Overflow list:** Up to 5 additional matches from the winning tier (metadata only: path, line, full name), plus total match count (for example `312 matches`) and a hint to narrow with full name or `pathPrefix`.
   - **Other matching names (after ExactFull, ExactShort, or PartialName):** Up to 5 distinct symbol names containing the query text that were not already shown (metadata only), plus `other_names_more` count.
4. **Partial-name trigram evidence:** On synthetic partial-name tests (160 queries each), adding `names_fts` (0.1 to 0.9 MB disk overhead, < 0.01 ms per piece on write) improved top-10 hits from 117 to 151 (whole-word parts), 0 to 68 (prefixes), and 1 to 87 (suffixes). Real-agent usage frequency remains **unproven**.

### 7.3 CLI Commands

| Command | Behavior |
|---|---|
| `vethal serve [--data-dir <dir>] [--no-watch]` | Start MCP server over `stdio`, relocate CWD to data dir, begin background sync + watcher |
| `vethal sync [--force] [--data-dir <dir>]` | Run a synchronous **Sync Pass** (`--force` hashes every file) |
| `vethal add <folder> [--data-dir <dir>]` *(Proposed)* | Register an additional **Allowed Project** |
| `vethal doctor [--data-dir <dir>]` | Print active data dir, disk usage, resolved **Main Copy**, index counts, and skipped files |
| `vethal clean [--yes] [--data-dir <dir>]` | List and remove superseded/orphaned index files (prompts unless `--yes`) |

---

## 8. Worktrees, Freshness, and Failure Modes

### 8.1 Project and Worktree Resolution

1. Resolve target folder in order: `projectPath` tool argument -> MCP `roots` -> startup current directory -> walk up to `.git`.
2. If the resolved folder is a Git **Worktree**, map it to the **Main Copy** (first entry of `git worktree list`). If the repository is bare (no main working tree), index the folder itself.
3. **CWD relocation (Decided):** Immediately after turning relative CLI paths (such as `--data-dir`) into absolute paths, `vethal serve` changes its process current working directory to the data directory so it never blocks `git worktree remove` on Windows.
4. **Nested worktree skipping:** During directory traversal, inspect any `.git` file before descending into subdirectories; skip directories whose `.git` file points into `.git/worktrees/`, while continuing to index submodules pointing into `.git/modules/`.

### 8.2 Multi-Project Access Control (Proposed, Unproven)

- Agents may only query **Allowed Projects** (the startup project and projects explicitly registered with `vethal add <folder>`). Any other `projectPath` returns an error instructing the user to run `vethal add`.
- Only the startup project is actively watched; other registered projects are checked for changes on demand during search, returning `partial_index: true` while syncing.

### 8.3 Failure Handling Matrix

| Condition | Vethal Behavior | Status |
|---|---|---|
| **Main Copy** file changed on disk since indexing | Mark result `stale: true`, return location metadata without outdated code, queue background refresh under OS lock. Note: saved line numbers may no longer match disk | Decided (details unproven) |
| Returned file differs in caller's **Worktree** | Return main-copy code and line numbers with `worktree_modified: true` (detected via `size` + `sha256` or `git diff --name-only`, never `mtime`) | Decided (checking method unproven) |
| Returned file deleted on disk | Omit result from reply | Decided |
| Process killed mid-save | Transaction rolls back; previous version remains intact; next sync repeats work | Decided |
| Concurrent **Sync Pass** running | `sync_index` waits up to 5 s then returns `in_progress`; watcher retains dirty paths and retries after 10 ms + 0..10 ms random jitter | Decided (accepted with known risk) |
| Save passes the 5 s wait | Agent gets the location with an out-of-date warning, never old code | Decided (follow-up [#9](https://github.com/rnair86/vethal/issues/9)) |
| Corrupted index or schema/splitter mismatch | Acquire OS sync lock, rebuild into new versioned file (`index-v<N>-<seq>.db`); `vethal clean` removes old files later | Decided (unproven) |
| Data dir missing or on network drive | Fail fast with clear error; never fall back silently | Decided |
| Disk full | Preserve existing index and return error | Decided |
| Syntax errors in source file | Index all parser-recovered definitions and cover remainder with 80-line windows | Decided |

**Known Gap:** An edit that preserves both file byte size and `mtime_ns` is not detected until the next change or `sync_index(force: true)`.

---

## 9. Known Engineering Traps (Agent Implementation Guardrails)

Implementers picking up tickets from this specification must account for six known traps. Some come from our tests and some from how SQLite, MCP and Windows behave, and not all have been tested here:

1. **FTS5 ignores `ON DELETE CASCADE`:** Deleting a row from `files` cascades to `chunks` and `chunk_bodies`, but does **not** delete rows from `chunks_fts` or `names_fts`. Always delete FTS5 rows explicitly inside the same transaction.
2. **Raw text breaks FTS5 `MATCH`:** Empty queries throw SQLite syntax errors, and code tokens like `A::b` are parsed as FTS5 operators. Always wrap every term in double quotes (doubling internal `"`), and short-circuit empty term lists to return `Vec::new()`.
3. **Single-statement read consistency:** Fetch `chunks` metadata and `chunk_bodies` code in one SQL statement. Splitting across two statements allows a concurrent writer to replace the file in between.
4. **Rust macro-wrapped definitions:** Standard `tree-sitter` walks skip items inside macro blocks like `cfg_net! { ... }` (losing ~12% of functions in `tokio`). Re-parse macro token bodies explicitly.
5. **MCP `stdio` stdout purity:** Never write logs, warnings, or panics to `stdout`. Route all diagnostics to `stderr` or a log file in the data directory.
6. **Windows handle locks:** Leaving CWD inside a worktree blocks `git worktree remove`, and overwriting an open `.db` fails with `ERROR_SHARING_VIOLATION`. Relocate CWD at startup and use versioned rebuild filenames.

---

## 10. Phases and Milestones

Milestones are ordered to retire the riskiest unknowns first (SQLite contention in Phase 0; real-agent usefulness on Rust in Milestone 1.6 before investing in four more languages and a watcher). Each milestone is scoped to produce roughly 3 to 8 vertical tickets when processed by `slicer`.

```mermaid
flowchart TD
    M01["Phase 0 / M0.1: SQLite Contention Micro-Test"] --> M11["Phase 1 / M1.1: Workspace, IndexStore & SQLite"]
    M11 --> M12["M1.2: Rust Splitter & Token Estimator"]
    M12 --> M13["M1.3: File Walker, Skip Rules & vethal sync"]
    M13 --> M14["M1.4: Tiered Search, Ranking & Budget"]
    M14 --> M15["M1.5: MCP Server, CWD Move & Minimal Freshness"]
    M15 --> M16["M1.6: Exploratory Real-Agent Trial (Rust)"]
    M16 --> M21["Phase 2 / M2.1: C#, TS/JS, Python, Go & Svelte Splitters"]
    M16 --> M22["M2.2: Watcher, Full Freshness, Filters, CLI & Multi-Project"]
    M21 --> M23["M2.3: Full v1 Real-Agent Validation Trial"]
    M22 --> M23
    M23 -.-> M31["Phase 3 / M3.1: Embedded Semantic Search"]
    M23 -.-> M32["Phase 3 / M3.2: Code Graph v2"]
```

---

### Phase 0: Pre-Build Validation Gate

#### Milestone 0.1: Multi-Process SQLite Contention Micro-Benchmark
- **Objective:** Prove SQLite WAL contention stays within acceptable latency under bursty multi-agent save load on a local Windows data drive before writing production code.
- **Requirements Covered:** R2, R3, R22, R26
- **Depends On:** None
- **Deliverables:**
  - Throwaway benchmark harness in `experiments/` using the real `ripgrep` piece corpus (4,343 pieces) and the OS sync lock.
  - **Bulk:** Four synchronized writers save 50 files each every 5 seconds for 45 seconds (1,800 saves). Require max < 5 s.
  - **Everyday:** Four writers run for 20 minutes, one file per save, with independently seeded random gaps of 2–8 seconds. Require p99 < 200 ms and max < 2 s.
  - **Collisions:** Four synchronized writers each save one different file every 5 seconds for 10 minutes (480 saves). Require p99 < 200 ms and max < 2 s, judged separately from everyday.
  - All three run on Windows on D with six readers at 10 queries/s each. Everyday and collisions select across the full corpus using a fixed seed. Require zero reader errors and zero mixed reads for each workload. Measure scheduled due time through commit, including lock waits. Count saves retried and preserve per-save CSVs.
- **Decision (accepted with known risk):** Issue 1 is accepted. Use the 10-20 ms retry (10 ms plus random 0-10 ms) and SQLite normal automatic checkpoints, never manual `wal_checkpoint`; the checkpoint-in-parent benchmark option remains evidence only. Collisions with the short retry passed 2 of 3 runs with normal checkpoints and 3 of 4 runs with parent checkpoints. The two failures (p99 498 ms, and p99 2,753 ms with a 5.6 s save) are unexplained. All results remain recorded in [PR #8](https://github.com/rnair86/vethal/pull/8) and [experiments/sqlite-contention/README.md](../experiments/sqlite-contention/README.md). No further benchmark runs are planned.
- **Follow-up:** Issue [#9](https://github.com/rnair86/vethal/issues/9) repeats the collision test on the real storage code and covers the 5 s wait behavior: the agent gets the location with an out-of-date warning, never old code.
- **Out of Scope:** Production crate setup, tree-sitter parsing, MCP server.

---

### Phase 1: v1 Core Vertical Slice (Rust + MCP)

Phase 1 delivers a complete, usable Rust-only Vethal MCP server to test real-agent value early before expanding language support.

#### Milestone 1.1: Workspace, Core Contracts, and SQLite Store
- **Objective:** Establish the Cargo workspace, clean-architecture crate boundaries, `IndexStore` trait, SQLite implementation, and engine-agnostic contract test suite.
- **Requirements Covered:** R1, R2, R3, R4, R5, R11, R15
- **Depends On:** Milestone 0.1
- **Pre-Milestone Decisions to Finalize:** Exact file layout, named shared-store test list, Project Key hash format and lock file path, cross-process versioned-file discovery mechanism (pointer file vs newest valid file), open-handle check for `clean`, and WAL growth test design.
- **Deliverables:**
  - Cargo workspace (`vethal-core`, `vethal-sqlite`, `vethal`; `vethal-mcp` is added in Milestone 1.5 and `vethal-watcher` in Milestone 2.2).
  - Core domain types (`FileRecord`, `Piece`, `PieceInfo`, `Scope`, `MatchTier`, `NameSearchResult`, `StoreError`) and `IndexStore` trait.
  - `vethal-sqlite` schema, dedicated writer + short-lived reader pool, SQLite normal automatic checkpoints (no manual `wal_checkpoint`), explicit FTS5 delete, changed-piece saving (Section 5.4), FTS5 term escaping, and versioned corruption recovery (`index-v<N>-<seq>.db`).
  - Data directory resolver (`--data-dir`, `VETHAL_DATA_DIR`, local-drive check, Windows path canonicalization).
  - Engine-agnostic storage contract test suite (atomic replace, multi-process concurrency, killed writer crash safety, two-process corruption recovery, WAL growth).
- **Done Check:** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test` pass on Windows, including multi-process killed-writer and corruption-recovery contract tests.
- **Out of Scope:** Tree-sitter splitters, file walking, MCP protocol, CLI subcommands beyond minimal wiring.

#### Milestone 1.2: Rust Code Splitter and Token Estimator
- **Objective:** Implement the Rust `tree-sitter` splitter, fallback windowing, search-word tokenizer, and byte-ratio token estimator.
- **Requirements Covered:** R7, R9, R10
- **Depends On:** Milestone 1.1
- **Deliverables:**
  - Rust splitter handling `Type::member` normalization, **Shortened Containers** (`{ ... }`), attached docs/attributes + `def_line`, 200-line / 7,000-byte chunk splitting, Rust macro body re-parsing (`cfg_net! { ... }`), and syntax-error fallback windows.
  - Unicode NFC normalization and identifier splitting (`parseAuthHeader` -> `parse auth header`).
  - `bytes / 3.5` token estimator (parameterized by language for Milestone 2.1 Go `bytes / 3`).
- **Done Check:** 100% of Rust fixture files and expected pieces in the canonical fixture suite match exactly.
- **Out of Scope:** C#, TypeScript, Python, and Go splitters (deferred to Milestone 2.1).

#### Milestone 1.3: File Walker, Skip Rules, and `vethal sync`
- **Objective:** Build repository discovery, worktree-safe directory traversal, skip rules, incremental hashing, OS sync locking, and the `vethal sync` CLI command.
- **Requirements Covered:** R6, R19 (sync), R21 (resolution/skip), R22 (OS lock), R25 (incremental hash)
- **Depends On:** Milestone 1.2
- **Pre-Milestone Decisions to Finalize:** Expanded secret skip list (`*.pfx`, `credentials*.json`, `appsettings.*.json`), case-sensitive directory handling, local-drive check implementation, and behavior when `git` is unavailable.
- **Deliverables:**
  - `git worktree list` main-copy resolver with bare-repo fallback.
  - Pre-descent `.git/worktrees/` skip check (preserving `.git/modules/` submodules) + `.gitignore` + secret/noise/size/binary skip rules with recorded skip reasons.
  - Incremental sync (`size` + `mtime_ns` fast check, SHA-256 confirm, `--force` full hash) under an OS file lock. Re-read and hash each file after acquiring the lock, and skip files another process has already saved.
  - `vethal sync [--force] [--data-dir <dir>]` command.
- **Done Check:** Syncing a Rust repository populates the index; a second `vethal sync` on an unchanged repository updates 0 files; nested worktrees add 0 duplicates; submodules remain indexed; secret/binary/oversized files are excluded and report skip reasons.
- **Out of Scope:** Filesystem watcher, MCP server, search queries.

#### Milestone 1.4: Tiered Search, FTS5 Ranking, and Token Budget
- **Objective:** Implement four-tier `symbol_search` ranking, **Short Reply** packing, and `file_outline` logic in `vethal-core` and `vethal-sqlite`.
- **Requirements Covered:** R12, R13, R14, R15, R26
- **Depends On:** Milestone 1.3
- **Pre-Milestone Decisions to Finalize:** Exact scoring harness paths and fresh named-code question set.
- **Deliverables:**
  - `find_name` CTE `LEFT JOIN` FTS5 BM25 ranking (`path=2, name=10, code=1`, `NULLS LAST`, path/line tie-breakers) across ExactFull, ExactShort, and PartialName (`names_fts` trigram).
  - `search_words` fallback with safe FTS5 term quoting.
  - **Short Reply** packer (top 5 code, 5 overflow + total count, 5 other matching names + remaining count, oversized first-match line truncation with `truncated: true`).
  - `file_outline` query including skip-reason reporting.
- **Done Check:**
  - Regression check on original 40 questions: >= 22/40 overall and 13/13 names.
  - Fresh 24-question set: >= 11/12 on questions using code words (plain-language questions excluded).
  - Fresh named-code set passes.
  - Speed on `rust-analyzer` on local data drive: typical name search < 5 ms, single-file save < 20 ms.
- **Out of Scope:** `language`/`kind` scope filters (Milestone 2.2), MCP transport (Milestone 1.5).

#### Milestone 1.5: MCP Server, Startup CWD Isolation, and Minimal Freshness Warnings
- **Objective:** Expose v1 tools over MCP `stdio`, start fast with background indexing, protect Windows worktree removal, and ship minimal `stale` and `worktree_modified` warnings before the early agent trial.
- **Requirements Covered:** R17, R18, R21 (CWD move), R23 (minimal), R24 (minimal)
- **Depends On:** Milestone 1.4
- **Pre-Milestone Decisions to Finalize:** Exact JSON response schema for `symbol_search`, `file_outline`, and `sync_index`.
- **Deliverables:**
  - `vethal-mcp` crate run by `vethal serve` (`rmcp` over `stdio`) exposing `symbol_search`, `file_outline`, and `sync_index` with MCP safety annotations and `stdout` isolation.
  - Immediate `initialize` and `tools/list` response (< 50 ms target) with background initial sync and `partial_index: true` flag.
  - Startup CWD relocation to the data directory.
  - Minimal `stale: true` (omit outdated code + queue background refresh) and `worktree_modified: true` (return main-copy code with warning) checks.
- **Done Check:** MCP scoring client receives valid JSON replies over `stdio`; `initialize` responds immediately; edited main-copy files return `stale: true` without outdated code; edited worktree files return `worktree_modified: true`; `git worktree remove` succeeds while `vethal serve` runs.
- **Out of Scope:** Continuous file watcher, `language`/`kind` filters, multi-project registration, `doctor`/`clean` CLI.

#### Milestone 1.6: Exploratory Real-Agent Trial (Rust)
- **Objective:** Measure real coding-agent token usage and answer accuracy with the Rust MCP server against baseline `grep` before investing in four more languages and operational features.
- **Requirements Covered:** R26
- **Depends On:** Milestone 1.5
- **Pre-Milestone Decisions to Finalize:** Task list, model(s), runs per task, and `AGENTS.md` prompt hint variants.
- **Deliverables:**
  - Recorded benchmark runs comparing `vethal` vs baseline `grep` on Rust tasks, including with/without an `AGENTS.md` usage hint and edited-worktree tasks.
  - Decision memo setting numeric pass marks for Milestone 2.3 (or triggering scope adjustments such as worktree overlays if edited-worktree misdirection occurs).
- **Done Check:** Trial completed with raw metrics archived and project owner sets Milestone 2.3 target thresholds (exploratory gate; no hard pass/fail cutoff).
- **Out of Scope:** Shipping all 5 languages or watcher before seeing trial data.

---

### Phase 2: v1 Feature Completion

Phase 2 completes language coverage, real-time watching, filters, maintenance commands, and multi-project support, then validates v1 against fixed pass marks. Milestones 2.1 and 2.2 are parallel-safe once Milestone 1.6 completes.

#### Milestone 2.1: Remaining Language Splitters (C#, TypeScript, Python, Go, plus TSX, JavaScript, and Svelte Scripts)
- **Objective:** Add full `tree-sitter` splitting support for C#, TypeScript, Python, and Go (with `bytes / 3` token estimation for Go), plus `.tsx`, `.js`, `.jsx`, and the script section of `.svelte` files.
- **Requirements Covered:** R8, R9 (Go)
- **Depends On:** Milestone 1.6 (parallel-safe with Milestone 2.2)
- **Pre-Milestone Decisions to Finalize:** Regenerate Go fixture token counts using `bytes / 3`.
- **Deliverables:**
  - `tree-sitter` splitters for C#, TypeScript, Python, and Go conforming to canonical `Type::member`, shortened container, and size-split rules.
  - `.tsx`, `.js`, and `.jsx` splitting with the TSX grammar, and `.svelte` script splitting with the TypeScript grammar (Section 6.2).
  - New fixtures for `.tsx`, `.js`, `.jsx`, and `.svelte`, including Svelte line numbers. These are not part of the existing 49 files and 221 pieces.
  - Go token estimator set to `bytes / 3`.
- **Done Check:** All 221 expected pieces across all 49 existing fixture files, plus all new TSX, JavaScript, and Svelte fixtures, pass `cargo test`.
- **Out of Scope:** Vue (`.vue`) and other languages not listed above (covered by 80-line fallback windows), and linking Svelte markup to the script functions it calls.

#### Milestone 2.2: Watcher, Full Freshness, Filters, CLI Maintenance, and Multi-Project Search
- **Objective:** Complete v1 operational capabilities: live file watching with lock retry jitter, full stale/worktree checks, `language`/`kind` search filters, `doctor`/`clean` CLI, and opted-in multi-project search.
- **Requirements Covered:** R16, R19 (`doctor`, `clean`, `add`), R20, R22 (watcher retry), R23 (full), R24 (full), R25
- **Depends On:** Milestone 1.6 (parallel-safe with Milestone 2.1)
- **Pre-Milestone Decisions to Finalize:** Exact `worktree_modified` check implementation (`size` + `sha256` vs `git diff --name-only`) and latency verification against the 5 ms goal; allowed `chunk_kind` enum list; full watcher/doctor/clean test matrix.
- **Deliverables:**
  - `vethal-watcher` crate: `notify` watcher with debounce and busy-lock retry (10 ms + 0..10 ms jitter); `--no-watch` flag.
  - Full `stale` background refresh queue and `worktree_modified` detection (including tracking caller worktree root per `projectPath`).
  - Optional `language` and `kind` filters in `Scope` with clear error listing allowed values.
  - `vethal add <folder>`, `list_projects` MCP tool, project authorization enforcement, and on-demand sync for non-current projects.
  - `vethal doctor` and `vethal clean [--yes]` (skipping open handles safely on Windows).
- **Done Check:** Integration tests pass on Windows for live edits, deletes, `git worktree remove` during an active sync, invalid filter errors, unauthorized `projectPath` rejection, `doctor` output, and `clean` removal of superseded versioned `.db` files.
- **Out of Scope:** Cross-project single-query search, semantic models, code graph.

#### Milestone 2.3: Full v1 Real-Agent Validation Trial
- **Objective:** Verify v1 across all 5 languages with the watcher active against baseline `grep` and `open-codebase-index` using the pass marks set after Milestone 1.6.
- **Requirements Covered:** R26
- **Depends On:** Milestones 2.1 and 2.2
- **Deliverables:**
  - Full multi-language agent benchmark report comparing Vethal v1 against `grep` and `open-codebase-index`.
- **Done Check:** Meets or exceeds the token consumption and accuracy pass marks set by the project owner prior to the run. If it fails, rethink tool ergonomics before starting Phase 3.
- **Out of Scope:** Phase 3 semantic search or v2 code graph features.

---

### Phase 3: Post-v1 Roadmap (Not in v1)

Everything in Phase 3 is **proposed** unless marked decided, and begins only after v1 passes Milestone 2.3.

#### Milestone 3.1: Optional Embedded Semantic Search
- **Objective:** Add an opt-in plain-language question tool backed by an embedded local **Embedding Model** behind the `Embedder` trait, with zero Ollama requirement.
- **Key Design Constraints:**
  - **Model size cap (Decided):** <= ~500 MB download; never download without explicit user consent; verify file hashes; store in Vethal's data directory.
  - **Candidate models (Proposed):** EmbeddingGemma 300M 4-bit (~197 MB + ~20 MB tokenizer; review Gemma licence before starting) with Apache 2.0 fallbacks Granite Small R2 8-bit (~52 MB + ~2 MB tokenizer) and EmbeddingGemma 2.
  - **Runtime (Proposed):** ONNX Runtime (`fastembed`), CPU default with optional DirectML GPU acceleration (single RX 6800 test: 300 pieces in 29 s batched at 64 vs 43 s for CPU with 8 processes using all cores and 157 s for one process; DirectML is in maintenance mode so keep behind `Embedder`). Cut piece text at 512 tokens.
  - **Vector storage & Model Signature (Proposed):** Store vectors in a separate file keyed by a hash of the exact text given to the model (including path and class name) + **Model Signature** (exact hash of weights, tokenizer, prompt framing, pooling, normalization, dimensions, truncation, splitter version; plus model family tested-compatibility list and canary-vector startup check). Search vectors in memory.
  - **Question tool & reply format (Decided):** Separate question tool appears only when semantic search is enabled. Replies hold up to 10 matches within a 2,000-token budget; pieces <= 250 tokens shown whole; longer pieces show first line plus top 4 lexical 8-line excerpts with omitted line ranges; overflow listed by metadata. Always fall back to word search (with notice) if the model is missing, warming, or failing.
- **Pre-Milestone Gate:** Benchmark CPU indexing speed on a standard laptop, review EmbeddingGemma licence, and evaluate multi-agent memory overhead (~270 MB idle per process; consider shared local broker if needed).

#### Milestone 3.2: Code Graph (v2)
- **Objective:** Answer "what uses this?" structural queries with explicit confidence labels (`certain` or `possible`) stored in ordinary SQLite tables behind `IndexStore`.
- **Agreed Sequence (Untested):**
  1. Lightweight reference links extracted by Vethal's existing `tree-sitter` splitters (marked `certain` or `possible`).
  2. Evaluate SCIP indexers (Rust, TypeScript, Python, C#, `scip-go`) loaded into SQLite for accurate cross-file resolution.
  3. Optional live language servers only if SCIP freshness proves insufficient.
  4. Optionally test graph-assisted search ranking on fresh questions.

#### Milestone 3.3: Additional Model Backends (Later)
- Optional Ollama `Embedder` adapter (4K context, batch size 8, 30-minute keep-alive, connect `127.0.0.1` when `OLLAMA_HOST=0.0.0.0`, non-blocking warm-up).
- Optional user-supplied API / OpenRouter `Embedder` (off by default, explicit cloud-egress warning, keys never stored in index or logs).

---

## 11. Risks and Mitigations

| Risk | Severity | Mitigation |
|---|---|---|
| Word-search-only v1 does not save agents tokens | High | Run exploratory Rust agent trial at Milestone 1.6 before building 4 more languages and watcher; validate again at Milestone 2.3 |
| SQLite write contention spikes under concurrent agent saves | High | Accepted known risk for issue 1: use 10-20 ms retry and SQLite normal automatic checkpoints (no manual `wal_checkpoint`). Collisions with the short retry passed 2 of 3 runs with normal checkpoints and 3 of 4 runs with parent checkpoints; two failures (p99 498 ms, and p99 2,753 ms with a 5.6 s save) are unexplained. Follow-up [#9](https://github.com/rnair86/vethal/issues/9) repeats the collision test on real storage code and requires an out-of-date warning, never old code, if a save passes the 5 s wait |
| Agents misled by stale or worktree-modified code | High | Ship minimal `stale` and `worktree_modified` warnings in Milestone 1.5; test edited-worktree tasks in Milestone 1.6; add worktree overlay later if harm is observed |
| Benchmark overfitting on original 40 questions | Medium | Treat 40 questions as regression-only; gate Milestone 1.4 on 24 new questions (>= 11/12 code-word subset) + fresh named-code set |
| Plaintext code in SQLite + narrow secret skip list | Medium | Enforce local-only data dir, document as private data, expand secret skip patterns before Milestone 1.3 |
| Unbounded SQLite WAL growth on long-running servers | Medium | Keep reader transactions short, use SQLite normal automatic checkpoints (no manual `wal_checkpoint`), test in Milestone 1.1 |
| Windows open-handle lock failures during recovery or worktree removal | Medium | Relocate CWD to data dir at startup; rebuild corrupted indexes into sequenced filenames (`index-v<N>-<seq>.db`); test `git worktree remove` during active sync in Milestone 2.2 |
| Per-process semantic model memory (~270 MB per agent) | Low (Phase 3) | Deferred to Phase 3; evaluate shared local embedding broker if concurrent agents exhaust RAM |

---

## 12. Verification Strategy

Every implementation ticket and milestone PR must pass on Windows:

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Test indexes must be created under Cargo's `target/` directory so tests never pollute user data directories or system drives.

### Consolidated v1 Pass Marks

| Check | Pass Mark | Target Milestone |
|---|---|---|
| SQLite bulk contention | max < 5 s and zero reader errors/mixed reads | Milestone 0.1 |
| SQLite everyday contention | p99 < 200 ms, max < 2 s and zero reader errors/mixed reads | Milestone 0.1 |
| SQLite synchronized collisions | p99 < 200 ms, max < 2 s and zero reader errors/mixed reads | Milestone 0.1 |
| Storage contract promises | All engine-agnostic contract tests pass on Windows, including killed writer and two-process corruption recovery | Milestone 1.1 |
| Splitting accuracy | 100% of Rust fixtures (M1.2); all 221 expected pieces across 49 existing fixture files, plus the new TSX, JavaScript, and Svelte fixtures (M2.1) | Milestones 1.2, 2.1 |
| Search quality | >= 22/40 and 13/13 names (old regression) + >= 11/12 code-word subset on 24 new questions + fresh named-code set | Milestone 1.4 |
| Real-project latency | Typical name search < 5 ms, single-file save < 20 ms on `rust-analyzer` (local data drive) | Milestone 1.4 |
| Worktree & multi-project safety | Relative paths, nested worktrees skipped, submodules kept, `git worktree remove` works during active sync, unregistered `projectPath` rejected | Milestones 1.3, 1.5, 2.2 |
| Real-agent impact | Exploratory measurement (M1.6); meets project owner's pre-set token and accuracy pass marks vs `grep` and `open-codebase-index` (M2.3) | Milestones 1.6, 2.3 |

---

## 13. Change Log

- **2026-12-27:** Created initial public-facing system design document, domain glossary (`GLOSSARY.md`), and six core ADRs (`docs/adr/0001` through `0006`) distilled from stress-test and design-review decisions, structured into Phases 0 through 3 for downstream ticket slicing.
- **2026-12-28:** Split the workspace into five crates: added `vethal-watcher` and `vethal-mcp`.
- **2026-12-28:** Added a file check after acquiring the sync lock (R25).
- **2026-12-28:** Added changed-piece saving (Section 5.4) and raised bundled SQLite to 3.54 or newer (via `rusqlite` 0.41 or newer) so FTS5 BM25 totals stay correct after deletes.
- **2026-12-29:** Added `.tsx`, `.js`, `.jsx`, and `.svelte` script splitting to Milestone 2.1 (decided, untested).
- **2026-12-30:** Decided to use SQLite normal automatic checkpoints and never issue manual `wal_checkpoint`; updated R3, R22, Section 5.3, Milestone 1.1, and the risks table. Historical checkpoint-in-parent benchmark evidence is preserved under `experiments/sqlite-contention/`.
- **2027-01-01:** Decided that async (Tokio) stays inside `vethal-mcp` and MCP tools call core through `spawn_blocking` (Section 4.1).
