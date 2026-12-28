# Vethal

Vethal is a planned local code search server for AI coding agents, designed to keep all source code on the user's machine. It is not built yet. This glossary defines the canonical domain terms shared across the system design, architecture decisions, and implementation tickets.

## Projects and Workspaces

**Project**:
A local codebase indexed by Vethal, uniquely identified by a **Project Key** derived from its **Main Copy**.
_Avoid_: Repo, codebase, workspace, folder

**Project Key**:
A deterministic identifier derived from the canonical path of a **Project**'s **Main Copy**, used to isolate its **Index** on disk.
_Avoid_: Repo ID, folder hash, workspace key

**Main Copy**:
The primary working tree of a Git repository, which serves as the single indexing source for a **Project** in v1.
_Avoid_: Primary checkout, root repo, base checkout

**Worktree**:
A secondary Git working tree linked to a **Project**'s **Main Copy** on its own branch, which Vethal does not index separately in v1.
_Avoid_: Linked checkout, branch folder, clone

**Allowed Project**:
A **Project** that Vethal is permitted to search, limited to the startup **Project** and any **Project** explicitly registered by the user.
_Avoid_: Whitelisted repo, trusted folder, permitted workspace

## Indexing and Code Structure

**Index**:
A disposable, locally stored searchable representation of a **Project**'s **Main Copy** that can be deleted and rebuilt from source files at any time.
_Avoid_: Database, cache, store

**Piece**:
A single indexed unit of source code (typically one function, method, container definition, or fixed-line fallback window) extracted from a file with its line range, normalized text, and **Token Estimate**.
_Avoid_: Chunk, snippet, block, segment

**Shortened Container**:
A **Piece** representing a class, struct, trait, or similar container whose member bodies are collapsed to `{ ... }` so callers see the outline without paying for every member body.
_Avoid_: Skeleton, stub, summary class

**Symbol Name**:
The canonical identifier of a named **Piece**, written as `Type::member` across all supported languages without namespace or module prefixes.
_Avoid_: Qualified name, FQN, identifier

**Symbol Tail**:
The final segment of a **Symbol Name** after `::` (such as `evaluate` in `PolicyEngine::evaluate`), used for exact short-name lookup.
_Avoid_: Short name, leaf name, method name

**Skip Rule**:
A policy that excludes a file from the **Index** (for secrets, lockfiles, minified assets, binaries, or size limits) while recording the reason for outline queries.
_Avoid_: Ignore pattern, blacklist, exclusion filter

**Token Estimate**:
A lightweight byte-ratio approximation of a **Piece**'s token count used to enforce a **Token Budget** without invoking a model tokenizer.
_Avoid_: Token count, exact tokens

## Search and Replies

**Match Tier**:
One of four ordered search stages (exact full **Symbol Name**, exact **Symbol Tail**, partial **Symbol Name**, and **Word Search**) where Vethal stops at the first stage that produces matches.
_Avoid_: Search level, fallback stage, priority bucket

**Word Search**:
Lexical full-text search over tokenized file paths, **Symbol Names**, and code words, requiring no machine-learning model.
_Avoid_: Keyword search, BM25 search, text search

**Semantic Search**:
Optional meaning-based search powered by a local **Embedding Model**, available only when explicitly enabled by the user.
_Avoid_: AI search, vector search, natural-language search

**Token Budget**:
The upper limit on estimated tokens returned in a single search reply, treated as a ceiling rather than a target to fill.
_Avoid_: Response limit, context cap

**Short Reply**:
A compact search response containing code only for the top matches of the winning **Match Tier**, followed by metadata-only lists of overflow matches and other matching names.
_Avoid_: Compact response, truncated reply

**Scope**:
Optional narrowing constraints applied inside every **Match Tier** of a search, such as path prefix, programming language, or **Piece** kind.
_Avoid_: Filter, query options

## Freshness and Synchronization

**Sync Pass**:
A mutually exclusive indexing run over a **Project**'s **Main Copy** that reconciles added, modified, and deleted files into the **Index**.
_Avoid_: Indexing job, scan, refresh run

**Partial Index**:
The transient state of an **Index** during its initial **Sync Pass**, where searches remain available and flag that coverage is incomplete.
_Avoid_: Incomplete index, warming state

**Stale Result**:
A search result whose underlying file in the **Main Copy** changed on disk after indexing, returned as a location warning without outdated code while a background refresh is queued.
_Avoid_: Dirty result, outdated hit, expired entry

**Worktree-Modified Result**:
A search result whose file in the caller's **Worktree** differs from the indexed **Main Copy**, returned with main-copy code and an explicit warning flag.
_Avoid_: Diverged file, local diff hit

## Post-v1 Extensions

**Embedding Model**:
An optional local model that converts **Pieces** and plain-language questions into comparable vectors for **Semantic Search**.
_Avoid_: LLM, AI model, encoder

**Model Signature**:
A composite fingerprint of an **Embedding Model**'s weights, tokenizer, preprocessing, and splitting rules used to verify whether stored vectors can be reused safely.
_Avoid_: Model hash, model version

**Code Graph**:
A post-v1 index of structural relationships between **Pieces** (such as calls, imports, and inheritance), where every link is labeled certain or possible.
_Avoid_: Call graph, dependency graph, AST graph
