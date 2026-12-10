//! HTTP for retrieval: a concurrency cap shared by every request, retries with
//! backoff on throttling and server errors, and transfer counters.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bytes::Bytes;
use reqwest::header::{HeaderMap, RETRY_AFTER};
use reqwest::{RequestBuilder, Response, StatusCode};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::{Error, Result};

/// Retry policy for throttling (429, and 403 where it means throttling), server
/// errors (5xx) and network errors.
#[derive(Debug, Clone)]
pub struct RetryPolicy {
    /// Attempts in all, including the first.
    pub attempts: u32,
    /// First delay; doubles on each retry.
    pub base: Duration,
    /// Upper bound for one delay, including a server's `Retry-After`.
    pub max: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            attempts: 5,
            base: Duration::from_millis(500),
            max: Duration::from_secs(30),
        }
    }
}

/// Request and byte counters.
#[derive(Debug, Default)]
pub struct Counters {
    pub requests: AtomicU64,
    pub bytes: AtomicU64,
}

impl Counters {
    pub fn snapshot(&self) -> (u64, u64) {
        (
            self.requests.load(Ordering::Relaxed),
            self.bytes.load(Ordering::Relaxed),
        )
    }
}

/// A completed response with its body read.
#[derive(Debug)]
pub struct Fetched {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Bytes,
}

/// The shared HTTP client for retrieval. Redirects are not followed: release
/// downloads redirect to short-lived signed URLs, which are resolved explicitly.
#[derive(Debug, Clone)]
pub struct Net {
    client: reqwest::Client,
    sem: Arc<Semaphore>,
    pub retry: RetryPolicy,
    pub counters: Arc<Counters>,
}

/// Strips the query (signatures) from a URL for messages.
pub fn redact(url: &str) -> &str {
    url.split('?').next().unwrap_or(url)
}

impl Net {
    /// `concurrency` caps requests in flight across everything using this `Net`.
    pub fn new(concurrency: usize, retry: RetryPolicy) -> Result<Self> {
        let client = reqwest::Client::builder()
            .user_agent(crate::http::USER_AGENT)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(60))
            .build()?;
        Ok(Self {
            client,
            sem: Arc::new(Semaphore::new(concurrency.max(1))),
            retry,
            counters: Arc::new(Counters::default()),
        })
    }

    pub fn client(&self) -> &reqwest::Client {
        &self.client
    }

    async fn permit(&self) -> OwnedSemaphorePermit {
        self.sem
            .clone()
            .acquire_owned()
            .await
            .expect("semaphore is never closed")
    }

    fn delay(&self, attempt: u32, headers: Option<&HeaderMap>) -> Duration {
        let backoff = self.retry.base * 2u32.saturating_pow(attempt);
        let server = headers
            .and_then(|h| h.get(RETRY_AFTER))
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(Duration::from_secs);
        server.unwrap_or(backoff).min(self.retry.max)
    }

    /// Sends a request and reads its body, retrying on network errors, 429, 5xx,
    /// and 403 when `forbidden_is_throttle` (github.com answers throttling with 403;
    /// the asset host answers an expired signature with 403, which is the caller's
    /// to handle). Other statuses are returned as they are.
    pub async fn fetch(
        &self,
        build: impl Fn(&reqwest::Client) -> RequestBuilder,
        forbidden_is_throttle: bool,
    ) -> Result<Fetched> {
        let mut attempt = 0;
        loop {
            let permit = self.permit().await;
            let result = async {
                let resp = build(&self.client).send().await?;
                let status = resp.status();
                let headers = resp.headers().clone();
                let body = resp.bytes().await?;
                Ok::<_, reqwest::Error>(Fetched {
                    status,
                    headers,
                    body,
                })
            }
            .await;
            drop(permit);
            self.counters.requests.fetch_add(1, Ordering::Relaxed);
            let retryable = match &result {
                Ok(f) => {
                    self.counters
                        .bytes
                        .fetch_add(f.body.len() as u64, Ordering::Relaxed);
                    f.status == StatusCode::TOO_MANY_REQUESTS
                        || f.status.is_server_error()
                        || (forbidden_is_throttle && f.status == StatusCode::FORBIDDEN)
                }
                Err(_) => true,
            };
            attempt += 1;
            if !retryable || attempt >= self.retry.attempts {
                return Ok(result?);
            }
            let headers = result.as_ref().ok().map(|f| &f.headers);
            tokio::time::sleep(self.delay(attempt - 1, headers)).await;
        }
    }

    /// Opens a streaming GET (for the full-download fallback). The permit is held
    /// until the returned stream is dropped. Retries only the request itself.
    pub async fn stream(&self, url: &str) -> Result<Streaming> {
        let mut attempt = 0;
        loop {
            let permit = self.permit().await;
            let result = self.client.get(url).send().await;
            self.counters.requests.fetch_add(1, Ordering::Relaxed);
            let retryable = match &result {
                Ok(r) => {
                    r.status() == StatusCode::TOO_MANY_REQUESTS || r.status().is_server_error()
                }
                Err(_) => true,
            };
            attempt += 1;
            if !retryable || attempt >= self.retry.attempts {
                let resp = result?;
                if !resp.status().is_success() {
                    return Err(Error::Http {
                        url: redact(url).to_owned(),
                        status: resp.status().as_u16(),
                    });
                }
                return Ok(Streaming {
                    resp,
                    _permit: permit,
                    counters: self.counters.clone(),
                });
            }
            drop(permit);
            let headers = result.as_ref().ok().map(|r| r.headers().clone());
            tokio::time::sleep(self.delay(attempt - 1, headers.as_ref())).await;
        }
    }
}

/// A response body being streamed.
pub struct Streaming {
    resp: Response,
    _permit: OwnedSemaphorePermit,
    counters: Arc<Counters>,
}

impl Streaming {
    /// The next chunk, or `None` at the end.
    pub async fn chunk(&mut self) -> Result<Option<Bytes>> {
        let c = self.resp.chunk().await?;
        if let Some(c) = &c {
            self.counters
                .bytes
                .fetch_add(c.len() as u64, Ordering::Relaxed);
        }
        Ok(c)
    }
}
