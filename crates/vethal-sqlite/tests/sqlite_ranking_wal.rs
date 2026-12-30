//! SQLite white-box tests for BM25 freshness after edits/removals and WAL bounds.
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::params;
use vethal_core::domain::{FileRecord, PieceInput};
use vethal_core::store::IndexStore;
use vethal_sqlite::SqliteIndexStore;

mod common;
mod support;
use common::*;
use support::TestDir;

fn wal_path(db_path: &Path) -> PathBuf {
    let mut path = db_path.as_os_str().to_os_string();
    path.push("-wal");
    PathBuf::from(path)
}

#[derive(Debug, Clone, PartialEq)]
struct ScoreRow {
    rel_path: String,
    symbol_name: Option<String>,
    start_line: u32,
    score: f64,
}

fn bm25_scores(db_path: &Path, term: &str) -> Vec<ScoreRow> {
    let conn = raw_conn(db_path);
    let quoted = format!("\"{}\"", term.replace('"', "\"\""));
    let mut stmt = conn
        .prepare(
            "SELECT f.rel_path, c.symbol_name, c.start_line,
                    bm25(chunks_fts, 2.0, 10.0, 1.0) AS score
             FROM chunks_fts
             JOIN chunks c ON c.chunk_id = chunks_fts.rowid
             JOIN files f ON f.file_id = c.file_id
             WHERE chunks_fts MATCH ?1
             ORDER BY score, f.rel_path, c.start_line, c.symbol_name",
        )
        .expect("prepare BM25 query");
    stmt.query_map(params![quoted], |row| {
        Ok(ScoreRow {
            rel_path: row.get(0)?,
            symbol_name: row.get(1)?,
            start_line: row.get(2)?,
            score: row.get(3)?,
        })
    })
    .expect("query BM25 scores")
    .collect::<Result<Vec<_>, _>>()
    .expect("collect BM25 scores")
}

fn index_fresh(store: &SqliteIndexStore, items: &[(FileRecord, Vec<PieceInput>)]) {
    for (file, pieces) in items {
        store
            .replace_file(file, pieces)
            .expect("insert piece into fresh index");
    }
}

fn ranking_pieces(version: &str) -> Vec<PieceInput> {
    let rel = "src/ranking.rs";
    (0..12u32)
        .map(|index| {
            let symbol = format!("rank::item_{index:02}");
            let repetitions = usize::try_from(index + 1).expect("small index");
            let code = format!(
                "fn item_{index:02}() {{\n    {}\n}}\n",
                "shared(); ".repeat(repetitions)
            );
            let mut tokenized = format!("rank item_{index:02} {version}");
            for repeat in 0..repetitions {
                tokenized.push_str(&format!(" shared shared_{repeat}"));
            }
            piece(
                rel,
                Some(&symbol),
                "function",
                index * 4 + 1,
                index * 4 + 3,
                &code,
                &tokenized,
            )
        })
        .collect()
}

fn extra_pieces(version: &str) -> Vec<PieceInput> {
    let rel = "src/extra.rs";
    (0..3u32)
        .map(|index| {
            let symbol = format!("extra::item_{index:02}");
            let repetitions = usize::try_from(index + 1).expect("small index");
            let code = format!(
                "fn extra_{index:02}() {{\n    {}\n}}\n",
                "shared(); ".repeat(repetitions)
            );
            let mut tokenized = format!("extra item_{index:02} {version}");
            for repeat in 0..repetitions {
                tokenized.push_str(&format!(" shared extra_shared_{repeat}"));
            }
            piece(
                rel,
                Some(&symbol),
                "function",
                index * 4 + 1,
                index * 4 + 3,
                &code,
                &tokenized,
            )
        })
        .collect()
}

fn transient_pieces(version: &str) -> Vec<PieceInput> {
    let rel = "src/transient.rs";
    vec![
        piece(
            rel,
            Some("transient::kept"),
            "function",
            1,
            2,
            "fn kept() { shared(); final(); }\n",
            &format!("transient kept {version} shared final"),
        ),
        piece(
            rel,
            Some("transient::temp"),
            "function",
            4,
            5,
            "fn temp() { shared(); }\n",
            &format!("transient temp {version} shared temp_marker"),
        ),
    ]
}

fn disappearing_pieces(version: &str) -> Vec<PieceInput> {
    let rel = "src/disappearing.rs";
    vec![piece(
        rel,
        Some("gone::item"),
        "function",
        1,
        2,
        "fn item() { shared(); }\n",
        &format!("gone item {version} shared gone_marker"),
    )]
}

#[test]
fn many_replacements_and_removals_match_fresh_index_in_bm25_scores() {
    let edited_dir = TestDir::new("vethal-sqlite", "bm25-edited");
    let fresh_dir = TestDir::new("vethal-sqlite", "bm25-fresh");
    let edited = open_store(&edited_dir);
    let fresh = open_store(&fresh_dir);
    let edited_db = edited_dir.path().join("index-v1.db");
    let fresh_db = fresh_dir.path().join("index-v1.db");
    let ranking_rel = "src/ranking.rs";
    let extra_rel = "src/extra.rs";
    let transient_rel = "src/transient.rs";
    let disappearing_rel = "src/disappearing.rs";

    index_fresh(
        &edited,
        &[
            (file_record(ranking_rel, "v0", 0), ranking_pieces("draft0")),
            (file_record(extra_rel, "v0", 0), extra_pieces("draft0")),
            (
                file_record(transient_rel, "v0", 0),
                transient_pieces("draft0"),
            ),
            (
                file_record(disappearing_rel, "v0", 0),
                disappearing_pieces("draft0"),
            ),
        ],
    );

    for round in 1..=60 {
        let version = format!("draft{round}");
        edited
            .replace_file(
                &file_record(ranking_rel, &version, round as i64),
                &ranking_pieces(&version),
            )
            .expect("intermediate ranking replacement");
        edited
            .replace_file(
                &file_record(extra_rel, &version, round as i64),
                &extra_pieces(&version),
            )
            .expect("intermediate extra replacement");
    }

    let final_ranking_file = file_record(ranking_rel, "final", 1_000);
    let final_ranking_pieces = ranking_pieces("final");
    edited
        .replace_file(&final_ranking_file, &final_ranking_pieces)
        .expect("final ranking replacement");
    let final_extra_file = file_record(extra_rel, "final", 1_001);
    let final_extra_pieces = extra_pieces("final");
    edited
        .replace_file(&final_extra_file, &final_extra_pieces)
        .expect("final extra replacement");
    edited
        .remove_file(transient_rel)
        .expect("remove transient file");
    edited
        .remove_file(disappearing_rel)
        .expect("remove disappearing file");

    index_fresh(
        &fresh,
        &[
            (final_ranking_file, final_ranking_pieces),
            (final_extra_file, final_extra_pieces),
        ],
    );

    for term in ["shared", "final", "ranking", "extra", "draft0", "draft60"] {
        let edited_scores = bm25_scores(&edited_db, term);
        let fresh_scores = bm25_scores(&fresh_db, term);
        assert_eq!(
            edited_scores.len(),
            fresh_scores.len(),
            "match count differs for {term}"
        );
        for (edited_row, fresh_row) in edited_scores.iter().zip(&fresh_scores) {
            assert_eq!(edited_row.rel_path, fresh_row.rel_path);
            assert_eq!(edited_row.symbol_name, fresh_row.symbol_name);
            assert_eq!(edited_row.start_line, fresh_row.start_line);
            assert!(
                (edited_row.score - fresh_row.score).abs() < 1e-9,
                "BM25 score differs for {term} at {:?}: {} vs {}",
                edited_row.symbol_name,
                edited_row.score,
                fresh_row.score
            );
        }
    }

    let shared_scores = bm25_scores(&edited_db, "shared");
    assert_eq!(shared_scores.len(), 15);
    assert!(
        shared_scores
            .iter()
            .any(|row| row.symbol_name.as_deref() == Some("rank::item_00"))
    );
    assert!(
        shared_scores
            .iter()
            .any(|row| row.symbol_name.as_deref() == Some("extra::item_00"))
    );
    assert!(
        shared_scores
            .iter()
            .all(|row| row.symbol_name.as_deref() != Some("transient::kept"))
    );
    assert!(chunks_fts_hits(&edited_db, "\"draft0\"").is_empty());
    assert!(chunks_fts_hits(&edited_db, "\"temp_marker\"").is_empty());
    assert!(chunks_fts_hits(&edited_db, "\"gone_marker\"").is_empty());
    assert!(!chunks_fts_hits(&edited_db, "\"final\"").is_empty());
    assert_eq!(stored_pieces(&edited_db), stored_pieces(&fresh_db));
    assert_fts_consistent(&edited_db);
    assert_fts_consistent(&fresh_db);
}

#[test]
fn wal_stays_bounded_over_250_replacements_that_change_every_piece() {
    let dir = TestDir::new("vethal-sqlite", "wal-growth");
    let store = open_store(&dir);
    let db_path = dir.path().join("index-v1.db");
    let rel = "src/wal.rs";

    fn wal_pieces(rel: &str, version: usize) -> Vec<PieceInput> {
        (0..4)
            .map(|index| {
                let words: Vec<String> = (0..120)
                    .map(|word| format!("word_{version}_{index}_{word}"))
                    .collect();
                let code = format!("fn piece_{index}() {{\n    {}\n}}\n", words.join(" "));
                let tokenized = format!("wal piece_{index} {}", words.join(" "));
                piece(
                    rel,
                    Some(&format!("wal::piece_{index}")),
                    "function",
                    index * 10 + 1,
                    index * 10 + 8,
                    &code,
                    &tokenized,
                )
            })
            .collect()
    }

    store
        .replace_file(&file_record(rel, "v0", 0), &wal_pieces(rel, 0))
        .expect("initial WAL index");
    let wal_file = wal_path(&db_path);
    let mut sizes = Vec::with_capacity(250);

    for version in 1..=250 {
        store
            .replace_file(
                &file_record(rel, &format!("v{version}"), version as i64),
                &wal_pieces(rel, version),
            )
            .expect("replacement that changes every piece");
        sizes.push(
            fs::metadata(&wal_file)
                .expect("WAL file metadata after commit")
                .len(),
        );
    }

    let max_wal = *sizes.iter().max().expect("WAL size samples");
    assert!(
        max_wal <= 8 * 1024 * 1024,
        "WAL grew past 8 MiB under normal automatic checkpoints: max={max_wal} final={}",
        sizes.last().copied().unwrap_or(0)
    );
    assert!(chunks_fts_hits(&db_path, "\"word_0_0_0\"").is_empty());
    assert!(chunks_fts_hits(&db_path, "\"word_1_0_0\"").is_empty());
    assert_eq!(chunks_fts_hits(&db_path, "\"word_250_0_0\"").len(), 1);
    assert_eq!(raw_chunks(&db_path).len(), 4);
    assert_eq!(table_count(&db_path, "chunks_fts"), 4);
    let final_pieces = wal_pieces(rel, 250);
    assert_eq!(
        store.outline(rel).expect("final WAL outline"),
        infos(&final_pieces)
    );
    assert_eq!(names_fts_hits(&db_path, "\"wal\"").len(), 4);
    assert_fts_consistent(&db_path);
}
