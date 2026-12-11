//! The commands the UI calls, and the aircraft DB loader.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use alg_core::aircraft::{
    self, AircraftDb, DbOptions, DbStatus, Resolution, ResolvedBy, ensure_aircraft_db,
};
use alg_core::cache::write_atomic;
use alg_core::fetch::fetch_days;
use alg_core::job::{self, JobEvent, WindowCheck, WindowInput, WindowResult};
use alg_core::retrieval::{RetrievalConfig, Retriever, SourceChoice};
use alg_core::window::Window;
use alg_core::{export, report};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_dialog::DialogExt;

use crate::state::{AppState, PdfJob};

type CmdResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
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
    /// The form's default zone (UTC if the system's has no IANA name).
    pub system_zone: String,
}

#[tauri::command]
pub fn app_info(state: State<'_, AppState>) -> AppInfo {
    AppInfo {
        version: alg_core::VERSION,
        cache_dir: state.cache.root().display().to_string(),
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
}

impl DbInfo {
    pub fn loading() -> Self {
        Self {
            state: "loading",
            text: "Loading the aircraft database…".into(),
            records: 0,
        }
    }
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
    let cache = state.cache.clone();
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
            let (state, text) = match s {
                DbStatus::Stale(why) => (
                    "stale",
                    format!("Aircraft database: an older copy is used ({why})"),
                ),
                _ => ("ready", format!("Aircraft database: {records} aircraft")),
            };
            (
                Some(Arc::new(db)),
                DbInfo {
                    state,
                    text,
                    records,
                },
            )
        }
        (Err(e), _) | (_, Err(e)) => (
            None,
            DbInfo {
                state: "unavailable",
                text: format!(
                    "Aircraft database unavailable ({e}); only US N-numbers and hex addresses resolve"
                ),
                records: 0,
            },
        ),
    };
    if let Ok(mut slot) = state.db.write() {
        slot.db = db;
        slot.info = info.clone();
    }
    let _ = app.emit("aircraft-db", info);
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

/// Clears the running flag when a generation ends, however it ends.
struct Running<'a>(&'a std::sync::atomic::AtomicBool);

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
    if state.running.swap(true, Ordering::SeqCst) {
        return Err("a generation is already running".into());
    }
    let _running = Running(&state.running);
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
        let retriever =
            Retriever::new(state.cache.clone(), RetrievalConfig::default()).map_err(err)?;
        let hex = resolution.hex;
        let channel = on_event.clone();
        let sink = move |e: JobEvent| {
            let _ = channel.send(e);
        };
        let retriever = &retriever;
        let outcomes = job::run(
            &resolution,
            &to_run,
            |days, progress| async move {
                fetch_days(retriever, hex, &days, SourceChoice::Best, &progress).await
            },
            sink,
        )
        .await
        .map_err(err)?;
        let mut s = state.session.lock().await;
        for (id, o) in outcomes {
            s.store(id, o);
        }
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
    write_atomic(&path, &bytes).map_err(err)?;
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

/// Saves a standalone report page the UI built (template + model).
#[tauri::command]
pub async fn save_html(
    app: AppHandle,
    stem: String,
    contents: String,
) -> CmdResult<Option<String>> {
    let Some(path) = ask_path(&app, &format!("{stem}.html"), ("HTML page", &["html"])).await else {
        return Ok(None);
    };
    write_atomic(&path, contents.as_bytes()).map_err(err)?;
    Ok(Some(path.display().to_string()))
}

/// How long a report window may take to load its tiles and print.
const PDF_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// Prints the report of `ids` to PDF: asks where (Windows), opens a report
/// window off-screen, waits for it to render, prints it with WebView2 and
/// closes it. Elsewhere it shows the window with the system print dialog and
/// returns `None`.
#[tauri::command]
pub async fn save_pdf(
    app: AppHandle,
    state: State<'_, AppState>,
    ids: Vec<u64>,
    combined: bool,
) -> CmdResult<Option<String>> {
    let out = build_report(&state, &ids, combined).await?;
    let path = if cfg!(windows) {
        match ask_path(
            &app,
            &format!("{}.pdf", out.stem),
            ("PDF document", &["pdf"]),
        )
        .await
        {
            Some(p) => Some(p),
            None => return Ok(None),
        }
    } else {
        None
    };
    let job = state.next_job.fetch_add(1, Ordering::SeqCst);
    let (tx, rx) = tokio::sync::oneshot::channel();
    state.pdf_jobs.lock().map_err(err)?.insert(
        job,
        PdfJob {
            model: out.model,
            path: path.clone(),
            done: tx,
        },
    );
    let label = format!("report-{job}");
    let url = WebviewUrl::App(format!("report.html?job={job}").into());
    let builder = WebviewWindowBuilder::new(&app, &label, url)
        .title("ALG report")
        .inner_size(816.0, 1056.0);
    // Printing needs a rendering webview: off-screen rather than hidden, so
    // timers and tile loading are not throttled.
    let builder = if path.is_some() {
        builder
            .position(-20000.0, -20000.0)
            .skip_taskbar(true)
            .focused(false)
            .decorations(false)
    } else {
        builder
    };
    let window = builder.build().map_err(err)?;
    let result = match tokio::time::timeout(PDF_TIMEOUT, rx).await {
        Ok(Ok(r)) => r,
        Ok(Err(_)) => Err("the report window closed before printing".into()),
        Err(_) => {
            state.pdf_jobs.lock().map_err(err)?.remove(&job);
            Err("the report took too long to render".into())
        }
    };
    if path.is_some() {
        let _ = window.close();
    }
    result
}

/// The report window asks for its model.
#[tauri::command]
pub fn report_job(state: State<'_, AppState>, job: u64) -> CmdResult<serde_json::Value> {
    state
        .pdf_jobs
        .lock()
        .map_err(err)?
        .get(&job)
        .map(|j| j.model.clone())
        .ok_or_else(|| format!("no report job {job}"))
}

/// The report window has rendered (or failed to): print it.
#[tauri::command]
pub fn report_rendered(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    job: u64,
    error: Option<String>,
) -> CmdResult<()> {
    let Some(j) = state.pdf_jobs.lock().map_err(err)?.remove(&job) else {
        return Err(format!("no report job {job}"));
    };
    if let Some(e) = error {
        let _ = j.done.send(Err(format!("the report did not render: {e}")));
        return Ok(());
    }
    match j.path {
        Some(path) => {
            #[cfg(windows)]
            {
                let shown = path.display().to_string();
                let done = j.done;
                let sent = window.with_webview(move |wv| {
                    crate::pdf::print_to_pdf(wv, path, move |r| {
                        let _ = done.send(r.map(|()| Some(shown)));
                    });
                });
                sent.map_err(err)?;
            }
            #[cfg(not(windows))]
            {
                let _ = path;
                let _ = j.done.send(Err("printing to a file needs Windows".into()));
            }
        }
        None => {
            window.show().map_err(err)?;
            window.print().map_err(err)?;
            let _ = j.done.send(Ok(None));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
