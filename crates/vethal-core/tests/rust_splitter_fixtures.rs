//! Exact parity checks against the canonical Rust chunker fixtures.
//!
//! The canonical archive is read through `VETHAL_CHUNKER_FIXTURES_ZIP` when
//! set, otherwise from the documented local archive location. Fixtures outrank
//! prose, so every Rust fixture piece must match every output field exactly.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use flate2::read::DeflateDecoder;
use serde_json::Value;
use vethal_core::split::split_file;

const DEFAULT_FIXTURES_ZIP: &str =
    r"D:\Projects\CodeIndex\duet\j4-harness+j5lab\vetaal-chunker-fixtures.zip";

fn fixtures_zip_path() -> PathBuf {
    match std::env::var_os("VETHAL_CHUNKER_FIXTURES_ZIP") {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => PathBuf::from(DEFAULT_FIXTURES_ZIP),
    }
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn find_eocd(bytes: &[u8]) -> usize {
    let min = bytes.len().saturating_sub(65_536);
    for offset in (min..=bytes.len().saturating_sub(4)).rev() {
        if bytes[offset..offset + 4] == [0x50, 0x4b, 0x05, 0x06] {
            return offset;
        }
    }
    panic!("fixture archive has no ZIP end-of-central-directory record");
}

fn inflate_entry(method: u16, compressed: &[u8], name: &str) -> Vec<u8> {
    match method {
        0 => compressed.to_vec(),
        8 => {
            let mut decoder = DeflateDecoder::new(compressed);
            let mut output = Vec::new();
            decoder
                .read_to_end(&mut output)
                .unwrap_or_else(|error| panic!("failed to inflate fixture {name}: {error}"));
            output
        }
        other => panic!("fixture archive entry {name} uses unsupported method {other}"),
    }
}

fn read_zip_entries(path: &Path) -> BTreeMap<String, Vec<u8>> {
    let bytes = fs::read(path).unwrap_or_else(|error| {
        panic!("failed to read fixture archive {}: {error}", path.display())
    });
    let eocd = find_eocd(&bytes);
    let entry_count = usize::from(read_u16(&bytes, eocd + 10));
    let central_offset = read_u32(&bytes, eocd + 16) as usize;
    let mut entries = BTreeMap::new();
    let mut cursor = central_offset;
    for _ in 0..entry_count {
        assert_eq!(
            &bytes[cursor..cursor + 4],
            &[0x50, 0x4b, 0x01, 0x02],
            "bad central-directory signature"
        );
        let method = read_u16(&bytes, cursor + 10);
        let compressed_size = read_u32(&bytes, cursor + 20) as usize;
        let name_len = usize::from(read_u16(&bytes, cursor + 28));
        let extra_len = usize::from(read_u16(&bytes, cursor + 30));
        let comment_len = usize::from(read_u16(&bytes, cursor + 32));
        let local_offset = read_u32(&bytes, cursor + 42) as usize;
        let name = String::from_utf8(bytes[cursor + 46..cursor + 46 + name_len].to_vec())
            .expect("fixture archive entry name is UTF-8");
        let local_name_len = usize::from(read_u16(&bytes, local_offset + 26));
        let local_extra_len = usize::from(read_u16(&bytes, local_offset + 28));
        let data_start = local_offset + 30 + local_name_len + local_extra_len;
        let compressed = &bytes[data_start..data_start + compressed_size];
        if name.ends_with('/') {
            cursor += 46 + name_len + extra_len + comment_len;
            continue;
        }
        let data = inflate_entry(method, compressed, &name);
        entries.insert(name, data);
        cursor += 46 + name_len + extra_len + comment_len;
    }
    entries
}

fn load_rust_fixtures(entries: &BTreeMap<String, Vec<u8>>) -> Vec<(String, String, Value)> {
    let mut expected_paths = BTreeSet::new();
    for name in entries.keys() {
        if let Some((_, tail)) = name.split_once("/rust/")
            && tail.ends_with(".expected.json")
        {
            expected_paths.insert(name.clone());
        }
    }
    assert!(
        !expected_paths.is_empty(),
        "no Rust fixture expectations found in archive"
    );

    expected_paths
        .into_iter()
        .map(|expected_name| {
            let source_name = expected_name
                .strip_suffix(".expected.json")
                .expect("expected suffix checked above")
                .to_string();
            assert!(
                source_name.ends_with(".rs"),
                "unexpected Rust fixture name {source_name}"
            );
            let source_bytes = entries
                .get(&source_name)
                .unwrap_or_else(|| panic!("missing Rust fixture source {source_name}"));
            let source = String::from_utf8(source_bytes.clone())
                .unwrap_or_else(|error| panic!("fixture {source_name} is not UTF-8: {error}"));
            let expected_json = entries
                .get(&expected_name)
                .expect("expected path came from map keys");
            let expected: Value = serde_json::from_slice(expected_json)
                .unwrap_or_else(|error| panic!("invalid expected JSON {expected_name}: {error}"));
            let rel_path = source_name
                .split_once("/rust/")
                .map(|(_, tail)| format!("rust/{tail}"))
                .unwrap_or(source_name);
            assert!(
                expected["chunks"].is_array(),
                "fixture {expected_name} has no chunks array"
            );
            (rel_path, source, expected)
        })
        .collect()
}

fn value_str(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
}

fn value_u32(value: &Value, key: &str) -> Option<u32> {
    value
        .get(key)
        .and_then(Value::as_u64)
        .map(|number| u32::try_from(number).expect("fixture line or part number fits u32"))
}

fn expected_tail(symbol: Option<&str>) -> Option<String> {
    symbol.map(|name| name.rsplit("::").next().unwrap_or(name).to_string())
}

fn compare_fixture(rel_path: &str, source: &str, expected: &Value, mismatches: &mut Vec<String>) {
    let expected_chunks = expected["chunks"]
        .as_array()
        .expect("chunks array validated by loader");
    let output = split_file(rel_path, source);

    if output.pieces.len() != expected_chunks.len() {
        mismatches.push(format!(
            "{rel_path}: piece count expected {}, actual {}",
            expected_chunks.len(),
            output.pieces.len()
        ));
    }

    for (index, (actual, expected)) in output.pieces.iter().zip(expected_chunks).enumerate() {
        let label = format!("{rel_path} piece[{index}]");
        let exp_symbol = value_str(expected, "symbol");
        let exp_trait = value_str(expected, "trait");
        let exp_kind = value_str(expected, "kind").expect("fixture kind is a string");
        let exp_start = value_u32(expected, "start_line").expect("fixture start_line");
        let exp_end = value_u32(expected, "end_line").expect("fixture end_line");
        let exp_def = value_u32(expected, "def_line");
        let exp_part = value_u32(expected, "part");
        let exp_parts = value_u32(expected, "part_count");
        let exp_tokens = value_u32(expected, "token_count").expect("fixture token_count");
        let exp_code = value_str(expected, "raw_code").expect("fixture raw_code");
        let exp_tail = expected_tail(exp_symbol.as_deref());

        let checks: [(&str, String, String); 11] = [
            (
                "rel_path",
                rel_path.to_string(),
                actual.info.rel_path.clone(),
            ),
            (
                "symbol_name",
                format!("{exp_symbol:?}"),
                format!("{:?}", actual.info.symbol_name),
            ),
            (
                "symbol_tail",
                format!("{exp_tail:?}"),
                format!("{:?}", actual.info.symbol_tail),
            ),
            (
                "trait_name",
                format!("{exp_trait:?}"),
                format!("{:?}", actual.info.trait_name),
            ),
            (
                "chunk_kind",
                exp_kind.clone(),
                actual.info.chunk_kind.clone(),
            ),
            (
                "start_line",
                exp_start.to_string(),
                actual.info.start_line.to_string(),
            ),
            (
                "end_line",
                exp_end.to_string(),
                actual.info.end_line.to_string(),
            ),
            (
                "def_line",
                format!("{exp_def:?}"),
                format!("{:?}", actual.info.def_line),
            ),
            (
                "part",
                format!("{exp_part:?}"),
                format!("{:?}", actual.info.part),
            ),
            (
                "part_count",
                format!("{exp_parts:?}"),
                format!("{:?}", actual.info.part_count),
            ),
            (
                "token_count",
                exp_tokens.to_string(),
                actual.info.token_count.to_string(),
            ),
        ];
        for (field, expected_value, actual_value) in checks {
            if expected_value != actual_value {
                mismatches.push(format!(
                    "{label} {field}: expected {expected_value}, actual {actual_value}"
                ));
            }
        }
        if exp_code != actual.code {
            mismatches.push(format!(
                "{label} code: expected {exp_code:?}, actual {:?}",
                actual.code
            ));
        }
    }
}

#[test]
fn all_canonical_rust_fixture_pieces_match_exactly() {
    let zip_path = fixtures_zip_path();
    let entries = read_zip_entries(&zip_path);
    let fixtures = load_rust_fixtures(&entries);
    assert_eq!(
        fixtures.len(),
        11,
        "canonical archive must contain all 11 Rust fixtures"
    );

    let mut mismatches = Vec::new();
    for (rel_path, source, expected) in &fixtures {
        compare_fixture(rel_path, source, expected, &mut mismatches);
    }
    assert!(
        mismatches.is_empty(),
        "canonical Rust fixture mismatches ({}):\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}
