//! The published descriptions of the API are what the code generates.
//!
//! `schemas/openapi.json` and `schemas/asyncapi.json` are compared with the output of `jukelet_api::document`.
//! After a change to the API's types, regenerate them and commit them with the change, so that a review shows
//! what changed for clients:
//!
//! ```sh
//! JUKELET_UPDATE_SCHEMAS=1 cargo test -p jukelet-api --test documents
//! ```

use jukelet_api::Kind;
use jukelet_api::document::{asyncapi, names, openapi, text};
use serde_json::Value;
use std::path::PathBuf;

fn published(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../schemas")
        .join(name)
}

fn check(name: &str, document: &Value) {
    let path = published(name);
    let generated = text(document);
    if std::env::var_os("JUKELET_UPDATE_SCHEMAS").is_some() {
        std::fs::write(&path, &generated).unwrap();
        return;
    }
    let stored = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        stored == generated,
        "{} is not what the code generates. If the change is intended, regenerate it with\n  \
         JUKELET_UPDATE_SCHEMAS=1 cargo test -p jukelet-api --test documents\nand commit it.",
        path.display()
    );
}

#[test]
fn the_published_documents_are_up_to_date() {
    check("openapi.json", &openapi());
    check("asyncapi.json", &asyncapi());
}

/// Two types of one name are both described, and the generator numbers the second (`Entry`, `Entry2`): a client
/// that uses the first name may then get the other type after a change that added it, and the numbered name says
/// nothing. A schema whose name ends in digits after the name of another schema is such a duplicate.
#[test]
fn no_schema_is_a_numbered_duplicate_of_another() {
    for (document, described) in [("openapi.json", openapi()), ("asyncapi.json", asyncapi())] {
        let schemas = described["components"]["schemas"].as_object().unwrap();
        for name in schemas.keys() {
            let stem = name.trim_end_matches(|c: char| c.is_ascii_digit());
            assert!(
                stem == name || !schemas.contains_key(stem),
                "{document} describes two types named {stem}, the second as {name}: give one of them a name \
                 of its own with #[schemars(rename = \"…\")]"
            );
        }
    }
}

#[test]
fn every_operation_has_its_path_and_its_method() {
    let document = openapi();
    assert_eq!(document["openapi"], "3.1.0");
    let operations = names();
    assert_eq!(
        operations.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
        [
            "account.notices",
            "account.sign-in.begin",
            "account.sign-in.complete",
            "account.sign-in.finish",
            "account.sign-out",
            "audit.log",
            "behaviour.clear",
            "behaviour.explain",
            "behaviour.set",
            "collection.add",
            "collection.create",
            "collection.move-item",
            "collection.remove",
            "collection.remove-item",
            "config.change",
            "config.get",
            "config.history",
            "config.history-delete",
            "config.overrides",
            "config.restore",
            "config.revert",
            "config.schema",
            "config.undo",
            "confirmation.approve",
            "confirmation.deny",
            "confirmation.list",
            "counters.reset",
            "favourite.set",
            "history.delete",
            "history.list",
            "history.status",
            "item.update",
            "node.clear-state-replaced",
            "node.compatibility",
            "node.devices",
            "node.overview",
            "playback.next",
            "playback.now-playing",
            "playback.pause",
            "playback.play",
            "playback.previous",
            "playback.resume",
            "playback.set-volume",
            "playback.stop",
            "plugin.restart",
            "profile.attach-screen",
            "profile.create",
            "profile.detach-screen",
            "profile.favourites",
            "profile.remove",
            "profile.set-home",
            "profile.update",
            "progress.finish",
            "rule.add",
            "rule.remove",
            "rule.update",
            "rules.explain",
            "rules.log",
            "scene.run",
            "screen.create",
            "screen.get",
            "screen.list",
            "screen.remove",
            "screen.update",
            "screen.users",
            "series.entries",
            "series.refresh",
            "series.restart",
            "series.step-back",
            "session.sign-in",
            "session.sign-out",
            "session.status",
            "setup.finish",
            "setup.show-code",
            "setup.status",
            "source.search",
            "station.blocked",
            "station.mode",
            "station.profile",
            "station.start-mode",
            "station.stop-mode",
            "station.switch-profile",
            "statistics.blocked",
            "statistics.limits",
            "statistics.listening",
            "statistics.top",
            "statistics.unused",
            "surface.press",
            "surface.screen",
            "tile.add",
            "tile.bind",
            "tile.hide-for",
            "tile.move",
            "tile.remove",
            "tile.show-for",
            "tile.unbind",
            "tile.update",
            "token.list",
            "token.make",
            "token.revoke",
            "tree.list",
            "user.create",
            "user.list",
            "user.remove",
            "user.set-password",
            "user.set-role"
        ]
    );
    for (name, kind) in operations {
        let (folder, method, other) = match kind {
            Kind::Command => ("commands", "post", "get"),
            Kind::Query => ("queries", "get", "post"),
        };
        let path = &document["paths"][format!("/api/v1/{folder}/{name}")];
        assert_eq!(path[method]["operationId"], name, "{name}");
        assert!(path[other].is_null(), "{name} has one method");
        assert!(
            path[method]["responses"]["200"].is_object()
                && path[method]["responses"]["default"].is_object()
        );
        assert!(
            path[method]["summary"]
                .as_str()
                .is_some_and(|summary| !summary.is_empty()),
            "{name} has a summary"
        );
        // Who may call it, and how it is refused: every operation can be refused before it is read, and every one
        // that is not open to anyone answers a caller who has not signed in.
        assert!(
            path[method]["description"]
                .as_str()
                .is_some_and(|said| said.starts_with("Who may call it: ")),
            "{name} says who may call it"
        );
        assert!(path[method]["x-permission"].is_string(), "{name}");
        assert!(path[method]["responses"]["403"].is_object(), "{name}");
        let open = path[method]["x-permission"] == "anyone";
        assert_eq!(
            path[method]["responses"]["401"].is_object(),
            !open,
            "{name}"
        );
        assert!(path[method]["security"].is_array(), "{name}");
    }
    let throttled: Vec<&String> = (document["paths"].as_object().unwrap().iter())
        .filter(|(_, path)| {
            path.as_object()
                .unwrap()
                .values()
                .any(|method| method["responses"]["429"].is_object())
        })
        .map(|(path, _)| path)
        .collect();
    assert_eq!(
        throttled,
        [
            "/api/v1/commands/session.sign-in",
            "/api/v1/commands/setup.finish"
        ]
    );
    let schemes = &document["components"]["securitySchemes"];
    assert_eq!(
        (&schemes["session"]["in"], &schemes["session"]["name"]),
        (&"cookie".into(), &"jukelet-session".into())
    );
    assert_eq!(
        (
            &schemes["antiForgery"]["in"],
            &schemes["antiForgery"]["name"]
        ),
        (&"header".into(), &"jukelet-anti-forgery".into())
    );
}

#[test]
fn a_command_takes_a_body_and_a_query_takes_parameters() {
    let document = openapi();
    let press = &document["paths"]["/api/v1/commands/surface.press"]["post"];
    assert_eq!(
        press["requestBody"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/Press"
    );
    assert_eq!(
        press["responses"]["200"]["content"]["application/json"]["schema"]["type"],
        "null"
    );

    let screen = &document["paths"]["/api/v1/queries/surface.screen"]["get"];
    assert_eq!(screen["parameters"][0]["name"], "surface");
    assert_eq!(
        (
            &screen["parameters"][0]["in"],
            &screen["parameters"][0]["required"]
        ),
        (&"query".into(), &true.into())
    );
    assert_eq!(
        screen["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/Shown"
    );
    assert_eq!(
        document["paths"]["/api/v1/queries/node.overview"]["get"]["parameters"],
        Value::Array(vec![])
    );

    // Every reference in the document leads to a schema that is in it.
    let schemas = document["components"]["schemas"].as_object().unwrap();
    let text = document.to_string();
    for reference in text.split("\"#/components/schemas/").skip(1) {
        let name = reference.split('"').next().unwrap();
        assert!(
            schemas.contains_key(name),
            "the schema {name} is referred to and missing"
        );
    }
    assert!(schemas.contains_key("Error") && schemas.contains_key("Key"));
}

#[test]
fn the_stream_is_described_with_its_three_messages() {
    let document = asyncapi();
    assert_eq!(document["asyncapi"], "3.0.0");
    let channel = &document["channels"]["stream"];
    assert_eq!(channel["address"], "/api/v1/stream");
    assert_eq!(
        channel["messages"]["subscribe"]["payload"]["$ref"],
        "#/components/schemas/Subscribe"
    );
    assert_eq!(
        channel["messages"]["change"]["payload"]["$ref"],
        "#/components/schemas/Message"
    );
    assert_eq!(
        channel["messages"]["refusal"]["payload"]["$ref"],
        "#/components/schemas/Error"
    );
    assert_eq!(document["operations"]["subscribe"]["action"], "receive");
    assert_eq!(document["operations"]["publish"]["action"], "send");
    let schemas = document["components"]["schemas"].as_object().unwrap();
    for name in [
        "Subscribe",
        "Message",
        "Topic",
        "Event",
        "Shown",
        "Playing",
        "Error",
    ] {
        assert!(schemas.contains_key(name), "{name}");
    }
}
