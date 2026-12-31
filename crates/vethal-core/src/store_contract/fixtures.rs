use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::domain::{FileRecord, MatchTier, NameSearchResult, Piece, PieceInfo, PieceInput, Scope};

pub(super) static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(0);

pub(super) const ATOMIC_REL: &str = "src/atomic.rs";
pub(super) const KILLED_RELS: [&str; 2] = ["src/killed_a.rs", "src/killed_b.rs"];

pub(super) const CONCURRENT_ITERATIONS: u64 = 30;
pub(super) const CONCURRENT_WRITER_COUNT: usize = 2;
pub(super) const CONCURRENT_READER_COUNT: usize = 2;

pub(super) struct ConcurrentFile {
    pub(super) rel: &'static str,
    pub(super) writers: &'static [usize],
}

pub(super) const CONCURRENT_FILES: [ConcurrentFile; 3] = [
    ConcurrentFile {
        rel: "src/conc_a.rs",
        writers: &[0],
    },
    ConcurrentFile {
        rel: "src/conc_b.rs",
        writers: &[1],
    },
    ConcurrentFile {
        rel: "src/conc_shared.rs",
        writers: &[0, 1],
    },
];

#[derive(Clone, Copy)]
pub(super) struct FixtureShape {
    pub(super) piece_count: usize,
    pub(super) padding_bytes: usize,
}

pub(super) const ATOMIC_SHAPE: FixtureShape = FixtureShape {
    piece_count: 3,
    padding_bytes: 0,
};
pub(super) const CONCURRENT_SHAPE: FixtureShape = FixtureShape {
    piece_count: 3,
    padding_bytes: 0,
};
pub(super) const KILLED_SHAPE: FixtureShape = FixtureShape {
    piece_count: 24,
    padding_bytes: 4096,
};

pub(super) struct SetFlagOnDrop<'a>(pub(super) &'a AtomicBool);

impl Drop for SetFlagOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

pub(super) struct ContractDir {
    root: PathBuf,
    index: PathBuf,
}

impl ContractDir {
    pub(super) fn new(temp_root: &Path, name: &str) -> Self {
        let id = NEXT_DIR_ID.fetch_add(1, Ordering::Relaxed);
        let root = temp_root.join(format!(
            "vethal-contract-{name}-{}-{id}",
            std::process::id()
        ));
        let index = root.join("index");
        if root.exists() {
            let _ = fs::remove_dir_all(&root);
        }
        fs::create_dir_all(&index)
            .unwrap_or_else(|error| panic!("create contract dir {}: {error}", index.display()));
        Self { root, index }
    }

    pub(super) fn path(&self) -> &Path {
        &self.index
    }

    pub(super) fn control_path(&self) -> &Path {
        &self.root
    }

    pub(super) fn reset(&self) {
        if self.index.exists() {
            fs::remove_dir_all(&self.index)
                .unwrap_or_else(|error| panic!("remove {}: {error}", self.index.display()));
        }
        fs::create_dir_all(&self.index)
            .unwrap_or_else(|error| panic!("recreate {}: {error}", self.index.display()));
    }
}

impl Drop for ContractDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

pub(super) fn concurrent_generation(writer_id: usize, iteration: u64) -> u64 {
    1 + (writer_id as u64) * 1000 + iteration
}

pub(super) fn concurrent_allowed_generations(file: &ConcurrentFile) -> Vec<u64> {
    let mut generations = vec![0];
    for &writer_id in file.writers {
        for iteration in 1..=CONCURRENT_ITERATIONS {
            generations.push(concurrent_generation(writer_id, iteration));
        }
    }
    generations.sort_unstable();
    generations
}

pub(super) fn concurrent_last_generations(file: &ConcurrentFile) -> Vec<u64> {
    file.writers
        .iter()
        .map(|&writer_id| concurrent_generation(writer_id, CONCURRENT_ITERATIONS))
        .collect()
}

pub(super) fn scope_for(rel: &str) -> Scope {
    Scope {
        path_prefix: Some(rel.to_string()),
        language: None,
        kind: None,
    }
}

pub(super) fn make_file_record(rel: &str, marker: &str, indexed_at: i64) -> FileRecord {
    FileRecord {
        rel_path: rel.to_string(),
        sha256: format!("sha256-{marker}"),
        size: marker.len() as u64,
        mtime_ns: 1_700_000_000_000_000_000 + indexed_at,
        language: Some("Rust".to_string()),
        generated: false,
        indexed_at,
    }
}

pub(super) fn make_piece_input(
    rel: &str,
    symbol_name: Option<&str>,
    start_line: u32,
    end_line: u32,
    code: String,
    tokenized_code: String,
) -> PieceInput {
    let symbol_tail = symbol_name
        .and_then(|name| name.rsplit("::").next())
        .map(str::to_string);
    let token_count = (code.len() as f64 / 3.5).ceil() as u32;
    PieceInput {
        info: PieceInfo {
            rel_path: rel.to_string(),
            symbol_name: symbol_name.map(str::to_string),
            symbol_tail,
            trait_name: None,
            chunk_kind: "function".to_string(),
            start_line,
            end_line,
            def_line: Some(start_line),
            part: None,
            part_count: None,
            token_count,
        },
        code,
        tokenized_code,
    }
}

pub(super) fn infos(pieces: &[PieceInput]) -> Vec<PieceInfo> {
    pieces.iter().map(|piece| piece.info.clone()).collect()
}

pub(super) fn fixture_file(rel: &str, generation: u64) -> FileRecord {
    FileRecord {
        rel_path: rel.to_string(),
        sha256: format!("sha256-{generation}"),
        size: 1024 + generation,
        mtime_ns: 1_700_000_000_000_000_000i64 + generation as i64,
        language: Some("Rust".to_string()),
        generated: false,
        indexed_at: generation as i64,
    }
}

pub(super) fn fixture_pieces(rel: &str, generation: u64, shape: FixtureShape) -> Vec<PieceInput> {
    (0..shape.piece_count)
        .map(|index| {
            let symbol = format!("Fixture::gen_{generation}_piece_{index}");
            let start_line = 1 + (index as u32) * 4;
            let end_line = start_line + 2;
            let mut code = format!("fn gen_{generation}_piece_{index}() {{\n    sharedword();\n");
            if shape.padding_bytes > 0 {
                let pattern = format!("// {generation}:{index}:");
                let mut remaining = shape.padding_bytes;
                while remaining > 0 {
                    let chunk = pattern.len().min(remaining);
                    code.push_str(&pattern[..chunk]);
                    remaining -= chunk;
                }
                code.push('\n');
            }
            code.push_str("}\n");
            let tokenized = format!("Fixture gen_{generation}_piece_{index} fn sharedword");
            make_piece_input(rel, Some(&symbol), start_line, end_line, code, tokenized)
        })
        .collect()
}

pub(super) fn fixture_infos(rel: &str, generation: u64, shape: FixtureShape) -> Vec<PieceInfo> {
    fixture_pieces(rel, generation, shape)
        .into_iter()
        .map(|piece| piece.info)
        .collect()
}

pub(super) fn expected_pieces(pieces: &[PieceInput]) -> Vec<Piece> {
    pieces
        .iter()
        .map(|piece| Piece {
            info: piece.info.clone(),
            code: piece.code.clone(),
        })
        .collect()
}

pub(super) fn fixture_expected_pieces(
    rel: &str,
    generation: u64,
    shape: FixtureShape,
) -> Vec<Piece> {
    expected_pieces(&fixture_pieces(rel, generation, shape))
}

pub(super) fn generation_from_symbol(info: &PieceInfo) -> Result<u64, String> {
    let symbol = info.symbol_name.as_deref().ok_or_else(|| {
        format!(
            "piece at {}:{} has no symbol name",
            info.rel_path, info.start_line
        )
    })?;
    let rest = symbol
        .strip_prefix("Fixture::gen_")
        .ok_or_else(|| format!("unexpected symbol name {symbol:?}"))?;
    let (digits, tail) = rest
        .split_once("_piece_")
        .ok_or_else(|| format!("unexpected symbol name {symbol:?}"))?;
    if tail.is_empty() || !tail.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("unexpected symbol name {symbol:?}"));
    }
    digits
        .parse::<u64>()
        .map_err(|_| format!("invalid generation in symbol name {symbol:?}"))
}

pub(super) fn classify_file_record(
    rel: &str,
    record: Option<FileRecord>,
) -> Result<Option<u64>, String> {
    let Some(record) = record else {
        return Ok(None);
    };
    let generation = record
        .sha256
        .strip_prefix("sha256-")
        .and_then(|value| value.parse::<u64>().ok())
        .ok_or_else(|| {
            format!(
                "file record for {rel} has unexpected sha256 {:?}",
                record.sha256
            )
        })?;
    let expected = fixture_file(rel, generation);
    if record != expected {
        return Err(format!(
            "file record for {rel} does not match complete generation {generation}: got {record:?}"
        ));
    }
    Ok(Some(generation))
}

fn summarize_infos(infos: &[PieceInfo]) -> String {
    let sample: Vec<String> = infos
        .iter()
        .take(4)
        .map(|info| {
            format!(
                "{:?}@{}..{}",
                info.symbol_name, info.start_line, info.end_line
            )
        })
        .collect();
    format!("len={} sample={sample:?}", infos.len())
}

pub(super) fn classify_outline(
    rel: &str,
    outline: &[PieceInfo],
    shape: FixtureShape,
) -> Result<Option<u64>, String> {
    let Some(first) = outline.first() else {
        return Ok(None);
    };
    let generation = generation_from_symbol(first)?;
    let expected = fixture_infos(rel, generation, shape);
    if outline != expected.as_slice() {
        return Err(format!(
            "outline for {rel} does not match complete generation {generation}: expected {}, got {}",
            summarize_infos(&expected),
            summarize_infos(outline)
        ));
    }
    Ok(Some(generation))
}

fn summarize_pieces(pieces: &[Piece]) -> String {
    let sample: Vec<String> = pieces
        .iter()
        .take(4)
        .map(|piece| {
            format!(
                "{:?}@{} code_len={}",
                piece.info.symbol_name,
                piece.info.start_line,
                piece.code.len()
            )
        })
        .collect();
    format!("len={} sample={sample:?}", pieces.len())
}

pub(super) fn classify_pieces(
    rel: &str,
    pieces: &[Piece],
    shape: FixtureShape,
) -> Result<Option<u64>, String> {
    let Some(first) = pieces.first() else {
        return Ok(None);
    };
    let generation = generation_from_symbol(&first.info)?;
    let expected = fixture_expected_pieces(rel, generation, shape);
    if pieces != expected.as_slice() {
        return Err(format!(
            "word search for {rel} does not match complete generation {generation}: expected {}, got {}",
            summarize_pieces(&expected),
            summarize_pieces(pieces)
        ));
    }
    Ok(Some(generation))
}

pub(super) fn is_empty_name_result(result: &NameSearchResult) -> bool {
    result.total_matches == 0
        && result.top_pieces.is_empty()
        && result.overflow.is_empty()
        && result.other_names.is_empty()
        && result.other_names_more == 0
}

pub(super) fn classify_name_result(
    rel: &str,
    result: &NameSearchResult,
    shape: FixtureShape,
) -> Result<Option<u64>, String> {
    if is_empty_name_result(result) {
        return Ok(None);
    }
    if result.tier != MatchTier::PartialName {
        return Err(format!(
            "name result for {rel} has unexpected tier {:?}",
            result.tier
        ));
    }
    let Some(first) = result.top_pieces.first() else {
        return Err(format!(
            "name result for {rel} has no top pieces despite reporting matches"
        ));
    };
    let generation = generation_from_symbol(&first.info)?;
    let expected = NameSearchResult {
        tier: MatchTier::PartialName,
        total_matches: shape.piece_count as u64,
        top_pieces: fixture_expected_pieces(rel, generation, shape),
        overflow: Vec::new(),
        other_names: Vec::new(),
        other_names_more: 0,
    };
    if result != &expected {
        return Err(format!(
            "name result for {rel} does not match complete generation {generation}: expected total={} top={} overflow={} other_names={} other_names_more={}, got total={} top={} overflow={} other_names={} other_names_more={}",
            expected.total_matches,
            expected.top_pieces.len(),
            expected.overflow.len(),
            expected.other_names.len(),
            expected.other_names_more,
            result.total_matches,
            result.top_pieces.len(),
            result.overflow.len(),
            result.other_names.len(),
            result.other_names_more
        ));
    }
    Ok(Some(generation))
}
