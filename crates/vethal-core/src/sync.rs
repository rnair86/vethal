//! Incremental post-lock synchronization into an [`IndexStore`].

use std::collections::{HashMap, HashSet};
use std::fmt;

use crate::domain::FileRecord;
use crate::lock::SyncLock;
use crate::skip;
use crate::split;
use crate::store::{IndexStore, StoreError};

/// Metadata for one candidate file returned by a filesystem walk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalkedFile {
    /// Project-relative path using forward slashes.
    pub rel_path: String,
    /// File size in bytes observed during the walk.
    pub size: u64,
    /// Modification time in nanoseconds since the Unix epoch observed during the walk.
    pub mtime_ns: i64,
}

/// Metadata and current bytes for one file re-read after the sync lock is held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskFile {
    /// Project-relative path using forward slashes.
    pub rel_path: String,
    /// File size in bytes captured from the same file state as `bytes`.
    pub size: u64,
    /// Modification time in nanoseconds since the Unix epoch captured with `bytes`.
    pub mtime_ns: i64,
    /// Raw file bytes as read from disk.
    pub bytes: Vec<u8>,
}

/// Seam between pure sync orchestration and the filesystem or a test source.
pub trait ProjectSource: Send + Sync {
    /// Walk every non-skipped, non-gitignored candidate file in the Main Copy.
    fn walk_candidates(&self) -> Result<Vec<WalkedFile>, SyncError>;

    /// Re-read one candidate's current metadata and bytes.
    ///
    /// Returns `Ok(None)` when the file disappeared, became skipped, or is no
    /// longer readable as a candidate. The returned [`DiskFile::rel_path`] must
    /// equal `rel_path`; if the path no longer exists under that spelling,
    /// return `Ok(None)`. Metadata must describe the same file state as the
    /// returned bytes (capture before reading, or re-check after) so a racing
    /// edit causes another sync rather than a false `size`/`mtime_ns` fast skip.
    fn read_candidate(&self, rel_path: &str) -> Result<Option<DiskFile>, SyncError>;
}

/// Options controlling a full sync pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncOptions {
    /// When true, skip the `size` + `mtime_ns` fast check and hash every walked file.
    pub force: bool,
}

/// Counts produced by one sync or refresh pass.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    /// Files newly added to the index.
    pub added: u64,
    /// Existing indexed files replaced with new content.
    pub updated: u64,
    /// Indexed files removed because they disappeared or became skipped.
    pub removed: u64,
    /// Files whose stored content already matched.
    pub unchanged: u64,
    /// Candidate paths skipped without storing them.
    pub skipped: u64,
}

/// Errors returned by sync orchestration.
#[derive(Debug)]
pub enum SyncError {
    /// An [`IndexStore`] operation failed.
    Store(StoreError),
    /// An underlying filesystem operation failed.
    Io(std::io::Error),
    /// The [`ProjectSource`] failed to walk or read a candidate.
    Source(String),
}

impl fmt::Display for SyncError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(error) => write!(f, "store error: {error}"),
            Self::Io(error) => write!(f, "I/O error: {error}"),
            Self::Source(detail) => write!(f, "project source error: {detail}"),
        }
    }
}

impl std::error::Error for SyncError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Store(error) => Some(error),
            Self::Io(error) => Some(error),
            Self::Source(_) => None,
        }
    }
}

impl From<StoreError> for SyncError {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl From<std::io::Error> for SyncError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// Runs a full Sync Pass over the Main Copy while the caller holds `_lock`.
pub fn sync_project(
    _lock: &SyncLock,
    store: &dyn IndexStore,
    source: &dyn ProjectSource,
    options: SyncOptions,
    now_unix_secs: i64,
) -> Result<SyncReport, SyncError> {
    let existing: HashMap<String, FileRecord> = store
        .all_files()?
        .into_iter()
        .map(|file| (file.rel_path.clone(), file))
        .collect();
    let candidates = source.walk_candidates()?;
    let mut walked = HashSet::with_capacity(candidates.len());
    let mut report = SyncReport::default();

    for candidate in candidates {
        walked.insert(candidate.rel_path.clone());
        if !options.force
            && let Some(current) = existing.get(&candidate.rel_path)
            && current.size == candidate.size
            && current.mtime_ns == candidate.mtime_ns
        {
            report.unchanged += 1;
            continue;
        }
        let disk = source.read_candidate(&candidate.rel_path)?;
        sync_candidate(store, &candidate.rel_path, disk, now_unix_secs, &mut report)?;
    }

    for rel_path in existing.keys() {
        if !walked.contains(rel_path) {
            store.remove_file(rel_path)?;
            report.removed += 1;
        }
    }
    Ok(report)
}

/// Refreshes specific project-relative paths while the caller holds `_lock`.
pub fn refresh_paths(
    _lock: &SyncLock,
    store: &dyn IndexStore,
    source: &dyn ProjectSource,
    rel_paths: &[String],
    now_unix_secs: i64,
) -> Result<SyncReport, SyncError> {
    let mut seen = HashSet::with_capacity(rel_paths.len());
    let mut report = SyncReport::default();
    for rel_path in rel_paths {
        if !seen.insert(rel_path.as_str()) {
            continue;
        }
        let disk = source.read_candidate(rel_path)?;
        sync_candidate(store, rel_path, disk, now_unix_secs, &mut report)?;
    }
    Ok(report)
}

fn sync_candidate(
    store: &dyn IndexStore,
    requested_path: &str,
    disk: Option<DiskFile>,
    now_unix_secs: i64,
    report: &mut SyncReport,
) -> Result<(), SyncError> {
    let Some(disk) = disk else {
        if remove_if_indexed(store, requested_path, report)? {
            return Ok(());
        }
        report.skipped += 1;
        return Ok(());
    };

    if skip::check_path(&disk.rel_path).is_some() {
        remove_if_indexed(store, &disk.rel_path, report)?;
        report.skipped += 1;
        return Ok(());
    }

    let text = match skip::validate_content(&disk.bytes) {
        Ok(text) => text,
        Err(_) => {
            remove_if_indexed(store, &disk.rel_path, report)?;
            report.skipped += 1;
            return Ok(());
        }
    };
    let sha256 = sha256_hex(&disk.bytes);
    let stored = store.file(&disk.rel_path)?;
    if stored
        .as_ref()
        .is_some_and(|record| record.sha256 == sha256)
    {
        report.unchanged += 1;
        return Ok(());
    }

    let split_output = split::split_file(&disk.rel_path, text);
    let record = FileRecord {
        rel_path: disk.rel_path,
        sha256,
        size: disk.size,
        mtime_ns: disk.mtime_ns,
        language: split_output
            .language
            .map(|language| language.as_str().to_string()),
        generated: false,
        indexed_at: now_unix_secs,
    };
    store.replace_file(&record, &split_output.pieces)?;
    if stored.is_some() {
        report.updated += 1;
    } else {
        report.added += 1;
    }
    Ok(())
}

fn remove_if_indexed(
    store: &dyn IndexStore,
    rel_path: &str,
    report: &mut SyncReport,
) -> Result<bool, SyncError> {
    if store.file(rel_path)?.is_none() {
        return Ok(false);
    }
    store.remove_file(rel_path)?;
    report.removed += 1;
    Ok(true)
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{
        FileRecord, MatchTier, NameSearchResult, Piece, PieceInfo, PieceInput, Scope,
    };
    use crate::skip;
    use crate::split;
    use std::collections::HashMap;
    use std::env;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    const RUST_RAW_BYTES: &[u8] = b"\xEF\xBB\xBFfn main() {\r\n}\r\n";
    const RUST_RAW_SHA256: &str =
        "12468edb09b2fc85f056ac0b4f881e5a96d09aca4d4eb440d4046e30e6430cde";
    const NOTES_BYTES: &[u8] = b"hello\nworld\n";
    const NOTES_SHA256: &str = "4a1e67f2fe1d1cc7b31d0ca2ec441da4778203a036a77da10344c85e24ff0f92";
    const ONE_FN_BYTES: &[u8] = b"fn one() {}\n";
    const ONE_FN_SHA256: &str = "fc0033c4aff3b6bba58e3506a7f7e03f4b7dcaf0ed20edb4c1e8a0a55e84cdc8";
    const TWO_FN_BYTES: &[u8] = b"fn two() {}\n";
    const TWO_FN_SHA256: &str = "b8fbfe51cb75d89143c0f15af3f68c4f8fd75570d753eab3b0caf2b498d03110";
    const TWO_FN_MULTI_BYTES: &[u8] = b"fn two() {\n    2\n}\n";
    const TWO_FN_MULTI_SHA256: &str =
        "5bc565cc009a60c54cf368cb0bff75b6276cbf7f5876cf68b0e4c78d70ad8b01";
    const V3_BYTES: &[u8] = b"fn v3() {\n    3\n}\n";
    const V3_SHA256: &str = "d53b68634397b7f32f47b6f20f9fa0d370a54d030b8bb6546b001e70701f577e";
    const FOO_FN_BYTES: &[u8] = b"fn foo() {}\n";
    const FOO_FN_SHA256: &str = "6d663149e0355063ef5ab998155caf69146714bec5bf09754549fcf9fc5661fd";
    const NEW_FN_BYTES: &[u8] = b"fn new() {}\n";
    const NEW_FN_SHA256: &str = "8c6c25d67ed27d733756694bb6a34a1ef9891c8d33b3933578af5f112beee866";

    static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(0);

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(name: &str) -> Self {
            let id = NEXT_DIR_ID.fetch_add(1, Ordering::Relaxed);
            let target = match env::var_os("CARGO_TARGET_DIR") {
                Some(dir) => PathBuf::from(dir),
                None => Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("..")
                    .join("..")
                    .join("target"),
            };
            let path = std::path::absolute(
                target
                    .join("test-data")
                    .join("vethal-core-sync")
                    .join(format!("{name}-{}-{id}", std::process::id())),
            )
            .expect("absolute test dir path");
            fs::create_dir_all(&path).expect("create sync test directory under target");
            Self { path }
        }

        fn lock_path(&self) -> PathBuf {
            self.path.join("sync.lock")
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn acquire_lock(dir: &TestDir) -> SyncLock {
        SyncLock::try_acquire(&dir.lock_path()).expect("acquire test sync lock")
    }

    #[derive(Default)]
    struct MemoryStore {
        state: Mutex<MemoryState>,
        calls: StoreCalls,
        fail: StoreFailures,
    }

    #[derive(Default)]
    struct MemoryState {
        files: HashMap<String, FileRecord>,
        pieces: HashMap<String, Vec<PieceInput>>,
    }

    #[derive(Default)]
    struct StoreCalls {
        replace: AtomicUsize,
        remove: AtomicUsize,
        file: AtomicUsize,
        all_files: AtomicUsize,
        outline: AtomicUsize,
    }

    #[derive(Default)]
    struct StoreFailures {
        replace: AtomicBool,
        remove: AtomicBool,
        file: AtomicBool,
        all_files: AtomicBool,
    }

    impl StoreCalls {
        fn reset(&self) {
            for counter in [
                &self.replace,
                &self.remove,
                &self.file,
                &self.all_files,
                &self.outline,
            ] {
                counter.store(0, Ordering::SeqCst);
            }
        }

        fn replace(&self) -> usize {
            self.replace.load(Ordering::SeqCst)
        }

        fn remove(&self) -> usize {
            self.remove.load(Ordering::SeqCst)
        }

        fn file(&self) -> usize {
            self.file.load(Ordering::SeqCst)
        }

        fn all_files(&self) -> usize {
            self.all_files.load(Ordering::SeqCst)
        }
    }

    impl MemoryStore {
        fn state(&self) -> std::sync::MutexGuard<'_, MemoryState> {
            self.state.lock().expect("memory store lock poisoned")
        }

        fn insert(&self, file: &FileRecord, pieces: &[PieceInput]) {
            let mut state = self.state();
            state.files.insert(file.rel_path.clone(), file.clone());
            state.pieces.insert(file.rel_path.clone(), pieces.to_vec());
        }

        fn seed_indexed(
            &self,
            rel_path: &str,
            bytes: &[u8],
            size: u64,
            mtime_ns: i64,
            indexed_at: i64,
        ) -> FileRecord {
            let text = std::str::from_utf8(bytes).expect("seed bytes must be UTF-8");
            let split = split::split_file(rel_path, text);
            let record = FileRecord {
                rel_path: rel_path.to_string(),
                sha256: sha256_hex(bytes),
                size,
                mtime_ns,
                language: split.language.map(|language| language.as_str().to_string()),
                generated: false,
                indexed_at,
            };
            self.insert(&record, &split.pieces);
            record
        }

        fn stored_record(&self, rel_path: &str) -> Option<FileRecord> {
            self.state().files.get(rel_path).cloned()
        }

        fn stored_pieces(&self, rel_path: &str) -> Option<Vec<PieceInput>> {
            self.state().pieces.get(rel_path).cloned()
        }

        fn stored_paths(&self) -> Vec<String> {
            let state = self.state();
            let mut paths: Vec<_> = state.files.keys().cloned().collect();
            paths.sort();
            paths
        }

        fn backdate_pieces(&self, rel_path: &str, marker: &str) {
            let mut state = self.state();
            let pieces = state.pieces.get_mut(rel_path).expect("seeded pieces exist");
            for piece in pieces {
                piece.code.push_str(marker);
            }
        }
    }

    impl IndexStore for MemoryStore {
        fn replace_file(&self, file: &FileRecord, pieces: &[PieceInput]) -> Result<(), StoreError> {
            self.calls.replace.fetch_add(1, Ordering::SeqCst);
            if self.fail.replace.load(Ordering::SeqCst) {
                return Err(StoreError::Backend("injected replace failure".into()));
            }
            self.insert(file, pieces);
            Ok(())
        }

        fn remove_file(&self, path: &str) -> Result<(), StoreError> {
            self.calls.remove.fetch_add(1, Ordering::SeqCst);
            if self.fail.remove.load(Ordering::SeqCst) {
                return Err(StoreError::Backend("injected remove failure".into()));
            }
            let mut state = self.state();
            state.files.remove(path);
            state.pieces.remove(path);
            Ok(())
        }

        fn file(&self, path: &str) -> Result<Option<FileRecord>, StoreError> {
            self.calls.file.fetch_add(1, Ordering::SeqCst);
            if self.fail.file.load(Ordering::SeqCst) {
                return Err(StoreError::Backend("injected file failure".into()));
            }
            Ok(self.state().files.get(path).cloned())
        }

        fn all_files(&self) -> Result<Vec<FileRecord>, StoreError> {
            self.calls.all_files.fetch_add(1, Ordering::SeqCst);
            if self.fail.all_files.load(Ordering::SeqCst) {
                return Err(StoreError::Backend("injected all_files failure".into()));
            }
            let mut files: Vec<_> = self.state().files.values().cloned().collect();
            files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
            Ok(files)
        }

        fn outline(&self, path: &str) -> Result<Vec<PieceInfo>, StoreError> {
            self.calls.outline.fetch_add(1, Ordering::SeqCst);
            Ok(self
                .stored_pieces(path)
                .unwrap_or_default()
                .into_iter()
                .map(|piece| piece.info)
                .collect())
        }

        fn find_name(
            &self,
            _name: &str,
            _scope: &Scope,
            _code_limit: usize,
            _list_limit: usize,
        ) -> Result<NameSearchResult, StoreError> {
            Ok(NameSearchResult {
                tier: MatchTier::ExactFull,
                total_matches: 0,
                top_pieces: Vec::new(),
                overflow: Vec::new(),
                other_names: Vec::new(),
                other_names_more: 0,
            })
        }

        fn search_words(
            &self,
            _terms: &[String],
            _scope: &Scope,
            _limit: usize,
        ) -> Result<Vec<Piece>, StoreError> {
            Ok(Vec::new())
        }
    }

    type ReadHook = Box<dyn FnMut(&str) + Send>;

    struct MemorySource {
        state: Mutex<SourceState>,
        hook: Mutex<Option<ReadHook>>,
    }

    #[derive(Default)]
    struct SourceState {
        walked: Vec<WalkedFile>,
        walk_error: Option<String>,
        disks: HashMap<String, DiskFile>,
        read_errors: HashMap<String, String>,
        read_calls: Vec<String>,
        walk_calls: usize,
    }

    impl MemorySource {
        fn new() -> Self {
            Self {
                state: Mutex::new(SourceState::default()),
                hook: Mutex::new(None),
            }
        }

        fn state_mut(&mut self) -> &mut SourceState {
            self.state.get_mut().expect("source state lock poisoned")
        }

        fn walk(&mut self, rel_path: &str, size: u64, mtime_ns: i64) {
            self.state_mut().walked.push(WalkedFile {
                rel_path: rel_path.to_string(),
                size,
                mtime_ns,
            });
        }

        fn walk_bytes(&mut self, rel_path: &str, bytes: &[u8], mtime_ns: i64) {
            self.walk(rel_path, bytes.len() as u64, mtime_ns);
            self.disk(rel_path, bytes, mtime_ns);
        }

        fn disk(&mut self, rel_path: &str, bytes: &[u8], mtime_ns: i64) {
            let size = bytes.len() as u64;
            self.disk_with_metadata(rel_path, bytes, size, mtime_ns);
        }

        fn disk_with_metadata(&mut self, rel_path: &str, bytes: &[u8], size: u64, mtime_ns: i64) {
            self.state_mut().disks.insert(
                rel_path.to_string(),
                DiskFile {
                    rel_path: rel_path.to_string(),
                    size,
                    mtime_ns,
                    bytes: bytes.to_vec(),
                },
            );
        }

        fn fail_walk(&mut self, message: &str) {
            self.state_mut().walk_error = Some(message.to_string());
        }

        fn fail_read(&mut self, rel_path: &str, message: &str) {
            self.state_mut()
                .read_errors
                .insert(rel_path.to_string(), message.to_string());
        }

        fn on_read(&self, hook: impl FnMut(&str) + Send + 'static) {
            *self.hook.lock().expect("hook lock poisoned") = Some(Box::new(hook));
        }

        fn read_calls(&self) -> Vec<String> {
            self.state
                .lock()
                .expect("source state lock poisoned")
                .read_calls
                .clone()
        }

        fn walk_calls(&self) -> usize {
            self.state
                .lock()
                .expect("source state lock poisoned")
                .walk_calls
        }
    }

    impl ProjectSource for MemorySource {
        fn walk_candidates(&self) -> Result<Vec<WalkedFile>, SyncError> {
            let mut state = self.state.lock().expect("source state lock poisoned");
            state.walk_calls += 1;
            if let Some(message) = &state.walk_error {
                return Err(SyncError::Source(message.clone()));
            }
            Ok(state.walked.clone())
        }

        fn read_candidate(&self, rel_path: &str) -> Result<Option<DiskFile>, SyncError> {
            {
                let mut state = self.state.lock().expect("source state lock poisoned");
                state.read_calls.push(rel_path.to_string());
            }
            if let Some(hook) = self.hook.lock().expect("hook lock poisoned").as_mut() {
                hook(rel_path);
            }
            let state = self.state.lock().expect("source state lock poisoned");
            if let Some(message) = state.read_errors.get(rel_path) {
                return Err(SyncError::Source(message.clone()));
            }
            Ok(state.disks.get(rel_path).cloned())
        }
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let digest = Sha256::digest(bytes);
        let mut out = String::with_capacity(64);
        for byte in digest {
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0f) as usize] as char);
        }
        out
    }

    #[test]
    fn first_sync_indexes_raw_bytes_and_reports_added() {
        let dir = TestDir::new("first-sync");
        let lock = acquire_lock(&dir);
        let store = MemoryStore::default();
        let mut source = MemorySource::new();
        source.walk_bytes("src/main.rs", RUST_RAW_BYTES, 111);
        source.walk_bytes("notes.txt", NOTES_BYTES, 222);

        let report = sync_project(
            &lock,
            &store,
            &source,
            SyncOptions::default(),
            1_700_000_000,
        )
        .expect("first sync succeeds");

        assert_eq!(
            report,
            SyncReport {
                added: 2,
                updated: 0,
                removed: 0,
                unchanged: 0,
                skipped: 0,
            }
        );
        assert_eq!(source.read_calls(), vec!["src/main.rs", "notes.txt"]);
        assert_eq!(store.calls.all_files(), 1);
        assert_eq!(store.calls.replace(), 2);

        let rust_record = store
            .stored_record("src/main.rs")
            .expect("rust file indexed");
        assert_eq!(rust_record.sha256, RUST_RAW_SHA256);
        assert_eq!(rust_record.size, RUST_RAW_BYTES.len() as u64);
        assert_eq!(rust_record.mtime_ns, 111);
        assert_eq!(rust_record.language.as_deref(), Some("Rust"));
        assert!(!rust_record.generated);
        assert_eq!(rust_record.indexed_at, 1_700_000_000);

        let rust_pieces = store.stored_pieces("src/main.rs").expect("rust pieces");
        assert!(!rust_pieces.is_empty());
        assert!(
            rust_pieces
                .iter()
                .all(|piece| !piece.code.contains('\r') && !piece.code.starts_with('\u{FEFF}')),
            "pieces must come from normalized bytes split from the raw hashed file"
        );
        assert!(
            rust_pieces
                .iter()
                .any(|piece| piece.code.contains("fn main()"))
        );

        let notes_record = store.stored_record("notes.txt").expect("notes indexed");
        assert_eq!(notes_record.sha256, NOTES_SHA256);
        assert_eq!(notes_record.language, None);
        assert_eq!(store.stored_paths(), vec!["notes.txt", "src/main.rs"]);
    }

    #[test]
    fn matching_size_and_mtime_skips_reads_and_reports_unchanged() {
        let dir = TestDir::new("fast-skip");
        let lock = acquire_lock(&dir);
        let store = MemoryStore::default();
        store.seed_indexed(
            "src/lib.rs",
            ONE_FN_BYTES,
            ONE_FN_BYTES.len() as u64,
            100,
            1,
        );
        let mut source = MemorySource::new();
        source.walk("src/lib.rs", ONE_FN_BYTES.len() as u64, 100);
        store.calls.reset();

        let report = sync_project(&lock, &store, &source, SyncOptions::default(), 2)
            .expect("unchanged sync succeeds");

        assert_eq!(
            report,
            SyncReport {
                added: 0,
                updated: 0,
                removed: 0,
                unchanged: 1,
                skipped: 0,
            }
        );
        assert!(
            source.read_calls().is_empty(),
            "read_candidate must not run when size and mtime match"
        );
        assert_eq!(store.calls.replace(), 0);
        assert_eq!(store.calls.remove(), 0);
        assert_eq!(store.calls.file(), 0);
        assert_eq!(
            store.stored_record("src/lib.rs").unwrap().sha256,
            ONE_FN_SHA256
        );
    }

    #[test]
    fn mtime_change_with_identical_bytes_is_unchanged_without_rewrite() {
        let dir = TestDir::new("touch-dedup");
        let lock = acquire_lock(&dir);
        let store = MemoryStore::default();
        let original = store.seed_indexed("src/lib.rs", ONE_FN_BYTES, 12, 100, 1);
        let mut source = MemorySource::new();
        source.walk("src/lib.rs", 12, 250);
        source.disk("src/lib.rs", ONE_FN_BYTES, 250);
        store.calls.reset();

        let report = sync_project(&lock, &store, &source, SyncOptions::default(), 500)
            .expect("touched sync succeeds");

        assert_eq!(
            report,
            SyncReport {
                unchanged: 1,
                ..Default::default()
            }
        );
        assert_eq!(source.read_calls(), vec!["src/lib.rs"]);
        assert_eq!(store.calls.replace(), 0);
        assert_eq!(store.calls.remove(), 0);
        assert_eq!(
            store.stored_record("src/lib.rs"),
            Some(original),
            "hash-matched file must keep its original record"
        );
    }

    #[test]
    fn force_hashes_unchanged_file_and_skips_rewrite() {
        let dir = TestDir::new("force-unchanged");
        let lock = acquire_lock(&dir);
        let store = MemoryStore::default();
        let original = store.seed_indexed("src/lib.rs", ONE_FN_BYTES, 12, 100, 1);
        let mut source = MemorySource::new();
        source.walk("src/lib.rs", 12, 100);
        source.disk("src/lib.rs", ONE_FN_BYTES, 100);
        store.calls.reset();

        let report = sync_project(&lock, &store, &source, SyncOptions { force: true }, 500)
            .expect("forced sync succeeds");

        assert_eq!(
            report,
            SyncReport {
                unchanged: 1,
                ..Default::default()
            }
        );
        assert_eq!(source.read_calls(), vec!["src/lib.rs"]);
        assert_eq!(store.calls.replace(), 0);
        assert_eq!(store.stored_record("src/lib.rs"), Some(original));
    }

    #[test]
    fn force_detects_content_change_even_when_size_and_mtime_match() {
        let dir = TestDir::new("force-changed");
        let lock = acquire_lock(&dir);
        let store = MemoryStore::default();
        store.seed_indexed("src/lib.rs", ONE_FN_BYTES, 12, 100, 1);
        let mut source = MemorySource::new();
        source.walk("src/lib.rs", 12, 100);
        source.disk("src/lib.rs", TWO_FN_BYTES, 100);
        store.calls.reset();

        let report = sync_project(&lock, &store, &source, SyncOptions { force: true }, 500)
            .expect("forced changed sync succeeds");

        assert_eq!(
            report,
            SyncReport {
                updated: 1,
                ..Default::default()
            }
        );
        assert_eq!(source.read_calls(), vec!["src/lib.rs"]);
        assert_eq!(store.calls.replace(), 1);
        let record = store.stored_record("src/lib.rs").expect("record stored");
        assert_eq!(record.sha256, TWO_FN_SHA256);
        assert_eq!(record.indexed_at, 500);
        let pieces = store.stored_pieces("src/lib.rs").expect("pieces stored");
        assert!(pieces.iter().any(|piece| piece.code.contains("fn two")));
        assert!(pieces.iter().all(|piece| !piece.code.contains("fn one")));
    }

    #[test]
    fn changed_file_replaces_record_and_pieces() {
        let dir = TestDir::new("changed-file");
        let lock = acquire_lock(&dir);
        let store = MemoryStore::default();
        store.seed_indexed("src/lib.rs", ONE_FN_BYTES, 12, 100, 1);
        store.backdate_pieces("src/lib.rs", "// old");
        let mut source = MemorySource::new();
        source.walk_bytes("src/lib.rs", TWO_FN_MULTI_BYTES, 300);
        store.calls.reset();

        let report = sync_project(&lock, &store, &source, SyncOptions::default(), 999)
            .expect("changed sync succeeds");

        assert_eq!(
            report,
            SyncReport {
                updated: 1,
                ..Default::default()
            }
        );
        assert_eq!(source.read_calls(), vec!["src/lib.rs"]);
        assert_eq!(store.calls.replace(), 1);
        assert_eq!(store.calls.remove(), 0);
        let record = store.stored_record("src/lib.rs").expect("record stored");
        assert_eq!(record.sha256, TWO_FN_MULTI_SHA256);
        assert_eq!(record.size, TWO_FN_MULTI_BYTES.len() as u64);
        assert_eq!(record.mtime_ns, 300);
        assert_eq!(record.indexed_at, 999);
        assert_eq!(record.language.as_deref(), Some("Rust"));
        let pieces = store.stored_pieces("src/lib.rs").expect("pieces stored");
        assert_eq!(
            pieces,
            split::split_file(
                "src/lib.rs",
                std::str::from_utf8(TWO_FN_MULTI_BYTES).unwrap()
            )
            .pieces
        );
        assert!(pieces.iter().all(|piece| !piece.code.contains("// old")));
    }

    #[test]
    fn size_change_with_same_mtime_triggers_read_and_update() {
        let dir = TestDir::new("size-only-change");
        let lock = acquire_lock(&dir);
        let store = MemoryStore::default();
        store.seed_indexed("src/lib.rs", ONE_FN_BYTES, 12, 100, 1);
        let mut source = MemorySource::new();
        source.walk("src/lib.rs", V3_BYTES.len() as u64, 100);
        source.disk("src/lib.rs", V3_BYTES, 100);
        store.calls.reset();

        let report = sync_project(&lock, &store, &source, SyncOptions::default(), 555)
            .expect("size-only change sync succeeds");

        assert_eq!(
            report,
            SyncReport {
                updated: 1,
                ..Default::default()
            }
        );
        assert_eq!(source.read_calls(), vec!["src/lib.rs"]);
        assert_eq!(store.calls.replace(), 1);
        let record = store.stored_record("src/lib.rs").expect("record stored");
        assert_eq!(record.sha256, V3_SHA256);
        assert_eq!(record.size, V3_BYTES.len() as u64);
        assert_eq!(record.mtime_ns, 100);
        assert_eq!(record.indexed_at, 555);
    }

    #[test]
    fn post_lock_reread_uses_disk_bytes_not_walk_metadata() {
        let dir = TestDir::new("post-lock-reread");
        let lock = acquire_lock(&dir);
        let store = MemoryStore::default();
        store.seed_indexed("src/lib.rs", ONE_FN_BYTES, 12, 100, 1);
        let mut source = MemorySource::new();
        source.walk("src/lib.rs", 12, 200);
        source.disk("src/lib.rs", V3_BYTES, 300);
        store.calls.reset();

        let report = sync_project(&lock, &store, &source, SyncOptions::default(), 777)
            .expect("post-lock reread sync succeeds");

        assert_eq!(
            report,
            SyncReport {
                updated: 1,
                ..Default::default()
            }
        );
        assert_eq!(source.read_calls(), vec!["src/lib.rs"]);
        assert_eq!(store.calls.replace(), 1);
        let record = store.stored_record("src/lib.rs").expect("record stored");
        assert_eq!(record.sha256, V3_SHA256);
        assert_eq!(record.size, V3_BYTES.len() as u64);
        assert_eq!(record.mtime_ns, 300);
        assert_eq!(record.indexed_at, 777);
        let pieces = store.stored_pieces("src/lib.rs").expect("pieces stored");
        assert_eq!(
            pieces,
            split::split_file("src/lib.rs", std::str::from_utf8(V3_BYTES).unwrap()).pieces
        );
        assert!(pieces.iter().any(|piece| piece.code.contains("fn v3")));
        assert!(pieces.iter().all(|piece| !piece.code.contains("fn two")));
    }

    #[test]
    fn peer_saved_same_content_before_lock_is_unchanged() {
        let dir = TestDir::new("peer-same-content");
        let lock = acquire_lock(&dir);
        let store = Arc::new(MemoryStore::default());
        let mut source = MemorySource::new();
        source.walk_bytes("src/lib.rs", ONE_FN_BYTES, 100);
        let peer_store = Arc::clone(&store);
        source.on_read(move |_| {
            peer_store.seed_indexed("src/lib.rs", ONE_FN_BYTES, 12, 100, 42);
        });

        let report = sync_project(&lock, store.as_ref(), &source, SyncOptions::default(), 999)
            .expect("peer-dedup sync succeeds");

        assert_eq!(
            report,
            SyncReport {
                unchanged: 1,
                ..Default::default()
            }
        );
        assert_eq!(store.calls.replace(), 0);
        assert_eq!(store.calls.remove(), 0);
        assert!(
            store.calls.file() >= 1,
            "post-lock hash recheck must read stored record"
        );
        let record = store.stored_record("src/lib.rs").expect("peer record kept");
        assert_eq!(record.indexed_at, 42);
        assert_eq!(record.sha256, ONE_FN_SHA256);
    }

    #[test]
    fn peer_saved_different_content_is_replaced_and_counted_updated() {
        let dir = TestDir::new("peer-different-content");
        let lock = acquire_lock(&dir);
        let store = Arc::new(MemoryStore::default());
        let mut source = MemorySource::new();
        source.walk_bytes("src/lib.rs", ONE_FN_BYTES, 100);
        let peer_store = Arc::clone(&store);
        source.on_read(move |_| {
            peer_store.seed_indexed("src/lib.rs", TWO_FN_BYTES, 12, 100, 42);
        });

        let report = sync_project(&lock, store.as_ref(), &source, SyncOptions::default(), 1000)
            .expect("peer-update sync succeeds");

        assert_eq!(
            report,
            SyncReport {
                updated: 1,
                ..Default::default()
            }
        );
        assert_eq!(store.calls.replace(), 1);
        let record = store.stored_record("src/lib.rs").expect("record stored");
        assert_eq!(record.sha256, ONE_FN_SHA256);
        assert_eq!(record.indexed_at, 1000);
    }

    #[test]
    fn deleted_between_walk_and_read_removes_indexed_file() {
        let dir = TestDir::new("deleted-during-sync");
        let lock = acquire_lock(&dir);
        let store = MemoryStore::default();
        store.seed_indexed("src/lib.rs", ONE_FN_BYTES, 12, 100, 1);
        let mut source = MemorySource::new();
        source.walk("src/lib.rs", 12, 200);
        store.calls.reset();

        let report = sync_project(&lock, &store, &source, SyncOptions::default(), 999)
            .expect("deleted sync succeeds");

        assert_eq!(
            report,
            SyncReport {
                removed: 1,
                ..Default::default()
            }
        );
        assert_eq!(source.read_calls(), vec!["src/lib.rs"]);
        assert_eq!(store.calls.remove(), 1);
        assert_eq!(store.calls.replace(), 0);
        assert_eq!(store.stored_record("src/lib.rs"), None);
    }

    #[test]
    fn missing_candidate_without_stored_record_is_skipped() {
        let dir = TestDir::new("missing-unindexed");
        let lock = acquire_lock(&dir);
        let store = MemoryStore::default();
        let mut source = MemorySource::new();
        source.walk("src/gone.rs", 10, 100);
        store.calls.reset();

        let report = sync_project(&lock, &store, &source, SyncOptions::default(), 999)
            .expect("missing sync succeeds");

        assert_eq!(
            report,
            SyncReport {
                skipped: 1,
                ..Default::default()
            }
        );
        assert_eq!(source.read_calls(), vec!["src/gone.rs"]);
        assert_eq!(store.calls.remove(), 0);
        assert_eq!(store.calls.replace(), 0);
        assert_eq!(store.stored_paths(), Vec::<String>::new());
    }

    #[test]
    fn stored_files_missing_from_walk_are_removed() {
        let dir = TestDir::new("deleted-from-walk");
        let lock = acquire_lock(&dir);
        let store = MemoryStore::default();
        store.seed_indexed("keep.rs", ONE_FN_BYTES, 12, 100, 1);
        store.seed_indexed("deleted.rs", ONE_FN_BYTES, 12, 100, 1);
        let mut source = MemorySource::new();
        source.walk("keep.rs", 12, 100);
        store.calls.reset();

        let report = sync_project(&lock, &store, &source, SyncOptions::default(), 999)
            .expect("cleanup sync succeeds");

        assert_eq!(
            report,
            SyncReport {
                removed: 1,
                unchanged: 1,
                ..Default::default()
            }
        );
        assert_eq!(source.read_calls(), Vec::<String>::new());
        assert_eq!(store.calls.remove(), 1);
        assert_eq!(store.calls.replace(), 0);
        assert_eq!(store.stored_paths(), vec!["keep.rs"]);
    }

    #[test]
    fn stored_file_excluded_from_walk_is_removed_without_skipped_count() {
        let dir = TestDir::new("excluded-from-walk");
        let lock = acquire_lock(&dir);
        let store = MemoryStore::default();
        store.seed_indexed("gone.rs", ONE_FN_BYTES, 12, 100, 1);
        let source = MemorySource::new();
        store.calls.reset();

        let report = sync_project(&lock, &store, &source, SyncOptions::default(), 999)
            .expect("empty walk sync succeeds");

        assert_eq!(
            report,
            SyncReport {
                removed: 1,
                ..Default::default()
            }
        );
        assert_eq!(store.calls.remove(), 1);
        assert_eq!(store.stored_paths(), Vec::<String>::new());
    }

    #[test]
    fn file_grown_past_size_limit_is_removed_and_counted_skipped() {
        let dir = TestDir::new("oversized");
        let lock = acquire_lock(&dir);
        let store = MemoryStore::default();
        store.seed_indexed("src/big.rs", ONE_FN_BYTES, 12, 100, 1);
        let big = vec![b'a'; skip::MAX_INDEXABLE_BYTES as usize + 1];
        let mut source = MemorySource::new();
        source.walk("src/big.rs", big.len() as u64, 200);
        source.disk("src/big.rs", &big, 200);
        source.walk("src/new_big.rs", big.len() as u64, 200);
        source.disk("src/new_big.rs", &big, 200);
        store.calls.reset();

        let report = sync_project(&lock, &store, &source, SyncOptions::default(), 999)
            .expect("oversized sync succeeds");

        assert_eq!(
            report,
            SyncReport {
                removed: 1,
                skipped: 2,
                ..Default::default()
            }
        );
        assert_eq!(source.read_calls(), vec!["src/big.rs", "src/new_big.rs"]);
        assert_eq!(store.calls.remove(), 1);
        assert_eq!(store.calls.replace(), 0);
        assert_eq!(store.stored_paths(), Vec::<String>::new());
    }

    #[test]
    fn binary_and_invalid_utf8_files_are_skipped() {
        let dir = TestDir::new("content-skips");
        let lock = acquire_lock(&dir);
        let store = MemoryStore::default();
        let mut source = MemorySource::new();
        source.walk_bytes("binary.txt", b"abc\0def", 100);
        source.walk_bytes("bad.txt", &[0xff, 0xfe, 0xfd], 100);
        store.calls.reset();

        let report = sync_project(&lock, &store, &source, SyncOptions::default(), 999)
            .expect("content skip sync succeeds");

        assert_eq!(
            report,
            SyncReport {
                skipped: 2,
                ..Default::default()
            }
        );
        assert_eq!(store.calls.replace(), 0);
        assert_eq!(store.stored_paths(), Vec::<String>::new());
    }

    #[test]
    fn path_skip_rules_remove_existing_and_reject_new_files() {
        let dir = TestDir::new("path-skips");
        let lock = acquire_lock(&dir);
        let store = MemoryStore::default();
        store.seed_indexed("Cargo.lock", ONE_FN_BYTES, 12, 100, 1);
        let mut source = MemorySource::new();
        source.walk_bytes("Cargo.lock", ONE_FN_BYTES, 200);
        source.walk_bytes(".env", b"TOKEN=abc\n", 200);
        store.calls.reset();

        let report = sync_project(&lock, &store, &source, SyncOptions::default(), 999)
            .expect("path skip sync succeeds");

        assert_eq!(
            report,
            SyncReport {
                removed: 1,
                skipped: 2,
                ..Default::default()
            }
        );
        assert_eq!(store.calls.remove(), 1);
        assert_eq!(store.calls.replace(), 0);
        assert_eq!(store.stored_paths(), Vec::<String>::new());
    }

    #[test]
    fn case_only_rename_removes_old_casing() {
        let dir = TestDir::new("case-rename");
        let lock = acquire_lock(&dir);
        let store = MemoryStore::default();
        store.seed_indexed("Foo.rs", ONE_FN_BYTES, 12, 100, 1);
        let mut source = MemorySource::new();
        source.walk_bytes("foo.rs", FOO_FN_BYTES, 200);
        store.calls.reset();

        let report = sync_project(&lock, &store, &source, SyncOptions::default(), 777)
            .expect("rename sync succeeds");

        assert_eq!(
            report,
            SyncReport {
                added: 1,
                removed: 1,
                ..Default::default()
            }
        );
        assert_eq!(store.calls.replace(), 1);
        assert_eq!(store.calls.remove(), 1);
        assert_eq!(store.stored_paths(), vec!["foo.rs"]);
        assert_eq!(store.stored_record("foo.rs").unwrap().sha256, FOO_FN_SHA256);
        assert_eq!(store.stored_record("Foo.rs"), None);
    }

    #[test]
    fn refresh_paths_deduplicates_paths_and_updates_changed_file() {
        let dir = TestDir::new("refresh-dedup");
        let lock = acquire_lock(&dir);
        let store = MemoryStore::default();
        store.seed_indexed("src/a.rs", ONE_FN_BYTES, 12, 100, 1);
        store.seed_indexed("src/b.rs", ONE_FN_BYTES, 12, 100, 1);
        let mut source = MemorySource::new();
        source.disk("src/a.rs", TWO_FN_MULTI_BYTES, 250);
        store.calls.reset();

        let rel_paths = vec!["src/a.rs".to_string(), "src/a.rs".to_string()];
        let report =
            refresh_paths(&lock, &store, &source, &rel_paths, 777).expect("refresh succeeds");

        assert_eq!(
            report,
            SyncReport {
                updated: 1,
                ..Default::default()
            }
        );
        assert_eq!(source.read_calls(), vec!["src/a.rs"]);
        assert_eq!(store.calls.replace(), 1);
        let updated = store.stored_record("src/a.rs").unwrap();
        assert_eq!(updated.sha256, TWO_FN_MULTI_SHA256);
        assert_eq!(updated.indexed_at, 777);
        let untouched = store.stored_record("src/b.rs").unwrap();
        assert_eq!(untouched.sha256, ONE_FN_SHA256);
        assert_eq!(untouched.indexed_at, 1);
    }

    #[test]
    fn refresh_paths_adds_new_file_and_skips_rewrite_when_hash_matches() {
        let dir = TestDir::new("refresh-add-unchanged");
        let lock = acquire_lock(&dir);
        let store = MemoryStore::default();
        let original = store.seed_indexed("same.rs", ONE_FN_BYTES, 12, 100, 1);
        let mut source = MemorySource::new();
        source.disk("same.rs", ONE_FN_BYTES, 500);
        source.disk("new.rs", NEW_FN_BYTES, 500);
        store.calls.reset();

        let rel_paths = vec!["same.rs".to_string(), "new.rs".to_string()];
        let report = refresh_paths(&lock, &store, &source, &rel_paths, 888)
            .expect("refresh add/unchanged succeeds");

        assert_eq!(
            report,
            SyncReport {
                added: 1,
                unchanged: 1,
                ..Default::default()
            }
        );
        assert_eq!(source.read_calls(), vec!["same.rs", "new.rs"]);
        assert_eq!(store.calls.replace(), 1);
        assert_eq!(store.stored_record("same.rs"), Some(original));
        let added = store.stored_record("new.rs").unwrap();
        assert_eq!(added.sha256, NEW_FN_SHA256);
        assert_eq!(added.mtime_ns, 500);
        assert_eq!(added.indexed_at, 888);
        assert_eq!(added.language.as_deref(), Some("Rust"));
    }

    #[test]
    fn refresh_paths_removes_deleted_skipped_and_excluded_paths() {
        let dir = TestDir::new("refresh-removals");
        let lock = acquire_lock(&dir);
        let store = MemoryStore::default();
        store.seed_indexed("deleted.rs", ONE_FN_BYTES, 12, 100, 1);
        store.seed_indexed("too_big.rs", ONE_FN_BYTES, 12, 100, 1);
        store.seed_indexed("Cargo.lock", ONE_FN_BYTES, 12, 100, 1);
        let big = vec![b'b'; skip::MAX_INDEXABLE_BYTES as usize + 1];
        let mut source = MemorySource::new();
        source.disk("too_big.rs", &big, 300);
        source.disk("Cargo.lock", ONE_FN_BYTES, 300);
        store.calls.reset();

        let rel_paths = vec![
            "deleted.rs".to_string(),
            "too_big.rs".to_string(),
            "Cargo.lock".to_string(),
            "never_indexed.rs".to_string(),
        ];
        let report = refresh_paths(&lock, &store, &source, &rel_paths, 999)
            .expect("refresh removals succeeds");

        assert_eq!(
            report,
            SyncReport {
                removed: 3,
                skipped: 3,
                ..Default::default()
            }
        );
        assert_eq!(source.read_calls(), rel_paths);
        assert_eq!(store.calls.remove(), 3);
        assert_eq!(store.calls.replace(), 0);
        assert_eq!(store.stored_paths(), Vec::<String>::new());
    }

    #[test]
    fn refresh_paths_empty_list_is_a_noop() {
        let dir = TestDir::new("refresh-empty");
        let lock = acquire_lock(&dir);
        let store = MemoryStore::default();
        let original = store.seed_indexed("src/a.rs", ONE_FN_BYTES, 12, 100, 1);
        let mut source = MemorySource::new();
        source.disk("src/a.rs", TWO_FN_MULTI_BYTES, 200);
        store.calls.reset();

        let report =
            refresh_paths(&lock, &store, &source, &[], 999).expect("empty refresh succeeds");

        assert_eq!(report, SyncReport::default());
        assert_eq!(source.read_calls(), Vec::<String>::new());
        assert_eq!(store.calls.replace(), 0);
        assert_eq!(store.calls.remove(), 0);
        assert_eq!(store.stored_record("src/a.rs"), Some(original));
    }

    fn assert_store_error(result: Result<SyncReport, SyncError>, fragment: &str) {
        match result {
            Err(SyncError::Store(StoreError::Backend(message))) => {
                assert!(
                    message.contains(fragment),
                    "expected backend error containing {fragment:?}, got {message:?}"
                );
            }
            other => panic!("expected injected store error, got {other:?}"),
        }
    }

    #[test]
    fn sync_project_propagates_store_and_source_errors() {
        let dir = TestDir::new("sync-errors");
        let lock = acquire_lock(&dir);

        let store = MemoryStore::default();
        store.fail.all_files.store(true, Ordering::SeqCst);
        let mut source = MemorySource::new();
        source.walk_bytes("src/lib.rs", ONE_FN_BYTES, 100);
        assert_store_error(
            sync_project(&lock, &store, &source, SyncOptions::default(), 1),
            "all_files",
        );
        assert_eq!(source.walk_calls(), 0);

        let store = MemoryStore::default();
        store.seed_indexed("keep.rs", ONE_FN_BYTES, 12, 100, 1);
        store.calls.reset();
        let mut source = MemorySource::new();
        source.fail_walk("walk exploded");
        match sync_project(&lock, &store, &source, SyncOptions::default(), 1) {
            Err(SyncError::Source(message)) => assert_eq!(message, "walk exploded"),
            other => panic!("expected source error, got {other:?}"),
        }
        assert_eq!(source.walk_calls(), 1);
        assert_eq!(store.calls.replace(), 0);
        assert_eq!(store.calls.remove(), 0);
        assert_eq!(store.stored_paths(), vec!["keep.rs"]);

        let store = MemoryStore::default();
        store.seed_indexed("keep.rs", ONE_FN_BYTES, 12, 100, 1);
        store.calls.reset();
        let mut source = MemorySource::new();
        source.walk("src/lib.rs", 12, 200);
        source.fail_read("src/lib.rs", "read exploded");
        match sync_project(&lock, &store, &source, SyncOptions::default(), 1) {
            Err(SyncError::Source(message)) => assert_eq!(message, "read exploded"),
            other => panic!("expected source error, got {other:?}"),
        }
        assert_eq!(source.read_calls(), vec!["src/lib.rs"]);
        assert_eq!(store.calls.replace(), 0);
        assert_eq!(store.calls.remove(), 0);
        assert_eq!(store.stored_paths(), vec!["keep.rs"]);

        let store = MemoryStore::default();
        store.fail.file.store(true, Ordering::SeqCst);
        let mut source = MemorySource::new();
        source.walk_bytes("src/lib.rs", ONE_FN_BYTES, 100);
        assert_store_error(
            sync_project(&lock, &store, &source, SyncOptions::default(), 1),
            "file failure",
        );
        assert_eq!(store.calls.replace(), 0);
        assert_eq!(store.calls.remove(), 0);

        let store = MemoryStore::default();
        store.fail.replace.store(true, Ordering::SeqCst);
        let mut source = MemorySource::new();
        source.walk_bytes("src/lib.rs", ONE_FN_BYTES, 100);
        assert_store_error(
            sync_project(&lock, &store, &source, SyncOptions::default(), 1),
            "replace failure",
        );
        assert_eq!(store.calls.replace(), 1);
        assert_eq!(store.calls.remove(), 0);
        assert_eq!(store.stored_paths(), Vec::<String>::new());

        let store = MemoryStore::default();
        store.seed_indexed("gone.rs", ONE_FN_BYTES, 12, 100, 1);
        store.fail.remove.store(true, Ordering::SeqCst);
        store.calls.reset();
        let mut source = MemorySource::new();
        source.walk("gone.rs", 12, 200);
        assert_store_error(
            sync_project(&lock, &store, &source, SyncOptions::default(), 1),
            "remove failure",
        );
        assert_eq!(store.calls.remove(), 1);
        assert_eq!(store.stored_paths(), vec!["gone.rs"]);
    }

    #[test]
    fn refresh_paths_propagates_source_and_store_errors() {
        let dir = TestDir::new("refresh-errors");
        let lock = acquire_lock(&dir);

        let store = MemoryStore::default();
        store.seed_indexed("src/a.rs", ONE_FN_BYTES, 12, 100, 1);
        store.calls.reset();
        let mut source = MemorySource::new();
        source.fail_read("src/a.rs", "refresh read exploded");
        let paths = vec!["src/a.rs".to_string()];
        match refresh_paths(&lock, &store, &source, &paths, 1) {
            Err(SyncError::Source(message)) => assert_eq!(message, "refresh read exploded"),
            other => panic!("expected source error, got {other:?}"),
        }
        assert_eq!(source.read_calls(), paths);
        assert_eq!(store.calls.replace(), 0);
        assert_eq!(store.calls.remove(), 0);

        let store = MemoryStore::default();
        store.seed_indexed("src/a.rs", ONE_FN_BYTES, 12, 100, 1);
        store.fail.remove.store(true, Ordering::SeqCst);
        store.calls.reset();
        let source = MemorySource::new();
        assert_store_error(
            refresh_paths(&lock, &store, &source, &paths, 1),
            "remove failure",
        );
        assert_eq!(store.calls.remove(), 1);
        assert_eq!(store.stored_paths(), vec!["src/a.rs"]);
    }

    #[test]
    fn sync_error_display_and_conversion() {
        let store_error: SyncError = StoreError::Busy.into();
        assert!(matches!(store_error, SyncError::Store(StoreError::Busy)));
        assert!(store_error.to_string().contains("busy"));
        assert!(std::error::Error::source(&store_error).is_some());

        let io_error: SyncError =
            std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied").into();
        assert!(matches!(io_error, SyncError::Io(_)));
        assert!(io_error.to_string().contains("denied"));
        assert!(std::error::Error::source(&io_error).is_some());

        let source_error = SyncError::Source("walk failed".into());
        assert_eq!(
            source_error.to_string(),
            "project source error: walk failed"
        );
        assert!(std::error::Error::source(&source_error).is_none());
    }
}
