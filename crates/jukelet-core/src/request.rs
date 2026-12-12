//! The HTTP requests of the configuration (F-ACT-4, D45): each named, with its method, URL, headers and body, any of
//! which but the method may be a secret the host reads from the node's identity data, never from a configuration
//! file. A rule's action `http.request` sends one; the host sends it and says what came of it.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, Slug};
use serde::Deserialize;

/// A request as written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RequestDocument {
    pub method: String,
    pub url: ValueDocument,
    #[serde(default)]
    pub headers: BTreeMap<String, ValueDocument>,
    #[serde(default)]
    pub body: Option<ValueDocument>,
}

/// A value of a request as written: text, or `{ secret: <name> }`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum ValueDocument {
    Text(String),
    Secret(SecretDocument),
}

/// A secret named in a request.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SecretDocument {
    pub secret: String,
}

/// A request of the configuration, as the host sends it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: Method,
    pub url: Value,
    /// The headers, by their names as written, in the order of their names.
    pub headers: Vec<(String, Value)>,
    pub body: Option<Value>,
}

/// The methods a request may have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

impl Method {
    const ALL: [(&'static str, Method); 5] = [
        ("GET", Method::Get),
        ("POST", Method::Post),
        ("PUT", Method::Put),
        ("PATCH", Method::Patch),
        ("DELETE", Method::Delete),
    ];

    /// The method as HTTP writes it.
    pub fn name(self) -> &'static str {
        (Self::ALL.iter())
            .find(|(_, method)| *method == self)
            .map(|(name, _)| *name)
            .unwrap_or_default()
    }
}

/// A value of a request: text as written, or the secret of this name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Secret(Slug),
}

/// Headers a request does not set: the client sets them from the URL and the body, and one written could make the
/// request say something else than it is.
const SET_BY_THE_CLIENT: [&str; 5] = [
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "upgrade",
];

/// The requests of a document, by their keys; one with a problem is left out.
pub fn requests(
    written: &BTreeMap<ConfigKey, RequestDocument>,
    problem: &mut impl FnMut(String, String),
) -> BTreeMap<ConfigKey, Request> {
    (written.iter())
        .filter_map(|(key, written)| {
            let at = format!("http-requests.{key}");
            request(&at, written, problem).map(|request| (key.clone(), request))
        })
        .collect()
}

fn request(
    at: &str,
    written: &RequestDocument,
    problem: &mut impl FnMut(String, String),
) -> Option<Request> {
    let mut fine = true;
    let method = (Method::ALL.iter())
        .find(|(name, _)| *name == written.method)
        .map(|(_, method)| *method);
    if method.is_none() {
        problem(
            format!("{at}.method"),
            format!(
                "a request's method is GET, POST, PUT, PATCH or DELETE; found '{}'",
                written.method
            ),
        );
        fine = false;
    }
    let url = value(&format!("{at}.url"), &written.url, problem);
    if let Some(Value::Text(url)) = &url
        && let Err(why) = check_url(url)
    {
        problem(format!("{at}.url"), why);
        fine = false;
    }
    let mut headers = Vec::new();
    let mut names = alloc::collections::BTreeSet::new();
    for (name, written) in &written.headers {
        let at = format!("{at}.headers.{name}");
        if !names.insert(name.to_ascii_lowercase()) {
            problem(
                at,
                format!(
                    "the header '{name}' is written twice: names of headers are the same in any case"
                ),
            );
            fine = false;
            continue;
        }
        if name.is_empty() || !name.bytes().all(token) {
            problem(
                at,
                format!(
                    "'{name}' is not the name of a header: letters, digits and !#$%&'*+-.^_`|~ only"
                ),
            );
            fine = false;
            continue;
        }
        if SET_BY_THE_CLIENT.contains(&name.to_ascii_lowercase().as_str()) {
            problem(
                at,
                format!("the header '{name}' is set by the node from the URL and the body"),
            );
            fine = false;
            continue;
        }
        match value(&at, written, problem) {
            Some(Value::Text(text)) if text.contains(['\r', '\n']) => {
                problem(at, "a header's value is one line".into());
                fine = false;
            }
            Some(found) => headers.push((name.clone(), found)),
            None => fine = false,
        }
    }
    let body = match &written.body {
        Some(written) => {
            let body = value(&format!("{at}.body"), written, problem);
            fine &= body.is_some();
            if method == Some(Method::Get) {
                problem(format!("{at}.body"), "a GET request has no body".into());
                fine = false;
            }
            body
        }
        None => None,
    };
    match (fine, method, url) {
        (true, Some(method), Some(url)) => Some(Request {
            method,
            url,
            headers,
            body,
        }),
        _ => None,
    }
}

fn value(
    at: &str,
    written: &ValueDocument,
    problem: &mut impl FnMut(String, String),
) -> Option<Value> {
    match written {
        ValueDocument::Text(text) => Some(Value::Text(text.clone())),
        ValueDocument::Secret(SecretDocument { secret }) => match secret.parse::<Slug>() {
            Ok(name) => Some(Value::Secret(name)),
            Err(_) => {
                problem(
                    format!("{at}.secret"),
                    format!("a secret is named by one lower-case word; found '{secret}'"),
                );
                None
            }
        },
    }
}

/// Whether a URL is one a request may have: `http://` or `https://` and a host, without spaces. Where the host is is
/// the host's to check when it sends the request; a URL that is a secret is checked then too.
pub fn check_url(url: &str) -> Result<(), String> {
    let rest = (url.strip_prefix("http://"))
        .or_else(|| url.strip_prefix("https://"))
        .ok_or_else(|| format!("a request's URL starts with http:// or https://; found '{url}'"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    if host.is_empty() || host.starts_with(':') {
        return Err(format!("the URL '{url}' names no host"));
    }
    if url.contains(char::is_whitespace) {
        return Err(format!("a URL has no spaces; found '{url}'"));
    }
    Ok(())
}

/// Whether a byte may be in the name of a header (RFC 9110, `tchar`).
fn token(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_url_needs_http_and_a_host() {
        assert!(check_url("http://lights.example/api").is_ok());
        assert!(check_url("https://user@hooks.example:8443/x?y=1").is_ok());
        assert!(check_url("ftp://files.example/").is_err());
        assert!(check_url("http:///path").is_err());
        assert!(check_url("http://:80/").is_err());
        assert!(check_url("http://a b/").is_err());
    }
}
