//! The connectivity service of ADR 0018: whether the node has a local network and whether it reaches the internet,
//! found by a slow probe on a thread of its own. The node asks it to look sooner when a real request fails: a source
//! that says it cannot reach its service, an output that refuses to start an item or a start that never becomes
//! audible. Whether each source's service answers is what the sources say when the node asks them for their items
//! ([`crate::node::Node`]).
//!
//! The probe sends nothing to anybody the household does not use:
//!
//! - The local network is there while the system has a route out of the machine: a UDP socket is connected to an
//!   address of the documentation ranges, which only asks the routing table and sends no packet.
//! - The internet is there while one of the hosts of the household's own items that need it answers a TCP connection:
//!   takes it (it is closed at once, before anything is sent) or refuses it, which a host that is reached but runs no
//!   server there does. At most [`TRIED`] hosts are tried at each look, from a different one each time; a host that
//!   failed while another answered is tried last from then on, so that a station that is gone does not take the
//!   internet away while another host answers. A household none of whose items name such a host has the internet
//!   while it has the route, as no tile depends on more; one whose only such host is gone sees the internet away.
//!
//! The probe looks every [`EVERY`] while the internet is there, every [`AWAY`] while it is not, and within [`SOON`]
//! of being asked.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use web_time::Instant;

/// How often the probe looks while the internet is there, and while it is not.
pub const EVERY: Duration = Duration::from_secs(300);
pub const AWAY: Duration = Duration::from_secs(30);
/// How soon a probe that was asked looks: often enough to follow a failing request, never more often.
pub const SOON: Duration = Duration::from_secs(10);
/// How long one host may take to take a connection.
const CONNECT: Duration = Duration::from_secs(5);
/// How many of the household's hosts are tried at each look.
pub const TRIED: usize = 3;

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
    /// The host of a URL, as the domain finds it for [`jukelet_domain::playback::Form::needs_internet`], with its port,
    /// or 443 for `https` and 80 for any other scheme or none.
    pub fn of(url: &str) -> Option<Self> {
        let (name, port) = jukelet_domain::playback::host_and_port(url);
        if name.is_empty() {
            return None;
        }
        let https = url
            .get(..8)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"));
        Some(Self {
            name: name.to_owned(),
            port: port.unwrap_or(if https { 443 } else { 80 }),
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
    /// The hosts changed since the last look: the next look is due at once.
    aimed: bool,
    stopped: bool,
    /// The thread ended.
    ended: bool,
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

    /// Hosts other than those given before are looked at at once: the first look, made when the probe started, may
    /// have had none (found by the review of A2).
    fn aim(&self, hosts: Vec<Host>) {
        if let Ok(mut state) = self.shared.state.lock()
            && state.hosts != hosts
        {
            state.hosts = hosts;
            state.aimed = true;
            self.shared.wake.notify_all();
        }
    }
}

/// The probe's thread: looks, then waits for its interval or to be asked, until the probe is dropped.
fn look(shared: &Shared) {
    looking(shared);
    if let Ok(mut state) = shared.state.lock() {
        state.ended = true;
    }
}

fn looking(shared: &Shared) {
    let mut last: Option<Instant> = None;
    let mut tried = Tried::default();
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
                    _ if state.aimed => Duration::ZERO,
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
            state.aimed = false;
            state.hosts.clone()
        };
        last = Some(Instant::now());
        let local = routed();
        let found = Reach {
            local,
            internet: local && tried.any(&hosts, answers),
        };
        match shared.state.lock() {
            Ok(mut state) => state.found = Some(found),
            Err(_) => return,
        }
    }
}

/// Which hosts the probe tries, in which order: at each look from the next one, and a host that failed while another
/// answered after all the others.
#[derive(Default)]
struct Tried {
    turn: usize,
    gone: std::collections::BTreeSet<Host>,
}

impl Tried {
    /// Whether one of at most [`TRIED`] of the hosts answers; none to try counts as an answer.
    fn any(&mut self, hosts: &[Host], answers: impl Fn(&Host) -> bool) -> bool {
        if hosts.is_empty() {
            return true;
        }
        self.gone.retain(|host| hosts.contains(host));
        let start = self.turn % hosts.len();
        self.turn = self.turn.wrapping_add(1);
        let rotated = hosts[start..].iter().chain(&hosts[..start]);
        let (gone, live): (Vec<&Host>, Vec<&Host>) =
            rotated.partition(|host| self.gone.contains(*host));
        let mut failed = Vec::new();
        for host in live.into_iter().chain(gone).take(TRIED) {
            if answers(host) {
                self.gone.remove(host);
                self.gone.extend(failed);
                return true;
            }
            failed.push(host.clone());
        }
        false
    }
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
        assert_eq!(
            Host::of("//stream.example/trojka.aac"),
            host("stream.example", 80)
        );
        assert_eq!(
            Host::of("HTTPS://Stream.example/a"),
            host("Stream.example", 443)
        );
    }

    #[test]
    fn a_host_that_failed_while_another_answered_is_tried_last() {
        let host = |name: &str| Host {
            name: name.into(),
            port: 443,
        };
        let hosts = [
            host("a.example"),
            host("gone.example"),
            host("c.example"),
            host("d.example"),
        ];
        let asked = std::cell::RefCell::new(Vec::new());
        let answers = |host: &Host| {
            asked.borrow_mut().push(host.name.clone());
            host.name != "gone.example"
        };
        let mut tried = Tried::default();
        // From the first, then from the second: the host that is gone fails before the third answers.
        assert!(tried.any(&hosts, answers));
        assert!(tried.any(&hosts, answers));
        assert_eq!(*asked.borrow(), ["a.example", "gone.example", "c.example"]);
        // From the third on, the host that is gone comes last and is not reached.
        asked.borrow_mut().clear();
        assert!(tried.any(&hosts, |host: &Host| host.name == "gone.example"
            || answers(host)));
        assert_eq!(*asked.borrow(), ["c.example"]);
        // Nobody answers: the internet is away.
        assert!(!tried.any(&hosts, |_: &Host| false));
        assert!(tried.any(&[], |_: &Host| false));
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
        probe.ask();
        let shared = Arc::clone(&probe.shared);
        drop(probe);
        let given = Instant::now();
        while !shared.state.lock().unwrap().ended {
            assert!(
                given.elapsed() < Duration::from_secs(10),
                "the thread still runs"
            );
            std::thread::yield_now();
        }
    }
}
