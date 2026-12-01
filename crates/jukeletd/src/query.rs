//! `jukeletd query`: asks a running node's API one of its queries and prints the answer (D40 of the plan of 0.2).
//! It is the command line's way to what the panel will show, as the blocked interactions of a station.

use std::time::Duration;

/// How long the node has to answer.
const ANSWER: Duration = Duration::from_secs(10);

/// Asks the node at `node` the query `name` with `parameters`, each written `key=value`, and gives its answer as
/// indented JSON, or the node's error in words.
pub fn ask(node: &str, name: &str, parameters: &[String]) -> Result<String, String> {
    if node.contains("://") {
        return Err(format!(
            "--node is an address and a port, as musicbox.example:7878, without a scheme; found '{node}'"
        ));
    }
    let mut url = format!("http://{node}/api/v1/queries/{}", encoded(name));
    for (index, parameter) in parameters.iter().enumerate() {
        let (key, value) = parameter
            .split_once('=')
            .ok_or(format!("'{parameter}' is not written as key=value"))?;
        url.push(if index == 0 { '?' } else { '&' });
        url.push_str(&encoded(key));
        url.push('=');
        url.push_str(&encoded(value));
    }
    // Only the node is asked: a proxy of the environment is not, and an answer that is an error is read, not failed on.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .proxy(None)
        .timeout_global(Some(ANSWER))
        .user_agent(concat!("jukeletd/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let mut response = agent
        .get(&url)
        .call()
        .map_err(|error| format!("the node at {node} did not answer: {error}"))?;
    let status = response.status();
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|error| format!("the answer of the node at {node} cannot be read: {error}"))?;
    let json: serde_json::Value = serde_json::from_str(&body).map_err(|_| {
        format!("the node at {node} answered {status} with something that is not JSON: {body}")
    })?;
    if !status.is_success() {
        // The error of the API (ADR 0007): its kind, what clients act on, and its message.
        let message = json["message"].as_str().unwrap_or(&body);
        let kind = json["kind"].as_str().unwrap_or("error");
        let reason =
            (json["reason"].as_str()).map_or(String::new(), |reason| format!(", {reason}"));
        return Err(format!(
            "the node answered the query '{name}' with {status} ({kind}{reason}): {message}"
        ));
    }
    Ok(serde_json::to_string_pretty(&json).expect("JSON is written"))
}

/// Text as a part of a URL: letters, digits and `-._~` as they are, every other byte as `%XX`.
fn encoded(text: &str) -> String {
    let mut written = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                written.push(char::from(byte));
            }
            other => written.push_str(&format!("%{other:02X}")),
        }
    }
    written
}

#[cfg(test)]
mod tests {
    use super::encoded;

    #[test]
    fn a_value_is_encoded_for_a_url() {
        assert_eq!(encoded("living-room"), "living-room");
        assert_eq!(encoded("a b&c=d/ż"), "a%20b%26c%3Dd%2F%C5%BC");
    }
}
