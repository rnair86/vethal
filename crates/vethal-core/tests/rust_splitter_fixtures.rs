//! Exact parity checks against the canonical Rust chunker fixtures.
//!
//! The checked-in Rust fixture subset under `tests/fixtures/rust/` is copied
//! byte-for-byte from `vetaal-chunker-fixtures.zip` and verified against the
//! canonical manifest hashes. Fixtures outrank prose, so every Rust fixture
//! piece must match every output field exactly.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};
use vethal_core::split::split_file;

fn fixtures_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn load_rust_fixtures() -> Vec<(String, String, Value)> {
    let root = fixtures_root();
    let rust_dir = root.join("rust");
    let mut expected_names = BTreeSet::new();
    let mut source_names = BTreeSet::new();
    for entry in fs::read_dir(&rust_dir)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", rust_dir.display()))
    {
        let name = entry
            .expect("fixture directory entry")
            .file_name()
            .into_string()
            .expect("fixture file name is UTF-8");
        if name.ends_with(".expected.json") {
            expected_names.insert(name);
        } else if name.ends_with(".rs") {
            source_names.insert(name);
        }
    }
    assert_eq!(
        expected_names.len(),
        source_names.len(),
        "every checked-in Rust fixture source must have an expected JSON file"
    );
    let manifest: Value = serde_json::from_slice(
        &fs::read(root.join("manifest.json")).expect("read canonical fixture manifest"),
    )
    .expect("parse canonical fixture manifest");

    expected_names
        .into_iter()
        .map(|expected_name| {
            let source_name = expected_name
                .strip_suffix(".expected.json")
                .expect("expected suffix checked above");
            assert!(
                source_names.contains(source_name),
                "missing checked-in Rust fixture source {source_name}"
            );
            let source_bytes = fs::read(rust_dir.join(source_name))
                .unwrap_or_else(|error| panic!("failed to read {source_name}: {error}"));
            let manifest_key = format!("rust/{source_name}");
            let manifest_entry = manifest
                .get(&manifest_key)
                .unwrap_or_else(|| panic!("manifest missing {manifest_key}"));
            let expected_sha = manifest_entry["sha256"]
                .as_str()
                .expect("manifest sha256 is a string");
            let expected_bytes = manifest_entry["bytes"]
                .as_u64()
                .expect("manifest bytes is a number");
            let mut hasher = Sha256::new();
            hasher.update(&source_bytes);
            let digest = hasher.finalize();
            let mut actual_sha = String::with_capacity(digest.len() * 2);
            for byte in digest {
                write!(&mut actual_sha, "{byte:02x}").expect("writing to String cannot fail");
            }
            assert_eq!(
                actual_sha, expected_sha,
                "checked-in fixture {source_name} does not match canonical manifest sha256"
            );
            assert_eq!(
                source_bytes.len() as u64,
                expected_bytes,
                "checked-in fixture {source_name} byte count does not match canonical manifest"
            );
            let source = String::from_utf8(source_bytes)
                .unwrap_or_else(|error| panic!("fixture {source_name} is not UTF-8: {error}"));
            let expected_json = fs::read(rust_dir.join(&expected_name))
                .unwrap_or_else(|error| panic!("failed to read {expected_name}: {error}"));
            let expected: Value = serde_json::from_slice(&expected_json)
                .unwrap_or_else(|error| panic!("invalid expected JSON {expected_name}: {error}"));
            assert!(
                expected["chunks"].is_array(),
                "fixture {expected_name} has no chunks array"
            );
            (format!("rust/{source_name}"), source, expected)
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
    let fixtures = load_rust_fixtures();
    assert_eq!(
        fixtures.len(),
        11,
        "checked-in canonical subset must contain all 11 Rust fixtures"
    );
    let expected_pieces: usize = fixtures
        .iter()
        .map(|(_, _, expected)| {
            expected["chunks"]
                .as_array()
                .expect("chunks array validated by loader")
                .len()
        })
        .sum();
    assert_eq!(
        expected_pieces, 56,
        "canonical Rust fixture suite has 56 expected pieces"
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
