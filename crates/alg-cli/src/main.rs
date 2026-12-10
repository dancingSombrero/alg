//! `alg`: command-line interface for the ADS-B Log Generator.

use std::path::{Path, PathBuf};

use anyhow::Context;
use clap::{Parser, Subcommand};

mod dev;

#[derive(Parser)]
#[command(name = "alg", version, about = "ADS-B Log Generator")]
struct Cli {
    /// Cache directory (default: $ALG_CACHE_DIR, else the OS cache directory).
    #[arg(long, global = true, value_name = "PATH")]
    cache_dir: Option<PathBuf>,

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
    /// Cache information.
    #[command(subcommand)]
    Cache(CacheCommand),
    /// Development helpers (fixtures).
    #[command(subcommand, hide = true)]
    Dev(dev::DevCommand),
}

#[derive(Subcommand)]
enum CacheCommand {
    /// Print the cache root (creating and initialising it if needed).
    Path,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Inspect { path } => inspect(&path),
        Command::Cache(CacheCommand::Path) => {
            let cache = open_cache(cli.cache_dir.as_deref())?;
            println!("{}", cache.root().display());
            Ok(())
        }
        Command::Dev(cmd) => dev::run(cmd, open_cache(cli.cache_dir.as_deref())?),
    }
}

fn open_cache(explicit: Option<&Path>) -> anyhow::Result<alg_core::cache::Cache> {
    let root = alg_core::cache::resolve_root(explicit)?;
    alg_core::cache::Cache::open(&root)
        .with_context(|| format!("opening cache at {}", root.display()))
}

fn inspect(path: &Path) -> anyhow::Result<()> {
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
