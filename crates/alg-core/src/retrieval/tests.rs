//! Retrieval tests over synthetic archives served by the in-process test server,
//! plus `#[ignore]`d live tests against adsb.lol's releases.

use std::collections::BTreeMap;
use std::io::Write;
use std::time::Duration;

use jiff::civil::{Date, date};

use super::tar::make_header;
use super::*;
use crate::testserver::TestServer;

const KIB: u64 = 1024;

fn fixture(name: &str) -> Vec<u8> {
    let p = format!(
        "{}/../../fixtures/traces/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(p).unwrap()
}

/// Deterministic pseudo-random numbers (xorshift).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// A stored (uncompressed-deflate) gzip trace for `icao`, about `size` bytes.
fn synthetic_trace(icao: &str, size: usize) -> Vec<u8> {
    let mut json = format!(r#"{{"icao":"{icao}","timestamp":1796688000,"trace":["#);
    let mut i = 0;
    while json.len() < size {
        if i > 0 {
            json.push(',');
        }
        json.push_str(&format!("[{i},40.0,-74.0,1000,100.0,90.0,0,0,null]"));
        i += 1;
    }
    json.push_str("]}");
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::none());
    e.write_all(json.as_bytes()).unwrap();
    e.finish().unwrap()
}

fn member(out: &mut Vec<u8>, name: &str, data: &[u8]) {
    out.extend_from_slice(&make_header(name, data.len() as u64, b'0'));
    out.extend_from_slice(data);
    out.resize(out.len().div_ceil(512) * 512, 0);
}

struct Synthetic {
    tar: Vec<u8>,
    /// icao → member data
    members: BTreeMap<String, Vec<u8>>,
}

/// A release-like tar: heatmap and acas regions (before or after the traces) and
/// 256 buckets in shuffled order, each starting with its directory entry. Bucket
/// 7d holds the real fixtures a4417d and a2a07d, a non-ICAO member and one member
/// larger than the probe stride.
fn synthetic(seed: u64, traces_first: bool) -> Synthetic {
    let mut rng = Rng(seed);
    let mut members = BTreeMap::new();
    let mut other = Vec::new();
    for i in 0..30 {
        let data: Vec<u8> = (0..20_000).map(|_| rng.next() as u8).collect();
        member(&mut other, &format!("./heatmap/{i:02}.bin.ttf"), &data);
    }
    member(&mut other, "./acas/acas.csv.gz", &[3; 5000]);
    member(&mut other, "./LICENSE", b"ODbL");

    let mut order: Vec<u32> = (0..256).collect();
    for i in (1..order.len()).rev() {
        order.swap(i, rng.below(i as u64 + 1) as usize);
    }
    let mut traces = Vec::new();
    for b in order {
        let bb = format!("{b:02x}");
        traces.extend_from_slice(&make_header(&format!("./traces/{bb}/"), 0, b'5'));
        let mut add = |icao: String, data: Vec<u8>, traces: &mut Vec<u8>| {
            member(
                traces,
                &format!("./traces/{bb}/trace_full_{icao}.json"),
                &data,
            );
            members.insert(icao, data);
        };
        for _ in 0..(2 + rng.below(5)) {
            let icao = format!("{:04x}{bb}", rng.below(0x10000));
            let size = 500 + rng.below(12_000) as usize;
            add(icao.clone(), synthetic_trace(&icao, size), &mut traces);
        }
        if bb == "7d" {
            add(
                "a4417d".into(),
                fixture("2026-12-08_prod_a4417d.json.gz"),
                &mut traces,
            );
            add(
                "~2b747d".into(),
                synthetic_trace("~2b747d", 900),
                &mut traces,
            );
            add(
                "a2a07d".into(),
                fixture("2026-12-08_prod_a2a07d.json.gz"),
                &mut traces,
            );
            add(
                "1b2c7d".into(),
                synthetic_trace("1b2c7d", 200_000),
                &mut traces,
            );
        }
    }
    let mut tar = Vec::new();
    if traces_first {
        tar.extend_from_slice(&traces);
        tar.extend_from_slice(&other);
    } else {
        tar.extend_from_slice(&other);
        tar.extend_from_slice(&traces);
    }
    tar.extend_from_slice(&[0; 1024]);
    Synthetic { tar, members }
}

fn probe_cfg() -> ProbeConfig {
    ProbeConfig {
        probe_len: KIB,
        sparse_probes: 64,
        sparse_extend: 64 * KIB,
        probes_per_region: 512,
        min_stride: 2 * KIB,
        max_stride: 64 * KIB,
        extend_cap: 512 * KIB,
        densify_rounds: 6,
        concurrency: 4,
    }
}

fn config(srv: &TestServer) -> RetrievalConfig {
    RetrievalConfig {
        concurrency: 4,
        retry: RetryPolicy {
            attempts: 4,
            base: Duration::from_millis(1),
            max: Duration::from_millis(5),
        },
        probe: probe_cfg(),
        fallback: FallbackPolicy::Never,
        endpoints: Endpoints {
            github: srv.base.clone(),
            raw: srv.base.clone(),
        },
        releases_min_age_secs: 3600,
    }
}

const DAY: Date = date(2026, 12, 8);

fn release(tag: &str, approx_bytes: u64) -> Release {
    let (day, source, n) = releases::parse_tag(tag).unwrap();
    Release {
        tag: tag.into(),
        day,
        source,
        n,
        repo_year: day.year(),
        approx_bytes,
    }
}

/// Serves `tar` as the assets of `rel`, split into `split`-byte parts (or as one
/// `.tar` when `split` is `None`). Returns the asset names.
fn serve(srv: &TestServer, rel: &Release, tar: &[u8], split: Option<usize>) -> Vec<String> {
    let names: Vec<(String, &[u8])> = match split {
        None => vec![(format!("{}.tar", rel.tag), tar)],
        Some(n) => tar
            .chunks(n)
            .enumerate()
            .map(|(i, c)| (format!("{}.tar.a{}", rel.tag, (b'a' + i as u8) as char), c))
            .collect(),
    };
    for (name, body) in &names {
        let path = format!("/{}/releases/download/{}/{name}", rel.repo(), rel.tag);
        srv.signed_file(
            &path,
            &format!("/signed/{name}"),
            body.to_vec(),
            &format!("\"{name}\""),
        );
    }
    names.into_iter().map(|(n, _)| n).collect()
}

fn hex(s: &str) -> Hex {
    s.parse().unwrap()
}

fn found_bytes(f: &TraceFetch) -> Vec<u8> {
    match &f.outcome {
        TraceOutcome::Found { path, .. } => std::fs::read(path).unwrap(),
        TraceOutcome::Absent => panic!("absent: {f:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn split_archive_heatmap_first() {
    let srv = TestServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::open(dir.path()).unwrap();
    let s = synthetic(1, false);
    let rel = release("v2026.12.08-planes-readsb-prod-0", 3_000_000_000);
    let names = serve(&srv, &rel, &s.tar, Some(s.tar.len() / 3 + 777));
    assert_eq!(names.len(), 3);
    let r = Retriever::new(cache.clone(), config(&srv)).unwrap();
    let none = Reporter::none();

    // Cold: probe, bisect, walk.
    let f = r.fetch_trace(&rel, hex("a4417d"), &none).await.unwrap();
    assert_eq!(found_bytes(&f), s.members["a4417d"]);
    assert!(!f.fallback_used);
    assert_eq!(f.asset_urls.len(), 3);
    assert!(f.asset_urls[0].ends_with(".tar.aa"));
    assert!(
        f.bytes < s.tar.len() as u64,
        "{} of {}",
        f.bytes,
        s.tar.len()
    );
    let idx = DayIndex::load(&cache, DAY, &rel.tag).unwrap().unwrap();
    assert_eq!(idx.len, s.tar.len() as u64);
    assert_eq!(
        idx.buckets["7d"].members.len(),
        s.members.keys().filter(|k| k.ends_with("7d")).count()
    );

    // Warm, same bucket: open (HEAD + stat per part) and one range read.
    let f = r.fetch_trace(&rel, hex("a2a07d"), &none).await.unwrap();
    assert_eq!(found_bytes(&f), s.members["a2a07d"]);
    assert!(f.requests <= 2 * 3 + 2, "{}", f.requests); // + a read per part spanned
    // A member larger than the probe stride, and a non-ICAO address.
    let f = r.fetch_trace(&rel, hex("1b2c7d"), &none).await.unwrap();
    assert_eq!(found_bytes(&f), s.members["1b2c7d"]);
    let f = r.fetch_trace(&rel, hex("~2b747d"), &none).await.unwrap();
    assert_eq!(found_bytes(&f), s.members["~2b747d"]);

    // Absent from a walked bucket: no requests.
    let f = r.fetch_trace(&rel, hex("ffff7d"), &none).await.unwrap();
    assert_eq!(f.outcome, TraceOutcome::Absent);
    assert_eq!(f.requests, 0);
    // Cached trace: no requests.
    let f = r.fetch_trace(&rel, hex("a4417d"), &none).await.unwrap();
    assert_eq!(f.requests, 0);
    assert_eq!(found_bytes(&f), s.members["a4417d"]);

    // Every other bucket, with a fresh retriever reusing the index.
    let r = Retriever::new(cache.clone(), config(&srv)).unwrap();
    for (icao, data) in s
        .members
        .iter()
        .filter(|(k, _)| !k.ends_with("7d"))
        .step_by(7)
    {
        let f = r.fetch_trace(&rel, hex(icao), &none).await.unwrap();
        assert_eq!(&found_bytes(&f), data, "{icao}");
    }
    // An address in a walked bucket, never published.
    let some = s.members.keys().find(|k| !k.ends_with("7d")).unwrap();
    let absent = format!("eeee{}", &some[4..]);
    if !s.members.contains_key(&absent) {
        let f = r.fetch_trace(&rel, hex(&absent), &none).await.unwrap();
        assert_eq!(f.outcome, TraceOutcome::Absent);
    }
}

/// One member from every bucket, over several layouts: every bucket is found by
/// probing, and nothing is ever downloaded whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_bucket_over_several_layouts() {
    for (seed, traces_first) in [(11, false), (12, true)] {
        let srv = TestServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let s = synthetic(seed, traces_first);
        let rel = release("v2026.12.08-planes-readsb-prod-0", 3_000_000_000);
        serve(&srv, &rel, &s.tar, Some(s.tar.len() / 2 + 1));
        let r = Retriever::new(Cache::open(dir.path()).unwrap(), config(&srv)).unwrap();
        let mut seen = std::collections::HashSet::new();
        for (icao, data) in &s.members {
            if !seen.insert(icao[icao.len() - 2..].to_owned()) {
                continue;
            }
            let f = r
                .fetch_trace(&rel, hex(icao), &Reporter::none())
                .await
                .unwrap_or_else(|e| panic!("seed {seed}, {icao}: {e}"));
            assert_eq!(&found_bytes(&f), data, "seed {seed}, {icao}");
        }
        assert_eq!(seen.len(), 256);
        let whole = srv
            .log()
            .iter()
            .filter(|l| l.method == "GET" && l.path.starts_with("/signed/") && l.range.is_none())
            .count();
        assert_eq!(whole, 0);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn single_tar_traces_first() {
    let srv = TestServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::open(dir.path()).unwrap();
    let s = synthetic(2, true);
    let rel = release("v2023.09.15-planes-readsb-prod-0", 1_776_000_000);
    serve(&srv, &rel, &s.tar, None);
    let r = Retriever::new(cache, config(&srv)).unwrap();
    for icao in ["a4417d", "a2a07d"] {
        let f = r
            .fetch_trace(&rel, hex(icao), &Reporter::none())
            .await
            .unwrap();
        assert_eq!(found_bytes(&f), s.members[icao]);
        assert_eq!(f.asset_urls.len(), 1);
        assert!(f.asset_urls[0].ends_with(".tar"));
    }
    // Only one HEAD for the asset (single .tar tried first for small releases).
    let heads = srv.log().iter().filter(|l| l.method == "HEAD").count();
    assert_eq!(heads, 2, "{:?}", srv.log());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn expired_signatures_and_throttling_are_retried() {
    let srv = TestServer::start().await;
    let s = synthetic(3, false);
    let rel = release("v2026.12.08-planes-readsb-prod-0", 3_000_000_000);
    let names = serve(&srv, &rel, &s.tar, Some(s.tar.len() / 2 + 1));
    let cfg = config(&srv);
    let net = Net::new(4, cfg.retry.clone()).unwrap();
    // Throttled while opening: retried.
    srv.fail(&format!("/signed/{}", names[0]), &[429, 503]);
    let a = Archive::open(&net, &cfg.endpoints, &rel, None)
        .await
        .unwrap();
    assert_eq!(a.len(), s.tar.len() as u64);
    let mid = s.tar.len() as u64 / 2 - 100; // spans both parts
    assert_eq!(
        a.read(mid, 300).await.unwrap(),
        &s.tar[mid as usize..mid as usize + 300]
    );

    // The signed URLs expire mid-run: each part is resolved again, once.
    srv.expire_signatures();
    srv.clear_log();
    assert_eq!(
        a.read(mid, 300).await.unwrap(),
        &s.tar[mid as usize..mid as usize + 300]
    );
    let heads = srv.log().iter().filter(|l| l.method == "HEAD").count();
    assert_eq!(heads, 2, "{:?}", srv.log());
    assert_eq!(a.read(0, 10).await.unwrap(), &s.tar[..10]);
    assert_eq!(srv.log().iter().filter(|l| l.method == "HEAD").count(), 2);

    // Persistent throttling gives up after the configured attempts.
    srv.fail(&format!("/signed/{}", names[1]), &[503; 10]);
    let err = a.read(mid + 200, 10).await.unwrap_err();
    assert!(matches!(err, Error::Http { status: 503, .. }), "{err}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fallback_streams_the_release() {
    let srv = TestServer::start().await;
    let s = synthetic(4, false);
    let rel = release("v2026.12.08-planes-readsb-prod-0", 3_000_000_000);
    serve(&srv, &rel, &s.tar, Some(s.tar.len() / 2 + 1));

    // Forced.
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(&srv);
    cfg.fallback = FallbackPolicy::Always;
    let r = Retriever::new(Cache::open(dir.path()).unwrap(), cfg).unwrap();
    let f = r
        .fetch_trace(&rel, hex("a4417d"), &Reporter::none())
        .await
        .unwrap();
    assert!(f.fallback_used);
    assert_eq!(found_bytes(&f), s.members["a4417d"]);
    // The streamed walk recorded the bucket: the next lookup there is one read.
    let f = r
        .fetch_trace(&rel, hex("a2a07d"), &Reporter::none())
        .await
        .unwrap();
    assert!(!f.fallback_used);
    assert_eq!(found_bytes(&f), s.members["a2a07d"]);

    // Probing that cannot find the bucket falls back (Auto), with a warning.
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(&srv);
    cfg.fallback = FallbackPolicy::Auto;
    cfg.probe.sparse_probes = 4;
    cfg.probe.probes_per_region = 2;
    cfg.probe.min_stride = 1 << 30;
    cfg.probe.densify_rounds = 0;
    let r = Retriever::new(Cache::open(dir.path()).unwrap(), cfg).unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let f = r
        .fetch_trace(&rel, hex("a4417d"), &Reporter::new(tx))
        .await
        .unwrap();
    assert!(f.fallback_used);
    assert_eq!(found_bytes(&f), s.members["a4417d"]);
    let mut warned = false;
    while let Ok(p) = rx.try_recv() {
        warned |=
            matches!(p, Progress::Warning { message, .. } if message.contains("probing failed"));
    }
    assert!(warned);

    // Never: the layout error surfaces.
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(&srv);
    cfg.probe.sparse_probes = 4;
    cfg.probe.probes_per_region = 2;
    cfg.probe.min_stride = 1 << 30;
    cfg.probe.densify_rounds = 0;
    let r = Retriever::new(Cache::open(dir.path()).unwrap(), cfg).unwrap();
    let err = r
        .fetch_trace(&rel, hex("a4417d"), &Reporter::none())
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Layout(_)), "{err}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replaced_asset_rebuilds_the_index() {
    let srv = TestServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::open(dir.path()).unwrap();
    let rel = release("v2026.12.08-planes-readsb-prod-0", 3_000_000_000);
    let s1 = synthetic(5, false);
    serve(&srv, &rel, &s1.tar, Some(s1.tar.len() / 2 + 1));
    let r = Retriever::new(cache.clone(), config(&srv)).unwrap();
    r.fetch_trace(&rel, hex("a4417d"), &Reporter::none())
        .await
        .unwrap();

    // Upstream re-publishes the release with different content and ETags.
    let s2 = synthetic(6, true);
    srv.state.lock().unwrap().files.clear();
    let tar2: Vec<u8> = s2.tar.clone();
    let half = tar2.len() / 2 + 1;
    for (i, c) in tar2.chunks(half).enumerate() {
        let name = format!("{}.tar.a{}", rel.tag, (b'a' + i as u8) as char);
        let path = format!("/{}/releases/download/{}/{name}", rel.repo(), rel.tag);
        srv.signed_file(
            &path,
            &format!("/signed/{name}"),
            c.to_vec(),
            &format!("\"v2-{name}\""),
        );
    }
    let other = s2
        .members
        .keys()
        .find(|k| !k.ends_with("7d"))
        .unwrap()
        .clone();
    let f = r
        .fetch_trace(&rel, hex(&other), &Reporter::none())
        .await
        .unwrap();
    assert_eq!(found_bytes(&f), s2.members[&other]);
    let idx = DayIndex::load(&cache, DAY, &rel.tag).unwrap().unwrap();
    assert_eq!(idx.len, s2.tar.len() as u64);
    assert!(idx.parts[0].etag.as_deref().unwrap().starts_with("\"v2-"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn missing_release_assets() {
    let srv = TestServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let r = Retriever::new(Cache::open(dir.path()).unwrap(), config(&srv)).unwrap();
    let rel = release("v2026.12.08-planes-readsb-prod-0", 3_000_000_000);
    let err = r
        .fetch_trace(&rel, hex("a4417d"), &Reporter::none())
        .await
        .unwrap_err();
    assert!(matches!(err, Error::NoRelease { .. }), "{err}");
}

const MD_2026: &str = "\
# Releases
- 2026-12-08 [planes-readsb-staging-0 (2115 MiB)](https://github.com/adsblol/globe_history_2026/releases/tag/v2026.12.08-planes-readsb-staging-0#assets) [planes-readsb-prod-0 (3446 MiB)](https://github.com/adsblol/globe_history_2026/releases/tag/v2026.12.08-planes-readsb-prod-0#assets)
";

#[tokio::test]
async fn release_lists_are_cached_and_refreshed_on_a_miss() {
    let srv = TestServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::open(dir.path()).unwrap();
    srv.file(
        "/adsblol/globe_history_2026/main/RELEASES.md",
        MD_2026.as_bytes().to_vec(),
        Some("\"md1\""),
    );
    let r = Retriever::new(cache.clone(), config(&srv)).unwrap();
    let none = Reporter::none();
    let t0 = day_start_unix(date(2026, 12, 10));

    // December: the 2026 list, plus 2027's, which does not exist (404).
    let rels = r.listed_at(DAY, t0, &none).await.unwrap();
    assert_eq!(rels.len(), 2);
    assert_eq!(srv.log().len(), 2);
    let picked = releases::select(&rels, DAY, SourceChoice::Best).unwrap();
    assert_eq!(picked[0].tag, "v2026.12.08-planes-readsb-prod-0");
    assert!(cache.releases_list(2026).is_file());

    // A listed day: from the cache, even much later.
    srv.clear_log();
    r.listed_at(date(2026, 12, 8), t0 + 30 * 86_400, &none)
        .await
        .unwrap();
    assert!(
        srv.log().iter().all(|l| !l.path.contains("2026")),
        "{:?}",
        srv.log()
    );
    // A November day (only the 2026 list) not yet listed, cache too young: no request.
    srv.clear_log();
    r.listed_at(date(2026, 11, 30), t0 + 60, &none)
        .await
        .unwrap();
    assert_eq!(srv.log().len(), 0);
    // Cache old enough, and the day could still appear: conditional refresh.
    let rels = r
        .listed_at(date(2026, 12, 9), t0 + 7200, &none)
        .await
        .unwrap();
    assert!(rels.is_empty());
    let log = srv.log();
    let md = log.iter().find(|l| l.path.contains("2026")).unwrap();
    assert_eq!(md.if_none_match.as_deref(), Some("\"md1\""));
    // A day long past that the list never had: taken as final, no request.
    srv.clear_log();
    let err = r
        .releases_for(date(2026, 3, 1), SourceChoice::Best, &none)
        .await
        .unwrap_err();
    assert!(matches!(err, Error::NoRelease { .. }), "{err}");
    assert_eq!(srv.log().len(), 0);

    // Before the archive starts.
    let err = r.listed_at(date(2023, 2, 15), t0, &none).await.unwrap_err();
    assert!(err.to_string().contains("2023-02-16"), "{err}");
}

#[tokio::test]
async fn release_list_falls_back_to_the_cached_copy() {
    let srv = TestServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::open(dir.path()).unwrap();
    srv.file(
        "/adsblol/globe_history_2026/main/RELEASES.md",
        MD_2026.as_bytes().to_vec(),
        None,
    );
    let r = Retriever::new(cache, config(&srv)).unwrap();
    let t0 = day_start_unix(date(2026, 12, 10));
    let none = Reporter::none();
    r.listed_at(date(2026, 11, 1), t0, &none).await.unwrap();
    srv.fail(
        "/adsblol/globe_history_2026/main/RELEASES.md",
        &[500, 500, 500, 500],
    );
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    // 2026-11-30 is not listed and could still appear: the refresh fails, and the
    // cached list answers.
    let rels = r
        .listed_at(date(2026, 11, 30), t0 + 7200, &Reporter::new(tx))
        .await
        .unwrap();
    assert!(rels.is_empty());
    assert!(matches!(rx.try_recv(), Ok(Progress::Warning { .. })));
}

// --- Live tests (network) ---------------------------------------------------

async fn live(day: Date, icao: &str, fixture_name: &str) {
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::open(dir.path()).unwrap();
    let r = Retriever::new(cache, RetrievalConfig::default()).unwrap();
    let none = Reporter::none();
    let rels = r
        .releases_for(day, SourceChoice::Only(Source::Prod), &none)
        .await
        .unwrap();
    let rel = rels.into_iter().find(|r| r.n == 0).unwrap();
    let f = r.fetch_trace(&rel, hex(icao), &none).await.unwrap();
    eprintln!(
        "{}: {} requests, {:.1} MB",
        rel.tag,
        f.requests,
        f.bytes as f64 / 1e6
    );
    assert!(!f.fallback_used);
    assert_eq!(found_bytes(&f), fixture(fixture_name));
    // Warm: one range request for the member (plus opening the release).
    std::fs::remove_file(match &f.outcome {
        TraceOutcome::Found { path, .. } => path,
        TraceOutcome::Absent => unreachable!(),
    })
    .unwrap();
    let f2 = r.fetch_trace(&rel, hex(icao), &none).await.unwrap();
    assert_eq!(found_bytes(&f2), fixture(fixture_name));
    assert!(f2.bytes < 2_000_000, "{f2:?}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "network: range-reads ~40 MB of a 2026 release from GitHub"]
async fn live_2026_split_release() {
    live(
        date(2026, 12, 8),
        "a4417d",
        "2026-12-08_prod_a4417d.json.gz",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "network: range-reads ~40 MB of a 2023 release from GitHub"]
async fn live_2023_single_tar() {
    live(
        date(2023, 9, 15),
        "a4417d",
        "2023-09-15_prod_a4417d.json.gz",
    )
    .await;
}

#[tokio::test]
async fn offline_days_say_so_in_plain_words() {
    let dir = tempfile::tempdir().unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let dead = format!("http://127.0.0.1:{port}");
    let cfg = RetrievalConfig {
        retry: RetryPolicy {
            attempts: 1,
            ..RetryPolicy::default()
        },
        endpoints: Endpoints {
            github: dead.clone(),
            raw: dead,
        },
        ..RetrievalConfig::default()
    };
    let r = Retriever::new(Cache::open(dir.path()).unwrap(), cfg).unwrap();
    let hex: Hex = "a4417d".parse().unwrap();
    let days =
        crate::fetch::fetch_days(&r, hex, &[DAY], SourceChoice::Best, &Reporter::default()).await;
    let text = days[0].result.as_ref().unwrap_err();
    assert!(
        text.starts_with("2026-12-08: no connection to GitHub. Check"),
        "{text}"
    );
    assert!(days[0].detail.as_ref().unwrap().contains("127.0.0.1"));
    assert!(!days[0].unpublished);
}
