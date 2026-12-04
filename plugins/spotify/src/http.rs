//! What the plugin asks of the host to speak to the service: one request, one answer (A-6). The crate makes no
//! connection of its own; the host gives a function that does, with the node's client (ADR 0031).

use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Delete,
}

/// A request to one of the service's hosts.
#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

/// A request holds a token or a code, so it is shown by its method and its address without the query only.
impl core::fmt::Debug for Request {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let address = self.url.split('?').next().unwrap_or_default();
        write!(f, "{:?} {address}", self.method)
    }
}

/// The answer of the service, whichever status it has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    /// The headers, their names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    /// The value of a header, by its name in lower case.
    pub fn header(&self, name: &str) -> Option<&str> {
        (self.headers.iter())
            .find(|(header, _)| header == name)
            .map(|(_, value)| value.as_str())
    }
}

/// Sends a request and gives the answer, a refusal too, or says why there was none, in words that hold nothing of
/// the request. It follows no redirect. It is called on the thread that asked.
pub type Exchange = Arc<dyn Fn(&Request) -> Result<Response, String> + Send + Sync>;

/// Writes `text` as a part of a query or of a form: everything but letters, digits and `-._~` as `%XX`.
pub fn encoded(text: &str) -> String {
    let mut written = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                written.push(char::from(byte));
            }
            byte => written.push_str(&format!("%{byte:02X}")),
        }
    }
    written
}

/// Writes fields as a query or as the body of a form (`application/x-www-form-urlencoded`).
pub fn form(fields: &[(&str, &str)]) -> String {
    let fields: Vec<String> = (fields.iter())
        .map(|(name, value)| format!("{}={}", encoded(name), encoded(value)))
        .collect();
    fields.join("&")
}

/// Reads a part of a query: `%XX` as its byte and `+` as a space. None when it is not written so, or is not UTF-8.
pub fn decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        match byte {
            b'%' => {
                let digits = [rest.next()?, rest.next()?];
                let digits = core::str::from_utf8(&digits).ok()?;
                bytes.push(u8::from_str_radix(digits, 16).ok()?);
            }
            b'+' => bytes.push(b' '),
            byte => bytes.push(byte),
        }
    }
    String::from_utf8(bytes).ok()
}

/// The fields of a query, in their order; one that is not written as a query's part is left out.
pub fn fields(query: &str) -> Vec<(String, String)> {
    (query.split('&'))
        .filter(|field| !field.is_empty())
        .filter_map(|field| {
            let (name, value) = field.split_once('=').unwrap_or((field, ""));
            Some((decoded(name)?, decoded(value)?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_is_written_and_read_back() {
        let written = form(&[
            ("redirect_uri", "http://127.0.0.1:8721/jukelet"),
            ("scope", "a b"),
        ]);
        assert_eq!(
            written,
            "redirect_uri=http%3A%2F%2F127.0.0.1%3A8721%2Fjukelet&scope=a%20b"
        );
        assert_eq!(
            fields(&written),
            [
                (
                    "redirect_uri".to_owned(),
                    "http://127.0.0.1:8721/jukelet".to_owned()
                ),
                ("scope".to_owned(), "a b".to_owned()),
            ]
        );
        assert_eq!(decoded("z%C3%B3%C5%82w+1"), Some("zółw 1".to_owned()));
        assert_eq!(decoded("%4"), None);
        assert_eq!(decoded("%FF"), None);
    }

    #[test]
    fn a_request_is_shown_without_what_it_carries() {
        let request = Request {
            method: Method::Get,
            url: "https://example.org/v1/me?code=made-up-code".into(),
            headers: vec![("Authorization".into(), "Bearer made-up-token".into())],
            body: Some("refresh_token=made-up".into()),
        };
        assert_eq!(format!("{request:?}"), "Get https://example.org/v1/me");
    }
}
