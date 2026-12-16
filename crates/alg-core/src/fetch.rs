//! The whole pipeline for one aircraft over one or more windows: retrieve each
//! covered UTC day once ([`fetch_days`]), then, per window, merge the traces,
//! analyse, assess ([`assemble`]) and hand the result to [`crate::export`].
//!
//! Retrieval is the only async, networked part; [`assemble`] works on what it
//! returned, so it is tested on fixtures. The CLI's `alg fetch` and the Tauri
//! shell both drive this module.

use jiff::Timestamp;
use jiff::civil::Date;

use crate::aircraft::{Hex, Resolution};
use crate::analysis::{self, Analysis, Assessment, Inputs, Status};
use crate::export::{SourceInput, WindowExport};
use crate::progress::Reporter;
use crate::retrieval::{Release, Retriever, Source, SourceChoice, TraceFetch, TraceOutcome};
use crate::trace::Trace;
use crate::window::{self, Window, WindowWarning};
use crate::{Error, Result};

/// The summary of a recent window whose days have no release yet.
pub const NOT_PUBLISHED: &str =
    "not published yet: releases appear the day after, around 05:30 UTC";

/// The retrieval of one UTC day: every selected release's result, or why the day
/// could not be retrieved.
#[derive(Debug, Clone)]
pub struct DayFetch {
    pub day: Date,
    /// One entry per selected release (one, or up to three in merge mode). An error
    /// (no release yet, network, throttling) fails every window covering the day;
    /// its text names the day or the release and is in plain words.
    pub result: std::result::Result<Vec<TraceFetch>, String>,
    /// The day failed only because no release is listed for it yet.
    pub unpublished: bool,
    /// The technical text of the error, for a log.
    pub detail: Option<String>,
}

/// Why a day could not be retrieved.
struct DayError {
    text: String,
    detail: String,
    unpublished: bool,
}

impl DayError {
    fn new(what: &str, e: &Error) -> Self {
        Self {
            text: format!("{what}: {}", e.explain()),
            detail: format!("{what}: {e}"),
            unpublished: false,
        }
    }
}

/// Retrieves `hex`'s trace for each of `days`, one day after another (the
/// retriever runs each day's requests concurrently). A failed day does not stop
/// the others: it is recorded and reported as a progress warning.
pub async fn fetch_days(
    retriever: &Retriever,
    hex: Hex,
    days: &[Date],
    choice: SourceChoice,
    progress: &Reporter,
) -> Vec<DayFetch> {
    let mut out = Vec::with_capacity(days.len());
    for &day in days {
        let result = fetch_day(retriever, hex, day, choice, progress).await;
        out.push(match result {
            Ok(fetched) => DayFetch {
                day,
                result: Ok(fetched),
                unpublished: false,
                detail: None,
            },
            Err(e) => {
                progress.warning(Some(day), e.detail.clone());
                DayFetch {
                    day,
                    result: Err(e.text),
                    unpublished: e.unpublished,
                    detail: Some(e.detail),
                }
            }
        });
    }
    out
}

async fn fetch_day(
    retriever: &Retriever,
    hex: Hex,
    day: Date,
    choice: SourceChoice,
    progress: &Reporter,
) -> std::result::Result<Vec<TraceFetch>, DayError> {
    let releases = retriever
        .releases_for(day, choice, progress)
        .await
        .map_err(|e| match e {
            // Already names the day.
            Error::NoRelease { .. } => DayError {
                text: e.to_string(),
                detail: e.to_string(),
                unpublished: true,
            },
            e => DayError::new(&day.to_string(), &e),
        })?;
    let mut fetched = Vec::with_capacity(releases.len());
    for rel in &releases {
        let f = retriever
            .fetch_trace(rel, hex, progress)
            .await
            .map_err(|e| DayError::new(&rel.tag, &e))?;
        fetched.push(f);
    }
    Ok(fetched)
}

/// Day results from local trace files (`alg report`, fixtures), each with the
/// release it came from, in priority order within a day. The files are read
/// later, by [`assemble`].
pub fn local_days(traces: &[(Release, std::path::PathBuf)]) -> Result<Vec<DayFetch>> {
    let mut out: Vec<DayFetch> = Vec::new();
    for (release, path) in traces {
        let bytes = std::fs::metadata(path)?.len();
        let f = TraceFetch {
            release: release.clone(),
            asset_urls: Vec::new(),
            outcome: TraceOutcome::Found {
                path: path.clone(),
                sha256: String::new(),
                bytes,
            },
            fallback_used: false,
            requests: 0,
            bytes: 0,
        };
        match out.iter_mut().find(|d| d.day == release.day) {
            Some(DayFetch { result: Ok(v), .. }) => v.push(f),
            _ => out.push(DayFetch {
                day: release.day,
                result: Ok(vec![f]),
                unpublished: false,
                detail: None,
            }),
        }
    }
    out.sort_by_key(|d| d.day);
    Ok(out)
}

/// One window's result: its sources, analysis and assessment.
#[derive(Debug, Clone)]
pub struct WindowOutcome {
    pub window: Window,
    /// Every covered day's releases, day by day and in source priority order. The
    /// ones with a trace are in the order their traces were merged, as
    /// [`WindowExport::sources`] requires.
    pub sources: Vec<SourceInput>,
    /// `None` when a day failed or no covered day has a trace.
    pub analysis: Option<Analysis>,
    pub assessment: Assessment,
}

impl WindowOutcome {
    /// Whether the window has data worth an archive (green or amber).
    pub fn has_archive(&self) -> bool {
        matches!(self.assessment.status, Status::Green | Status::Amber) && self.analysis.is_some()
    }

    /// The export inputs, if [`Self::has_archive`].
    pub fn export<'a>(
        &'a self,
        aircraft: &'a Resolution,
        generated_at: Timestamp,
    ) -> Option<WindowExport<'a>> {
        if !self.has_archive() {
            return None;
        }
        Some(WindowExport {
            aircraft,
            window: &self.window,
            sources: &self.sources,
            analysis: self.analysis.as_ref()?,
            assessment: &self.assessment,
            generated_at,
        })
    }
}

/// Analyses and assesses `window` over the retrieved `days` (which must include
/// every day the window covers).
///
/// - A covered day that failed, or is missing from `days`, makes the window an
///   error.
/// - The traces of all covered days (and all sources, in merge mode) are merged
///   before the analysis, so legs and gaps run across midnight.
/// - The registration check uses the first trace that disagrees with the input.
/// - Sources are compared (prod against staging) only over days that have both.
pub fn assemble(
    aircraft: &Resolution,
    window: &Window,
    days: &[DayFetch],
) -> Result<WindowOutcome> {
    let mut failure = None;
    // Every failed day failed for want of a release (`DayFetch::unpublished`).
    let mut all_unpublished = true;
    let mut sources = Vec::new();
    let mut day_of_source = Vec::new();
    for day in window.utc_days() {
        match days.iter().find(|d| d.day == day).map(|d| &d.result) {
            None => {
                failure.get_or_insert_with(|| format!("{day}: not retrieved"));
                all_unpublished = false;
            }
            Some(Err(e)) => {
                failure.get_or_insert_with(|| e.clone());
                all_unpublished &= days.iter().any(|d| d.day == day && d.unpublished);
            }
            Some(Ok(fetches)) => {
                for f in fetches {
                    sources.push(SourceInput::from_fetch(f)?);
                    day_of_source.push(day);
                }
            }
        }
    }
    if let Some(failure) = failure {
        // A recent window whose days are not released yet has no data (red),
        // rather than a failed retrieval.
        let not_yet =
            all_unpublished && window.warnings.contains(&WindowWarning::MayNotBePublished);
        let mut assessment = analysis::assess(&Inputs {
            failure: (!not_yet).then_some(failure),
            window_warnings: &window.warnings,
            ..Inputs::default()
        });
        if not_yet {
            assessment.summary = NOT_PUBLISHED.to_owned();
        }
        return Ok(WindowOutcome {
            window: window.clone(),
            sources,
            analysis: None,
            assessment,
        });
    }

    // Parse the traces in source order; remember each one's source and day.
    let mut traces = Vec::new();
    let mut meta: Vec<(Source, Date)> = Vec::new();
    for (s, &day) in sources.iter().zip(&day_of_source) {
        if let Some(raw) = &s.raw {
            let t = Trace::from_bytes(raw)
                .map_err(|e| Error::Trace(format!("{}: {e}", s.release.tag)))?;
            traces.push(t);
            meta.push((s.release.source, day));
        }
    }
    let refs: Vec<&Trace> = traces.iter().collect();

    let analysis =
        (!traces.is_empty()).then(|| analysis::analyse(&window::merge_points(&refs), window));
    let registration = traces
        .iter()
        .find_map(|t| aircraft.check_trace(t).warning());
    let sources_text = compare(&refs, &meta, window);
    let mut fallback_days: Vec<Date> = sources
        .iter()
        .filter(|s| s.fallback_used)
        .map(|s| s.release.day)
        .collect();
    fallback_days.dedup();

    let assessment = analysis::assess(&Inputs {
        failure: None,
        analysis: analysis.as_ref(),
        registration,
        sources: sources_text,
        fallback_days,
        window_warnings: &window.warnings,
    });
    Ok(WindowOutcome {
        window: window.clone(),
        sources,
        analysis,
        assessment,
    })
}

/// Prod against staging over the days that have both; `None` if they agree or
/// no day has both.
fn compare(traces: &[&Trace], meta: &[(Source, Date)], window: &Window) -> Option<String> {
    let has = |src: Source, day: Date| meta.iter().any(|&(s, d)| s == src && d == day);
    let pick = |src: Source| -> Vec<&Trace> {
        traces
            .iter()
            .zip(meta)
            .filter(|(_, (s, d))| *s == src && has(Source::Prod, *d) && has(Source::Staging, *d))
            .map(|(t, _)| *t)
            .collect()
    };
    let (prod, staging) = (pick(Source::Prod), pick(Source::Staging));
    if prod.is_empty() || staging.is_empty() {
        return None;
    }
    analysis::compare_sources(
        &window::window_points(&prod, window),
        &window::window_points(&staging, window),
    )
    .disagreement("prod", "staging")
}

#[cfg(test)]
mod tests;
