//! `alg`: command-line interface for the ADS-B Log Generator.

use std::path::{Path, PathBuf};

use alg_core::aircraft::{
    self, AircraftDb, DbOptions, DbStatus, ResolvedBy, cached_meta, ensure_aircraft_db,
};
use alg_core::retrieval::FallbackPolicy;
use anyhow::Context;
use clap::{Parser, Subcommand};

mod analyse;
mod dev;
mod fetch;
mod report;
mod retrieve;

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
    /// Resolve an aircraft (registration or ICAO hex) to its hex address.
    Resolve {
        /// Registration (e.g. N3731T, G-TUKT) or ICAO hex (e.g. a4417d, ~2b747d).
        aircraft: String,
        /// Treat the input as an ICAO hex.
        #[arg(long, conflicts_with = "reg")]
        hex: bool,
        /// Treat the input as a registration.
        #[arg(long)]
        reg: bool,
        /// Use the cached aircraft DB as is; make no network request.
        #[arg(long)]
        offline: bool,
    },
    /// Validate a time window and show its UTC bounds and days.
    Window {
        /// Start, local time: "YYYY-MM-DD HH:MM".
        #[arg(long)]
        from: String,
        /// End, local time (exclusive).
        #[arg(long)]
        to: String,
        /// IANA time zone of the start (and the end, unless --to-tz).
        #[arg(long)]
        tz: String,
        /// IANA time zone of the end.
        #[arg(long)]
        to_tz: Option<String>,
    },
    /// Analyse trace files over a window: legs, gaps, clipping and status.
    Analyse {
        /// trace_full_<icao>.json files (gzipped or plain), highest priority first.
        #[arg(required = true)]
        traces: Vec<PathBuf>,
        /// Start, local time: "YYYY-MM-DD HH:MM".
        #[arg(long)]
        from: String,
        /// End, local time (exclusive).
        #[arg(long)]
        to: String,
        /// IANA time zone of the start (and the end, unless --to-tz).
        #[arg(long, default_value = "UTC")]
        tz: String,
        /// IANA time zone of the end.
        #[arg(long)]
        to_tz: Option<String>,
    },
    /// Retrieve, analyse and archive an aircraft's track over one or more windows.
    ///
    /// Exit status: 0 every window has an archive; 3 some window has no data;
    /// 4 some window could not be retrieved; 1 other errors; 2 bad arguments.
    Fetch(fetch::FetchArgs),
    /// Build the report model (JSON) of one or more windows over local trace files.
    ///
    /// One window gives a single report, several a combined report. Makes no
    /// network request: the aircraft comes from the traces' own header.
    Report(report::ReportArgs),
    /// List the releases for a UTC day, and which would be used.
    Releases {
        /// UTC day, YYYY-MM-DD.
        day: jiff::civil::Date,
        /// best (larger of prod/staging), merge, prod, staging, mlatonly or test.
        #[arg(long, default_value = "best", value_parser = retrieve::parse_choice)]
        source: alg_core::retrieval::SourceChoice,
    },
    /// Extract an aircraft's trace for one UTC day into the cache.
    Trace {
        /// Registration or ICAO hex.
        aircraft: String,
        /// UTC day, YYYY-MM-DD.
        #[arg(long)]
        day: jiff::civil::Date,
        /// best (larger of prod/staging), merge, prod, staging, mlatonly or test.
        #[arg(long, default_value = "best", value_parser = retrieve::parse_choice)]
        source: alg_core::retrieval::SourceChoice,
        /// Never stream the full release, even if probing fails.
        #[arg(long, conflicts_with = "force_fallback")]
        no_fallback: bool,
        /// Stream the full release instead of probing (diagnosis; ~3.5 GB).
        #[arg(long, hide = true)]
        force_fallback: bool,
        /// Also copy the trace here as <day>_<source>_<hex>.json.gz.
        #[arg(long, value_name = "DIR")]
        out: Option<PathBuf>,
    },
    /// Aircraft database (tar1090-db) in the cache.
    #[command(subcommand)]
    Db(DbCommand),
    /// Cache information.
    #[command(subcommand)]
    Cache(CacheCommand),
    /// Development helpers (fixtures).
    #[command(subcommand, hide = true)]
    Dev(dev::DevCommand),
}

#[derive(Subcommand)]
enum DbCommand {
    /// Download the aircraft DB, or revalidate it if the cached copy is over 24 h old.
    Update {
        /// Revalidate even if the cached copy is recent.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Subcommand)]
enum CacheCommand {
    /// Print the cache root (creating and initialising it if needed).
    Path,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Inspect { path } => inspect(&path),
        Command::Resolve {
            aircraft,
            hex,
            reg,
            offline,
        } => {
            let cache = open_cache(cli.cache_dir.as_deref())?;
            resolve(&cache, &aircraft, hex, reg, offline).await
        }
        Command::Window {
            from,
            to,
            tz,
            to_tz,
        } => {
            let w = alg_core::window::Window::parse(
                &from,
                &to,
                &tz,
                to_tz.as_deref(),
                jiff::Timestamp::now(),
            )?;
            println!(
                "start:  {} {}  = {}",
                w.start_bound.local, w.start_bound.zone, w.start
            );
            println!(
                "end:    {} {}  = {} (exclusive)",
                w.end_bound.local, w.end_bound.zone, w.end
            );
            println!(
                "length: {:.2} h",
                w.end.duration_since(w.start).as_secs_f64() / 3600.0
            );
            let days: Vec<String> = w.utc_days().iter().map(ToString::to_string).collect();
            println!("days:   {}", days.join(", "));
            for warning in &w.warnings {
                println!("warning: {warning}");
            }
            Ok(())
        }
        Command::Analyse {
            traces,
            from,
            to,
            tz,
            to_tz,
        } => {
            let w = alg_core::window::Window::parse(
                &from,
                &to,
                &tz,
                to_tz.as_deref(),
                jiff::Timestamp::now(),
            )?;
            analyse::run(&traces, &w)
        }
        Command::Fetch(args) => {
            let code = fetch::run(open_cache(cli.cache_dir.as_deref())?, args).await?;
            if code != fetch::EXIT_OK {
                std::process::exit(i32::from(code));
            }
            Ok(())
        }
        Command::Report(args) => report::run(&args),
        Command::Releases { day, source } => {
            retrieve::releases(open_cache(cli.cache_dir.as_deref())?, day, source).await
        }
        Command::Trace {
            aircraft,
            day,
            source,
            no_fallback,
            force_fallback,
            out,
        } => {
            let fallback = match (no_fallback, force_fallback) {
                (true, _) => FallbackPolicy::Never,
                (_, true) => FallbackPolicy::Always,
                _ => FallbackPolicy::Auto,
            };
            let cache = open_cache(cli.cache_dir.as_deref())?;
            retrieve::trace(cache, &aircraft, day, source, fallback, out).await
        }
        Command::Db(DbCommand::Update { force }) => {
            let cache = open_cache(cli.cache_dir.as_deref())?;
            let opts = DbOptions {
                force,
                ..Default::default()
            };
            let (status, meta) = ensure_aircraft_db(&cache, &alg_core::http::client()?, &opts)
                .await
                .context("updating the aircraft DB")?;
            print_db_status(&status);
            println!(
                "{} ({} bytes, sha256 {})",
                cache.aircraft_db().display(),
                meta.bytes,
                meta.sha256
            );
            Ok(())
        }
        Command::Cache(CacheCommand::Path) => {
            let cache = open_cache(cli.cache_dir.as_deref())?;
            println!("{}", cache.root().display());
            Ok(())
        }
        Command::Dev(cmd) => dev::run(cmd, open_cache(cli.cache_dir.as_deref())?).await,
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

fn print_db_status(status: &DbStatus) {
    match status {
        DbStatus::Fresh => eprintln!("aircraft DB: cached copy is recent"),
        DbStatus::NotModified => eprintln!("aircraft DB: cached copy is current (not modified)"),
        DbStatus::Downloaded => eprintln!("aircraft DB: downloaded"),
        DbStatus::Stale(err) => {
            eprintln!("warning: aircraft DB could not be refreshed, using the cached copy: {err}")
        }
    }
}

/// Loads the aircraft DB, refreshing it first unless `offline`. A missing DB is not
/// an error: N-numbers and hex input resolve without it.
async fn load_db(cache: &alg_core::cache::Cache, offline: bool) -> Option<AircraftDb> {
    if offline {
        cached_meta(cache)?;
    } else {
        let client = alg_core::http::client().ok()?;
        match ensure_aircraft_db(cache, &client, &DbOptions::default()).await {
            Ok((status, _)) => {
                if !matches!(status, DbStatus::Fresh) {
                    print_db_status(&status);
                }
            }
            Err(e) => {
                eprintln!("warning: no aircraft DB: {e}");
                return None;
            }
        }
    }
    match AircraftDb::load(&cache.aircraft_db()) {
        Ok(db) => Some(db),
        Err(e) => {
            eprintln!("warning: aircraft DB unreadable: {e}");
            None
        }
    }
}

async fn resolve(
    cache: &alg_core::cache::Cache,
    input: &str,
    as_hex: bool,
    as_reg: bool,
    offline: bool,
) -> anyhow::Result<()> {
    let db = load_db(cache, offline).await;
    let db = db.as_ref();
    let r = if as_hex {
        aircraft::resolve_hex(input, db)
    } else if as_reg {
        aircraft::resolve_registration(input, db)
    } else {
        aircraft::resolve(input, db)
    }?;
    let by = match r.by {
        ResolvedBy::HexInput => "hex input",
        ResolvedBy::NNumber => "US N-number",
        ResolvedBy::Database => "aircraft DB",
    };
    println!("hex:    {}  ({by})", r.hex);
    match &r.record {
        Some(rec) => {
            let f = |v: &Option<String>| v.clone().unwrap_or_else(|| "-".into());
            println!("reg:    {}", f(&rec.registration));
            println!("type:   {}", f(&rec.type_code));
            println!("desc:   {}", f(&rec.description));
            println!("year:   {}", f(&rec.year));
            println!("owner:  {}", f(&rec.owner));
            let flags: Vec<&str> = [
                (rec.flags.military, "military"),
                (rec.flags.interesting, "interesting"),
                (rec.flags.pia, "PIA"),
                (rec.flags.ladd, "LADD"),
            ]
            .into_iter()
            .filter_map(|(on, name)| on.then_some(name))
            .collect();
            if !flags.is_empty() {
                println!("flags:  {}", flags.join(", "));
            }
        }
        None if db.is_some() => println!("(not in the aircraft DB)"),
        None => println!("(no aircraft DB available)"),
    }
    Ok(())
}
