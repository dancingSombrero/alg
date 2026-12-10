//! Parsing of readsb `trace_full_<icao>.json` files, as published in the
//! adsb.lol globe_history archives.
//!
//! Format reference:
//! <https://github.com/wiedehopf/readsb/blob/dev/README-json.md#trace-jsons>

use std::io::Read;

use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Error, Result};

/// Point flag: the position is stale.
pub const FLAG_STALE: u32 = 1;
/// Point flag: this point starts a new leg (readsb's takeoff/landing split).
pub const FLAG_NEW_LEG: u32 = 2;
/// Point flag: the vertical rate is geometric rather than barometric.
pub const FLAG_GEOM_VRATE: u32 = 4;
/// Point flag: the altitude is geometric rather than barometric.
pub const FLAG_GEOM_ALT: u32 = 8;

/// A whole trace file: one aircraft, one UTC day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trace {
    /// ICAO 24-bit address, lower-case hex. A leading `~` marks a non-ICAO address.
    pub icao: String,
    /// Registration, when known.
    #[serde(rename = "r", default)]
    pub registration: Option<String>,
    /// ICAO type designator, when known.
    #[serde(rename = "t", default)]
    pub type_code: Option<String>,
    /// Long type description, when known.
    #[serde(default)]
    pub desc: Option<String>,
    /// Database flags: military (1), interesting (2), PIA (4), LADD (8).
    #[serde(rename = "dbFlags", default)]
    pub db_flags: u32,
    /// Unix time (seconds) that point times are relative to: 00:00 UTC of the day.
    pub timestamp: f64,
    /// Trace points, in time order.
    #[serde(rename = "trace", deserialize_with = "deserialize_points")]
    pub points: Vec<Point>,
}

/// Altitude of a point.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Altitude {
    /// Barometric altitude in feet (geometric if [`FLAG_GEOM_ALT`] is set).
    Feet(i32),
    /// The aircraft reported being on the ground.
    Ground,
}

/// One trace point.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Point {
    /// Seconds after [`Trace::timestamp`].
    pub secs: f64,
    pub lat: f64,
    pub lon: f64,
    pub alt: Option<Altitude>,
    /// Ground speed, knots.
    pub gs: Option<f64>,
    /// Track, degrees.
    pub track: Option<f64>,
    pub flags: u32,
    /// Vertical rate, ft/min.
    pub vrate: Option<i32>,
    /// Message source type (e.g. `adsb_icao`, `mlat`), 2022+ files only.
    pub source: Option<String>,
    /// Geometric altitude, feet, 2022+ files only.
    pub geom_alt: Option<i32>,
    /// Geometric vertical rate, ft/min, 2022+ files only.
    pub geom_rate: Option<i32>,
    /// Indicated airspeed, knots, 2022+ files only.
    pub ias: Option<f64>,
    /// Roll angle, degrees, 2022+ files only.
    pub roll: Option<f64>,
}

impl Point {
    pub fn is_new_leg(&self) -> bool {
        self.flags & FLAG_NEW_LEG != 0
    }

    pub fn is_stale(&self) -> bool {
        self.flags & FLAG_STALE != 0
    }
}

impl Trace {
    /// Parses an uncompressed trace JSON document.
    pub fn from_json(bytes: &[u8]) -> Result<Self> {
        Ok(serde_json::from_slice(bytes)?)
    }

    /// Parses a trace that may be gzipped (as archive members are) or plain JSON.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.starts_with(&[0x1f, 0x8b]) {
            let mut json = Vec::new();
            GzDecoder::new(bytes).read_to_end(&mut json)?;
            Self::from_json(&json)
        } else {
            Self::from_json(bytes)
        }
    }

    /// Absolute Unix time (seconds) of a point.
    pub fn unix_time(&self, point: &Point) -> f64 {
        self.timestamp + point.secs
    }
}

fn deserialize_points<'de, D>(deserializer: D) -> std::result::Result<Vec<Point>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw: Vec<Vec<Value>> = Vec::deserialize(deserializer)?;
    raw.iter()
        .enumerate()
        .map(|(i, p)| {
            parse_point(p).map_err(|e| serde::de::Error::custom(format!("point {i}: {e}")))
        })
        .collect()
}

fn parse_point(p: &[Value]) -> Result<Point> {
    let num = |i: usize| p.get(i).and_then(Value::as_f64);
    let int = |i: usize| num(i).map(|v| v.round() as i32);
    let req = |i: usize, name: &str| {
        num(i).ok_or_else(|| Error::Trace(format!("missing or non-numeric {name}")))
    };

    let alt = match p.get(3) {
        Some(Value::String(s)) if s == "ground" => Some(Altitude::Ground),
        Some(Value::Number(n)) => n.as_f64().map(|v| Altitude::Feet(v.round() as i32)),
        _ => None,
    };

    Ok(Point {
        secs: req(0, "time")?,
        lat: req(1, "lat")?,
        lon: req(2, "lon")?,
        alt,
        gs: num(4),
        track: num(5),
        flags: num(6).map_or(0, |v| v as u32),
        vrate: int(7),
        source: p.get(9).and_then(Value::as_str).map(str::to_owned),
        geom_alt: int(10),
        geom_rate: int(11),
        ias: num(12),
        roll: num(13),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "icao": "a1b2c3", "r": "N123AB", "t": "C172", "desc": "CESSNA 172S",
        "dbFlags": 0, "timestamp": 1771545600.0,
        "trace": [
            [10.5, 40.1, -74.2, "ground", 5.0, 90.0, 2, null, null, "adsb_icao", null, null, null, null],
            [70.0, 40.2, -74.1, 1500, 95.3, 92.1, 0, 640, {"flight":"N123AB"}, "adsb_icao", 1575, 704, 88, -1.2],
            [130.0, 40.3, -74.0, null, null, null, 1, null]
        ]
    }"#;

    #[test]
    fn parses_header_and_points() {
        let t = Trace::from_json(SAMPLE.as_bytes()).unwrap();
        assert_eq!(t.icao, "a1b2c3");
        assert_eq!(t.registration.as_deref(), Some("N123AB"));
        assert_eq!(t.points.len(), 3);

        let p0 = &t.points[0];
        assert_eq!(p0.alt, Some(Altitude::Ground));
        assert!(p0.is_new_leg());

        let p1 = &t.points[1];
        assert_eq!(p1.alt, Some(Altitude::Feet(1500)));
        assert_eq!(p1.geom_alt, Some(1575));
        assert_eq!(p1.ias, Some(88.0));
        assert_eq!(t.unix_time(p1), 1771545670.0);

        // Pre-2022 style short point.
        let p2 = &t.points[2];
        assert_eq!(p2.alt, None);
        assert!(p2.is_stale());
        assert_eq!(p2.source, None);
    }

    #[test]
    fn parses_gzipped() {
        use flate2::{Compression, write::GzEncoder};
        use std::io::Write;
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(SAMPLE.as_bytes()).unwrap();
        let gz = enc.finish().unwrap();
        assert_eq!(
            Trace::from_bytes(&gz).unwrap(),
            Trace::from_json(SAMPLE.as_bytes()).unwrap()
        );
    }

    #[test]
    fn rejects_point_without_position() {
        let bad = r#"{"icao":"a1b2c3","timestamp":0,"trace":[[1.0,null,null]]}"#;
        assert!(Trace::from_json(bad.as_bytes()).is_err());
    }
}
