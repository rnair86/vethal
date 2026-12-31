SP1 [Required][regression] crates/vethal-core/src/split/rust.rs:563: Macro invocations inside impl and trait bodies are skipped because `member_functions` accepts only direct `function_item` children. Why: `impl Stream { cfg_net! { fn connect(&self) {} } }` produces no searchable `Stream::connect` method, even when the impl itself is inside a supported macro. Fix: Recursively process member macro bodies with the enclosing type, trait context, depth budget, and Shortened Container rules preserved. Spec: "Ensure macro-wrapped items obey the same `Type::member`, `trait_name`, Shortened Container, attached doc/attribute, and oversize split rules as top-level items."

**Declined to judge**

None.

Verdict: Request changes.
