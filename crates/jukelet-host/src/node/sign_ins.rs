//! The sign-ins the node began and waits for (F-SRC-9). Each has a state of the node's, which the service gives back
//! with its answer: the address a person copies has it, and so has the node's page `/accounts/finish`, to which the
//! project's relay page sends the browser back when the state names that page's origin (ADR 0039). The state is
//! `<check>` or `<check>.<base64url of the origin>`; the check is random, so that nobody who did not see the address
//! of the sign-in can answer it.
//!
//! The node keeps, for each account, the sign-in begun last, for [`WAITS`], and for as long again at most while its
//! source asks its service about an answer. An answer given with a state is taken once, from the node's page and from
//! the command line alike: the first answer is the one handed to the source, and another one with the same state is
//! refused until the source found the first not to be the answer or could not ask its service about it.

use jukelet_domain::id::ConfigKey;
use std::time::Duration;

/// How many random bytes the check of a state is made of: 128 bits, as many as nobody guesses.
const CHECK_BYTES: usize = 16;

/// How long a sign-in that was begun waits for its answer: the service's code holds for ten minutes as well.
pub(super) const WAITS: Duration = Duration::from_secs(10 * 60);

/// The longest origin a sign-in is begun with: a host name is at most 253 bytes, and the state that carries the
/// origin stays well within what a source takes.
const ORIGIN_MOST: usize = 255;

/// A new check: random bytes of the system's, in base64url without padding.
pub(super) fn check() -> Result<String, String> {
    let mut bytes = [0; CHECK_BYTES];
    crate::identity::random(&mut bytes)?;
    Ok(base64url(&bytes))
}

/// The state of a sign-in: the check alone, or with the origin of the page the answer is to come back to.
pub(super) fn state(check: &str, origin: Option<&str>) -> String {
    match origin {
        Some(origin) => format!("{check}.{}", base64url(origin.as_bytes())),
        None => check.into(),
    }
}

/// Bytes in base64url without padding (RFC 4648, section 5).
pub(super) fn base64url(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let joined = (group.iter().enumerate()).fold(0u32, |joined, (at, byte)| {
            joined | u32::from(*byte) << (16 - 8 * at)
        });
        for at in 0..=group.len() {
            text.push(char::from(LETTERS[(joined >> (18 - 6 * at)) as usize & 63]));
        }
    }
    text
}

/// Why the origin a sign-in is begun with is not one the service's answer may be sent back to, as a word for the
/// refusal: none when it is.
///
/// It must be the origin of the node's page that asks (`page`, the request's `Origin`), so that nobody begins a
/// sign-in that sends the answer to a page of another device. And its host must be one that the relay page sends a
/// browser back to, by the same rule: an address of loopback, of a private network or of a link, a name of one
/// label, or a name under `local`, `lan`, `home`, `home.arpa`, `internal` or `localhost`. The origin is written as a
/// browser writes it: a scheme of `http` or `https`, the host in lower case, a port only where it is not the
/// scheme's own, and nothing after it.
pub(super) fn refuse_origin(origin: &str, page: Option<&str>) -> Option<&'static str> {
    if page != Some(origin) {
        return Some("origin-not-the-page");
    }
    if origin.len() > ORIGIN_MOST || !local_origin(origin) {
        return Some("origin-not-local");
    }
    None
}

/// Whether `origin` is an origin as a browser writes it, of a host the relay page sends a browser back to.
fn local_origin(origin: &str) -> bool {
    let Some((scheme, authority)) = origin.split_once("://") else {
        return false;
    };
    let default = match scheme {
        "http" => "80",
        "https" => "443",
        _ => return false,
    };
    // The host and the port: an address of the sixth version has its colons inside the brackets.
    let (host, port) = match authority.strip_prefix('[') {
        Some(inside) => match inside.split_once(']') {
            Some((inside, after)) => (&authority[..inside.len() + 2], after),
            None => return false,
        },
        None => match authority.split_once(':') {
            Some((host, _)) => (host, &authority[host.len()..]),
            None => (authority, ""),
        },
    };
    let port = match port.strip_prefix(':') {
        None => port.is_empty(),
        Some(digits) => {
            !digits.is_empty()
                && digits != default
                && !digits.starts_with('0')
                && digits.bytes().all(|byte| byte.is_ascii_digit())
                && digits.parse::<u16>().is_ok()
        }
    };
    port && local_host(host)
}

/// Whether a host, as a browser writes it in an origin, is on a local network as the relay page takes it.
fn local_host(host: &str) -> bool {
    if let Some(inside) = host.strip_prefix('[') {
        let Some(inside) = inside.strip_suffix(']') else {
            return false;
        };
        let written = !inside.is_empty()
            && (inside.bytes()).all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f' | b':' | b'.'));
        // Loopback, a unique local address (fc00::/7) or one of a link (fe80::/10), as the relay page tells them.
        let group = inside.split(':').next().unwrap_or_default();
        let unique_local = group.len() == 4 && matches!(&group[..2], "fc" | "fd");
        let of_a_link = group.len() == 4 && matches!(&group[..3], "fe8" | "fe9" | "fea" | "feb");
        return written && (inside == "::1" || unique_local || of_a_link);
    }
    let parts: Vec<&str> = host.split('.').collect();
    let numbers: Option<Vec<u8>> = (parts.iter())
        .map(|part| match part.len() > 1 && part.starts_with('0') {
            true => None,
            false => part.parse::<u8>().ok(),
        })
        .collect();
    if let Some(numbers) = numbers.filter(|numbers| numbers.len() == 4) {
        return match numbers[..2] {
            [127 | 10, _] => true,
            [172, second] => (16..=31).contains(&second),
            [192, 168] | [169, 254] => true,
            _ => false,
        };
    }
    if parts
        .iter()
        .all(|part| part.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return false;
    }
    // A name of letters, digits and hyphens in lower case; one written with its last dot is the same name.
    let name = host.strip_suffix('.').unwrap_or(host);
    let labels: Vec<&str> = name.split('.').collect();
    let written = (labels.iter()).all(|label| {
        !label.is_empty()
            && (label.bytes())
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    });
    let local = labels.len() == 1
        || [
            ".local",
            ".lan",
            ".home",
            ".home.arpa",
            ".internal",
            ".localhost",
        ]
        .iter()
        .any(|suffix| name.ends_with(suffix));
    written && local
}

/// A sign-in that was begun and waits for its answer.
#[derive(Debug)]
pub(super) struct Waiting {
    pub(super) source: ConfigKey,
    pub(super) account: String,
    state: String,
    /// Until when, in the node's running time, an answer is taken.
    until: Duration,
    /// The answer given with the state, once one was.
    answer: Option<String>,
    /// Whether the source is asking its service about an answer: it is called again past [`WAITS`], for as long
    /// again at most, as a service that has not answered by then will not.
    pub(super) asking: bool,
    /// Whether the sign-in signed the account in: an answer brought again is told so, and changes nothing.
    pub(super) signed_in: bool,
}

/// The sign-ins the node waits for: the one begun last for each account.
#[derive(Debug, Default)]
pub(super) struct SignIns {
    waiting: Vec<Waiting>,
}

/// Why an answer given with a state is not handed on.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum NotTaken {
    /// No sign-in waits for the state.
    NotBegun,
    /// The state was given with another answer first.
    Answered,
}

impl SignIns {
    /// A sign-in was begun: it takes the place of one begun before for the account.
    pub(super) fn begun(
        &mut self,
        (source, account): (&ConfigKey, &str),
        state: String,
        now: Duration,
    ) {
        self.waiting
            .retain(|waiting| waiting.live(now) && !waiting.of(source, account));
        self.waiting.push(Waiting {
            source: source.clone(),
            account: account.into(),
            state,
            until: now + WAITS,
            answer: None,
            asking: false,
            signed_in: false,
        });
    }

    /// The sign-in that waits for the account, if one does.
    pub(super) fn of_account(
        &mut self,
        (source, account): (&ConfigKey, &str),
        now: Duration,
    ) -> Option<&mut Waiting> {
        (self.waiting.iter_mut()).find(|waiting| waiting.of(source, account) && waiting.live(now))
    }

    /// The sign-in that waits for an answer with `state`, which takes `answer` from now on; with `of`, only that
    /// account's, so that an answer brought for one account is never taken for another. Every state the node keeps
    /// is compared whole, in a time that does not say how much of one was guessed right.
    pub(super) fn answered(
        &mut self,
        state: &str,
        answer: &str,
        now: Duration,
        of: Option<(&ConfigKey, &str)>,
    ) -> Result<&mut Waiting, NotTaken> {
        let found = (self.waiting.iter())
            .enumerate()
            .fold(None, |found, (at, waiting)| {
                match crate::identity::same(waiting.state.as_bytes(), state.as_bytes()) {
                    true => Some(at),
                    false => found,
                }
            });
        let waiting = found
            .map(|at| &mut self.waiting[at])
            .filter(|waiting| waiting.live(now))
            .filter(|waiting| of.is_none_or(|(source, account)| waiting.of(source, account)))
            .ok_or(NotTaken::NotBegun)?;
        match &waiting.answer {
            Some(taken) if !crate::identity::same(taken.as_bytes(), answer.as_bytes()) => {
                Err(NotTaken::Answered)
            }
            Some(_) => Ok(waiting),
            None => {
                waiting.answer = Some(answer.into());
                Ok(waiting)
            }
        }
    }

    /// The sign-in of the account is over: it was refused, the account was signed out, or the source no longer has
    /// it.
    pub(super) fn end(&mut self, (source, account): (&ConfigKey, &str)) {
        self.waiting.retain(|waiting| !waiting.of(source, account));
    }
}

impl Waiting {
    fn of(&self, source: &ConfigKey, account: &str) -> bool {
        &self.source == source && self.account == account
    }

    /// Whether the sign-in still takes an answer: within its time, or while its source asks its service, for as
    /// long again at most.
    fn live(&self, now: Duration) -> bool {
        now < self.until || (self.asking && now < self.until + WAITS)
    }

    /// The answer it took did not sign the account in, as it was not the answer or the source could not ask its
    /// service about it: it takes another, or the same again.
    pub(super) fn take_another(&mut self) {
        self.answer = None;
        self.asking = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_are_written_in_base64url_without_padding() {
        // The vectors of RFC 4648, section 10, without their padding, and letters only base64url has.
        for (bytes, text) in [
            ("", ""),
            ("f", "Zg"),
            ("fo", "Zm8"),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg"),
            ("fooba", "Zm9vYmE"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64url(bytes.as_bytes()), text);
        }
        assert_eq!(base64url(&[0xfb, 0xff, 0xbf]), "-_-_");
    }

    #[test]
    fn a_check_is_new_each_time_and_a_state_of_it_is_one_a_source_takes() {
        let (one, two) = (check().unwrap(), check().unwrap());
        assert_ne!(one, two);
        assert_eq!(one.len(), 22);
        assert!(!one.contains('.'));
        assert_eq!(state(&one, None), one);
        let back = state(&one, Some("http://192.0.2.7:7878"));
        assert_eq!(back, format!("{one}.aHR0cDovLzE5Mi4wLjIuNzo3ODc4"));
        for state in [one, back] {
            assert!(jukelet_plugin_api::sign_in::valid_state(&state), "{state}");
        }
        // The longest origin taken still makes a state a source takes.
        let longest = format!("https://{}.lan", "a".repeat(ORIGIN_MOST - 12));
        assert_eq!(longest.len(), ORIGIN_MOST);
        assert!(jukelet_plugin_api::sign_in::valid_state(&state(
            &check().unwrap(),
            Some(&longest)
        )));
    }

    #[test]
    fn an_answer_comes_back_only_to_the_page_that_asks_on_a_local_network() {
        for origin in [
            "http://192.168.1.20:7878",
            "http://10.0.0.7",
            "http://172.16.0.1:8080",
            "http://172.31.255.255",
            "http://169.254.10.1",
            "http://127.0.0.1:7911",
            "https://192.168.1.20",
            "http://[::1]:7878",
            "http://[fd12:3456:789a::7]:7878",
            "http://[fc00::1]",
            "http://[fe80::1]",
            "http://[febf::1]",
            "http://jukebox:7878",
            "http://localhost:7878",
            "http://jukebox.local",
            "http://jukebox.local.",
            "http://music-box.lan:7878",
            "http://jukebox.home",
            "http://jukebox.home.arpa",
            "https://jukebox.internal",
            "http://node.localhost",
        ] {
            assert_eq!(refuse_origin(origin, Some(origin)), None, "{origin}");
        }
        // Not the page that asks.
        let page = "http://192.168.1.20:7878";
        for asking in [
            None,
            Some("http://192.168.1.21:7878"),
            Some("http://192.168.1.20"),
        ] {
            assert_eq!(
                refuse_origin(page, asking),
                Some("origin-not-the-page"),
                "{asking:?}"
            );
        }
        // Not on a local network, or not written as a browser writes an origin.
        for origin in [
            "http://192.0.2.7",
            "http://198.51.100.7:7878",
            "http://8.8.8.8",
            "http://172.32.0.1",
            "http://172.15.0.1",
            "http://192.169.1.1",
            "http://100.64.0.1",
            "http://0.0.0.0",
            "http://192.168.01.20",
            "http://[2001:db8::7]",
            "http://[fe00::1]",
            "http://[fec0::1]",
            "http://[FD12::1]",
            "http://[::ffff:192.168.1.1]",
            "http://jukelet.org",
            "http://jukebox.example",
            "http://jukebox.local.example.org",
            "http://Jukebox.local",
            "http://jukebox..local",
            "http://1.2.3",
            "http://192.168.1.20:80",
            "https://192.168.1.20:443",
            "http://192.168.1.20:07878",
            "http://192.168.1.20:",
            "http://192.168.1.20:99999",
            "http://192.168.1.20/",
            "http://192.168.1.20/accounts",
            "http://user@192.168.1.20",
            "ftp://192.168.1.20",
            "192.168.1.20",
            "http://",
            "http://[fd12::1",
        ] {
            assert_eq!(
                refuse_origin(origin, Some(origin)),
                Some("origin-not-local"),
                "{origin}"
            );
        }
        let long = format!("http://{}.lan", "a".repeat(ORIGIN_MOST));
        assert_eq!(refuse_origin(&long, Some(&long)), Some("origin-not-local"));
    }

    fn key(text: &str) -> ConfigKey {
        text.parse().unwrap()
    }

    #[test]
    fn an_answer_is_taken_once_within_its_time_for_the_sign_in_begun_last() {
        let music = key("music");
        let mut sign_ins = SignIns::default();
        let now = Duration::from_secs(100);
        sign_ins.begun((&music, "family"), "check-1.origin".into(), now);
        sign_ins.begun((&music, "kids"), "check-2.origin".into(), now);
        // Found by the state whole, never by a part of it.
        for state in [
            "check-1",
            "check-1.origin.",
            "check-1.origiN",
            "",
            "check-3.origin",
        ] {
            assert_eq!(
                sign_ins.answered(state, "code=a", now, None).err(),
                Some(NotTaken::NotBegun),
                "{state}"
            );
        }
        // An answer brought for another account is not taken for this one, and leaves it as it was.
        assert_eq!(
            sign_ins
                .answered("check-1.origin", "code=z", now, Some((&music, "kids")))
                .err(),
            Some(NotTaken::NotBegun)
        );
        let waiting = sign_ins
            .answered("check-1.origin", "code=a", now, Some((&music, "family")))
            .unwrap();
        assert_eq!(waiting.account, "family");
        // The same answer again finds it; another is refused, until the one taken is found not to be the answer.
        assert!(
            sign_ins
                .answered("check-1.origin", "code=a", now, None)
                .is_ok()
        );
        assert_eq!(
            sign_ins
                .answered("check-1.origin", "code=b", now, None)
                .err(),
            Some(NotTaken::Answered)
        );
        sign_ins
            .answered("check-1.origin", "code=a", now, None)
            .unwrap()
            .take_another();
        assert!(
            sign_ins
                .answered("check-1.origin", "code=b", now, None)
                .is_ok()
        );

        // A sign-in begun again for the account takes the place of the one before.
        sign_ins.begun((&music, "family"), "check-4".into(), now);
        assert_eq!(
            sign_ins
                .answered("check-1.origin", "code=b", now, None)
                .err(),
            Some(NotTaken::NotBegun)
        );
        assert!(sign_ins.of_account((&music, "family"), now).is_some());
        assert!(
            sign_ins
                .of_account((&key("radio"), "family"), now)
                .is_none()
        );

        // Its time over, it takes nothing, unless its source asks its service about an answer it took.
        let later = now + WAITS;
        assert!(sign_ins.of_account((&music, "family"), later).is_none());
        assert_eq!(
            sign_ins
                .answered("check-2.origin", "code=c", later, None)
                .err(),
            Some(NotTaken::NotBegun)
        );
        sign_ins
            .answered("check-4", "code=d", now, None)
            .unwrap()
            .asking = true;
        assert!(sign_ins.answered("check-4", "code=d", later, None).is_ok());
        assert!(sign_ins.of_account((&music, "family"), later).is_some());
        // For as long again at most: a service that has not answered by then will not.
        let last = later + WAITS - Duration::from_secs(1);
        assert!(sign_ins.of_account((&music, "family"), last).is_some());
        assert!(
            sign_ins
                .of_account((&music, "family"), later + WAITS)
                .is_none()
        );
        assert_eq!(
            sign_ins
                .answered("check-4", "code=d", later + WAITS, None)
                .err(),
            Some(NotTaken::NotBegun)
        );

        // Ended, it is gone.
        sign_ins.end((&music, "family"));
        assert!(sign_ins.of_account((&music, "family"), now).is_none());
        assert_eq!(sign_ins.waiting.len(), 1);
        // One begun later forgets those whose time is over.
        sign_ins.begun((&music, "family"), "check-5".into(), later);
        assert_eq!(sign_ins.waiting.len(), 1);
    }
}
