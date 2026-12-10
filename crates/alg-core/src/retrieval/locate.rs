//! Finding one bucket in a release by probing, and extracting a member from it.
//! See DESIGN.md, "Archival data retrieval", steps 3–6.
//!
//! 1. **Sparse pass**: a few evenly spaced probes over the whole archive find the
//!    trace region (the order of heatmap, acas and traces varies by day). Misses at
//!    the region's edges read on, so the edges are certain.
//! 2. **Dense pass** over the trace region only, at a stride scaled to its size, so
//!    that nearly every bucket is hit.
//! 3. Only when the target bucket was not hit: re-probe, reading on, the misses in
//!    the trace region (probes that landed inside a large member), then **densify**:
//!    probe the middle of every gap between two different classes next to a trace
//!    hit, until it is hit.
//! 4. **Bisect** both edges of the target bucket.
//! 5. **Walk** the bucket's headers from before its start until it ends, reading on
//!    demand past the bisected range. The walk is authoritative.
//!
//! A probe's class is the bucket of the first header at or after its offset, so
//! "no header within the bytes read" is never mistaken for another bucket.

use std::collections::BTreeMap;

use futures_util::{StreamExt, TryStreamExt, stream};

use super::archive::Archive;
use super::index::{Bucket, Class, DayIndex};
use super::tar::{BLOCK, Header, first_header, parse_header};
use crate::{Error, Result};

/// Tuning for probing. Sizes are multiples of 512.
#[derive(Debug, Clone)]
pub struct ProbeConfig {
    /// Bytes read per probe.
    pub probe_len: u64,
    /// Probes in the sparse pass over the whole archive.
    pub sparse_probes: u64,
    /// How far a sparse probe next to the trace region reads on for a header.
    pub sparse_extend: u64,
    /// Target number of dense probes over the trace region (stride = region / this).
    pub probes_per_region: u64,
    pub min_stride: u64,
    pub max_stride: u64,
    /// How far a re-probe, densify or bisect probe reads on for a header.
    pub extend_cap: u64,
    /// Densify rounds before giving up (and falling back).
    pub densify_rounds: u32,
    /// Probes in flight.
    pub concurrency: usize,
}

impl Default for ProbeConfig {
    fn default() -> Self {
        const KIB: u64 = 1024;
        const MIB: u64 = 1024 * KIB;
        Self {
            probe_len: 64 * KIB,
            sparse_probes: 64,
            sparse_extend: MIB,
            // ~512 buckets' worth of probes: each bucket (1/256 of the region) is
            // hit about twice, small ones at least once.
            probes_per_region: 512,
            min_stride: MIB,
            max_stride: 8 * MIB,
            extend_cap: 4 * MIB,
            densify_rounds: 6,
            concurrency: 6,
        }
    }
}

fn align(x: u64) -> u64 {
    x / BLOCK * BLOCK
}

fn classify(h: &Header) -> Class {
    match h.bucket() {
        Some(b) => Class::Bucket(b.to_ascii_lowercase()),
        None => Class::Other,
    }
}

/// Probing and walking over one archive.
pub struct Locator<'a> {
    pub archive: &'a Archive,
    pub cfg: &'a ProbeConfig,
}

impl Locator<'_> {
    /// Reads from `at` (aligned down) until a header turns up, doubling the read
    /// size, up to `cap` bytes in all.
    pub async fn probe(&self, at: u64, cap: u64) -> Result<(u64, Class)> {
        let at = align(at);
        let cap = cap.max(self.cfg.probe_len);
        let mut pos = at;
        let mut len = self.cfg.probe_len;
        while pos < self.archive.len() && len > 0 {
            let buf = self.archive.read(pos, len).await?;
            if let Some(h) = first_header(&buf, pos) {
                return Ok((at, classify(&h)));
            }
            pos += buf.len() as u64;
            let used = pos - at;
            len = (len * 2).min(cap.saturating_sub(used));
        }
        Ok((at, Class::Unknown))
    }

    async fn probe_many(&self, offsets: Vec<u64>, cap: u64) -> Result<Vec<(u64, Class)>> {
        stream::iter(offsets)
            .map(|at| self.probe(at, cap))
            .buffer_unordered(self.cfg.concurrency.max(1))
            .try_collect()
            .await
    }

    /// The sparse and dense passes, unless the index already has probes.
    pub async fn coarse(&self, index: &mut DayIndex) -> Result<()> {
        if !index.probes.is_empty() {
            return Ok(());
        }
        let len = self.archive.len();
        let s = align(len / self.cfg.sparse_probes.max(1)).max(BLOCK);
        let sparse: Vec<u64> = (0..len).step_by(s as usize).collect();
        index.add_probes(self.probe_many(sparse, self.cfg.probe_len).await?);
        if index.probes.iter().all(|p| p.1.bucket().is_none()) {
            return Err(Error::Layout("no trace headers found by probing".into()));
        }
        // A sparse miss next to the trace region may lie inside it (in a large
        // member): read on, outwards, until the region's edges are certain.
        for outward in [false, true] {
            loop {
                let ps = &index.probes;
                let mut hits = (0..ps.len()).filter(|&i| ps[i].1.bucket().is_some());
                let edge = if outward {
                    hits.next_back()
                } else {
                    hits.next()
                };
                let next = match (edge, outward) {
                    (Some(i), false) => i.checked_sub(1),
                    (Some(i), true) => Some(i + 1).filter(|&j| j < ps.len()),
                    _ => None,
                };
                match next.map(|j| &ps[j]) {
                    Some((at, Class::Unknown)) => {
                        let p = self.probe(*at, self.cfg.sparse_extend).await?;
                        let still_unknown = p.1 == Class::Unknown;
                        index.add_probes([p]);
                        if still_unknown {
                            break;
                        }
                    }
                    _ => break,
                }
            }
        }

        let ps = &index.probes;
        let traces: Vec<usize> = (0..ps.len())
            .filter(|&i| ps[i].1.bucket().is_some())
            .collect();
        let (first, last) = (traces[0], traces[traces.len() - 1]);
        let lo = first.checked_sub(1).map_or(0, |i| ps[i].0);
        let hi = ps.get(last + 1).map_or(len, |p| p.0);
        let stride = align((hi - lo) / self.cfg.probes_per_region.max(1))
            .min(self.cfg.max_stride)
            .max(self.cfg.min_stride)
            .max(self.cfg.probe_len)
            .max(BLOCK);
        let dense: Vec<u64> = (lo..hi)
            .step_by(stride as usize)
            .filter(|&o| !index.has_probe(o))
            .collect();
        // Misses are left for now: they cost a read-on each, and are resolved only
        // if the target bucket is not hit (see `find`).
        index.add_probes(self.probe_many(dense, self.cfg.probe_len).await?);
        Ok(())
    }

    /// Probes until some probe hits `target`.
    pub async fn find(&self, index: &mut DayIndex, target: &str) -> Result<()> {
        let seen = |i: &DayIndex| i.probes.iter().any(|p| p.1.bucket() == Some(target));
        if !seen(index) {
            // First, read on from the misses inside the trace region: the target
            // bucket may be hiding behind a large member.
            let ps = &index.probes;
            let hits: Vec<usize> = (0..ps.len())
                .filter(|&i| ps[i].1.bucket().is_some())
                .collect();
            if let (Some(&a), Some(&b)) = (hits.first(), hits.last()) {
                let misses: Vec<u64> = (a.saturating_sub(1)..=(b + 1).min(ps.len() - 1))
                    .filter(|&i| ps[i].1 == Class::Unknown)
                    .map(|i| ps[i].0)
                    .collect();
                index.add_probes(self.probe_many(misses, self.cfg.extend_cap).await?);
            }
        }
        for round in 0..=self.cfg.densify_rounds {
            if seen(index) {
                return Ok(());
            }
            if round == self.cfg.densify_rounds {
                break;
            }
            let mids: Vec<u64> = index
                .probes
                .windows(2)
                .filter(|w| {
                    let (a, b) = (&w[0], &w[1]);
                    a.1 != b.1
                        && (a.1.bucket().is_some() || b.1.bucket().is_some())
                        && b.0 - a.0 > 2 * BLOCK
                })
                .map(|w| align(w[0].0 + (w[1].0 - w[0].0) / 2))
                .filter(|&m| !index.has_probe(m))
                .collect();
            if mids.is_empty() {
                break;
            }
            index.add_probes(self.probe_many(mids, self.cfg.extend_cap).await?);
        }
        Err(Error::Layout(format!(
            "bucket {target} not found by probing"
        )))
    }

    /// Narrows `[lo, hi]` to within one probe length: `rising` means `lo` is outside
    /// the target bucket and `hi` inside it; otherwise the reverse.
    async fn bisect(
        &self,
        target: &str,
        mut lo: u64,
        mut hi: u64,
        rising: bool,
    ) -> Result<(u64, u64, Vec<(u64, Class)>)> {
        let mut seen = Vec::new();
        while hi - lo > self.cfg.probe_len {
            let mid = align(lo + (hi - lo) / 2);
            if mid <= lo || mid >= hi {
                break;
            }
            let (at, class) = self.probe(mid, self.cfg.extend_cap).await?;
            if class == Class::Unknown {
                return Err(Error::Layout(format!(
                    "no header within {} bytes of {mid} while bisecting bucket {target}",
                    self.cfg.extend_cap
                )));
            }
            let in_target = class.bucket() == Some(target);
            seen.push((at, class));
            if in_target == rising {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        Ok((lo, hi, seen))
    }

    /// Offsets bracketing the target bucket: `lo` is at or before its start, `hi` at
    /// or after its last header (the walk reads on past `hi` as needed).
    pub async fn bounds(&self, index: &mut DayIndex, target: &str) -> Result<(u64, u64)> {
        let ps = &index.probes;
        let hits: Vec<usize> = (0..ps.len())
            .filter(|&i| ps[i].1.bucket() == Some(target))
            .collect();
        let (Some(&i0), Some(&i1)) = (hits.first(), hits.last()) else {
            return Err(Error::Layout(format!(
                "bucket {target} not found by probing"
            )));
        };
        if ps[i0..=i1]
            .iter()
            .any(|p| p.1.bucket().is_some_and(|b| b != target) || p.1 == Class::Other)
        {
            return Err(Error::Layout(format!("bucket {target} is not contiguous")));
        }
        let known_other =
            |i: &usize| ps[*i].1 != Class::Unknown && ps[*i].1.bucket() != Some(target);
        let before = (0..i0).rev().find(known_other).map(|i| ps[i].0);
        let after = (i1 + 1..ps.len()).find(known_other).map(|i| ps[i].0);
        let (first_hit, last_hit) = (ps[i0].0, ps[i1].0);

        let start = async {
            match before {
                None => Ok((0, Vec::new())),
                Some(b) => self
                    .bisect(target, b, first_hit, true)
                    .await
                    .map(|(lo, _, s)| (lo, s)),
            }
        };
        let end = async {
            match after {
                None => Ok((self.archive.len(), Vec::new())),
                Some(a) => self
                    .bisect(target, last_hit, a, false)
                    .await
                    .map(|(_, hi, s)| (hi, s)),
            }
        };
        let ((lo, s1), (hi, s2)) = futures_util::future::try_join(start, end).await?;
        index.add_probes(s1.into_iter().chain(s2));
        Ok((lo, hi))
    }

    /// Walks the target bucket's headers from `lo`, records the bucket in the index,
    /// and returns the data of member `want`, if present.
    pub async fn walk(
        &self,
        index: &mut DayIndex,
        target: &str,
        lo: u64,
        hi: u64,
        want: &str,
    ) -> Result<Option<Vec<u8>>> {
        let len = self.archive.len();
        let from = align(lo);
        let to = (hi + self.cfg.probe_len).min(len);
        let buf = self.archive.read(from, to - from).await?;
        let mut h = first_header(&buf, from)
            .ok_or_else(|| Error::Layout(format!("no header in [{from}, {to})")))?;
        let mut start = None;
        let mut members = BTreeMap::new();
        let end;
        let mut headers = 0u32;
        loop {
            headers += 1;
            if h.bucket() == Some(target) {
                start.get_or_insert(h.offset);
                if let Some(icao) = h.trace_icao() {
                    members.insert(icao.to_ascii_lowercase(), (h.data_offset(), h.size));
                }
            } else if start.is_some() {
                end = h.offset;
                break;
            } else if h.offset >= to || headers > 1_000_000 {
                return Err(Error::Layout(format!(
                    "walked from {from} to {} without entering bucket {target}",
                    h.offset
                )));
            }
            let next = h.next();
            if next + BLOCK > len {
                end = next.min(len);
                break;
            }
            let rel = (next - from) as usize;
            let block = match buf.get(rel..rel + BLOCK as usize) {
                Some(b) => b.to_vec(),
                None => self.archive.read(next, BLOCK).await?,
            };
            match parse_header(&block, next) {
                Some(n) => h = n,
                None if block.iter().all(|&b| b == 0) && start.is_some() => {
                    end = next; // end of archive
                    break;
                }
                None => {
                    return Err(Error::Layout(format!("invalid tar header at {next}")));
                }
            }
        }
        let start = start.ok_or_else(|| Error::Layout(format!("bucket {target} not entered")))?;
        let found = members.get(want).copied();
        index.buckets.insert(
            target.to_owned(),
            Bucket {
                start,
                end,
                members,
            },
        );
        let Some((off, size)) = found else {
            return Ok(None);
        };
        let (a, b) = ((off - from) as usize, (off + size - from) as usize);
        Ok(Some(match buf.get(a..b) {
            Some(d) => d.to_vec(),
            None => self.archive.read(off, size).await?,
        }))
    }
}
