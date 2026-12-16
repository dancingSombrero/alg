//! The app's settings file and the Settings panel's commands (cache folder,
//! usage, retention, clearing). See DESIGN.md, "Implementation, settings".

use std::path::{Path, PathBuf};

use alg_core::cache::{Cache, ClearScope, Removed, Retention, Usage, resolve_root, write_atomic};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;

use crate::commands::{CmdResult, Running, err, load_aircraft_db};
use crate::state::AppState;

/// `settings.json` in the app's config folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The cache folder; `None` means `ALG_CACHE_DIR`, else the OS default.
    pub cache_dir: Option<PathBuf>,
    pub retention: Retention,
}

impl Settings {
    /// Reads `path`; the defaults if it is missing or unreadable.
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> CmdResult<()> {
        let json = serde_json::to_vec_pretty(self).map_err(err)?;
        write_atomic(path, &json).map_err(err)
    }

    /// Opens the cache these settings name. A folder that cannot be opened
    /// (an unplugged drive, say) gives the default cache and a note.
    pub fn open_cache(&self) -> alg_core::Result<(Cache, Option<String>)> {
        let Some(dir) = &self.cache_dir else {
            return Ok((Cache::open(resolve_root(None)?)?, None));
        };
        match Cache::open(dir) {
            Ok(c) => Ok((c, None)),
            Err(e) => {
                let c = Cache::open(resolve_root(None)?)?;
                let note = format!(
                    "The cache folder {} could not be opened ({e}); using {} for now.",
                    dir.display(),
                    c.root().display()
                );
                Ok((c, Some(note)))
            }
        }
    }
}

/// Where the cache goes when the user picks `dir`: the folder itself if it is
/// empty or already a cache, else an `alg` folder inside it.
fn cache_root_in(dir: &Path) -> PathBuf {
    let empty = std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_none());
    if empty || dir.join("cache.json").is_file() {
        dir.to_path_buf()
    } else {
        dir.join("alg")
    }
}

/// What the Settings panel shows.
#[derive(Debug, Clone, Serialize)]
pub struct SettingsView {
    /// The cache folder was chosen here (not the default).
    pub custom_cache_dir: bool,
    pub retention: Retention,
    pub usage: Usage,
    /// Something to tell the user, e.g. that the folder could not be opened.
    pub note: Option<String>,
}

async fn view(state: &AppState) -> CmdResult<SettingsView> {
    let cache = state.cache();
    let usage = tauri::async_runtime::spawn_blocking(move || cache.usage())
        .await
        .map_err(err)?;
    let s = state.settings();
    Ok(SettingsView {
        custom_cache_dir: s.cache_dir.is_some(),
        retention: s.retention,
        usage,
        note: state.cache_note(),
    })
}

#[tauri::command]
pub async fn settings_view(state: State<'_, AppState>) -> CmdResult<SettingsView> {
    view(&state).await
}

#[tauri::command]
pub async fn set_retention(
    state: State<'_, AppState>,
    retention: Retention,
) -> CmdResult<SettingsView> {
    let mut s = state.settings();
    s.retention = retention;
    state.store_settings(s)?;
    view(&state).await
}

/// Asks for a cache folder and switches to it; `None` if cancelled.
#[tauri::command]
pub async fn choose_cache_dir(
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<Option<SettingsView>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_folder(move |p| {
        let _ = tx.send(p);
    });
    let Some(dir) = rx.await.ok().flatten().and_then(|p| p.into_path().ok()) else {
        return Ok(None);
    };
    switch_cache(&app, &state, Some(cache_root_in(&dir)))?;
    view(&state).await.map(Some)
}

/// Back to `ALG_CACHE_DIR`, else the OS default.
#[tauri::command]
pub async fn reset_cache_dir(
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<SettingsView> {
    switch_cache(&app, &state, None)?;
    view(&state).await
}

/// The old folder is left as it is.
fn switch_cache(app: &AppHandle, state: &AppState, dir: Option<PathBuf>) -> CmdResult<()> {
    let _running = Running::start(&state.running)?;
    let root = match &dir {
        Some(d) => d.clone(),
        None => resolve_root(None).map_err(err)?,
    };
    let cache = Cache::open(root).map_err(err)?;
    let mut s = state.settings();
    s.cache_dir = dir;
    state.store_settings(s)?;
    state.set_cache(cache);
    // The new folder needs its own copy of the aircraft DB.
    let app = app.clone();
    tauri::async_runtime::spawn(async move { load_aircraft_db(app).await });
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct Cleared {
    pub removed: Removed,
    pub view: SettingsView,
}

#[tauri::command]
pub async fn clear_cache(state: State<'_, AppState>, scope: ClearScope) -> CmdResult<Cleared> {
    let removed = {
        let _running = Running::start(&state.running)?;
        let cache = state.cache();
        tauri::async_runtime::spawn_blocking(move || cache.clear(scope))
            .await
            .map_err(err)?
    };
    Ok(Cleared {
        removed,
        view: view(&state).await?,
    })
}

/// Applies the retention rules, if any. The caller makes sure that nothing is
/// using the cache.
pub async fn prune(state: &AppState) {
    let (cache, retention) = (state.cache(), state.settings().retention);
    if retention != Retention::default() {
        let _ =
            tauri::async_runtime::spawn_blocking(move || cache.prune(retention, Timestamp::now()))
                .await;
    }
}

/// Applies the retention rules at start-up, unless a generation has begun.
pub async fn prune_at_start(app: AppHandle) {
    let state = app.state::<AppState>();
    if let Ok(_running) = Running::start(&state.running) {
        prune(&state).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("alg-settings-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn settings_round_trip_and_a_bad_file_gives_the_defaults() {
        let dir = temp("file");
        let path = dir.join("config").join("settings.json");
        assert_eq!(Settings::load(&path), Settings::default());
        let s = Settings {
            cache_dir: Some(dir.join("c")),
            retention: Retention {
                max_bytes: Some(500_000_000),
                max_age_days: None,
            },
        };
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);
        std::fs::write(&path, r#"{"retention":{"max_age_days":30},"later":1}"#).unwrap();
        assert_eq!(Settings::load(&path).retention.max_age_days, Some(30));
        std::fs::write(&path, "{oops").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_folder_in_use_gets_a_subfolder() {
        let dir = temp("pick");
        assert_eq!(cache_root_in(&dir), dir);
        std::fs::write(dir.join("letter.txt"), "x").unwrap();
        assert_eq!(cache_root_in(&dir), dir.join("alg"));
        std::fs::write(dir.join("cache.json"), r#"{"layout":1}"#).unwrap();
        assert_eq!(cache_root_in(&dir), dir);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
