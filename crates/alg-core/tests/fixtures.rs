//! Parses the real trace fixtures in `fixtures/traces` (see fixtures/README.md).

use std::path::PathBuf;

use alg_core::trace::{Altitude, Trace};

fn fixture(name: &str) -> Trace {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/traces")
        .join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    Trace::from_bytes(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"))
}

struct Expect {
    file: &'static str,
    icao: &'static str,
    reg: &'static str,
    type_code: &'static str,
    desc: Option<&'static str>,
    timestamp: f64,
    points: usize,
    leg_starts: usize,
    /// Whether the transponder ever reports "ground". Many GA transponders never do.
    reports_ground: bool,
}

const EXPECTED: &[Expect] = &[
    Expect {
        file: "2023-09-15_prod_a4417d.json.gz",
        icao: "a4417d",
        reg: "N3731T",
        type_code: "B738",
        desc: Some("BOEING 737-800"),
        timestamp: 1694736000.0, // 2023-09-15T00:00Z
        points: 2146,
        leg_starts: 5,
        reports_ground: true,
    },
    Expect {
        file: "2026-12-01_prod_a4417d.json.gz",
        icao: "a4417d",
        reg: "N3731T",
        type_code: "B738",
        desc: Some("BOEING 737-800"),
        timestamp: 1796083200.0, // 2026-12-01T00:00Z
        points: 4179,
        leg_starts: 2,
        reports_ground: true,
    },
    Expect {
        file: "2026-12-08_prod_a4417d.json.gz",
        icao: "a4417d",
        reg: "N3731T",
        type_code: "B738",
        desc: Some("BOEING 737-800"),
        timestamp: 1796688000.0, // 2026-12-08T00:00Z
        points: 4554,
        leg_starts: 3,
        reports_ground: true,
    },
    Expect {
        file: "2026-12-08_prod_a2a07d.json.gz",
        icao: "a2a07d",
        reg: "N269AS",
        type_code: "DV20",
        desc: None,
        timestamp: 1796688000.0,
        points: 3284,
        leg_starts: 2,
        reports_ground: false,
    },
];

#[test]
fn trace_fixtures_parse_with_expected_shape() {
    for e in EXPECTED {
        let t = fixture(e.file);
        assert_eq!(t.icao, e.icao, "{}", e.file);
        assert_eq!(t.registration.as_deref(), Some(e.reg), "{}", e.file);
        assert_eq!(t.type_code.as_deref(), Some(e.type_code), "{}", e.file);
        assert_eq!(t.desc.as_deref(), e.desc, "{}", e.file);
        assert_eq!(t.db_flags, 0, "{}", e.file);
        assert_eq!(t.timestamp, e.timestamp, "{}", e.file);
        assert_eq!(t.points.len(), e.points, "{}", e.file);
        let legs = t.points.iter().filter(|p| p.is_new_leg()).count();
        assert_eq!(legs, e.leg_starts, "{}", e.file);
    }
}

#[test]
fn trace_fixture_points_are_sane() {
    for e in EXPECTED {
        let t = fixture(e.file);
        let mut prev = f64::NEG_INFINITY;
        for (i, p) in t.points.iter().enumerate() {
            assert!(p.secs >= prev, "{} point {i}: time goes backwards", e.file);
            assert!(
                p.secs < 86_400.0 + 3_600.0,
                "{} point {i}: beyond the day",
                e.file
            );
            assert!((-90.0..=90.0).contains(&p.lat), "{} point {i}: lat", e.file);
            assert!(
                (-180.0..=180.0).contains(&p.lon),
                "{} point {i}: lon",
                e.file
            );
            if let Some(Altitude::Feet(ft)) = p.alt {
                assert!(
                    (-2_000..=60_000).contains(&ft),
                    "{} point {i}: alt {ft}",
                    e.file
                );
            }
            prev = p.secs;
        }
        // Ground reports depend on the transponder; airborne points and 2022+ fields
        // are in every fixture.
        let ground = t.points.iter().any(|p| p.alt == Some(Altitude::Ground));
        assert_eq!(ground, e.reports_ground, "{}", e.file);
        assert!(
            t.points
                .iter()
                .any(|p| matches!(p.alt, Some(Altitude::Feet(_)))),
            "{}",
            e.file
        );
        assert!(t.points.iter().any(|p| p.source.is_some()), "{}", e.file);
    }
}
