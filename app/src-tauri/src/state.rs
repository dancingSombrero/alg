//! What the app keeps while it runs.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, PoisonError, RwLock};

use alg_core::aircraft::AircraftDb;
use alg_core::cache::Cache;
use alg_core::job::Session;

use crate::commands::{CmdResult, DbInfo};
use crate::log::Log;
use crate::settings::Settings;

pub struct AppState {
    cache: RwLock<CacheSlot>,
    settings: RwLock<Settings>,
    settings_path: PathBuf,
    pub db: RwLock<DbSlot>,
    pub log: Log,
    pub session: tokio::sync::Mutex<Session>,
    /// One generation (or cache change) at a time.
    pub running: AtomicBool,
}

struct CacheSlot {
    cache: Cache,
    /// Why this is not the folder the settings name, if it is not.
    note: Option<String>,
}

pub struct DbSlot {
    pub db: Option<Arc<AircraftDb>>,
    pub info: DbInfo,
}

impl AppState {
    /// Reads the settings and opens the cache they name, else
    /// `ALG_CACHE_DIR`, else the OS cache directory.
    pub fn open(settings_path: PathBuf, log_dir: PathBuf) -> alg_core::Result<Self> {
        let settings = Settings::load(&settings_path);
        let log = Log::new(log_dir);
        let (cache, note) = settings.open_cache()?;
        log.line(&format!(
            "ALG {} started, cache {}",
            alg_core::VERSION,
            cache.root().display()
        ));
        if let Some(n) = &note {
            log.line(n);
        }
        Ok(Self {
            cache: RwLock::new(CacheSlot { cache, note }),
            settings: RwLock::new(settings),
            settings_path,
            log,
            db: RwLock::new(DbSlot {
                db: None,
                info: DbInfo::loading(),
            }),
            session: tokio::sync::Mutex::new(Session::default()),
            running: AtomicBool::new(false),
        })
    }

    pub fn cache(&self) -> Cache {
        let slot = self.cache.read().unwrap_or_else(PoisonError::into_inner);
        slot.cache.clone()
    }

    pub fn cache_note(&self) -> Option<String> {
        let slot = self.cache.read().unwrap_or_else(PoisonError::into_inner);
        slot.note.clone()
    }

    pub fn set_cache(&self, cache: Cache) {
        let mut slot = self.cache.write().unwrap_or_else(PoisonError::into_inner);
        *slot = CacheSlot { cache, note: None };
    }

    pub fn settings(&self) -> Settings {
        let s = self.settings.read().unwrap_or_else(PoisonError::into_inner);
        s.clone()
    }

    /// Saves the settings, then uses them.
    pub fn store_settings(&self, new: Settings) -> CmdResult<()> {
        new.save(&self.settings_path)?;
        *self
            .settings
            .write()
            .unwrap_or_else(PoisonError::into_inner) = new;
        Ok(())
    }

    pub fn db(&self) -> Option<Arc<AircraftDb>> {
        self.db.read().ok().and_then(|s| s.db.clone())
    }
}
