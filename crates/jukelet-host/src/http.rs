//! The node's HTTPS client (ADR 0031): rustls with ring, the certificates of the system's store, and no connection to
//! a loopback address, at first or after a redirect, so that data from a source cannot make the node fetch its own
//! API (threat model 4.11). It connects directly, whatever proxy the environment names, so that this check sees every
//! address it connects to. The stream proxy and the sources that read from the internet use it (A-6).

#[cfg(feature = "native")]
use std::io::Read;
use std::sync::Arc;
#[cfg(feature = "native")]
use std::sync::OnceLock;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// How many requests the plugin of one source made of its service through this client. The node makes one for each
/// source and hands it to the program that makes the plugin ([`Plugins::source_of`](crate::node::Plugins::source_of)),
/// which counts in it every request it sends for that plugin: [`Requests::fetch`], [`Requests::fetch_feed`] and
/// [`Requests::exchange`] do. A request is counted when it is sent, whatever becomes of it; a redirect that the client
/// follows is not a request of the plugin and is not counted.
#[derive(Debug, Clone, Default)]
pub struct Requests(Arc<std::sync::atomic::AtomicU64>);

impl Requests {
    /// How many were counted so far.
    pub fn made(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }

    /// Counts one request that is about to be sent.
    pub fn count(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    /// [`fetch`], counted.
    pub fn fetch(&self, url: &str) -> Result<Vec<u8>, String> {
        self.count();
        fetch(url)
    }

    /// [`fetch_feed`], counted.
    pub fn fetch_feed(&self, url: &str) -> Result<Vec<u8>, String> {
        self.count();
        fetch_feed(url)
    }

    /// [`exchange`], counted.
    pub fn exchange(&self, request: &Outgoing) -> Result<Answer, Failed> {
        self.count();
        exchange(request)
    }
}

/// How long the client waits for a connection and for an answer.
#[cfg(feature = "native")]
const ANSWER: Duration = Duration::from_secs(15);

/// How long a [`fetch`] may take in all, and how large an answer it takes, so that a source's thread and its memory
/// stay bounded.
const FETCH: Duration = Duration::from_secs(8);
const LARGEST: u64 = 8 * 1024 * 1024;

/// How long a [`fetch_feed`] may take in all, and how large a feed it takes: the feed of a podcast that has run
/// for years lists every episode with its notes and may be several times as large as a directory's answer.
const FEED: Duration = Duration::from_secs(60);
const LARGEST_FEED: u64 = 16 * 1024 * 1024;

/// Fetches a URL with GET and gives its body, or says why it could not: for sources that read a directory, on
/// threads of their own (ADR 0031), within [`FETCH`] and up to [`LARGEST`] bytes. An answer other than 2xx is a
/// failure.
pub fn fetch(url: &str) -> Result<Vec<u8>, String> {
    fetch_within(url, FETCH, LARGEST)
}

/// Fetches a feed as [`fetch`] does a directory's answer, within [`FEED`] and up to [`LARGEST_FEED`] bytes.
pub fn fetch_feed(url: &str) -> Result<Vec<u8>, String> {
    fetch_within(url, FEED, LARGEST_FEED)
}

#[cfg(feature = "native")]
fn fetch_within(url: &str, within: Duration, largest: u64) -> Result<Vec<u8>, String> {
    let response = (agent().get(url).config())
        .timeout_global(Some(within))
        .build()
        .call()
        .map_err(|error| match store_problem() {
            Some(problem) => format!("{error} ({problem})"),
            None => error.to_string(),
        })?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("the server answered HTTP {}", status.as_u16()));
    }
    let mut body = Vec::new();
    response
        .into_body()
        .into_with_config()
        .limit(largest)
        .reader()
        .read_to_end(&mut body)
        .map_err(|error| error.to_string())?;
    Ok(body)
}

/// How long the request of an HTTP action may take in all, from the connection to the status of the answer.
#[cfg(feature = "native")]
const ACTION: Duration = Duration::from_secs(10);

pub use jukelet_core::request::Method;

/// The request of an HTTP action (F-ACT-4), with its secrets filled in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outgoing {
    pub method: jukelet_core::request::Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

/// Sends the request of an HTTP action and gives the status of the answer, whichever it is, or says why there was
/// none, within [`ACTION`]. The client is the node's: it connects to no loopback address, where the node's API
/// listens, and reaches the local network, as local integrations need (threat model 4.11). A
/// redirect is not followed: its status is the answer, so that a server cannot send the request, with its secrets,
/// somewhere else. The body of the answer is not read.
#[cfg(feature = "native")]
pub fn send(request: &Outgoing) -> Result<u16, Failed> {
    match call(request, ACTION) {
        Ok(response) => Ok(response.status().as_u16()),
        Err(error) => {
            let problem = store_problem().map_or(String::new(), |problem| format!(" ({problem})"));
            Err(Failed {
                said: format!("{error}{problem}"),
                kind: format!("{}{problem}", kind(&error)),
            })
        }
    }
}

/// Makes the request with the node's client, within `within` in all, and gives the answer without following a
/// redirect.
#[cfg(feature = "native")]
fn call(
    request: &Outgoing,
    within: Duration,
) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
    use jukelet_core::request::Method;
    let agent = agent();
    let url = request.url.as_str();
    fn prepared<B>(
        mut builder: ureq::RequestBuilder<B>,
        headers: &[(String, String)],
        within: Duration,
    ) -> ureq::RequestBuilder<B> {
        for (name, value) in headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        (builder.config())
            .timeout_global(Some(within))
            .max_redirects(0)
            .build()
    }
    let body = request.body.as_deref().unwrap_or_default().as_bytes();
    let headers = &request.headers;
    match (request.method, &request.body) {
        (Method::Get, _) => prepared(agent.get(url), headers, within).call(),
        (Method::Delete, None) => prepared(agent.delete(url), headers, within).call(),
        (Method::Delete, Some(_)) => prepared(agent.delete(url), headers, within)
            .force_send_body()
            .send(body),
        (Method::Post, _) => prepared(agent.post(url), headers, within).send(body),
        (Method::Put, _) => prepared(agent.put(url), headers, within).send(body),
        (Method::Patch, _) => prepared(agent.patch(url), headers, within).send(body),
    }
}

/// How long an [`exchange`] may take in all, and how large an answer it takes.
const EXCHANGE: Duration = Duration::from_secs(15);
const LARGEST_ANSWER: u64 = 4 * 1024 * 1024;

/// The answer to an [`exchange`]: whatever the server said, a refusal too.
#[derive(Clone, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    /// The headers of the answer whose values are text, their names in lower case, in the order they came.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// An answer may hold what a service gave for the asker alone, as tokens or a cookie, so it is shown by its status
/// and its size only.
impl core::fmt::Debug for Answer {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "Answer {{ status: {}, {} headers, {} bytes }}",
            self.status,
            self.headers.len(),
            self.body.len()
        )
    }
}

/// Sends a request and gives the answer with its headers and its body, whichever status it has, or says why there
/// was none: for a source that speaks to the API of its service, on a thread of its own (ADR 0031), within
/// [`EXCHANGE`] and up to [`LARGEST_ANSWER`] bytes. As for [`send`], no loopback address is reached and a redirect
/// is not followed, so that what the request carries, a token among it, goes nowhere but where it was sent.
pub fn exchange(request: &Outgoing) -> Result<Answer, Failed> {
    exchange_within(request, EXCHANGE, LARGEST_ANSWER)
}

/// An [`exchange`] with bounds of the test's choosing, so that the bounds are tested without waiting them out.
#[cfg(feature = "test-support")]
pub fn exchange_bounded(
    request: &Outgoing,
    within: Duration,
    largest: u64,
) -> Result<Answer, Failed> {
    exchange_within(request, within, largest)
}

#[cfg(feature = "native")]
fn exchange_within(request: &Outgoing, within: Duration, largest: u64) -> Result<Answer, Failed> {
    let failed = |said: String, kind: String| {
        let problem = store_problem().map_or(String::new(), |problem| format!(" ({problem})"));
        Failed {
            said: format!("{said}{problem}"),
            kind: format!("{kind}{problem}"),
        }
    };
    let response =
        call(request, within).map_err(|error| failed(error.to_string(), kind(&error)))?;
    let status = response.status().as_u16();
    let headers = (response.headers().iter())
        .filter_map(|(name, value)| {
            let value = value.to_str().ok()?;
            Some((name.as_str().to_ascii_lowercase(), value.to_owned()))
        })
        .collect();
    let mut body = Vec::new();
    response
        .into_body()
        .into_with_config()
        .limit(largest)
        .reader()
        .read_to_end(&mut body)
        .map_err(|error| {
            let kind = match error.get_ref().and_then(|inner| inner.downcast_ref()) {
                Some(ureq::Error::Timeout(_)) => "no answer in time",
                Some(ureq::Error::BodyExceedsLimit(_)) => "the answer is larger than is taken",
                _ => "the answer could not be read to its end",
            };
            failed(error.to_string(), kind.into())
        })?;
    Ok(Answer {
        status,
        headers,
        body,
    })
}

/// Why a request had no answer, as the client said it and as a kind of failure only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    /// The client's words, which may name the URL, its host or its path, in any form the client gives them.
    pub said: String,
    /// The kind of failure, which says nothing of the request: for a request whose URL must not be said.
    pub kind: String,
}

/// The kind of a failure of the client, in words that hold nothing of the request.
#[cfg(feature = "native")]
fn kind(error: &ureq::Error) -> String {
    match error {
        ureq::Error::Timeout(_) => "no answer in time".into(),
        ureq::Error::HostNotFound => "the host was not found".into(),
        ureq::Error::ConnectionFailed => "no connection could be made".into(),
        ureq::Error::Io(error) => format!("io: {}", error.kind()),
        ureq::Error::Tls(_)
        | ureq::Error::Pem(_)
        | ureq::Error::Rustls(_)
        | ureq::Error::TlsRequired => "TLS failed".into(),
        ureq::Error::BadUri(_) | ureq::Error::RequireHttpsOnly(_) => {
            "the URL cannot be used".into()
        }
        ureq::Error::Http(_) => "the request cannot be made".into(),
        ureq::Error::Protocol(_) | ureq::Error::LargeResponseHeader(..) => {
            "the answer was not HTTP".into()
        }
        _ => "the request failed".into(),
    }
}

/// Certificates the tests trust besides the system's, given before the client is first used.
#[cfg(feature = "test-support")]
static TRUSTED: std::sync::Mutex<Vec<Vec<u8>>> = std::sync::Mutex::new(Vec::new());

/// Whether the proxy may reach this machine, which only tests allow.
static THIS_MACHINE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Lets the proxy reach a server of the tests on this machine: trusts its authority, in DER, besides the system's,
/// and lets the proxy connect to a loopback address, which it otherwise refuses. It must be called before the node
/// first opens a stream.
#[cfg(feature = "test-support")]
pub fn reach_a_test_server(authority: &[u8]) {
    TRUSTED.lock().unwrap().push(authority.to_vec());
    THIS_MACHINE.store(true, Ordering::Release);
}

/// Lets the client reach a server of the tests on this machine over plain HTTP, which it otherwise refuses.
#[cfg(feature = "test-support")]
pub fn reach_this_machine() {
    THIS_MACHINE.store(true, Ordering::Release);
}

/// Resolves names as the system does and drops the addresses of this machine; a name that has no other is not
/// found.
#[cfg(feature = "native")]
#[derive(Debug, Default)]
struct Away(ureq::unversioned::resolver::DefaultResolver);

#[cfg(feature = "native")]
impl ureq::unversioned::resolver::Resolver for Away {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
        let found = self.0.resolve(uri, config, timeout)?;
        let mut kept = self.empty();
        for address in found.iter().filter(|address| away(address.ip())) {
            kept.push(*address);
        }
        if kept.is_empty() {
            return Err(ureq::Error::HostNotFound);
        }
        Ok(kept)
    }
}

/// Whether the proxy may connect to an address: not one of this machine, unless a test allowed it.
pub(crate) fn away(address: std::net::IpAddr) -> bool {
    let mapped = match address {
        std::net::IpAddr::V6(address) => address
            .to_ipv4_mapped()
            .map_or(std::net::IpAddr::V6(address), std::net::IpAddr::V4),
        address => address,
    };
    !(mapped.is_loopback() || mapped.is_unspecified()) || THIS_MACHINE.load(Ordering::Acquire)
}

/// What was wrong with the system's store of certificates when the client was made, if anything: no certificates,
/// or some that could not be read.
#[cfg(feature = "native")]
static STORE: OnceLock<Option<String>> = OnceLock::new();

/// What was wrong with the system's store of certificates, once the client has been made; for the node's log.
#[cfg(feature = "native")]
pub(crate) fn store_problem() -> Option<&'static str> {
    STORE.get().and_then(Option::as_deref)
}

/// The node's HTTPS client (ADR 0031): rustls with ring, and the certificates of the system's store, read once.
#[cfg(feature = "native")]
pub(crate) fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        let found = rustls_native_certs::load_native_certs();
        let problem = match (found.certs.is_empty(), found.errors.first()) {
            (true, _) => Some(
                "the system has no trusted certificates, so no stream over HTTPS can be opened; install them \
                 (on Debian and Raspberry Pi OS, the package ca-certificates)"
                    .to_owned(),
            ),
            (false, Some(error)) => Some(format!(
                "some of the system's certificates could not be read, so some streams over HTTPS may not open: {error}"
            )),
            (false, None) => None,
        };
        let _ = STORE.set(problem);
        #[allow(unused_mut)]
        let mut roots: Vec<_> = (found.certs.iter())
            .map(|certificate| ureq::tls::Certificate::from_der(certificate.as_ref()).to_owned())
            .collect();
        #[cfg(feature = "test-support")]
        roots.extend(
            (TRUSTED.lock().unwrap().iter())
                .map(|certificate| ureq::tls::Certificate::from_der(certificate).to_owned()),
        );
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .root_certs(ureq::tls::RootCerts::new_with_certs(&roots))
            .build();
        let config = ureq::Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .user_agent(concat!("Jukelet/", env!("CARGO_PKG_VERSION")))
            .timeout_connect(Some(ANSWER))
            .timeout_recv_response(Some(ANSWER))
            .timeout_per_read(Some(crate::proxy::SILENCE))
            .proxy(None)
            .build();
        ureq::Agent::with_parts(
            config,
            ureq::unversioned::transport::DefaultConnector::new(),
            Away::default(),
        )
    })
}

/// A host without the HTTPS client, such as the node in a browser: every request fails at once and says why.
#[cfg(not(feature = "native"))]
mod unavailable {
    use super::{Answer, Failed, Outgoing};
    use std::time::Duration;

    const WHY: &str = "this node has no HTTPS client";

    pub(super) fn fetch_within(_: &str, _: Duration, _: u64) -> Result<Vec<u8>, String> {
        Err(WHY.into())
    }

    pub(super) fn exchange_within(_: &Outgoing, _: Duration, _: u64) -> Result<Answer, Failed> {
        Err(Failed {
            said: WHY.into(),
            kind: WHY.into(),
        })
    }

    pub fn send(_: &Outgoing) -> Result<u16, Failed> {
        Err(Failed {
            said: WHY.into(),
            kind: WHY.into(),
        })
    }
}
#[cfg(not(feature = "native"))]
pub use unavailable::send;
#[cfg(not(feature = "native"))]
use unavailable::{exchange_within, fetch_within};

#[cfg(test)]
mod tests {
    use super::*;

    /// A request is counted when it is asked for, whatever becomes of it: one to this machine, which the client
    /// refuses, is counted, and so is each kind of request.
    #[test]
    fn requests_are_counted_as_they_are_asked_for() {
        let requests = Requests::default();
        let other = requests.clone();
        assert_eq!(requests.made(), 0);
        assert!(requests.fetch("https://127.0.0.1:9/").is_err());
        assert!(other.fetch_feed("https://127.0.0.1:9/feed").is_err());
        let asked = Outgoing {
            method: Method::Get,
            url: "https://127.0.0.1:9/me".into(),
            headers: Vec::new(),
            body: None,
        };
        assert!(requests.exchange(&asked).is_err());
        assert_eq!((requests.made(), other.made()), (3, 3));
        assert_eq!(Requests::default().made(), 0);
    }

    #[test]
    fn an_answer_is_shown_without_what_it_holds() {
        let answer = Answer {
            status: 200,
            headers: vec![("set-cookie".into(), "made-up-cookie".into())],
            body: b"{\"access_token\":\"made-up-token\"}".to_vec(),
        };
        let shown = format!("{answer:?}");
        assert!(!shown.contains("made-up"), "{shown}");
        assert!(shown.contains("200"), "{shown}");
    }
}
