# ADR-0004: Store Normalized Code Bodies in the Index

## Status
Accepted

## Date
2026-12-27

## Context
Search results return code pieces with UTF-8 BOM removed, `\n` line endings normalized, and container bodies shortened to `{ ... }`. Reconstructing these pieces from disk at query time would require re-reading every matched source file, re-normalizing line endings (554 of 711 text files in one benchmarked Windows project used CRLF), and re-running the parser to collapse container bodies. Meanwhile, a file could change on disk between index lookup and file read, creating inconsistent results.

## Decision
Store a normalized copy of each piece's code inside a dedicated `chunk_bodies` table in SQLite, separate from the `chunks` metadata table so metadata-only queries (such as outlines and overflow lists) stay fast. Search queries fetch metadata and code in a single SQL statement. Treat the Vethal data directory as private local data, enforce strict secret skip rules, and keep all data local to the machine.

## Alternatives Considered

### Store only file paths and byte/line offsets, reading code from disk on query
- Pros: Saves approximately 3 to 8 MB per test project and avoids storing plaintext code in the index directory.
- Cons: Adds disk I/O and tree-sitter re-parsing for shortened containers on every query, complicates CRLF line-ending normalization, and risks TOCTOU mismatches if files change mid-query.
- Rejected: Small disk savings do not justify the query complexity and consistency risks.

## Consequences
- Searches will return consistent, pre-shortened code in a single SQL statement with no tree-sitter overhead at query time.
- The index directory contains plaintext copies of indexed source code and must be treated as private (local drives only, never synced to cloud storage).
- Secret exclusion rules (`.env*`, private keys, credentials) are a security boundary and must be expanded and tested before general indexing (Milestone 1.3).
