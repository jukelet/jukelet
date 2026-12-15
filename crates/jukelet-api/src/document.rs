//! The published descriptions of the API (ADR 0007): an OpenAPI document for commands and queries and an
//! AsyncAPI document for the event stream, both generated from the types of this crate.
//!
//! [`operations`] is the list of everything a client can call. The documents, the server's own check that it
//! serves each of them, and later the CLI and the MCP tools all read that one list, so that an operation cannot
//! exist in one place and be missing in another (F-MCP-1).
//!
//! The documents in `schemas/` at the root of the repository are these functions' output; a test keeps them in
//! step.

use crate::account::{BeginSignIn, CompleteSignIn, FinishSignIn, Notices, SignOut};
use crate::audit;
use crate::behaviour::{ClearBehaviour, Explain, SetBehaviour};
use crate::collection::{
    AddToCollection, CreateCollection, MoveInCollection, RemoveCollection, RemoveFromCollection,
};
use crate::config::{
    Change, Get as ConfigGet, History, HistoryDelete, Overrides, Restore, Revert, Schema, Undo,
};
use crate::confirmation;
use crate::error::Error;
use crate::favourite::{Favourites, SetFavourite};
use crate::history;
use crate::item::UpdateItem;
use crate::node::{ClearStateReplaced, Compatibility, Devices, Overview, RestartPlugin};
use crate::permission::ByToken;
use crate::playback::{Next, NowPlaying, Pause, Play, Previous, Resume, SetVolume, Stop};
use crate::profile::{
    AttachScreen, CreateProfile, DetachScreen, RemoveProfile, SetHome, UpdateProfile,
};
use crate::rule::{AddRule, RemoveRule, UpdateRule};
use crate::rules;
use crate::screen::{CreateScreen, GetScreen, ListScreens, RemoveScreen, UpdateScreen, Users};
use crate::search::Search;
use crate::series::{Entries, Finish, Refresh, Restart, StepBack};
use crate::session::{ANTI_FORGERY, COOKIE, SessionSignIn, SessionSignOut, SessionStatus};
use crate::setup::{FinishSetup, SetupStatus, ShowSetupCode};
use crate::station::{Blocked, Mode, Profile, StartMode, StopMode, SwitchProfile};
use crate::stream::{Message, Subscribe};
use crate::surface::{Press, Screen};
use crate::tile::{
    AddTile, BindTile, HideTile, MoveTile, RemoveTile, ShowTile, UnbindTile, UpdateTile,
};
use crate::token::{ListTokens, MakeToken, RevokeToken};
use crate::tree::ListTree;
use crate::user::{CreateUser, ListUsers, RemoveUser, SetPassword, SetRole};
use crate::{Kind, Operation, Permission, VERSION};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use schemars::generate::{SchemaGenerator, SchemaSettings};
use serde_json::{Map, Value, json};

/// One operation as the documents describe it.
#[derive(Debug, Clone, PartialEq)]
pub struct Described {
    pub name: &'static str,
    pub kind: Kind,
    /// Who may call it.
    pub permission: Permission,
    /// What a call made with a token may do with it.
    pub by_token: ByToken,
    /// The schema of what the operation takes: the body of a command, the parameters of a query.
    pub input: Value,
    /// The schema of what it answers with.
    pub output: Value,
}

fn describe<O: Operation>(schemas: &mut SchemaGenerator) -> Described {
    Described {
        name: O::NAME,
        kind: O::KIND,
        permission: O::PERMISSION,
        by_token: O::BY_TOKEN,
        input: schemas.subschema_for::<O>().to_value(),
        output: schemas.subschema_for::<O::Output>().to_value(),
    }
}

/// Every operation of the API, in the order of their names. A new operation is added here; the tests of the
/// server then insist that it is served.
pub fn operations(schemas: &mut SchemaGenerator) -> Vec<Described> {
    let mut operations = vec![
        describe::<BeginSignIn>(schemas),
        describe::<FinishSignIn>(schemas),
        describe::<CompleteSignIn>(schemas),
        describe::<SignOut>(schemas),
        describe::<Notices>(schemas),
        describe::<audit::Log>(schemas),
        describe::<Explain>(schemas),
        describe::<Change>(schemas),
        describe::<ConfigGet>(schemas),
        describe::<Overrides>(schemas),
        describe::<Schema>(schemas),
        describe::<History>(schemas),
        describe::<Undo>(schemas),
        describe::<Revert>(schemas),
        describe::<Restore>(schemas),
        describe::<HistoryDelete>(schemas),
        describe::<confirmation::List>(schemas),
        describe::<confirmation::Approve>(schemas),
        describe::<confirmation::Deny>(schemas),
        describe::<Compatibility>(schemas),
        describe::<Devices>(schemas),
        describe::<Overview>(schemas),
        describe::<RestartPlugin>(schemas),
        describe::<ClearStateReplaced>(schemas),
        describe::<NowPlaying>(schemas),
        describe::<Stop>(schemas),
        describe::<Play>(schemas),
        describe::<Pause>(schemas),
        describe::<Resume>(schemas),
        describe::<Next>(schemas),
        describe::<Previous>(schemas),
        describe::<SetVolume>(schemas),
        describe::<rules::RunScene>(schemas),
        describe::<Profile>(schemas),
        describe::<Blocked>(schemas),
        describe::<SwitchProfile>(schemas),
        describe::<Mode>(schemas),
        describe::<StartMode>(schemas),
        describe::<StopMode>(schemas),
        describe::<Press>(schemas),
        describe::<Screen>(schemas),
        describe::<Users>(schemas),
        describe::<ListScreens>(schemas),
        describe::<GetScreen>(schemas),
        describe::<CreateScreen>(schemas),
        describe::<UpdateScreen>(schemas),
        describe::<RemoveScreen>(schemas),
        describe::<AddTile>(schemas),
        describe::<UpdateTile>(schemas),
        describe::<MoveTile>(schemas),
        describe::<RemoveTile>(schemas),
        describe::<BindTile>(schemas),
        describe::<UnbindTile>(schemas),
        describe::<HideTile>(schemas),
        describe::<ShowTile>(schemas),
        describe::<SetBehaviour>(schemas),
        describe::<ClearBehaviour>(schemas),
        describe::<CreateProfile>(schemas),
        describe::<UpdateProfile>(schemas),
        describe::<RemoveProfile>(schemas),
        describe::<AttachScreen>(schemas),
        describe::<DetachScreen>(schemas),
        describe::<SetHome>(schemas),
        describe::<UpdateItem>(schemas),
        describe::<CreateCollection>(schemas),
        describe::<AddToCollection>(schemas),
        describe::<RemoveFromCollection>(schemas),
        describe::<MoveInCollection>(schemas),
        describe::<RemoveCollection>(schemas),
        describe::<AddRule>(schemas),
        describe::<UpdateRule>(schemas),
        describe::<RemoveRule>(schemas),
        describe::<Search>(schemas),
        describe::<ListTree>(schemas),
        describe::<Entries>(schemas),
        describe::<Favourites>(schemas),
        describe::<SetFavourite>(schemas),
        describe::<history::List>(schemas),
        describe::<history::Delete>(schemas),
        describe::<history::Status>(schemas),
        describe::<history::Listening>(schemas),
        describe::<history::Top>(schemas),
        describe::<history::Blocked>(schemas),
        describe::<history::Limits>(schemas),
        describe::<history::Unused>(schemas),
        describe::<Finish>(schemas),
        describe::<rules::Explain>(schemas),
        describe::<rules::Log>(schemas),
        describe::<rules::Reset>(schemas),
        describe::<Refresh>(schemas),
        describe::<Restart>(schemas),
        describe::<StepBack>(schemas),
        describe::<SessionSignIn>(schemas),
        describe::<SessionSignOut>(schemas),
        describe::<SessionStatus>(schemas),
        describe::<SetupStatus>(schemas),
        describe::<ShowSetupCode>(schemas),
        describe::<FinishSetup>(schemas),
        describe::<ListUsers>(schemas),
        describe::<CreateUser>(schemas),
        describe::<RemoveUser>(schemas),
        describe::<SetRole>(schemas),
        describe::<SetPassword>(schemas),
        describe::<MakeToken>(schemas),
        describe::<ListTokens>(schemas),
        describe::<RevokeToken>(schemas),
    ];
    operations.sort_by_key(|operation| operation.name);
    operations
}

/// The names and kinds of every operation, for code that does not need the schemas.
pub fn names() -> Vec<(&'static str, Kind)> {
    let operations = operations(&mut generator());
    operations
        .into_iter()
        .map(|operation| (operation.name, operation.kind))
        .collect()
}

/// The name, the kind and the permission of every operation, for code that checks callers.
pub fn permissions() -> Vec<(&'static str, Kind, Permission)> {
    let operations = operations(&mut generator());
    operations
        .into_iter()
        .map(|operation| (operation.name, operation.kind, operation.permission))
        .collect()
}

/// The name of every operation and what a call made with a token may do with it, for code that checks callers.
pub fn by_token() -> Vec<(&'static str, ByToken)> {
    let operations = operations(&mut generator());
    operations
        .into_iter()
        .map(|operation| (operation.name, operation.by_token))
        .collect()
}

/// The operations whose failed tries are counted, and which are refused for a while after too many: a sign-in and
/// the entry of the setup code.
pub const THROTTLED: [&str; 2] = [SessionSignIn::NAME, FinishSetup::NAME];

/// A schema generator whose references point into the documents' shared schemas.
fn generator() -> SchemaGenerator {
    let mut settings = SchemaSettings::draft2020_12();
    settings.definitions_path = "#/components/schemas/".into();
    settings.into_generator()
}

/// The licence of the code (ADR 0026) as an SPDX expression.
const LICENCE: &str = "MIT OR Apache-2.0";

fn info(title: &str, description: &str, license: Value) -> Value {
    json!({
        "title": title,
        "version": env!("CARGO_PKG_VERSION"),
        "description": description,
        "license": license,
    })
}

fn content(schema: Value) -> Value {
    json!({ "application/json": { "schema": schema } })
}

/// The description a type's documentation gave its schema, to its first full stop.
fn summary(schemas: &Map<String, Value>, schema: &Value) -> Option<String> {
    let name = schema.get("$ref")?.as_str()?.rsplit('/').next()?;
    let description = schemas.get(name)?.get("description")?.as_str()?;
    let sentence = description
        .split_once(". ")
        .map_or(description, |(first, _)| first);
    Some(sentence.trim_end_matches('.').replace('\n', " "))
}

/// The OpenAPI 3.1 document of the commands, the queries and the tile images.
pub fn openapi() -> Value {
    let mut generator = generator();
    let operations = operations(&mut generator);
    let error = generator.subschema_for::<Error>().to_value();
    // The messages of the event stream are described in the AsyncAPI document. Their schemas are here too, so
    // that a client generated from this document has the types of both.
    generator.subschema_for::<Subscribe>();
    generator.subschema_for::<Message>();
    let schemas = generator.take_definitions(true);

    let failure = json!({
        "description": "The operation was not carried out. The kind of the error decides the status: \
                        validation 400, authentication 401, permission and restriction 403, not-playable 422, \
                        conflict 409, throttled 429, confirmation-pending 202, unavailable 503.",
        "content": content(error.clone()),
    });
    let not_signed_in = json!({
        "description": "The caller has not signed in, and the operation is not open to a caller who has not \
                        (`authentication`, `not-signed-in`); or the request carries a token that is no token, has \
                        ended or was revoked (`authentication`, `token-not-valid`).",
        "content": content(error.clone()),
    });
    let refused = json!({
        "description": "The caller may not do this (`permission`, with the permission it lacks as the reason, as \
                        `administration-needed`); or the request was refused before it was read: it did not come \
                        from this machine or its local network (`not-local`), a proxy passed it on (`forwarded`), \
                        it names a host that is not a local one or comes from a page of another site \
                        (`foreign-origin`), or a command of a session lacks the session's anti-forgery token \
                        (`anti-forgery`). A call made with a token is refused for what only a person makes, \
                        signed in (`person-needed`), and when its user acts as a profile the token may not act as \
                        (`token-cannot-act`).",
        "content": content(error.clone()),
    });
    let pending = json!({
        "description": "A call made with a token that a person confirms first was not made: the node keeps it, and a \
                        signed-in person approves or denies it (`confirmation-pending`, with the confirmation's \
                        identifier as the reason, which `confirmation.list` takes). A command of the kind that each \
                        operation says waits so, and so does one the node finds to need it once it has read it, as \
                        a press that would start a mode.",
        "content": content(error.clone()),
    });
    let throttled = json!({
        "description": "Too many tries failed lately for the name or from the sender (`throttled`, \
                        `too-many-attempts`).",
        "headers": { "Retry-After": {
            "description": "The seconds to wait before trying again.",
            "schema": { "type": "integer", "minimum": 1 },
        }},
        "content": content(error),
    });
    let session = json!({ "session": [] });
    let command = json!({ "session": [], "antiForgery": [] });
    let bearer = json!({ "token": [] });
    let mut paths = Map::new();
    for operation in &operations {
        let folder = match operation.kind {
            Kind::Command => "commands",
            Kind::Query => "queries",
        };
        let mut described = Map::new();
        described.insert("operationId".into(), json!(operation.name));
        if let Some(summary) = summary(&schemas, &operation.input) {
            described.insert("summary".into(), json!(summary));
        }
        described.insert(
            "description".into(),
            json!(match operation.by_token {
                ByToken::Allowed => format!("Who may call it: {}", operation.permission.described()),
                ByToken::Confirmed => format!(
                    "Who may call it: {} A call made with a token waits for a signed-in person to confirm it \
                     (`confirmation-pending`, with the confirmation's identifier as the reason), and is made only \
                     once that person approves it.",
                    operation.permission.described()
                ),
                ByToken::Never => format!(
                    "Who may call it: {} Never a call made with a token.",
                    operation.permission.described()
                ),
            }),
        );
        if operation.by_token != ByToken::Allowed {
            described.insert("x-privileged".into(), json!(true));
        }
        described.insert("x-permission".into(), json!(operation.permission.word()));
        let mut responses = Map::new();
        responses.insert(
            "200".into(),
            json!({ "description": "The answer.", "content": content(operation.output.clone()) }),
        );
        if operation.permission != Permission::Anyone {
            responses.insert("401".into(), not_signed_in.clone());
        }
        responses.insert("403".into(), refused.clone());
        if operation.kind == Kind::Command && operation.by_token != ByToken::Never {
            responses.insert("202".into(), pending.clone());
        }
        if THROTTLED.contains(&operation.name) {
            responses.insert("429".into(), throttled.clone());
        }
        responses.insert("default".into(), failure.clone());
        described.insert("responses".into(), Value::Object(responses));
        // A session's command carries its anti-forgery token; an operation open to anyone needs neither, and a
        // program on the node's own machine needs neither for any operation (the schemes say so).
        let signed = match operation.kind {
            Kind::Command => command.clone(),
            Kind::Query => session.clone(),
        };
        let open = matches!(operation.permission, Permission::Anyone | Permission::Setup);
        let privileged = operation.by_token == ByToken::Never;
        described.insert(
            "security".into(),
            match (open, privileged) {
                (true, _) => json!([{}, signed, bearer]),
                (false, true) => json!([signed]),
                (false, false) => json!([signed, bearer]),
            },
        );
        let method = match operation.kind {
            Kind::Command => {
                described.insert(
                    "requestBody".into(),
                    json!({ "required": true, "content": content(operation.input.clone()) }),
                );
                "post"
            }
            Kind::Query => {
                described.insert("parameters".into(), parameters(&schemas, &operation.input));
                "get"
            }
        };
        let path = format!("/api/v{VERSION}/{folder}/{}", operation.name);
        paths.insert(path, json!({ method: described }));
    }
    paths.insert(
        format!("/api/v{VERSION}/tiles/{{hash}}"),
        json!({ "get": {
            "operationId": "tiles.get",
            "summary": "The image of a tile, by the hash a screen names it with",
            "description": "The hash names the pixels, so the image at an address never changes and may be \
                            kept for ever.",
            "parameters": [{ "name": "hash", "in": "path", "required": true, "schema": { "type": "string" } }],
            "description": "Who may fetch it: a signed-in caller of any role, a guest too.",
            "security": [session, bearer],
            "responses": {
                "200": {
                    "description": "The image.",
                    "content": { "image/png": { "schema": { "type": "string", "contentMediaType": "image/png" } } },
                },
                "401": not_signed_in,
                "403": refused,
                "default": failure,
            },
        }}),
    );

    json!({
        "openapi": "3.1.0",
        "info": info(
            "Jukelet application API",
            "Commands, queries and tile images of a Jukelet node (ADR 0007). The API is not frozen before \
             1.0. The event stream is described in the AsyncAPI document next to this one.",
            json!({ "name": LICENCE, "identifier": LICENCE }),
        ),
        "paths": paths,
        "security": [{ "session": [] }],
        "components": {
            "schemas": schemas,
            "securitySchemes": {
                "session": {
                    "type": "apiKey",
                    "in": "cookie",
                    "name": COOKIE,
                    "description": "The cookie `session.sign-in` and `setup.finish` set: HTTP-only and same-site. \
                                    A program on the node's own machine needs no session: what it asks without \
                                    one, it asks as that machine, which may do everything.",
                },
                "antiForgery": {
                    "type": "apiKey",
                    "in": "header",
                    "name": ANTI_FORGERY,
                    "description": "The session's anti-forgery token, which `session.status` gives: every command \
                                    of a session sends it, with an `Origin` of the node's own address.",
                },
                "token": {
                    "type": "http",
                    "scheme": "bearer",
                    "description": "The secret of a token that `token.make` gave, for a program: it calls as the \
                                    token's user, with no more than the user may do and the token's scopes give.",
                },
            },
        },
    })
}

/// The fields of a query's input as parameters of the address.
fn parameters(schemas: &Map<String, Value>, input: &Value) -> Value {
    let name = input
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(|reference| reference.rsplit('/').next());
    let schema = name.and_then(|name| schemas.get(name)).unwrap_or(input);
    let required: Vec<&str> = schema
        .get("required")
        .and_then(Value::as_array)
        .map(|names| names.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let properties = schema.get("properties").and_then(Value::as_object);
    let parameters = properties.into_iter().flatten().map(|(field, schema)| {
        json!({ "name": field, "in": "query", "required": required.contains(&field.as_str()), "schema": schema })
    });
    Value::Array(parameters.collect())
}

/// The AsyncAPI 3.0 document of the event stream.
pub fn asyncapi() -> Value {
    let mut generator = generator();
    let subscribe = generator.subschema_for::<Subscribe>().to_value();
    let message = generator.subschema_for::<Message>().to_value();
    let error = generator.subschema_for::<Error>().to_value();
    let schemas = generator.take_definitions(true);
    let channel = format!("/api/v{VERSION}/stream");

    json!({
        "asyncapi": "3.0.0",
        "info": info(
            "Jukelet event stream",
            "The WebSocket of a Jukelet node (ADR 0007). A client sends a subscription, receives the current \
             state of what it follows, and then every change. Messages are JSON text frames. Who may open it: a \
             signed-in caller of any role, with the session's cookie and an `Origin` of the node's own address, or \
             a program on the node's own machine.",
            // AsyncAPI 3.0 has no SPDX field in its licence object; OpenAPI 3.1 has.
            json!({ "name": LICENCE }),
        ),
        "channels": {
            "stream": {
                "address": channel,
                "messages": {
                    "subscribe": {
                        "summary": "Follow these topics; replaces the client's earlier subscription",
                        "contentType": "application/json",
                        "payload": subscribe,
                    },
                    "change": {
                        "summary": "Something the client follows has changed, or its state right after subscribing",
                        "contentType": "application/json",
                        "payload": message,
                    },
                    "refusal": {
                        "summary": "What the client sent was not a subscription",
                        "contentType": "application/json",
                        "payload": error,
                    },
                },
            },
        },
        "operations": {
            "subscribe": {
                "action": "receive",
                "channel": { "$ref": "#/channels/stream" },
                "messages": [{ "$ref": "#/channels/stream/messages/subscribe" }],
            },
            "publish": {
                "action": "send",
                "channel": { "$ref": "#/channels/stream" },
                "messages": [
                    { "$ref": "#/channels/stream/messages/change" },
                    { "$ref": "#/channels/stream/messages/refusal" },
                ],
            },
        },
        "components": { "schemas": schemas },
    })
}

/// A document as the text of its file: indented, with a final line end.
pub fn text(document: &Value) -> String {
    let mut text = serde_json::to_string_pretty(document).unwrap_or_else(|_| document.to_string());
    text.push('\n');
    text
}
