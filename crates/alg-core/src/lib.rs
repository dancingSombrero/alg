//! Core library for the ADS-B Log Generator (ALG).
//!
//! The core is UI-independent: the CLI (`alg-cli`) and the Tauri shell
//! (`app/src-tauri`) are thin layers over it. See `docs/DESIGN.md`.

pub mod cache;
pub mod trace;

/// Version of the core library, recorded in archive manifests.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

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
}

pub type Result<T> = std::result::Result<T, Error>;
