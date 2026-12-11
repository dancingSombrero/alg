//! Release lists (`RELEASES.md` of each `adsblol/globe_history_<year>` repository)
//! and release selection. See DESIGN.md, "Archival data retrieval", step 1.
//!
//! `RELEASES.md` lists every release with a rounded size (`MB` in 2023, `MiB`
//! later), one line per UTC day:
//!
//! ```text
//! - 2026-12-08 [planes-readsb-staging-0 (2115 MiB)](https://github.com/adsblol/globe_history_2026/releases/tag/v2026.12.08-planes-readsb-staging-0#assets) [...]
//! ```
//!
//! Reading it costs one ~150 KB request per year and no GitHub API calls. The rounded
//! sizes are good enough to pick the larger of prod and staging; exact part sizes
//! come from the assets themselves.

use std::fmt;
use std::str::FromStr;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// The first day in the archives.
pub const FIRST_DAY: Date = jiff::civil::date(2023, 2, 16);

/// A release's data source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Prod,
    Staging,
    Mlatonly,
    /// Only in 2023.
    Test,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Prod => "prod",
            Self::Staging => "staging",
            Self::Mlatonly => "mlatonly",
            Self::Test => "test",
        }
    }
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Source {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        Ok(match s {
            "prod" => Self::Prod,
            "staging" => Self::Staging,
            "mlatonly" => Self::Mlatonly,
            "test" => Self::Test,
            _ => return Err(Error::Retrieval(format!("unknown source {s:?}"))),
        })
    }
}

/// One release: one UTC day, one source, one upload (`-N`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    /// `v2026.12.08-planes-readsb-prod-0`
    pub tag: String,
    pub day: Date,
    pub source: Source,
    /// The `-N` suffix. Usually 0; 2023 has many `-1` re-uploads.
    pub n: u32,
    /// The year of the repository that lists it (`globe_history_<year>`). Near New
    /// Year this can differ from the day's year.
    pub repo_year: i16,
    /// The listed size, rounded; for choosing between releases only.
    pub approx_bytes: u64,
}

impl Release {
    pub fn repo(&self) -> String {
        format!("adsblol/globe_history_{}", self.repo_year)
    }
}

/// Splits a tag `vYYYY.MM.DD-planes-readsb-<source>-<n>` into its parts.
pub fn parse_tag(tag: &str) -> Option<(Date, Source, u32)> {
    let rest = tag.strip_prefix('v')?;
    let (d, rest) = rest.split_at_checked(10)?;
    let day: Date = d.replace('.', "-").parse().ok()?;
    let rest = rest.strip_prefix("-planes-readsb-")?;
    let (source, n) = rest.rsplit_once('-')?;
    Some((day, source.parse().ok()?, n.parse().ok()?))
}

/// The release tag for a day, source and upload number.
pub fn tag_for(day: Date, source: Source, n: u32) -> String {
    format!("v{}-planes-readsb-{source}-{n}", day.strftime("%Y.%m.%d"))
}

fn parse_size(s: &str) -> Option<u64> {
    let (num, unit) = s.trim().split_once(' ')?;
    let num: f64 = num.trim().parse().ok()?;
    let mult = match unit.trim() {
        "B" => 1.0,
        "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "KiB" => 1024.0,
        "MiB" => 1024.0 * 1024.0,
        "GiB" => 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((num * mult) as u64)
}

/// Parses a `RELEASES.md`. Links that are not release tags are ignored.
pub fn parse_releases_md(text: &str, repo_year: i16) -> Vec<Release> {
    let mut out = Vec::new();
    for line in text.lines() {
        // Each link: "[label (size unit)](url)".
        let mut rest = line;
        while let Some(open) = rest.find('[') {
            rest = &rest[open + 1..];
            let Some(close) = rest.find("](") else { break };
            let label = &rest[..close];
            let after = &rest[close + 2..];
            let Some(end) = after.find(')') else { break };
            let url = &after[..end];
            rest = &after[end + 1..];
            let Some(tag_start) = url.find("/releases/tag/") else {
                continue;
            };
            let tag = &url[tag_start + "/releases/tag/".len()..];
            let tag = tag.split(['#', '?']).next().unwrap_or("");
            let Some((day, source, n)) = parse_tag(tag) else {
                continue;
            };
            let approx_bytes = label
                .rfind('(')
                .and_then(|i| label[i + 1..].strip_suffix(')'))
                .and_then(parse_size)
                .unwrap_or(0);
            out.push(Release {
                tag: tag.to_owned(),
                day,
                source,
                n,
                repo_year,
                approx_bytes,
            });
        }
    }
    out
}

/// Which release(s) to use for a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceChoice {
    /// The larger of prod and staging (the upstream advice).
    #[default]
    Best,
    /// One source only.
    Only(Source),
    /// The best release of each of prod, staging and mlatonly that exists, for
    /// merging points across sources.
    Merge,
}

impl fmt::Display for SourceChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Best => f.write_str("--source best (prod or staging)"),
            Self::Only(s) => write!(f, "--source {s}"),
            Self::Merge => f.write_str("--merge (prod, staging, mlatonly)"),
        }
    }
}

/// The repositories that may list a day: its own year's, plus the next year's for
/// December days and the previous year's for January days (the year repositories
/// overlap around New Year; `globe_history_2026` starts with 2025-12-14).
pub fn candidate_repo_years(day: Date) -> Vec<i16> {
    let y = day.year();
    let mut years = vec![y];
    if day.month() == 12 {
        years.push(y + 1);
    }
    if day.month() == 1 && y > FIRST_DAY.year() {
        years.push(y - 1);
    }
    years
}

/// Picks the release(s) for `day` from everything the repositories list.
///
/// Within a source the largest listed size wins, then the lower `-N`. For
/// [`SourceChoice::Best`], prod wins a tie with staging. A tag listed by two
/// repositories is taken from the day's own year.
pub fn select(all: &[Release], day: Date, choice: SourceChoice) -> Result<Vec<Release>> {
    let mut cands: Vec<&Release> = all.iter().filter(|r| r.day == day).collect();
    // De-duplicate tags listed in two repositories.
    cands.sort_by_key(|r| (r.tag.clone(), r.repo_year != day.year()));
    cands.dedup_by(|a, b| a.tag == b.tag);

    let best_of = |sources: &[Source]| -> Option<Release> {
        cands
            .iter()
            .filter(|r| sources.contains(&r.source))
            .max_by_key(|r| {
                (
                    r.approx_bytes,
                    r.source == Source::Prod,
                    std::cmp::Reverse(r.n),
                )
            })
            .map(|r| (*r).clone())
    };
    let available = || {
        let mut s: Vec<String> = cands.iter().map(|r| r.tag.clone()).collect();
        s.sort();
        if s.is_empty() {
            "none".to_owned()
        } else {
            s.join(", ")
        }
    };
    let picked: Vec<Release> = match choice {
        SourceChoice::Best => best_of(&[Source::Prod, Source::Staging])
            .into_iter()
            .collect(),
        SourceChoice::Only(s) => best_of(&[s]).into_iter().collect(),
        SourceChoice::Merge => [Source::Prod, Source::Staging, Source::Mlatonly]
            .iter()
            .filter_map(|s| best_of(&[*s]))
            .collect(),
    };
    if picked.is_empty() {
        return Err(Error::NoRelease {
            day,
            detail: format!("none matches {choice}; listed: {}", available()),
        });
    }
    Ok(picked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    const MD_2026: &str = "\
# Releases
# 2026-12
- 2026-12-08 [planes-readsb-staging-0 (2115 MiB)](https://github.com/adsblol/globe_history_2026/releases/tag/v2026.12.08-planes-readsb-staging-0#assets) [planes-readsb-prod-0 (3446 MiB)](https://github.com/adsblol/globe_history_2026/releases/tag/v2026.12.08-planes-readsb-prod-0#assets) [planes-readsb-mlatonly-0 (978 MiB)](https://github.com/adsblol/globe_history_2026/releases/tag/v2026.12.08-planes-readsb-mlatonly-0#assets)
- 2026-12-06 [planes-readsb-staging-0 (2953 MiB)](https://github.com/adsblol/globe_history_2026/releases/tag/v2026.12.06-planes-readsb-staging-0#assets) [planes-readsb-prod-0 (2952 MiB)](https://github.com/adsblol/globe_history_2026/releases/tag/v2026.12.06-planes-readsb-prod-0#assets)
# 2025-12
- 2025-12-18 [planes-readsb-prod-0 (3149 MiB)](https://github.com/adsblol/globe_history_2026/releases/tag/v2025.12.18-planes-readsb-prod-0#assets) [planes-readsb-mlatonly-0 (88 MiB)](https://github.com/adsblol/globe_history_2026/releases/tag/v2025.12.18-planes-readsb-mlatonly-0#assets)
- 2025-12-17 [planes-readsb-mlatonly-0 (92 MiB)](https://github.com/adsblol/globe_history_2026/releases/tag/v2025.12.17-planes-readsb-mlatonly-0#assets)
- not a release [link](https://example.com/x) [planes (1 MiB)](https://github.com/x/releases/tag/nonsense#assets)
";

    const MD_2023: &str = "\
- 2023-09-15 [planes-readsb-staging-0 (1776 MB)](https://github.com/adsblol/globe_history_2023/releases/tag/v2023.09.15-planes-readsb-staging-0#assets) [planes-readsb-prod-1 (1776 MB)](https://github.com/adsblol/globe_history_2023/releases/tag/v2023.09.15-planes-readsb-prod-1#assets) [planes-readsb-prod-0 (1776 MB)](https://github.com/adsblol/globe_history_2023/releases/tag/v2023.09.15-planes-readsb-prod-0#assets)
";

    #[test]
    fn parses_tags() {
        assert_eq!(
            parse_tag("v2026.12.08-planes-readsb-prod-0"),
            Some((date(2026, 12, 8), Source::Prod, 0))
        );
        assert_eq!(
            parse_tag("v2023.09.15-planes-readsb-mlatonly-1"),
            Some((date(2023, 9, 15), Source::Mlatonly, 1))
        );
        assert_eq!(parse_tag("v2026.13.08-planes-readsb-prod-0"), None);
        assert_eq!(parse_tag("v2026.12.08-planes-readsb-other-0"), None);
        assert_eq!(parse_tag("2026.12.08-planes-readsb-prod-0"), None);
        assert_eq!(
            tag_for(date(2026, 1, 2), Source::Staging, 1),
            "v2026.01.02-planes-readsb-staging-1"
        );
    }

    #[test]
    fn parses_releases_md() {
        let r = parse_releases_md(MD_2026, 2026);
        assert_eq!(r.len(), 8);
        assert_eq!(r[1].tag, "v2026.12.08-planes-readsb-prod-0");
        assert_eq!(r[1].approx_bytes, 3446 * 1024 * 1024);
        assert_eq!(r[1].repo_year, 2026);
        assert_eq!(r[1].repo(), "adsblol/globe_history_2026");
        assert_eq!(r[5].day, date(2025, 12, 18));
        let r = parse_releases_md(MD_2023, 2023);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].approx_bytes, 1_776_000_000);
    }

    #[test]
    fn selection() {
        let mut all = parse_releases_md(MD_2026, 2026);
        all.extend(parse_releases_md(MD_2023, 2023));
        let tags = |day, choice| -> Vec<String> {
            select(&all, day, choice)
                .unwrap()
                .into_iter()
                .map(|r| r.tag)
                .collect()
        };
        // Larger of prod and staging.
        assert_eq!(
            tags(date(2026, 12, 8), SourceChoice::Best),
            ["v2026.12.08-planes-readsb-prod-0"]
        );
        assert_eq!(
            tags(date(2026, 12, 6), SourceChoice::Best),
            ["v2026.12.06-planes-readsb-staging-0"]
        );
        // Ties: prod over staging, then -0 over -1.
        assert_eq!(
            tags(date(2023, 9, 15), SourceChoice::Best),
            ["v2023.09.15-planes-readsb-prod-0"]
        );
        assert_eq!(
            tags(date(2026, 12, 8), SourceChoice::Only(Source::Staging)),
            ["v2026.12.08-planes-readsb-staging-0"]
        );
        assert_eq!(
            tags(date(2026, 12, 8), SourceChoice::Merge),
            [
                "v2026.12.08-planes-readsb-prod-0",
                "v2026.12.08-planes-readsb-staging-0",
                "v2026.12.08-planes-readsb-mlatonly-0"
            ]
        );
        // Only mlatonly listed: Best fails and says what exists.
        let err = select(&all, date(2025, 12, 17), SourceChoice::Best)
            .unwrap_err()
            .to_string();
        assert!(err.contains("mlatonly-0"), "{err}");
        assert!(select(&all, date(2026, 12, 7), SourceChoice::Best).is_err());
    }

    #[test]
    fn same_tag_in_two_repositories_prefers_the_days_year() {
        let mut all = parse_releases_md(MD_2026, 2026);
        let mut twin = all[5].clone(); // 2025-12-18 prod, listed by the 2026 repo
        twin.repo_year = 2025;
        all.push(twin);
        let r = select(&all, date(2025, 12, 18), SourceChoice::Best).unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].repo_year, 2025);
    }

    #[test]
    fn repo_years() {
        assert_eq!(candidate_repo_years(date(2026, 6, 1)), [2026]);
        assert_eq!(candidate_repo_years(date(2025, 12, 20)), [2025, 2026]);
        assert_eq!(candidate_repo_years(date(2026, 1, 2)), [2026, 2025]);
        assert_eq!(candidate_repo_years(date(2023, 2, 16)), [2023]);
    }
}
