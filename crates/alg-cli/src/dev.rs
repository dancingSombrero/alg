//! Development helpers: rebuild uncommitted fixture data into the cache from the
//! recipes committed under `fixtures/`.

use std::collections::HashSet;
use std::io::Read;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use alg_core::cache::{Cache, sha256_hex, write_atomic};
use anyhow::{Context, bail};
use clap::Subcommand;
use serde::{Deserialize, Serialize};

const USER_AGENT: &str = concat!("alg/", env!("CARGO_PKG_VERSION"), " (ADS-B Log Generator)");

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

fn default_recipe() -> &'static str {
    concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/aircraft-db-slice.recipe.json"
    )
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

#[derive(Serialize, Deserialize)]
struct DbMeta {
    url: String,
    fetched_at_unix: u64,
    sha256: String,
    bytes: u64,
    etag: Option<String>,
    last_modified: Option<String>,
}

#[derive(Serialize)]
struct SliceMeta<'a> {
    recipe: String,
    source_sha256: &'a str,
    matches_original: bool,
    rows: usize,
    missing_icao: Vec<String>,
}

pub fn run(cmd: DevCommand, cache: Cache) -> anyhow::Result<()> {
    match cmd {
        DevCommand::AircraftDbSlice { recipe, refresh } => {
            aircraft_db_slice(&cache, &recipe, refresh)
        }
    }
}

fn aircraft_db_slice(cache: &Cache, recipe_path: &PathBuf, refresh: bool) -> anyhow::Result<()> {
    let recipe: Recipe = serde_json::from_slice(
        &std::fs::read(recipe_path)
            .with_context(|| format!("reading {}", recipe_path.display()))?,
    )
    .with_context(|| format!("parsing {}", recipe_path.display()))?;

    let db_path = cache.aircraft_db();
    if refresh || !db_path.exists() {
        eprintln!("downloading {}", recipe.source.url);
        download_db(cache, &recipe.source.url)?;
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

fn download_db(cache: &Cache, url: &str) -> anyhow::Result<()> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .user_agent(USER_AGENT)
        .timeout_global(Some(std::time::Duration::from_secs(300)))
        .build()
        .into();
    let mut resp = agent
        .get(url)
        .call()
        .with_context(|| format!("GET {url}"))?;
    let header = |name: &str| {
        resp.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let (etag, last_modified) = (header("etag"), header("last-modified"));
    let mut body = Vec::new();
    resp.body_mut().as_reader().read_to_end(&mut body)?;
    if !body.starts_with(&[0x1f, 0x8b]) {
        bail!("{url}: response is not gzip");
    }
    write_atomic(&cache.aircraft_db(), &body)?;
    let meta = DbMeta {
        url: url.to_owned(),
        fetched_at_unix: SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
        sha256: sha256_hex(&body),
        bytes: body.len() as u64,
        etag,
        last_modified,
    };
    write_atomic(
        &cache.aircraft_db_meta(),
        &serde_json::to_vec_pretty(&meta)?,
    )?;
    Ok(())
}
