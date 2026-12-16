//! Development helpers: rebuild uncommitted fixture data into the cache from the
//! recipes committed under `fixtures/`.

use std::collections::HashSet;
use std::io::Read;
use std::path::PathBuf;

use alg_core::aircraft::{DbOptions, DbStatus, ensure_aircraft_db};
use alg_core::cache::{Cache, sha256_hex, write_atomic};
use anyhow::{Context, bail};
use clap::Subcommand;
use serde::{Deserialize, Serialize};

#[derive(Subcommand)]
pub enum DevCommand {
    /// Rebuild the aircraft DB test slice into <cache>/fixtures/ from its recipe.
    AircraftDbSlice {
        /// Recipe file.
        #[arg(long, default_value = default_recipe())]
        recipe: PathBuf,
        /// Download the aircraft DB again even if the cache has a copy.
        #[arg(long)]
        refresh: bool,
    },
}

/// From the repository root. Not an absolute path: that would put the
/// builder's folder into the released program.
fn default_recipe() -> &'static str {
    "fixtures/aircraft-db-slice.recipe.json"
}

#[derive(Deserialize)]
struct Recipe {
    source: Source,
    selection: Selection,
}

#[derive(Deserialize)]
struct Source {
    url: String,
    original_sha256: String,
}

#[derive(Deserialize)]
struct Selection {
    icao: Vec<String>,
}

#[derive(Serialize)]
struct SliceMeta<'a> {
    recipe: String,
    source_sha256: &'a str,
    matches_original: bool,
    rows: usize,
    missing_icao: Vec<String>,
}

pub async fn run(cmd: DevCommand, cache: Cache) -> anyhow::Result<()> {
    match cmd {
        DevCommand::AircraftDbSlice { recipe, refresh } => {
            aircraft_db_slice(&cache, &recipe, refresh).await
        }
    }
}

async fn aircraft_db_slice(
    cache: &Cache,
    recipe_path: &PathBuf,
    refresh: bool,
) -> anyhow::Result<()> {
    let recipe: Recipe = serde_json::from_slice(
        &std::fs::read(recipe_path)
            .with_context(|| format!("reading {}", recipe_path.display()))?,
    )
    .with_context(|| format!("parsing {}", recipe_path.display()))?;

    let db_path = cache.aircraft_db();
    if refresh || !db_path.exists() {
        eprintln!("downloading {}", recipe.source.url);
        let opts = DbOptions {
            url: recipe.source.url.clone(),
            force: true,
            ..Default::default()
        };
        let (status, _) = ensure_aircraft_db(cache, &alg_core::http::client()?, &opts).await?;
        if let DbStatus::Stale(err) = status {
            bail!("downloading the aircraft DB failed: {err}");
        }
    }
    let gz = std::fs::read(&db_path)?;
    let source_sha = sha256_hex(&gz);
    let mut csv = String::new();
    flate2::read::GzDecoder::new(&gz[..])
        .read_to_string(&mut csv)
        .context("decompressing aircraft DB")?;

    let wanted: HashSet<String> = recipe
        .selection
        .icao
        .iter()
        .map(|h| h.to_ascii_uppercase())
        .collect();
    let mut found = HashSet::new();
    let mut out = String::new();
    for line in csv.lines() {
        let icao = line.split(';').next().unwrap_or("").to_ascii_uppercase();
        if wanted.contains(&icao) && found.insert(icao) {
            out.push_str(line);
            out.push('\n');
        }
    }
    if found.is_empty() {
        bail!("no recipe rows found in the aircraft DB; has its format changed?");
    }
    let mut missing: Vec<String> = wanted.difference(&found).cloned().collect();
    missing.sort();

    let slice_path = cache.fixture("aircraft-db-slice.csv")?;
    write_atomic(&slice_path, out.as_bytes())?;
    let meta = SliceMeta {
        recipe: recipe_path.display().to_string(),
        source_sha256: &source_sha,
        matches_original: source_sha == recipe.source.original_sha256,
        rows: found.len(),
        missing_icao: missing.clone(),
    };
    write_atomic(
        &cache.fixture("aircraft-db-slice.json")?,
        &serde_json::to_vec_pretty(&meta)?,
    )?;

    println!("wrote {} ({} rows)", slice_path.display(), found.len());
    if meta.matches_original {
        println!("source matches the original download: the slice is an exact reproduction");
    } else {
        println!("source differs from the original download (the DB is updated daily)");
    }
    if !missing.is_empty() {
        println!("not in the current DB: {}", missing.join(", "));
    }
    Ok(())
}
