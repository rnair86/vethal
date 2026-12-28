# Vethal

**Vethal is still being built. No code has been written yet, so there is nothing to install or run.** This repository holds the design.

Vethal is planned as a small local code search server for AI coding agents, written in Rust and used through the Model Context Protocol (MCP). The aim is that an agent can ask for a function or type by name and get back just that code, while the code and the index stay on your machine.

## Plan

| Stage | What it adds | Needs a model? |
|---|---|---|
| v1 | Search by symbol name and by words in the code, file outlines, sync | No |
| Later | Optional search from a plain-language question, using a local model | Yes, opt-in |
| Version 2 | A code graph that answers "what uses this?" | No |

## What is not proven

- That Vethal saves an agent tokens. In early tests with a prototype, name search alone did not show an overall saving.
- That it works as described. The measurements in these documents come from prototypes and throwaway test programs, and the test data is not published yet.

## Documents

- [System design](docs/vethal_system_design.md)
- [Glossary](GLOSSARY.md)
- [Architecture decision records](docs/adr/)

## Licence

[Apache 2.0](LICENSE).
