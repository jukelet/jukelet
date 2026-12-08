//! What a log may say of an address (F-CFG-6, threat model 4.9): a host and a plugin that log the address of a stream
//! show it through [`address`], and a text that may hold addresses, as the reason a request failed, through [`text`],
//! so that what a service or the node put in an address to grant access stays out of the log.
//!
//! What is cut is what is known to hold such things: the name and password before the host, the query and the
//! fragment, and a segment of the path that looks like a hash or a key. A token that looks like neither stays: one of
//! letters only, one shorter than 20 characters, one percent-encoded or holding a dot (as a JWT does), and a path
//! parameter such as `;jsessionid=`.

use alloc::string::String;

/// How many characters of a path segment that looks like a token are shown.
const SHOWN: usize = 8;
/// How long a path segment must be to be taken for a token.
const TOKEN: usize = 20;

/// An address as a log shows it: without the name and password before its host, without its query and fragment,
/// where services put tokens, each replaced by `…`, and with every segment of its path that looks like a token (at
/// least 20 letters, digits, `-` or `_`, among them a digit, as a hash, a UUID or a key is) cut to its first 8
/// characters and `…`, its extension kept. The node's own names of the files it serves are such hashes. What is left
/// tells one address from another without being one that can be fetched.
///
/// The name and password end at the last `@` that a host follows, so that a password with a `/`, a `?`, a `#` or an
/// `@` that was not encoded is cut whole too; an address that only begins with `//` is read as one with a host.
pub fn address(url: &str) -> String {
    let (scheme, rest) = match url.split_once("://") {
        Some((scheme, rest)) if is_scheme(scheme) => (Some(scheme), rest),
        _ => match url.strip_prefix("//") {
            Some(rest) => (Some(""), rest),
            None => (None, url),
        },
    };
    let mut shown = String::new();
    if let Some(scheme) = scheme {
        if !scheme.is_empty() {
            shown.push_str(scheme);
            shown.push(':');
        }
        shown.push_str("//");
    }
    let rest = match scheme.map(|_| signed_in(rest)) {
        Some(Some(at)) => {
            shown.push_str("…@");
            &rest[at + 1..]
        }
        _ => rest,
    };
    let (rest, cut) = match rest.find(['?', '#']) {
        Some(at) => (&rest[..at], true),
        None => (rest, false),
    };
    let (authority, path) = match scheme {
        Some(_) => rest.split_at(rest.find('/').unwrap_or(rest.len())),
        None => ("", rest),
    };
    shown.push_str(authority);
    for (index, segment) in path.split('/').enumerate() {
        if index > 0 {
            shown.push('/');
        }
        let (stem, extension) = match segment.rsplit_once('.') {
            Some((stem, extension)) if !stem.is_empty() => (stem, Some(extension)),
            _ => (segment, None),
        };
        let token = stem.len() >= TOKEN
            && stem.bytes().any(|byte| byte.is_ascii_digit())
            && (stem.bytes())
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
        if token {
            shown.push_str(&stem[..SHOWN]);
            shown.push('…');
            if let Some(extension) = extension {
                shown.push('.');
                shown.push_str(extension);
            }
        } else {
            shown.push_str(segment);
        }
    }
    if cut {
        shown.push_str("?…");
    }
    shown
}

/// Whether `text` can be the scheme of an address: a letter, then letters, digits, `+`, `-` and `.`.
fn is_scheme(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
}

/// Where the name and password before the host end, in what follows `//`: at the last `@` of the authority. A
/// password may hold a `/`, `?` or `#` that was not encoded, and a path, a query or a fragment may hold an `@`, so
/// the authority ends at the first `/`, `?` or `#` that no `@` follows before the next of them or the end. Where
/// that cannot tell the two apart, as with an `@` in a query of an address without a path, the host is hidden with
/// the sign-in rather than a password shown.
fn signed_in(rest: &str) -> Option<usize> {
    let mut end = rest.len();
    let mut from = 0;
    while let Some(found) = rest[from..].find(['/', '?', '#']) {
        let at = from + found;
        let next = (rest[at + 1..].find(['/', '?', '#'])).map_or(rest.len(), |next| at + 1 + next);
        if !rest[at + 1..next].contains('@') {
            end = at;
            break;
        }
        from = at + 1;
    }
    rest[..end].rfind('@')
}

/// A text as a log shows it: every address in it, a scheme followed by `://` up to the next space, quote or angle
/// bracket and without the punctuation that ends it, shown as [`address`] shows it. The reason a request failed may hold the address it was made to.
pub fn text(text: &str) -> String {
    let mut shown = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let start = (rest[..at].char_indices().rev())
            .take_while(|(_, c)| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
            .last()
            .map_or(at, |(start, _)| start);
        let end = (rest[at..]
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`')))
        .map_or(rest.len(), |end| at + end);
        // A sentence's punctuation after an address is not part of it.
        let end = at
            + 3
            + rest[at + 3..end]
                .trim_end_matches([',', '.', ';', ':', '!', ')', ']'])
                .len();
        if start == at || !is_scheme(&rest[start..at]) {
            shown.push_str(&rest[..at + 3]);
            rest = &rest[at + 3..];
            continue;
        }
        shown.push_str(&rest[..start]);
        shown.push_str(&address(&rest[start..end]));
        rest = &rest[end..];
    }
    shown.push_str(rest);
    shown
}

#[cfg(test)]
mod tests {
    use super::{address, text};

    #[test]
    fn a_query_a_fragment_and_a_sign_in_are_left_out() {
        assert_eq!(
            address(
                "http://listener:hunter2@radio.example:8000/live/stream.mp3?token=s3cr3t&sid=7#at"
            ),
            "http://…@radio.example:8000/live/stream.mp3?…"
        );
        assert_eq!(
            address("https://radio.example/live.aac"),
            "https://radio.example/live.aac"
        );
    }

    #[test]
    fn a_segment_that_looks_like_a_token_is_cut() {
        assert_eq!(
            address("http://192.0.2.10:7879/media/3f2a9c1e5b7d40a1c2e3f4a5b6c7d8e9.mp3"),
            "http://192.0.2.10:7879/media/3f2a9c1e….mp3"
        );
        assert_eq!(
            address("https://cdn.example/a/9b2e7c4e-1f0a-4c8e-9d3b-2a6f5e4d3c2b/play"),
            "https://cdn.example/a/9b2e7c4e…/play"
        );
        // Words are no token, however long.
        assert_eq!(
            address("http://files.example/Stories/The_Very_Hungry_Caterpillar.mp3"),
            "http://files.example/Stories/The_Very_Hungry_Caterpillar.mp3"
        );
    }

    #[test]
    fn an_address_without_a_host_keeps_what_it_names() {
        assert_eq!(
            address("x-queue:QUEUE_000E58A0B1C201400#0"),
            "x-queue:QUEUE_000E58A0B1C201400?…"
        );
        assert_eq!(
            address(
                "x-service-item:spotify%3atrack%3a0aBcDeFgHiJkLmNoPqRsTu?sid=9&flags=8224&sn=3"
            ),
            "x-service-item:spotify%3atrack%3a0aBcDeFgHiJkLmNoPqRsTu?…"
        );
    }

    #[test]
    fn a_password_that_was_not_encoded_is_cut_whole() {
        assert_eq!(
            address("http://user:pa/ss@host.example/x.mp3"),
            "http://…@host.example/x.mp3"
        );
        assert_eq!(
            address("http://user:pa?ss@host.example/x.mp3"),
            "http://…@host.example/x.mp3"
        );
        assert_eq!(
            address("http://user:pa#ss@host.example:8000/x.mp3?t=1"),
            "http://…@host.example:8000/x.mp3?…"
        );
        assert_eq!(
            address("http://user:p@ss@192.0.2.10/x.mp3"),
            "http://…@192.0.2.10/x.mp3"
        );
        assert_eq!(address("//u:p@h.example/x"), "//…@h.example/x");
        // A host without a dot, after a password with a slash.
        assert_eq!(address("http://u:pa/ss@nas/x.mp3"), "http://…@nas/x.mp3");
        assert_eq!(address("http://u:p@nas:8000/x"), "http://…@nas:8000/x");
        // An @ in a path is no sign-in.
        assert_eq!(
            address("https://files.example/users/@me/x.mp3"),
            "https://files.example/users/@me/x.mp3"
        );
        assert_eq!(
            address("https://files.example/x/@a.b/y"),
            "https://files.example/x/@a.b/y"
        );
        // Nor is one in a query, which is cut anyway.
        assert_eq!(
            address("https://h.example/x?u=a@b.example"),
            "https://h.example/x?…"
        );
    }

    #[test]
    fn every_address_in_a_text_is_shown_without_its_secrets() {
        assert_eq!(
            text(
                "Bad URI: http://a:b@one.example/x?token=s3cr3t, then \"https://two.example/y.mp3?key=k3y\" failed"
            ),
            "Bad URI: http://…@one.example/x?…, then \"https://two.example/y.mp3?…\" failed"
        );
        assert_eq!(text("no address here: 10:30"), "no address here: 10:30");
        assert_eq!(
            text("a stray ://, then ftp://f.example/a"),
            "a stray ://, then ftp://f.example/a"
        );
    }
}
