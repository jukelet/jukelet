//! Who may call each operation of the API (ADR 0013, ADR 0023, ADR 0036): the table of permissions, over every
//! operation and every kind of caller, and the parts that depend on what a call names, as a profile or a user.
//!
//! The table here is written out by hand, operation by operation, so that an operation added to the API without a
//! rule fails these tests until it is given one here and in the table of the API's reference.

mod common;

use common::*;
use jukelet_api::Permission;
use jukelet_api::error::{Error, ErrorKind};
use jukelet_host::caller::{Caller, Role};
use jukelet_host::node::Node;
use jukelet_host::permissions;
use jukelet_host::users::Users;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Who asks, as the columns of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Who {
    /// A program of the node's own machine that did not sign in.
    Local,
    Administrator,
    Member,
    Guest,
    /// Someone of the local network who did not sign in.
    Nobody,
    /// An integration of the configuration, which asks through the plugin contract: no user, granted only to control
    /// playback.
    Integration,
}

const WHO: [Who; 6] = [
    Who::Local,
    Who::Administrator,
    Who::Member,
    Who::Guest,
    Who::Nobody,
    Who::Integration,
];

fn profiles(keys: &[&str]) -> BTreeSet<jukelet_domain::id::ConfigKey> {
    keys.iter().map(|key| key.parse().unwrap()).collect()
}

/// The caller of each column: the member is permitted the household's profile, `family`.
fn caller(who: Who) -> Caller {
    let user = |name: &str, role, permitted: &[&str]| {
        Caller::user(name, role, None, BTreeSet::new(), profiles(permitted)).unwrap()
    };
    match who {
        Who::Local => Caller::local(),
        Who::Administrator => user("ada", Role::Administrator, &[]),
        Who::Member => user("bob", Role::Member, &["family"]),
        Who::Guest => user("cat", Role::Guest, &[]),
        Who::Nobody => Caller::anonymous(),
        Who::Integration => Caller::integration("lights".parse().unwrap()),
    }
}

/// What the table says of an operation on a node that has its users, before the call is read, for each column in
/// the order of [`WHO`]: `y` may call it, `p` is refused as not permitted, `a` as not signed in. An integration may
/// call no more than its grants allow, whatever the operations the node lets integrations ask.
///
/// The last column is written apart: what an administrator's token of every scope may do, `c` where a person confirms
/// the call first, so that a token's call is not made but held for a person (`confirmation-needed`, which the server
/// answers `confirmation-pending` for a command), and `n` where a token never makes it, as it carries a password, signs
/// in at a service or answers a confirmation (`person-needed`). A token of a member or a guest stands in its user's
/// column, less what the last column refuses
/// (`a_token_stands_in_its_user_s_column_less_what_a_person_confirms_first`).
///
/// Reading what the node and its devices show, which anyone in the room sees, is open to every signed-in user, a
/// guest too; what a profile did follows the permission to view its history; changing anything follows the grant
/// that ADR 0013 names for it; administration needs the administrator.
fn table(name: &str) -> &'static str {
    match name {
        "session.sign-in" | "session.sign-out" | "session.status" => "yyyyyy y",
        // Open to anyone only while the node waits for its first administrator.
        "setup.finish" | "setup.show-code" | "setup.status" => "yyyyay y",
        "node.overview"
        | "node.compatibility"
        | "playback.now-playing"
        | "surface.screen"
        | "screen.users"
        | "screen.list"
        | "screen.get"
        | "station.profile"
        | "station.mode"
        | "behaviour.explain"
        | "source.search"
        | "tree.list"
        // The program's own schema of the configuration, which names nothing of the household.
        | "config.schema" => "yyyyay y",
        // The profile the call names is checked once it is read.
        "series.entries"
        | "rules.explain"
        | "history.list"
        | "history.status"
        | "statistics.listening"
        | "statistics.top"
        | "statistics.blocked"
        | "statistics.limits"
        | "statistics.unused" => "yyyyay y",
        "surface.press" | "playback.stop" | "station.switch-profile" => "yyypay y",
        // What a key of the station does: a guest, who has no grant to control playback, uses the device itself. A
        // token's volume is held to the ceiling, as a key's is, and its scene as its press is, before any step runs.
        "playback.set-volume" | "scene.run" => "yyypay y",
        // The keys of playback, and an item a key stands for, each as the station's key does it and as a token's press
        // is held, to the station's active profile.
        "playback.play"
        | "playback.pause"
        | "playback.resume"
        | "playback.next"
        | "playback.previous" => "yyypay y",
        // Favourites are read by whoever may mark them: the profile the call names is checked once it is read.
        "favourite.set" | "profile.favourites" => "yyypay y",
        "series.refresh" => "yyypap y",
        "progress.finish" | "series.restart" | "series.step-back" => "yyypap y",
        // A reset of a count and a mode lift or change standing restrictions.
        "counters.reset" | "station.start-mode" | "station.stop-mode" => "yyypap c",
        // Deleting a history corrects what the node keeps of a profile: the profile the call names is checked once it
        // is read. It cannot be undone.
        "history.delete" => "yyypap c",
        // Each edit is checked by its section once the change is read; the configuration and its overrides are shown
        // by the sections the caller may edit.
        "config.change" | "config.overrides" | "config.get" => "yyypap y",
        // What the step it takes back changed is checked by its section once the step is found. A token takes back
        // only its own steps.
        "config.undo" => "yyypap y",
        // Each is made into the edits of `config.change`, which are checked by their sections as its are.
        "screen.create" | "screen.update" | "tile.add" | "tile.update" | "tile.move" | "tile.bind"
        | "tile.unbind" | "tile.hide-for" | "tile.show-for" | "behaviour.set" | "behaviour.clear" => "yyypap y",
        "profile.create" | "profile.update" | "profile.attach-screen" | "profile.detach-screen"
        | "profile.set-home" | "item.update" | "collection.create" | "collection.add"
        | "collection.remove-item" | "collection.move-item" => "yyypap y",
        // A removal is not taken back by pressing a key: a token's waits for a person.
        "screen.remove" | "tile.remove" | "profile.remove" | "collection.remove" => "yyypap c",
        // A rule changes what a profile may hear: a token's waits for a person.
        "rule.add" | "rule.update" | "rule.remove" => "yyypap c",
        // The history holds the values as written, of every section; taking back another's step is administration. A
        // token neither reads what a person wrote there nor takes back, restores or deletes it.
        "config.history" | "config.revert" | "config.restore" | "config.history-delete" => "yyppap c",
        "rules.log" | "station.blocked" => "yyppap y",
        "audit.log" | "account.notices" | "user.list" => "yyppap y",
        // What a change of the outputs and the stations writes, which is administration; a token reads it, and a person
        // confirms the change.
        "node.devices" => "yyppap y",
        // The secrets of a source's account, a plugin's instance made anew, a replaced state database cleared, and the
        // users.
        "account.sign-out" | "node.clear-state-replaced" | "plugin.restart" | "user.remove" | "user.set-role" => {
            "yyppap c"
        }
        // A user's password, given in the call, and a sign-in at a service, which a person makes there, are never a
        // token's.
        "account.sign-in.begin"
        | "account.sign-in.finish"
        | "account.sign-in.complete"
        | "user.create" => "yyppap n",
        // The user the call names is checked once it is read: a user may change its own password.
        "user.set-password" => "yyyyay n",
        // A user makes, lists and revokes its own tokens; one that may administer the node lists and revokes every
        // user's. A caller without a user, as a program of the node's own machine or an integration, is refused once
        // the call is read: it has no tokens.
        "token.list" => "yyyyay y",
        "token.make" | "token.revoke" => "yyyyay c",
        // A signed-in user sees the confirmations of its own tokens, and one that may administer the node every one; a
        // token only those of its own calls. Only a person answers one, signed in: a caller without a user, as a
        // program of the node's own machine, is refused once the call is read.
        "confirmation.list" => "yyyyay y",
        "confirmation.approve" | "confirmation.deny" => "yyyyay n",
        other => panic!(
            "the operation '{other}' has no rule in this table: give it one here, and in the table of the API's \
             reference"
        ),
    }
}

/// What the table says for one column.
fn expected(name: &str, who: Who) -> char {
    let column = WHO.iter().position(|&each| each == who).unwrap();
    table(name).chars().nth(column).unwrap()
}

/// What the table says of a call made with an administrator's token of every scope.
fn expected_of_a_token(name: &str) -> char {
    table(name).chars().last().unwrap()
}

/// The kind of refusal of an answer to a call made with a token: `c` where a person confirms it first, `n` where a
/// token never makes it, else as [`refusal`].
fn token_refusal<T>(answer: &Result<T, Error>) -> char {
    match answer {
        Err(Error { reason, .. }) if reason.as_deref() == Some("confirmation-needed") => 'c',
        Err(Error { reason, .. }) if reason.as_deref() == Some("person-needed") => 'n',
        _ => refusal(answer),
    }
}

/// The kind of refusal of an answer: `y` for none, `p` for not permitted, `a` for not signed in.
fn refusal<T>(answer: &Result<T, Error>) -> char {
    match answer {
        Err(Error {
            kind: ErrorKind::Authentication,
            reason,
            ..
        }) => {
            assert_eq!(reason.as_deref(), Some("not-signed-in"));
            'a'
        }
        Err(Error {
            kind: ErrorKind::Permission,
            reason,
            ..
        }) if reason
            .as_deref()
            .is_some_and(|reason| reason.ends_with("-needed")) =>
        {
            'p'
        }
        _ => 'y',
    }
}

#[test]
fn every_operation_has_a_rule_for_every_caller() {
    let operations = jukelet_api::document::permissions();
    assert!(operations.len() >= 43, "{}", operations.len());
    for (name, _, permission) in operations {
        for who in WHO {
            let answer = permissions::permit(&caller(who), name, permission, Some(false));
            assert_eq!(
                refusal(&answer),
                expected(name, who),
                "{name} called by {who:?}: {answer:?}"
            );
        }
        // While the node waits for its first administrator, its setup is open to anyone and nothing else is.
        let nobody = permissions::permit(&Caller::anonymous(), name, permission, Some(true));
        let open = matches!(permission, Permission::Anyone | Permission::Setup);
        assert_eq!(nobody.is_ok(), open, "{name}");
    }
}

#[test]
fn a_caller_narrowed_to_controlling_playback_gets_no_more_than_its_grants() {
    // A caller whose grants were taken down to controlling playback, as a token's would be, is held to them by the
    // same table.
    let narrow = Caller::local().within(&jukelet_host::caller::Grants {
        control_playback: true,
        ..jukelet_host::caller::Grants::none()
    });
    for (name, _, permission) in jukelet_api::document::permissions() {
        let answer = permissions::permit(&narrow, name, permission, Some(false));
        let may = matches!(
            permission,
            Permission::Anyone
                | Permission::Setup
                | Permission::SignedIn
                | Permission::ViewProfile
                | Permission::AdministerOrSelf
                | Permission::ControlPlayback
                | Permission::ControlProfile
        );
        assert_eq!(answer.is_ok(), may, "{name}: {answer:?}");
    }
}

/// A caller with a token stands in its user's column, less what a person confirms first, which it is refused as
/// needing a confirmation (`confirmation-needed`), and less what its scopes do not give: a token of every scope gets its
/// user's column, one of `read` alone no more than the column of a caller that may view history and nothing else.
#[test]
fn a_token_stands_in_its_user_s_column_less_what_a_person_confirms_first() {
    use jukelet_api::token::Scope;
    use jukelet_host::caller::Grants;
    let every = [Scope::Read, Scope::Control, Scope::Administration];
    for who in [Who::Administrator, Who::Member, Who::Guest] {
        let limit = Grants::of_token(&every, None, &BTreeSet::new());
        let token = caller(who).with_token("assistant", &limit).unwrap();
        let read = Grants::of_token(&[Scope::Read], None, &BTreeSet::new());
        let reading = caller(who).with_token("reader", &read).unwrap();
        for (name, _, permission) in jukelet_api::document::permissions() {
            let confirmed = matches!(expected_of_a_token(name), 'c' | 'n');
            let column = match (who, expected(name, who)) {
                (Who::Administrator, _) => expected_of_a_token(name),
                (_, 'y') if confirmed => expected_of_a_token(name),
                (_, column) => column,
            };
            let answer = permissions::permit(&token, name, permission, Some(false));
            assert_eq!(
                token_refusal(&answer),
                column,
                "{name} called by {who:?} with a token: {answer:?}"
            );
            let answer = permissions::permit(&reading, name, permission, Some(false));
            let may = !confirmed
                && expected(name, who) == 'y'
                && matches!(
                    permission,
                    Permission::Anyone
                        | Permission::Setup
                        | Permission::SignedIn
                        | Permission::ViewProfile
                        | Permission::ViewEveryProfile
                        | Permission::AdministerOrSelf
                );
            assert_eq!(
                answer.is_ok(),
                may,
                "{name} called by {who:?} with a token of read: {answer:?}"
            );
        }
    }
}

#[test]
fn the_reference_of_the_api_gives_every_operation_its_permission() {
    let page = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/reference/api.md");
    let page = std::fs::read_to_string(page).unwrap();
    let listed: Vec<(String, String)> = (page.lines())
        .filter_map(|line| line.strip_prefix("| `"))
        .filter_map(|row| {
            let (name, rest) = row.split_once("` | ")?;
            let word = rest.strip_suffix(" |")?;
            (!word.contains('|')).then(|| (name.to_owned(), word.to_owned()))
        })
        .collect();
    let mut operations: Vec<(String, String)> = (jukelet_api::document::permissions().into_iter())
        .map(|(name, _, permission)| (name.to_owned(), permission.word().to_owned()))
        .collect();
    operations.sort();
    assert_eq!(listed, operations);
}

fn input<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("the test's input is one the API takes")
}

/// An input the API takes for the operation `name`, as JSON: `{}` for one that takes none.
fn example(name: &str) -> Value {
    let source = json!({ "source": "catalogue", "account": "main" });
    let item = "itm_01hq3v8k2m9x7c4t6b5n0d1f2g";
    match name {
        "account.sign-in.begin" | "account.sign-out" => source,
        "account.sign-in.finish" => {
            json!({ "source": "catalogue", "account": "main", "answer": "made-up" })
        }
        "account.sign-in.complete" => json!({ "state": "made-up", "code": "made-up" }),
        "behaviour.explain" => json!({ "behaviour": "volume" }),
        "config.change" => {
            json!({ "edits": [{ "set": { "path": ["screens", "stories", "name"], "value": "Tales" } }] })
        }
        "config.revert" => json!({ "step": "chg_01hq3v8k2m9x7c4t6b5n0d1f2g" }),
        "config.restore" => json!({ "before": "chg_01hq3v8k2m9x7c4t6b5n0d1f2g" }),
        "counters.reset" => json!({ "profile": "family", "counter": "daily" }),
        "favourite.set" => json!({ "profile": "family", "item": item, "favourite": true }),
        "playback.now-playing" | "playback.stop" => json!({ "output": "browser/tab" }),
        "playback.set-volume" => json!({ "output": "browser/tab", "percent": 30 }),
        "playback.play" => json!({ "output": "browser/tab", "item": item }),
        "playback.pause" | "playback.resume" | "playback.next" | "playback.previous" => {
            json!({ "output": "browser/tab" })
        }
        "scene.run" => json!({ "station": "demo", "scene": "evening" }),
        "profile.favourites" | "history.list" | "history.delete" | "history.status" => {
            json!({ "profile": "family" })
        }
        "statistics.listening"
        | "statistics.top"
        | "statistics.blocked"
        | "statistics.limits"
        | "statistics.unused" => {
            json!({ "profile": "family", "from": "2026-12-01", "to": "2026-12-07" })
        }
        "progress.finish" => json!({ "profile": "family", "item": item }),
        "screen.users" | "screen.get" | "screen.remove" => json!({ "screen": "stories" }),
        "screen.create" => json!({ "name": "Tales" }),
        "screen.update" => json!({ "screen": "stories", "name": "Tales" }),
        "tile.add" => {
            json!({ "screen": "stories", "label": "Tales", "content": { "screen": "stories" } })
        }
        "tile.update" => json!({ "screen": "stories", "tile": "radio", "label": "Tales" }),
        "tile.move" => json!({ "screen": "stories", "tile": "radio", "at": "end" }),
        "tile.remove" => json!({ "screen": "stories", "tile": "radio" }),
        "tile.bind" => {
            json!({ "screen": "stories", "tile": "radio", "gesture": "long-press", "action": { "do": "playback.stop" } })
        }
        "tile.unbind" => json!({ "screen": "stories", "tile": "radio", "gesture": "long-press" }),
        "tile.hide-for" | "tile.show-for" => {
            json!({ "screen": "stories", "tile": "radio", "profile": "family" })
        }
        "behaviour.set" => json!({ "behaviour": "core.next", "value": "none" }),
        "behaviour.clear" => json!({ "behaviour": "core.next" }),
        "profile.create" => json!({ "name": "Tales", "home": "stories" }),
        "profile.update" => json!({ "profile": "family", "name": "Tales" }),
        "profile.remove" => json!({ "profile": "family" }),
        "profile.attach-screen" | "profile.detach-screen" | "profile.set-home" => {
            json!({ "profile": "family", "screen": "stories" })
        }
        "item.update" => json!({ "item": item, "label": "Tales" }),
        "collection.create" => {
            json!({ "name": "Tales", "items": [{ "source": "catalogue", "path": "sam" }] })
        }
        "collection.add" => {
            json!({ "collection": "tales", "item": { "source": "catalogue", "path": "sam" } })
        }
        "collection.remove-item" => json!({ "collection": "tales", "position": 1 }),
        "collection.move-item" => json!({ "collection": "tales", "from": 1, "to": 2 }),
        "collection.remove" => json!({ "collection": "tales" }),
        "rule.add" => json!({ "template": "sleep-timer", "scope": "household" }),
        "rule.update" => json!({ "rule": "nobody-here", "with": { "after": "30m" } }),
        "rule.remove" => json!({ "rule": "nobody-here" }),
        "series.entries" | "series.restart" | "series.step-back" => {
            json!({ "series": "sam", "profile": "family" })
        }
        "series.refresh" => json!({ "series": "sam" }),
        "setup.finish" => {
            json!({ "code": "0000-0000", "name": "eve", "password": "made-up password" })
        }
        "source.search" => json!({ "source": "catalogue", "query": "sam" }),
        "tree.list" => json!({ "tree": "catalogue" }),
        "station.blocked" | "station.mode" | "station.profile" | "station.stop-mode" => {
            json!({ "station": "demo" })
        }
        "station.start-mode" => json!({ "station": "demo", "mode": "quiet" }),
        "station.switch-profile" => json!({ "station": "demo", "profile": "family" }),
        "plugin.restart" => json!({ "kind": "output", "name": "nobody-here" }),
        "surface.press" => json!({ "surface": "deck", "key": 1 }),
        "surface.screen" => json!({ "surface": "deck" }),
        "token.make" => json!({ "name": "assistant", "scopes": ["read"] }),
        "token.revoke" => json!({ "name": "nobody-here" }),
        "user.create" => json!({ "name": "dan", "role": "guest", "password": "made-up password" }),
        "user.remove" => json!({ "name": "nobody-here" }),
        "user.set-password" => json!({ "name": "nobody-here", "password": "made-up password" }),
        "user.set-role" => json!({ "name": "nobody-here", "role": "guest" }),
        _ => json!({}),
    }
}

/// Calls the operation `name` on the node as `caller`, with the input of [`example`]; what it answers, without its
/// value. An operation that the server answers itself is answered as allowed.
fn call(node: &mut Node, caller: &Caller, name: &str) -> Result<(), Error> {
    fn done<T>(answer: Result<T, Error>) -> Result<(), Error> {
        answer.map(drop)
    }
    fn given<T: DeserializeOwned>(name: &str) -> T {
        input(example(name))
    }
    match name {
        "session.sign-in" | "session.sign-out" | "session.status" => Ok(()),
        // The server keeps the confirmations: it checks the caller by the table, and who answers one once the call is
        // read.
        "confirmation.list" | "confirmation.approve" | "confirmation.deny" => {
            let (_, _, permission) = (jukelet_api::document::permissions().into_iter())
                .find(|(operation, _, _)| *operation == name)
                .unwrap();
            permissions::permit(caller, name, permission, Some(false))
        }
        "account.notices" => done(node.account_notices(caller)),
        "account.sign-in.begin" => done(node.begin_sign_in(caller, &given(name))),
        "account.sign-in.finish" => done(node.finish_sign_in(caller, &given(name))),
        "account.sign-in.complete" => done(node.complete_sign_in(caller, &given(name))),
        "account.sign-out" => done(node.sign_out(caller, &given(name))),
        "audit.log" => done(node.audit_log(caller, &given(name))),
        "behaviour.explain" => done(node.explain(caller, &given(name))),
        "config.change" => done(node.change_configuration(caller, &given(name))),
        "config.overrides" => done(node.overrides(caller)),
        "config.get" => done(node.config_get(caller, &given(name))),
        "config.history" => done(node.config_history(caller, &given(name))),
        "config.undo" => done(node.config_undo(caller, &given(name))),
        "config.revert" => done(node.config_revert(caller, &given(name))),
        "config.restore" => done(node.config_restore(caller, &given(name))),
        "config.history-delete" => done(node.config_history_delete(caller, &given(name))),
        "config.schema" => done(node.config_schema(caller, &given(name))),
        "counters.reset" => done(node.reset_counter(caller, &given(name))),
        "favourite.set" => done(node.set_favourite(caller, &given(name))),
        "node.clear-state-replaced" => done(node.clear_state_replaced(caller)),
        "node.compatibility" => done(node.compatibility(caller)),
        "node.overview" => done(node.overview(caller)),
        "node.devices" => done(node.devices(caller)),
        "playback.now-playing" => done(node.now_playing(caller, &given(name))),
        "playback.stop" => done(node.stop(caller, &given(name))),
        "plugin.restart" => done(node.restart_plugin(caller, &given(name))),
        "playback.set-volume" => done(node.set_output_volume(caller, &given(name))),
        "playback.play" => done(node.play_item(caller, &given(name))),
        "playback.pause" => done(node.pause_playback(caller, &given(name))),
        "playback.resume" => done(node.resume_playback(caller, &given(name))),
        "playback.next" => done(node.next_entry(caller, &given(name))),
        "playback.previous" => done(node.previous_entry(caller, &given(name))),
        "scene.run" => done(node.run_scene(caller, &given(name))),
        "profile.favourites" => done(node.favourites(caller, &given(name))),
        "history.list" => done(node.history_list(caller, &given(name))),
        "history.status" => done(node.history_status(caller, &given(name))),
        "statistics.listening" => done(node.statistics_listening(caller, &given(name))),
        "statistics.top" => done(node.statistics_top(caller, &given(name))),
        "statistics.blocked" => done(node.statistics_blocked(caller, &given(name))),
        "statistics.limits" => done(node.statistics_limits(caller, &given(name))),
        "statistics.unused" => done(node.statistics_unused(caller, &given(name))),
        "history.delete" => done(node.history_delete(caller, &given(name))),
        "progress.finish" => done(node.finish_progress(caller, &given(name))),
        "rules.explain" => done(node.explain_rules(caller, &given(name))),
        "rules.log" => done(node.rules_log(caller, &given(name))),
        "screen.users" => done(node.screen_users(caller, &given(name))),
        "screen.list" => done(node.screen_list(caller, &given(name))),
        "screen.get" => done(node.screen_get(caller, &given(name))),
        "screen.create" => done(node.screen_create(caller, &given(name))),
        "screen.update" => done(node.screen_update(caller, &given(name))),
        "screen.remove" => done(node.screen_remove(caller, &given(name))),
        "tile.add" => done(node.tile_add(caller, &given(name))),
        "tile.update" => done(node.tile_update(caller, &given(name))),
        "tile.move" => done(node.tile_move(caller, &given(name))),
        "tile.remove" => done(node.tile_remove(caller, &given(name))),
        "tile.bind" => done(node.tile_bind(caller, &given(name))),
        "tile.unbind" => done(node.tile_unbind(caller, &given(name))),
        "tile.hide-for" => done(node.tile_hide_for(caller, &given(name))),
        "tile.show-for" => done(node.tile_show_for(caller, &given(name))),
        "behaviour.set" => done(node.behaviour_set(caller, &given(name))),
        "behaviour.clear" => done(node.behaviour_clear(caller, &given(name))),
        "profile.create" => done(node.profile_create(caller, &given(name))),
        "profile.update" => done(node.profile_update(caller, &given(name))),
        "profile.remove" => done(node.profile_remove(caller, &given(name))),
        "profile.attach-screen" => done(node.profile_attach_screen(caller, &given(name))),
        "profile.detach-screen" => done(node.profile_detach_screen(caller, &given(name))),
        "profile.set-home" => done(node.profile_set_home(caller, &given(name))),
        "item.update" => done(node.item_update(caller, &given(name))),
        "collection.create" => done(node.collection_create(caller, &given(name))),
        "collection.add" => done(node.collection_add(caller, &given(name))),
        "collection.remove-item" => done(node.collection_remove_item(caller, &given(name))),
        "collection.move-item" => done(node.collection_move_item(caller, &given(name))),
        "collection.remove" => done(node.collection_remove(caller, &given(name))),
        "rule.add" => done(node.rule_add(caller, &given(name))),
        "rule.update" => done(node.rule_update(caller, &given(name))),
        "rule.remove" => done(node.rule_remove(caller, &given(name))),
        "series.entries" => done(node.series_entries(caller, &given(name))),
        "series.refresh" => done(node.refresh_series(caller, &given(name))),
        "series.restart" => done(node.restart_series(caller, &given(name))),
        "series.step-back" => done(node.step_back_series(caller, &given(name))),
        "setup.finish" => done(node.finish_setup(caller, &given(name))),
        "setup.show-code" => done(node.show_setup_code(caller)),
        "setup.status" => done(node.setup_status(caller)),
        "source.search" => done(node.search(caller, &given(name))),
        "tree.list" => done(node.list_tree(caller, &given(name))),
        "station.blocked" => done(node.station_blocked(caller, &given(name))),
        "station.mode" => done(node.station_mode(caller, &given(name))),
        "station.profile" => done(node.station_profile(caller, &given(name))),
        "station.start-mode" => done(node.start_mode(caller, &given(name))),
        "station.stop-mode" => done(node.stop_mode(caller, &given(name))),
        "station.switch-profile" => done(node.switch_profile(caller, &given(name))),
        "surface.press" => done(node.press(caller, &given(name))),
        "surface.screen" => done(node.screen(caller, &given(name))),
        "token.make" => done(node.make_token(caller, &given(name))),
        "token.list" => done(node.list_tokens(caller)),
        "token.revoke" => done(node.revoke_token(caller, &given(name))),
        "user.create" => done(node.create_user(caller, &given(name))),
        "user.list" => done(node.list_users(caller)),
        "user.remove" => done(node.remove_user(caller, &given(name))),
        "user.set-password" => done(node.set_user_password(caller, &given(name))),
        "user.set-role" => done(node.set_user_role(caller, &given(name))),
        other => panic!("the operation '{other}' is not called by this test: add it here"),
    }
}

/// A node of the small household with its first administrator, so that its setup is done.
fn set_up() -> Household {
    let mut home = household(HOUSEHOLD);
    let users = Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    home.node.use_users(users);
    home.node.take_log();
    home
}

#[test]
fn every_operation_of_the_node_checks_its_caller_first() {
    // Whoever carries a call to the node, the server or a program that calls it directly, the node refuses what
    // the table refuses before it does anything.
    let mut home = set_up();
    for (name, _, _) in jukelet_api::document::permissions() {
        for who in [Who::Nobody, Who::Guest, Who::Member, Who::Integration] {
            let answer = call(&mut home.node, &caller(who), name);
            let table = expected(name, who);
            if table != 'y' {
                assert_eq!(
                    refusal(&answer),
                    table,
                    "{name} called by {who:?}: {answer:?}"
                );
            } else {
                assert_ne!(
                    refusal(&answer),
                    'a',
                    "{name} called by {who:?}: {answer:?}"
                );
            }
        }
    }
}

/// The operations the HTTP server performs itself, with what it keeps of users, their tokens and sessions, which the
/// node's `operate` does not take.
fn of_the_server(name: &str) -> bool {
    ["session.", "setup.", "user.", "token.", "confirmation."]
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

#[test]
fn every_operation_the_node_performs_by_its_name_checks_its_caller_as_its_method_does() {
    // `operate` takes an operation by its name, as an integration asks it: each name leads to the node's method of the
    // operation, which checks the caller, and to nothing else.
    let mut home = set_up();
    for (name, kind, _) in jukelet_api::document::permissions() {
        let given = example(name).to_string();
        for who in [Who::Nobody, Who::Guest, Who::Member, Who::Integration] {
            let answer = home.node.operate(&caller(who), kind, name, &given);
            if of_the_server(name) {
                assert_eq!(
                    answer.unwrap_err().reason.as_deref(),
                    Some("no-such-operation"),
                    "{name}"
                );
                continue;
            }
            let direct = call(&mut home.node, &caller(who), name);
            assert_eq!(
                refusal(&answer),
                refusal(&direct),
                "{name} called by {who:?}: {answer:?} by its name, {direct:?} by its method"
            );
            if expected(name, who) != 'y' {
                assert_eq!(
                    refusal(&answer),
                    expected(name, who),
                    "{name} called by {who:?}"
                );
            }
        }
    }
    // What an operation answers by its name is its output itself, also of those that take no input.
    let local = Caller::local();
    let node = &mut home.node;
    let by_name = |node: &mut Node, name| {
        (node.operate(&local, jukelet_api::Kind::Query, name, "{}")).unwrap()
    };
    fn output<T: serde::Serialize>(value: Result<T, Error>) -> Value {
        serde_json::to_value(value.unwrap()).unwrap()
    }
    assert_eq!(
        by_name(node, "node.overview"),
        output(node.overview(&local))
    );
    assert_eq!(
        by_name(node, "node.compatibility"),
        output(node.compatibility(&local))
    );
    assert_eq!(
        by_name(node, "account.notices"),
        output(node.account_notices(&local))
    );
}

#[test]
fn an_integration_is_held_to_its_grants_whatever_operations_it_is_let_ask() {
    // Were every operation let to integrations, each would still refuse what an integration is not granted: its
    // grants, and not only the list of operations it may ask, keep it from the rest.
    let mut home = set_up();
    let integration = caller(Who::Integration);
    for (name, kind, permission) in jukelet_api::document::permissions() {
        if of_the_server(name) {
            continue;
        }
        let answer = home
            .node
            .operate(&integration, kind, name, &example(name).to_string());
        let granted = matches!(
            permission,
            Permission::Anyone
                | Permission::SignedIn
                | Permission::ViewProfile
                | Permission::ControlPlayback
                | Permission::ControlProfile
        );
        // An operation it is granted may still refuse what it names, as a profile whose history it may not view.
        let named = matches!(
            permission,
            Permission::ViewProfile | Permission::ControlProfile
        );
        match granted {
            true => assert!(refusal(&answer) != 'p' || named, "{name}: {answer:?}"),
            false => assert_eq!(refusal(&answer), 'p', "{name}: {answer:?}"),
        }
    }
    // What depends on a profile is not shown to it either: it may view no profile's history, and is answered as for a
    // profile the household does not have.
    for name in [
        "profile.favourites",
        "history.list",
        "history.status",
        "statistics.listening",
        "statistics.top",
        "statistics.blocked",
        "statistics.limits",
        "statistics.unused",
        "favourite.set",
    ] {
        let (_, kind, _) = (jukelet_api::document::permissions().into_iter())
            .find(|(each, _, _)| *each == name)
            .unwrap();
        let answer = home
            .node
            .operate(&integration, kind, name, &example(name).to_string());
        assert_eq!(
            answer.unwrap_err().reason.as_deref(),
            Some("no-such-profile"),
            "{name}"
        );
    }
    // Through the plugin contract, an operation it is not let ask is refused before its grants are looked at.
    let asked = home.node.operate_for_integration(
        &"lights".parse().unwrap(),
        jukelet_api::Kind::Command,
        "config.change",
        &example("config.change").to_string(),
    );
    assert_eq!(
        asked.unwrap_err().reason.as_deref(),
        Some("not-for-integrations")
    );
}

fn refused<T: std::fmt::Debug>(answer: Result<T, Error>) -> (ErrorKind, String) {
    let error = answer.unwrap_err();
    (error.kind, error.reason.unwrap_or_default())
}

#[test]
fn what_a_profile_did_is_seen_only_by_those_who_may_view_its_history() {
    // The small household, with a series whose progress is a profile's.
    let document = format!(
        "{HOUSEHOLD}series:\n  sam:\n    name: Sam\n    recipe: {{ from: {{ source: catalogue, path: sam }} }}\n"
    );
    let mut home = household(&document);
    home.node.use_users(Users::in_memory());
    let node = &mut home.node;
    let member = caller(Who::Member);
    let stranger =
        Caller::user("dan", Role::Member, None, BTreeSet::new(), BTreeSet::new()).unwrap();
    let guest = caller(Who::Guest);
    let item = "itm_01hq3v8k2m9x7c4t6b5n0d1f2g";

    // The member permitted the household's profile sees its favourites, its progress and its counters, and marks
    // favourites for it. Favourites are read, as they are marked, by those who may act as the profile.
    assert!(
        node.favourites(&member, &input(json!({ "profile": "family" })))
            .is_ok()
    );
    assert!(node.explain_rules(&member, &input(json!({}))).is_ok());
    let entries = json!({ "series": "sam", "profile": "family" });
    assert!(node.series_entries(&member, &input(entries)).is_ok());
    let mark = json!({ "profile": "family", "item": item, "favourite": true });
    assert_ne!(
        refused(node.set_favourite(&member, &input(mark))).1,
        "no-such-profile"
    );

    // To anyone else the household's profile is as a key that is no profile, in the same words, so that nothing tells
    // it that the key is a profile (threat model 4.8).
    let said = |answer: Result<(), Error>, profile: &str| {
        let error = answer.expect_err("refused");
        let message = error.message.replace(&format!("'{profile}'"), "'…'");
        (error.kind, error.reason.unwrap_or_default(), message)
    };
    for other in [&stranger, &guest] {
        let mut answers = |profile: &str| {
            let favourites = node.favourites(other, &input(json!({ "profile": profile })));
            let explained = node.explain_rules(other, &input(json!({ "profile": profile })));
            let query = json!({ "series": "sam", "profile": profile });
            let entries = node.series_entries(other, &input(query));
            let mark = json!({ "profile": profile, "item": item, "favourite": true });
            let marked = node.set_favourite(other, &input(mark));
            [
                said(favourites.map(drop), profile),
                said(explained.map(drop), profile),
                said(entries.map(drop), profile),
                said(marked, profile),
            ]
        };
        let hidden = answers("family");
        assert_eq!(hidden, answers("no-such-one"));
        let reasons: Vec<_> = (hidden.iter())
            .map(|(kind, reason, _)| (*kind, reason.as_str()))
            .collect();
        let unknown = (ErrorKind::Validation, "no-such-profile");
        // A guest, who may not control playback, is refused favourites before the profile is looked at.
        let favourites = match other == &guest {
            true => (ErrorKind::Permission, "control-needed"),
            false => unknown,
        };
        assert_eq!(reasons, [favourites, unknown, unknown, favourites]);
        // The rules on a station explain the counters of its active profile, the household's here: a call that names
        // no profile is refused without naming it.
        let error = node.explain_rules(other, &input(json!({}))).unwrap_err();
        assert_eq!(
            (error.kind, error.reason.as_deref()),
            (ErrorKind::Permission, Some("history-needed"))
        );
        assert!(!error.message.contains("family"), "{}", error.message);
    }
    // The list of a series is what a screen shows: a guest reads it without a profile.
    let list = json!({ "series": "sam" });
    assert!(node.series_entries(&guest, &input(list)).is_ok());
}

/// Whether an operation that names a profile lets `caller` have it as the operation declares: by its permission, and
/// for the profile by the part of the permission that the profile decides, as the API's reference says.
fn declared(caller: &Caller, name: &str, permission: Permission, profile: &str) -> bool {
    let profile = profile.parse().unwrap();
    let named = match permission {
        Permission::ViewProfile => permissions::may_view(caller, &profile),
        Permission::ControlProfile => permissions::may_act_as(caller, &profile),
        other => panic!("'{name}' needs {other:?}, which no profile decides"),
    };
    permissions::permit(caller, name, permission, Some(false)).is_ok() && named
}

#[test]
fn favourites_are_read_and_marked_by_the_callers_their_permission_names() {
    use jukelet_api::Operation;
    use jukelet_api::favourite::{Favourites, SetFavourite};
    // `max` is public and permitted to no one; `leo` is private and `eve`'s own, which she may activate and not view.
    let document = HOUSEHOLD.replacen(
        "  family: { name: Rodzina, home: stories }\n",
        "  family: { name: Rodzina, home: stories }\n  max: { name: Max, home: stories }\n  \
         leo: { name: Leo, home: stories, visibility: private }\n",
        1,
    );
    let mut home = household(&document);
    home.node.use_users(Users::in_memory());
    let node = &mut home.node;
    let eve = Caller::user(
        "eve",
        Role::Member,
        None,
        profiles(&["leo"]),
        BTreeSet::new(),
    )
    .unwrap();
    let item = "itm_01hq3v8k2m9x7c4t6b5n0d1f2g";
    let mut read_own = false;
    for (who, caller) in
        (WHO.iter().map(|who| (format!("{who:?}"), caller(*who)))).chain([("eve".to_owned(), eve)])
    {
        for profile in ["family", "max", "leo"] {
            let read = node.favourites(&caller, &input(json!({ "profile": profile })));
            let may = declared(&caller, Favourites::NAME, Favourites::PERMISSION, profile);
            assert_eq!(read.is_ok(), may, "{who} reads {profile}: {read:?}");
            read_own |= who == "eve" && profile == "leo" && may;
            let mark = json!({ "profile": profile, "item": item, "favourite": false });
            let marked = node.set_favourite(&caller, &input(mark));
            let may = declared(
                &caller,
                SetFavourite::NAME,
                SetFavourite::PERMISSION,
                profile,
            );
            assert_eq!(marked.is_ok(), may, "{who} marks {profile}: {marked:?}");
        }
    }
    // The owner of a private profile, who may not view its history, reads its favourites all the same.
    assert!(read_own);
}

/// The hash of a password, as the identity data keep one: any will do for a user that never signs in here.
const SOME_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$8cdEdZ4+FVnFHXUAwevpSQ$9VayXJ2Gx/rku+aBQ/4thLsK9f04XFtT8M4z5EqHrCs";

#[test]
fn a_change_of_the_configuration_needs_the_grant_of_each_section_it_edits() {
    // `eve` keeps the private profile `eves`: only an administrator manages it.
    let folder = std::env::temp_dir().join(format!("jukelet-permissions-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let identity = json!({
        "schema": 1,
        "users": {
            "ada": { "role": "administrator", "password": SOME_HASH },
            "eve": { "role": "member", "password": SOME_HASH, "own_profiles": ["eves"] },
        },
    });
    std::fs::write(folder.join("identity.json"), identity.to_string()).unwrap();
    // `leo` is private by the configuration, and no one's own.
    let private = HOUSEHOLD.replacen(
        "  family: { name: Rodzina, home: stories }\n",
        "  family: { name: Rodzina, home: stories }\n  leo: { name: Leo, home: stories, visibility: private }\n",
        1,
    );
    let mut home = household(&private);
    home.node.use_users(Users::in_folder(&folder));
    let node = &mut home.node;
    let change = |path: &[&str]| -> jukelet_api::config::Change {
        input(json!({ "edits": [{ "set": { "path": path, "value": { "name": "Made up" } } }] }))
    };
    let member = caller(Who::Member);
    let ada = caller(Who::Administrator);
    // Not refused for its caller: this node has no documents to write a change into, which is what it answers.
    let made = |answer: Result<(), Error>| {
        assert_eq!(
            refused(answer),
            (ErrorKind::Unavailable, "no-configuration-files".into())
        );
    };
    made(node.change_configuration(&member, &change(&["screens", "stories"])));
    made(node.change_configuration(&member, &change(&["rules", "bedtime"])));
    made(node.change_configuration(&member, &change(&["profiles", "kids"])));
    for path in [
        &["profiles", "eves"][..],
        &["profiles", "leo"][..],
        &["profiles"][..],
    ] {
        assert_eq!(
            refused(node.change_configuration(&member, &change(path))),
            (ErrorKind::Permission, "profile-management-needed".into()),
            "{path:?}"
        );
        made(node.change_configuration(&ada, &change(path)));
    }
    // A member neither makes a private profile public, nor drops it, nor makes a public profile private.
    let edits = |edits: Value| -> jukelet_api::config::Change { input(json!({ "edits": edits })) };
    let visibility = |profile: &str, value: &str| {
        edits(json!([{ "set": { "path": ["profiles", profile, "visibility"], "value": value } }]))
    };
    let whole = |profile: &str, value: &str| {
        edits(
            json!([{ "set": { "path": ["profiles", profile], "value": { "visibility": value } } }]),
        )
    };
    let dropped = |profile: &str| edits(json!([{ "drop": { "path": ["profiles", profile] } }]));
    for change in [
        visibility("leo", "public"),
        whole("leo", "public"),
        dropped("leo"),
        visibility("kids", "private"),
        whole("kids", "private"),
    ] {
        assert_eq!(
            refused(node.change_configuration(&member, &change)),
            (ErrorKind::Permission, "profile-management-needed".into()),
            "{change:?}"
        );
        made(node.change_configuration(&ada, &change));
    }
    made(node.change_configuration(&member, &visibility("kids", "public")));
    made(node.change_configuration(&member, &dropped("kids")));
    for path in [&["sources", "catalogue"][..], &["household"][..], &[][..]] {
        assert_eq!(
            refused(node.change_configuration(&member, &change(path))),
            (ErrorKind::Permission, "administration-needed".into()),
            "{path:?}"
        );
    }
    // One edit the member may not make refuses the whole change.
    let mixed: jukelet_api::config::Change = input(json!({ "edits": [
        { "set": { "path": ["screens", "stories", "name"], "value": "Tales" } },
        { "drop": { "path": ["outputs", "browser"] } },
    ] }));
    assert_eq!(
        refused(node.change_configuration(&member, &mixed)),
        (ErrorKind::Permission, "administration-needed".into())
    );
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_user_changes_its_own_password_and_only_an_administrator_changes_another_s() {
    let mut home = set_up();
    let node = &mut home.node;
    let ada = caller(Who::Local);
    node.create_user(
        &ada,
        &input(json!({ "name": "bob", "role": "member", "password": "made-up password" })),
    )
    .unwrap();
    let bob = caller(Who::Member);
    // A user gives the password it has to set its own, so that its session alone does not let anyone lock it out.
    let own = |current: Option<&str>| {
        let mut set = json!({ "name": "bob", "password": "another made-up one" });
        if let Some(current) = current {
            set["current-password"] = json!(current);
        }
        input::<jukelet_api::user::SetPassword>(set)
    };
    assert_eq!(
        refused(node.set_user_password(&bob, &own(None))),
        (ErrorKind::Validation, "current-password-needed".into())
    );
    assert_eq!(
        refused(node.set_user_password(&bob, &own(Some("not the password")))),
        (ErrorKind::Authentication, "current-password-wrong".into())
    );
    node.set_user_password(&bob, &own(Some("made-up password")))
        .unwrap();
    assert_eq!(
        refused(node.set_user_password(
            &bob,
            &input(json!({ "name": "ada", "password": "another made-up one" }))
        )),
        (ErrorKind::Permission, "administration-needed".into())
    );
    // So does an administrator, for its own; not for another user's, nor does this machine.
    let ada = caller(Who::Administrator);
    let set = |name: &str| input(json!({ "name": name, "password": "a third made-up one" }));
    assert_eq!(
        refused(node.set_user_password(&ada, &set("ada"))),
        (ErrorKind::Validation, "current-password-needed".into())
    );
    node.set_user_password(&ada, &set("bob")).unwrap();
    node.set_user_password(&caller(Who::Local), &set("ada"))
        .unwrap();
    // The guest may not even list the users.
    assert_eq!(
        refused(node.list_users(&caller(Who::Guest))),
        (ErrorKind::Permission, "administration-needed".into())
    );
}

// --- Over HTTP, from a browser that signs in ----------------------------------------------------------------------

use jukelet_host::server::{AccessClock, Listen, Local, Server, Tick};
use std::net::SocketAddr;
use std::time::Duration;

/// A server of the household on this machine that has every caller sign in, as one of the local network must; the
/// node keeps `users`, and says what it says on its console through the receiver. Its clock stands still, so that a
/// try that must wait waits however slowly the test runs.
fn serve_signing_in(users: Users) -> (Server, std::sync::mpsc::Receiver<String>) {
    serve_with(users, Local::SignsIn, AccessClock::held(None))
}

/// A server of the household on this machine, which takes a program of this machine that does not sign in as `local`
/// says, and counts failed sign-ins and the age of sessions by `clock`.
fn serve_with(
    users: Users,
    local: Local,
    clock: AccessClock,
) -> (Server, std::sync::mpsc::Receiver<String>) {
    let (said, console) = std::sync::mpsc::channel();
    let listen = Listen {
        local,
        clock,
        ..Listen::at("127.0.0.1:0".parse().unwrap())
    };
    let server = Server::start_with(listen, move |_media| {
        let config = jukelet_host::config::parse(HOUSEHOLD, "home.yaml")
            .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let mut node = Node::start(&config, &Simulators::default(), None)?;
        node.use_users(users);
        Ok((
            node,
            Box::new(move |node: &mut Node| {
                for line in node.take_console() {
                    let _ = said.send(line);
                }
            }) as Tick,
        ))
    })
    .expect("the server starts");
    (server, console)
}

/// A signed-in browser: its session's cookie and anti-forgery token.
struct Browser {
    cookie: String,
    anti_forgery: String,
}

/// The value of the session's cookie that `reply` sets, with what the header says of it.
fn set_cookie(reply: &Reply) -> Option<(String, String)> {
    let line =
        (reply.head.lines()).find_map(|line| line.strip_prefix("set-cookie: jukelet-session="))?;
    let (value, attributes) = line.split_once(';').unwrap_or((line, ""));
    Some((value.to_owned(), attributes.trim().to_owned()))
}

fn sign_in(at: SocketAddr, name: &str, password: &str) -> Reply {
    let body = json!({ "name": name, "password": password }).to_string();
    request(
        at,
        "POST",
        "/api/v1/commands/session.sign-in",
        &["Content-Type: application/json"],
        &body,
    )
}

/// Signs in from the browser that has the browser's cookie `device`.
fn sign_in_on(at: SocketAddr, device: &str, name: &str, password: &str) -> Reply {
    let body = json!({ "name": name, "password": password }).to_string();
    let cookie = format!("Cookie: jukelet-device={device}");
    request(
        at,
        "POST",
        "/api/v1/commands/session.sign-in",
        &["Content-Type: application/json", &cookie],
        &body,
    )
}

/// The value of the browser's cookie that `reply` sets, with what the header says of it.
fn device_cookie(reply: &Reply) -> Option<(String, String)> {
    let line =
        (reply.head.lines()).find_map(|line| line.strip_prefix("set-cookie: jukelet-device="))?;
    let (value, attributes) = line.split_once(';').unwrap_or((line, ""));
    Some((value.to_owned(), attributes.trim().to_owned()))
}

fn signed_in(at: SocketAddr, name: &str) -> Browser {
    let reply = sign_in(at, name, "made-up password");
    assert_eq!(
        reply.status,
        200,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let (cookie, _) = set_cookie(&reply).expect("a session's cookie");
    let session = reply.json();
    assert_eq!(
        (&session["caller"], &session["user"]),
        (&json!("user"), &json!(name))
    );
    Browser {
        cookie,
        anti_forgery: session["anti-forgery"].as_str().unwrap().to_owned(),
    }
}

/// Asks for the operation `name`, as `browser` or as nobody, with no input: what the node answers before it reads one.
fn ask(at: SocketAddr, browser: Option<&Browser>, name: &str, kind: jukelet_api::Kind) -> Reply {
    let origin = format!("Origin: http://{at}");
    let (cookie, anti_forgery) = match browser {
        Some(browser) => (
            format!("Cookie: jukelet-session={}", browser.cookie),
            format!("jukelet-anti-forgery: {}", browser.anti_forgery),
        ),
        None => (String::new(), String::new()),
    };
    let mut headers: Vec<&str> = Vec::new();
    if browser.is_some() {
        headers.push(&cookie);
    }
    match kind {
        jukelet_api::Kind::Query => {
            request(at, "GET", &format!("/api/v1/queries/{name}"), &headers, "")
        }
        jukelet_api::Kind::Command => {
            headers.extend([origin.as_str(), "Content-Type: application/json"]);
            if browser.is_some() {
                headers.push(&anti_forgery);
            }
            request(
                at,
                "POST",
                &format!("/api/v1/commands/{name}"),
                &headers,
                "{}",
            )
        }
    }
}

/// A node whose administrator, member and guest are `ada`, `bob` and `cat`, all with the same password.
fn users_of_the_household() -> Users {
    let users = Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    users
        .create("bob", Role::Member, "made-up password")
        .unwrap();
    users
        .create("cat", Role::Guest, "made-up password")
        .unwrap();
    users
}

/// The operations whose input is checked for its caller too, once it is read: a profile it names, or the user.
const READ_FIRST: [&str; 13] = [
    "series.entries",
    "history.list",
    "history.status",
    "statistics.listening",
    "statistics.top",
    "statistics.blocked",
    "statistics.limits",
    "statistics.unused",
    "profile.favourites",
    "rules.explain",
    "favourite.set",
    "config.change",
    "user.set-password",
];

#[test]
fn every_operation_is_refused_over_http_as_the_table_says() {
    let (server, _) = serve_signing_in(users_of_the_household());
    let at = server.address();
    let browsers = [
        (Who::Administrator, Some(signed_in(at, "ada"))),
        (Who::Member, Some(signed_in(at, "bob"))),
        (Who::Guest, Some(signed_in(at, "cat"))),
        (Who::Nobody, None),
    ];
    for (name, kind) in jukelet_api::document::names() {
        // Signing out would end the session the other operations are asked in.
        if name == "session.sign-out" {
            continue;
        }
        for (who, browser) in &browsers {
            let reply = ask(at, browser.as_ref(), name, kind);
            let reason = (reply.body.is_empty())
                .then(String::new)
                .or_else(|| reply.json()["reason"].as_str().map(str::to_owned))
                .unwrap_or_default();
            let what = format!("{name} asked by {who:?}: {} {reason}", reply.status);
            match expected(name, *who) {
                'a' => assert_eq!(
                    (reply.status, reason.as_str()),
                    (401, "not-signed-in"),
                    "{what}"
                ),
                'p' => assert!(reply.status == 403 && reason.ends_with("-needed"), "{what}"),
                // What the operation names, as a profile, may still be refused once it is read.
                _ => assert!(
                    reply.status != 401
                        && !(reply.status == 403
                            && reason.ends_with("-needed")
                            && !READ_FIRST.contains(&name)),
                    "{what}"
                ),
            }
        }
    }
}

/// A request from this machine is a program of the machine only under `localhost` or an address of loopback, at any
/// port, as the CLI and the MCP bridge send what `--node` names: on the machine, or through a tunnel to another port.
/// One under another name, the machine's own name too, was passed on by something that serves others, as a reverse
/// proxy that keeps the name its clients asked for, and signs in.
#[test]
fn a_request_from_this_machine_under_another_name_signs_in() {
    let (server, _console) = serve_with(
        users_of_the_household(),
        Local::Trusted,
        AccessClock::held(None),
    );
    let at = server.address();
    let port = at.port();
    let users = |host: &str| {
        let host = format!("Host: {host}");
        request(at, "GET", "/api/v1/queries/user.list", &[&host], "")
    };
    for machine in [
        "127.0.0.1:7878".to_owned(),
        "localhost:7878".to_owned(),
        "[::1]:7878".to_owned(),
        "127.0.1.1:7878".to_owned(),
        "127.0.0.1:17878".to_owned(),
        format!("127.0.0.1:{port}"),
    ] {
        assert_eq!(users(&machine).status, 200, "{machine}");
    }
    for proxied in [format!("pi:{port}"), format!("jukelet.lan:{port}")] {
        let answer = users(&proxied);
        assert_eq!(
            (answer.status, answer.json()["reason"].as_str()),
            (401, Some("not-signed-in")),
            "{proxied}"
        );
    }
    // A command too, with the page's own origin, as a browser behind such a proxy sends it.
    let host = format!("Host: jukelet.lan:{port}");
    let origin = format!("Origin: http://jukelet.lan:{port}");
    let stop = request(
        at,
        "POST",
        "/api/v1/commands/playback.stop",
        &[&host, &origin, "Content-Type: application/json"],
        r#"{ "output": "browser/tab" }"#,
    );
    assert_eq!(
        (stop.status, stop.json()["reason"].as_str()),
        (401, Some("not-signed-in"))
    );
    let status = request(at, "GET", "/api/v1/queries/session.status", &[&host], "");
    assert_eq!(status.json()["caller"], json!("nobody"));
    server.stop();
}

#[test]
fn a_browser_signs_in_and_out_and_its_session_is_its_cookie() {
    let (server, _) = serve_signing_in(users_of_the_household());
    let at = server.address();

    // Nobody is signed in: a browser learns that, and that the node has its users.
    let status = get(at, "/api/v1/queries/session.status");
    assert_eq!(
        (status.status, status.json()),
        (200, json!({ "caller": "nobody", "setup-needed": false }))
    );

    // A wrong password and an unknown name are refused alike, and set no cookie.
    for (name, password) in [
        ("ada", "not the password"),
        ("nobody-here", "made-up password"),
    ] {
        let wrong = sign_in(at, name, password);
        assert_eq!(
            (wrong.status, wrong.json()["reason"].clone()),
            (401, json!("sign-in-failed")),
            "{name}"
        );
        assert!(set_cookie(&wrong).is_none(), "{}", wrong.head);
    }

    // The session's cookie is out of reach of the page's scripts and of other sites, for the whole node.
    let reply = sign_in(at, "bob", "made-up password");
    let (token, attributes) = set_cookie(&reply).unwrap();
    assert_eq!(token.len(), 64, "{token}");
    assert_eq!(
        attributes,
        "httponly; samesite=strict; path=/; max-age=2592000"
    );
    let session = reply.json();
    assert_eq!(
        (
            &session["role"],
            session["anti-forgery"].as_str().map(str::len)
        ),
        (&json!("member"), Some(64))
    );
    let bob = Browser {
        cookie: token,
        anti_forgery: session["anti-forgery"].as_str().unwrap().to_owned(),
    };
    let cookie = format!("Cookie: jukelet-session={}", bob.cookie);
    let mut status = request(at, "GET", "/api/v1/queries/session.status", &[&cookie], "").json();
    // It also names what the user may call, which signing in does not.
    let operations = status
        .as_object_mut()
        .unwrap()
        .remove("operations")
        .unwrap();
    assert!(
        operations
            .as_array()
            .unwrap()
            .contains(&json!("surface.press")),
        "{operations}"
    );
    assert_eq!(status, session);

    // A command of the session needs its anti-forgery token and the node's own origin.
    let origin = format!("Origin: http://{at}");
    let anti_forgery = format!("jukelet-anti-forgery: {}", bob.anti_forgery);
    let press = |headers: &[&str]| {
        let body = json!({ "surface": "deck", "key": 1 }).to_string();
        request(at, "POST", "/api/v1/commands/surface.press", headers, &body)
    };
    for headers in [
        &[cookie.as_str(), origin.as_str()][..],
        &[cookie.as_str(), anti_forgery.as_str()][..],
        &[
            cookie.as_str(),
            origin.as_str(),
            "jukelet-anti-forgery: 0000",
        ][..],
        &[
            cookie.as_str(),
            "Origin: http://evil.example",
            anti_forgery.as_str(),
        ][..],
    ] {
        let refused = press(headers);
        assert_eq!(refused.status, 403, "{headers:?}");
        assert!(
            ["anti-forgery", "foreign-origin"]
                .contains(&refused.json()["reason"].as_str().unwrap()),
            "{headers:?}: {}",
            refused.json()
        );
    }
    let pressed = press(&[cookie.as_str(), origin.as_str(), anti_forgery.as_str()]);
    assert_eq!(pressed.status, 200, "{}", pressed.json());

    // Signing out ends the session: its cookie is taken back and no longer signs anyone in.
    let out = request(
        at,
        "POST",
        "/api/v1/commands/session.sign-out",
        &[cookie.as_str(), origin.as_str(), anti_forgery.as_str()],
        "{}",
    );
    assert_eq!(
        (out.status, out.json()),
        (200, json!({ "caller": "nobody", "setup-needed": false }))
    );
    assert_eq!(
        set_cookie(&out).map(|(value, _)| value),
        Some(String::new())
    );
    let after = request(at, "GET", "/api/v1/queries/node.overview", &[&cookie], "");
    assert_eq!(
        (after.status, after.json()["reason"].clone()),
        (401, json!("not-signed-in"))
    );
    assert_eq!(
        set_cookie(&after).map(|(value, _)| value),
        Some(String::new())
    );
}

#[test]
fn a_page_that_does_not_know_the_session_of_its_browser_signs_in() {
    let (server, _) = serve_signing_in(users_of_the_household());
    let at = server.address();
    // One tab signed in; another, opened before, has the browser's cookie and not the token of its session.
    let first = signed_in(at, "bob");
    let cookie = format!("Cookie: jukelet-session={}", first.cookie);
    let origin = format!("Origin: http://{at}");
    let content = "Content-Type: application/json";
    let ada = json!({ "name": "ada", "password": "made-up password" }).to_string();
    let sign_in = "/api/v1/commands/session.sign-in";
    let again = request(at, "POST", sign_in, &[&cookie, &origin, content], &ada);
    assert_eq!(
        (again.status, again.json()["user"].clone()),
        (200, json!("ada")),
        "{}",
        again.json()
    );
    // The browser holds one session at a time: the one the other tab began ended.
    let before = request(at, "GET", "/api/v1/queries/session.status", &[&cookie], "");
    assert_eq!(before.json()["caller"], json!("nobody"));
    let (now, _) = set_cookie(&again).unwrap();
    let cookie = format!("Cookie: jukelet-session={now}");
    // Still only from the node's own page.
    let reason = |reply: Reply| (reply.status, reply.json()["reason"].clone());
    for (headers, refused) in [
        (vec![cookie.as_str(), content], json!("anti-forgery")),
        (
            vec![cookie.as_str(), "Origin: http://evil.example", content],
            json!("foreign-origin"),
        ),
    ] {
        assert_eq!(
            reason(request(at, "POST", sign_in, &headers, &ada)),
            (403, refused)
        );
    }
    // The end of the setup is let through as well: the node says that it has its users.
    let setup = json!({ "code": "0000-0000", "name": "eve", "password": "made-up password" });
    let finish = "/api/v1/commands/setup.finish";
    let finished = request(
        at,
        "POST",
        finish,
        &[&cookie, &origin, content],
        &setup.to_string(),
    );
    assert_eq!(reason(finished), (409, json!("setup-done")));
    // Any other command of the session needs its token.
    let stop = json!({ "output": "browser/tab" }).to_string();
    let stopped = request(
        at,
        "POST",
        "/api/v1/commands/playback.stop",
        &[&cookie, &origin, content],
        &stop,
    );
    assert_eq!(reason(stopped), (403, json!("anti-forgery")));
    server.stop();
}

/// Signing out says whom the node takes the browser for afterwards, as the next request finds: this machine only under
/// `localhost` or an address of loopback.
#[test]
fn signing_out_says_whom_the_node_takes_the_browser_for_next() {
    let (server, _console) = serve_with(
        users_of_the_household(),
        Local::Trusted,
        AccessClock::held(None),
    );
    let at = server.address();
    let port = at.port();
    let bob = json!({ "name": "bob", "password": "made-up password" }).to_string();
    for (host, after) in [
        (format!("jukelet.lan:{port}"), "nobody"),
        (format!("127.0.0.1:{port}"), "local"),
    ] {
        let named = format!("Host: {host}");
        let origin = format!("Origin: http://{host}");
        let content = "Content-Type: application/json";
        let signed = request(
            at,
            "POST",
            "/api/v1/commands/session.sign-in",
            &[&named, content],
            &bob,
        );
        assert_eq!(signed.status, 200, "{host}: {}", signed.json());
        let (token, _) = set_cookie(&signed).unwrap();
        let cookie = format!("Cookie: jukelet-session={token}");
        let anti_forgery = signed.json()["anti-forgery"].as_str().unwrap().to_owned();
        let anti_forgery = format!("jukelet-anti-forgery: {anti_forgery}");
        let out = request(
            at,
            "POST",
            "/api/v1/commands/session.sign-out",
            &[&named, &origin, &cookie, &anti_forgery],
            "{}",
        );
        assert_eq!(
            (out.status, out.json()["caller"].clone()),
            (200, json!(after)),
            "{host}"
        );
        let next = request(at, "GET", "/api/v1/queries/session.status", &[&named], "");
        assert_eq!(next.json()["caller"], json!(after), "{host}");
    }
    server.stop();
}

#[test]
fn a_session_alone_does_not_set_its_user_s_password() {
    let (server, _) = serve_signing_in(users_of_the_household());
    let at = server.address();
    // A browser left signed in: whoever has it guesses at the password it would need to set a new one.
    let bob = signed_in(at, "bob");
    let headers = [
        format!("Cookie: jukelet-session={}", bob.cookie),
        format!("jukelet-anti-forgery: {}", bob.anti_forgery),
        format!("Origin: http://{at}"),
        "Content-Type: application/json".to_owned(),
    ];
    let headers: Vec<&str> = headers.iter().map(String::as_str).collect();
    let set = |current: &str| {
        let body =
            json!({ "name": "bob", "password": "a new made-up one", "current-password": current });
        let reply = request(
            at,
            "POST",
            "/api/v1/commands/user.set-password",
            &headers,
            &body.to_string(),
        );
        (reply.status, reply.json()["reason"].clone())
    };
    // Counted as failed sign-ins of the name are: after six, the next try waits, and so does signing in as bob
    // elsewhere.
    for _ in 0..6 {
        assert_eq!(
            set("not the password"),
            (401, json!("current-password-wrong"))
        );
    }
    assert_eq!(set("made-up password"), (429, json!("too-many-attempts")));
    let elsewhere = sign_in(at, "bob", "made-up password");
    assert_eq!(
        (elsewhere.status, elsewhere.json()["reason"].clone()),
        (429, json!("too-many-attempts"))
    );
    server.stop();
}

#[test]
fn a_name_that_fails_to_sign_in_again_and_again_waits_longer_each_time() {
    let clock = AccessClock::held(None);
    let (server, _) = serve_with(users_of_the_household(), Local::SignsIn, clock.clone());
    let at = server.address();
    for _ in 0..6 {
        assert_eq!(sign_in(at, "ada", "not the password").status, 401);
    }
    // The next try waits, and is not even checked: the right password waits too.
    let throttled = sign_in(at, "ada", "made-up password");
    assert_eq!(
        (throttled.status, throttled.json()["reason"].clone()),
        (429, json!("too-many-attempts"))
    );
    assert!(
        throttled.head.contains("\r\nretry-after: 1"),
        "{}",
        throttled.head
    );
    // The sender's failures are counted too: another name from it waits as long.
    assert_eq!(sign_in(at, "bob", "made-up password").status, 429);
    clock.advance(Duration::from_secs(1));
    assert_eq!(sign_in(at, "ada", "made-up password").status, 200);
    assert_eq!(sign_in(at, "bob", "made-up password").status, 200);
}

#[test]
fn a_browser_a_user_signed_in_on_signs_in_while_others_fail_for_its_name() {
    let (server, _) = serve_signing_in(users_of_the_household());
    let at = server.address();
    let first = sign_in(at, "ada", "made-up password");
    assert_eq!(first.status, 200);
    let (device, attributes) = device_cookie(&first).expect("the browser's cookie");
    assert_eq!(
        attributes.to_ascii_lowercase(),
        "httponly; samesite=strict; path=/api/v1/commands/session.sign-in; max-age=31536000"
    );
    // Someone else fails for ada's name until the name and the sender wait.
    for _ in 0..6 {
        assert_eq!(sign_in(at, "ada", "not the password").status, 401);
    }
    assert_eq!(sign_in(at, "ada", "made-up password").status, 429);
    // The browser is known for ada only: bob's try on it is counted for his name and the sender, which waits.
    assert_eq!(
        sign_in_on(at, &device, "bob", "made-up password").status,
        429
    );
    // Ada signs in on her browser all the same, and it keeps its cookie.
    let again = sign_in_on(at, &device, "ada", "made-up password");
    assert_eq!(
        again.status,
        200,
        "{}",
        String::from_utf8_lossy(&again.body)
    );
    assert_eq!(
        device_cookie(&again).map(|(value, _)| value),
        Some(device.clone())
    );
    // Its own failures make it wait as any other's.
    for _ in 0..6 {
        assert_eq!(
            sign_in_on(at, &device, "ada", "not the password").status,
            401
        );
    }
    let throttled = sign_in_on(at, &device, "ada", "made-up password");
    assert_eq!(
        (throttled.status, throttled.json()["reason"].clone()),
        (429, json!("too-many-attempts"))
    );
}

#[test]
fn a_session_whose_user_cannot_act_is_taken_for_none_and_its_cookie_away() {
    let folder = std::env::temp_dir().join(format!("jukelet-stuck-session-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let users = Users::in_folder(&folder);
    users.create_first("ada", "made-up password").unwrap();
    users
        .create("bob", Role::Member, "made-up password")
        .unwrap();
    // bob acts as his own profile; the identity data are changed as a person changes them by hand.
    let identity = folder.join("identity.json");
    let change = |change: &dyn Fn(&mut Value)| {
        let mut data: Value = serde_json::from_slice(&std::fs::read(&identity).unwrap()).unwrap();
        change(&mut data["users"]["bob"]);
        std::fs::write(&identity, data.to_string()).unwrap();
    };
    change(&|bob| {
        bob["acting_profile"] = json!("dad");
        bob["own_profiles"] = json!(["dad"]);
    });
    let (server, _) = serve_signing_in(users);
    let at = server.address();
    let bob = signed_in(at, "bob");
    // Then the profile is no longer his: his session is no one's, and its cookie is taken away.
    change(&|bob| bob["own_profiles"] = json!([]));
    let cookie = format!("Cookie: jukelet-session={}", bob.cookie);
    let status = request(at, "GET", "/api/v1/queries/session.status", &[&cookie], "");
    assert_eq!(
        (status.status, status.json()["caller"].clone()),
        (200, json!("nobody"))
    );
    assert_eq!(
        set_cookie(&status).map(|(value, _)| value),
        Some(String::new())
    );
    let origin = format!("Origin: http://{at}");
    let out = request(
        at,
        "POST",
        "/api/v1/commands/session.sign-out",
        &[&cookie, &origin, "Content-Type: application/json"],
        "{}",
    );
    assert_eq!(out.status, 200, "{}", String::from_utf8_lossy(&out.body));
    // Signing in again says why he cannot.
    let again = sign_in(at, "bob", "made-up password");
    assert_eq!(
        (again.status, again.json()["reason"].clone()),
        (403, json!("acting-profile-not-permitted"))
    );
    drop(server);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_name_no_user_can_have_fails_at_once_and_a_long_body_is_not_read() {
    let (server, _) = serve_signing_in(users_of_the_household());
    let at = server.address();
    // A body longer than a name and a password is not read, from nobody nor from an administrator; nobody's is refused
    // before it is read.
    let ada = signed_in(at, "ada");
    let long = sign_in(at, &"a".repeat(5000), "made-up password");
    assert_eq!(
        (long.status, long.json()["reason"].clone()),
        (400, json!("too-large"))
    );
    let origin = format!("Origin: http://{at}");
    let cookie = format!("Cookie: jukelet-session={}", ada.cookie);
    let anti_forgery = format!("jukelet-anti-forgery: {}", ada.anti_forgery);
    let body = json!({ "name": "dan", "role": "guest", "password": "x".repeat(5000) }).to_string();
    let create = |headers: &[&str]| {
        let mut headers = headers.to_vec();
        headers.extend(["Content-Type: application/json", origin.as_str()]);
        request(at, "POST", "/api/v1/commands/user.create", &headers, &body)
    };
    let by_ada = create(&[&cookie, &anti_forgery]);
    assert_eq!(
        (by_ada.status, by_ada.json()["reason"].clone()),
        (400, json!("too-large"))
    );
    assert_eq!(create(&[]).status, 401);
    // A name no user can have fails as a wrong password does, at once, and counts for the sender.
    for _ in 0..6 {
        let failed = sign_in(at, "Not a name!", "not the password");
        assert_eq!(
            (failed.status, failed.json()["reason"].clone()),
            (401, json!("sign-in-failed"))
        );
    }
    assert_eq!(sign_in(at, "bob", "made-up password").status, 429);
}

#[test]
fn tries_made_at_once_wait_as_tries_made_one_after_another() {
    // The server's clock stands still, so that the wait after the sixth failure lasts however long the tries take.
    let (server, _) = serve_signing_in(users_of_the_household());
    let at = server.address();
    let ready = std::sync::Arc::new(std::sync::Barrier::new(12));
    let tries: Vec<_> = (0..12)
        .map(|_| {
            let ready = ready.clone();
            std::thread::spawn(move || {
                ready.wait();
                // Each waits for the tries before it, which a slow machine checks slowly: its answer is waited for,
                // with a limit only so that a test that went wrong ends.
                let body = json!({ "name": "ada", "password": "not the password" }).to_string();
                let path = "/api/v1/commands/session.sign-in";
                let json = ["Content-Type: application/json"];
                let wait = Duration::from_secs(600);
                request_within(at, "POST", path, &json, &body, wait).status
            })
        })
        .collect();
    let mut answers: Vec<u16> = tries.into_iter().map(|done| done.join().unwrap()).collect();
    answers.sort_unstable();
    // One try of a name is checked at a time and the others wait for it, so that six are checked, one after another,
    // and the six after them are refused unchecked, as six tries made after them would be. Two checked at once would
    // both pass the count of five free failures, and seven would be checked.
    assert_eq!(answers, [[401; 6], [429; 6]].concat());
}

#[test]
fn the_first_administrator_is_set_up_from_a_browser_and_signed_in() {
    let users = Users::in_memory();
    let (server, console) = serve_signing_in(users.clone());
    let at = server.address();
    let status = get(at, "/api/v1/queries/session.status");
    assert_eq!(
        (status.status, status.json()),
        (200, json!({ "caller": "nobody", "setup-needed": true }))
    );
    let line = console.recv_timeout(Duration::from_secs(5)).unwrap();
    let code = (line.rsplit(' ').next())
        .and_then(|code| code.strip_suffix('.'))
        .unwrap()
        .to_owned();
    // While the node has no user, its setup is all that nobody may do.
    assert_eq!(get(at, "/api/v1/queries/setup.status").status, 200);
    assert_eq!(get(at, "/api/v1/queries/node.overview").status, 401);

    let finish = json!({ "code": code, "name": "ada", "password": "made-up password" }).to_string();
    let finished = request(
        at,
        "POST",
        "/api/v1/commands/setup.finish",
        &["Content-Type: application/json"],
        &finish,
    );
    assert_eq!(
        (finished.status, finished.json()["role"].clone()),
        (200, json!("administrator"))
    );
    let (token, _) = set_cookie(&finished).expect("the administrator is signed in");
    let cookie = format!("Cookie: jukelet-session={token}");
    let session = request(at, "GET", "/api/v1/queries/session.status", &[&cookie], "").json();
    assert_eq!(
        (&session["user"], &session["role"], &session["setup-needed"]),
        (&json!("ada"), &json!("administrator"), &json!(false))
    );
    let overview = request(at, "GET", "/api/v1/queries/node.overview", &[&cookie], "");
    assert_eq!(overview.status, 200);
    // Once it has its administrator, its setup is closed to nobody.
    assert_eq!(get(at, "/api/v1/queries/setup.status").status, 401);
    assert_eq!(users.list().unwrap().len(), 1);
}
