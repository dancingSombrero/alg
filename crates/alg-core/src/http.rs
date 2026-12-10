//! Shared HTTP client settings. See DESIGN.md, "Etiquette and robustness".

use std::time::Duration;

/// An honest User-Agent, sent with every request.
pub const USER_AGENT: &str = concat!(
    "alg/",
    env!("CARGO_PKG_VERSION"),
    " (ADS-B Log Generator; +https://github.com/dancingSombrero/alg)"
);

/// Builds the HTTP client used by the core: honest User-Agent, connect and read timeouts.
///
/// Responses are not transparently decompressed: downloads (the aircraft DB, trace
/// members) are kept byte-for-byte as published.
pub fn client() -> crate::Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(60))
        .build()?)
}
