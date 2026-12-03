//! The connectivity service of ADR 0018: whether the node has a local network and whether it reaches the internet,
//! found by a slow probe on a thread of its own and asked for sooner when a real request fails. Whether each source's
//! service answers is what the sources say when the node asks them for their items ([`crate::node::Node`]).
//!
//! The probe sends nothing to anybody the household does not use:
//!
//! - The local network is there while the system has a route out of the machine: a UDP socket is connected to an
//!   address of the documentation ranges, which only asks the routing table and sends no packet.
//! - The internet is there while one of the hosts of the household's own items that need it answers a TCP connection:
//!   takes it (it is closed at once, before anything is sent) or refuses it, which a host that is reached but runs no
//!   server there does, so that one station whose server is down does not take the internet away. A household none of whose items name such a host has the
//!   internet while it has the route, as no tile depends on more.
//!
//! The probe looks every [`EVERY`] while the internet is there, every [`AWAY`] while it is not, and within [`SOON`]
//! of being asked.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How often the probe looks while the internet is there, and while it is not.
pub const EVERY: Duration = Duration::from_secs(300);
pub const AWAY: Duration = Duration::from_secs(30);
/// How soon a probe that was asked looks: often enough to follow a failing request, never more often.
pub const SOON: Duration = Duration::from_secs(10);
/// How long one host may take to take a connection.
const CONNECT: Duration = Duration::from_secs(5);
/// How many of the household's hosts are tried at each look.
const TRIED: usize = 3;

/// What the probe found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reach {
    /// Whether the machine has a network to reach anything beyond itself.
    pub local: bool,
    /// Whether the internet answers.
    pub internet: bool,
}

/// A host and port that the household's items name, which the probe may try.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Host {
    pub name: String,
    pub port: u16,
}

impl Host {
    /// The host of a URL, with its port or the scheme's.
    pub fn of(url: &str) -> Option<Self> {
        let uri: ureq::http::Uri = url.parse().ok()?;
        let name = uri.host()?.trim_start_matches('[').trim_end_matches(']');
        let port = uri.port_u16().or(match uri.scheme_str() {
            Some("https") => Some(443),
            Some("http") => Some(80),
            _ => None,
        })?;
        Some(Self {
            name: name.to_owned(),
            port,
        })
    }
}

/// What the node asks of the connectivity service. Tests give the node one of their own
/// ([`crate::Node::use_probe`]).
pub trait Probe: Send {
    /// What the probe found last; nothing before it first looked.
    fn reach(&self) -> Option<Reach>;
    /// A real request failed in a way that may be the network's: look soon.
    fn ask(&self) {}
    /// The hosts of the household's items that need the internet, in place of those given before.
    fn aim(&self, _hosts: Vec<Host>) {}
}

/// The probe of the system's network, which looks on a thread of its own; the thread ends with the probe.
pub struct SystemProbe {
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

#[derive(Default)]
struct State {
    found: Option<Reach>,
    hosts: Vec<Host>,
    asked: bool,
    stopped: bool,
}

impl SystemProbe {
    /// Starts the probe; it looks at once.
    pub fn new() -> Self {
        let shared = Arc::new(Shared::default());
        let looking = Arc::clone(&shared);
        // A probe whose thread cannot be started never finds anything, and the node then takes the internet for
        // there, as it does without a probe.
        let _ = std::thread::Builder::new()
            .name("connectivity".into())
            .spawn(move || look(&looking));
        Self { shared }
    }
}

impl Default for SystemProbe {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for SystemProbe {
    fn drop(&mut self) {
        if let Ok(mut state) = self.shared.state.lock() {
            state.stopped = true;
        }
        self.shared.wake.notify_all();
    }
}

impl Probe for SystemProbe {
    fn reach(&self) -> Option<Reach> {
        self.shared.state.lock().ok().and_then(|state| state.found)
    }

    fn ask(&self) {
        if let Ok(mut state) = self.shared.state.lock() {
            state.asked = true;
        }
        self.shared.wake.notify_all();
    }

    fn aim(&self, hosts: Vec<Host>) {
        if let Ok(mut state) = self.shared.state.lock() {
            state.hosts = hosts;
        }
    }
}

/// The probe's thread: looks, then waits for its interval or to be asked, until the probe is dropped.
fn look(shared: &Shared) {
    let mut last: Option<Instant> = None;
    loop {
        let hosts = {
            let Ok(mut state) = shared.state.lock() else {
                return;
            };
            loop {
                if state.stopped {
                    return;
                }
                let every = match state.found {
                    Some(Reach { internet: true, .. }) => EVERY,
                    _ => AWAY,
                };
                let due = match (last, state.asked) {
                    (None, _) => Duration::ZERO,
                    (Some(at), true) => SOON.saturating_sub(at.elapsed()),
                    (Some(at), false) => every.saturating_sub(at.elapsed()),
                };
                if due.is_zero() {
                    break;
                }
                state = match shared.wake.wait_timeout(state, due) {
                    Ok((state, _)) => state,
                    Err(_) => return,
                };
            }
            state.asked = false;
            state.hosts.clone()
        };
        last = Some(Instant::now());
        let found = check(&hosts);
        match shared.state.lock() {
            Ok(mut state) => state.found = Some(found),
            Err(_) => return,
        }
    }
}

/// Looks at the network once: the route, then the hosts.
fn check(hosts: &[Host]) -> Reach {
    let local = routed();
    let internet = local && (hosts.is_empty() || hosts.iter().take(TRIED).any(answers));
    Reach { local, internet }
}

/// Whether the system has a route out of the machine, by IPv4 or IPv6. Connecting a UDP socket only chooses the route
/// and the address it would leave from; nothing is sent.
fn routed() -> bool {
    let out = |bind: IpAddr, to: IpAddr| {
        let socket = UdpSocket::bind(SocketAddr::new(bind, 0)).ok()?;
        socket.connect(SocketAddr::new(to, 9)).ok()?;
        let from = socket.local_addr().ok()?.ip();
        Some(!from.is_loopback() && !from.is_unspecified())
    };
    // Addresses of the documentation ranges (RFC 5737, RFC 3849): no route is made for them, so only a default one
    // takes them.
    let v4 = out(
        IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)),
    );
    let v6 = || {
        out(
            IpAddr::V6(Ipv6Addr::UNSPECIFIED),
            IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1)),
        )
    };
    v4 == Some(true) || v6() == Some(true)
}

/// Whether a host answers a TCP connection, taking it or refusing it, at one of its addresses that are not of this
/// machine (threat model 4.11).
fn answers(host: &Host) -> bool {
    let Ok(addresses) = (host.name.as_str(), host.port).to_socket_addrs() else {
        return false;
    };
    (addresses.filter(|address| crate::http::away(address.ip()))).any(|address| {
        match TcpStream::connect_timeout(&address, CONNECT) {
            Ok(_) => true,
            Err(error) => error.kind() == std::io::ErrorKind::ConnectionRefused,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn a_host_is_taken_from_a_url_with_the_port_of_its_scheme() {
        let host = |name: &str, port| {
            Some(Host {
                name: name.into(),
                port,
            })
        };
        assert_eq!(
            Host::of("https://stream.example.com/a.mp3"),
            host("stream.example.com", 443)
        );
        assert_eq!(
            Host::of("http://icecast.example.org:8000/live"),
            host("icecast.example.org", 8000)
        );
        assert_eq!(Host::of("http://[2001:db8::1]/a"), host("2001:db8::1", 80));
        assert_eq!(Host::of("spotify:track:1"), None);
    }

    #[test]
    fn a_host_of_this_machine_is_never_tried() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let host = Host {
            name: "127.0.0.1".into(),
            port,
        };
        assert!(!answers(&host));
    }

    #[test]
    fn a_probe_ends_its_thread_when_it_is_dropped() {
        let probe = SystemProbe::new();
        probe.aim(Vec::new());
        probe.ask();
        drop(probe);
    }
}
