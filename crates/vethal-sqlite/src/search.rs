//! Search queries backed by SQLite FTS5.

use std::collections::BTreeSet;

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

// `MATERIALIZED` computes the BM25 scores once; without it SQLite flattens
// the virtual-table join into a per-row FTS scan for common names.
const EXACT_FULL_ROWS_SQL: &str = "
WITH fts_scores AS MATERIALIZED (
  SELECT rowid AS chunk_id, bm25(chunks_fts, 2.0, 10.0, 1.0) AS score
  FROM chunks_fts
  WHERE chunks_fts MATCH ?5
),
matched AS (
  SELECT c.chunk_id, f.rel_path, c.symbol_name, c.symbol_tail, c.trait_name,
         c.chunk_kind, c.start_line, c.end_line, c.def_line, c.part, c.part_count,
         c.token_count,
         ROW_NUMBER() OVER (
           ORDER BY (s.score IS NULL) ASC, s.score ASC, f.rel_path ASC,
                    c.start_line ASC, c.chunk_id ASC
         ) AS rn,
         COUNT(*) OVER () AS total_matches
  FROM chunks c
  JOIN files f ON f.file_id = c.file_id
  LEFT JOIN fts_scores s ON s.chunk_id = c.chunk_id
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
WITH fts_scores AS MATERIALIZED (
  SELECT rowid AS chunk_id, bm25(chunks_fts, 2.0, 10.0, 1.0) AS score
  FROM chunks_fts
  WHERE chunks_fts MATCH ?5
),
matched AS (
  SELECT c.chunk_id, f.rel_path, c.symbol_name, c.symbol_tail, c.trait_name,
         c.chunk_kind, c.start_line, c.end_line, c.def_line, c.part, c.part_count,
         c.token_count,
         ROW_NUMBER() OVER (
           ORDER BY (s.score IS NULL) ASC, s.score ASC, f.rel_path ASC,
                    c.start_line ASC, c.chunk_id ASC
         ) AS rn,
         COUNT(*) OVER () AS total_matches
  FROM chunks c
  JOIN files f ON f.file_id = c.file_id
  LEFT JOIN fts_scores s ON s.chunk_id = c.chunk_id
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
WITH fts_scores AS MATERIALIZED (
  SELECT rowid AS chunk_id, bm25(chunks_fts, 2.0, 10.0, 1.0) AS score
  FROM chunks_fts
  WHERE chunks_fts MATCH ?5
),
matched AS (
  SELECT c.chunk_id, f.rel_path, c.symbol_name, c.symbol_tail, c.trait_name,
         c.chunk_kind, c.start_line, c.end_line, c.def_line, c.part, c.part_count,
         c.token_count,
         ROW_NUMBER() OVER (
           ORDER BY (s.score IS NULL) ASC, s.score ASC, f.rel_path ASC,
                    c.start_line ASC, c.chunk_id ASC
         ) AS rn,
         COUNT(*) OVER () AS total_matches
  FROM names_fts
  JOIN chunks c ON c.chunk_id = names_fts.rowid
  JOIN files f ON f.file_id = c.file_id
  LEFT JOIN fts_scores s ON s.chunk_id = c.chunk_id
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

// Ranking for distinct `other_names`: each symbol name keeps its best-ranked
// representative, unscored rows sort last, and ties break by path/line/chunk.
const OTHER_NAMES_SQL: &str = "
WITH fts_scores AS MATERIALIZED (
  SELECT rowid AS chunk_id, bm25(chunks_fts, 2.0, 10.0, 1.0) AS score
  FROM chunks_fts
  WHERE chunks_fts MATCH ?1
),
ranked AS (
  SELECT c.chunk_id, f.rel_path, c.symbol_name, c.symbol_tail, c.trait_name,
         c.chunk_kind, c.start_line, c.end_line, c.def_line, c.part, c.part_count,
         c.token_count, s.score,
         ROW_NUMBER() OVER (
           PARTITION BY c.symbol_name
           ORDER BY (s.score IS NULL) ASC, s.score ASC, f.rel_path ASC,
                    c.start_line ASC, c.chunk_id ASC
         ) AS name_rn
  FROM names_fts
  JOIN chunks c ON c.chunk_id = names_fts.rowid
  JOIN files f ON f.file_id = c.file_id
  LEFT JOIN fts_scores s ON s.chunk_id = c.chunk_id
  WHERE names_fts MATCH ?1
    AND c.symbol_name IS NOT NULL
    AND (?2 IS NULL OR substr(f.rel_path, 1, length(?2)) = ?2)
)
SELECT rel_path, symbol_name, symbol_tail, trait_name, chunk_kind,
       start_line, end_line, def_line, part, part_count, token_count
FROM ranked
WHERE name_rn = 1
ORDER BY (score IS NULL) ASC, score ASC, rel_path ASC, start_line ASC, chunk_id ASC";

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
    let Some(fts_query) = escape_fts5_term(normalized) else {
        return Ok(empty_name_result());
    };

    let mut winning = None;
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
            fts_query: &fts_query,
            path_prefix,
            code_limit,
            list_limit,
        };
        if let Some(result) = query_name_tier(connection, &tier_query)? {
            winning = Some(result);
            break;
        }
    }

    if winning.is_none() && normalized.chars().count() >= 3 {
        let tier_query = NameTierQuery {
            tier: MatchTier::PartialName,
            rows_sql: PARTIAL_ROWS_SQL,
            count_sql: PARTIAL_COUNT_SQL,
            query: &fts_query,
            fts_query: &fts_query,
            path_prefix,
            code_limit,
            list_limit,
        };
        if let Some(result) = query_name_tier(connection, &tier_query)? {
            winning = Some(result);
        }
    }

    if let Some(mut result) = winning {
        if normalized.chars().count() >= 3 {
            attach_other_names(connection, &mut result, &fts_query, path_prefix, list_limit)?;
        }
        return Ok(result);
    }

    Ok(empty_name_result())
}

fn attach_other_names(
    connection: &Connection,
    result: &mut NameSearchResult,
    fts_query: &str,
    path_prefix: Option<&str>,
    list_limit: usize,
) -> Result<(), StoreError> {
    let excluded: BTreeSet<String> = result
        .top_pieces
        .iter()
        .filter_map(|piece| piece.info.symbol_name.clone())
        .chain(
            result
                .overflow
                .iter()
                .filter_map(|info| info.symbol_name.clone()),
        )
        .collect();

    let mut stmt = connection.prepare(OTHER_NAMES_SQL).map_err(map_sqlite)?;
    let rows = stmt
        .query_map(params![fts_query, path_prefix], map_piece_info)
        .map_err(map_sqlite)?;
    let mut other_names = Vec::new();
    let mut total_other = 0u64;
    for row in rows {
        let info = row.map_err(map_sqlite)?;
        let Some(symbol_name) = info.symbol_name.as_deref() else {
            continue;
        };
        if excluded.contains(symbol_name) {
            continue;
        }
        total_other = total_other.saturating_add(1);
        if other_names.len() < list_limit {
            other_names.push(info);
        }
    }
    result.other_names_more = total_other.saturating_sub(other_names.len() as u64);
    result.other_names = other_names;
    Ok(())
}

struct NameTierQuery<'a> {
    tier: MatchTier,
    rows_sql: &'a str,
    count_sql: &'a str,
    query: &'a str,
    fts_query: &'a str,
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
            params![
                request.query,
                request.path_prefix,
                code_limit,
                row_cap,
                request.fts_query
            ],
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::SqliteIndexStore;
    use crate::test_support::TestDir;
    use rusqlite::types::Value;

    #[test]
    fn ranked_name_queries_materialize_fts_scores_once() {
        let dir = TestDir::new("vethal-sqlite-search-unit", "materialized-fts-scores");
        let store = SqliteIndexStore::open(dir.path().join("index-v1.db"), "/project/vethal")
            .expect("open SQLite store");
        let connection = store.open_reader().expect("open reader");
        for (label, sql, values) in [
            (
                "ExactFull",
                EXACT_FULL_ROWS_SQL,
                vec![
                    Value::Text("q".into()),
                    Value::Null,
                    Value::Integer(1),
                    Value::Integer(1),
                    Value::Text("q".into()),
                ],
            ),
            (
                "ExactShort",
                EXACT_SHORT_ROWS_SQL,
                vec![
                    Value::Text("q".into()),
                    Value::Null,
                    Value::Integer(1),
                    Value::Integer(1),
                    Value::Text("q".into()),
                ],
            ),
            (
                "PartialName",
                PARTIAL_ROWS_SQL,
                vec![
                    Value::Text("q".into()),
                    Value::Null,
                    Value::Integer(1),
                    Value::Integer(1),
                    Value::Text("q".into()),
                ],
            ),
            (
                "OtherNames",
                OTHER_NAMES_SQL,
                vec![Value::Text("q".into()), Value::Null],
            ),
        ] {
            let mut stmt = connection
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .expect("prepare query plan");
            let rows = stmt
                .query_map(rusqlite::params_from_iter(values.iter()), |row| {
                    row.get::<_, String>(3)
                })
                .expect("query plan rows");
            let plan: Vec<String> = rows
                .collect::<Result<_, _>>()
                .expect("collect query plan rows");
            assert!(
                plan.iter().any(|line| line == "MATERIALIZE fts_scores"),
                "{label} must materialize fts_scores once: {plan:?}"
            );
        }
    }
}
