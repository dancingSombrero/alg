//! `alg fetch`: one aircraft over one or more windows, from retrieval to archives.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use alg_core::aircraft::{self, Resolution};
use alg_core::analysis::Status;
use alg_core::cache::{Cache, write_atomic};
use alg_core::fetch::{WindowOutcome, assemble, fetch_days};
use alg_core::job;
use alg_core::retrieval::{FallbackPolicy, RetrievalConfig, Retriever, SourceChoice};
use alg_core::window::{self, Bound, Fold, Which, Window};
use alg_core::{export, report};
use anyhow::{Context, bail};
use clap::{Args, ValueEnum};
use jiff::Timestamp;
use serde_json::{Value, json};

/// Exit status: every window has an archive (green or amber).
pub const EXIT_OK: u8 = 0;
/// At least one window has no data (red), and none failed.
pub const EXIT_NO_DATA: u8 = 3;
/// At least one window could not be retrieved (error).
pub const EXIT_RETRIEVAL_FAILED: u8 = 4;

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum FoldArg {
    /// The first occurrence (still daylight time).
    Earlier,
    /// The second occurrence (standard time).
    Later,
}

impl From<FoldArg> for Fold {
    fn from(f: FoldArg) -> Self {
        match f {
            FoldArg::Earlier => Fold::Earlier,
            FoldArg::Later => Fold::Later,
        }
    }
}

/// One or more time windows, shared by `alg fetch` and `alg report`.
#[derive(Debug, Args)]
pub struct WindowArgs {
    /// Window start, local time "YYYY-MM-DD HH:MM". Repeat --from/--to for more
    /// windows; they pair up in order.
    #[arg(long, required_unless_present = "windows_csv")]
    from: Vec<String>,
    /// Window end, local time (exclusive).
    #[arg(long, required_unless_present = "windows_csv")]
    to: Vec<String>,
    /// IANA time zone of the starts (and the ends, unless --to-tz), e.g. America/New_York.
    #[arg(long, required_unless_present = "windows_csv")]
    tz: Option<String>,
    /// Read the windows from a CSV file instead: start date, time, zone, end
    /// date, time, zone per line (e.g. 1/15/2026,08:00,EST,1/15/2026,12:00,EST),
    /// as the app's Import CSV reads it.
    #[arg(long, value_name = "FILE", conflicts_with_all = ["from", "to", "tz", "to_tz", "fold", "to_fold"])]
    windows_csv: Option<PathBuf>,
    /// IANA time zone of the ends.
    #[arg(long)]
    to_tz: Option<String>,
    /// For a start time that occurs twice (DST ends): which one.
    #[arg(long, value_enum)]
    fold: Option<FoldArg>,
    /// For an end time that occurs twice; defaults to --fold.
    #[arg(long, value_enum)]
    to_fold: Option<FoldArg>,
}

#[derive(Debug, Args)]
pub struct FetchArgs {
    /// Registration, e.g. N3731T or G-TUKT.
    #[arg(long, required_unless_present = "hex", conflicts_with = "hex")]
    reg: Option<String>,
    /// ICAO hex address, e.g. a4417d (or ~2b747d for a non-ICAO address).
    #[arg(long)]
    hex: Option<String>,
    #[command(flatten)]
    windows: WindowArgs,
    /// best (larger of prod/staging), prod, staging, mlatonly or test.
    #[arg(long, default_value = "best", value_parser = crate::retrieve::parse_choice)]
    source: SourceChoice,
    /// Merge prod, staging and mlatonly (points de-duplicated by time).
    #[arg(long, conflicts_with = "source")]
    merge: bool,
    /// Never stream a full release (~3.5 GB), even if probing fails.
    #[arg(long)]
    no_fallback: bool,
    /// Output folder for the archives.
    #[arg(long, value_name = "DIR")]
    out: PathBuf,
    /// Print a JSON summary on stdout instead of the archive paths.
    #[arg(long)]
    json: bool,
    /// Also write the report model (`<archive name>.report.json`) beside each
    /// archive, for the report page.
    #[arg(long)]
    report: bool,
}

/// Parses the windows; an error names the window.
pub fn windows(a: &WindowArgs, now: Timestamp) -> anyhow::Result<Vec<Window>> {
    if let Some(path) = &a.windows_csv {
        return csv_windows(path, now);
    }
    let tz = a.tz.as_deref().unwrap_or_default();
    if a.from.len() != a.to.len() {
        bail!(
            "{} --from but {} --to: give one --to for each --from",
            a.from.len(),
            a.to.len()
        );
    }
    let end_zone = a.to_tz.as_deref().unwrap_or(tz);
    let start_fold = a.fold.map(Fold::from);
    let end_fold = a.to_fold.map(Fold::from).or(start_fold);
    let mut out = Vec::new();
    for (i, (from, to)) in a.from.iter().zip(&a.to).enumerate() {
        let n = i + 1;
        let parsed = (|| {
            let mut start = Bound::parse(Which::Start, from, tz)?;
            let mut end = Bound::parse(Which::End, to, end_zone)?;
            start.fold = start_fold;
            end.fold = end_fold;
            Window::new(start, end, now)
        })();
        match parsed {
            Ok(w) => out.push(w),
            Err(e @ window::WindowError::Ambiguous { which, .. }) => bail!(
                "window {n}: {e}; pass {}",
                match which {
                    Which::Start => "--fold earlier|later",
                    Which::End => "--to-fold earlier|later",
                }
            ),
            Err(e) => bail!("window {n}: {e}"),
        }
    }
    Ok(out)
}

/// The windows of a CSV file; any bad line or window fails, naming its line.
fn csv_windows(path: &std::path::Path, now: Timestamp) -> anyhow::Result<Vec<Window>> {
    let text =
        std::fs::read_to_string(path).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
    let import = alg_core::import::windows_csv(&text);
    let mut errors: Vec<String> = import
        .errors
        .iter()
        .map(|e| format!("line {}: {}", e.line, e.text))
        .collect();
    let mut out = Vec::new();
    for w in &import.windows {
        match w.input.window(now) {
            Ok(win) => out.push(win),
            Err(e) => errors.push(format!("line {}: {e}", w.line)),
        }
    }
    if !errors.is_empty() {
        bail!("{}:\n  {}", path.display(), errors.join("\n  "));
    }
    if out.is_empty() {
        bail!("{}: no windows", path.display());
    }
    Ok(out)
}

async fn resolve(cache: &Cache, a: &FetchArgs) -> anyhow::Result<Resolution> {
    let db = crate::load_db(cache, false).await;
    let r = match (&a.reg, &a.hex) {
        (_, Some(hex)) => aircraft::resolve_hex(hex, db.as_ref()),
        (Some(reg), None) => aircraft::resolve_registration(reg, db.as_ref()),
        (None, None) => unreachable!("clap requires --reg or --hex"),
    };
    Ok(r?)
}

/// `<label>_<start UTC>_<end UTC>.zip`, made unique within the run.
fn archive_name(label: &str, w: &Window, used: &mut BTreeSet<String>) -> String {
    let base = job::file_stem(label, w.start, w.end);
    let mut name = format!("{base}.zip");
    let mut k = 2;
    while !used.insert(name.clone()) {
        name = format!("{base}-{k}.zip");
        k += 1;
    }
    name
}

fn status_word(s: Status) -> &'static str {
    match s {
        Status::Green => "green",
        Status::Amber => "amber",
        Status::Red => "red",
        Status::Error => "error",
    }
}

/// `<archive>.report.json` beside `<archive>.zip`.
fn report_path(zip: &Path) -> PathBuf {
    zip.with_extension("report.json")
}

fn write(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    write_atomic(path, bytes).with_context(|| format!("writing {}", path.display()))
}

/// Runs `alg fetch`; returns the exit status.
pub async fn run(cache: Cache, a: FetchArgs) -> anyhow::Result<u8> {
    let now = Timestamp::now();
    let windows = windows(&a.windows, now)?;
    let aircraft = resolve(&cache, &a).await?;
    let choice = if a.merge {
        SourceChoice::Merge
    } else {
        a.source
    };
    let days = window::utc_days(&windows);
    let day_list: Vec<String> = days.iter().map(ToString::to_string).collect();
    eprintln!(
        "{} -> {}; {} window{}, UTC day{} {}",
        a.reg
            .as_deref()
            .or(a.hex.as_deref())
            .unwrap_or_default()
            .trim(),
        aircraft.hex,
        windows.len(),
        if windows.len() == 1 { "" } else { "s" },
        if days.len() == 1 { "" } else { "s" },
        day_list.join(", ")
    );

    let cfg = RetrievalConfig {
        fallback: if a.no_fallback {
            FallbackPolicy::Never
        } else {
            FallbackPolicy::Auto
        },
        ..Default::default()
    };
    let retriever = Retriever::new(cache, cfg)?;
    let (progress, printer) = crate::retrieve::reporter();
    let fetched = fetch_days(&retriever, aircraft.hex, &days, choice, &progress).await;
    drop(progress);
    printer.await?;
    let (requests, bytes) = retriever.transferred();
    eprintln!(
        "retrieval: {requests} requests, {:.1} MB",
        bytes as f64 / 1e6
    );

    let outcomes = windows
        .iter()
        .map(|w| assemble(&aircraft, w, &fetched))
        .collect::<alg_core::Result<Vec<WindowOutcome>>>()?;

    // Truncated to the second: the zip format stores 2-second steps anyway.
    let generated_at = Timestamp::from_second(now.as_second())?;
    std::fs::create_dir_all(&a.out).with_context(|| format!("creating {}", a.out.display()))?;
    let label = job::file_label(&aircraft);
    let mut used = BTreeSet::new();
    let mut rows = Vec::new();
    let mut exports = Vec::new();
    for (i, o) in outcomes.iter().enumerate() {
        let n = i + 1;
        let s = &o.assessment;
        eprintln!(
            "window {n}: {} {} .. {} {} ({} .. {}): {}: {}",
            o.window.start_bound.local,
            o.window.start_bound.zone,
            o.window.end_bound.local,
            o.window.end_bound.zone,
            o.window.start,
            o.window.end,
            status_word(s.status),
            s.summary
        );
        for w in &s.warnings {
            eprintln!("  warning: {w}");
        }
        let archive = match o.export(&aircraft, generated_at) {
            Some(e) => {
                let path = a.out.join(archive_name(&label, &o.window, &mut used));
                write(&path, &export::single_zip(&e)?)?;
                if a.report {
                    let model = report::report(std::slice::from_ref(&e), generated_at)?;
                    write(&report_path(&path), &report::to_json(&model)?)?;
                }
                exports.push(e);
                Some(path)
            }
            None => None,
        };
        rows.push(json!({
            "window": n,
            "start": o.window.start,
            "end": o.window.end,
            "status": s.status,
            "summary": s.summary,
            "warnings": s.warnings.iter().map(|w| {
                let mut v = serde_json::to_value(w).unwrap_or(Value::Null);
                v["text"] = Value::String(w.to_string());
                v
            }).collect::<Vec<_>>(),
            "archive": archive.as_ref().map(|p| p.display().to_string()),
        }));
        if let (Some(p), false) = (&archive, a.json) {
            println!("{}", p.display());
        }
    }

    let combined = if exports.len() > 1 {
        let ws: Vec<&Window> = exports.iter().map(|e| e.window).collect();
        let name = format!("{}.zip", job::combined_stem(&label, &ws));
        let path = a.out.join(name);
        write(&path, &export::combined_zip(&exports, generated_at)?)?;
        if a.report {
            let model = report::report(&exports, generated_at)?;
            write(&report_path(&path), &report::to_json(&model)?)?;
        }
        if !a.json {
            println!("{}", path.display());
        }
        Some(path)
    } else {
        None
    };

    let code = if outcomes
        .iter()
        .any(|o| o.assessment.status == Status::Error)
    {
        EXIT_RETRIEVAL_FAILED
    } else if outcomes.iter().any(|o| !o.has_archive()) {
        EXIT_NO_DATA
    } else {
        EXIT_OK
    };
    if a.json {
        let summary = json!({
            "aircraft": aircraft,
            "generated_at": generated_at,
            "days": day_list,
            "windows": rows,
            "combined": combined.map(|p| p.display().to_string()),
            "exit_code": code,
        });
        println!("{}", serde_json::to_string_pretty(&summary)?);
    }
    Ok(code)
}
