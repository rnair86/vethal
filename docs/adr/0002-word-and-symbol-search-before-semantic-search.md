# ADR-0002: Ship Word and Symbol Search in v1 Before Optional Embedded Semantic Search

## Status
Accepted

## Date
2026-12-27

## Context
AI coding agents make two distinct kinds of queries: named-code lookups (such as `PolicyEngine::evaluate` or a partial symbol name) and plain-language conceptual questions. In internal benchmarks, lexical word search found 12 of 13 named-code answers (rising to 13 of 13 with exact-name ranking) and starts in seconds with zero model setup. However, word search found only 2 of 13 plain-language answers on an initial 40-question set and 0 of 12 on a fresh 24-question set. Requiring Ollama to solve plain-language questions would add an external server dependency that many developers do not install.

## Decision
Build Vethal in two stages:
1. **v1 (word and symbol search only):** Ship `symbol_search`, `file_outline`, and `sync_index` with no model dependency and no plain-language question tool.
2. **Post-v1 (optional semantic search):** Add an opt-in plain-language question tool backed by an embedded local model (running inside Vethal via ONNX Runtime, download capped at ~500 MB, CPU default with optional DirectML GPU acceleration), sitting behind an `Embedder` trait. Word search remains the always-available fallback. Ollama and user-key API providers are deferred outside the initial semantic stage.

## Alternatives Considered

### Require Ollama + Harrier 0.6B in v1
- Pros: Strongest conceptual recall measured (31 of 40 overall, 37% concept recall on the initial set; 18 of 24 on the new set).
- Cons: Requires users to install and run Ollama, downloads 639 MB (exceeding the 500 MB cap), and incurs 6 to 8 s cold-start delays.
- Rejected: Violates the zero-dependency local setup goal for v1.

### Expose a plain-language question tool in v1 backed by word search
- Pros: Simpler tool surface from day one.
- Cons: Word search scored 0 of 12 on fresh plain-language questions and used 26% to 45% more tokens than baseline tools on tasks that name no function.
- Rejected: Offering a tool that consistently misses plain-language queries would erode agent trust and waste tokens.

### Use Burn instead of ONNX Runtime for the embedded model
- Pros: Pure Rust, smaller binary (~9 MB vs ~27 MB).
- Cons: Roughly 9x slower on CPU (0.8 vs 7 pieces/s on Granite), could not load the 52 MB quantized model, and crashed the AMD RX 6800 GPU under Vulkan on both attempts.
- Rejected for now: Remains swappable later behind the `Embedder` trait.

## Consequences
- v1 is designed to need no model or server beyond one binary and to answer MCP requests at once (both unproven until built).
- We cannot claim overall token savings for v1 alone until validated in real-agent trials (Milestone 1.6 and Milestone 2.3); the 18% token saving measured in internal agent tests required the embedded semantic model.
- Before the semantic stage begins, the EmbeddingGemma licence terms must be reviewed (Granite Small R2 and EmbeddingGemma 2 are Apache 2.0 fallbacks) and CPU indexing speed must be benchmarked on a standard laptop.
