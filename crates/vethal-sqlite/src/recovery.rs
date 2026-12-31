//! Versioned index discovery, validation, and corruption recovery.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::Connection;
use vethal_core::store::StoreError;

use crate::error::map_sqlite;
use crate::schema::{self, SCHEMA_VERSION};
use crate::store::SqliteIndexStore;

const LOCK_TIMEOUT: Duration = Duration::from_secs(5);
const LOCK_RETRY_INTERVAL: Duration = Duration::from_millis(10);

/// Result of opening an index in a project directory.
pub struct OpenOutcome {
    store: SqliteIndexStore,
    recovered: bool,
    index_path: PathBuf,
}

impl OpenOutcome {
    pub(crate) fn new(store: SqliteIndexStore, recovered: bool, index_path: PathBuf) -> Self {
        Self {
            store,
            recovered,
            index_path,
        }
    }

    /// Returns true when this call created a new sequenced index file because
    /// the active index was damaged or incompatible.
    pub fn recovered(&self) -> bool {
        self.recovered
    }

    /// Path of the active index file that was opened.
    pub fn index_path(&self) -> &Path {
        &self.index_path
    }

    /// The opened SQLite store.
    pub fn store(&self) -> &SqliteIndexStore {
        &self.store
    }
}

/// Outcome of inspecting the active index without creating anything.
pub(crate) enum ActiveIndex {
    Valid(SqliteIndexStore, PathBuf),
    Recoverable(u64),
    Absent,
}

fn index_file_name(sequence: u64) -> String {
    if sequence == 0 {
        format!("index-v{SCHEMA_VERSION}.db")
    } else {
        format!("index-v{SCHEMA_VERSION}-{sequence}.db")
    }
}

fn parse_index_file_name(name: &str) -> Option<u64> {
    let prefix = format!("index-v{SCHEMA_VERSION}");
    let rest = name.strip_prefix(&prefix)?;
    if rest == ".db" {
        return Some(0);
    }
    let digits = rest.strip_prefix('-')?.strip_suffix(".db")?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let sequence: u64 = digits.parse().ok()?;
    (sequence >= 1).then_some(sequence)
}

/// Finds the highest-sequence active index file for the current schema version.
pub fn discover_active_index(project_dir: &Path) -> Result<Option<(u64, PathBuf)>, StoreError> {
    let entries = fs::read_dir(project_dir).map_err(StoreError::Io)?;
    let mut candidates = Vec::new();
    for entry in entries {
        let entry = entry.map_err(StoreError::Io)?;
        let file_type = entry.file_type().map_err(StoreError::Io)?;
        if !file_type.is_file() {
            continue;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(sequence) = parse_index_file_name(name) else {
            continue;
        };
        candidates.push((sequence, entry.path()));
    }
    Ok(candidates
        .into_iter()
        .max_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1))))
}

#[derive(Debug)]
struct SyncLock {
    file: File,
}

impl SyncLock {
    fn acquire(path: &Path) -> Result<Self, StoreError> {
        Self::acquire_with_timeout(path, LOCK_TIMEOUT)
    }

    fn acquire_with_timeout(path: &Path, timeout: Duration) -> Result<Self, StoreError> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(StoreError::Io)?;
        let deadline = Instant::now() + timeout;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Self { file }),
                Err(TryLockError::WouldBlock) => {
                    if Instant::now() >= deadline {
                        return Err(StoreError::Busy);
                    }
                    thread::sleep(LOCK_RETRY_INTERVAL);
                }
                Err(TryLockError::Error(error)) => return Err(StoreError::Io(error)),
            }
        }
    }
}

impl Drop for SyncLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

pub(crate) fn validate_connection(connection: &Connection) -> Result<(), StoreError> {
    let quick_check: String = connection
        .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))
        .map_err(map_sqlite)?;
    if quick_check != "ok" {
        return Err(StoreError::Corrupted(format!(
            "PRAGMA quick_check reported: {quick_check}"
        )));
    }
    schema::validate_existing(connection)
}

#[cfg(test)]
pub(crate) fn validate_index(path: &Path) -> Result<(), StoreError> {
    use rusqlite::OpenFlags;

    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(map_sqlite)?;
    schema::configure_busy_timeout(&connection).map_err(map_sqlite)?;
    validate_connection(&connection)
}

pub(crate) fn inspect_active_index(project_dir: &Path) -> Result<ActiveIndex, StoreError> {
    let Some((sequence, path)) = discover_active_index(project_dir)? else {
        return Ok(ActiveIndex::Absent);
    };
    match SqliteIndexStore::open_existing_validated(&path) {
        Ok(store) => Ok(ActiveIndex::Valid(store, path)),
        Err(StoreError::Corrupted(_) | StoreError::VersionMismatch(_)) => {
            Ok(ActiveIndex::Recoverable(sequence))
        }
        Err(error) => Err(error),
    }
}

pub(crate) fn recover_to_next_sequence(
    project_dir: &Path,
    project_root: &str,
    lock_path: &Path,
) -> Result<OpenOutcome, StoreError> {
    let _lock = SyncLock::acquire(lock_path)?;

    match inspect_active_index(project_dir)? {
        ActiveIndex::Valid(store, path) => Ok(OpenOutcome::new(store, false, path)),
        ActiveIndex::Recoverable(sequence) => {
            let next = sequence.checked_add(1).ok_or_else(|| {
                StoreError::Backend("index sequence number exhausted".to_string())
            })?;
            let next_path = project_dir.join(index_file_name(next));
            let store = create_index_store(&next_path, project_root)?;
            Ok(OpenOutcome::new(store, true, next_path))
        }
        ActiveIndex::Absent => {
            let base_path = project_dir.join(index_file_name(0));
            let store = create_index_store(&base_path, project_root)?;
            Ok(OpenOutcome::new(store, false, base_path))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileIdentity {
    #[cfg(windows)]
    volume_serial_number: u32,
    #[cfg(windows)]
    file_index: u64,
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
    #[cfg(not(any(windows, unix)))]
    len: u64,
}

impl FileIdentity {
    #[cfg(windows)]
    fn from_file(file: &File) -> Result<Self, StoreError> {
        use std::ffi::c_void;
        use std::mem::MaybeUninit;
        use std::os::windows::io::AsRawHandle;

        #[repr(C)]
        struct ByHandleFileInformation {
            file_attributes: u32,
            creation_time: [u32; 2],
            last_access_time: [u32; 2],
            last_write_time: [u32; 2],
            volume_serial_number: u32,
            file_size_high: u32,
            file_size_low: u32,
            number_of_links: u32,
            file_index_high: u32,
            file_index_low: u32,
        }

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetFileInformationByHandle(
                file: *mut c_void,
                information: *mut ByHandleFileInformation,
            ) -> i32;
        }

        let mut information = MaybeUninit::<ByHandleFileInformation>::zeroed();
        // SAFETY: `file` owns a valid open handle and `information` is a valid
        // writable pointer to a properly sized BY_HANDLE_FILE_INFORMATION.
        let success =
            unsafe { GetFileInformationByHandle(file.as_raw_handle(), information.as_mut_ptr()) };
        if success == 0 {
            return Err(StoreError::Io(std::io::Error::last_os_error()));
        }
        // SAFETY: the API returned success and initialized `information`.
        let information = unsafe { information.assume_init() };
        let file_index =
            (u64::from(information.file_index_high) << 32) | u64::from(information.file_index_low);
        Ok(Self {
            volume_serial_number: information.volume_serial_number,
            file_index,
        })
    }

    #[cfg(unix)]
    fn from_metadata(metadata: &fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;

        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
        }
    }

    #[cfg(unix)]
    fn from_file(file: &File) -> Result<Self, StoreError> {
        let metadata = file.metadata().map_err(StoreError::Io)?;
        Ok(Self::from_metadata(&metadata))
    }

    #[cfg(not(any(windows, unix)))]
    fn from_file(file: &File) -> Result<Self, StoreError> {
        let metadata = file.metadata().map_err(StoreError::Io)?;
        Ok(Self {
            len: metadata.len(),
        })
    }

    fn from_path(path: &Path) -> Result<Self, StoreError> {
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;

            const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
            let file = OpenOptions::new()
                .read(true)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(path)
                .map_err(StoreError::Io)?;
            let metadata = file.metadata().map_err(StoreError::Io)?;
            if !metadata.is_file() {
                return Err(StoreError::Backend(format!(
                    "index path is not a regular file: {}",
                    path.display()
                )));
            }
            Self::from_file(&file)
        }
        #[cfg(unix)]
        {
            let metadata = fs::symlink_metadata(path).map_err(StoreError::Io)?;
            if !metadata.is_file() {
                return Err(StoreError::Backend(format!(
                    "index path is not a regular file: {}",
                    path.display()
                )));
            }
            Ok(Self::from_metadata(&metadata))
        }
        #[cfg(not(any(windows, unix)))]
        {
            let file = File::open(path).map_err(StoreError::Io)?;
            Self::from_file(&file)
        }
    }
}

struct ReservedNewIndex {
    _file: File,
    identity: FileIdentity,
}

fn ensure_absent(path: &Path, description: &str) -> Result<(), StoreError> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(StoreError::Backend(format!(
            "{description} already exists: {}",
            path.display()
        ))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(StoreError::Io(error)),
    }
}

fn sidecar_path(path: &Path, suffix: &str) -> PathBuf {
    let mut sidecar = path.as_os_str().to_os_string();
    sidecar.push(suffix);
    PathBuf::from(sidecar)
}

fn ensure_new_index_path_available(path: &Path) -> Result<(), StoreError> {
    ensure_absent(path, "index path")?;
    for suffix in ["-wal", "-shm", "-journal"] {
        ensure_absent(&sidecar_path(path, suffix), "index sidecar")?;
    }
    Ok(())
}

fn reserve_new_index_file(path: &Path) -> Result<ReservedNewIndex, StoreError> {
    ensure_new_index_path_available(path)?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;

        const FILE_SHARE_READ: u32 = 0x1;
        const FILE_SHARE_WRITE: u32 = 0x2;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            StoreError::Backend(format!("index path already exists: {}", path.display()))
        } else {
            StoreError::Io(error)
        }
    })?;
    let identity = FileIdentity::from_file(&file)?;
    Ok(ReservedNewIndex {
        _file: file,
        identity,
    })
}

fn verify_path_identity(path: &Path, expected: FileIdentity) -> Result<(), StoreError> {
    let identity = FileIdentity::from_path(path)?;
    if identity != expected {
        return Err(StoreError::Backend(format!(
            "index path changed while creating it: {}",
            path.display()
        )));
    }
    Ok(())
}

fn verify_opened_reserved(
    path: &Path,
    reservation: &ReservedNewIndex,
    connection: &Connection,
) -> Result<(), StoreError> {
    verify_path_identity(path, reservation.identity)?;
    #[cfg(unix)]
    verify_unix_connection_identity(connection, reservation.identity)?;
    #[cfg(not(unix))]
    let _ = connection;
    Ok(())
}

#[cfg(unix)]
fn verify_unix_connection_identity(
    connection: &Connection,
    expected: FileIdentity,
) -> Result<(), StoreError> {
    use std::ffi::c_void;
    use std::mem::ManuallyDrop;
    use std::os::unix::io::FromRawFd;

    use rusqlite::ffi;

    #[repr(C)]
    struct UnixFilePrefix {
        p_method: *const c_void,
        p_vfs: *const c_void,
        p_inode: *const c_void,
        fd: i32,
    }

    let mut file_pointer: *mut ffi::sqlite3_file = std::ptr::null_mut();
    // SAFETY: `connection` owns a valid sqlite3 handle, `main` is a valid C
    // string, and `file_pointer` is a writable pointer for FILE_POINTER.
    let code = unsafe {
        ffi::sqlite3_file_control(
            connection.handle(),
            c"main".as_ptr(),
            ffi::SQLITE_FCNTL_FILE_POINTER,
            (&mut file_pointer as *mut *mut ffi::sqlite3_file).cast(),
        )
    };
    if code != ffi::SQLITE_OK || file_pointer.is_null() {
        return Err(StoreError::Backend(format!(
            "SQLite main file pointer is unavailable (code {code})"
        )));
    }
    // SAFETY: FILE_POINTER points to the Unix VFS sqlite3_file whose prefix is
    // pMethod, pVfs, pInode, then the operating-system file descriptor.
    let fd = unsafe { (*(file_pointer as *const UnixFilePrefix)).fd };
    if fd < 0 {
        return Err(StoreError::Backend(
            "SQLite main file descriptor is invalid".to_string(),
        ));
    }
    // SAFETY: the descriptor is owned by the SQLite connection; ManuallyDrop
    // only borrows it for fstat through File::metadata and never closes it.
    let borrowed = ManuallyDrop::new(unsafe { File::from_raw_fd(fd) });
    let metadata = borrowed.metadata().map_err(StoreError::Io)?;
    if !metadata.is_file() {
        return Err(StoreError::Backend(
            "SQLite main file is not a regular file".to_string(),
        ));
    }
    if FileIdentity::from_metadata(&metadata) != expected {
        return Err(StoreError::Backend(
            "SQLite connection opened a different file than the reserved index".to_string(),
        ));
    }
    Ok(())
}

fn open_reserved_index(
    path: &Path,
    project_root: &str,
    reservation: &ReservedNewIndex,
) -> Result<SqliteIndexStore, StoreError> {
    let connection = SqliteIndexStore::open_new_connection(path)?;
    verify_opened_reserved(path, reservation, &connection)?;
    SqliteIndexStore::initialize_new(path, project_root, connection)
}

fn create_index_store(path: &Path, project_root: &str) -> Result<SqliteIndexStore, StoreError> {
    let reservation = reserve_new_index_file(path)?;
    open_reserved_index(path, project_root, &reservation)
}

#[cfg(test)]
mod tests;
