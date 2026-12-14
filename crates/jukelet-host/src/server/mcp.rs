//! MCP over Streamable HTTP at `/mcp`: the protocol of [`crate::mcp`] for an AI assistant on the local network
//! (F-MCP-6, NF-SEC-8; ADR 0007, ADR 0023).
//!
//! **Who may call.** The guard of the server stands in front of `/mcp` as of the API: a sender off the local network,
//! a request a proxy passed on, a `Host` that is not a name or an address of the local network at the API's port, and
//! an `Origin` that is not the node's own page are refused before this module sees them, the last as MCP asks, with
//! 403. A request must then carry a token (`Authorization: Bearer`), whose user the node takes it for within the
//! token's scopes; a program of this machine or a signed-in browser without one is refused with 401, as is a request
//! with a secret that is no token's, which the guard refuses and counts. An assistant on the node's machine without a
//! token uses `jukelet mcp`.
//!
//! **What is served.** Each `POST` carries one JSON-RPC message. A request is answered with one JSON object, as each
//! is answered whole, but for `subscriptions/listen` of 2026-07-28: it is answered with an event stream that carries
//! its acknowledgement and then a notice each time what a read of a resource it watches shows changes
//! ([`crate::mcp::subscriptions`]), until the client closes it, or the node ends it once the token may no longer read.
//! A notification and a response of the client are taken with 202 and nothing else. `GET` and `DELETE` are answered
//! 405, as revision 2026-07-28 asks: no stream of `GET` is opened, so the revisions with `initialize`, whose notices
//! went there, watch nothing here, and no session is made, kept or ended.
//!
//! **Revisions** ([`crate::mcp`]). A request of 2026-07-28 names its revision in `_meta`, and its headers
//! `MCP-Protocol-Version`, `Mcp-Method` and, for a tool or a resource, `Mcp-Name` say the same; a header that is
//! missing or says otherwise is refused with 400. A client of 2025-11-25 or 2025-06-18 opens with `initialize`, which
//! is answered without a session, and names the revision it agreed to in `MCP-Protocol-Version` with every request
//! after it, which is how the node, keeping nothing between requests, serves it by that revision.
//!
//! **How the node is asked.** In this process, as the API's own routes ask it, with the request's caller: each tool or
//! resource is the command or query of the API that `POST /api/v1/commands/{name}` or `GET /api/v1/queries/{name}`
//! would be, with the same checks, the same answer and the same count in the audit trail.

use super::{Api, Asked, LookedAt};
use crate::caller::Caller;
use crate::mcp::subscriptions::{self, ACKNOWLEDGED};
use crate::mcp::{
    Ask, Asked as Operation, HEADER_MISMATCH, INVALID_REQUEST, LEGACY, METHOD_NOT_FOUND, MODERN,
    PARSE_ERROR, PROTOCOL_VERSION, Problem, Server, UNSUPPORTED_PROTOCOL_VERSION, failure,
};
use axum::extract::{Extension, Path, State};
use axum::http::header::{ACCEPT, ALLOW, CACHE_CONTROL, CONTENT_TYPE, WWW_AUTHENTICATE};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use jukelet_api::VERSION;
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::stream::Event;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::time::Duration;

/// The path of the endpoint.
pub(super) const PATH: &str = "/mcp";

/// The most bytes a message has, as a line of `jukelet mcp` does.
const MESSAGE_AT_MOST: usize = 1 << 20;

/// The headers of 2026-07-28 that mirror a request's body.
const PROTOCOL_VERSION_HEADER: &str = "mcp-protocol-version";
const METHOD_HEADER: &str = "mcp-method";
const NAME_HEADER: &str = "mcp-name";

/// The revision MCP takes a request to be that names none in its header, before `initialize` began to name it
/// (2025-11-25, "Protocol Version Header"); it is not spoken here.
const HEADERLESS: &str = "2025-03-26";

/// A message of the client, answered.
pub(super) async fn post(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Extension(asked): Extension<Asked>,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Response {
    if caller.token().is_none() {
        return needs_a_token();
    }
    if !is_json(headers.get(CONTENT_TYPE)) {
        return refused(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            PARSE_ERROR,
            "a message is JSON, sent as `Content-Type: application/json`",
        );
    }
    if !accepts_json(headers.get(ACCEPT)) {
        return refused(
            StatusCode::NOT_ACCEPTABLE,
            INVALID_REQUEST,
            "every answer is `application/json`, which the request's `Accept` leaves out",
        );
    }
    let Ok(body) = axum::body::to_bytes(body, MESSAGE_AT_MOST).await else {
        return refused(
            StatusCode::PAYLOAD_TOO_LARGE,
            INVALID_REQUEST,
            &format!("a message is at most {MESSAGE_AT_MOST} bytes long"),
        );
    };
    let Ok(text) = String::from_utf8(body.to_vec()) else {
        return refused(
            StatusCode::BAD_REQUEST,
            PARSE_ERROR,
            "a message is UTF-8 text",
        );
    };
    let message = match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(message)) => message,
        Ok(_) => {
            return refused(
                StatusCode::BAD_REQUEST,
                INVALID_REQUEST,
                "a message is one JSON-RPC object; batches are not taken",
            );
        }
        Err(error) => {
            return refused(
                StatusCode::BAD_REQUEST,
                PARSE_ERROR,
                &format!("not JSON: {error}"),
            );
        }
    };
    let (Some(id), Some(method)) = (message.get("id"), message.get("method")) else {
        // A notification, as that the client is initialised, or a response of a client of the revisions that let a
        // server ask: this server asks nothing, so it takes them and does nothing. What is neither is malformed.
        let taken = message.contains_key("method")
            || message.contains_key("result")
            || message.contains_key("error");
        return match taken {
            true => StatusCode::ACCEPTED.into_response(),
            false => refused(
                StatusCode::BAD_REQUEST,
                INVALID_REQUEST,
                "a request names its method",
            ),
        };
    };
    let method = method.as_str().unwrap_or_default().to_owned();
    if method == "subscriptions/listen" && !accepts_events(headers.get(ACCEPT)) {
        return refused(
            StatusCode::NOT_ACCEPTABLE,
            INVALID_REQUEST,
            "a listen is answered with `text/event-stream`, which the request's `Accept` leaves out",
        );
    }
    let params = message.get("params").and_then(Value::as_object);
    let revision = params
        .and_then(|params| params.get("_meta"))
        .and_then(|meta| meta.get(PROTOCOL_VERSION))
        .and_then(Value::as_str);
    let agreed = match revision {
        // 2026-07-28: what the headers mirror must be what the body says.
        Some(revision) => {
            if let Err(why) = mirrored(&headers, revision, &method, params) {
                return answered(
                    StatusCode::BAD_REQUEST,
                    failure(
                        id,
                        HEADER_MISMATCH,
                        &format!("Header mismatch: {why}"),
                        None,
                    ),
                );
            }
            None
        }
        None => match legacy(&headers, &method) {
            Ok(agreed) => agreed,
            Err((code, message, data)) => {
                return answered(StatusCode::BAD_REQUEST, failure(id, code, &message, data));
            }
        },
    };
    let modern = revision.is_some();
    // What the assistant asks of the node is sent for an assistant, as the bridge's requests say they are; so are
    // the reads of what a listen watches, which ask with this.
    let asked = Asked {
        assistant: true,
        ..asked
    };
    // A listen holds a stream open and reads for it: a token keeps a few open at once, and is refused another before
    // anything is read for it.
    let slot = match method == "subscriptions/listen" {
        true => match api.listens.take(asked.bearer.as_deref()) {
            Some(slot) => Some(slot),
            None => return answered(StatusCode::OK, subscriptions::too_many_listens(id)),
        },
        false => None,
    };
    let watched = subscriptions::Shared::default();
    // A listen follows the node's changes from before the reads it begins with, so that a change between them and
    // the stream is in the stream; what the reads already show is not told again.
    let changes = (method == "subscriptions/listen").then(|| api.changes.subscribe());
    let (listen_api, listen_caller, listen_asked) = (api.clone(), caller.clone(), asked.clone());
    let kept = watched.clone();
    let served = tokio::task::spawn_blocking(move || {
        // Only a listen of 2026-07-28 is watched: the revisions with `initialize` were told on the stream of `GET`.
        let server = asking(api, caller, asked).watching(kept, false);
        let mut server = match agreed {
            Some(version) => server.agreed(version),
            None => server,
        };
        server.answer(&text)
    })
    .await;
    let watches_nothing = |answer: &Value| {
        (answer["params"]["notifications"]["resourceSubscriptions"].as_array())
            .is_none_or(Vec::is_empty)
    };
    match (served, changes) {
        // A listen of nothing that may be watched, every resource refused or unknown, has nothing to tell: it is
        // answered at once, as complete, without a stream, and its place among its token's is given back.
        (Ok(Some(answer)), Some(_))
            if answer["method"] == ACKNOWLEDGED && watches_nothing(&answer) =>
        {
            drop(slot);
            let id = answer["params"]["_meta"][subscriptions::SUBSCRIPTION_ID].clone();
            answered(StatusCode::OK, subscriptions::ended(&id))
        }
        (Ok(Some(answer)), Some(changes)) if answer["method"] == ACKNOWLEDGED => {
            let id = answer["params"]["_meta"][subscriptions::SUBSCRIPTION_ID].clone();
            listen(
                listen_api,
                listen_caller,
                listen_asked,
                Listen {
                    id,
                    watched,
                    changes,
                    slot,
                },
                answer,
            )
        }
        (Ok(Some(answer)), _) => {
            let code = answer["error"]["code"].as_i64();
            let status = match code {
                Some(PARSE_ERROR | INVALID_REQUEST | UNSUPPORTED_PROTOCOL_VERSION) => {
                    StatusCode::BAD_REQUEST
                }
                // 2026-07-28 tells a method this server does not have from an endpoint that is not MCP's by the body.
                Some(METHOD_NOT_FOUND) if modern => StatusCode::NOT_FOUND,
                _ => StatusCode::OK,
            };
            answered(status, answer)
        }
        // A request is always answered; this is a message that turned out not to be one.
        (Ok(None), _) => StatusCode::ACCEPTED.into_response(),
        (Err(_), _) => refused(
            StatusCode::INTERNAL_SERVER_ERROR,
            crate::mcp::INTERNAL_ERROR,
            "the request could not be answered",
        ),
    }
}

/// The protocol's server for one caller, which asks the node as the API's routes do. It runs on a blocking thread,
/// while the server's own thread drives what its questions wait for.
fn asking(api: Api, caller: Caller, asked: Asked) -> Server {
    let handle = tokio::runtime::Handle::current();
    let ask: Ask = Box::new(move |operation: &Operation| {
        handle.block_on(operate(&api, &caller, &asked, operation))
    });
    Server::with_token(ask)
}

/// A listen the server acknowledged: the request's id, what it watches, and the node's changes since before it read
/// what it watches.
struct Listen {
    id: Value,
    watched: subscriptions::Shared,
    changes: tokio::sync::broadcast::Receiver<jukelet_api::stream::Message>,
    /// The listen's place among its token's, given back when its stream ends.
    slot: Option<Slot>,
}

/// The listens open over HTTP, by the hash of the secret of the token each was opened with.
#[derive(Clone, Default)]
pub(super) struct Listens(
    std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<crate::users::Hashed, usize>>>,
);

impl Listens {
    /// A place for one more listen of the token of `bearer`, if it has fewer than [`subscriptions::LISTENS_AT_MOST`]
    /// open; a request without a token is refused before it gets here. A place is given back when the listen's stream
    /// ends, which it does once the client is gone and nothing more is written to it.
    fn take(&self, bearer: Option<&str>) -> Option<Slot> {
        let key = crate::users::Hashed::of(bearer.unwrap_or_default());
        let mut open = self.0.lock().ok()?;
        let count = open.entry(key.clone()).or_default();
        if *count >= subscriptions::LISTENS_AT_MOST {
            return None;
        }
        *count += 1;
        Some(Slot {
            listens: self.clone(),
            key,
        })
    }
}

/// One listen's place among its token's; dropped, it is free again.
pub(super) struct Slot {
    listens: Listens,
    key: crate::users::Hashed,
}

impl Drop for Slot {
    fn drop(&mut self) {
        if let Ok(mut open) = self.listens.0.lock()
            && let Some(count) = open.get_mut(&self.key)
        {
            *count = count.saturating_sub(1);
            if *count == 0 {
                open.remove(&self.key);
            }
        }
    }
}

/// How often a listen's stream says it is still open while nothing changes, as MCP asks of a long stream.
const KEEP_ALIVE: Duration = Duration::from_secs(25);

/// The answer to a listen whose `acknowledgement` the server made: an event stream with it first, then a notice of each
/// change of what a read of a resource it watches shows, and a comment every [`KEEP_ALIVE`]. The node's changes are
/// read as the API's stream reads them; each that may change what an output watched plays, or which profiles the
/// stations offer and so what a read of it names, is followed by a read of its resources under every guard of a read,
/// and only a resource whose read shows other than before is told, never what changed: a change of a private profile's
/// session that a read shows only as `private` is not told, beyond its state. The stream ends when the client closes
/// it, as MCP's cancellation of a listen over HTTP is, and the node ends it with the listen's answer once the token it
/// was opened with ends, is revoked or makes another caller, as the API's stream is closed then.
fn listen(
    api: Api,
    caller: Caller,
    asked: Asked,
    listen: Listen,
    acknowledgement: Value,
) -> Response {
    let Listen {
        id,
        watched,
        mut changes,
        slot,
    } = listen;
    let looked_at = LookedAt {
        session: asked.token.clone(),
        bearer: asked.bearer.as_deref().map(crate::users::Hashed::of),
        moves: api.access.clock.moves(),
    };
    let (sender, receiver) = tokio::sync::mpsc::channel::<axum::body::Bytes>(16);
    let _ = sender.try_send(event(&acknowledgement));
    tokio::spawn(async move {
        // Held while the stream is open, and given back once this task ends, however it ends.
        let _slot = slot;
        let mut looked_at = looked_at;
        let mut alive = tokio::time::interval(KEEP_ALIVE);
        alive.tick().await;
        let mut look = tokio::time::interval(super::SESSION_LOOKED_AT);
        look.tick().await;
        let mut moves = looked_at.moves.take();
        // Reads, on a blocking thread as the server asks, the resources of `outputs` and gives what is to be told.
        let read = |outputs: BTreeSet<String>| {
            let (api, caller, asked, watched) =
                (api.clone(), caller.clone(), asked.clone(), watched.clone());
            async move {
                tokio::task::spawn_blocking(move || {
                    let mut server = asking(api, caller, asked);
                    let mut seen = |uri: &str| server.seen(uri);
                    (outputs.iter())
                        .flat_map(|output| subscriptions::told(&watched, output, &mut seen))
                        .collect::<Vec<Value>>()
                })
                .await
                .unwrap_or_default()
            }
        };
        loop {
            let told: Vec<Value> = tokio::select! {
                () = sender.closed() => return,
                _ = alive.tick() => {
                    if sender.send(axum::body::Bytes::from_static(b":\n\n")).await.is_err() {
                        return;
                    }
                    continue;
                },
                _ = look.tick() => match super::may_go_on(&api, &caller, &looked_at).await {
                    true => continue,
                    false => vec![subscriptions::ended(&id)],
                },
                () = super::moved(&mut moves) => match super::may_go_on(&api, &caller, &looked_at).await {
                    true => continue,
                    false => vec![subscriptions::ended(&id)],
                },
                change = changes.recv() => match change {
                    Ok(message) => match &message.event {
                        Event::PlaybackChanged { playing } => {
                            read(BTreeSet::from([playing.output.to_string()])).await
                        }
                        // Which profiles the stations offer, so whose session a read names, may have changed: with
                        // another active profile, or with the configuration, which the node applies with this change.
                        Event::ProfileChanged { .. } => {
                            let outputs: BTreeSet<String> =
                                watched.lock().map(|watched| watched.outputs()).unwrap_or_default();
                            read(outputs).await
                        }
                        _ => continue,
                    },
                    // Changes were dropped while the stream fell behind: each output watched may have changed.
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        let outputs: BTreeSet<String> =
                            watched.lock().map(|watched| watched.outputs()).unwrap_or_default();
                        read(outputs).await
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => vec![subscriptions::ended(&id)],
                },
            };
            for message in &told {
                if sender.send(event(message)).await.is_err() {
                    return;
                }
            }
            if told.iter().any(|message| message.get("result").is_some()) {
                return;
            }
        }
    });
    let mut response = axum::body::Body::from_stream(Frames(receiver)).into_response();
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/event-stream"));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    headers.insert("x-accel-buffering", HeaderValue::from_static("no"));
    response
}

/// A message as an event of the stream.
fn event(message: &Value) -> axum::body::Bytes {
    axum::body::Bytes::from(format!("event: message\ndata: {message}\n\n"))
}

/// The events of a listen's stream, as the task that follows the node sends them.
struct Frames(tokio::sync::mpsc::Receiver<axum::body::Bytes>);

impl futures_core::Stream for Frames {
    type Item = Result<axum::body::Bytes, std::convert::Infallible>;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.0.poll_recv(context).map(|frame| frame.map(Ok))
    }
}

/// `GET` and `DELETE` of `/mcp`: no stream is opened and no session is ended, as none is made.
pub(super) async fn not_allowed() -> Response {
    let mut response = StatusCode::METHOD_NOT_ALLOWED.into_response();
    response
        .headers_mut()
        .insert(ALLOW, HeaderValue::from_static("POST"));
    response
}

/// The refusal of a request without a token, in the API's words, with the scheme a client is to use.
fn needs_a_token() -> Response {
    let error = Error {
        kind: ErrorKind::Authentication,
        message: "the node serves MCP to a token alone: send its secret as `Authorization: Bearer <secret>`; an \
                  assistant on the node's machine without a token uses `jukelet mcp`"
            .into(),
        reason: Some("token-needed".into()),
    };
    let mut response = super::respond(&error);
    response
        .headers_mut()
        .insert(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    response
}

/// A JSON-RPC error that answers no request, as MCP lets an HTTP error carry.
fn refused(status: StatusCode, code: i64, message: &str) -> Response {
    answered(status, failure(&Value::Null, code, message, None))
}

fn answered(status: StatusCode, answer: Value) -> Response {
    (status, axum::Json(answer)).into_response()
}

/// Whether the body is said to be JSON.
fn is_json(value: Option<&HeaderValue>) -> bool {
    let Some(value) = value.and_then(|value| value.to_str().ok()) else {
        return false;
    };
    let media = value.split(';').next().unwrap_or_default().trim();
    media.eq_ignore_ascii_case("application/json")
}

/// Whether a client takes an answer in JSON: it says so, or says nothing of what it takes.
fn accepts_json(value: Option<&HeaderValue>) -> bool {
    let Some(value) = value else { return true };
    let Ok(value) = value.to_str() else {
        return false;
    };
    value.split(',').any(|range| {
        let media = range.split(';').next().unwrap_or_default().trim();
        ["application/json", "application/*", "*/*"]
            .iter()
            .any(|taken| media.eq_ignore_ascii_case(taken))
    })
}

/// Whether a client takes an event stream: it says so, or says nothing of what it takes.
fn accepts_events(value: Option<&HeaderValue>) -> bool {
    let Some(value) = value else { return true };
    let Ok(value) = value.to_str() else {
        return false;
    };
    value.split(',').any(|range| {
        let media = range.split(';').next().unwrap_or_default().trim();
        ["text/event-stream", "text/*", "*/*"]
            .iter()
            .any(|taken| media.eq_ignore_ascii_case(taken))
    })
}

/// A header's value as text, if the request has it once.
fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?;
    values.next().is_none().then_some(())?;
    value.to_str().ok()
}

/// Checks that the headers of a request of 2026-07-28 mirror its body: its revision, its method and, for a tool, a
/// resource or a prompt, its name. Says what does not.
fn mirrored(
    headers: &HeaderMap,
    revision: &str,
    method: &str,
    params: Option<&serde_json::Map<String, Value>>,
) -> Result<(), String> {
    let same = |name: &str, body: &str| match header(headers, name) {
        None => Err(format!("the request has no single `{name}` header")),
        Some(value) if value == body => Ok(()),
        Some(value) => Err(format!(
            "`{name}` says '{value}' where the body says '{body}'"
        )),
    };
    same(PROTOCOL_VERSION_HEADER, revision)?;
    same(METHOD_HEADER, method)?;
    let named = match method {
        "tools/call" | "prompts/get" => Some("name"),
        "resources/read" => Some("uri"),
        _ => None,
    };
    if let Some(field) = named {
        let body = params
            .and_then(|params| params.get(field))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let value = header(headers, NAME_HEADER)
            .ok_or_else(|| format!("the request has no single `{NAME_HEADER}` header"))?;
        let value = decoded(value).ok_or_else(|| {
            format!("`{NAME_HEADER}` is not valid Base64 between `=?base64?` and `?=`")
        })?;
        if value != body {
            return Err(format!(
                "`{NAME_HEADER}` says '{value}' where the body says '{body}'"
            ));
        }
    }
    Ok(())
}

/// Why a request of the revisions with `initialize` is not served: the error's code, its message and its data.
type Unserved = (i64, String, Option<Value>);

/// The revision a request of the revisions with `initialize` is served by, as its `MCP-Protocol-Version` header names
/// it; nothing for `initialize` itself, whatever its header says, and for a ping without one before it. A later request
/// with no such header, or one that names a revision not spoken here, is not served.
fn legacy(headers: &HeaderMap, method: &str) -> Result<Option<&'static str>, Unserved> {
    // `initialize` negotiates the revision in its body, whatever a header says, as over standard input: a client that
    // sends the header with every request, `initialize` too, is answered with a revision spoken here.
    if method == "initialize" {
        return Ok(None);
    }
    let named = header(headers, PROTOCOL_VERSION_HEADER);
    if let Some(agreed) = named.and_then(|named| LEGACY.iter().find(|version| **version == named)) {
        return Ok(Some(agreed));
    }
    if named == Some(MODERN) {
        let why = format!(
            "Header mismatch: `{PROTOCOL_VERSION_HEADER}` says {MODERN}, and the body names no revision in `_meta`, \
             as `{PROTOCOL_VERSION}`"
        );
        return Err((HEADER_MISMATCH, why, None));
    }
    if named.is_none() && method == "ping" {
        return Ok(None);
    }
    let mut supported = vec![MODERN];
    supported.extend(LEGACY);
    let requested = named.unwrap_or(HEADERLESS);
    Err((
        UNSUPPORTED_PROTOCOL_VERSION,
        "Unsupported protocol version: after `initialize`, every request names the revision agreed in its \
         `MCP-Protocol-Version` header"
            .into(),
        Some(json!({ "supported": supported, "requested": requested })),
    ))
}

/// A value of `Mcp-Name` as it was before it was encoded: as it is, or Base64 between `=?base64?` and `?=`.
fn decoded(value: &str) -> Option<String> {
    let Some(encoded) = (value.strip_prefix("=?base64?")).and_then(|rest| rest.strip_suffix("?="))
    else {
        return Some(value.to_owned());
    };
    String::from_utf8(base64(encoded)?).ok()
}

/// Bytes written in the standard Base64 alphabet, with or without its padding.
fn base64(text: &str) -> Option<Vec<u8>> {
    let digit = |byte: u8| -> Option<u32> {
        Some(match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let text = text.trim_end_matches('=');
    if text.len() % 4 == 1 {
        return None;
    }
    let mut bytes = Vec::with_capacity(text.len() * 3 / 4);
    for chunk in text.as_bytes().chunks(4) {
        let mut bits = 0_u32;
        for byte in chunk {
            bits = bits << 6 | digit(*byte)?;
        }
        bits <<= 6 * (4 - chunk.len() as u32);
        let whole = bits.to_be_bytes();
        bytes.extend_from_slice(&whole[1..chunk.len()]);
    }
    Some(bytes)
}

/// Asks the node for an operation as the route of the API would, as `caller`, and gives its answer or its refusal.
pub(super) async fn operate(
    api: &Api,
    caller: &Caller,
    asked: &Asked,
    operation: &Operation,
) -> Result<Value, Problem> {
    let (name, response) = match operation {
        Operation::Query(name, argument) => {
            let uri = format!("/api/v{VERSION}/queries/{name}{argument}");
            let uri: Uri = (uri.parse()).map_err(|_| {
                Problem::from(format!("the fields of {name} cannot be put in an address"))
            })?;
            let response = super::query(
                State(api.clone()),
                Extension(caller.clone()),
                Extension(asked.clone()),
                Path(name.clone()),
                uri,
            )
            .await;
            (name, response)
        }
        Operation::Command(name, body) => {
            let response = super::command(
                State(api.clone()),
                Extension(caller.clone()),
                Extension(asked.clone()),
                Path(name.clone()),
                axum::body::Body::from(body.to_string()),
            )
            .await;
            (name, response)
        }
    };
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .map_err(|error| {
            Problem::from(format!("the answer to {name} could not be read: {error}"))
        })?;
    let body: Value = match body.is_empty() {
        true => Value::Null,
        false => serde_json::from_slice(&body)
            .map_err(|_| Problem::from(format!("the answer to {name} is not JSON")))?,
    };
    if status == StatusCode::OK {
        return Ok(body);
    }
    // An error of the API says what is wrong in `message`, as `jukelet mcp` reads it over HTTP.
    let message = body["message"].as_str().map(str::to_owned);
    Err(Problem {
        kind: body["kind"].as_str().map(str::to_owned),
        reason: body["reason"].as_str().map(str::to_owned),
        said: format!(
            "the node refused {name}: {}",
            message
                .clone()
                .unwrap_or(format!("status {}", status.as_u16()))
        ),
        message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_read_as_it_is_or_from_base64() {
        assert_eq!(decoded("node_overview").as_deref(), Some("node_overview"));
        assert_eq!(
            decoded("=?base64?SGVsbG8sIOS4lueVjA==?=").as_deref(),
            Some("Hello, 世界")
        );
        assert_eq!(decoded("=?base64?amVsbG8=?=").as_deref(), Some("jello"));
        assert_eq!(
            decoded("=?base64?IHBhZGRlZCA?=").as_deref(),
            Some(" padded ")
        );
        assert_eq!(decoded("=?base64?a?=").as_deref(), None);
        assert_eq!(decoded("=?base64?!!!!?=").as_deref(), None);
    }

    #[test]
    fn json_is_what_is_sent_and_what_is_taken() {
        let value = |text: &'static str| HeaderValue::from_static(text);
        assert!(is_json(Some(&value("application/json"))));
        assert!(is_json(Some(&value("Application/JSON; charset=utf-8"))));
        assert!(!is_json(Some(&value("text/plain"))));
        assert!(!is_json(None));
        assert!(accepts_json(None));
        assert!(accepts_json(Some(&value(
            "application/json, text/event-stream"
        ))));
        assert!(accepts_json(Some(&value("*/*"))));
        assert!(!accepts_json(Some(&value("text/event-stream"))));
    }
}
