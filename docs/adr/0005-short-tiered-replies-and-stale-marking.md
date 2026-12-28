# ADR-0005: Use Short Tiered Replies and Non-Blocking Stale Marking

## Status
Accepted

## Date
2026-12-27

## Context
Two early design assumptions caused problems in testing:
1. Filling `symbol_search` replies up to the 3,000-token budget returned roughly four times more text than `grep` (~2,950 tokens vs 728 to 854 tokens median) because it stuffed extra low-relevance matches into the reply.
2. Re-indexing stale files inline during a search query bypassed the OS sync lock and risked write contention or latency spikes when multiple agents searched concurrently.

## Decision
1. **Short tiered replies:** Treat `maxTokens` (default 3,000) as a ceiling, not a target. Stop at the first matching tier (exact full name, exact short name, partial name, or word search). Return code only for up to 5 top matches in that tier, plus up to 5 metadata-only overflow matches (with total count), plus up to 5 other matching names containing the query text (with remaining count) after exact or partial matches. Word search still fills the budget because the best answer is often not first.
2. **Non-blocking stale marking:** When a search detects that a main-copy file changed on disk since indexing, return the result marked `stale: true` with its location and without outdated code, and queue a background refresh under the OS sync lock instead of re-indexing inline.

## Alternatives Considered

### Fill replies to `maxTokens` across tiers
- Pros: Higher recall in a single call when the first tier misses.
- Cons: Wasted ~2,500 tokens per named lookup in prototype tests, making Vethal substantially more expensive than `grep`.
- Rejected: Defeats Vethal's core token-efficiency goal.

### Omit "other matching names" after exact matches
- Pros: Simpler reply structure.
- Cons: An exact match such as `parse_low` hid longer names like `parse_low_raw`, causing 27 of 31 misses on partial-name prototype tests. Listing 5 extra names raised found-or-listed coverage from 396 to 412 of 416 searches for ~7 extra tokens per reply.
- Rejected: High recall gain for negligible token cost.

### Inline read-repair for stale files during search
- Pros: Search always returns fresh code immediately.
- Cons: Turns read-only searches into writers, bypasses the single-indexer OS lock, and violates the 5 ms typical search latency goal under contention.
- Rejected: Breaks reader/writer separation and multi-process safety.

## Consequences
- Prototype short replies cut median named-lookup cost to 198 tokens (unique names) and 173 tokens (type + method) in 1 call, though real-agent token savings remain unproven until Milestone 1.6.
- `IndexStore::find_name` returns a structured `NameSearchResult` rather than `Vec<Piece>` so common names (such as 312 `new` methods in tokio) never load 312 code bodies.
- For a stale file, returned line numbers may no longer match the current file on disk until the queued background refresh completes.
