//! `alg cache`: usage, clearing and pruning.

use std::io::{BufRead, IsTerminal, Write};

use alg_core::cache::{Cache, ClearScope, Removed, Retention};
use anyhow::bail;
use clap::Subcommand;
use jiff::Timestamp;
use jiff::civil::Date;

#[derive(Debug, Subcommand)]
pub enum CacheCommand {
    /// Print the cache root (creating and initialising it if needed).
    Path,
    /// Show what the cache holds and the free space on its volume.
    Info {
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Remove all downloaded data, or that of a range of UTC days.
    Clear {
        /// First UTC day to remove, YYYY-MM-DD (without --from and --to: everything).
        #[arg(long, requires = "to")]
        from: Option<Date>,
        /// Last UTC day to remove, YYYY-MM-DD.
        #[arg(long, requires = "from")]
        to: Option<Date>,
        /// Do not ask for confirmation.
        #[arg(long)]
        yes: bool,
    },
    /// Remove the least recently used days beyond a size or age limit.
    Prune {
        /// Largest size to keep, e.g. 500MB or 2GB.
        #[arg(long, value_parser = parse_size, required_unless_present = "max_age")]
        max_size: Option<u64>,
        /// Remove days not used for this many days, e.g. 180d.
        #[arg(long, value_parser = parse_age)]
        max_age: Option<u32>,
    },
}

/// `500MB`, `1.5GB`, `800kB` or plain bytes (decimal units).
fn parse_size(s: &str) -> Result<u64, String> {
    let t = s.trim().to_ascii_lowercase();
    let t = t.strip_suffix('b').unwrap_or(&t);
    let (number, unit) = match t.chars().last() {
        Some('k') => (&t[..t.len() - 1], 1e3),
        Some('m') => (&t[..t.len() - 1], 1e6),
        Some('g') => (&t[..t.len() - 1], 1e9),
        _ => (t, 1.0),
    };
    match number.trim().parse::<f64>() {
        Ok(n) if n.is_finite() && n >= 0.0 => Ok((n * unit) as u64),
        _ => Err("expected a size such as 500MB or 2GB".into()),
    }
}

fn parse_age(s: &str) -> Result<u32, String> {
    let t = s.trim();
    t.strip_suffix('d')
        .unwrap_or(t)
        .parse()
        .map_err(|_| "expected a number of days such as 180d".into())
}

fn human(n: u64) -> String {
    let n = n as f64;
    if n >= 1e9 {
        format!("{:.1} GB", n / 1e9)
    } else if n >= 1e6 {
        format!("{:.1} MB", n / 1e6)
    } else {
        format!("{:.0} kB", n / 1e3)
    }
}

pub fn run(cmd: &CacheCommand, cache: &Cache) -> anyhow::Result<()> {
    match cmd {
        CacheCommand::Path => println!("{}", cache.root().display()),
        CacheCommand::Info { json } => info(cache, *json)?,
        CacheCommand::Clear { from, to, yes } => {
            let scope = match (*from, *to) {
                (Some(from), Some(to)) if from > to => bail!("--from {from} is after --to {to}"),
                (Some(from), Some(to)) => ClearScope::Days { from, to },
                _ => ClearScope::All,
            };
            if !*yes && !confirm(cache, scope)? {
                println!("nothing removed");
                return Ok(());
            }
            report(&cache.clear(scope))?;
        }
        CacheCommand::Prune { max_size, max_age } => {
            let retention = Retention {
                max_bytes: *max_size,
                max_age_days: *max_age,
            };
            report(&cache.prune(retention, Timestamp::now()))?;
        }
    }
    Ok(())
}

fn info(cache: &Cache, json: bool) -> anyhow::Result<()> {
    let u = cache.usage();
    if json {
        println!("{}", serde_json::to_string_pretty(&u)?);
        return Ok(());
    }
    println!("cache:         {}", u.root.display());
    println!("total:         {}", human(u.total));
    println!("  aircraft DB: {}", human(u.aircraft_db));
    println!("  releases:    {}", human(u.releases));
    println!("  indexes:     {}", human(u.index));
    println!("  traces:      {}", human(u.traces));
    if u.fixtures > 0 {
        println!("  fixtures:    {} (never cleared)", human(u.fixtures));
    }
    if let (Some(a), Some(b)) = (u.days.first(), u.days.last()) {
        println!("days:          {} ({} to {})", u.days.len(), a.day, b.day);
    }
    if let Some(free) = u.free {
        println!("free space:    {}", human(free));
    }
    Ok(())
}

fn confirm(cache: &Cache, scope: ClearScope) -> anyhow::Result<bool> {
    let u = cache.usage();
    let what = match scope {
        ClearScope::All => format!("all downloaded data ({})", human(u.total - u.fixtures)),
        ClearScope::Days { from, to } => {
            let hit: Vec<_> = u
                .days
                .iter()
                .filter(|d| (from..=to).contains(&d.day))
                .collect();
            let bytes = hit.iter().map(|d| d.bytes).sum();
            format!("{} days, {from} to {to} ({})", hit.len(), human(bytes))
        }
    };
    if !std::io::stdin().is_terminal() {
        bail!("this would remove {what}; pass --yes to confirm");
    }
    eprint!("Remove {what} from {}? [y/N] ", u.root.display());
    std::io::stderr().flush()?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(matches!(line.trim(), "y" | "Y" | "yes"))
}

fn report(r: &Removed) -> anyhow::Result<()> {
    println!("removed {} days, {}", r.days, human(r.bytes));
    if !r.failed.is_empty() {
        bail!("could not remove:\n  {}", r.failed.join("\n  "));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_ages() {
        assert_eq!(parse_size("500MB"), Ok(500_000_000));
        assert_eq!(parse_size("1.5 gb"), Ok(1_500_000_000));
        assert_eq!(parse_size("1234"), Ok(1234));
        assert!(parse_size("lots").is_err() && parse_size("-1MB").is_err());
        assert_eq!(parse_age("180d"), Ok(180));
        assert_eq!(parse_age("7"), Ok(7));
        assert!(parse_age("6 months").is_err());
    }
}
