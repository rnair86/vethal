//! Single-statement search queries backed by SQLite FTS5.

use rusqlite::{Connection, TransactionBehavior, params};
use vethal_core::domain::{MatchTier, NameSearchResult, Piece, PieceInfo, Scope};
use vethal_core::query::{build_fts5_match_query, escape_fts5_term, normalize_query_term};
use vethal_core::store::StoreError;

use crate::error::map_sqlite;
use crate::store::SqliteIndexStore;

const WORD_SEARCH_SQL: &str = "
SELECT f.rel_path, c.symbol_name, c.symbol_tail, c.trait_name, c.chunk_kind,
       c.start_line, c.end_line, c.def_line, c.part, c.part_count, c.token_count,
       b.code
FROM chunks_fts
JOIN chunks c ON c.chunk_id = chunks_fts.rowid
JOIN files f ON f.file_id = c.file_id
JOIN chunk_bodies b ON b.chunk_id = c.chunk_id
WHERE chunks_fts MATCH ?1
  AND (?2 IS NULL OR substr(f.rel_path, 1, length(?2)) = ?2)
ORDER BY bm25(chunks_fts, 2.0, 10.0, 1.0), f.rel_path, c.start_line, c.chunk_id
LIMIT ?3";

const EXACT_FULL_ROWS_SQL: &str = "
WITH matched AS (
  SELECT c.chunk_id, f.rel_path, c.symbol_name, c.symbol_tail, c.trait_name,
         c.chunk_kind, c.start_line, c.end_line, c.def_line, c.part, c.part_count,
         c.token_count,
         ROW_NUMBER() OVER (ORDER BY f.rel_path, c.start_line, c.chunk_id) AS rn,
         COUNT(*) OVER () AS total_matches
  FROM chunks c
  JOIN files f ON f.file_id = c.file_id
  WHERE c.symbol_name = ?1
    AND (?2 IS NULL OR substr(f.rel_path, 1, length(?2)) = ?2)
)
SELECT m.rel_path, m.symbol_name, m.symbol_tail, m.trait_name, m.chunk_kind,
       m.start_line, m.end_line, m.def_line, m.part, m.part_count, m.token_count,
       b.code, m.rn, m.total_matches
FROM matched m
LEFT JOIN chunk_bodies b ON b.chunk_id = m.chunk_id AND m.rn <= ?3
WHERE m.rn <= ?4
ORDER BY m.rn";

const EXACT_FULL_COUNT_SQL: &str = "
SELECT COUNT(*)
FROM chunks c
JOIN files f ON f.file_id = c.file_id
WHERE c.symbol_name = ?1
  AND (?2 IS NULL OR substr(f.rel_path, 1, length(?2)) = ?2)";

const EXACT_SHORT_ROWS_SQL: &str = "
WITH matched AS (
  SELECT c.chunk_id, f.rel_path, c.symbol_name, c.symbol_tail, c.trait_name,
         c.chunk_kind, c.start_line, c.end_line, c.def_line, c.part, c.part_count,
         c.token_count,
         ROW_NUMBER() OVER (ORDER BY f.rel_path, c.start_line, c.chunk_id) AS rn,
         COUNT(*) OVER () AS total_matches
  FROM chunks c
  JOIN files f ON f.file_id = c.file_id
  WHERE c.symbol_tail = ?1
    AND (?2 IS NULL OR substr(f.rel_path, 1, length(?2)) = ?2)
)
SELECT m.rel_path, m.symbol_name, m.symbol_tail, m.trait_name, m.chunk_kind,
       m.start_line, m.end_line, m.def_line, m.part, m.part_count, m.token_count,
       b.code, m.rn, m.total_matches
FROM matched m
LEFT JOIN chunk_bodies b ON b.chunk_id = m.chunk_id AND m.rn <= ?3
WHERE m.rn <= ?4
ORDER BY m.rn";

const EXACT_SHORT_COUNT_SQL: &str = "
SELECT COUNT(*)
FROM chunks c
JOIN files f ON f.file_id = c.file_id
WHERE c.symbol_tail = ?1
  AND (?2 IS NULL OR substr(f.rel_path, 1, length(?2)) = ?2)";

const PARTIAL_ROWS_SQL: &str = "
WITH matched AS (
  SELECT c.chunk_id, f.rel_path, c.symbol_name, c.symbol_tail, c.trait_name,
         c.chunk_kind, c.start_line, c.end_line, c.def_line, c.part, c.part_count,
         c.token_count,
         ROW_NUMBER() OVER (ORDER BY f.rel_path, c.start_line, c.chunk_id) AS rn,
         COUNT(*) OVER () AS total_matches
  FROM names_fts
  JOIN chunks c ON c.chunk_id = names_fts.rowid
  JOIN files f ON f.file_id = c.file_id
  WHERE names_fts MATCH ?1
    AND (?2 IS NULL OR substr(f.rel_path, 1, length(?2)) = ?2)
)
SELECT m.rel_path, m.symbol_name, m.symbol_tail, m.trait_name, m.chunk_kind,
       m.start_line, m.end_line, m.def_line, m.part, m.part_count, m.token_count,
       b.code, m.rn, m.total_matches
FROM matched m
LEFT JOIN chunk_bodies b ON b.chunk_id = m.chunk_id AND m.rn <= ?3
WHERE m.rn <= ?4
ORDER BY m.rn";

const PARTIAL_COUNT_SQL: &str = "
SELECT COUNT(*)
FROM names_fts
JOIN chunks c ON c.chunk_id = names_fts.rowid
JOIN files f ON f.file_id = c.file_id
WHERE names_fts MATCH ?1
  AND (?2 IS NULL OR substr(f.rel_path, 1, length(?2)) = ?2)";

fn empty_name_result() -> NameSearchResult {
    NameSearchResult {
        tier: MatchTier::ExactFull,
        total_matches: 0,
        top_pieces: Vec::new(),
        overflow: Vec::new(),
        other_names: Vec::new(),
        other_names_more: 0,
    }
}

fn sql_limit(limit: usize) -> i64 {
    i64::try_from(limit).unwrap_or(i64::MAX)
}

fn map_piece_info(row: &rusqlite::Row<'_>) -> rusqlite::Result<PieceInfo> {
    Ok(PieceInfo {
        rel_path: row.get(0)?,
        symbol_name: row.get(1)?,
        symbol_tail: row.get(2)?,
        trait_name: row.get(3)?,
        chunk_kind: row.get(4)?,
        start_line: row.get(5)?,
        end_line: row.get(6)?,
        def_line: row.get(7)?,
        part: row.get(8)?,
        part_count: row.get(9)?,
        token_count: row.get(10)?,
    })
}

fn map_piece(row: &rusqlite::Row<'_>) -> rusqlite::Result<Piece> {
    Ok(Piece {
        info: map_piece_info(row)?,
        code: row.get(11)?,
    })
}

struct NameRow {
    info: PieceInfo,
    code: Option<String>,
    row_number: i64,
    total_matches: i64,
}

fn map_name_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<NameRow> {
    Ok(NameRow {
        info: map_piece_info(row)?,
        code: row.get(11)?,
        row_number: row.get(12)?,
        total_matches: row.get(13)?,
    })
}

pub(crate) fn search_words(
    store: &SqliteIndexStore,
    terms: &[String],
    scope: &Scope,
    limit: usize,
) -> Result<Vec<Piece>, StoreError> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let Some(match_query) = build_fts5_match_query(terms) else {
        return Ok(Vec::new());
    };

    let connection = store.open_reader()?;
    let mut stmt = connection.prepare(WORD_SEARCH_SQL).map_err(map_sqlite)?;
    let rows = stmt
        .query_map(
            params![match_query, scope.path_prefix.as_deref(), sql_limit(limit)],
            map_piece,
        )
        .map_err(map_sqlite)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(map_sqlite)
}

pub(crate) fn find_name(
    store: &SqliteIndexStore,
    name: &str,
    scope: &Scope,
    code_limit: usize,
    list_limit: usize,
) -> Result<NameSearchResult, StoreError> {
    let Some(normalized) = normalize_query_term(name) else {
        return Ok(empty_name_result());
    };

    let mut connection = store.open_reader()?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Deferred)
        .map_err(map_sqlite)?;
    let result = find_name_in_snapshot(&transaction, &normalized, scope, code_limit, list_limit)?;
    transaction.commit().map_err(map_sqlite)?;
    Ok(result)
}

fn find_name_in_snapshot(
    connection: &Connection,
    normalized: &str,
    scope: &Scope,
    code_limit: usize,
    list_limit: usize,
) -> Result<NameSearchResult, StoreError> {
    let path_prefix = scope.path_prefix.as_deref();

    for (tier, rows_sql, count_sql) in [
        (
            MatchTier::ExactFull,
            EXACT_FULL_ROWS_SQL,
            EXACT_FULL_COUNT_SQL,
        ),
        (
            MatchTier::ExactShort,
            EXACT_SHORT_ROWS_SQL,
            EXACT_SHORT_COUNT_SQL,
        ),
    ] {
        let tier_query = NameTierQuery {
            tier,
            rows_sql,
            count_sql,
            query: normalized,
            path_prefix,
            code_limit,
            list_limit,
        };
        if let Some(result) = query_name_tier(connection, &tier_query)? {
            return Ok(result);
        }
    }

    if normalized.chars().count() >= 3 {
        let Some(match_query) = escape_fts5_term(normalized) else {
            return Ok(empty_name_result());
        };
        let tier_query = NameTierQuery {
            tier: MatchTier::PartialName,
            rows_sql: PARTIAL_ROWS_SQL,
            count_sql: PARTIAL_COUNT_SQL,
            query: &match_query,
            path_prefix,
            code_limit,
            list_limit,
        };
        if let Some(result) = query_name_tier(connection, &tier_query)? {
            return Ok(result);
        }
    }

    Ok(empty_name_result())
}

struct NameTierQuery<'a> {
    tier: MatchTier,
    rows_sql: &'a str,
    count_sql: &'a str,
    query: &'a str,
    path_prefix: Option<&'a str>,
    code_limit: usize,
    list_limit: usize,
}

fn query_name_tier(
    connection: &Connection,
    request: &NameTierQuery<'_>,
) -> Result<Option<NameSearchResult>, StoreError> {
    let code_limit = sql_limit(request.code_limit);
    let row_cap = sql_limit(request.code_limit.saturating_add(request.list_limit));
    if row_cap == 0 {
        let total: i64 = connection
            .query_row(
                request.count_sql,
                params![request.query, request.path_prefix],
                |row| row.get(0),
            )
            .map_err(map_sqlite)?;
        if total <= 0 {
            return Ok(None);
        }
        return Ok(Some(NameSearchResult {
            tier: request.tier,
            total_matches: u64::try_from(total).map_err(|_| invalid_count(total))?,
            top_pieces: Vec::new(),
            overflow: Vec::new(),
            other_names: Vec::new(),
            other_names_more: 0,
        }));
    }

    let mut stmt = connection.prepare(request.rows_sql).map_err(map_sqlite)?;
    let rows = stmt
        .query_map(
            params![request.query, request.path_prefix, code_limit, row_cap],
            map_name_row,
        )
        .map_err(map_sqlite)?;
    let rows: Vec<NameRow> = rows.collect::<Result<_, _>>().map_err(map_sqlite)?;
    let Some(first) = rows.first() else {
        return Ok(None);
    };
    if first.total_matches <= 0 {
        return Ok(None);
    }
    let total_matches =
        u64::try_from(first.total_matches).map_err(|_| invalid_count(first.total_matches))?;

    let mut top_pieces = Vec::new();
    let mut overflow = Vec::new();
    for row in rows {
        if row.row_number <= code_limit {
            let code = row.code.ok_or_else(|| {
                StoreError::Corrupted(format!(
                    "stored piece {} at {}:{} is missing its code body",
                    row.info.symbol_name.as_deref().unwrap_or("<unnamed>"),
                    row.info.rel_path,
                    row.info.start_line
                ))
            })?;
            top_pieces.push(Piece {
                info: row.info,
                code,
            });
        } else if overflow.len() < request.list_limit {
            overflow.push(row.info);
        }
    }

    Ok(Some(NameSearchResult {
        tier: request.tier,
        total_matches,
        top_pieces,
        overflow,
        other_names: Vec::new(),
        other_names_more: 0,
    }))
}

fn invalid_count(count: i64) -> StoreError {
    StoreError::Backend(format!("search returned invalid match count {count}"))
}
