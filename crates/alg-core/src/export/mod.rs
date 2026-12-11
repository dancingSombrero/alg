//! Archive export: the raw traces as published, the window-filtered track as
//! CSV, GeoJSON, KML and GPX, `manifest.json` and the ODbL notice; as a
//! single-window zip or a combined zip with a folder per window.

mod formats;
pub mod zip;

use jiff::Timestamp;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::aircraft::Resolution;
use crate::analysis::{Analysis, Assessment};
use crate::retrieval::{Release, TraceFetch, TraceOutcome};
use crate::trace::Trace;
use crate::window::Window;
use crate::{Error, Result};

pub use formats::iso_ms;
pub use zip::{ArchiveFile, write_zip};

/// The attribution ODbL requires, used in every output.
pub const ATTRIBUTION: &str = "Contains data from adsb.lol, made available under ODbL 1.0.";
/// Name of the licence notice in each archive.
pub const LICENCE_FILE: &str = "LICENSE-ODbL.txt";
/// `format` of the manifests written by this version.
pub const MANIFEST_FORMAT: &str = "alg-archive/1";

/// The licence notice. ODbL 4.3 allows a URI to the licence in place of its
/// full text.
pub const LICENCE_TEXT: &str = "\
Contains data from adsb.lol (https://adsb.lol), made available under the
Open Database License (ODbL) v1.0:
https://opendatacommons.org/licenses/odbl/1-0/

The raw traces in raw/ are unaltered copies of files from the adsb.lol
history releases (https://github.com/adsblol/globe_history_<year>), as listed
with their SHA-256 hashes in manifest.json.

The track files (CSV, GeoJSON, KML, GPX) are extracts derived from that data
by alg (ADS-B Log Generator). They are a Derivative Database under the ODbL:
if you publicly use or share them, keep this notice, and offer any adapted
database under the ODbL as well.
";

/// One day's retrieval for a window: the release used, and the trace if the
/// release had one.
#[derive(Debug, Clone)]
pub struct SourceInput {
    pub release: Release,
    pub asset_urls: Vec<String>,
    pub fallback_used: bool,
    /// The trace's bytes exactly as published (normally gzip); `None` if the
    /// release has no trace for the aircraft.
    pub raw: Option<Vec<u8>>,
}

impl SourceInput {
    /// From a retrieval result, reading the cached trace.
    pub fn from_fetch(fetch: &TraceFetch) -> Result<Self> {
        let raw = match &fetch.outcome {
            TraceOutcome::Found { path, .. } => Some(std::fs::read(path)?),
            TraceOutcome::Absent => None,
        };
        Ok(Self {
            release: fetch.release.clone(),
            asset_urls: fetch.asset_urls.clone(),
            fallback_used: fetch.fallback_used,
            raw,
        })
    }
}

/// Everything one window's archive is made from.
#[derive(Debug, Clone, Copy)]
pub struct WindowExport<'a> {
    pub aircraft: &'a Resolution,
    pub window: &'a Window,
    /// Every covered day's retrieval. The sources with a trace must be in the
    /// order their traces were given to `window::merge_points`, so that
    /// `TimedPoint::trace` indexes them.
    pub sources: &'a [SourceInput],
    pub analysis: &'a Analysis,
    pub assessment: &'a Assessment,
    pub generated_at: Timestamp,
}

pub(crate) fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn file_entry(f: &ArchiveFile) -> Value {
    json!({"path": f.path, "sha256": sha256_hex(&f.data), "bytes": f.data.len()})
}

/// Header facts of the highest-priority trace.
struct TraceHeader {
    icao: String,
    registration: Option<String>,
    type_code: Option<String>,
    desc: Option<String>,
    db_flags: u32,
}

/// `<registration> (<hex>)`, plus the type, for titles.
fn title(e: &WindowExport<'_>, header: Option<&TraceHeader>) -> String {
    let reg = header
        .and_then(|h| h.registration.clone())
        .or_else(|| e.aircraft.registration_input.clone())
        .or_else(|| {
            e.aircraft
                .record
                .as_ref()
                .and_then(|r| r.registration.clone())
        });
    let ty = header
        .and_then(|h| h.type_code.clone())
        .or_else(|| e.aircraft.record.as_ref().and_then(|r| r.type_code.clone()));
    let mut t = match reg {
        Some(r) => format!("{r} ({})", e.aircraft.hex),
        None => e.aircraft.hex.to_string(),
    };
    if let Some(ty) = ty {
        t.push_str(&format!(" · {ty}"));
    }
    t.push_str(&format!(
        " · {} to {}",
        iso_ms(e.window.start.as_millisecond() as f64 / 1000.0),
        iso_ms(e.window.end.as_millisecond() as f64 / 1000.0)
    ));
    t
}

/// The files of one window's archive, `manifest.json` first.
pub fn window_files(e: &WindowExport<'_>) -> Result<Vec<ArchiveFile>> {
    let found: Vec<(usize, &Vec<u8>)> = e
        .sources
        .iter()
        .enumerate()
        .filter_map(|(i, s)| s.raw.as_ref().map(|r| (i, r)))
        .collect();
    if let Some(tp) = e.analysis.points.iter().find(|tp| tp.trace >= found.len()) {
        return Err(Error::Export(format!(
            "a point comes from trace {} but only {} sources have a trace",
            tp.trace,
            found.len()
        )));
    }
    let header = match found.first() {
        Some((_, raw)) => {
            let t = Trace::from_bytes(raw)?;
            Some(TraceHeader {
                icao: t.icao,
                registration: t.registration,
                type_code: t.type_code,
                desc: t.desc,
                db_flags: t.db_flags,
            })
        }
        None => None,
    };
    let hex = header
        .as_ref()
        .map_or_else(|| e.aircraft.hex.to_string(), |h| h.icao.clone());
    let title = title(e, header.as_ref());
    let tags: Vec<&str> = found
        .iter()
        .map(|(i, _)| e.sources[*i].release.tag.as_str())
        .collect();
    let track = formats::Track {
        title: &title,
        points: &e.analysis.points,
        phases: &e.analysis.phases,
        legs: &e.analysis.legs,
        tags: &tags,
        generated_at: e.generated_at,
    };

    let mut files = vec![
        ArchiveFile {
            path: LICENCE_FILE.into(),
            data: LICENCE_TEXT.as_bytes().to_vec(),
        },
        ArchiveFile {
            path: "track.csv".into(),
            data: formats::csv(&track).into_bytes(),
        },
        ArchiveFile {
            path: "track.geojson".into(),
            data: formats::geojson(&track).into_bytes(),
        },
        ArchiveFile {
            path: "track.kml".into(),
            data: formats::kml(&track).into_bytes(),
        },
        ArchiveFile {
            path: "track.gpx".into(),
            data: formats::gpx(&track).into_bytes(),
        },
    ];
    let mut sources = Vec::new();
    for s in e.sources {
        let trace = s.raw.as_ref().map(|raw| {
            let path = format!("raw/{}/trace_full_{hex}.json", s.release.tag);
            let gz = raw.starts_with(&[0x1f, 0x8b]);
            files.push(ArchiveFile {
                path: path.clone(),
                data: raw.clone(),
            });
            json!({
                "path": path,
                "sha256": sha256_hex(raw),
                "bytes": raw.len(),
                "encoding": if gz { "gzip" } else { "identity" },
            })
        });
        sources.push(json!({
            "day": s.release.day,
            "release": s.release.tag,
            "source": s.release.source,
            "repository": format!("adsblol/globe_history_{}", s.release.repo_year),
            "asset_urls": s.asset_urls,
            "fallback_used": s.fallback_used,
            "trace": trace,
        }));
    }

    let mut aircraft = serde_json::to_value(e.aircraft)?;
    aircraft["trace"] = header.as_ref().map_or(Value::Null, |h| {
        json!({
            "icao": h.icao,
            "registration": h.registration,
            "type": h.type_code,
            "description": h.desc,
            "db_flags": h.db_flags,
        })
    });
    let bound = |b: &crate::window::Bound, utc: Timestamp| json!({"local": b.local, "zone": b.zone, "fold": b.fold, "utc": utc});
    let a = e.analysis;
    let manifest = json!({
        "format": MANIFEST_FORMAT,
        "tool": {"name": "alg", "version": crate::VERSION},
        "generated_at": e.generated_at,
        "title": title,
        "aircraft": aircraft,
        "window": {
            "start": bound(&e.window.start_bound, e.window.start),
            "end": bound(&e.window.end_bound, e.window.end),
            "end_exclusive": true,
            "utc_days": e.window.utc_days(),
        },
        "status": e.assessment.status,
        "summary": e.assessment.summary,
        "warnings": warnings_json(e.assessment),
        "points": a.points.len(),
        "airborne_minutes": (a.airborne_secs / 6.0).round() / 10.0,
        "max_alt_baro_ft": a.max_alt_ft,
        "legs": a.legs.iter().map(|l| json!({
            "number": l.number,
            "start": iso_ms(l.start_unix),
            "end": iso_ms(l.end_unix),
            "points": l.last - l.first + 1,
            "airborne_minutes": (l.airborne_secs / 6.0).round() / 10.0,
            "max_alt_baro_ft": l.max_alt_ft,
        })).collect::<Vec<_>>(),
        "sources": sources,
        "files": files.iter().map(file_entry).collect::<Vec<_>>(),
        "licence": {"data": "ODbL-1.0", "attribution": ATTRIBUTION, "file": LICENCE_FILE},
    });
    let mut out = vec![manifest_file("manifest.json", &manifest)?];
    out.extend(files);
    Ok(out)
}

fn warnings_json(a: &Assessment) -> Vec<Value> {
    a.warnings
        .iter()
        .map(|w| {
            let mut v = serde_json::to_value(w).expect("warnings serialise");
            v["text"] = Value::String(w.to_string());
            v
        })
        .collect()
}

fn manifest_file(path: &str, v: &Value) -> Result<ArchiveFile> {
    let mut data = serde_json::to_vec_pretty(v)?;
    data.push(b'\n');
    Ok(ArchiveFile {
        path: path.into(),
        data,
    })
}

/// A one-window archive.
pub fn single_zip(e: &WindowExport<'_>) -> Result<Vec<u8>> {
    write_zip(&window_files(e)?, e.generated_at)
}

/// Folder of the `i`th (0-based) window in a combined archive.
pub fn window_folder(i: usize) -> String {
    format!("window-{:02}", i + 1)
}

/// A combined archive: each window's files in its own folder
/// ([`window_folder`]), with a top-level manifest and licence notice.
pub fn combined_zip(windows: &[WindowExport<'_>], generated_at: Timestamp) -> Result<Vec<u8>> {
    let mut files = Vec::new();
    let mut entries = Vec::new();
    for (i, w) in windows.iter().enumerate() {
        let folder = window_folder(i);
        let wf = window_files(w)?;
        let manifest: Value = serde_json::from_slice(&wf[0].data)?;
        entries.push(json!({
            "folder": folder,
            "title": manifest["title"],
            "window": manifest["window"],
            "status": manifest["status"],
            "summary": manifest["summary"],
            "warnings": manifest["warnings"],
            "manifest": format!("{folder}/manifest.json"),
            "manifest_sha256": sha256_hex(&wf[0].data),
        }));
        files.extend(wf.into_iter().map(|f| ArchiveFile {
            path: format!("{folder}/{}", f.path),
            data: f.data,
        }));
    }
    let aircraft = match windows.first() {
        Some(w) => serde_json::to_value(w.aircraft)?,
        None => Value::Null,
    };
    let top = json!({
        "format": MANIFEST_FORMAT,
        "tool": {"name": "alg", "version": crate::VERSION},
        "generated_at": generated_at,
        "aircraft": aircraft,
        "windows": entries,
        "licence": {"data": "ODbL-1.0", "attribution": ATTRIBUTION, "file": LICENCE_FILE},
    });
    let mut all = vec![
        manifest_file("manifest.json", &top)?,
        ArchiveFile {
            path: LICENCE_FILE.into(),
            data: LICENCE_TEXT.as_bytes().to_vec(),
        },
    ];
    all.extend(files);
    write_zip(&all, generated_at)
}

#[cfg(test)]
mod tests;
