//! `alg report`: the report model of one or more windows over local trace files.

use std::path::{Path, PathBuf};

use alg_core::aircraft::{self, Resolution};
use alg_core::cache::write_atomic;
use alg_core::fetch::{assemble, local_days};
use alg_core::report::{self, Kind};
use alg_core::retrieval::Release;
use alg_core::retrieval::releases::{parse_tag, tag_for};
use alg_core::trace::Trace;
use alg_core::window::utc_day;
use anyhow::{Context, bail};
use clap::Args;
use jiff::Timestamp;

#[derive(Debug, Args)]
pub struct ReportArgs {
    /// trace_full_<icao>.json files (gzipped or plain), highest priority first
    /// within a day. Each must cover a whole UTC day of one release.
    #[arg(required = true)]
    traces: Vec<PathBuf>,
    /// Release tag of each trace, in order (e.g. v2026.12.08-planes-readsb-prod-0).
    /// By default it comes from a file name `<YYYY-MM-DD>_<source>_<hex>.json[.gz]`
    /// (as `alg trace --out` writes), with upload number 0.
    #[arg(long = "tag", value_name = "TAG")]
    tags: Vec<String>,
    #[command(flatten)]
    windows: crate::fetch::WindowArgs,
    /// The registration as entered (checked against the traces).
    #[arg(long, conflicts_with = "hex")]
    reg: Option<String>,
    /// ICAO hex; defaults to the first trace's.
    #[arg(long)]
    hex: Option<String>,
    /// A combined report even for one window.
    #[arg(long)]
    combined: bool,
    /// The generation time to record (RFC 3339), for reproducible output; default now.
    #[arg(long, value_name = "TIME")]
    generated_at: Option<Timestamp>,
    /// Output file; default stdout.
    #[arg(long, value_name = "FILE")]
    out: Option<PathBuf>,
}

/// The release a trace file came from: `--tag`, else its file name.
fn release_of(path: &Path, tag: Option<&str>, trace: &Trace) -> anyhow::Result<Release> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let tag = match tag {
        Some(t) => t.to_owned(),
        None => {
            let mut parts = name.splitn(3, '_');
            let parsed = (|| {
                let day: jiff::civil::Date = parts.next()?.parse().ok()?;
                let source = parts.next()?.parse().ok()?;
                Some(tag_for(day, source, 0))
            })();
            match parsed {
                Some(t) => t,
                None => bail!(
                    "{name}: cannot tell its release from the name; pass --tag for each trace"
                ),
            }
        }
    };
    let Some((day, source, n)) = parse_tag(&tag) else {
        bail!("{tag}: not a release tag (vYYYY.MM.DD-planes-readsb-<source>-<n>)");
    };
    let trace_day = Timestamp::from_second(trace.timestamp as i64)
        .map(utc_day)
        .context("trace timestamp")?;
    if trace_day != day {
        bail!("{name}: the trace is for {trace_day}, but its release {tag} is for {day}");
    }
    Ok(Release {
        tag,
        day,
        source,
        n,
        repo_year: day.year(),
        approx_bytes: 0,
    })
}

pub fn run(a: &ReportArgs) -> anyhow::Result<()> {
    if !a.tags.is_empty() && a.tags.len() != a.traces.len() {
        bail!(
            "{} traces but {} --tag: give one --tag per trace, or none",
            a.traces.len(),
            a.tags.len()
        );
    }
    let now = Timestamp::now();
    let windows = crate::fetch::windows(&a.windows, now)?;
    let mut files = Vec::new();
    let mut first: Option<Trace> = None;
    for (i, path) in a.traces.iter().enumerate() {
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let trace =
            Trace::from_bytes(&bytes).with_context(|| format!("parsing {}", path.display()))?;
        let release = release_of(path, a.tags.get(i).map(String::as_str), &trace)?;
        files.push((release, path.clone()));
        first.get_or_insert(trace);
    }
    let first = first.expect("clap requires a trace");
    let aircraft: Resolution = match (&a.reg, &a.hex) {
        (Some(reg), _) => {
            let mut r = aircraft::resolve_hex(a.hex.as_deref().unwrap_or(&first.icao), None)?;
            r.registration_input = Some(reg.trim().to_owned());
            r
        }
        (None, hex) => aircraft::resolve_hex(hex.as_deref().unwrap_or(&first.icao), None)?,
    };
    let days = local_days(&files)?;
    let generated_at = a
        .generated_at
        .unwrap_or_else(|| Timestamp::from_second(now.as_second()).unwrap_or(now));
    let outcomes = windows
        .iter()
        .map(|w| assemble(&aircraft, w, &days))
        .collect::<alg_core::Result<Vec<_>>>()?;
    let mut exports = Vec::new();
    for (i, o) in outcomes.iter().enumerate() {
        match o.export(&aircraft, generated_at) {
            Some(e) => exports.push(e),
            None => eprintln!(
                "window {}: left out, no data ({:?}: {})",
                i + 1,
                o.assessment.status,
                o.assessment.summary
            ),
        }
    }
    if exports.is_empty() {
        bail!("no window has data");
    }
    let kind = a.combined.then_some(Kind::Combined);
    let model = report::report_as(&exports, generated_at, kind)?;
    let json = report::to_json(&model)?;
    match &a.out {
        Some(p) => write_atomic(p, &json).with_context(|| format!("writing {}", p.display()))?,
        None => {
            use std::io::Write;
            std::io::stdout().write_all(&json)?;
        }
    }
    Ok(())
}
