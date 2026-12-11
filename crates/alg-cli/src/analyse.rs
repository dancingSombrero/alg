//! `alg analyse`: legs, gaps, clipping and status of a window over trace files.

use std::path::PathBuf;

use alg_core::analysis::{self, Inputs, Phase};
use alg_core::trace::Trace;
use alg_core::window::{self, Window};
use anyhow::Context;
use jiff::Timestamp;

fn utc(unix: f64) -> String {
    Timestamp::from_second(unix.round() as i64).map_or_else(|_| unix.to_string(), |t| t.to_string())
}

pub fn run(paths: &[PathBuf], window: &Window) -> anyhow::Result<()> {
    let traces = paths
        .iter()
        .map(|p| {
            let bytes = std::fs::read(p).with_context(|| format!("reading {}", p.display()))?;
            Trace::from_bytes(&bytes).with_context(|| format!("parsing {}", p.display()))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let refs: Vec<&Trace> = traces.iter().collect();
    let all = window::merge_points(&refs);
    let a = analysis::analyse(&all, window);
    println!("window: {} .. {} (exclusive)", window.start, window.end);
    println!("points: {} of {}", a.points.len(), all.len());
    for leg in &a.legs {
        let airborne = a.phases[leg.first..=leg.last]
            .iter()
            .filter(|&&p| p == Phase::Airborne)
            .count();
        println!(
            "leg {}: {} .. {}  {} points ({} airborne), {:.0} min airborne, max {}",
            leg.number,
            utc(leg.start_unix),
            utc(leg.end_unix),
            leg.last - leg.first + 1,
            airborne,
            leg.airborne_secs / 60.0,
            leg.max_alt_ft.map_or("-".into(), |m| format!("{m} ft")),
        );
    }
    let assessment = analysis::assess(&Inputs {
        analysis: Some(&a),
        window_warnings: &window.warnings,
        ..Inputs::default()
    });
    println!("status: {:?}: {}", assessment.status, assessment.summary);
    for w in &assessment.warnings {
        println!("warning: {w}");
    }
    Ok(())
}
