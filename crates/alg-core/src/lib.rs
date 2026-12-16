//! Core library for the ADS-B Log Generator (ALG).
//!
//! The core is UI-independent: the CLI (`alg-cli`) and the Tauri shell
//! (`app/src-tauri`) are thin layers over it. See `docs/DESIGN.md`.

pub mod aircraft;
pub mod analysis;
pub mod cache;
pub mod explain;
pub mod export;
pub mod fetch;
pub mod http;
pub mod import;
pub mod job;
pub mod progress;
pub mod report;
pub mod retrieval;
pub mod trace;
pub mod window;

#[cfg(test)]
mod testserver;
/// Version of the core library, recorded in archive manifests.
///
/// Fixed in this crate's own tests, so that a new version leaves the golden
/// files (which hold the version, and hashes of files that hold it) as they are.
pub const VERSION: &str = if cfg!(test) {
    "0.1.0"
} else {
    env!("CARGO_PKG_VERSION")
};

/// Errors produced by the core library.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("malformed trace: {0}")]
    Trace(String),
    #[error("cache: {0}")]
    Cache(String),
    #[error("aircraft database: {0}")]
    AircraftDb(String),
    #[error(transparent)]
    Resolve(#[from] aircraft::ResolveError),
    #[error("network: {0}")]
    Network(#[from] reqwest::Error),
    #[error("HTTP {status} from {url}")]
    Http { url: String, status: u16 },
    #[error("retrieval: {0}")]
    Retrieval(String),
    #[error("no release for {day}: {detail}")]
    NoRelease {
        day: jiff::civil::Date,
        detail: String,
    },
    /// Probing could not make sense of the archive layout; the full-download
    /// fallback applies.
    #[error("archive layout: {0}")]
    Layout(String),
    /// A release asset changed since it was indexed.
    #[error("release asset changed: {0}")]
    AssetChanged(String),
    #[error("export: {0}")]
    Export(String),
}

pub type Result<T> = std::result::Result<T, Error>;
