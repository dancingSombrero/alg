//! Golden files live in `fixtures/golden/export/`. Regenerate them with
//! `ALG_UPDATE_GOLDEN=1 cargo test -p alg-core --lib export` and review the diff.

use super::*;
use crate::aircraft::{Resolution, ResolvedBy};
use crate::analysis::{Inputs, analyse, assess};
use crate::retrieval::Source;
use crate::window::merge_points;
use jiff::civil::date;
use std::path::PathBuf;

const NOW: &str = "2026-12-10T12:00:00Z";
const B738: &str = "2026-12-08_prod_a4417d";

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn raw(name: &str) -> Vec<u8> {
    std::fs::read(repo_root().join(format!("fixtures/traces/{name}.json.gz"))).unwrap()
}

fn n3731t() -> Resolution {
    Resolution {
        hex: "a4417d".parse().unwrap(),
        by: ResolvedBy::NNumber,
        registration_input: Some("N3731T".into()),
        record: None,
    }
}

fn source(tag_source: Source, raw: Option<Vec<u8>>) -> SourceInput {
    let tag = format!("v2026.12.08-planes-readsb-{tag_source}-0");
    let url = |part: &str| {
        format!(
            "https://github.com/adsblol/globe_history_2026/releases/download/{tag}/{tag}.tar.{part}"
        )
    };
    SourceInput {
        release: Release {
            tag: tag.clone(),
            day: date(2026, 12, 8),
            source: tag_source,
            n: 0,
            repo_year: 2026,
            approx_bytes: 0,
        },
        asset_urls: vec![url("aa"), url("ab")],
        fallback_used: false,
        raw,
    }
}

/// Runs analysis and export for UTC window `from`–`to` over `sources`.
fn export(sources: &[SourceInput], from: &str, to: &str) -> Vec<ArchiveFile> {
    with_export(sources, from, to, |e| window_files(e).unwrap())
}

fn with_export<T>(
    sources: &[SourceInput],
    from: &str,
    to: &str,
    f: impl FnOnce(&WindowExport<'_>) -> T,
) -> T {
    let traces: Vec<Trace> = sources
        .iter()
        .filter_map(|s| s.raw.as_ref())
        .map(|r| Trace::from_bytes(r).unwrap())
        .collect();
    let refs: Vec<&Trace> = traces.iter().collect();
    let window = Window::parse(from, to, "UTC", None, NOW.parse().unwrap()).unwrap();
    let analysis = analyse(&merge_points(&refs), &window);
    let aircraft = n3731t();
    let assessment = assess(&Inputs {
        analysis: (!traces.is_empty()).then_some(&analysis),
        window_warnings: &window.warnings,
        ..Inputs::default()
    });
    f(&WindowExport {
        aircraft: &aircraft,
        window: &window,
        sources,
        analysis: &analysis,
        assessment: &assessment,
        generated_at: NOW.parse().unwrap(),
    })
}

fn text(files: &[ArchiveFile], path: &str) -> String {
    let f = files
        .iter()
        .find(|f| f.path == path)
        .unwrap_or_else(|| panic!("no {path}"));
    String::from_utf8(f.data.clone()).unwrap()
}

#[test]
fn golden_single_window() {
    // Taxi, take-off roll and initial climb: ground and airborne points, and a
    // window that ends during the climb (amber, clipped end).
    let files = export(
        &[source(Source::Prod, Some(raw(B738)))],
        "2026-12-08 12:18",
        "2026-12-08 12:21",
    );
    let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "manifest.json",
            "LICENSE-ODbL.txt",
            "track.csv",
            "track.geojson",
            "track.kml",
            "track.gpx",
            "raw/v2026.12.08-planes-readsb-prod-0/trace_full_a4417d.json",
        ]
    );
    // The raw trace is the published bytes.
    assert_eq!(files[6].data, raw(B738));

    let golden = repo_root().join("fixtures/golden/export/single");
    let update = std::env::var_os("ALG_UPDATE_GOLDEN").is_some();
    for f in files.iter().filter(|f| !f.path.starts_with("raw/")) {
        let path = golden.join(&f.path);
        if update {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &f.data).unwrap();
            continue;
        }
        let want =
            std::fs::read(&path).unwrap_or_else(|_| panic!("missing golden {}", path.display()));
        // Line endings are not compared: git may convert them on checkout.
        let strip = |b: &[u8]| -> Vec<u8> { b.iter().copied().filter(|&c| c != b'\r').collect() };
        assert!(
            strip(&want) == strip(&f.data),
            "{} differs from its golden file; rerun with ALG_UPDATE_GOLDEN=1 and review",
            f.path
        );
    }

    // RFC 4180 line endings.
    let csv = text(&files, "track.csv");
    assert_eq!(csv.matches("\r\n").count(), csv.lines().count());

    let m: Value = serde_json::from_slice(&files[0].data).unwrap();
    assert_eq!(m["status"], "amber");
    assert_eq!(m["warnings"][0]["kind"], "clipped_end");
    let sha = m["sources"][0]["trace"]["sha256"].as_str().unwrap();
    assert!(
        sha.starts_with("170a8d2d") && sha.ends_with("4763"),
        "README hash"
    );
    assert_eq!(m["sources"][0]["trace"]["encoding"], "gzip");
    // `files` lists every other file with its hash.
    let listed = m["files"].as_array().unwrap();
    assert_eq!(listed.len(), files.len() - 1);
    for (entry, f) in listed.iter().zip(&files[1..]) {
        assert_eq!(entry["path"], f.path.as_str());
        assert_eq!(entry["sha256"], sha256_hex(&f.data).as_str());
    }
}

#[test]
fn track_formats_over_a_whole_day() {
    let files = export(
        &[source(Source::Prod, Some(raw(B738)))],
        "2026-12-08 00:00",
        "2026-12-09 00:00",
    );
    let csv = text(&files, "track.csv");
    assert_eq!(csv.lines().count(), 4554 + 1);
    assert_eq!(csv.lines().next().unwrap(), formats::CSV_HEADER);
    let kml = text(&files, "track.kml");
    assert_eq!(kml.matches("<Placemark>").count(), 4);
    assert_eq!(kml.matches("<when>").count(), 4554);
    assert_eq!(kml.matches("<gx:coord>").count(), 4554);
    let gpx = text(&files, "track.gpx");
    assert_eq!(gpx.matches("<trk>").count(), 4);
    assert_eq!(gpx.matches("<trkpt ").count(), 4554);
    // GPX leaves <ele> out on the ground (344 `ground` points that day).
    assert_eq!(gpx.matches("<ele>").count(), 4554 - 344);
    let gj: Value = serde_json::from_str(&text(&files, "track.geojson")).unwrap();
    let features = gj["features"].as_array().unwrap();
    assert_eq!(features.len(), 4);
    let coords: usize = features
        .iter()
        .map(|f| f["geometry"]["coordinates"].as_array().unwrap().len())
        .sum();
    assert_eq!(coords, 4554);
    // Every GeoJSON position has an elevation.
    assert!(features.iter().all(|f| {
        f["geometry"]["coordinates"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c.as_array().unwrap().len() == 3)
    }));
    // XML parses as far as balanced tags go.
    assert!(kml.trim_end().ends_with("</kml>") && gpx.trim_end().ends_with("</gpx>"));
}

#[test]
fn merged_sources_and_absent_days() {
    // A staging trace (here the prod one shifted by 0.5 s so no point is a
    // duplicate) and a day whose release has no trace.
    let mut staging_trace = Trace::from_bytes(&raw(B738)).unwrap();
    staging_trace.timestamp += 0.5;
    let staging_json = serde_json::to_vec(&json!({
        "icao": "a4417d",
        "timestamp": staging_trace.timestamp,
        "trace": [[45_000.0, 40.0, -75.0, 30000, 450.0, 90.0, 0, 0, null, "adsb_icao"]],
    }))
    .unwrap();
    let mut absent = source(Source::Prod, None);
    absent.release.day = date(2026, 12, 9);
    absent.release.tag = "v2026.12.09-planes-readsb-prod-0".into();
    let sources = [
        source(Source::Prod, Some(raw(B738))),
        source(Source::Staging, Some(staging_json)),
        absent,
    ];
    let files = export(&sources, "2026-12-08 12:18", "2026-12-08 12:21");
    let csv = text(&files, "track.csv");
    assert!(
        csv.lines()
            .skip(1)
            .all(|l| l.ends_with(",v2026.12.08-planes-readsb-prod-0"))
    );
    let files = export(&sources, "2026-12-08 12:28", "2026-12-08 12:32");
    let csv = text(&files, "track.csv");
    assert!(csv.contains("2026-12-08T12:30:00.500Z"));
    assert!(csv.contains(",v2026.12.08-planes-readsb-staging-0\r\n"));
    let m: Value = serde_json::from_slice(&files[0].data).unwrap();
    assert_eq!(m["sources"].as_array().unwrap().len(), 3);
    assert_eq!(m["sources"][1]["source"], "staging");
    assert_eq!(m["sources"][2]["trace"], Value::Null);
    assert_eq!(
        files.iter().filter(|f| f.path.starts_with("raw/")).count(),
        2
    );
    // The header facts come from the first trace.
    assert_eq!(m["aircraft"]["trace"]["registration"], "N3731T");
    assert_eq!(m["aircraft"]["trace"]["type"], "B738");
}

#[test]
fn points_must_index_a_trace() {
    let err = with_export(
        &[source(Source::Prod, Some(raw(B738)))],
        "2026-12-08 12:18",
        "2026-12-08 12:21",
        |e| {
            let mut a = e.analysis.clone();
            a.points[0].trace = 1;
            window_files(&WindowExport { analysis: &a, ..*e }).unwrap_err()
        },
    );
    assert!(
        err.to_string().contains("only 1 sources have a trace"),
        "{err}"
    );
}

#[test]
fn zips_round_trip_and_are_deterministic() {
    let sources = [source(Source::Prod, Some(raw(B738)))];
    let (single, files) = with_export(&sources, "2026-12-08 12:18", "2026-12-08 12:21", |e| {
        (single_zip(e).unwrap(), window_files(e).unwrap())
    });
    assert_eq!(zip::read_zip(&single), files);
    // For checking by hand with other zip tools.
    if let Some(dir) = std::env::var_os("ALG_EXPORT_SAMPLE_DIR") {
        std::fs::write(PathBuf::from(dir).join("single.zip"), &single).unwrap();
    }
    let again = with_export(&sources, "2026-12-08 12:18", "2026-12-08 12:21", |e| {
        single_zip(e).unwrap()
    });
    assert_eq!(single, again);

    // Combined: two windows, each in its own folder.
    let combined = with_export(&sources, "2026-12-08 12:18", "2026-12-08 12:21", |a| {
        with_export(&sources, "2026-12-08 16:00", "2026-12-08 20:00", |b| {
            combined_zip(&[*a, *b], NOW.parse().unwrap()).unwrap()
        })
    });
    if let Some(dir) = std::env::var_os("ALG_EXPORT_SAMPLE_DIR") {
        std::fs::write(PathBuf::from(dir).join("combined.zip"), &combined).unwrap();
    }
    let entries = zip::read_zip(&combined);
    assert_eq!(entries[0].path, "manifest.json");
    assert_eq!(entries[1].path, LICENCE_FILE);
    assert!(entries.iter().any(|f| f.path == "window-01/track.csv"));
    assert!(
        entries
            .iter()
            .any(|f| f.path
                == "window-02/raw/v2026.12.08-planes-readsb-prod-0/trace_full_a4417d.json")
    );
    let top: Value = serde_json::from_slice(&entries[0].data).unwrap();
    let windows = top["windows"].as_array().unwrap();
    assert_eq!(windows.len(), 2);
    assert_eq!(windows[1]["status"], "green");
    let m2 = entries
        .iter()
        .find(|f| f.path == "window-02/manifest.json")
        .unwrap();
    assert_eq!(windows[1]["manifest_sha256"], sha256_hex(&m2.data).as_str());
}

#[test]
fn times_and_escaping() {
    assert_eq!(iso_ms(1_796_731_083.12), "2026-12-08T11:58:03.120Z");
    assert_eq!(iso_ms(1_796_731_083.0), "2026-12-08T11:58:03.000Z");
    assert_eq!(
        formats::xml_escape("A&B <\"x'>"),
        "A&amp;B &lt;&quot;x&apos;&gt;"
    );
}

#[test]
fn zip_time_is_dos_utc() {
    let z = write_zip(
        &[ArchiveFile {
            path: "a.txt".into(),
            data: b"hello".to_vec(),
        }],
        "2026-12-10T12:34:56Z".parse().unwrap(),
    )
    .unwrap();
    let time = u16::from_le_bytes([z[10], z[11]]);
    let day = u16::from_le_bytes([z[12], z[13]]);
    assert_eq!(
        (time >> 11, (time >> 5) & 63, (time & 31) * 2),
        (12, 34, 56)
    );
    assert_eq!(
        (1980 + (day >> 9), (day >> 5) & 15, day & 31),
        (2026, 12, 10)
    );
    assert_eq!(zip::read_zip(&z)[0].data, b"hello");
}
