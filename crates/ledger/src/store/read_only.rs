//! Non-mutating SQLite inspection shared by the ledger's opening paths and
//! `aggountant doctor`.
//!
//! A read may never create or repair files in a company home. When a store has
//! no nonempty WAL and no rollback journal, SQLite is opened with
//! `?immutable=1`, which never touches the file. Otherwise the store and its
//! sidecar are copied into a private temporary directory outside the home and
//! inspected there. Only the main database file's stamp is compared before and
//! after: SQLite's side files are transient state managed under its locks, so
//! readers may create or remove them and writers may append to a WAL while the
//! main file stays at one consistent base. The same inspection serves the
//! doctor command and the library's refusal of an older store before it opens
//! the live database.

use std::fmt::Write as _;
use std::fs;
use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};

/// Why a store could not be inspected without writing to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreInspectionError {
    Unreadable,
    SnapshotUnavailable,
    Changed,
    UnsupportedJournal,
    InvalidWalHeader,
}

/// An inspected value plus the private copy it may still be reading from. Drop
/// it before removing the temporary directory.
pub struct StoreInspection<T> {
    pub value: T,
    _copy: Option<tempfile::TempDir>,
}

/// Open a private read-only view of `path` and run `inspect` on it. `home` is
/// the company home used to keep the private copy outside it. The store is
/// never opened for writing, and a nonempty WAL or rollback journal is read
/// from a private copy with the home's file stamps checked around it.
///
/// `E` is the caller's inspection error and may convert from
/// [`StoreInspectionError`]; the doctor maps it to its own problem variants.
pub fn inspect_store_read_only<T, E>(
    home: &Path,
    path: &Path,
    check_integrity: bool,
    inspect: impl FnOnce(Connection) -> Result<T, E>,
) -> Result<Option<StoreInspection<T>>, E>
where
    E: From<StoreInspectionError>,
{
    let wal = side_path(path, "-wal");
    let journal = side_path(path, "-journal");
    // SHM is only an index. SQLite can rebuild it from the copied WAL.
    let main_file = file_stamp(path)?;
    let mut has_wal = file_stamp(&wal)?.is_some_and(|wal| wal.len != 0);
    let journal_before = file_stamp(&journal)?;
    let mut has_journal = journal_before.is_some();
    if main_file.is_none() {
        if has_wal || has_journal {
            return Err(StoreInspectionError::Unreadable.into());
        }
        return Ok(None);
    }
    // A checkpoint, rollback recovery or rollback-mode write is the only thing
    // that changes the main database file. Side files appearing, growing,
    // shrinking or disappearing are normal concurrent SQLite activity; a copy
    // made while the main stamp is unchanged is a consistent snapshot.
    let unchanged = || match file_stamp(path)? {
        stamp if stamp == main_file => Ok(()),
        _ => Err(StoreInspectionError::Changed),
    };
    let copy = if has_wal || has_journal {
        if has_wal && has_journal {
            return Err(StoreInspectionError::UnsupportedJournal.into());
        }
        let copy = private_copy_dir(home)?;
        let db = copy.path().join("snapshot.sqlite");
        if !copy_file(path, &db)? {
            return Err(StoreInspectionError::Changed.into());
        }
        if has_wal {
            let wal_copy = side_path(&db, "-wal");
            if copy_file(&wal, &wal_copy)? {
                unchanged()?;
                // A WAL may grow while a writer commits, which keeps the
                // copied prefix a valid earlier snapshot. It may not be reset
                // or overwritten under the copy: that would mix two WAL
                // generations with one main database file.
                if !prefix_matches(&wal, &wal_copy)? {
                    return Err(StoreInspectionError::Changed.into());
                }
                unchanged()?;
                check_wal_header(&wal_copy)?;
            } else {
                // The WAL vanished while it was being read. If the main file
                // did not move, there is no uncheckpointed state to read.
                unchanged()?;
                has_wal = false;
            }
        }
        if has_journal {
            let journal_copy = side_path(&db, "-journal");
            if copy_file(&journal, &journal_copy)? {
                unchanged()?;
                if file_stamp(&journal)? != journal_before {
                    return Err(StoreInspectionError::Changed.into());
                }
                if references_super_journal(&journal_copy)
                    .map_err(|_| StoreInspectionError::SnapshotUnavailable)?
                {
                    return Err(StoreInspectionError::UnsupportedJournal.into());
                }
            } else {
                unchanged()?;
                has_journal = false;
            }
        }
        unchanged()?;
        Some(copy)
    } else {
        None
    };
    let conn = match &copy {
        Some(copy) => open_copy(&copy.path().join("snapshot.sqlite"), has_journal)?,
        // READ_ONLY alone can touch side files. No pages are missing from the
        // main DB when there is no rollback journal or nonempty WAL.
        None => immutable_connection(path)?,
    };
    let result = (|| -> Result<T, E> {
        validate_connection(&conn, has_wal, check_integrity)?;
        inspect(conn)
    })();
    unchanged()?;
    Ok(Some(StoreInspection {
        value: result?,
        _copy: copy,
    }))
}

fn validate_connection(
    conn: &Connection,
    has_wal: bool,
    check_integrity: bool,
) -> Result<(), StoreInspectionError> {
    // A diagnostic query may sort; keep SQLite's temporary state off disk too.
    conn.pragma_update(None, "temp_store", "MEMORY")
        .map_err(|_| StoreInspectionError::Unreadable)?;
    if has_wal {
        let mode: String = conn
            .pragma_query_value(None, "journal_mode", |row| row.get(0))
            .map_err(|_| StoreInspectionError::Unreadable)?;
        if mode != "wal" {
            return Err(StoreInspectionError::UnsupportedJournal);
        }
    }
    if check_integrity {
        let integrity: String = conn
            .pragma_query_value(None, "quick_check", |row| row.get(0))
            .map_err(|_| StoreInspectionError::Unreadable)?;
        if integrity != "ok" {
            return Err(StoreInspectionError::Unreadable);
        }
    }
    Ok(())
}

#[derive(PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    unix: (u64, u64, i64, i64),
}

fn file_stamp(path: &Path) -> Result<Option<FileStamp>, StoreInspectionError> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => meta,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        _ => return Err(StoreInspectionError::Unreadable),
    };
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt as _;
    Ok(Some(FileStamp {
        len: meta.len(),
        modified: meta
            .modified()
            .map_err(|_| StoreInspectionError::Unreadable)?,
        #[cfg(unix)]
        unix: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
    }))
}

pub(crate) fn side_path(path: &Path, suffix: &str) -> PathBuf {
    let mut side = path.as_os_str().to_os_string();
    side.push(suffix);
    side.into()
}

fn open_copy(path: &Path, recover_rollback: bool) -> Result<Connection, StoreInspectionError> {
    if recover_rollback {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|_| StoreInspectionError::Unreadable)?;
        // Reading the header takes SQLite's read lock, which triggers any hot
        // rollback recovery. Inspection itself still requires a read-only handle.
        conn.pragma_query_value(None, "schema_version", |row| row.get::<_, i32>(0))
            .map_err(|_| StoreInspectionError::Unreadable)?;
        conn.close().map_err(|_| StoreInspectionError::Unreadable)?;
    }
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| StoreInspectionError::Unreadable)
}

fn private_copy_dir(home: &Path) -> Result<tempfile::TempDir, StoreInspectionError> {
    let home = fs::canonicalize(home).map_err(|_| StoreInspectionError::SnapshotUnavailable)?;
    let parent = fs::canonicalize(std::env::temp_dir())
        .map_err(|_| StoreInspectionError::SnapshotUnavailable)?;
    if parent.starts_with(home) {
        return Err(StoreInspectionError::SnapshotUnavailable);
    }
    let mut builder = tempfile::Builder::new();
    builder.prefix("aggountant-inspect-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    builder
        .tempdir_in(parent)
        .map_err(|_| StoreInspectionError::SnapshotUnavailable)
}

/// Copy `source` into the private directory. Returns `false` when the source
/// vanished before it could be opened, which for a side file is benign if the
/// main database did not change.
fn copy_file(source: &Path, dest: &Path) -> Result<bool, StoreInspectionError> {
    // Do not preserve source permissions: even a read-only home can be copied
    // and recovered, and access to the copy is confined to the private dir.
    match (|| {
        io::copy(
            &mut fs::File::open(source)?,
            &mut fs::File::create_new(dest)?,
        )
    })() {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(_) => Err(StoreInspectionError::SnapshotUnavailable),
    }
}

/// Whether the copied WAL bytes are still a prefix of the current WAL file.
/// Growth from an appending writer keeps the snapshot valid; a reset or
/// overwrite replaces the bytes at the same offsets and is refused.
fn prefix_matches(source: &Path, copy: &Path) -> Result<bool, StoreInspectionError> {
    let mut source_file = match fs::File::open(source) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err(StoreInspectionError::SnapshotUnavailable),
    };
    let source_len = source_file
        .metadata()
        .map_err(|_| StoreInspectionError::SnapshotUnavailable)?
        .len();
    let copy_len = fs::metadata(copy)
        .map_err(|_| StoreInspectionError::SnapshotUnavailable)?
        .len();
    if source_len < copy_len {
        return Ok(false);
    }
    let mut copy_file =
        fs::File::open(copy).map_err(|_| StoreInspectionError::SnapshotUnavailable)?;
    let mut left = copy_len;
    let mut source_buf = [0_u8; 8192];
    let mut copy_buf = [0_u8; 8192];
    while left > 0 {
        let take = left.min(source_buf.len() as u64) as usize;
        source_file
            .read_exact(&mut source_buf[..take])
            .map_err(|_| StoreInspectionError::Changed)?;
        copy_file
            .read_exact(&mut copy_buf[..take])
            .map_err(|_| StoreInspectionError::SnapshotUnavailable)?;
        if source_buf[..take] != copy_buf[..take] {
            return Ok(false);
        }
        left -= take as u64;
    }
    Ok(true)
}

fn check_wal_header(path: &Path) -> Result<(), StoreInspectionError> {
    // SQLite can silently ignore an unrecognizable WAL header and read the
    // older main file. Check just the header (SQLite fileformat §4.1–4.2);
    // let SQLite decide which frames belong to complete transactions.
    let mut header = [0; 32];
    fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .map_err(|error| match error.kind() {
            ErrorKind::UnexpectedEof => StoreInspectionError::InvalidWalHeader,
            _ => StoreInspectionError::SnapshotUnavailable,
        })?;
    let be_word = |offset| u32::from_be_bytes(header[offset..offset + 4].try_into().unwrap());
    let word = match be_word(0) {
        0x377f_0682 => u32::from_le_bytes,
        0x377f_0683 => u32::from_be_bytes,
        _ => return Err(StoreInspectionError::InvalidWalHeader),
    };
    let size = be_word(8);
    if !(512..=65_536).contains(&size) || !size.is_power_of_two() {
        return Err(StoreInspectionError::InvalidWalHeader);
    }
    let (mut s0, mut s1) = (0_u32, 0_u32);
    for &[a, b, c, d, e, f, g, h] in header[..24].as_chunks::<8>().0 {
        s0 = s0.wrapping_add(word([a, b, c, d])).wrapping_add(s1);
        s1 = s1.wrapping_add(word([e, f, g, h])).wrapping_add(s0);
    }
    if (s0, s1) != (be_word(24), be_word(28)) {
        return Err(StoreInspectionError::InvalidWalHeader);
    }
    Ok(())
}

fn references_super_journal(path: &Path) -> io::Result<bool> {
    // SQLite's rollback format ends with this magic when the journal has a
    // super-journal pathname. Recovery must not follow it out of the copy.
    // aggountant's stores never transact across ATTACHed databases.
    const MAGIC: [u8; 8] = [0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7];
    let mut file = fs::File::open(path)?;
    if file.metadata()?.len() < MAGIC.len() as u64 {
        return Ok(false);
    }
    file.seek(SeekFrom::End(-8))?;
    let mut footer = [0; 8];
    file.read_exact(&mut footer)?;
    Ok(footer == MAGIC)
}

fn immutable_connection(path: &Path) -> Result<Connection, StoreInspectionError> {
    let path = fs::canonicalize(path).map_err(|_| StoreInspectionError::Unreadable)?;
    let mut uri = "file:".to_string();
    for &byte in path.as_os_str().as_encoded_bytes() {
        match byte {
            b'/' | b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'_' | b'-' => {
                uri.push(char::from(byte))
            }
            _ => write!(uri, "%{byte:02X}").expect("writing to String"),
        }
    }
    uri.push_str("?immutable=1");
    Connection::open_with_flags(
        uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
    .map_err(|_| StoreInspectionError::Unreadable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wal_prefix_survives_growth_but_not_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("wal");
        let copy = dir.path().join("copy");
        fs::write(&source, b"header-then-frames").unwrap();
        fs::write(&copy, b"header-then").unwrap();
        assert!(prefix_matches(&source, &copy).unwrap());

        fs::write(&source, b"header-then-frames-more").unwrap();
        assert!(prefix_matches(&source, &copy).unwrap());

        fs::write(&source, b"HEADER-then-frames-more").unwrap();
        assert!(!prefix_matches(&source, &copy).unwrap());

        fs::write(&source, b"head").unwrap();
        assert!(!prefix_matches(&source, &copy).unwrap());
    }
}
