//! The commands the UI calls, and the aircraft DB loader.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use alg_core::aircraft::{
    self, AircraftDb, DbOptions, DbStatus, Resolution, ResolvedBy, ensure_aircraft_db,
};
use alg_core::fetch::fetch_days;
use alg_core::job::{self, JobEvent, WindowCheck, WindowInput, WindowResult};
use alg_core::retrieval::{RetrievalConfig, Retriever, SourceChoice};
use alg_core::window::Window;
use alg_core::{export, report};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use crate::state::AppState;

pub type CmdResult<T> = Result<T, String>;

/// Writes a file the user chose in a Save dialog, directly: no hidden
/// temporary file and rename beside it (as the cache's `write_atomic` does).
/// Windows' Controlled Folder Access reports each write an app makes in a
/// protected folder (Documents, Desktop, …), so one write means one warning
/// per save, not several. The contents are complete in memory first; an
/// interrupted write can leave a partial file, which a new save replaces.
pub fn write_saved(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, bytes)
}

/// Why a save failed, in plain words. Controlled Folder Access refuses a
/// write as "access denied", or as "not found" though the folder is there.
fn save_error(path: &std::path::Path, e: &std::io::Error) -> String {
    use std::io::ErrorKind as K;
    let folder = path.parent().unwrap_or(path);
    match e.kind() {
        K::PermissionDenied | K::NotFound if folder.is_dir() => {
            let hint = if cfg!(windows) {
                " Windows' ransomware protection may be blocking ALG: allow it under Windows \
                 Security → Virus & threat protection → Ransomware protection → Allow an app \
                 through Controlled folder access. Or the file is open in another program."
            } else {
                ""
            };
            format!(
                "{} could not be written. Save to another folder, or allow ALG to write there.{hint}",
                path.display()
            )
        }
        K::StorageFull | K::QuotaExceeded => {
            format!("the drive is full, so {} was not saved", path.display())
        }
        _ => format!("{}: {e}", path.display()),
    }
}

/// [`write_saved`], with a failure in plain words.
pub fn save_file(path: &std::path::Path, bytes: &[u8]) -> CmdResult<()> {
    write_saved(path, bytes).map_err(|e| save_error(path, &e))
}

pub fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Version of the Rust core library.
#[tauri::command]
pub fn core_version() -> &'static str {
    alg_core::VERSION
}

#[derive(Debug, Clone, Serialize)]
pub struct AppInfo {
    pub version: &'static str,
    pub cache_dir: String,
    /// The system web view the window runs in (WebView2 on Windows).
    pub webview: Option<String>,
    /// The form's default zone (UTC if the system's has no IANA name).
    pub system_zone: String,
}

#[tauri::command]
pub fn app_info(state: State<'_, AppState>) -> AppInfo {
    AppInfo {
        version: alg_core::VERSION,
        webview: tauri::webview_version().ok(),
        cache_dir: state.cache().root().display().to_string(),
        system_zone: job::system_zone().unwrap_or_else(|| "UTC".into()),
    }
}

#[tauri::command]
pub fn list_zones() -> Vec<String> {
    job::zones()
}

// ---------------------------------------------------------------------------
// Aircraft DB

/// The aircraft DB's state, for the footer; also sent as the `aircraft-db` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DbInfo {
    /// `loading`, `ready`, `stale` (an older copy is used) or `unavailable`.
    pub state: &'static str,
    pub text: String,
    pub records: usize,
    /// The technical reason when it is not `ready`.
    pub detail: Option<String>,
}

impl DbInfo {
    pub fn loading() -> Self {
        Self {
            state: "loading",
            text: "Loading the aircraft database…".into(),
            records: 0,
            detail: None,
        }
    }
}

/// Tries again to download or refresh the aircraft DB.
#[tauri::command]
pub async fn retry_aircraft_db(app: AppHandle) {
    set_db_info(&app, DbInfo::loading());
    load_aircraft_db(app).await;
}

fn set_db_info(app: &AppHandle, info: DbInfo) {
    if let Ok(mut slot) = app.state::<AppState>().db.write() {
        slot.info = info.clone();
    }
    let _ = app.emit("aircraft-db", info);
}

/// What the About box can open. Fixed here, so that the web view cannot have
/// the system open anything else.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AboutLink {
    Homepage,
    AdsbLol,
    Odbl,
    OpenStreetMap,
    Notices,
}

#[tauri::command]
pub fn open_about_link(app: AppHandle, link: AboutLink) -> CmdResult<()> {
    let url = match link {
        AboutLink::Homepage => "https://github.com/dancingSombrero/alg",
        AboutLink::AdsbLol => "https://adsb.lol",
        AboutLink::Odbl => "https://opendatacommons.org/licenses/odbl/1-0/",
        AboutLink::OpenStreetMap => "https://www.openstreetmap.org/copyright",
        AboutLink::Notices => {
            let dir = app.path().resource_dir().map_err(err)?;
            let path = dir.join("THIRD-PARTY-NOTICES.txt");
            if !path.is_file() {
                return Err("the notices come with the installed app".into());
            }
            return app
                .opener()
                .open_path(path.display().to_string(), None::<&str>)
                .map_err(err);
        }
    };
    app.opener().open_url(url, None::<&str>).map_err(err)
}

/// Opens the folder with the app's log file.
#[tauri::command]
pub fn open_log_folder(app: AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    state.log.line("log folder opened");
    app.opener()
        .open_path(state.log.dir().display().to_string(), None::<&str>)
        .map_err(err)
}

#[tauri::command]
pub fn aircraft_db_status(state: State<'_, AppState>) -> DbInfo {
    state
        .db
        .read()
        .map(|s| s.info.clone())
        .unwrap_or_else(|_| DbInfo::loading())
}

/// Downloads or revalidates the aircraft DB, loads it, and tells the UI.
pub async fn load_aircraft_db(app: AppHandle) {
    let state = app.state::<AppState>();
    let cache = state.cache();
    let status = match alg_core::http::client() {
        Ok(client) => ensure_aircraft_db(&cache, &client, &DbOptions::default())
            .await
            .map(|(s, _)| s)
            .map_err(err),
        Err(e) => Err(err(e)),
    };
    let loaded =
        tauri::async_runtime::spawn_blocking(move || AircraftDb::load(&cache.aircraft_db()))
            .await
            .map_err(err)
            .and_then(|r| r.map_err(err));
    let (db, info) = match (status, loaded) {
        (Ok(s), Ok(db)) => {
            let records = db.len();
            let (state, text, detail) = match s {
                DbStatus::Stale(why) => (
                    "stale",
                    "Aircraft database: it could not be updated, so an older copy is used".into(),
                    Some(why),
                ),
                _ => (
                    "ready",
                    format!("Aircraft database: {records} aircraft"),
                    None,
                ),
            };
            (
                Some(Arc::new(db)),
                DbInfo {
                    state,
                    text,
                    records,
                    detail,
                },
            )
        }
        (Err(e), _) | (_, Err(e)) => (
            None,
            DbInfo {
                state: "unavailable",
                text:
                    "Aircraft database: it could not be downloaded, so only US N-numbers and hex \
                       addresses work"
                        .into(),
                records: 0,
                detail: Some(e),
            },
        ),
    };
    state.log.line(&match &info.detail {
        Some(d) => format!("aircraft DB {}: {d}", info.state),
        None => format!("aircraft DB {}", info.state),
    });
    if let Ok(mut slot) = state.db.write() {
        slot.db = db;
    }
    set_db_info(&app, info);
}

// ---------------------------------------------------------------------------
// Aircraft

/// The aircraft field's resolution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AircraftInfo {
    pub ok: bool,
    pub hex: Option<String>,
    pub registration: Option<String>,
    pub type_code: Option<String>,
    pub description: Option<String>,
    pub owner: Option<String>,
    /// `a4417d · B738 · BOEING 737-800`, shown next to the field.
    pub summary: String,
    /// Why it did not resolve.
    pub error: Option<String>,
    /// How it resolved: `hex_input`, `n_number` or `database`.
    pub by: Option<ResolvedBy>,
}

impl AircraftInfo {
    pub fn from_result(r: Result<Resolution, aircraft::ResolveError>) -> Self {
        match r {
            Ok(r) => {
                let rec = r.record.as_ref();
                let registration = r
                    .registration_input
                    .clone()
                    .or_else(|| rec.and_then(|x| x.registration.clone()));
                let type_code = rec.and_then(|x| x.type_code.clone());
                let description = rec.and_then(|x| x.description.clone());
                let summary = std::iter::once(r.hex.to_string())
                    .chain(type_code.clone())
                    .chain(description.clone())
                    .collect::<Vec<_>>()
                    .join(" · ");
                Self {
                    ok: true,
                    hex: Some(r.hex.to_string()),
                    registration,
                    type_code,
                    description,
                    owner: rec.and_then(|x| x.owner.clone()),
                    summary,
                    error: None,
                    by: Some(r.by),
                }
            }
            Err(e) => Self {
                ok: false,
                hex: None,
                registration: None,
                type_code: None,
                description: None,
                owner: None,
                summary: String::new(),
                error: Some(e.to_string()),
                by: None,
            },
        }
    }
}

fn resolve(state: &AppState, input: &str) -> Result<Resolution, aircraft::ResolveError> {
    let db = state.db();
    aircraft::resolve(input, db.as_deref())
}

#[tauri::command]
pub fn resolve_aircraft(state: State<'_, AppState>, input: String) -> AircraftInfo {
    AircraftInfo::from_result(resolve(&state, &input))
}

// ---------------------------------------------------------------------------
// Windows and generation

#[tauri::command]
pub fn check_window(input: WindowInput) -> WindowCheck {
    job::check_window(&input, Timestamp::now())
}

/// One row of the form.
#[derive(Debug, Clone, Deserialize)]
pub struct Row {
    pub id: u64,
    pub window: WindowInput,
}

/// Holds the running flag; clears it when the work ends, however it ends.
pub struct Running<'a>(&'a std::sync::atomic::AtomicBool);

impl<'a> Running<'a> {
    /// Takes the flag, or says that something else has it.
    pub fn start(flag: &'a std::sync::atomic::AtomicBool) -> CmdResult<Self> {
        if flag.swap(true, Ordering::SeqCst) {
            return Err("a generation or a cache change is running; try again when it ends".into());
        }
        Ok(Self(flag))
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Generates the rows that need it (new, edited, red or error) and returns
/// every row's result, in row order. Progress and results stream over
/// `on_event` as they happen.
#[tauri::command]
pub async fn generate(
    state: State<'_, AppState>,
    aircraft: String,
    rows: Vec<Row>,
    on_event: Channel<JobEvent>,
) -> CmdResult<Vec<WindowResult>> {
    let _running = Running::start(&state.running)?;
    let resolution = resolve(&state, &aircraft).map_err(err)?;
    let now = Timestamp::now();
    let mut windows: Vec<(u64, Window)> = Vec::new();
    for r in &rows {
        let w = r
            .window
            .window(now)
            .map_err(|e| format!("row {}: {e}", r.id))?;
        windows.push((r.id, w));
    }

    let to_run: Vec<(u64, Window)> = {
        let mut s = state.session.lock().await;
        s.set_aircraft(resolution.clone());
        windows
            .iter()
            .filter(|(id, w)| s.needs_run(*id, w))
            .cloned()
            .collect()
    };

    if !to_run.is_empty() {
        let retriever = Retriever::new(state.cache(), RetrievalConfig::default()).map_err(err)?;
        let hex = resolution.hex;
        let channel = on_event.clone();
        let sink = move |e: JobEvent| {
            let _ = channel.send(e);
        };
        let retriever = &retriever;
        let log = &state.log;
        log.line(&format!("generating {} windows for {hex}", to_run.len()));
        let outcomes = job::run(
            &resolution,
            &to_run,
            |days, progress| async move {
                let days = fetch_days(retriever, hex, &days, SourceChoice::Best, &progress).await;
                for d in days.iter().filter_map(|d| d.detail.as_ref()) {
                    log.line(&format!("retrieval failed: {d}"));
                }
                days
            },
            sink,
        )
        .await
        .map_err(|e| {
            log.line(&format!("generation failed: {e}"));
            e.explain()
        })?;
        let mut s = state.session.lock().await;
        for (id, o) in outcomes {
            log.line(&format!(
                "row {id} ({} to {}): {:?}: {}",
                o.window.start, o.window.end, o.assessment.status, o.assessment.summary
            ));
            s.store(id, o);
        }
        drop(s);
        // The outcomes hold their traces, so even their own days may go.
        crate::settings::prune(&state).await;
    }

    let s = state.session.lock().await;
    Ok(windows
        .iter()
        .filter_map(|(id, _)| s.outcome(*id).map(|o| WindowResult::new(*id, o)))
        .collect())
}

/// The row was edited or deleted: drop its outcome.
#[tauri::command]
pub async fn forget_row(state: State<'_, AppState>, id: u64) -> CmdResult<()> {
    state.session.lock().await.forget(id);
    Ok(())
}

// ---------------------------------------------------------------------------
// Saving

/// Truncated to the second, as `alg fetch` does (zip times are 2-second steps).
fn generated_at() -> CmdResult<Timestamp> {
    Timestamp::from_second(Timestamp::now().as_second()).map_err(err)
}

/// Asks where to save `name`; `None` if the user cancelled.
async fn ask_path(
    app: &AppHandle,
    name: &str,
    filter: (&str, &[&str]),
) -> Option<std::path::PathBuf> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_file_name(name)
        .add_filter(filter.0, filter.1)
        .save_file(move |p| {
            let _ = tx.send(p);
        });
    rx.await.ok().flatten().and_then(|p| p.into_path().ok())
}

/// Windows read from a CSV file the user picks (`alg_core::import`).
#[derive(Debug, Clone, Serialize)]
pub struct ImportOut {
    /// The file's name, for the notice.
    pub file: String,
    pub windows: Vec<WindowInput>,
    /// `line N: why`, for each line that could not be read.
    pub errors: Vec<String>,
}

/// Asks for a CSV file and reads its windows; `None` if cancelled.
#[tauri::command]
pub async fn import_windows(app: AppHandle) -> CmdResult<Option<ImportOut>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter("CSV", &["csv", "txt"])
        .pick_file(move |p| {
            let _ = tx.send(p);
        });
    let Some(path) = rx.await.ok().flatten().and_then(|p| p.into_path().ok()) else {
        return Ok(None);
    };
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Some(import_out(&path, &text)))
}

fn import_out(path: &std::path::Path, text: &str) -> ImportOut {
    let r = alg_core::import::windows_csv(text);
    ImportOut {
        file: path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        ),
        windows: r.windows.into_iter().map(|w| w.input).collect(),
        errors: r
            .errors
            .iter()
            .map(|e| format!("line {}: {}", e.line, e.text))
            .collect(),
    }
}

/// Saves the archive of one row, or with `combined` the combined archive of
/// `ids` (in that order). Returns the path, or `None` if cancelled.
#[tauri::command]
pub async fn save_archive(
    app: AppHandle,
    state: State<'_, AppState>,
    ids: Vec<u64>,
    combined: bool,
) -> CmdResult<Option<String>> {
    let t = generated_at()?;
    let (name, bytes) = {
        let s = state.session.lock().await;
        let exports = s.exports(&ids, t);
        let label = s.aircraft().map(job::file_label).unwrap_or_default();
        match (combined, exports.first()) {
            (_, None) => return Err("no generated data for these rows".into()),
            (false, Some(e)) => (
                format!(
                    "{}.zip",
                    job::file_stem(&label, e.window.start, e.window.end)
                ),
                export::single_zip(e).map_err(err)?,
            ),
            (true, Some(_)) => {
                let ws: Vec<&Window> = exports.iter().map(|e| e.window).collect();
                (
                    format!("{}.zip", job::combined_stem(&label, &ws)),
                    export::combined_zip(&exports, t).map_err(err)?,
                )
            }
        }
    };
    let Some(path) = ask_path(&app, &name, ("Zip archive", &["zip"])).await else {
        return Ok(None);
    };
    save_file(&path, &bytes)?;
    Ok(Some(path.display().to_string()))
}

// ---------------------------------------------------------------------------
// Reports

/// A report model and the name to save it under (without extension).
#[derive(Debug, Clone, Serialize)]
pub struct ReportOut {
    pub model: serde_json::Value,
    pub stem: String,
}

/// The report model of one row, or the combined report of `ids` in that
/// order (a combined report even for one row, with its summary page).
async fn build_report(state: &AppState, ids: &[u64], combined: bool) -> CmdResult<ReportOut> {
    let t = generated_at()?;
    let s = state.session.lock().await;
    let exports = s.exports(ids, t);
    if exports.is_empty() {
        return Err("no generated data for these rows".into());
    }
    let label = s.aircraft().map(job::file_label).unwrap_or_default();
    let ws: Vec<&Window> = exports.iter().map(|e| e.window).collect();
    let (kind, stem) = if combined {
        (report::Kind::Combined, job::combined_stem(&label, &ws))
    } else {
        (
            report::Kind::Single,
            job::file_stem(&label, ws[0].start, ws[0].end),
        )
    };
    let exports = if combined {
        exports
    } else {
        exports.into_iter().take(1).collect()
    };
    let model = report::report_as(&exports, t, Some(kind)).map_err(err)?;
    Ok(ReportOut {
        model: serde_json::to_value(&model).map_err(err)?,
        stem,
    })
}

#[tauri::command]
pub async fn report_model(
    state: State<'_, AppState>,
    ids: Vec<u64>,
    combined: bool,
) -> CmdResult<ReportOut> {
    build_report(&state, &ids, combined).await
}

/// A saved report: where, and anything the user should know about it.
#[derive(Debug, Clone, Serialize)]
pub struct Saved {
    pub path: String,
    pub warning: Option<String>,
}

/// Opens a saved report in the system's default viewer for its type.
fn open_saved(app: &AppHandle, path: &std::path::Path, warning: Option<String>) -> Saved {
    let opened = app
        .opener()
        .open_path(path.display().to_string(), None::<&str>);
    let warning = match (warning, opened) {
        (w, Ok(())) => w,
        (Some(w), Err(e)) => Some(format!("{w}; could not open it: {e}")),
        (None, Err(e)) => Some(format!("could not open it: {e}")),
    };
    Saved {
        path: path.display().to_string(),
        warning,
    }
}

/// Saves a standalone report page the UI built (template + model) and opens
/// it in the default browser. Its map tiles are embedded first (rendered once
/// with headless Edge or Chrome, `pdf.rs`): OpenStreetMap refuses tiles to a
/// page opened from disk, which sends no Referer.
#[tauri::command]
pub async fn save_html(app: AppHandle, stem: String, contents: String) -> CmdResult<Option<Saved>> {
    let Some(path) = ask_path(&app, &format!("{stem}.html"), ("HTML page", &["html"])).await else {
        return Ok(None);
    };
    let (page, warning) = in_scratch(move |work| {
        let html = work.join("report.html");
        std::fs::write(&html, &contents).map_err(err)?;
        Ok(
            match crate::pdf::capture_tiles(&html, work, &user_agent()) {
                Ok((tiles, printed)) => (
                    inject_tiles(&contents, &tiles)?,
                    printed.tiles_incomplete.then(|| INCOMPLETE.to_string()),
                ),
                Err(e) => (
                    contents,
                    Some(format!(
                        "the map could not be embedded, so it needs a connection ({e})"
                    )),
                ),
            },
        )
    })
    .await?;
    save_file(&path, page.as_bytes())?;
    Ok(Some(open_saved(&app, &path, warning)))
}

const INCOMPLETE: &str = "some map tiles did not load, so the maps have gaps";

/// The User-Agent the headless browser sends: OSM's tile policy asks for one
/// that identifies the application.
fn user_agent() -> String {
    format!(
        "alg/{} report renderer (+https://github.com/dancingSombrero/alg)",
        env!("CARGO_PKG_VERSION")
    )
}

/// Runs `f` on a blocking thread with a fresh scratch folder, removed after.
async fn in_scratch<T: Send + 'static>(
    f: impl FnOnce(&std::path::Path) -> CmdResult<T> + Send + 'static,
) -> CmdResult<T> {
    let work = std::env::temp_dir().join(format!(
        "alg-report-{}-{}",
        std::process::id(),
        jiff::Timestamp::now().as_nanosecond()
    ));
    tauri::async_runtime::spawn_blocking(move || {
        let r = std::fs::create_dir_all(&work)
            .map_err(err)
            .and_then(|()| f(&work));
        // The browser may hold its profile for a moment after it exits.
        for _ in 0..10 {
            if std::fs::remove_dir_all(&work).is_ok() || !work.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        r
    })
    .await
    .map_err(err)?
}

/// Puts the tiles into the page as its `alg-tiles` block, before the model
/// (the same as `injectTiles` in `report/standalone.ts`).
fn inject_tiles(page: &str, tiles: &crate::pdf::TileSet) -> CmdResult<String> {
    const MODEL: &str = r#"<script type="application/json" id="alg-report""#;
    let at = page.find(MODEL).ok_or("the page has no report model")?;
    // Base64 and tile keys: nothing that could close the script element.
    let json = serde_json::to_string(tiles).map_err(err)?;
    Ok(format!(
        r#"{}<script type="application/json" id="alg-tiles">{json}</script>{}"#,
        &page[..at],
        &page[at..]
    ))
}

/// Prints a standalone report page the UI built to a PDF with headless Edge
/// or Chrome (`pdf.rs`), then opens it in the default PDF viewer.
#[tauri::command]
pub async fn save_pdf(app: AppHandle, stem: String, contents: String) -> CmdResult<Option<Saved>> {
    let Some(path) = ask_path(&app, &format!("{stem}.pdf"), ("PDF document", &["pdf"])).await
    else {
        return Ok(None);
    };
    let pdf = path.clone();
    let printed = in_scratch(move |work| {
        let html = work.join("report.html");
        std::fs::write(&html, contents).map_err(err)?;
        crate::pdf::print(&html, &pdf, work, &user_agent())
    })
    .await?;
    let warning = printed.tiles_incomplete.then(|| INCOMPLETE.to_string());
    Ok(Some(open_saved(&app, &path, warning)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_windows_with_line_errors() {
        let out = import_out(
            std::path::Path::new("C:/x/timeframes.csv"),
            "Start Date,Start Time,Start TZ,End Date,End Time,End TZ\n\
             1/15/2026,08:00:00,EST,1/15/2026,12:00:00,EST\n\
             7/15/2026,08:00:00,EST,7/15/2026,12:00:00,EST\n",
        );
        assert_eq!(out.file, "timeframes.csv");
        assert_eq!(out.windows.len(), 1);
        assert_eq!(out.windows[0].start, "2026-01-15T08:00");
        assert_eq!(out.errors.len(), 1);
        assert!(out.errors[0].starts_with("line 3: start: EST is not in effect"));
    }

    #[test]
    fn saves_write_only_the_target() {
        let dir = std::env::temp_dir().join(format!("alg-save-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("report.pdf");
        write_saved(&path, b"one").unwrap();
        write_saved(&path, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["report.pdf"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_refused_save_says_what_to_do() {
        let dir = std::env::temp_dir();
        let e = save_error(
            &dir.join("r.pdf"),
            &std::io::ErrorKind::PermissionDenied.into(),
        );
        assert!(
            e.contains("r.pdf could not be written. Save to another folder"),
            "{e}"
        );
        assert_eq!(cfg!(windows), e.contains("ransomware protection"));
        let gone = dir.join("no-such-folder").join("r.pdf");
        let e = save_error(&gone, &std::io::ErrorKind::NotFound.into());
        assert!(!e.contains("ransomware"), "{e}");
    }

    #[test]
    fn core_version_matches_core() {
        assert_eq!(core_version(), alg_core::VERSION);
    }

    #[test]
    fn an_n_number_resolves_without_the_db() {
        let a = AircraftInfo::from_result(aircraft::resolve("N3731T", None));
        assert!(a.ok);
        assert_eq!(a.hex.as_deref(), Some("a4417d"));
        assert_eq!(a.summary, "a4417d");
        assert_eq!(a.registration.as_deref(), Some("N3731T"));

        let b = AircraftInfo::from_result(aircraft::resolve("G-TUKT", None));
        assert!(!b.ok);
        assert!(
            b.error
                .unwrap()
                .contains("aircraft database is not available")
        );
    }

    #[test]
    fn injects_tiles_before_the_model() {
        let page = r#"<body><script type="application/json" id="alg-report" data-tiles="osm">{}</script></body>"#;
        let mut tiles = crate::pdf::TileSet::new();
        tiles.insert("10/277/429".into(), "iVBORw0K".into());
        let out = inject_tiles(page, &tiles).unwrap();
        assert_eq!(
            out,
            r#"<body><script type="application/json" id="alg-tiles">{"10/277/429":"iVBORw0K"}</script><script type="application/json" id="alg-report" data-tiles="osm">{}</script></body>"#
        );
        assert!(inject_tiles("<body></body>", &tiles).is_err());
    }
}
