//! Errors in plain words: what went wrong and what to do about it. The
//! technical text (`Display`) goes to the CLI's warnings and the app's log.

use std::io::ErrorKind;

use crate::Error;

/// What an error is about, for the reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Offline,
    Timeout,
    /// GitHub refuses for now (HTTP 429, or 403 where it means throttling).
    Throttled,
    /// The server failed (HTTP 5xx).
    Server,
    DiskFull,
    Denied,
    /// The archive does not look as expected.
    Archive,
    Other,
}

impl Error {
    pub fn kind(&self) -> Kind {
        match self {
            Self::Network(e) if e.is_connect() => Kind::Offline,
            Self::Network(e) if e.is_timeout() => Kind::Timeout,
            // A connection that broke off while reading.
            Self::Network(e) if e.is_request() || e.is_body() || e.is_decode() => Kind::Offline,
            Self::Http { status, .. } => http_kind(*status),
            Self::Io(e) => io_kind(e),
            Self::Layout(_) | Self::AssetChanged(_) | Self::Trace(_) => Kind::Archive,
            _ => Kind::Other,
        }
    }

    /// One or two short sentences for the user.
    pub fn explain(&self) -> String {
        match self.kind() {
            Kind::Offline => "no connection to GitHub. Check the internet connection, then generate again",
            Kind::Timeout => "GitHub did not answer in time. Generate again in a moment",
            Kind::Throttled => {
                "GitHub is limiting downloads from this connection. Wait a few minutes, then generate again"
            }
            Kind::Server => "GitHub has a problem at the moment. Generate again later",
            Kind::DiskFull => "the drive with the cache is full. Free some space or clear the cache",
            Kind::Denied => "the cache folder cannot be written to. Choose another cache folder",
            Kind::Archive => {
                "the archive is not in the expected form. Generate again later; if it stays, ALG may need an update"
            }
            Kind::Other => return self.to_string(),
        }
        .to_owned()
    }
}

fn http_kind(status: u16) -> Kind {
    match status {
        403 | 429 => Kind::Throttled,
        500.. => Kind::Server,
        _ => Kind::Other,
    }
}

fn io_kind(e: &std::io::Error) -> Kind {
    match e.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Kind::DiskFull,
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => Kind::Denied,
        _ => Kind::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_by_status_and_io_error() {
        let http = |status| Error::Http {
            url: "https://github.com/x".into(),
            status,
        };
        assert_eq!(http(429).kind(), Kind::Throttled);
        assert_eq!(http(403).kind(), Kind::Throttled);
        assert_eq!(http(503).kind(), Kind::Server);
        // Nothing better to say: the technical text.
        assert_eq!(http(404).explain(), "HTTP 404 from https://github.com/x");
        let io = |k: ErrorKind| Error::Io(k.into());
        assert_eq!(io(ErrorKind::StorageFull).kind(), Kind::DiskFull);
        assert_eq!(io(ErrorKind::PermissionDenied).kind(), Kind::Denied);
    }

    #[tokio::test]
    async fn a_refused_connection_reads_as_offline() {
        // A port that was free a moment ago: nothing listens there.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let e = crate::http::client()
            .unwrap()
            .get(format!("http://127.0.0.1:{port}/"))
            .send()
            .await
            .unwrap_err();
        let e = Error::from(e);
        assert_eq!(e.kind(), Kind::Offline);
        assert!(e.explain().starts_with("no connection"));
    }
}
