//! One generation run for the GUI (P4): fetch the UTC days of several windows
//! once, assemble each window, and report progress **per window** (the core's
//! [`Progress`] is per day; windows share days). Also the window check the form
//! shows as the user types, the zone list, file names, and the session that keeps
//! outcomes between runs. See DESIGN.md, "Data Input" and "Progress".

use std::collections::BTreeMap;
use std::future::Future;

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use crate::Result;
use crate::aircraft::Resolution;
use crate::analysis::Status;
use crate::export::WindowExport;
use crate::fetch::{DayFetch, WindowOutcome, assemble};
use crate::progress::{Progress, Reporter, Stage};
use crate::report::WarningInfo;
use crate::window::{self, Bound, Fold, Which, Window, WindowError};

#[cfg(test)]
mod tests;

// ---------------------------------------------------------------------------
// Window check

/// A window as the form holds it: local date-times (`YYYY-MM-DD HH:MM`, a `T`
/// works too, as `datetime-local` gives) and a zone per bound.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowInput {
    pub start: String,
    pub start_zone: String,
    #[serde(default)]
    pub start_fold: Option<Fold>,
    pub end: String,
    /// Empty means the start zone.
    #[serde(default)]
    pub end_zone: String,
    #[serde(default)]
    pub end_fold: Option<Fold>,
}

impl WindowInput {
    /// Parses and validates the window as of `now`.
    pub fn window(&self, now: Timestamp) -> std::result::Result<Window, WindowError> {
        let mut start = Bound::parse(Which::Start, &self.start, &self.start_zone)?;
        start.fold = self.start_fold;
        let end_zone = if self.end_zone.trim().is_empty() {
            &self.start_zone
        } else {
            &self.end_zone
        };
        let mut end = Bound::parse(Which::End, &self.end, end_zone)?;
        end.fold = self.end_fold;
        Window::new(start, end, now)
    }
}

/// One instance of a local time that occurs twice (DST overlap).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FoldChoice {
    pub fold: Fold,
    pub utc: Timestamp,
    /// `-04:00`
    pub offset: String,
    /// `EDT`
    pub abbreviation: String,
}

/// Why a window is not valid, for the form.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CheckError {
    /// `WindowError`'s tag, e.g. `ambiguous`, `non_existent`, `too_long`.
    pub kind: String,
    /// The bound the error is about, when it is about one.
    pub which: Option<Which>,
    pub text: String,
    /// For `ambiguous`: the two instants to choose from.
    pub choices: Vec<FoldChoice>,
}

/// The form's view of a window: valid with its UTC bounds, or why not.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WindowCheck {
    pub valid: bool,
    pub start_utc: Option<Timestamp>,
    pub end_utc: Option<Timestamp>,
    /// `2026-12-08 11:00 EST`
    pub start_label: Option<String>,
    pub end_label: Option<String>,
    pub hours: Option<f64>,
    pub days: Vec<Date>,
    pub warnings: Vec<WarningInfo>,
    pub error: Option<CheckError>,
}

fn fold_choice(zone: &str, fold: Fold, utc: Timestamp) -> FoldChoice {
    let tz = TimeZone::get(zone).unwrap_or(TimeZone::UTC);
    let info = tz.to_offset_info(utc);
    FoldChoice {
        fold,
        utc,
        offset: info.offset().to_string(),
        abbreviation: info.abbreviation().to_owned(),
    }
}

fn label(t: Timestamp, zone: &str) -> String {
    let tz = TimeZone::get(zone).unwrap_or(TimeZone::UTC);
    t.to_zoned_datetime(tz)
        .strftime("%Y-%m-%d %H:%M %Z")
        .to_string()
}

/// Checks a window as of `now`.
pub fn check_window(input: &WindowInput, now: Timestamp) -> WindowCheck {
    match input.window(now) {
        Ok(w) => WindowCheck {
            valid: true,
            start_utc: Some(w.start),
            end_utc: Some(w.end),
            start_label: Some(label(w.start, &w.start_bound.zone)),
            end_label: Some(label(w.end, &w.end_bound.zone)),
            hours: Some(w.end.duration_since(w.start).as_secs_f64() / 3600.0),
            days: w.utc_days(),
            warnings: w
                .warnings
                .iter()
                .map(|x| WarningInfo {
                    kind: tag(x, "warning"),
                    text: x.to_string(),
                })
                .collect(),
            error: None,
        },
        Err(e) => {
            let (which, choices) = match &e {
                WindowError::Ambiguous {
                    which,
                    zone,
                    earlier,
                    later,
                    ..
                } => (
                    Some(*which),
                    vec![
                        fold_choice(zone, Fold::Earlier, *earlier),
                        fold_choice(zone, Fold::Later, *later),
                    ],
                ),
                WindowError::UnknownZone { which, .. }
                | WindowError::NonExistent { which, .. }
                | WindowError::BadLocalTime { which, .. } => (Some(*which), Vec::new()),
                _ => (None, Vec::new()),
            };
            WindowCheck {
                valid: false,
                start_utc: None,
                end_utc: None,
                start_label: None,
                end_label: None,
                hours: None,
                days: Vec::new(),
                warnings: Vec::new(),
                error: Some(CheckError {
                    kind: tag(&e, "error"),
                    which,
                    text: e.to_string(),
                    choices,
                }),
            }
        }
    }
}

/// The serde tag of an internally tagged enum value.
fn tag<T: Serialize>(v: &T, key: &str) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v[key].as_str().map(str::to_owned))
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Zones

/// Every IANA zone name in the bundled database, sorted.
pub fn zones() -> Vec<String> {
    let mut v: Vec<String> = jiff::tz::db()
        .available()
        .map(|n| n.as_str().to_owned())
        .collect();
    v.sort();
    v
}

/// The system's IANA zone, if it has a name (else the form starts on UTC).
pub fn system_zone() -> Option<String> {
    TimeZone::system().iana_name().map(str::to_owned)
}

// ---------------------------------------------------------------------------
// File names (shared with `alg fetch`)

/// The label file names start with: the registration if known, else the hex,
/// upper-case, with anything but letters, digits and `-` replaced by `_`.
pub fn file_label(r: &Resolution) -> String {
    let raw = r
        .registration_input
        .clone()
        .or_else(|| r.record.as_ref().and_then(|rec| rec.registration.clone()))
        .unwrap_or_else(|| r.hex.to_string());
    raw.trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect()
}

/// `YYYYMMDDTHHMMZ`
pub fn compact(t: Timestamp) -> String {
    t.strftime("%Y%m%dT%H%MZ").to_string()
}

/// `<label>_<start UTC>_<end UTC>`, without extension.
pub fn file_stem(label: &str, start: Timestamp, end: Timestamp) -> String {
    format!("{label}_{}_{}", compact(start), compact(end))
}

/// `<label>_<earliest start>_<latest end>_combined`, without extension.
pub fn combined_stem(label: &str, windows: &[&Window]) -> String {
    let first = windows.iter().map(|w| w.start).min();
    let last = windows.iter().map(|w| w.end).max();
    match (first, last) {
        (Some(f), Some(l)) => format!("{label}_{}_{}_combined", compact(f), compact(l)),
        _ => format!("{label}_combined"),
    }
}

// ---------------------------------------------------------------------------
// Per-window progress

/// What a window's bar says while it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowStage {
    /// Another window's day is being retrieved first.
    Waiting,
    Resolving,
    Indexing,
    Fetching,
    Analysing,
}

impl WindowStage {
    fn word(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Resolving => "resolving",
            Self::Indexing => "indexing",
            Self::Fetching => "fetching",
            Self::Analysing => "analysing",
        }
    }
}

/// A progress update for one window.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WindowProgress {
    pub id: u64,
    pub stage: WindowStage,
    /// The day being worked on, 1-based, and the window's day count.
    pub day: Option<(usize, usize)>,
    /// `indexing day 2/3`
    pub text: String,
    /// 0–1; reaches 1 only when the window is finished.
    pub fraction: f64,
    /// Bytes transferred so far for the window's days.
    pub bytes: u64,
}

/// A finished window.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WindowResult {
    pub id: u64,
    pub status: Status,
    pub summary: String,
    pub warnings: Vec<WarningInfo>,
    /// Green or amber with data: pages and archives can be made.
    pub has_archive: bool,
    pub start_utc: Timestamp,
    pub end_utc: Timestamp,
}

impl WindowResult {
    pub fn new(id: u64, o: &WindowOutcome) -> Self {
        Self {
            id,
            status: o.assessment.status,
            summary: o.assessment.summary.clone(),
            warnings: o
                .assessment
                .warnings
                .iter()
                .map(WarningInfo::from)
                .collect(),
            has_archive: o.has_archive(),
            start_utc: o.window.start,
            end_utc: o.window.end,
        }
    }
}

/// What a run sends to its caller (the Tauri shell forwards it to the UI).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum JobEvent {
    Progress(WindowProgress),
    Finished(WindowResult),
}

#[derive(Debug, Clone, Default)]
struct DayState {
    stage: Option<Stage>,
    /// Latest totals per release.
    bytes: BTreeMap<String, u64>,
    finished: bool,
}

impl DayState {
    fn fraction(&self) -> f64 {
        if self.finished {
            return 1.0;
        }
        match self.stage {
            None => 0.0,
            Some(Stage::Resolving) => 0.05,
            Some(Stage::Opening) => 0.15,
            Some(Stage::Indexing) => 0.3,
            Some(Stage::Locating) => 0.6,
            Some(Stage::Fetching) => 0.8,
            Some(Stage::Fallback) => 0.5,
            Some(Stage::Done) => 1.0,
        }
    }

    fn window_stage(&self) -> WindowStage {
        match self.stage {
            None => WindowStage::Waiting,
            Some(Stage::Resolving | Stage::Opening) => WindowStage::Resolving,
            Some(Stage::Indexing | Stage::Locating) => WindowStage::Indexing,
            Some(Stage::Fetching | Stage::Fallback | Stage::Done) => WindowStage::Fetching,
        }
    }
}

/// Turns day-level [`Progress`] into per-window updates.
#[derive(Debug, Clone)]
pub struct Tracker {
    windows: Vec<(u64, Vec<Date>)>,
    days: BTreeMap<Date, DayState>,
}

impl Tracker {
    pub fn new(windows: &[(u64, &Window)]) -> Self {
        let windows: Vec<(u64, Vec<Date>)> =
            windows.iter().map(|(id, w)| (*id, w.utc_days())).collect();
        let days = windows
            .iter()
            .flat_map(|(_, d)| d.iter().copied())
            .map(|d| (d, DayState::default()))
            .collect();
        Self { windows, days }
    }

    /// The days to retrieve, each once, in order.
    pub fn days(&self) -> Vec<Date> {
        self.days.keys().copied().collect()
    }

    /// Marks a day as finished (retrieved or failed).
    pub fn finish_day(&mut self, day: Date) -> Vec<WindowProgress> {
        if let Some(d) = self.days.get_mut(&day) {
            d.finished = true;
        }
        self.updates_for(day)
    }

    /// Applies one event; returns the updates for the windows it touches.
    pub fn apply(&mut self, p: &Progress) -> Vec<WindowProgress> {
        let day = match p {
            Progress::Stage { day, stage, .. } => {
                let Some(d) = self.days.get_mut(day) else {
                    return Vec::new();
                };
                // The next day starting means the earlier ones are done
                // (`fetch_days` runs one day after another).
                d.stage = Some(*stage);
                let day = *day;
                for (_, s) in self.days.range_mut(..day) {
                    if s.stage.is_some() {
                        s.finished = true;
                    }
                }
                day
            }
            Progress::Transfer {
                day,
                release,
                bytes,
                ..
            } => {
                let Some(d) = self.days.get_mut(day) else {
                    return Vec::new();
                };
                d.bytes.insert(release.clone(), *bytes);
                *day
            }
            // A failed day is reported as a warning naming it.
            Progress::Warning { day: Some(day), .. } => {
                let Some(d) = self.days.get_mut(day) else {
                    return Vec::new();
                };
                d.finished = true;
                *day
            }
            Progress::Warning { day: None, .. } => return Vec::new(),
        };
        self.updates_for(day)
    }

    fn updates_for(&self, day: Date) -> Vec<WindowProgress> {
        self.windows
            .iter()
            .filter(|(_, days)| days.contains(&day))
            .map(|(id, days)| self.window(*id, days))
            .collect()
    }

    /// Every window's current state.
    pub fn all(&self) -> Vec<WindowProgress> {
        self.windows
            .iter()
            .map(|(id, days)| self.window(*id, days))
            .collect()
    }

    fn window(&self, id: u64, days: &[Date]) -> WindowProgress {
        let states: Vec<&DayState> = days.iter().map(|d| &self.days[d]).collect();
        let n = states.len();
        let bytes = states.iter().flat_map(|s| s.bytes.values()).sum();
        let fraction = if n == 0 {
            0.95
        } else {
            0.95 * states.iter().map(|s| s.fraction()).sum::<f64>() / n as f64
        };
        match states.iter().position(|s| !s.finished) {
            None => WindowProgress {
                id,
                stage: WindowStage::Analysing,
                day: None,
                text: "analysing".into(),
                fraction,
                bytes,
            },
            Some(i) => {
                let stage = states[i].window_stage();
                let text = if n > 1 {
                    format!("{} day {}/{n}", stage.word(), i + 1)
                } else {
                    stage.word().to_owned()
                };
                WindowProgress {
                    id,
                    stage,
                    day: Some((i + 1, n)),
                    text,
                    fraction,
                    bytes,
                }
            }
        }
    }
}

/// Runs one generation: retrieves the days of `windows` once with `fetch`
/// (normally [`crate::fetch::fetch_days`] over a retriever), sending per-window
/// progress to `sink`, then assembles each window and sends its result.
/// Returns the outcomes in the order of `windows`.
pub async fn run<F, Fut>(
    aircraft: &Resolution,
    windows: &[(u64, Window)],
    fetch: F,
    sink: impl Fn(JobEvent) + Send + Sync + 'static,
) -> Result<Vec<(u64, WindowOutcome)>>
where
    F: FnOnce(Vec<Date>, Reporter) -> Fut,
    Fut: Future<Output = Vec<DayFetch>>,
{
    let refs: Vec<(u64, &Window)> = windows.iter().map(|(id, w)| (*id, w)).collect();
    let mut tracker = Tracker::new(&refs);
    for u in tracker.all() {
        sink(JobEvent::Progress(u));
    }
    let days = tracker.days();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Progress>();
    let sink = std::sync::Arc::new(sink);
    let forward = {
        let sink = sink.clone();
        tokio::spawn(async move {
            while let Some(p) = rx.recv().await {
                for u in tracker.apply(&p) {
                    sink(JobEvent::Progress(u));
                }
            }
            tracker
        })
    };
    let fetched = fetch(days, Reporter::new(tx)).await;
    let mut tracker = forward
        .await
        .map_err(|e| crate::Error::Retrieval(format!("progress task: {e}")))?;
    for d in &fetched {
        for u in tracker.finish_day(d.day) {
            sink(JobEvent::Progress(u));
        }
    }
    let mut out = Vec::with_capacity(windows.len());
    for (id, w) in windows {
        let o = assemble(aircraft, w, &fetched)?;
        sink(JobEvent::Finished(WindowResult::new(*id, &o)));
        out.push((*id, o));
    }
    Ok(out)
}

/// The union of UTC days of `windows` (for callers that fetch themselves).
pub fn days(windows: &[(u64, Window)]) -> Vec<Date> {
    let ws: Vec<Window> = windows.iter().map(|(_, w)| w.clone()).collect();
    window::utc_days(&ws)
}

// ---------------------------------------------------------------------------
// Session

/// What the GUI keeps between runs: the aircraft and each row's outcome, so
/// pages and archives are made without fetching again, and Generate skips rows
/// that already succeeded.
#[derive(Debug, Default)]
pub struct Session {
    aircraft: Option<Resolution>,
    outcomes: BTreeMap<u64, WindowOutcome>,
}

impl Session {
    pub fn aircraft(&self) -> Option<&Resolution> {
        self.aircraft.as_ref()
    }

    /// Sets the aircraft; a different hex drops every outcome.
    pub fn set_aircraft(&mut self, r: Resolution) {
        if self.aircraft.as_ref().map(|a| a.hex) != Some(r.hex) {
            self.outcomes.clear();
        }
        self.aircraft = Some(r);
    }

    /// Whether row `id` with `window` needs a run: no outcome yet, a red or
    /// error outcome (retried), or the row changed since.
    pub fn needs_run(&self, id: u64, window: &Window) -> bool {
        match self.outcomes.get(&id) {
            Some(o) => !(o.has_archive() && same_window(&o.window, window)),
            None => true,
        }
    }

    pub fn store(&mut self, id: u64, o: WindowOutcome) {
        self.outcomes.insert(id, o);
    }

    /// Drops a row's outcome (the row was edited or deleted).
    pub fn forget(&mut self, id: u64) {
        self.outcomes.remove(&id);
    }

    pub fn outcome(&self, id: u64) -> Option<&WindowOutcome> {
        self.outcomes.get(&id)
    }

    /// The exports of `ids` that have an archive, in the order given.
    pub fn exports(&self, ids: &[u64], generated_at: Timestamp) -> Vec<WindowExport<'_>> {
        let Some(a) = &self.aircraft else {
            return Vec::new();
        };
        ids.iter()
            .filter_map(|id| self.outcomes.get(id))
            .filter_map(|o| o.export(a, generated_at))
            .collect()
    }
}

/// Same bounds as entered (local time, zone, fold), so a re-validated but
/// unchanged row keeps its outcome even though "now" moved.
fn same_window(a: &Window, b: &Window) -> bool {
    a.start_bound == b.start_bound && a.end_bound == b.end_bound
}
