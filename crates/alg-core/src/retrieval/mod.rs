//! Retrieval of one aircraft's trace for one UTC day from the adsb.lol
//! `globe_history` releases, fetching only the needed tar bucket by HTTP Range
//! requests. See DESIGN.md, "Archival data retrieval".
//!
//! [`Retriever::releases_for`] picks the release(s) for a day; [`Retriever::fetch_trace`]
//! extracts `trace_full_<hex>.json` from one release into the cache:
//!
//! 1. the trace cache (`traces/<day>/<tag>/<hex>.json.gz`), if it has it;
//! 2. the per-day index (`index/<day>/<tag>.json`): a walked bucket answers "absent"
//!    with no request, or "present" with one range request;
//! 3. otherwise probe, bisect and walk ([`locate`]), updating the index;
//! 4. if probing fails on the archive's layout, stream the release ([`fallback`]).

pub mod archive;
pub mod fallback;
pub mod index;
pub mod locate;
pub mod net;
pub mod releases;
pub mod tar;

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use jiff::civil::Date;
use reqwest::StatusCode;
use reqwest::header::{ETAG, IF_NONE_MATCH};
use serde::{Deserialize, Serialize};

use crate::aircraft::Hex;
use crate::cache::{Cache, sha256_hex, write_atomic};
use crate::progress::{Progress, Reporter, Stage};
use crate::trace::Trace;
use crate::{Error, Result};
use archive::Archive;
use index::DayIndex;
use locate::{Locator, ProbeConfig};
use net::{Net, RetryPolicy};
pub use releases::{FIRST_DAY, Release, Source, SourceChoice};

/// Base URLs, replaceable for tests.
#[derive(Debug, Clone)]
pub struct Endpoints {
    /// Release downloads: `<github>/<owner>/<repo>/releases/download/<tag>/<asset>`.
    pub github: String,
    /// Raw files: `<raw>/<owner>/<repo>/main/RELEASES.md`.
    pub raw: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            github: "https://github.com".into(),
            raw: "https://raw.githubusercontent.com".into(),
        }
    }
}

impl Endpoints {
    pub fn releases_md(&self, year: i16) -> String {
        format!("{}/adsblol/globe_history_{year}/main/RELEASES.md", self.raw)
    }
}

/// Whether the full-download fallback may be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FallbackPolicy {
    /// When probing fails on the archive's layout.
    #[default]
    Auto,
    Never,
    /// Always stream; skips probing (for tests and diagnosis).
    Always,
}

/// Retrieval settings.
#[derive(Debug, Clone)]
pub struct RetrievalConfig {
    /// Requests in flight (DESIGN: 4–8).
    pub concurrency: usize,
    pub retry: RetryPolicy,
    pub probe: ProbeConfig,
    pub fallback: FallbackPolicy,
    pub endpoints: Endpoints,
    /// A cached `RELEASES.md` that lacks the wanted day is fetched again only if it
    /// is at least this old.
    pub releases_min_age_secs: u64,
}

impl Default for RetrievalConfig {
    fn default() -> Self {
        Self {
            concurrency: 6,
            retry: RetryPolicy::default(),
            probe: ProbeConfig::default(),
            fallback: FallbackPolicy::Auto,
            endpoints: Endpoints::default(),
            releases_min_age_secs: 3600,
        }
    }
}

/// What [`Retriever::fetch_trace`] found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum TraceOutcome {
    /// The trace, cached byte-for-byte as published.
    Found {
        path: PathBuf,
        sha256: String,
        bytes: u64,
    },
    /// The release has no trace for this address (it was not seen that day).
    Absent,
}

/// The result of fetching one aircraft's trace from one release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TraceFetch {
    pub release: Release,
    /// Download URLs of the release's parts (for the manifest). Empty when the
    /// answer came from the cache and the parts were never recorded.
    pub asset_urls: Vec<String>,
    pub outcome: TraceOutcome,
    /// The full-download fallback was used (an amber warning).
    pub fallback_used: bool,
    /// Requests and bytes spent on this fetch (approximate when fetches run
    /// concurrently on one retriever).
    pub requests: u64,
    pub bytes: u64,
}

/// Provenance of a cached `RELEASES.md`.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct ListMeta {
    url: String,
    fetched_at_unix: u64,
    etag: Option<String>,
    /// The repository does not exist (yet): 404.
    missing: bool,
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn day_start_unix(day: Date) -> u64 {
    jiff::tz::TimeZone::UTC
        .to_timestamp(day.at(0, 0, 0, 0))
        .map(|t| t.as_second().max(0) as u64)
        .unwrap_or(0)
}

/// Retrieval over one cache and one HTTP client. Cheap to share by reference.
#[derive(Debug)]
pub struct Retriever {
    cache: Cache,
    net: Net,
    cfg: RetrievalConfig,
}

impl Retriever {
    pub fn new(cache: Cache, cfg: RetrievalConfig) -> Result<Self> {
        let net = Net::new(cfg.concurrency, cfg.retry.clone())?;
        Ok(Self { cache, net, cfg })
    }

    pub fn cache(&self) -> &Cache {
        &self.cache
    }

    /// Requests and bytes so far, over everything this retriever did.
    pub fn transferred(&self) -> (u64, u64) {
        self.net.counters.snapshot()
    }

    /// The releases one repository lists, from the cache, refreshed when it lacks
    /// `day` and might have gained it since.
    async fn list(
        &self,
        year: i16,
        day: Date,
        now: u64,
        progress: &Reporter,
    ) -> Result<Vec<Release>> {
        let md_path = self.cache.releases_list(year);
        let meta_path = self.cache.releases_list_meta(year);
        let meta: Option<ListMeta> = std::fs::read(&meta_path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
        let cached = std::fs::read_to_string(&md_path).ok();
        let parsed = |text: &str| releases::parse_releases_md(text, year);

        if let (Some(m), Some(text)) = (&meta, &cached) {
            let list = if m.missing { Vec::new() } else { parsed(text) };
            let has_day = list.iter().any(|r| r.day == day);
            // A day can only be added after it ends; two weeks on, the list is
            // taken as final for it.
            let could_change = m.fetched_at_unix < day_start_unix(day) + 14 * 86_400;
            let old_enough =
                now.saturating_sub(m.fetched_at_unix) >= self.cfg.releases_min_age_secs;
            if has_day || !could_change || !old_enough {
                return Ok(list);
            }
        }

        let url = self.cfg.endpoints.releases_md(year);
        let etag = meta
            .as_ref()
            .filter(|_| cached.is_some())
            .and_then(|m| m.etag.clone());
        let result = self
            .net
            .fetch(
                |c| {
                    let r = c.get(&url);
                    match &etag {
                        Some(e) => r.header(IF_NONE_MATCH, e),
                        None => r,
                    }
                },
                true,
            )
            .await;
        // The error itself is passed on, so that `Error::explain` knows its kind.
        let fallback = |err: Error| -> Result<Vec<Release>> {
            match (&meta, &cached) {
                (Some(m), Some(text)) => {
                    progress.warning(Some(day), format!("{err}; using the cached release list"));
                    Ok(if m.missing { Vec::new() } else { parsed(text) })
                }
                _ => Err(err),
            }
        };
        let f = match result {
            Ok(f) => f,
            Err(e) => return fallback(e),
        };
        let (text, missing, etag) = match f.status {
            StatusCode::NOT_MODIFIED => match (&cached, &meta) {
                (Some(t), Some(m)) => (t.clone(), m.missing, m.etag.clone()),
                _ => return fallback(Error::Http { url, status: 304 }),
            },
            StatusCode::NOT_FOUND => (String::new(), true, None),
            s if s.is_success() => (
                String::from_utf8_lossy(&f.body).into_owned(),
                false,
                f.headers
                    .get(ETAG)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned),
            ),
            s => {
                let status = s.as_u16();
                return fallback(Error::Http { url, status });
            }
        };
        write_atomic(&md_path, text.as_bytes())?;
        let m = ListMeta {
            url,
            fetched_at_unix: now,
            etag,
            missing,
        };
        write_atomic(&meta_path, &serde_json::to_vec_pretty(&m)?)?;
        Ok(if missing { Vec::new() } else { parsed(&text) })
    }

    /// Every release listed for `day`, across the repositories that may list it.
    pub async fn listed(&self, day: Date, progress: &Reporter) -> Result<Vec<Release>> {
        self.listed_at(day, now_unix(), progress).await
    }

    async fn listed_at(&self, day: Date, now: u64, progress: &Reporter) -> Result<Vec<Release>> {
        if day < FIRST_DAY {
            return Err(Error::NoRelease {
                day,
                detail: format!("the archive starts on {FIRST_DAY}"),
            });
        }
        let mut all = Vec::new();
        for year in releases::candidate_repo_years(day) {
            all.extend(
                self.list(year, day, now, progress)
                    .await?
                    .into_iter()
                    .filter(|r| r.day == day),
            );
        }
        Ok(all)
    }

    /// The release(s) to use for `day`.
    pub async fn releases_for(
        &self,
        day: Date,
        choice: SourceChoice,
        progress: &Reporter,
    ) -> Result<Vec<Release>> {
        progress.stage(day, None, Stage::Resolving);
        let all = self.listed(day, progress).await?;
        releases::select(&all, day, choice)
    }

    /// Extracts `hex`'s trace from `release` into the cache.
    pub async fn fetch_trace(
        &self,
        release: &Release,
        hex: Hex,
        progress: &Reporter,
    ) -> Result<TraceFetch> {
        let (r0, b0) = self.transferred();
        let mut out = self.fetch_inner(release, hex, progress).await?;
        let (r1, b1) = self.transferred();
        out.requests = r1 - r0;
        out.bytes = b1 - b0;
        progress.send(Progress::Transfer {
            day: release.day,
            release: release.tag.clone(),
            requests: out.requests,
            bytes: out.bytes,
        });
        progress.stage(release.day, Some(&release.tag), Stage::Done);
        Ok(out)
    }

    fn urls_from(&self, release: &Release, index: Option<&DayIndex>) -> Vec<String> {
        index
            .map(|i| {
                i.parts
                    .iter()
                    .map(|p| Archive::asset_url(&self.cfg.endpoints, release, &p.name))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn found(&self, path: PathBuf, data: &[u8]) -> TraceOutcome {
        TraceOutcome::Found {
            path,
            sha256: sha256_hex(data),
            bytes: data.len() as u64,
        }
    }

    async fn fetch_inner(
        &self,
        release: &Release,
        hex: Hex,
        progress: &Reporter,
    ) -> Result<TraceFetch> {
        let day = release.day;
        let day_s = day.to_string();
        let tag = release.tag.as_str();
        let want = hex.to_string();
        let target = hex.bucket();
        let trace_path = self.cache.trace(&day_s, tag, &want)?;
        // For retention only, so a failure here does not matter.
        let _ = self.cache.mark_used(day);
        let cached_index = DayIndex::load(&self.cache, day, tag)?;
        let result = |urls, outcome, fallback_used| TraceFetch {
            release: release.clone(),
            asset_urls: urls,
            outcome,
            fallback_used,
            requests: 0,
            bytes: 0,
        };

        // 1. The trace cache.
        if let Ok(data) = std::fs::read(&trace_path) {
            let urls = self.urls_from(release, cached_index.as_ref());
            return Ok(result(urls, self.found(trace_path, &data), false));
        }
        // 2. A walked bucket in the index.
        if let Some(i) = &cached_index {
            if let Some(b) = i.buckets.get(&target) {
                if !b.members.contains_key(&want) {
                    let urls = self.urls_from(release, Some(i));
                    return Ok(result(urls, TraceOutcome::Absent, false));
                }
            }
        }

        // 3. Open the release; an index for other assets is discarded.
        progress.stage(day, Some(tag), Stage::Opening);
        let known: Option<Vec<String>> = cached_index
            .as_ref()
            .map(|i| i.parts.iter().map(|p| p.name.clone()).collect());
        let archive =
            match Archive::open(&self.net, &self.cfg.endpoints, release, known.as_deref()).await {
                Err(Error::AssetChanged(msg)) => {
                    progress.warning(Some(day), format!("{msg}; rebuilding the index"));
                    Archive::open(&self.net, &self.cfg.endpoints, release, None).await?
                }
                r => r?,
            };
        let mut index = match cached_index {
            Some(i) if i.parts == archive.parts() => i,
            _ => DayIndex::new(tag, archive.parts(), archive.len()),
        };
        let urls = archive.urls();

        let located = self
            .locate(&archive, &mut index, &target, &want, day, tag, progress)
            .await;
        let (data, fallback_used) = match located {
            Ok(d) => (d, false),
            Err(Error::Layout(why)) if self.cfg.fallback != FallbackPolicy::Never => {
                progress.warning(
                    Some(day),
                    format!("{tag}: probing failed ({why}); streaming the full release"),
                );
                progress.stage(day, Some(tag), Stage::Fallback);
                let (d, bucket) = fallback::stream_extract(&archive, &target, &want).await?;
                if let Some(b) = bucket {
                    index.buckets.insert(target.clone(), b);
                    index.save(&self.cache, day)?;
                }
                (d, true)
            }
            Err(e) => return Err(e),
        };

        let outcome = match data {
            Some(d) => {
                // Check the member parses before caching it.
                let t = Trace::from_bytes(&d)?;
                if !t.icao.eq_ignore_ascii_case(&want) {
                    return Err(Error::Trace(format!(
                        "{tag}: member for {want} holds a trace for {}",
                        t.icao
                    )));
                }
                write_atomic(&trace_path, &d)?;
                self.found(trace_path, &d)
            }
            None => TraceOutcome::Absent,
        };
        Ok(result(urls, outcome, fallback_used))
    }

    #[allow(clippy::too_many_arguments)]
    async fn locate(
        &self,
        archive: &Archive,
        index: &mut DayIndex,
        target: &str,
        want: &str,
        day: Date,
        tag: &str,
        progress: &Reporter,
    ) -> Result<Option<Vec<u8>>> {
        let loc = Locator {
            archive,
            cfg: &self.cfg.probe,
        };
        if let Some(b) = index.buckets.get(target) {
            progress.stage(day, Some(tag), Stage::Fetching);
            return match b.members.get(want) {
                Some(&(off, size)) => Ok(Some(archive.read(off, size).await?)),
                None => Ok(None),
            };
        }
        if self.cfg.fallback == FallbackPolicy::Always {
            return Err(Error::Layout("fallback forced".into()));
        }
        if index.probes.is_empty() {
            progress.stage(day, Some(tag), Stage::Indexing);
            loc.coarse(index).await?;
            index.save(&self.cache, day)?;
        }
        progress.stage(day, Some(tag), Stage::Locating);
        let found = loc.find(index, target).await;
        index.save(&self.cache, day)?;
        found?;
        let (lo, hi) = loc.bounds(index, target).await?;
        progress.stage(day, Some(tag), Stage::Fetching);
        let data = loc.walk(index, target, lo, hi, want).await?;
        index.save(&self.cache, day)?;
        Ok(data)
    }
}

#[cfg(test)]
mod tests;
