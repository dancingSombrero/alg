//! Download of the aircraft DB into the cache (`db/aircraft.csv.gz` + `db/aircraft.json`).
//!
//! The copy is used as is for 24 hours after it was last checked. After that it is
//! revalidated with a conditional GET (`If-None-Match` / `If-Modified-Since`); a
//! `304` only updates the check time. If revalidation fails and a copy exists, the
//! stale copy is used and the failure is reported, so an offline machine still
//! resolves registrations.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use reqwest::header::{ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED};
use serde::{Deserialize, Serialize};

use crate::cache::{Cache, sha256_hex, write_atomic};
use crate::{Error, Result};

/// tar1090-db, branch `csv`.
pub const DB_URL: &str = "https://github.com/wiedehopf/tar1090-db/raw/csv/aircraft.csv.gz";
/// How long a downloaded copy is used before it is revalidated.
pub const DB_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// Provenance of the cached DB, stored as `db/aircraft.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DbMeta {
    pub url: String,
    /// When the current bytes were downloaded (Unix seconds).
    pub fetched_at_unix: u64,
    /// When the copy was last confirmed current (download or `304`). Absent in
    /// metadata written before revalidation existed; `fetched_at_unix` stands in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at_unix: Option<u64>,
    pub sha256: String,
    pub bytes: u64,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

impl DbMeta {
    fn checked_at(&self) -> u64 {
        self.checked_at_unix.unwrap_or(self.fetched_at_unix)
    }
}

/// What [`ensure_aircraft_db`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbStatus {
    /// The cached copy is younger than the maximum age; no request was made.
    Fresh,
    /// The server confirmed the cached copy is current (`304`).
    NotModified,
    /// A new copy was downloaded.
    Downloaded,
    /// Revalidation failed; the older cached copy is used. Holds the failure.
    Stale(String),
}

/// Options for [`ensure_aircraft_db`].
#[derive(Debug, Clone)]
pub struct DbOptions {
    pub url: String,
    pub max_age: Duration,
    /// Revalidate even if the copy is younger than `max_age`.
    pub force: bool,
}

impl Default for DbOptions {
    fn default() -> Self {
        Self {
            url: DB_URL.to_owned(),
            max_age: DB_MAX_AGE,
            force: false,
        }
    }
}

/// Reads the cached DB's metadata, if the DB and its metadata are both present and
/// consistent (the file size matches what was recorded).
pub fn cached_meta(cache: &Cache) -> Option<DbMeta> {
    let meta: DbMeta =
        serde_json::from_slice(&std::fs::read(cache.aircraft_db_meta()).ok()?).ok()?;
    let len = std::fs::metadata(cache.aircraft_db()).ok()?.len();
    (len == meta.bytes).then_some(meta)
}

/// Makes sure the cache holds a usable aircraft DB, downloading or revalidating it
/// as needed. Fails only when there is no usable copy at all.
pub async fn ensure_aircraft_db(
    cache: &Cache,
    client: &reqwest::Client,
    opts: &DbOptions,
) -> Result<(DbStatus, DbMeta)> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    ensure_at(cache, client, opts, now).await
}

async fn ensure_at(
    cache: &Cache,
    client: &reqwest::Client,
    opts: &DbOptions,
    now: u64,
) -> Result<(DbStatus, DbMeta)> {
    // A copy from another URL is still usable as a fallback, but is not revalidated.
    let existing = cached_meta(cache);
    let same_source = existing.as_ref().filter(|m| m.url == opts.url);
    if let Some(m) = same_source {
        if !opts.force && now.saturating_sub(m.checked_at()) < opts.max_age.as_secs() {
            return Ok((DbStatus::Fresh, m.clone()));
        }
    }

    let mut req = client.get(&opts.url);
    if let Some(m) = same_source {
        if let Some(etag) = &m.etag {
            req = req.header(IF_NONE_MATCH, etag);
        }
        if let Some(lm) = &m.last_modified {
            req = req.header(IF_MODIFIED_SINCE, lm);
        }
    }

    let fallback = |err: String| match &existing {
        Some(m) => Ok((DbStatus::Stale(err), m.clone())),
        None => Err(Error::AircraftDb(err)),
    };

    let resp = match req.send().await {
        Ok(r) => r,
        Err(e) => return fallback(format!("GET {}: {e}", opts.url)),
    };
    let status = resp.status();
    if status == StatusCode::NOT_MODIFIED {
        if let Some(m) = same_source {
            let mut m = m.clone();
            m.checked_at_unix = Some(now);
            write_atomic(&cache.aircraft_db_meta(), &serde_json::to_vec_pretty(&m)?)?;
            return Ok((DbStatus::NotModified, m));
        }
        return fallback(format!("GET {}: unexpected 304", opts.url));
    }
    if !status.is_success() {
        return fallback(format!("GET {}: HTTP {status}", opts.url));
    }
    let header = |name| {
        resp.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let (etag, last_modified) = (header(ETAG), header(LAST_MODIFIED));
    let body = match resp.bytes().await {
        Ok(b) => b,
        Err(e) => return fallback(format!("GET {}: reading body: {e}", opts.url)),
    };
    if !body.starts_with(&[0x1f, 0x8b]) {
        return fallback(format!("GET {}: response is not gzip", opts.url));
    }
    // The data first, then the metadata that vouches for it: a crash in between
    // leaves metadata whose size no longer matches, which `cached_meta` rejects.
    write_atomic(&cache.aircraft_db(), &body)?;
    let meta = DbMeta {
        url: opts.url.clone(),
        fetched_at_unix: now,
        checked_at_unix: Some(now),
        sha256: sha256_hex(&body),
        bytes: body.len() as u64,
        etag,
        last_modified,
    };
    write_atomic(
        &cache.aircraft_db_meta(),
        &serde_json::to_vec_pretty(&meta)?,
    )?;
    Ok((DbStatus::Downloaded, meta))
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    const DAY: u64 = 24 * 60 * 60;

    fn gz(text: &str) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(text.as_bytes()).unwrap();
        e.finish().unwrap()
    }

    /// A one-route HTTP/1.1 server: answers 304 when `If-None-Match` carries the
    /// current ETag, else 200 with the body (or the configured error status).
    struct Server {
        url: String,
        requests: Arc<Mutex<Vec<String>>>,
        state: Arc<Mutex<(u16, String, Vec<u8>)>>, // (status, etag, body)
    }

    impl Server {
        async fn start(etag: &str, body: Vec<u8>) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/aircraft.csv.gz", listener.local_addr().unwrap());
            let requests = Arc::new(Mutex::new(Vec::new()));
            let state = Arc::new(Mutex::new((200, etag.to_owned(), body)));
            let (reqs, st) = (requests.clone(), state.clone());
            tokio::spawn(async move {
                loop {
                    let Ok((mut sock, _)) = listener.accept().await else {
                        return;
                    };
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 1024];
                    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                        match sock.read(&mut chunk).await {
                            Ok(0) | Err(_) => break,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        }
                    }
                    let head = String::from_utf8_lossy(&buf).to_ascii_lowercase();
                    reqs.lock().unwrap().push(head.clone());
                    let (status, etag, body) = st.lock().unwrap().clone();
                    let inm = format!("if-none-match: {}", etag.to_ascii_lowercase());
                    let resp = if status != 200 {
                        format!("HTTP/1.1 {status} Err\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
                            .into_bytes()
                    } else if head.contains(&inm) {
                        format!(
                            "HTTP/1.1 304 Not Modified\r\netag: {etag}\r\nconnection: close\r\n\r\n"
                        )
                        .into_bytes()
                    } else {
                        let mut r = format!(
                            "HTTP/1.1 200 OK\r\netag: {etag}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                            body.len()
                        )
                        .into_bytes();
                        r.extend_from_slice(&body);
                        r
                    };
                    let _ = sock.write_all(&resp).await;
                    let _ = sock.shutdown().await;
                }
            });
            Self {
                url,
                requests,
                state,
            }
        }

        fn requests(&self) -> Vec<String> {
            self.requests.lock().unwrap().clone()
        }
    }

    fn opts(url: &str) -> DbOptions {
        DbOptions {
            url: url.to_owned(),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn downloads_then_fresh_then_revalidates() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path()).unwrap();
        let client = crate::http::client().unwrap();
        let body = gz("A4417D;N3731T;B738;00;BOEING 737-800;;;\n");
        let srv = Server::start("W/\"v1\"", body.clone()).await;
        let o = opts(&srv.url);
        let t0 = 1_800_000_000;

        let (st, meta) = ensure_at(&cache, &client, &o, t0).await.unwrap();
        assert_eq!(st, DbStatus::Downloaded);
        assert_eq!(meta.etag.as_deref(), Some("W/\"v1\""));
        assert_eq!(meta.sha256, sha256_hex(&body));
        assert_eq!(std::fs::read(cache.aircraft_db()).unwrap(), body);
        assert_eq!(cached_meta(&cache), Some(meta.clone()));
        assert!(!srv.requests()[0].contains("if-none-match"));

        // Within 24 h: no request.
        let (st, _) = ensure_at(&cache, &client, &o, t0 + DAY - 1).await.unwrap();
        assert_eq!(st, DbStatus::Fresh);
        assert_eq!(srv.requests().len(), 1);

        // After 24 h: conditional GET, 304, check time moves, fetch time does not.
        let (st, m) = ensure_at(&cache, &client, &o, t0 + DAY).await.unwrap();
        assert_eq!(st, DbStatus::NotModified);
        assert_eq!(m.fetched_at_unix, t0);
        assert_eq!(m.checked_at_unix, Some(t0 + DAY));
        assert!(srv.requests()[1].contains("if-none-match: w/\"v1\""));
        let (st, _) = ensure_at(&cache, &client, &o, t0 + DAY + 10).await.unwrap();
        assert_eq!(st, DbStatus::Fresh);

        // The DB changes upstream: a forced check downloads the new copy.
        let body2 = gz("A2A07D;N269AS;DV20;00;;2025;;\n");
        *srv.state.lock().unwrap() = (200, "W/\"v2\"".into(), body2.clone());
        let force = DbOptions { force: true, ..o };
        let (st, m) = ensure_at(&cache, &client, &force, t0 + DAY + 20)
            .await
            .unwrap();
        assert_eq!(st, DbStatus::Downloaded);
        assert_eq!(m.etag.as_deref(), Some("W/\"v2\""));
        assert_eq!(std::fs::read(cache.aircraft_db()).unwrap(), body2);
    }

    #[tokio::test]
    async fn stale_copy_is_used_when_the_server_fails() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path()).unwrap();
        let client = crate::http::client().unwrap();
        let srv = Server::start("\"e\"", gz("A4417D;N3731T;;;;;;\n")).await;
        let o = opts(&srv.url);
        ensure_at(&cache, &client, &o, 0).await.unwrap();

        srv.state.lock().unwrap().0 = 503;
        let (st, m) = ensure_at(&cache, &client, &o, 2 * DAY).await.unwrap();
        assert!(
            matches!(&st, DbStatus::Stale(e) if e.contains("503")),
            "{st:?}"
        );
        assert_eq!(m.fetched_at_unix, 0);
    }

    #[tokio::test]
    async fn fails_without_a_copy_and_rejects_non_gzip() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path()).unwrap();
        let client = crate::http::client().unwrap();
        let srv = Server::start("\"e\"", b"<html>not the db</html>".to_vec()).await;
        let err = ensure_at(&cache, &client, &opts(&srv.url), 0)
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("not gzip"), "{err}");
        assert!(!cache.aircraft_db().exists());

        // Nothing listening: a network error, and still no copy.
        let dead = "http://127.0.0.1:9/aircraft.csv.gz";
        assert!(ensure_at(&cache, &client, &opts(dead), 0).await.is_err());
    }

    #[tokio::test]
    async fn inconsistent_metadata_forces_a_download() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path()).unwrap();
        let client = crate::http::client().unwrap();
        let srv = Server::start("\"e\"", gz("A4417D;N3731T;;;;;;\n")).await;
        let o = opts(&srv.url);
        ensure_at(&cache, &client, &o, 0).await.unwrap();
        // Simulate a crash between writing the data and its metadata.
        std::fs::write(cache.aircraft_db(), b"\x1f\x8btruncated").unwrap();
        assert!(cached_meta(&cache).is_none());
        let (st, _) = ensure_at(&cache, &client, &o, 1).await.unwrap();
        assert_eq!(st, DbStatus::Downloaded);
    }

    /// Live: downloads the real DB into a temporary cache, then revalidates it.
    #[tokio::test]
    #[ignore = "network: downloads ~9 MB from GitHub"]
    async fn live_download_and_revalidate() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path()).unwrap();
        let client = crate::http::client().unwrap();
        let (st, meta) = ensure_aircraft_db(&cache, &client, &DbOptions::default())
            .await
            .unwrap();
        assert_eq!(st, DbStatus::Downloaded);
        assert!(meta.bytes > 1_000_000, "{meta:?}");
        let force = DbOptions {
            force: true,
            ..Default::default()
        };
        let (st, _) = ensure_aircraft_db(&cache, &client, &force).await.unwrap();
        assert!(
            matches!(st, DbStatus::NotModified | DbStatus::Downloaded),
            "{st:?}"
        );
        let db = crate::aircraft::AircraftDb::load(&cache.aircraft_db()).unwrap();
        assert!(db.len() > 100_000);
        let r = db.get("a4417d".parse().unwrap()).unwrap();
        assert_eq!(r.registration.as_deref(), Some("N3731T"));
    }
}
