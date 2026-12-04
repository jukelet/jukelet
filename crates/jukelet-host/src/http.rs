//! The node's HTTPS client (ADR 0031): rustls with ring, the certificates of the system's store, and no connection to
//! a loopback address, at first or after a redirect, so that data from a source cannot make the node fetch its own
//! API (threat model 4.11). It connects directly, whatever proxy the environment names, so that this check sees every
//! address it connects to. The stream proxy and the sources that read from the internet use it (A-6).

use std::io::Read;
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// How long the client waits for a connection and for an answer.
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
const ACTION: Duration = Duration::from_secs(10);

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
pub fn send(request: &Outgoing) -> Result<u16, Failed> {
    use jukelet_core::request::Method;
    let agent = agent();
    let url = request.url.as_str();
    fn prepared<B>(
        mut builder: ureq::RequestBuilder<B>,
        headers: &[(String, String)],
    ) -> ureq::RequestBuilder<B> {
        for (name, value) in headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        (builder.config())
            .timeout_global(Some(ACTION))
            .max_redirects(0)
            .build()
    }
    let body = request.body.as_deref().unwrap_or_default().as_bytes();
    let headers = &request.headers;
    let answered = match (request.method, &request.body) {
        (Method::Get, _) => prepared(agent.get(url), headers).call(),
        (Method::Delete, None) => prepared(agent.delete(url), headers).call(),
        (Method::Delete, Some(_)) => prepared(agent.delete(url), headers)
            .force_send_body()
            .send(body),
        (Method::Post, _) => prepared(agent.post(url), headers).send(body),
        (Method::Put, _) => prepared(agent.put(url), headers).send(body),
        (Method::Patch, _) => prepared(agent.patch(url), headers).send(body),
    };
    match answered {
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

/// Why a request had no answer, as the client said it and as a kind of failure only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    /// The client's words, which may name the URL, its host or its path, in any form the client gives them.
    pub said: String,
    /// The kind of failure, which says nothing of the request: for a request whose URL must not be said.
    pub kind: String,
}

/// The kind of a failure of the client, in words that hold nothing of the request.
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
#[derive(Debug, Default)]
struct Away(ureq::unversioned::resolver::DefaultResolver);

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
static STORE: OnceLock<Option<String>> = OnceLock::new();

/// What was wrong with the system's store of certificates, once the client has been made; for the node's log.
pub(crate) fn store_problem() -> Option<&'static str> {
    STORE.get().and_then(Option::as_deref)
}

/// The node's HTTPS client (ADR 0031): rustls with ring, and the certificates of the system's store, read once.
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
