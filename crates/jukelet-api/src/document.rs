//! The published descriptions of the API (ADR 0007): an OpenAPI document for commands and queries and an
//! AsyncAPI document for the event stream, both generated from the types of this crate.
//!
//! [`operations`] is the list of everything a client can call. The documents, the server's own check that it
//! serves each of them, and later the CLI and the MCP tools all read that one list, so that an operation cannot
//! exist in one place and be missing in another (F-MCP-1).
//!
//! The documents in `schemas/` at the root of the repository are these functions' output; a test keeps them in
//! step.

use crate::account::{BeginSignIn, FinishSignIn, Notices, SignOut};
use crate::audit;
use crate::behaviour::Explain;
use crate::config::{Change, Overrides, Schema};
use crate::error::Error;
use crate::favourite::{Favourites, SetFavourite};
use crate::history;
use crate::node::{Compatibility, Overview};
use crate::playback::{NowPlaying, Stop};
use crate::rules;
use crate::screen::Users;
use crate::search::Search;
use crate::series::{Entries, Finish, Refresh, Restart, StepBack};
use crate::setup::{FinishSetup, SetupStatus, ShowSetupCode};
use crate::station::{Blocked, Mode, Profile, StartMode, StopMode, SwitchProfile};
use crate::stream::{Message, Subscribe};
use crate::surface::{Press, Screen};
use crate::user::{CreateUser, ListUsers, RemoveUser, SetPassword, SetRole};
use crate::{Kind, Operation, VERSION};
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
    /// The schema of what the operation takes: the body of a command, the parameters of a query.
    pub input: Value,
    /// The schema of what it answers with.
    pub output: Value,
}

fn describe<O: Operation>(schemas: &mut SchemaGenerator) -> Described {
    Described {
        name: O::NAME,
        kind: O::KIND,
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
        describe::<SignOut>(schemas),
        describe::<Notices>(schemas),
        describe::<audit::Log>(schemas),
        describe::<Explain>(schemas),
        describe::<Change>(schemas),
        describe::<Overrides>(schemas),
        describe::<Schema>(schemas),
        describe::<Compatibility>(schemas),
        describe::<Overview>(schemas),
        describe::<NowPlaying>(schemas),
        describe::<Stop>(schemas),
        describe::<Profile>(schemas),
        describe::<Blocked>(schemas),
        describe::<SwitchProfile>(schemas),
        describe::<Mode>(schemas),
        describe::<StartMode>(schemas),
        describe::<StopMode>(schemas),
        describe::<Press>(schemas),
        describe::<Screen>(schemas),
        describe::<Users>(schemas),
        describe::<Search>(schemas),
        describe::<Entries>(schemas),
        describe::<Favourites>(schemas),
        describe::<SetFavourite>(schemas),
        describe::<history::List>(schemas),
        describe::<Finish>(schemas),
        describe::<rules::Explain>(schemas),
        describe::<rules::Log>(schemas),
        describe::<rules::Reset>(schemas),
        describe::<Refresh>(schemas),
        describe::<Restart>(schemas),
        describe::<StepBack>(schemas),
        describe::<SetupStatus>(schemas),
        describe::<ShowSetupCode>(schemas),
        describe::<FinishSetup>(schemas),
        describe::<ListUsers>(schemas),
        describe::<CreateUser>(schemas),
        describe::<RemoveUser>(schemas),
        describe::<SetRole>(schemas),
        describe::<SetPassword>(schemas),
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
                        validation 400, permission and restriction 403, not-playable 422, conflict 409, \
                        confirmation-pending 202, unavailable 503.",
        "content": content(error),
    });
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
            "responses".into(),
            json!({
                "200": { "description": "The answer.", "content": content(operation.output.clone()) },
                "default": failure,
            }),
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
            "responses": {
                "200": {
                    "description": "The image.",
                    "content": { "image/png": { "schema": { "type": "string", "contentMediaType": "image/png" } } },
                },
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
        "components": { "schemas": schemas },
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
             state of what it follows, and then every change. Messages are JSON text frames.",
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
