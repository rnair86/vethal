# ADR-0003: Index Only the Git Main Copy for Worktrees

## Status
Accepted

## Date
2026-12-27

## Context
Developers and coding-agent workflows frequently create temporary Git worktrees (for example under `.worktrees/` inside the repository or in a sibling directory) on per-issue branches. Indexing every worktree separately multiplies disk usage, indexing time, and watcher handles. Across three benchmarked repositories, 97% to 99% of files in active worktrees were identical to the main copy. However, the remaining 1% to 3% are often the exact files the agent is editing, and on Windows a process whose current working directory is inside a worktree blocks `git worktree remove`.

## Decision
In v1, Vethal indexes only the repository's main copy (the first entry in `git worktree list`, or the folder itself for a bare repository). All search results use project-relative paths, identify the main copy and its branch, and warn when a returned file differs in the caller's worktree (`worktree_modified: true`) while still returning the main-copy code and line numbers. The file walker skips nested worktrees (directories containing a `.git` file pointing into `.git/worktrees/`, while keeping `.git/modules/` submodules). After resolving startup paths, `vethal serve` changes its own current working directory to the data directory so it never locks a worktree on Windows.

## Alternatives Considered

### Index each worktree independently
- Pros: Exact results for branch-local edits and new files.
- Cons: Duplicates 97% to 99% of index storage and indexing work per short-lived worktree and increases Windows file-handle contention.
- Rejected for v1: Too much overhead for temporary worktrees.

### Index main copy plus a per-worktree overlay of changed files
- Pros: Accurate results for edited worktree files without duplicating unchanged files.
- Cons: Adds overlay merge logic, per-worktree watcher management, and garbage collection for deleted worktrees before v1 value is proven.
- Deferred: Revisit if Milestone 1.6 or Milestone 2.3 edited-worktree agent trials show meaningful agent misdirection.

### Omit code for `worktree_modified` files
- Pros: Prevents agents from seeing potentially shifted line numbers.
- Cons: Forces an extra file read even when the change is unrelated to the target symbol.
- Rejected: Returning main-copy code with an explicit `worktree_modified: true` flag and tool instructions to open the local file before editing gives agents context without silent misdirection.

## Consequences
- Code added or edited only in a worktree is not searchable until it reaches the main copy, and line numbers may be offset on modified files.
- Results are only as fresh as the main copy's checked-out commit.
- Checking whether a returned file differs in the worktree must use content comparison (`size` + `sha256` or `git diff --name-only`), never `mtime`, because fresh checkouts rewrite timestamps.
- A minimal version of `worktree_modified` detection ships before the Milestone 1.6 early agent trial so edited-worktree behavior is measured honestly.
