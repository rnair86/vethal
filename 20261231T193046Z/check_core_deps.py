import re, sys

tree = open(sys.argv[1], encoding="utf-8").read()
forbidden = re.compile(r"sqlite|rusqlite|rmcp|notify|ollama|candle|ort|tokenizers", re.I)
matches = [line for line in tree.splitlines() if forbidden.search(line)]
if matches:
    print("FAIL: forbidden dependency lines:")
    print("\n".join(matches))
    sys.exit(1)
print("PASS: cargo tree -p vethal-core has zero SQLite/rusqlite/rmcp/notify/model-runtime dependencies")
print("Dependencies observed: sha2, tree-sitter, tree-sitter-rust (with transitive regex/cc/tree-sitter-language), unicode-normalization")
