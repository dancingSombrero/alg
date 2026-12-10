//! A release's tar as one virtual file. Releases are a single `.tar` (2023, small
//! releases) or `.tar.aa`, `.tar.ab`, … split at 2,000,000,000 bytes; offsets
//! continue across the parts.
//!
//! `github.com/…/releases/download/…` answers with a 302 to a signed asset URL
//! that honours Range and expires after about an hour. Each part is resolved once
//! when the archive is opened and again when its signed URL is refused (401/403).

use std::sync::Mutex;

use reqwest::StatusCode;
use reqwest::header::{CONTENT_RANGE, ETAG, LOCATION, RANGE};
use serde::{Deserialize, Serialize};

use super::Endpoints;
use super::net::{Net, Streaming, redact};
use super::releases::Release;
use crate::{Error, Result};

/// One asset of a release, as recorded in the per-day index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartInfo {
    /// Asset file name, e.g. `v2026.12.08-planes-readsb-prod-0.tar.aa`.
    pub name: String,
    pub size: u64,
    /// The asset host's ETag: identifies the upload, so a replaced asset is noticed.
    pub etag: Option<String>,
}

#[derive(Debug)]
struct Part {
    info: PartInfo,
    start: u64,
    /// The stable `github.com` download URL.
    url: String,
    /// The current signed URL.
    signed: Mutex<String>,
}

/// An opened release.
#[derive(Debug)]
pub struct Archive {
    net: Net,
    parts: Vec<Part>,
    len: u64,
}

/// Single `.tar` releases stay below this size; larger ones are split.
const SPLIT_HINT: u64 = 1_900_000_000;

fn split_suffix(i: usize) -> String {
    let i = i as u8;
    format!(
        ".tar.{}{}",
        (b'a' + i / 26) as char,
        (b'a' + i % 26) as char
    )
}

/// Resolves a download URL to its signed URL. `None` if there is no such asset.
async fn resolve(net: &Net, url: &str) -> Result<Option<String>> {
    let f = net.fetch(|c| c.head(url), true).await?;
    match f.status {
        s if s.is_redirection() => {
            let loc = f
                .headers
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| Error::Retrieval(format!("{url}: redirect without a Location")))?;
            Ok(Some(loc.to_owned()))
        }
        StatusCode::NOT_FOUND => Ok(None),
        // Some hosts serve the asset directly.
        s if s.is_success() => Ok(Some(url.to_owned())),
        s => Err(Error::Http {
            url: url.to_owned(),
            status: s.as_u16(),
        }),
    }
}

/// Size and ETag of a signed asset, from a one-block range read.
async fn stat(net: &Net, signed: &str) -> Result<(u64, Option<String>)> {
    let f = net
        .fetch(|c| c.get(signed).header(RANGE, "bytes=0-511"), false)
        .await?;
    if f.status != StatusCode::PARTIAL_CONTENT {
        return Err(Error::Http {
            url: redact(signed).to_owned(),
            status: f.status.as_u16(),
        });
    }
    let total = f
        .headers
        .get(CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.rsplit('/').next())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .ok_or_else(|| Error::Retrieval(format!("{}: no Content-Range total", redact(signed))))?;
    let etag = f
        .headers
        .get(ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    Ok((total, etag))
}

impl Archive {
    /// The `github.com` download URL of an asset.
    pub fn asset_url(endpoints: &Endpoints, release: &Release, name: &str) -> String {
        format!(
            "{}/{}/releases/download/{}/{name}",
            endpoints.github,
            release.repo(),
            release.tag
        )
    }

    /// Opens a release. `known` lists asset names from an earlier run (the per-day
    /// index), which skips discovering which assets exist.
    pub async fn open(
        net: &Net,
        endpoints: &Endpoints,
        release: &Release,
        known: Option<&[String]>,
    ) -> Result<Self> {
        let mut found: Vec<(String, String, String)> = Vec::new(); // (name, url, signed)
        let try_name = |name: String| async move {
            let url = Self::asset_url(endpoints, release, &name);
            Ok::<_, Error>(resolve(net, &url).await?.map(|s| (name, url, s)))
        };
        match known {
            Some(names) if !names.is_empty() => {
                for name in names {
                    let got = try_name(name.clone()).await?.ok_or_else(|| {
                        Error::AssetChanged(format!("{name} is no longer published"))
                    })?;
                    found.push(got);
                }
            }
            _ => {
                let single = format!("{}.tar", release.tag);
                let single_first = release.approx_bytes < SPLIT_HINT;
                if single_first {
                    if let Some(p) = try_name(single.clone()).await? {
                        found.push(p);
                    }
                }
                if found.is_empty() {
                    for i in 0..26 * 26 {
                        match try_name(format!("{}{}", release.tag, split_suffix(i))).await? {
                            Some(p) => found.push(p),
                            None => break,
                        }
                    }
                }
                if found.is_empty() && !single_first {
                    if let Some(p) = try_name(single).await? {
                        found.push(p);
                    }
                }
            }
        }
        if found.is_empty() {
            return Err(Error::NoRelease {
                day: release.day,
                detail: format!("{} has no .tar assets", release.tag),
            });
        }
        let mut parts = Vec::new();
        let mut start = 0;
        for (name, url, signed) in found {
            let (size, etag) = stat(net, &signed).await?;
            parts.push(Part {
                info: PartInfo { name, size, etag },
                start,
                url,
                signed: Mutex::new(signed),
            });
            start += size;
        }
        Ok(Self {
            net: net.clone(),
            parts,
            len: start,
        })
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn parts(&self) -> Vec<PartInfo> {
        self.parts.iter().map(|p| p.info.clone()).collect()
    }

    /// The stable download URLs of the parts, in order.
    pub fn urls(&self) -> Vec<String> {
        self.parts.iter().map(|p| p.url.clone()).collect()
    }

    async fn reresolve(&self, p: &Part) -> Result<String> {
        let s = resolve(&self.net, &p.url).await?.ok_or_else(|| {
            Error::AssetChanged(format!("{} is no longer published", p.info.name))
        })?;
        *p.signed.lock().expect("not poisoned") = s.clone();
        Ok(s)
    }

    async fn read_part(&self, p: &Part, a: u64, b: u64) -> Result<bytes::Bytes> {
        let mut signed = p.signed.lock().expect("not poisoned").clone();
        for attempt in 0..2 {
            let f = self
                .net
                .fetch(
                    |c| c.get(&signed).header(RANGE, format!("bytes={a}-{b}")),
                    false,
                )
                .await?;
            match f.status {
                StatusCode::PARTIAL_CONTENT => {
                    let etag = f.headers.get(ETAG).and_then(|v| v.to_str().ok());
                    if let (Some(want), Some(got)) = (&p.info.etag, etag) {
                        if want != got {
                            return Err(Error::AssetChanged(format!(
                                "{} was replaced (ETag {want} → {got})",
                                p.info.name
                            )));
                        }
                    }
                    if f.body.len() as u64 != b - a + 1 {
                        return Err(Error::Retrieval(format!(
                            "{}: short read at {a}: wanted {}, got {}",
                            p.info.name,
                            b - a + 1,
                            f.body.len()
                        )));
                    }
                    return Ok(f.body);
                }
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN if attempt == 0 => {
                    // The signed URL expired: resolve it again.
                    signed = self.reresolve(p).await?;
                }
                StatusCode::OK => {
                    return Err(Error::Retrieval(format!(
                        "{}: the server ignored the Range request",
                        p.info.name
                    )));
                }
                s => {
                    return Err(Error::Http {
                        url: redact(&signed).to_owned(),
                        status: s.as_u16(),
                    });
                }
            }
        }
        unreachable!("the loop returns on its second attempt")
    }

    /// Reads up to `len` bytes at virtual offset `off`, clamped to the end.
    pub async fn read(&self, off: u64, len: u64) -> Result<Vec<u8>> {
        let end = off.saturating_add(len).min(self.len);
        let mut out = Vec::with_capacity(end.saturating_sub(off) as usize);
        let mut pos = off;
        while pos < end {
            let p = self
                .parts
                .iter()
                .find(|p| pos >= p.start && pos < p.start + p.info.size)
                .ok_or_else(|| Error::Retrieval(format!("offset {pos} out of range")))?;
            let a = pos - p.start;
            let b = (end - p.start).min(p.info.size) - 1;
            out.extend_from_slice(&self.read_part(p, a, b).await?);
            pos = p.start + b + 1;
        }
        Ok(out)
    }

    /// Streams part `i` from its start (full-download fallback).
    pub async fn stream_part(&self, i: usize) -> Result<Streaming> {
        let p = &self.parts[i];
        let signed = p.signed.lock().expect("not poisoned").clone();
        match self.net.stream(&signed).await {
            Err(Error::Http {
                status: 401 | 403, ..
            }) => {
                let s = self.reresolve(p).await?;
                self.net.stream(&s).await
            }
            r => r,
        }
    }

    pub fn part_count(&self) -> usize {
        self.parts.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_suffixes() {
        assert_eq!(split_suffix(0), ".tar.aa");
        assert_eq!(split_suffix(1), ".tar.ab");
        assert_eq!(split_suffix(26), ".tar.ba");
    }
}
