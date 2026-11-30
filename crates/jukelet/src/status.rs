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
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

/// How long the node is waited for, so that a node that hangs does not hang this program.
const PATIENCE: Duration = Duration::from_secs(5);

/// One query of the application API; the answer as data, or why there is none.
fn query(node: &str, name: &str, argument: &str) -> Result<Value, String> {
    let unreachable = |error: std::io::Error| format!("no node answers at {node}: {error}");
    let mut stream = TcpStream::connect(node).map_err(unreachable)?;
    stream
        .set_read_timeout(Some(PATIENCE))
        .map_err(unreachable)?;
    stream
        .set_write_timeout(Some(PATIENCE))
        .map_err(unreachable)?;
    let path = format!("/api/v1/queries/{name}{argument}");
    let request = format!("GET {path} HTTP/1.1\r\nHost: {node}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).map_err(unreachable)?;
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).map_err(unreachable)?;
    let answer = String::from_utf8_lossy(&answer);
    let not_ours = || format!("what answers at {node} is not a Jukelet node");
    let (head, body) = answer.split_once("\r\n\r\n").ok_or_else(not_ours)?;
    let status = head.split(' ').nth(1).ok_or_else(not_ours)?;
    let body: Value = serde_json::from_str(body).map_err(|_| not_ours())?;
    if status == "200" {
        Ok(body)
    } else {
        // An error of the API says what is wrong in `message`.
        let message = body["message"].as_str().map(str::to_owned);
        Err(format!(
            "the node refused {name}: {}",
            message.unwrap_or(format!("status {status}"))
        ))
    }
}

fn read<T: serde::de::DeserializeOwned>(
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
                "  {surface}: {} keys in {} rows, page {} of {}",
                u32::from(shown.rows) * u32::from(shown.columns),
                shown.rows,
                shown.page + 1,
                shown.pages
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
    let default = &has.default_output;
    let attached = if has.outputs.contains(default) {
        ""
    } else {
        ", which is not attached"
    };
    let _ = writeln!(out, "\nA press on a surface plays on {default}{attached}.");
    Ok(out)
}
