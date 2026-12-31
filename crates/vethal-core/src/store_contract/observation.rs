use super::fixtures::{
    CONCURRENT_FILES, FixtureShape, classify_file_record, classify_name_result, classify_outline,
    classify_pieces, concurrent_allowed_generations, scope_for,
};
use crate::store::IndexStore;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CycleObservation {
    file: Option<u64>,
    outline: Option<u64>,
    words: Option<u64>,
    name: Option<u64>,
}

impl CycleObservation {
    pub(super) fn reads(self) -> [(&'static str, Option<u64>); 4] {
        [
            ("file", self.file),
            ("outline", self.outline),
            ("words", self.words),
            ("name", self.name),
        ]
    }

    pub(super) fn is_absent(self) -> bool {
        self.reads()
            .iter()
            .all(|(_, generation)| generation.is_none())
    }

    pub(super) fn has_any_absent(self) -> bool {
        self.reads()
            .iter()
            .any(|(_, generation)| generation.is_none())
    }

    pub(super) fn at_rest_generation(self) -> Option<u64> {
        let mut reads = self.reads().into_iter().map(|(_, generation)| generation);
        let first = reads.next().flatten()?;
        reads
            .all(|generation| generation == Some(first))
            .then_some(first)
    }
}

pub(super) fn check_cycle<S: IndexStore>(
    store: &S,
    rel: &str,
    shape: FixtureShape,
) -> Result<CycleObservation, String> {
    let file = classify_file_record(
        rel,
        store
            .file(rel)
            .map_err(|error| format!("file({rel}) failed: {error}"))?,
    )?;
    let outline = store
        .outline(rel)
        .map_err(|error| format!("outline({rel}) failed: {error}"))?;
    let outline = classify_outline(rel, &outline, shape)?;
    let scope = scope_for(rel);
    let pieces = store
        .search_words(&["sharedword".to_string()], &scope, shape.piece_count + 1)
        .map_err(|error| format!("search_words({rel}) failed: {error}"))?;
    let words = classify_pieces(rel, &pieces, shape)?;
    let name = store
        .find_name("gen", &scope, shape.piece_count, shape.piece_count)
        .map_err(|error| format!("find_name({rel}) failed: {error}"))?;
    let name = classify_name_result(rel, &name, shape)?;
    Ok(CycleObservation {
        file,
        outline,
        words,
        name,
    })
}

pub(super) fn validate_store_at_rest<S: IndexStore>(
    store: &S,
    rel: &str,
    shape: FixtureShape,
) -> Result<u64, String> {
    let observation = check_cycle(store, rel, shape)?;
    observation.at_rest_generation().ok_or_else(|| {
        format!("store is not at a stable complete generation for {rel}: {observation:?}")
    })
}

pub(super) fn require_present(observation: CycleObservation, context: &str) -> Result<(), String> {
    for (label, generation) in observation.reads() {
        if generation.is_none() {
            return Err(format!(
                "{context}: {label} observed absent state during atomic replace"
            ));
        }
    }
    Ok(())
}

pub(super) fn require_non_decreasing(
    previous: CycleObservation,
    current: CycleObservation,
    context: &str,
) -> Result<(), String> {
    for ((label, previous), (_, current)) in previous.reads().into_iter().zip(current.reads()) {
        if let (Some(previous), Some(current)) = (previous, current)
            && current < previous
        {
            return Err(format!(
                "{context}: {label} generation went backwards from {previous} to {current}"
            ));
        }
    }
    Ok(())
}

pub(super) fn require_generation_allowed(
    observation: CycleObservation,
    allowed: &[u64],
    context: &str,
) -> Result<(), String> {
    for (label, generation) in observation.reads() {
        match generation {
            Some(value) if allowed.contains(&value) => {}
            Some(value) => {
                return Err(format!(
                    "{context}: {label} observed disallowed generation {value}"
                ));
            }
            None => {
                return Err(format!(
                    "{context}: {label} observed missing data while process was running"
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn check_concurrent_all_files<S: IndexStore>(store: &S) -> Result<(), String> {
    let files = store
        .all_files()
        .map_err(|error| format!("all_files failed: {error}"))?;
    if files.len() != CONCURRENT_FILES.len() {
        return Err(format!(
            "all_files returned {} files, expected {}",
            files.len(),
            CONCURRENT_FILES.len()
        ));
    }
    for (record, fixture) in files.into_iter().zip(CONCURRENT_FILES.iter()) {
        if record.rel_path != fixture.rel {
            return Err(format!(
                "all_files returned {} where {} was expected",
                record.rel_path, fixture.rel
            ));
        }
        let generation = classify_file_record(fixture.rel, Some(record))?
            .ok_or_else(|| format!("all_files omitted a record for {}", fixture.rel))?;
        let allowed = concurrent_allowed_generations(fixture);
        if !allowed.contains(&generation) {
            return Err(format!(
                "all_files record for {} has disallowed generation {generation}",
                fixture.rel
            ));
        }
    }
    Ok(())
}
