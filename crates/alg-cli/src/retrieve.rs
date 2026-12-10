//! `alg releases` and `alg trace`: run retrieval for one UTC day by hand. The full
//! `alg fetch` (windows, analysis, export) comes in P2 `p2/cli-fetch`.

use std::path::PathBuf;

use alg_core::aircraft::{self, AircraftDb, ResolveError};
use alg_core::cache::Cache;
use alg_core::progress::{Progress, Reporter};
use alg_core::retrieval::{
    FallbackPolicy, RetrievalConfig, Retriever, Source, SourceChoice, TraceOutcome,
};
use alg_core::trace::Trace;
use anyhow::Context;
use jiff::civil::Date;

/// Parses `best`, `merge`, or a source name.
pub fn parse_choice(s: &str) -> anyhow::Result<SourceChoice> {
    Ok(match s {
        "best" => SourceChoice::Best,
        "merge" => SourceChoice::Merge,
        other => SourceChoice::Only(other.parse::<Source>()?),
    })
}

fn reporter() -> (Reporter, tokio::task::JoinHandle<()>) {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let printer = tokio::spawn(async move {
        while let Some(p) = rx.recv().await {
            match p {
                Progress::Stage {
                    day,
                    release,
                    stage,
                } => eprintln!(
                    "[{day}] {stage:?}{}",
                    release.map(|r| format!(" {r}")).unwrap_or_default()
                ),
                Progress::Transfer {
                    release,
                    requests,
                    bytes,
                    ..
                } => eprintln!(
                    "        {release}: {requests} requests, {:.1} MB",
                    bytes as f64 / 1e6
                ),
                Progress::Warning { day, message } => match day {
                    Some(d) => eprintln!("warning [{d}]: {message}"),
                    None => eprintln!("warning: {message}"),
                },
            }
        }
    });
    (Reporter::new(tx), printer)
}

/// `alg releases <day>`: what the repositories list for a day, and the pick.
pub async fn releases(cache: Cache, day: Date, choice: SourceChoice) -> anyhow::Result<()> {
    let r = Retriever::new(cache, RetrievalConfig::default())?;
    let none = Reporter::none();
    let mut all = r.listed(day, &none).await?;
    all.sort_by(|a, b| a.tag.cmp(&b.tag));
    for rel in &all {
        println!(
            "{}  {:>6} MB  ({})",
            rel.tag,
            rel.approx_bytes / 1_000_000,
            rel.repo()
        );
    }
    let picked = alg_core::retrieval::releases::select(&all, day, choice)?;
    for rel in picked {
        println!("selected: {}", rel.tag);
    }
    Ok(())
}

/// `alg trace <aircraft> --day <day>`: extract the aircraft's trace for one day
/// into the cache, optionally copying it to `out`.
pub async fn trace(
    cache: Cache,
    input: &str,
    day: Date,
    choice: SourceChoice,
    fallback: FallbackPolicy,
    out: Option<PathBuf>,
) -> anyhow::Result<()> {
    // N-numbers and hex addresses resolve without the aircraft DB.
    let res = match aircraft::resolve(input, None) {
        Err(ResolveError::NoDatabase(_)) => {
            alg_core::aircraft::ensure_aircraft_db(
                &cache,
                &alg_core::http::client()?,
                &Default::default(),
            )
            .await?;
            let db = AircraftDb::load(&cache.aircraft_db())?;
            aircraft::resolve(input, Some(&db))?
        }
        r => r?,
    };
    eprintln!("{input} -> {}", res.hex);

    let cfg = RetrievalConfig {
        fallback,
        ..Default::default()
    };
    let r = Retriever::new(cache, cfg)?;
    let (progress, printer) = reporter();
    let releases = r.releases_for(day, choice, &progress).await?;
    let mut fetched = Vec::new();
    for rel in &releases {
        fetched.push(r.fetch_trace(rel, res.hex, &progress).await?);
    }
    drop(progress);
    printer.await?;

    for f in fetched {
        match &f.outcome {
            TraceOutcome::Absent => println!("{}: no trace for {}", f.release.tag, res.hex),
            TraceOutcome::Found {
                path,
                sha256,
                bytes,
            } => {
                let data = std::fs::read(path)?;
                let t = Trace::from_bytes(&data)?;
                let legs = t.points.iter().filter(|p| p.is_new_leg()).count();
                println!(
                    "{}: {} points, {legs} leg starts, {bytes} bytes, sha256 {sha256}{}",
                    f.release.tag,
                    t.points.len(),
                    if f.fallback_used {
                        " (full-download fallback)"
                    } else {
                        ""
                    }
                );
                println!("  {}", path.display());
                if let Some(w) = res.check_trace(&t).warning() {
                    println!("  warning: {w}");
                }
                if let Some(dir) = &out {
                    std::fs::create_dir_all(dir)?;
                    let dest = dir.join(format!("{day}_{}_{}.json.gz", f.release.source, res.hex));
                    std::fs::copy(path, &dest)
                        .with_context(|| format!("writing {}", dest.display()))?;
                    println!("  copied to {}", dest.display());
                }
            }
        }
    }
    Ok(())
}
