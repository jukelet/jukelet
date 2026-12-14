//! `jukelet status`: what a running node has and does, asked over its API (ADR 0007).
//!
//! The node answers on its own machine only until sign-in exists (NF-SEC-8, ADR 0023), so this speaks plain
//! HTTP to an address of this machine.

use crate::Said;
use jukelet_api::node::Described;
use jukelet_api::playback::{Playing, State};
use jukelet_api::surface::Shown;
use serde_json::Value;
use std::fmt::Write as _;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

/// How long the node is waited for in one query, so that a node that hangs does not hang this program.
const PATIENCE: Duration = Duration::from_secs(5);

/// One query of the application API; the answer as data, or why there is none.
fn query(node: &str, name: &str, argument: &str) -> Result<Value, String> {
    query_or_reason(node, name, argument).map_err(|problem| problem.said)
}

/// As [`query`], with the node's refusal as the API words it. `argument` is the query's part of the address, from
/// its `?`, already encoded, or nothing.
pub(crate) fn query_or_reason(node: &str, name: &str, argument: &str) -> Result<Value, Problem> {
    query_as(node, None, name, argument)
}

/// As [`query_or_reason`], with the secret of a token, if one is given, as the request's bearer token (ADR 0023).
/// The secret goes into the request alone, never into what is said of an answer.
pub(crate) fn query_as(
    node: &str,
    bearer: Option<&str>,
    name: &str,
    argument: &str,
) -> Result<Value, Problem> {
    query_with(node, bearer, "", name, argument)
}

/// As [`query_as`], sent for an assistant: the request says so in [`jukelet_host::mcp::VIA_HEADER`], so that the node
/// answers as it answers an assistant, as `config.get` without what belongs to a profile no station offers.
pub(crate) fn query_for_assistant(
    node: &str,
    bearer: Option<&str>,
    name: &str,
    argument: &str,
) -> Result<Value, Problem> {
    query_with(node, bearer, &via_assistant(), name, argument)
}

/// The header line that says a request is sent for an assistant over MCP.
pub(crate) fn via_assistant() -> String {
    format!("{}: mcp\r\n", jukelet_host::mcp::VIA_HEADER)
}

/// A query with the secret of a token, if one is given, as the request's bearer token, and the header lines `more`.
fn query_with(
    node: &str,
    bearer: Option<&str>,
    more: &str,
    name: &str,
    argument: &str,
) -> Result<Value, Problem> {
    let path = format!("/api/v1/queries/{name}{argument}");
    let authorization = authorization(bearer);
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {node}\r\n{authorization}{more}Connection: close\r\n\r\n"
    );
    exchange(node, name, &request)
}

/// The header that carries a token's secret, with its line end, or nothing.
fn authorization(bearer: Option<&str>) -> String {
    match bearer {
        Some(secret) => format!("Authorization: Bearer {secret}\r\n"),
        None => String::new(),
    }
}

/// One command of the application API, with its body; the answer as data, or why the node refused it.
pub(crate) fn command(node: &str, name: &str, body: &Value) -> Result<Value, String> {
    command_or_reason(node, name, body).map_err(|problem| problem.said)
}

/// As [`command`], with the reason of a refusal as the API names it, for a command whose refusals a program acts
/// on.
pub(crate) fn command_or_reason(node: &str, name: &str, body: &Value) -> Result<Value, Problem> {
    command_with(node, None, "", name, body)
}

/// As [`command_or_reason`], with the secret of a token, if one is given, as the request's bearer token, sent for an
/// assistant: the request says so in [`jukelet_host::mcp::VIA_HEADER`], so that the node holds a call that waits for a
/// person to the guards of an assistant again when the person approves it.
pub(crate) fn command_for_assistant(
    node: &str,
    bearer: Option<&str>,
    name: &str,
    body: &Value,
) -> Result<Value, Problem> {
    command_with(node, bearer, &via_assistant(), name, body)
}

/// A command with the secret of a token, if one is given, as the request's bearer token, and the header lines `more`.
fn command_with(
    node: &str,
    bearer: Option<&str>,
    more: &str,
    name: &str,
    body: &Value,
) -> Result<Value, Problem> {
    let body = body.to_string();
    let authorization = authorization(bearer);
    let request = format!(
        "POST /api/v1/commands/{name} HTTP/1.1\r\nHost: {node}\r\n{authorization}{more}Content-Type: \
         application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    exchange(node, name, &request)
}

/// Why an operation has no answer: the protocol of MCP, which is the host's, says it as this program does.
pub(crate) use jukelet_host::mcp::Problem;

/// Sends a whole request of the operation `name` and reads the answer. The whole of it, from the connection to the
/// last byte of the answer, takes no longer than [`PATIENCE`].
fn exchange(node: &str, name: &str, request: &str) -> Result<Value, Problem> {
    let until = Instant::now() + PATIENCE;
    let unreachable = |error: std::io::Error| format!("no node answers at {node}: {error}");
    let slow = || format!("the node at {node} did not answer {name} within {PATIENCE:?}");
    let address = (node.to_socket_addrs().map_err(unreachable)?.next())
        .ok_or_else(|| format!("'{node}' is not an address: write it as host:port"))?;
    let mut stream = TcpStream::connect_timeout(&address, PATIENCE).map_err(unreachable)?;
    stream
        .set_write_timeout(Some(PATIENCE))
        .map_err(unreachable)?;
    stream.write_all(request.as_bytes()).map_err(unreachable)?;
    let mut answer = Vec::new();
    let mut piece = [0; 4096];
    loop {
        // A timeout holds for one read, so each read is given what is left of the whole.
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(slow().into());
        }
        stream.set_read_timeout(Some(left)).map_err(unreachable)?;
        match stream.read(&mut piece) {
            Ok(0) => break,
            Ok(count) => answer.extend_from_slice(&piece[..count]),
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                return Err(slow().into());
            }
            Err(error) => return Err(unreachable(error).into()),
        }
    }
    let not_ours = || format!("what answers at {node} is not a Jukelet node");
    let end = (answer.windows(4).position(|end| end == b"\r\n\r\n")).ok_or_else(not_ours)?;
    let head = String::from_utf8_lossy(&answer[..end]);
    let body = &answer[end + 4..];
    // A node names the length of its answer; one that ends before it was cut off, as when the node stops.
    let length = head.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        (name.trim().eq_ignore_ascii_case("content-length"))
            .then(|| value.trim().parse::<usize>().ok())?
    });
    if length.is_some_and(|length| body.len() < length) {
        return Err(format!("the node at {node} broke off its answer to {name}").into());
    }
    let status = head.split(' ').nth(1).ok_or_else(not_ours)?;
    let body: Value = serde_json::from_slice(body).map_err(|_| not_ours())?;
    if status == "200" {
        Ok(body)
    } else {
        // An error of the API says what is wrong in `message`.
        let message = body["message"].as_str().map(str::to_owned);
        Err(Problem {
            kind: body["kind"].as_str().map(str::to_owned),
            reason: body["reason"].as_str().map(str::to_owned),
            said: format!(
                "the node refused {name}: {}",
                message.clone().unwrap_or(format!("status {status}"))
            ),
            message,
        })
    }
}

pub(crate) fn read<T: serde::de::DeserializeOwned>(
    node: &str,
    name: &str,
    argument: &str,
) -> Result<T, String> {
    let answer = query(node, name, argument)?;
    serde_json::from_value(answer)
        .map_err(|error| format!("the node's answer to {name} is not understood: {error}"))
}

/// What the node at an address has: its surfaces with what they show, its outputs with what they play.
pub fn status(node: &str) -> Said {
    match describe(node) {
        Ok(out) => Said {
            out,
            ..Said::default()
        },
        Err(problem) => Said {
            problems: format!("jukelet: {problem}\n"),
            ..Said::default()
        },
    }
}

fn describe(node: &str) -> Result<String, String> {
    let has: Described = read(node, "node.overview", "")?;
    let mut out = format!("A Jukelet node answers at {node}.\n\nSurfaces:\n");
    if has.surfaces.is_empty() {
        out.push_str("  none is attached\n");
    }
    for surface in &has.surfaces {
        let shown: Result<Shown, String> =
            read(node, "surface.screen", &format!("?surface={surface}"));
        let _ = match shown {
            Ok(shown) => writeln!(
                out,
                "  {surface}: the screen \"{}\" ({}), page {} of {}, on {} keys in {} rows",
                shown.name,
                shown.screen,
                shown.page + 1,
                shown.pages,
                u32::from(shown.rows) * u32::from(shown.columns),
                shown.rows,
            ),
            Err(problem) => writeln!(out, "  {surface}: {problem}"),
        };
    }
    out.push_str("\nOutputs:\n");
    if has.outputs.is_empty() {
        out.push_str("  none is attached\n");
    }
    for output in &has.outputs {
        let playing: Result<Playing, String> =
            read(node, "playback.now-playing", &format!("?output={output}"));
        let _ = match playing.map(|playing| playing.now) {
            Ok(None) => writeln!(out, "  {output}: plays nothing of Jukelet's"),
            Ok(Some(now)) => {
                let state = match now.state {
                    State::Starting => "starting",
                    State::Playing => "playing",
                    State::Paused => "paused",
                };
                writeln!(out, "  {output}: {state}, \"{}\"", now.title)
            }
            Err(problem) => writeln!(out, "  {output}: {problem}"),
        };
    }
    // What each source asked of its service, from a node that counts it (D172 of the plan of 0.4).
    if !has.requests.is_empty() {
        out.push_str("\nSources:\n");
    }
    for source in &has.requests {
        let requests = match source.requests {
            1 => "1 request".to_owned(),
            count => format!("{count} requests"),
        };
        let _ = match source.wait_s {
            None => writeln!(out, "  {}: {requests} of its service", source.source),
            Some(seconds) => writeln!(
                out,
                "  {}: {requests} of its service, which asks to wait {seconds} s more; the source is not asked \
                 until then",
                source.source
            ),
        };
    }
    let attached = |output| match has.outputs.contains(output) {
        true => "",
        false => ", which is not attached",
    };
    let _ = writeln!(out);
    match &has.station_details[..] {
        // A node of before the stations were described names the output of its one station.
        [] => {
            let default = &has.default_output;
            let _ = writeln!(
                out,
                "A press on a surface plays on {default}{}.",
                attached(default)
            );
        }
        stations => {
            for station in stations {
                let (name, output) = (&station.station, &station.output);
                let _ = writeln!(
                    out,
                    "A press on a surface of the station {name} plays on {output}{}.",
                    attached(output)
                );
            }
        }
    }
    let _ = writeln!(
        out,
        "{}",
        if has.keeps_changes {
            "Changes of the configuration made through the node are kept."
        } else {
            "The node keeps no changes of its configuration: it was started without a place for them."
        }
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    /// The head of the one request a made-up node on this machine takes while `send` sends it to its address.
    fn sent(send: impl FnOnce(&str)) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let heard = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut head = String::new();
            let mut reader = BufReader::new(&stream);
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                head.push_str(&line);
            }
            let answer = "HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nnull";
            stream.write_all(answer.as_bytes()).unwrap();
            head
        });
        send(&address);
        heard.join().unwrap()
    }

    /// A command sent for an assistant says so, so that the node holds a call of it that waits for a person to the
    /// assistant's guards again when it is approved; any other command does not.
    #[test]
    fn a_command_for_an_assistant_says_so() {
        let body = serde_json::json!({ "station": "kitchen" });
        let head = sent(|node| {
            command_for_assistant(node, Some("jukelet-made-up"), "station.stop-mode", &body)
                .unwrap();
        });
        assert!(head.contains("jukelet-via: mcp\r\n"), "{head}");
        let head = sent(|node| {
            command_or_reason(node, "station.stop-mode", &body).unwrap();
        });
        assert!(!head.to_ascii_lowercase().contains("jukelet-via"), "{head}");
    }

    /// A query sent for an assistant says so, so that the node answers it as an assistant is answered; any other
    /// query does not.
    #[test]
    fn a_query_for_an_assistant_says_so() {
        let head = sent(|node| {
            query_for_assistant(
                node,
                Some("jukelet-made-up"),
                "config.get",
                "?section=screens",
            )
            .unwrap();
        });
        assert!(head.contains("jukelet-via: mcp\r\n"), "{head}");
        let head = sent(|node| {
            query_as(node, Some("jukelet-made-up"), "config.get", "").unwrap();
        });
        assert!(!head.to_ascii_lowercase().contains("jukelet-via"), "{head}");
    }
}
