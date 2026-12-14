//! `jukelet mcp`: the node's API for an AI assistant on the same machine, as a server of the Model Context Protocol on
//! standard input and output (F-MCP-6; ADR 0007). The protocol is `jukelet_host::mcp`'s, which the node also serves
//! over Streamable HTTP; this module carries it on standard input and output, and asks the node over HTTP.
//!
//! The assistant starts the program and writes one JSON-RPC message a line to its standard input; the program
//! answers each request with one line on its standard output, and writes nothing else there. It asks the node over
//! HTTP, as every command of this program does, in one of two ways:
//!
//! - **With a token** ([`token`]), as ADR 0023 says the stdio bridge does: the node takes it for the token's user
//!   within the token's scopes, and offers the tools the token may call.
//! - **Without one**, at an address of this machine: the node takes it for its local caller, who may do everything
//!   (`Caller::local` of `jukelet-host`), and every tool an assistant may be offered is.
//!
//! A client that opens with `initialize` is served by the revision it agreed to for the rest of the process.
//!
//! What an output plays can be watched, with `resources/subscribe` or `subscriptions/listen`: the program then follows
//! the node's event stream ([`watch`]) and writes a notice on standard output when what a read of it shows changes,
//! between the answers.

mod token;
mod watch;

use crate::Said;
use crate::status::{command_for_assistant, query_as};
use jukelet_host::mcp::{Ask, Asked, INVALID_REQUEST, PARSE_ERROR, Server, failure, subscriptions};
use serde_json::Value;
use std::io::{BufRead, Read, Write};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// The longest line read from the client, in bytes.
const LINE_AT_MOST: usize = 1 << 20;

/// What asks the node at `address`, over HTTP as every command of this program does, with the token's secret where
/// one is given.
pub fn node(address: &str, secret: Option<token::Secret>) -> Ask {
    let address = address.to_owned();
    Box::new(move |asked| {
        let bearer = secret.as_ref().map(token::Secret::bearer);
        match asked {
            Asked::Query(name, argument) => query_as(&address, bearer, name, argument),
            Asked::Command(name, body) => command_for_assistant(&address, bearer, name, body),
        }
    })
}

/// Reads what is left of a line, to its end, and keeps none of it.
fn skip_line(input: &mut impl BufRead) -> std::io::Result<()> {
    loop {
        let buffer = input.fill_buf()?;
        if buffer.is_empty() {
            return Ok(());
        }
        match buffer.iter().position(|byte| *byte == b'\n') {
            Some(end) => {
                input.consume(end + 1);
                return Ok(());
            }
            None => {
                let length = buffer.len();
                input.consume(length);
            }
        }
    }
}

/// Whether an address of the node may be reached outside this machine: one of its addresses is not a loopback
/// address, or it cannot be resolved yet. A name is resolved again for every request, so one that cannot be resolved
/// when the program starts, as a name of the local network before the network is up, may later lead off the machine.
fn leaves_this_machine(node: &str) -> bool {
    use std::net::ToSocketAddrs;
    node.to_socket_addrs().map_or(true, |mut addresses| {
        addresses.any(|address| !address.ip().is_loopback())
    })
}

/// Serves the node at `node` to the client on `input` and `output` until the client closes `input`: with the token
/// in the file `token`, if one is named, and as the machine's local caller otherwise. A token's file that cannot be
/// read, or holds no token, ends the program before it reads a request.
pub fn serve(
    node_address: &str,
    token: Option<&std::path::Path>,
    input: &mut impl BufRead,
    output: &mut (impl Write + Send),
) -> Said {
    let watched = subscriptions::Shared::default();
    let mut bearer = None;
    let server = match token.map(token::read) {
        None => Server::new(node(node_address, None)),
        Some(Ok(secret)) => {
            bearer = Some(secret.clone());
            if leaves_this_machine(node_address) {
                // Standard error, at once: the client shows it while the program serves, and standard output is the
                // protocol's alone.
                let _ = writeln!(
                    std::io::stderr(),
                    "jukelet: the node at {node_address} is not on this machine, or its name cannot be resolved yet: \
                     the token's secret may go to it with every request in plain HTTP, which whoever can watch the local network's traffic can read"
                );
            }
            Server::with_token(node(node_address, Some(secret)))
        }
        Some(Err(problem)) => {
            return Said {
                problems: format!("jukelet: {problem}\n"),
                ..Said::default()
            };
        }
    };
    let mut server = server.watching(watched.clone(), true);
    // The answers and the notices share standard output, a message a line. A request is answered while the output is
    // held, so that a listen's notices never come before its acknowledgement.
    let output = Mutex::new(output);
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let tell = |notices: &[Value]| {
                // Held while they are written, so that no answer comes between them; a notice that cannot be
                // written is lost with standard output, which the next answer finds.
                if let Ok(mut output) = output.lock() {
                    for notice in notices {
                        let _ = write_line(&mut **output, notice);
                    }
                }
            };
            // A server of its own reads what is watched, as the client's would, beside the one that answers it.
            let mut reader = match &bearer {
                Some(secret) => Server::with_token(node(node_address, Some(secret.clone()))),
                None => Server::new(node(node_address, None)),
            };
            let mut seen = |uri: &str| reader.seen(uri);
            let bearer = bearer.as_ref().map(token::Secret::bearer);
            watch::follow(node_address, bearer, &watched, &mut seen, &tell, &stop);
        });
        let said = answer_lines(&mut server, input, &output);
        stop.store(true, Ordering::SeqCst);
        said
    })
}

/// Writes `message` as one line: JSON as `to_string` writes it has no line end inside.
fn write_line(output: &mut impl Write, message: &Value) -> std::io::Result<()> {
    let mut text = message.to_string();
    text.push('\n');
    output
        .write_all(text.as_bytes())
        .and_then(|()| output.flush())
}

/// Answers each line of `input` on `output` until `input` ends.
fn answer_lines<W: Write>(
    server: &mut Server,
    input: &mut impl BufRead,
    output: &Mutex<&mut W>,
) -> Said {
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = Read::take(&mut *input, LINE_AT_MOST as u64 + 1).read_until(b'\n', &mut line);
        let unreadable = |error: std::io::Error| Said {
            problems: format!("jukelet: standard input cannot be read: {error}\n"),
            ..Said::default()
        };
        match read {
            Ok(0) => return Said::default(),
            Ok(_) => {}
            Err(error) => return unreadable(error),
        }
        let too_long = line.len() > LINE_AT_MOST && line.last() != Some(&b'\n');
        if too_long && let Err(error) = skip_line(input) {
            return unreadable(error);
        }
        // Held from the request to its answer: see [`serve`].
        let Ok(mut held) = output.lock() else {
            return Said {
                problems: "jukelet: standard output cannot be written\n".into(),
                ..Said::default()
            };
        };
        let answer = match std::str::from_utf8(&line) {
            _ if too_long => Some(failure(
                &Value::Null,
                INVALID_REQUEST,
                &format!("a message is at most {LINE_AT_MOST} bytes long"),
                None,
            )),
            Ok(text) if text.trim().is_empty() => continue,
            Ok(text) => server.answer(text),
            Err(_) => Some(failure(
                &Value::Null,
                PARSE_ERROR,
                "a message is UTF-8 text",
                None,
            )),
        };
        let Some(answer) = answer else { continue };
        if let Err(error) = write_line(&mut **held, &answer) {
            return Said {
                problems: format!("jukelet: standard output cannot be written: {error}\n"),
                ..Said::default()
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jukelet_host::mcp::MODERN;
    use serde_json::json;

    fn modern(id: u32, method: &str, mut params: Value) -> String {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": MODERN,
            "io.modelcontextprotocol/clientCapabilities": {},
            "io.modelcontextprotocol/clientInfo": { "name": "made-up-client", "version": "1.0.0" },
        });
        json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string()
    }

    /// The secret goes in plain HTTP; a node that is not on this machine is said to get it so.
    #[test]
    fn a_node_off_this_machine_is_told_apart() {
        for here in ["127.0.0.1:7878", "[::1]:7878", "localhost:7878"] {
            assert!(!leaves_this_machine(here), "{here}");
        }
        for there in [
            "192.0.2.10:7878",
            "[2001:db8::1]:7878",
            "not an address",
            "jukebox.invalid:7878",
        ] {
            assert!(leaves_this_machine(there), "{there}");
        }
    }

    #[test]
    fn serving_writes_one_line_for_each_request_and_ends_with_its_input() {
        let input = [
            modern(1, "ping", json!({})),
            String::new(),
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.into(),
            "{broken".into(),
        ]
        .join("\n");
        let mut output = Vec::new();
        // Nothing listens at port 1 of this machine; a ping does not ask the node.
        let said = serve("127.0.0.1:1", None, &mut input.as_bytes(), &mut output);
        assert_eq!(said, Said::default());
        let output = String::from_utf8(output).unwrap();
        let lines: Vec<&str> = output.lines().collect();
        assert_eq!(lines.len(), 2, "{output}");
        for line in lines {
            let message: Value = serde_json::from_str(line).unwrap();
            assert_eq!(message["jsonrpc"], "2.0");
        }
    }

    /// A line longer than a message may be is refused without being kept whole, and the lines after it are read.
    #[test]
    fn a_line_too_long_is_refused_and_the_next_is_read() {
        let input = format!(
            "{}\n{}\n",
            "x".repeat(LINE_AT_MOST * 2 + 5),
            modern(2, "ping", json!({}))
        );
        let mut output = Vec::new();
        let said = serve("127.0.0.1:1", None, &mut input.as_bytes(), &mut output);
        assert_eq!(said, Said::default());
        let output = String::from_utf8(output).unwrap();
        let lines: Vec<Value> = (output.lines())
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(lines.len(), 2, "{output}");
        assert_eq!(lines[0]["error"]["code"], INVALID_REQUEST);
        assert_eq!(lines[1]["id"], 2);
    }
}
