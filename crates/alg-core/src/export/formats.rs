//! The window-filtered track as CSV, GeoJSON, KML and GPX.
//!
//! Altitudes are barometric (pressure altitude, not height above sea level),
//! converted to metres for the map formats. GPX leaves `<ele>` out where none
//! was reported (on the ground); GeoJSON and KML need one for every position,
//! so a point without one takes the nearest reported altitude of its leg.

use std::fmt::Write as _;

use jiff::Timestamp;
use serde_json::json;

use crate::analysis::{Leg, Phase};
use crate::trace::Altitude;
use crate::window::TimedPoint;

const FT_TO_M: f64 = 0.3048;

/// What the writers need.
pub(super) struct Track<'a> {
    pub title: &'a str,
    pub points: &'a [TimedPoint],
    pub phases: &'a [Phase],
    pub legs: &'a [Leg],
    /// Release tag of each trace index (`TimedPoint::trace`).
    pub tags: &'a [&'a str],
    pub generated_at: Timestamp,
}

/// ISO-8601 UTC with milliseconds: `2026-12-08T12:18:03.120Z`.
pub fn iso_ms(unix: f64) -> String {
    Timestamp::from_millisecond((unix * 1000.0).round() as i64)
        .map(|t| t.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
        .unwrap_or_else(|_| unix.to_string())
}

fn opt<T: ToString>(v: Option<T>) -> String {
    v.map(|v| v.to_string()).unwrap_or_default()
}

fn baro_ft(tp: &TimedPoint) -> Option<i32> {
    match tp.point.alt {
        Some(Altitude::Feet(a)) => Some(a),
        _ => None,
    }
}

/// Elevation in metres for each point of `leg`, filled from the nearest
/// reported altitude of the leg (0 if it has none), to 0.1 m.
fn filled_elevations(points: &[TimedPoint], leg: &Leg) -> Vec<f64> {
    let pts = &points[leg.first..=leg.last];
    let known: Vec<(f64, i32)> = pts
        .iter()
        .filter_map(|tp| baro_ft(tp).map(|a| (tp.unix, a)))
        .collect();
    pts.iter()
        .map(|tp| {
            let ft = baro_ft(tp).or_else(|| {
                let j = known.partition_point(|(t, _)| *t < tp.unix);
                let before = j.checked_sub(1).map(|i| known[i]);
                let after = known.get(j).copied();
                match (before, after) {
                    (Some(b), Some(a)) => Some(if tp.unix - b.0 <= a.0 - tp.unix {
                        b.1
                    } else {
                        a.1
                    }),
                    (b, a) => b.or(a).map(|x| x.1),
                }
            });
            (f64::from(ft.unwrap_or(0)) * FT_TO_M * 10.0).round() / 10.0
        })
        .collect()
}

fn leg_of(legs: &[Leg], i: usize) -> usize {
    legs.iter()
        .find(|l| (l.first..=l.last).contains(&i))
        .map_or(0, |l| l.number)
}

pub(super) const CSV_HEADER: &str = "time_utc,unix,leg,phase,lat,lon,alt_baro_ft,on_ground,\
alt_geom_ft,gs_kt,ias_kt,track_deg,vrate_fpm,geom_rate_fpm,roll_deg,flags,stale,source_type,release";

/// One row per point.
pub(super) fn csv(t: &Track<'_>) -> String {
    let mut out = String::with_capacity(t.points.len() * 120);
    out.push_str(CSV_HEADER);
    out.push_str("\r\n");
    for (i, tp) in t.points.iter().enumerate() {
        let p = &tp.point;
        let phase = match t.phases[i] {
            Phase::Ground => "ground",
            Phase::Airborne => "airborne",
        };
        let fields = [
            iso_ms(tp.unix),
            format!("{:.3}", tp.unix),
            leg_of(t.legs, i).to_string(),
            phase.to_owned(),
            p.lat.to_string(),
            p.lon.to_string(),
            opt(baro_ft(tp)),
            (p.alt == Some(Altitude::Ground)).to_string(),
            opt(p.geom_alt),
            opt(p.gs),
            opt(p.ias),
            opt(p.track),
            opt(p.vrate),
            opt(p.geom_rate),
            opt(p.roll),
            p.flags.to_string(),
            p.is_stale().to_string(),
            p.source.clone().unwrap_or_default(),
            t.tags.get(tp.trace).copied().unwrap_or_default().to_owned(),
        ];
        let row: Vec<String> = fields.iter().map(|f| csv_field(f)).collect();
        out.push_str(&row.join(","));
        out.push_str("\r\n");
    }
    out
}

fn csv_field(f: &str) -> String {
    if f.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", f.replace('"', "\"\""))
    } else {
        f.to_owned()
    }
}

/// A FeatureCollection with one LineString per leg (a Point for a one-point
/// leg); `times` holds each position's time.
pub(super) fn geojson(t: &Track<'_>) -> String {
    let features: Vec<serde_json::Value> = t
        .legs
        .iter()
        .map(|leg| {
            let ele = filled_elevations(t.points, leg);
            let pts = &t.points[leg.first..=leg.last];
            let coords: Vec<serde_json::Value> = pts
                .iter()
                .zip(&ele)
                .map(|(tp, e)| json!([tp.point.lon, tp.point.lat, e]))
                .collect();
            let geometry = if coords.len() == 1 {
                json!({"type": "Point", "coordinates": coords[0]})
            } else {
                json!({"type": "LineString", "coordinates": coords})
            };
            json!({
                "type": "Feature",
                "geometry": geometry,
                "properties": {
                    "leg": leg.number,
                    "start": iso_ms(leg.start_unix),
                    "end": iso_ms(leg.end_unix),
                    "points": pts.len(),
                    "max_alt_baro_ft": leg.max_alt_ft,
                    "times": pts.iter().map(|tp| iso_ms(tp.unix)).collect::<Vec<_>>(),
                },
            })
        })
        .collect();
    let doc = json!({
        "type": "FeatureCollection",
        "name": t.title,
        "attribution": super::ATTRIBUTION,
        "altitude": "barometric, metres; positions without one take the nearest of their leg",
        "features": features,
    });
    let mut s = serde_json::to_string_pretty(&doc).expect("JSON values serialise");
    s.push('\n');
    s
}

pub(super) fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// One Placemark per leg with a time-stamped `gx:Track`.
pub(super) fn kml(t: &Track<'_>) -> String {
    let mut s = String::new();
    s.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    s.push_str(
        "<kml xmlns=\"http://www.opengis.net/kml/2.2\" xmlns:gx=\"http://www.google.com/kml/ext/2.2\">\n",
    );
    s.push_str("<Document>\n");
    let _ = writeln!(s, "<name>{}</name>", xml_escape(t.title));
    let _ = writeln!(
        s,
        "<description>{} Altitudes are barometric.</description>",
        xml_escape(super::ATTRIBUTION)
    );
    s.push_str(
        "<Style id=\"leg\"><LineStyle><color>ff0055ff</color><width>3</width></LineStyle></Style>\n",
    );
    for leg in t.legs {
        let ele = filled_elevations(t.points, leg);
        let pts = &t.points[leg.first..=leg.last];
        s.push_str("<Placemark>\n");
        let _ = writeln!(s, "<name>Leg {}</name>", leg.number);
        s.push_str("<styleUrl>#leg</styleUrl>\n");
        let _ = writeln!(
            s,
            "<TimeSpan><begin>{}</begin><end>{}</end></TimeSpan>",
            iso_ms(leg.start_unix),
            iso_ms(leg.end_unix)
        );
        s.push_str("<gx:Track>\n<altitudeMode>absolute</altitudeMode>\n");
        for tp in pts {
            let _ = writeln!(s, "<when>{}</when>", iso_ms(tp.unix));
        }
        for (tp, e) in pts.iter().zip(&ele) {
            let _ = writeln!(
                s,
                "<gx:coord>{} {} {}</gx:coord>",
                tp.point.lon, tp.point.lat, e
            );
        }
        s.push_str("</gx:Track>\n</Placemark>\n");
    }
    s.push_str("</Document>\n</kml>\n");
    s
}

/// GPX 1.1, one `trk` per leg.
pub(super) fn gpx(t: &Track<'_>) -> String {
    let mut s = String::new();
    s.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let _ = writeln!(
        s,
        "<gpx version=\"1.1\" creator=\"alg {}\" xmlns=\"http://www.topografix.com/GPX/1/1\">",
        crate::VERSION
    );
    let _ = writeln!(
        s,
        "<metadata><name>{}</name><desc>{} Elevations are barometric altitudes.</desc><time>{}</time></metadata>",
        xml_escape(t.title),
        xml_escape(super::ATTRIBUTION),
        t.generated_at.strftime("%Y-%m-%dT%H:%M:%SZ")
    );
    for leg in t.legs {
        let _ = writeln!(s, "<trk><name>Leg {}</name><trkseg>", leg.number);
        for tp in &t.points[leg.first..=leg.last] {
            let _ = write!(
                s,
                "<trkpt lat=\"{}\" lon=\"{}\">",
                tp.point.lat, tp.point.lon
            );
            if let Some(ft) = baro_ft(tp) {
                let _ = write!(
                    s,
                    "<ele>{}</ele>",
                    (f64::from(ft) * FT_TO_M * 10.0).round() / 10.0
                );
            }
            let _ = writeln!(s, "<time>{}</time></trkpt>", iso_ms(tp.unix));
        }
        s.push_str("</trkseg></trk>\n");
    }
    s.push_str("</gpx>\n");
    s
}
