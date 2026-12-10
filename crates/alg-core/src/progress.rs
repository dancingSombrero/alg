//! Progress events from long-running core operations. The CLI prints them; the Tauri
//! shell forwards them to the UI (P4). Sending never blocks and never fails: a
//! dropped receiver just means nobody is listening.

use jiff::civil::Date;
use serde::Serialize;
use tokio::sync::mpsc::UnboundedSender;

/// A stage of retrieving one UTC day's trace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Finding the release(s) for the day.
    Resolving,
    /// Opening the release's assets.
    Opening,
    /// Building the per-day bucket index (coarse probing).
    Indexing,
    /// Narrowing down the target bucket (bisecting).
    Locating,
    /// Fetching and walking the bucket, extracting the trace.
    Fetching,
    /// Streaming the whole archive because probing failed.
    Fallback,
    /// Done for this day and release.
    Done,
}

/// One progress event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Progress {
    Stage {
        day: Date,
        release: Option<String>,
        stage: Stage,
    },
    /// Totals so far for a day and release.
    Transfer {
        day: Date,
        release: String,
        requests: u64,
        bytes: u64,
    },
    Warning {
        day: Option<Date>,
        message: String,
    },
}

/// Where progress events go. `Reporter::none()` discards them.
#[derive(Debug, Clone, Default)]
pub struct Reporter(Option<UnboundedSender<Progress>>);

impl Reporter {
    pub fn new(tx: UnboundedSender<Progress>) -> Self {
        Self(Some(tx))
    }

    pub fn none() -> Self {
        Self(None)
    }

    pub fn send(&self, p: Progress) {
        if let Some(tx) = &self.0 {
            let _ = tx.send(p);
        }
    }

    pub fn stage(&self, day: Date, release: Option<&str>, stage: Stage) {
        self.send(Progress::Stage {
            day,
            release: release.map(str::to_owned),
            stage,
        });
    }

    pub fn warning(&self, day: Option<Date>, message: impl Into<String>) {
        self.send(Progress::Warning {
            day,
            message: message.into(),
        });
    }
}
