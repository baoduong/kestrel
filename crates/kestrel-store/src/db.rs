use std::{
    fs, io,
    path::{Path, PathBuf},
};

use rusqlite::{Connection, ErrorCode};
use thiserror::Error;

use crate::{migrations, usage};

#[derive(Debug, Error)]
pub enum StoreError {
    #[error(transparent)]
    Sql(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("newer schema version {found}; this Kestrel supports {supported}")]
    NewerSchemaVersion { found: u64, supported: u64 },
    #[error("damaged database: {0}")]
    Damaged(String),
    #[error("invalid alias: enter non-empty text without surrounding whitespace")]
    InvalidAlias,
    #[error("alias already exists: {0}")]
    DuplicateAlias(String),
    #[error("no alias called '{0}'")]
    UnknownAlias(String),
    #[error("enter a non-empty snippet name")]
    InvalidSnippetName,
    #[error("a snippet keyword must contain at least two characters and no whitespace")]
    InvalidSnippetKeyword,
    #[error("keyword '{keyword}' already belongs to snippet '{name}'")]
    DuplicateSnippetKeyword { keyword: String, name: String },
    #[error(
        "keyword '{keyword}' cannot be used because '{existing}' (snippet '{name}') would always expand first"
    )]
    ShadowedSnippetKeyword {
        keyword: String,
        existing: String,
        name: String,
    },
    #[error("snippet not found: {0}")]
    SnippetNotFound(String),
    #[error("enter a non-empty quicklink name")]
    InvalidQuicklinkName,
    #[error(transparent)]
    InvalidQuicklinkDestination(#[from] kestrel_core::DestinationError),
    #[error("quicklink not found: {0}")]
    QuicklinkNotFound(String),
    #[error("invalid reverse-DNS extension id: {0}")]
    InvalidExtensionId(String),
    #[error("unsupported manifest schema version {0}; supported range: 1..=1")]
    UnsupportedManifestVersion(i64),
    #[error("extension not found: {0}")]
    ExtensionNotFound(String),
    #[error("finish pending cleanup for extension {0} before changing it")]
    ExtensionCleanupPending(String),
    #[error("could not remove an extension's stored credentials: {0}")]
    KeychainCleanup(String),
    #[error("no matching public preference declaration")]
    PublicPreferenceMismatch,
    #[error("duplicate preference declaration: {0}")]
    DuplicateExtensionPreference(String),
    #[error("cannot manage installed extensions from a temporary recovery database")]
    TemporaryExtensionStore,
    #[error("SQLite selected journal mode {0} instead of WAL")]
    JournalMode(String),
}

#[derive(Debug, Error)]
pub enum Recovery {
    #[error(
        "Previous preferences, aliases, snippets, quicklinks and usage are unavailable ({reason}). Original files saved in {backup:?}."
    )]
    Replaced { backup: PathBuf, reason: StoreError },
    #[error(
        "Preferences, aliases, snippets, quicklinks and usage at {path:?} are unavailable ({reason}). Changes this session are temporary."
    )]
    Temporary { path: PathBuf, reason: StoreError },
}

#[derive(Debug)]
pub struct Store {
    pub(crate) conn: Connection,
    pub(crate) extension_data_root: Option<PathBuf>,
    recovery: Option<Recovery>,
}

impl Store {
    /// # Errors
    /// Returns a named error for a newer schema, or an error if no usable store can be opened.
    pub fn open() -> Result<Self, StoreError> {
        let home = std::env::home_dir()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "home directory unavailable"))?;
        Self::open_at(home.join("Library/Application Support/Kestrel/kestrel.db"))
    }

    /// # Errors
    /// A newer schema is refused intact. Lock contention and unexpected SQL errors are propagated.
    pub fn open_at(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let path = path.as_ref();
        match Self::open_file(path) {
            Ok(store) => Ok(store),
            Err(reason)
                if matches!(&reason, StoreError::Damaged(_))
                    || matches!(&reason, StoreError::Sql(e) if matches!(e.sqlite_error_code(), Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase))) =>
            {
                match quarantine(path) {
                    Ok(backup) => {
                        let mut store = match Self::open_file(path) {
                            Ok(store) => store,
                            Err(error) => return Self::temporary(&backup, error),
                        };
                        store.recovery = Some(Recovery::Replaced { backup, reason });
                        Ok(store)
                    }
                    Err(error) => Self::temporary(path, error.into()),
                }
            }
            Err(reason)
                if matches!(&reason, StoreError::Io(_))
                    || matches!(&reason, StoreError::Sql(e) if matches!(e.sqlite_error_code(), Some(ErrorCode::CannotOpen | ErrorCode::ReadOnly | ErrorCode::SystemIoFailure | ErrorCode::PermissionDenied))) =>
            {
                Self::temporary(path, reason)
            }
            Err(error) => Err(error),
        }
    }

    #[must_use]
    pub fn recovery(&self) -> Option<&Recovery> {
        self.recovery.as_ref()
    }

    fn open_file(path: &Path) -> Result<Self, StoreError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut conn = Connection::open(path)?;
        migrations::check_version(&conn)?;
        let check: String = conn.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
        if check != "ok" {
            return Err(StoreError::Damaged(check));
        }
        let mode: String = conn.query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))?;
        if mode != "wal" {
            return Err(StoreError::JournalMode(mode));
        }
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        migrations::initialize(&mut conn)?;
        usage::register_decay(&conn)?;
        Ok(Self {
            conn,
            recovery: None,
            extension_data_root: Some(path.with_file_name("ext")),
        })
    }

    fn temporary(path: &Path, reason: StoreError) -> Result<Self, StoreError> {
        let mut conn = Connection::open_in_memory()?;
        migrations::initialize(&mut conn)?;
        usage::register_decay(&conn)?;
        Ok(Self {
            conn,
            recovery: Some(Recovery::Temporary {
                path: path.into(),
                reason,
            }),
            extension_data_root: None,
        })
    }
}

fn quarantine(path: &Path) -> io::Result<PathBuf> {
    let backup = tempfile::Builder::new()
        .prefix("kestrel-damaged-")
        .tempdir_in(path.parent().unwrap_or(Path::new(".")))?
        .keep();
    // Keep WAL and rollback journals with their database, never with its replacement.
    for suffix in ["-wal", "-shm", "-journal", ""] {
        let mut source = path.as_os_str().to_owned();
        source.push(suffix);
        let source = Path::new(&source);
        let name = source
            .file_name()
            .ok_or_else(|| io::Error::other("database has no filename"))?;
        match fs::rename(source, backup.join(name)) {
            Err(e) if !suffix.is_empty() && e.kind() == io::ErrorKind::NotFound => (),
            result => result?,
        }
    }
    Ok(backup)
}
