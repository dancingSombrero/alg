//! P0 retrieval spike (throwaway). See docs/ROADMAP.md, P0.
//!
//! Resolves a US N-number (or takes a hex), range-probes one day's adsb.lol
//! globe_history release, finds the trace bucket for the hex, fetches that
//! bucket, extracts trace_full_<hex>.json and prints a summary plus the bytes
//! transferred and timings.
//!
//! Usage: p0-spike <N-number|hex> <YYYY.MM.DD> [--source prod] [--stride-mb 8]
//!        [--probe-kb 64] [--threads 8] [--out DIR]

use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use ureq::Agent;

const USER_AGENT: &str = "alg-p0-spike/0.1 (ADS-B Log Generator retrieval prototype)";
const BLOCK: u64 = 512;

// ---------------------------------------------------------------------------
// N-number -> ICAO hex (US civil register, A00001..ADF7C7)
// ---------------------------------------------------------------------------

const CHARSET: &str = "ABCDEFGHJKLMNPQRSTUVWXYZ"; // no I, O
const DIGITSET: &str = "0123456789";

fn n_to_icao(reg: &str) -> Option<u32> {
    let reg = reg.trim().to_ascii_uppercase();
    let rest = reg.strip_prefix('N')?;
    let c: Vec<char> = rest.chars().collect();
    if c.is_empty() || c.len() > 5 || !('1'..='9').contains(&c[0]) {
        return None;
    }
    let allchars: Vec<char> = CHARSET.chars().chain(DIGITSET.chars()).collect();
    let letter = |ch: char| CHARSET.find(ch).map(|i| i as u32);
    let suffix_size = 1 + 24 * (1 + 24); // 601
    let b4 = 1 + 24 + 10; // 35
    let b3 = 10 * b4 + suffix_size; // 951
    let b2 = 10 * b3 + suffix_size; // 10111
    let b1 = 10 * b2 + suffix_size; // 101711

    let mut out = 0xA00001 + (c[0].to_digit(10)? - 1) * b1;
    let mut i = 1;
    while i < c.len() {
        let ch = c[i];
        if i == 4 {
            out += allchars.iter().position(|&a| a == ch)? as u32 + 1;
            i += 1;
            break;
        }
        if let Some(l) = letter(ch) {
            // Letter suffix: one or two letters, and it must end the registration.
            let mut off = 25 * l + 1;
            if let Some(&ch2) = c.get(i + 1) {
                off += letter(ch2)? + 1;
                if c.len() != i + 2 {
                    return None;
                }
            } else if c.len() != i + 1 {
                return None;
            }
            out += off;
            i = c.len();
            break;
        }
        let d = ch.to_digit(10)?;
        out += d * [0, b2, b3, b4][i] + suffix_size;
        i += 1;
    }
    (i == c.len()).then_some(out)
}

// ---------------------------------------------------------------------------
// The release as one virtual file (.tar.aa + .tar.ab)
// ---------------------------------------------------------------------------

struct Part {
    url: String,
    size: u64,
    start: u64,
}

struct Stats {
    requests: AtomicU64,
    bytes: AtomicU64,
}

struct Remote {
    agent: Agent,
    parts: Vec<Part>,
    len: u64,
    stats: Stats,
}

impl Remote {
    fn open(agent: Agent, release: &str, year: &str) -> Result<Self> {
        let base = format!(
            "https://github.com/adsblol/globe_history_{year}/releases/download/{release}/{release}"
        );
        let mut parts = Vec::new();
        let mut start = 0;
        // 2023 releases are one plain .tar; later ones are split .tar.aa, .tar.ab, ...
        for suffix in ["", ".aa", ".ab", ".ac"] {
            let url = format!("{base}.tar{suffix}");
            // Resolve the redirect once to the asset-storage URL, which honours Range.
            let resp = agent.head(&url).call()?;
            let status = resp.status().as_u16();
            if status == 404 {
                if suffix.is_empty() {
                    continue;
                }
                break;
            }
            let loc = resp
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| anyhow!("{url}: HTTP {status}, no redirect"))?
                .to_owned();
            let size = content_length(&agent, &loc)?;
            parts.push(Part {
                url: loc,
                size,
                start,
            });
            start += size;
            if suffix.is_empty() {
                break;
            }
        }
        if parts.is_empty() {
            bail!("release {release} not found");
        }
        Ok(Self {
            agent,
            parts,
            len: start,
            stats: Stats {
                requests: AtomicU64::new(0),
                bytes: AtomicU64::new(0),
            },
        })
    }

    /// Reads `len` bytes at virtual offset `off` (clamped to the end).
    fn read(&self, off: u64, len: u64) -> Result<Vec<u8>> {
        let end = (off + len).min(self.len);
        let mut out = Vec::with_capacity((end - off) as usize);
        let mut pos = off;
        while pos < end {
            let p = self
                .parts
                .iter()
                .find(|p| pos >= p.start && pos < p.start + p.size)
                .ok_or_else(|| anyhow!("offset {pos} out of range"))?;
            let a = pos - p.start;
            let b = (end - p.start).min(p.size) - 1;
            let mut resp = self
                .agent
                .get(&p.url)
                .header("Range", format!("bytes={a}-{b}"))
                .call()?;
            let status = resp.status().as_u16();
            if status != 206 {
                bail!("range {a}-{b}: HTTP {status}");
            }
            let before = out.len();
            resp.body_mut().as_reader().read_to_end(&mut out)?;
            let got = (out.len() - before) as u64;
            self.stats.requests.fetch_add(1, Ordering::Relaxed);
            self.stats.bytes.fetch_add(got, Ordering::Relaxed);
            if got != b - a + 1 {
                bail!("short read: wanted {}, got {got}", b - a + 1);
            }
            pos += got;
        }
        Ok(out)
    }
}

fn content_length(agent: &Agent, url: &str) -> Result<u64> {
    let resp = agent.head(url).call()?;
    if !resp.status().is_success() {
        bail!("HEAD {url}: HTTP {}", resp.status());
    }
    resp.headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| anyhow!("no content-length"))
}

// ---------------------------------------------------------------------------
// Tar headers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Header {
    offset: u64,
    name: String,
    size: u64,
}

impl Header {
    fn bucket(&self) -> Option<&str> {
        let rest = self
            .name
            .strip_prefix("./traces/")
            .or(self.name.strip_prefix("traces/"))?;
        rest.get(..2)
    }
    fn next(&self) -> u64 {
        self.offset + BLOCK + self.size.div_ceil(BLOCK) * BLOCK
    }
}

fn octal(field: &[u8]) -> Option<u64> {
    let s = std::str::from_utf8(field).ok()?;
    let s = s.trim_matches(|c: char| c == '\0' || c == ' ');
    if s.is_empty() {
        None
    } else {
        u64::from_str_radix(s, 8).ok()
    }
}

fn cstr(field: &[u8]) -> String {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

fn parse_header(block: &[u8], offset: u64) -> Option<Header> {
    if block.len() < 512 || &block[257..262] != b"ustar" {
        return None;
    }
    let want = octal(&block[148..156])?;
    let sum: u64 = block
        .iter()
        .enumerate()
        .map(|(i, &b)| {
            if (148..156).contains(&i) {
                32
            } else {
                b as u64
            }
        })
        .sum();
    if sum != want {
        return None;
    }
    let prefix = cstr(&block[345..500]);
    let name = cstr(&block[0..100]);
    let name = if prefix.is_empty() {
        name
    } else {
        format!("{prefix}/{name}")
    };
    Some(Header {
        offset,
        name,
        size: octal(&block[124..136])?,
    })
}

/// First valid header at a 512-aligned position within `buf` (which starts at `base`).
fn first_header(buf: &[u8], base: u64) -> Option<Header> {
    debug_assert_eq!(base % BLOCK, 0);
    buf.chunks_exact(BLOCK as usize)
        .enumerate()
        .find_map(|(i, b)| parse_header(b, base + i as u64 * BLOCK))
}

// ---------------------------------------------------------------------------
// Probing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Probe {
    at: u64,
    hit: Option<Header>,
}

fn probe(remote: &Remote, at: u64, probe_len: u64, extend: bool) -> Result<Probe> {
    // A probe that lands inside a large member sees no header: keep reading
    // further (doubling) until one turns up, so "no header" never reads as
    // "some other bucket".
    let at = at / BLOCK * BLOCK;
    let mut pos = at;
    let mut len = probe_len;
    let limit = if extend { 4 * 1024 * 1024 } else { probe_len };
    while pos < remote.len && pos - at < limit {
        let buf = remote.read(pos, len)?;
        if let Some(h) = first_header(&buf, pos) {
            return Ok(Probe { at, hit: Some(h) });
        }
        pos += len;
        len *= 2;
    }
    Ok(Probe { at, hit: None })
}

fn probe_many(
    remote: &Arc<Remote>,
    offsets: Vec<u64>,
    probe_len: u64,
    threads: usize,
    extend: bool,
) -> Vec<Probe> {
    let (tx, rx) = mpsc::channel();
    let queue = Arc::new(std::sync::Mutex::new(offsets));
    let mut handles = Vec::new();
    for _ in 0..threads {
        let (remote, queue, tx) = (remote.clone(), queue.clone(), tx.clone());
        handles.push(std::thread::spawn(move || {
            loop {
                let Some(at) = queue.lock().unwrap().pop() else {
                    break;
                };
                let mut tries = 0;
                let r = loop {
                    match probe(&remote, at, probe_len, extend) {
                        Ok(p) => break Some(p),
                        Err(e) if tries < 3 => {
                            tries += 1;
                            eprintln!("  probe @{at}: {e}, retrying");
                            std::thread::sleep(Duration::from_millis(500 << tries));
                        }
                        Err(e) => {
                            eprintln!("  probe @{at}: {e}, giving up");
                            break None;
                        }
                    }
                };
                if let Some(p) = r {
                    let _ = tx.send(p);
                }
            }
        }));
    }
    drop(tx);
    let mut out: Vec<Probe> = rx.iter().collect();
    for h in handles {
        let _ = h.join();
    }
    out.sort_by_key(|p| p.at);
    out
}

fn bucket_of(p: &Probe) -> Option<&str> {
    p.hit.as_ref().and_then(Header::bucket)
}

/// Bisects between offsets `lo` (bucket != target) and `hi` (bucket == target), or
/// the reverse when `rising` is false, until they are within `probe_len`.
fn bisect(
    remote: &Remote,
    target: &str,
    mut lo: u64,
    mut hi: u64,
    probe_len: u64,
    rising: bool,
) -> Result<(u64, u64, u32)> {
    let mut n = 0;
    while hi - lo > probe_len {
        let mid = (lo + (hi - lo) / 2) / BLOCK * BLOCK;
        let p = probe(remote, mid, probe_len, true)?;
        n += 1;
        let is_target = bucket_of(&p) == Some(target);
        if is_target == rising {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    Ok((lo, hi, n))
}

/// Validation of n_to_icao against the registrations in real trace headers.
#[derive(Default)]
struct NCheck {
    checked: u32,
    matched: u32,
    mismatches: Vec<(String, String)>,
    /// (registration, hex, type, points) of a few busy US aircraft, for picking test flights.
    samples: Vec<(String, String, String, usize)>,
}

fn check_member(gz: &[u8], c: &mut NCheck) {
    let mut json = Vec::new();
    if flate2::read::GzDecoder::new(gz)
        .read_to_end(&mut json)
        .is_err()
    {
        return;
    }
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&json) else {
        return;
    };
    let (Some(icao), Some(r)) = (v["icao"].as_str(), v["r"].as_str()) else {
        return;
    };
    if !r.starts_with('N') || icao.starts_with('~') {
        return;
    }
    let Some(h) = n_to_icao(r) else { return };
    c.checked += 1;
    if format!("{h:06x}") == icao {
        c.matched += 1;
        let pts = v["trace"].as_array().map_or(0, Vec::len);
        if pts > 500 && c.samples.len() < 5 {
            let t = v["t"].as_str().unwrap_or("").to_owned();
            c.samples.push((r.to_owned(), icao.to_owned(), t, pts));
        }
    } else {
        c.mismatches.push((r.to_owned(), icao.to_owned()));
    }
}

// ---------------------------------------------------------------------------

struct Args {
    aircraft: String,
    date: String,
    source: String,
    stride_mb: u64,
    probe_kb: u64,
    threads: usize,
    out: Option<String>,
    tag: Option<String>,
}

fn parse_args() -> Result<Args> {
    let mut it = std::env::args().skip(1);
    let mut a = Args {
        aircraft: String::new(),
        date: String::new(),
        source: "prod".into(),
        stride_mb: 8,
        probe_kb: 64,
        threads: 8,
        out: None,
        tag: None,
    };
    let mut pos = Vec::new();
    while let Some(arg) = it.next() {
        let mut val = || it.next().ok_or_else(|| anyhow!("{arg} needs a value"));
        match arg.as_str() {
            "--source" => a.source = val()?,
            "--stride-mb" => a.stride_mb = val()?.parse()?,
            "--probe-kb" => a.probe_kb = val()?.parse()?,
            "--threads" => a.threads = val()?.parse()?,
            "--out" => a.out = Some(val()?),
            "--tag" => a.tag = Some(val()?),
            _ => pos.push(arg),
        }
    }
    let [aircraft, date]: [String; 2] = pos
        .try_into()
        .map_err(|_| anyhow!("usage: p0-spike <N-number|hex> <YYYY.MM.DD> [opts]"))?;
    a.aircraft = aircraft;
    a.date = date;
    Ok(a)
}

fn resolve_hex(input: &str) -> Result<String> {
    let s = input.trim();
    if s.len() == 6 && s.chars().all(|c| c.is_ascii_hexdigit()) {
        return Ok(s.to_ascii_lowercase());
    }
    n_to_icao(s)
        .map(|h| format!("{h:06x}"))
        .ok_or_else(|| anyhow!("{s}: not a hex address or valid US N-number"))
}

fn main() -> Result<()> {
    let args = parse_args()?;
    let hex = resolve_hex(&args.aircraft)?;
    let target = hex[4..].to_owned();
    let release = args
        .tag
        .clone()
        .unwrap_or_else(|| format!("v{}-planes-readsb-{}-0", args.date, args.source));
    let year = &args.date[..4];
    println!(
        "aircraft {} -> hex {hex}, bucket traces/{target}/",
        args.aircraft
    );
    println!("release  {release}");

    let t0 = Instant::now();
    let agent: Agent = Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .user_agent(USER_AGENT)
        .timeout_global(Some(Duration::from_secs(120)))
        .build()
        .into();
    let remote = Arc::new(Remote::open(agent, &release, year)?);
    println!(
        "parts    {} ({} bytes total), resolved in {:.2}s",
        remote.parts.len(),
        remote.len,
        t0.elapsed().as_secs_f64()
    );

    // 1. Coarse pass: evenly spaced probes across the whole archive.
    let probe_len = args.probe_kb * 1024;
    let stride = args.stride_mb * 1024 * 1024;
    let offsets: Vec<u64> = (0..remote.len).step_by(stride as usize).collect();
    let t1 = Instant::now();
    let mut probes = probe_many(&remote, offsets.clone(), probe_len, args.threads, false);
    // Re-probe, extending, the misses that sit next to a trace header: they landed
    // inside a large trace member. Misses in the heatmap region are left alone.
    let is_trace = |p: Option<&Probe>| p.and_then(bucket_of).is_some();
    let retry: Vec<u64> = (0..probes.len())
        .filter(|&i| {
            probes[i].hit.is_none()
                && (is_trace(i.checked_sub(1).and_then(|j| probes.get(j)))
                    || is_trace(probes.get(i + 1)))
        })
        .map(|i| probes[i].at)
        .collect();
    let retried = retry.len();
    for p in probe_many(&remote, retry, probe_len, args.threads, true) {
        if let Some(slot) = probes.iter_mut().find(|q| q.at == p.at) {
            *slot = p;
        }
    }
    println!("retry    {retried} missed probes next to trace headers re-probed with extension");
    if std::env::var_os("SPIKE_DUMP").is_some() {
        let mut last = String::new();
        for p in &probes {
            let n = p.hit.as_ref().map_or("-".to_owned(), |h| {
                let top = h.name.trim_start_matches("./");
                top.split('/')
                    .take(if top.starts_with("traces") { 2 } else { 1 })
                    .collect::<Vec<_>>()
                    .join("/")
            });
            if n != last {
                println!("  @{:>10} {n}", p.at);
                last = n;
            }
        }
    }
    let coarse_secs = t1.elapsed().as_secs_f64();
    let hits = probes.iter().filter(|p| p.hit.is_some()).count();
    let mut buckets: Vec<&str> = probes.iter().filter_map(bucket_of).collect();
    let first_trace = probes.iter().find(|p| bucket_of(p).is_some()).map(|p| p.at);
    buckets.sort();
    buckets.dedup();
    println!(
        "coarse   {} probes ({} answered, {hits} with a header), {} distinct buckets seen, \
         trace region from ~{} MB, {coarse_secs:.2}s",
        offsets.len(),
        probes.len(),
        buckets.len(),
        first_trace.unwrap_or(0) / 1_000_000
    );
    let coarse_bytes = remote.stats.bytes.load(Ordering::Relaxed);
    let coarse_reqs = remote.stats.requests.load(Ordering::Relaxed);

    // 2. Locate the target bucket's run of probes.
    let idx: Vec<usize> = probes
        .iter()
        .enumerate()
        .filter(|(_, p)| bucket_of(p) == Some(target.as_str()))
        .map(|(i, _)| i)
        .collect();
    let (Some(&i0), Some(&i1)) = (idx.first(), idx.last()) else {
        bail!("bucket {target} not hit by the coarse pass; retry with a smaller --stride-mb");
    };
    if i1 - i0 + 1 != idx.len() {
        println!("warning: target probes not contiguous: {idx:?}");
    }
    if i0 == 0 || i1 + 1 >= probes.len() {
        bail!("target bucket at the edge of the probed range");
    }

    // 3. Bisect both edges.
    let t2 = Instant::now();
    let (start_lo, _, n_a) = bisect(
        &remote,
        &target,
        probes[i0 - 1].at,
        probes[i0].at,
        probe_len,
        true,
    )?;
    let (_, end_hi, n_b) = bisect(
        &remote,
        &target,
        probes[i1].at,
        probes[i1 + 1].at,
        probe_len,
        false,
    )?;
    let bisect_secs = t2.elapsed().as_secs_f64();
    println!(
        "bisect   {} probes, bucket within [{start_lo}, {end_hi}) = {:.1} MB, {bisect_secs:.2}s",
        n_a + n_b,
        (end_hi - start_lo) as f64 / 1e6
    );

    // 4. Fetch the bucket range and walk its headers.
    let t3 = Instant::now();
    let fetch_from = start_lo / BLOCK * BLOCK;
    let fetch_len = end_hi + probe_len - fetch_from;
    let buf = remote.read(fetch_from, fetch_len)?;
    let fetch_secs = t3.elapsed().as_secs_f64();
    let first = first_header(&buf, fetch_from).context("no header in fetched range")?;
    let mut h = first;
    let mut members = 0;
    let mut found: Option<(Header, Vec<u8>)> = None;
    let want = format!("trace_full_{hex}.json");
    let mut nnum = NCheck::default();
    let mut overhang = 0;
    loop {
        let rel = (h.offset - fetch_from) as usize;
        if h.bucket() == Some(target.as_str()) {
            members += 1;
            // The last member's data can run past the bisected end: fetch the overhang.
            let owned;
            let data = match buf.get(rel + 512..rel + 512 + h.size as usize) {
                Some(d) => d,
                None => {
                    overhang += 1;
                    owned = remote.read(h.offset + 512, h.size)?;
                    &owned[..]
                }
            };
            check_member(data, &mut nnum);
            if h.name.ends_with(&want) {
                found = Some((h.clone(), data.to_vec()));
            }
        } else if members > 0 {
            break; // left the bucket
        }
        let next = h.next();
        let nrel = (next - fetch_from) as usize;
        let block = match buf.get(nrel..nrel + 512) {
            Some(b) => b.to_vec(),
            None => {
                overhang += 1;
                remote.read(next, 512)?
            }
        };
        match parse_header(&block, next) {
            Some(n) => h = n,
            None => break,
        }
    }
    println!(
        "fetch    {} bytes in {fetch_secs:.2}s (+{overhang} overhang reads), {members} members in bucket {target}",
        buf.len()
    );
    println!(
        "n-number {} US registrations in bucket, {} match n_to_icao, {} mismatch {:?}",
        nnum.checked,
        nnum.matched,
        nnum.mismatches.len(),
        nnum.mismatches.iter().take(5).collect::<Vec<_>>()
    );
    if !nnum.samples.is_empty() {
        println!("samples  {:?}", nnum.samples);
    }

    let total_secs = t0.elapsed().as_secs_f64();
    let total_bytes = remote.stats.bytes.load(Ordering::Relaxed);
    let total_reqs = remote.stats.requests.load(Ordering::Relaxed);
    println!(
        "totals   {total_reqs} range requests, {:.1} MB transferred (coarse {:.1} MB in {coarse_reqs} \
         requests), {total_secs:.1}s",
        total_bytes as f64 / 1e6,
        coarse_bytes as f64 / 1e6
    );

    let Some((hdr, gz)) = found else {
        println!("result   no trace for {hex} on {}", args.date);
        return Ok(());
    };
    let mut json = Vec::new();
    flate2::read::GzDecoder::new(&gz[..]).read_to_end(&mut json)?;
    let v: serde_json::Value = serde_json::from_slice(&json)?;
    let pts = v["trace"].as_array().map_or(0, Vec::len);
    let legs = v["trace"].as_array().map_or(0, |a| {
        a.iter()
            .filter(|p| p[6].as_u64().unwrap_or(0) & 2 != 0)
            .count()
    });
    println!(
        "result   {} ({} gz bytes at offset {}): icao={} r={} t={} desc={} points={pts} leg-starts={legs}",
        hdr.name,
        gz.len(),
        hdr.offset,
        v["icao"],
        v["r"],
        v["t"],
        v["desc"]
    );
    if let Some(dir) = args.out {
        std::fs::create_dir_all(&dir)?;
        let path = format!(
            "{dir}/{}_{}_{hex}.json.gz",
            args.date.replace('.', "-"),
            args.source
        );
        std::fs::write(&path, &gz)?;
        println!("saved    {path}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn n_numbers() {
        assert_eq!(n_to_icao("N1"), Some(0xA00001));
        assert_eq!(n_to_icao("N1A"), Some(0xA00002));
        assert_eq!(n_to_icao("N1AA"), Some(0xA00003));
        assert_eq!(n_to_icao("N1Z"), Some(0xA00001 + 25 * 23 + 1));
        assert_eq!(n_to_icao("N10"), Some(0xA0025A));
        assert_eq!(n_to_icao("N99999"), Some(0xADF7C7));
        assert_eq!(n_to_icao("N0"), None);
        assert_eq!(n_to_icao("N1I"), None);
        assert_eq!(n_to_icao("N1AB2"), None);
        assert_eq!(n_to_icao("G-ABCD"), None);
    }
}
