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
  token_count INTEGER NOT NULL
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
