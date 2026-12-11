//! What the app keeps while it runs.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex, RwLock};

use alg_core::aircraft::AircraftDb;
use alg_core::cache::{Cache, resolve_root};
use alg_core::job::Session;

use crate::commands::DbInfo;

pub struct AppState {
    pub cache: Cache,
    pub db: RwLock<DbSlot>,
    pub session: tokio::sync::Mutex<Session>,
    /// One generation at a time.
    pub running: AtomicBool,
    /// Report windows being printed, by job number.
    pub pdf_jobs: Mutex<HashMap<u64, PdfJob>>,
    pub next_job: AtomicU64,
}

/// A report window waiting to be printed.
pub struct PdfJob {
    pub model: serde_json::Value,
    /// `None`: show the window and its print dialog (not Windows).
    pub path: Option<PathBuf>,
    pub done: tokio::sync::oneshot::Sender<Result<Option<String>, String>>,
}

pub struct DbSlot {
    pub db: Option<Arc<AircraftDb>>,
    pub info: DbInfo,
}

impl AppState {
    /// Opens the cache: `ALG_CACHE_DIR`, else the OS cache directory (a
    /// settings panel comes in P5).
    pub fn open() -> alg_core::Result<Self> {
        let cache = Cache::open(resolve_root(None)?)?;
        Ok(Self {
            cache,
            db: RwLock::new(DbSlot {
                db: None,
                info: DbInfo::loading(),
            }),
            session: tokio::sync::Mutex::new(Session::default()),
            running: AtomicBool::new(false),
            pdf_jobs: Mutex::new(HashMap::new()),
            next_job: AtomicU64::new(1),
        })
    }

    pub fn db(&self) -> Option<Arc<AircraftDb>> {
        self.db.read().ok().and_then(|s| s.db.clone())
    }
}
