//! `alg`: command-line interface for the ADS-B Log Generator.

use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "alg", version, about = "ADS-B Log Generator")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print a summary of a trace_full_<icao>.json file (gzipped or plain).
    Inspect {
        /// Path to the trace file.
        path: PathBuf,
    },
}

fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Inspect { path } => inspect(&path),
    }
}

fn inspect(path: &std::path::Path) -> anyhow::Result<()> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let trace = alg_core::trace::Trace::from_bytes(&bytes)
        .with_context(|| format!("parsing {}", path.display()))?;

    let legs = trace.points.iter().filter(|p| p.is_new_leg()).count();
    println!("icao:   {}", trace.icao);
    println!("reg:    {}", trace.registration.as_deref().unwrap_or("-"));
    println!("type:   {}", trace.type_code.as_deref().unwrap_or("-"));
    println!("desc:   {}", trace.desc.as_deref().unwrap_or("-"));
    println!("points: {}", trace.points.len());
    println!("legs:   {legs}");
    if let (Some(first), Some(last)) = (trace.points.first(), trace.points.last()) {
        println!(
            "span:   {:.0}s .. {:.0}s after {:.0}",
            first.secs, last.secs, trace.timestamp
        );
    }
    Ok(())
}
