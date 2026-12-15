//! What an assistant is offered: a tool for each operation of the API it may call, and each query once more as a
//! resource. Both are made from the API's own list of operations ([`jukelet_api::document::operations`]) and their
//! schemas. An operation is offered only when it is named in [`OFFERED_QUERIES`] or [`OFFERED_COMMANDS`], and one
//! named in neither nor in [`REFUSED`] makes a test fail, so that an operation added to the API reaches no assistant
//! before someone decides whether it may (F-MCP-1, ADR 0007).
//!
//! These lists are the most an assistant is offered: what the household's state says, of the commands those that do
//! what a key on the device does and can be undone, and those that a person confirms first outside the conversation
//! (F-MCP-7), which the node then keeps until a signed-in person approves them in the WebUI. With a token (ADR 0023),
//! the node decides within them: a tool is offered only where the node says the token may call its operation, and the
//! node refuses the token everything else. Without one, the program asks as the machine's local caller, which may do
//! everything and for whom nothing waits for a person, so the lists alone decide and the commands a person confirms
//! first are not offered; then the lists guide an assistant that keeps to the protocol, and stop nothing that can
//! itself reach the node from this machine.
//!
//! Each command offered says what it does to the household ([`EFFECTS`]): whether it cannot be undone, which its
//! description says and its annotation `destructiveHint` marks, and whether calling it again with the same fields
//! changes nothing more (`idempotentHint`).

use jukelet_api::{ByToken, Kind};
use schemars::generate::SchemaSettings;
use serde_json::{Map, Value, json};

/// The queries an assistant may call, each with why it may.
pub const OFFERED_QUERIES: &[(&str, &str)] = &[
    (
        "account.notices",
        "which accounts of sources need a person, without anything kept of their sign-ins",
    ),
    (
        "confirmation.list",
        "what became of the calls of the assistant's own token that wait for a person, with the fields it sent",
    ),
    (
        "behaviour.explain",
        "the value of a behaviour and where it comes from",
    ),
    (
        "config.get",
        "the household's configuration as the node reads it, without what grants access, and without the profiles \
         no station offers, which read `private`",
    ),
    (
        "config.schema",
        "the shape of the configuration the node reads, with its options: its program's, naming nothing of the \
         household",
    ),
    (
        "history.list",
        "what a profile listened to, for a profile a station offers: never a private profile's",
    ),
    (
        "history.status",
        "what the node keeps of a profile's history, for a profile a station offers: never a private profile's",
    ),
    ("node.compatibility", "which outputs play which items"),
    (
        "node.overview",
        "the surfaces, outputs and stations, by their names",
    ),
    ("playback.now-playing", "what an output plays"),
    (
        "profile.favourites",
        "a profile's favourites, which its heart key marks",
    ),
    ("rules.explain", "what the household's rules allow now"),
    ("rules.log", "what the household's rules did"),
    (
        "screen.get",
        "a screen's tiles and their keys, which the commands that change tiles name them by",
    ),
    ("screen.list", "the screens of the library, by their names"),
    ("screen.users", "which profiles use a screen"),
    (
        "series.entries",
        "a series' list and how far a profile got in it",
    ),
    (
        "source.search",
        "a search of a source, as a person can make one on the device",
    ),
    (
        "station.blocked",
        "the presses a station refused and the locks set, without any PIN",
    ),
    ("station.mode", "which mode is active on a station"),
    ("station.profile", "which profile is active on a station"),
    (
        "statistics.blocked",
        "how often rules refused a profile's presses, for a profile a station offers: never a private profile's",
    ),
    (
        "statistics.limits",
        "how far a profile's counters of limits got each day, for a profile a station offers: never a private \
         profile's",
    ),
    (
        "statistics.listening",
        "how long a profile listened each day, for a profile a station offers: never a private profile's",
    ),
    (
        "statistics.top",
        "what a profile played most, for a profile a station offers: never a private profile's",
    ),
    (
        "statistics.unused",
        "the tiles a profile did not press in a period, asked about one profile a station offers: never a private \
         profile's",
    ),
    ("surface.screen", "what a surface shows"),
    (
        "tree.list",
        "a node of a tree, as a person can open one on the device",
    ),
];

/// The queries whose answers are the program's own texts, the same in every household, with nothing from a
/// configuration or a music service in them: their texts reach an assistant whole, where those of other answers are
/// cut. Each is one of [`OFFERED_QUERIES`].
pub const PROGRAMS_OWN: &[&str] = &["config.schema"];

/// Whether an operation's answer is the program's own text, as [`PROGRAMS_OWN`] lists.
pub fn programs_own(operation: &str) -> bool {
    PROGRAMS_OWN.contains(&operation)
}

/// Why a command that changes the configuration one thing at a time may be called: what an assistant changes this
/// way is one step of the configuration's history, which `config.undo` takes back, checked as a person's change.
const ONE_STEP: &str = "it changes one thing of the household's screens or behaviours, checked as a whole as a \
                        person's change is, with `dry_run` to see it first, as one step that `config_undo` takes back";

/// Why a command that changes a profile may be called: one step that `config_undo` takes back, and with a token a
/// person confirms it first, as every change of a profile.
const PROFILE_STEP: &str = "it changes one thing of a profile, checked as a whole as a person's change is, with \
                            `dry_run` to see it first, as one step that `config_undo` takes back; with a token a \
                            person confirms it in the WebUI first";

/// Why a command that changes the household's collections or items may be called.
const LIBRARY_STEP: &str = "it changes one thing of the household's collections or items, checked as a whole as a \
                            person's change is, with `dry_run` to see it first, as one step that `config_undo` takes \
                            back";

/// Why a command that changes a rule may be called: only from a built-in template, and a person confirms it first.
const RULE_STEP: &str = "it changes one rule made from a built-in template, which changes what a profile may hear, so \
                         with a token a person confirms it in the WebUI first; it is checked as a whole, with \
                         `dry_run` to see it first, as one step that `config_undo` takes back; rules written by hand \
                         and templates stay a person's";

/// The commands an assistant may call, each with why it may.
pub const OFFERED_COMMANDS: &[(&str, &str)] = &[
    (
        "config.undo",
        "it takes back the caller's own last step of the configuration, of its session where it names one, and is \
         refused where a later step changed the same lines",
    ),
    ("screen.create", ONE_STEP),
    ("screen.update", ONE_STEP),
    ("screen.remove", ONE_STEP),
    ("tile.add", ONE_STEP),
    ("tile.update", ONE_STEP),
    ("tile.move", ONE_STEP),
    ("tile.remove", ONE_STEP),
    ("tile.bind", ONE_STEP),
    ("tile.unbind", ONE_STEP),
    ("tile.hide-for", ONE_STEP),
    ("tile.show-for", ONE_STEP),
    ("behaviour.set", ONE_STEP),
    ("behaviour.clear", ONE_STEP),
    ("profile.create", PROFILE_STEP),
    ("profile.update", PROFILE_STEP),
    ("profile.remove", PROFILE_STEP),
    ("profile.attach-screen", PROFILE_STEP),
    ("profile.detach-screen", PROFILE_STEP),
    ("profile.set-home", PROFILE_STEP),
    ("item.update", LIBRARY_STEP),
    ("collection.create", LIBRARY_STEP),
    ("collection.add", LIBRARY_STEP),
    ("collection.remove-item", LIBRARY_STEP),
    ("collection.move-item", LIBRARY_STEP),
    ("collection.remove", LIBRARY_STEP),
    ("rule.add", RULE_STEP),
    ("rule.update", RULE_STEP),
    ("rule.remove", RULE_STEP),
    (
        "surface.press",
        "rules and limits refuse a press as they refuse a key on the device, and no key of a screen that asks for a \
         PIN is pressed for an assistant",
    ),
    (
        "playback.stop",
        "it silences an output, as the play and pause key does, and a press starts it again",
    ),
    (
        "favourite.set",
        "the heart key on the device marks a favourite and takes the mark away, and a mark is undone by another",
    ),
    (
        "playback.set-volume",
        "a volume key on the device sets it, within the same ceiling, and another volume undoes it",
    ),
    (
        "scene.run",
        "a key on the device runs the household's scenes, each step checked as that key's are; a scene that starts or \
         stops a mode, or switches to a profile with a PIN, is refused",
    ),
    (
        "playback.play",
        "a key on the device plays the item it stands for, for the station's active profile, and rules and limits \
         refuse it as they refuse that key; only an item a key of the station stands for plays, and a stop or another \
         play undoes it",
    ),
    (
        "playback.pause",
        "the play and pause key on the device pauses what plays, and a pause always works and is undone by going on",
    ),
    (
        "playback.resume",
        "the play and pause key on the device goes on with what is paused, refused as that key is by rules and limits, \
         and a pause undoes it",
    ),
    (
        "playback.next",
        "the next key on the device goes on through the list what plays came from, checked as that key is, and the \
         previous key goes back",
    ),
    (
        "playback.previous",
        "the previous key on the device goes back through the list what plays came from, checked as that key is, and \
         the next key goes on again",
    ),
    (
        "station.start-mode",
        "a mode changes which rules bind a station, so a person confirms it in the WebUI before it starts",
    ),
    (
        "station.stop-mode",
        "ending a mode can lift its rules, so a person confirms it in the WebUI before it ends",
    ),
    (
        "counters.reset",
        "resetting a count lifts a limit and cannot be undone, so a person confirms it in the WebUI first",
    ),
];

/// What a command does to the household, as an assistant's client is told it (MCP's tool annotations).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Effect {
    /// What it changes cannot be undone: `destructiveHint`, and said in its description.
    pub destructive: bool,
    /// Called again with the same fields, it changes nothing more: `idempotentHint`.
    pub idempotent: bool,
}

/// What each command of [`OFFERED_COMMANDS`] does to the household.
pub const EFFECTS: &[(&str, Effect)] = &[
    (
        "surface.press",
        Effect {
            destructive: false,
            idempotent: false,
        },
    ),
    (
        "playback.stop",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "favourite.set",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "playback.set-volume",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "scene.run",
        Effect {
            destructive: false,
            idempotent: false,
        },
    ),
    (
        "playback.play",
        Effect {
            destructive: false,
            idempotent: false,
        },
    ),
    (
        "playback.pause",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "playback.resume",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "playback.next",
        Effect {
            destructive: false,
            idempotent: false,
        },
    ),
    (
        "playback.previous",
        Effect {
            destructive: false,
            idempotent: false,
        },
    ),
    (
        "station.start-mode",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "station.stop-mode",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "counters.reset",
        Effect {
            destructive: true,
            idempotent: true,
        },
    ),
    // The commands of the configuration change one thing each, as one step of its history that `config_undo` takes
    // back: none cannot be undone, a removal included.
    (
        "config.undo",
        Effect {
            destructive: false,
            idempotent: false,
        },
    ),
    (
        "screen.create",
        Effect {
            destructive: false,
            idempotent: false,
        },
    ),
    (
        "screen.update",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "screen.remove",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "tile.add",
        Effect {
            destructive: false,
            idempotent: false,
        },
    ),
    (
        "tile.update",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "tile.move",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "tile.remove",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "tile.bind",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "tile.unbind",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "tile.hide-for",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "tile.show-for",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "behaviour.set",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "behaviour.clear",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "profile.create",
        Effect {
            destructive: false,
            idempotent: false,
        },
    ),
    (
        "profile.update",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "profile.remove",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "profile.attach-screen",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "profile.detach-screen",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "profile.set-home",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "item.update",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "collection.create",
        Effect {
            destructive: false,
            idempotent: false,
        },
    ),
    (
        "collection.add",
        Effect {
            destructive: false,
            idempotent: false,
        },
    ),
    (
        "collection.remove-item",
        Effect {
            destructive: false,
            idempotent: false,
        },
    ),
    (
        "collection.move-item",
        Effect {
            destructive: false,
            idempotent: false,
        },
    ),
    (
        "collection.remove",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "rule.add",
        Effect {
            destructive: false,
            idempotent: false,
        },
    ),
    (
        "rule.update",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
    (
        "rule.remove",
        Effect {
            destructive: false,
            idempotent: true,
        },
    ),
];

/// What a command does to the household, if [`EFFECTS`] says.
pub fn effect(operation: &str) -> Option<Effect> {
    (EFFECTS.iter())
        .find(|(name, _)| *name == operation)
        .map(|(_, effect)| *effect)
}

/// The operations an assistant is not offered, each with the reason it is told when it asks for one.
pub const REFUSED: &[(&str, &str)] = &[
    (
        "account.sign-in.begin",
        "a person signs an account in, with `jukelet accounts sign-in`",
    ),
    (
        "account.sign-in.finish",
        "a person signs an account in, with `jukelet accounts sign-in`",
    ),
    (
        "account.sign-in.complete",
        "a person signs an account in, on the WebUI's page of accounts",
    ),
    (
        "account.sign-out",
        "a person signs an account out, with `jukelet accounts sign-out`",
    ),
    (
        "audit.log",
        "the audit trail says who changed what on the node, for an administrator to read",
    ),
    (
        "config.overrides",
        "its answer holds values of the configuration as they are written, which can hold an address with a \
         password",
    ),
    (
        "config.change",
        "an assistant changes the configuration with the commands that each change one thing, as `tile_add` and \
         `behaviour_set`, not by writing its documents",
    ),
    (
        "config.history",
        "its steps hold values of the configuration as they are written, which can hold an address with a password",
    ),
    (
        "config.revert",
        "taking a change of the configuration back changes it, which waits for proposals with a preview and a \
         confirmation outside the conversation",
    ),
    (
        "config.restore",
        "bringing the configuration back to an earlier step changes it, which waits for proposals with a preview and \
         a confirmation outside the conversation",
    ),
    (
        "config.history-delete",
        "a deletion of the history of the configuration cannot be undone, and a person confirms it outside the \
         conversation",
    ),
    (
        "history.delete",
        "a deletion of history cannot be undone, and a person confirms it outside the conversation",
    ),
    (
        "node.devices",
        "it makes the node search the network and the machine for devices, and what it answers serves a change of the \
         configuration, which waits for proposals with a preview and a confirmation outside the conversation",
    ),
    (
        "node.clear-state-replaced",
        "it deletes a file of the node's state, for whoever looks after the node to do from the WebUI",
    ),
    (
        "plugin.restart",
        "whoever looks after the node brings a plugin that failed back from the WebUI; no key on the device does it",
    ),
    (
        "progress.finish",
        "a profile's progress is edited by a person; no key on the device does it",
    ),
    (
        "series.refresh",
        "no key on the device does it; a series is listed again every hour",
    ),
    (
        "series.restart",
        "starting a series again cannot be undone, and no key on the device does it",
    ),
    (
        "series.step-back",
        "a profile's progress is edited by a person; no key on the device does it",
    ),
    (
        "station.switch-profile",
        "the command does not ask for the PIN a profile may have; pressing the profile's key with `surface_press` \
         switches to a profile without a PIN, and opens the PIN screen on the device for one with a PIN, where a \
         person enters it",
    ),
    (
        "confirmation.approve",
        "a person approves what waits for a confirmation, signed in to the WebUI, never an assistant",
    ),
    (
        "confirmation.deny",
        "a person denies what waits for a confirmation, signed in to the WebUI, never an assistant",
    ),
    (
        "session.sign-in",
        "a person signs in to the node in its WebUI; an assistant on the node's machine needs no session",
    ),
    (
        "session.sign-out",
        "a person signs out of the node in its WebUI; an assistant on the node's machine has no session",
    ),
    (
        "session.status",
        "it says whom the node takes a browser for, which only the WebUI needs",
    ),
    (
        "setup.status",
        "a person sets the node up, at the device, with the code it shows",
    ),
    (
        "setup.show-code",
        "a person sets the node up, at the device, with the code it shows",
    ),
    (
        "setup.finish",
        "it makes the node's first administrator, which waits for a confirmation outside the conversation",
    ),
    (
        "token.make",
        "making a token waits for a confirmation outside the conversation",
    ),
    (
        "token.list",
        "the tokens of the household's users are identity data, for their users to read",
    ),
    (
        "token.revoke",
        "a person revokes a token, signed in, so that an assistant does not take away its own",
    ),
    (
        "user.list",
        "the household's users are identity data, for an administrator to read",
    ),
    (
        "user.create",
        "managing users waits for a confirmation outside the conversation",
    ),
    (
        "user.remove",
        "managing users waits for a confirmation outside the conversation",
    ),
    (
        "user.set-role",
        "managing users and their roles waits for a confirmation outside the conversation",
    ),
    (
        "user.set-password",
        "managing users waits for a confirmation outside the conversation",
    ),
];

/// An operation of the API as an assistant sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    /// The operation's name in the API, `playback.now-playing`.
    pub operation: &'static str,
    pub kind: Kind,
    /// The name the assistant calls it by: [`tool_name`] of the operation's.
    pub name: String,
    /// What the API's documentation says of the operation.
    pub description: String,
    /// The JSON Schema of its input, whole: it refers to nothing outside itself.
    pub input: Value,
    /// What a call made with a token may do with it: a person confirms first what says so.
    pub by_token: ByToken,
}

impl Tool {
    /// The tool as `tools/list` describes it.
    pub fn listed(&self) -> Value {
        json!({
            "name": self.name,
            "description": self.description,
            "inputSchema": self.input,
            "annotations": self.annotations(),
        })
    }

    /// What its client is told it does (MCP's tool annotations): a query reads; a command changes something on the
    /// node, may destroy what it changes unless [`EFFECTS`] says it does not, and is idempotent where [`EFFECTS`] says.
    pub fn annotations(&self) -> Value {
        match (self.kind, effect(self.operation)) {
            (Kind::Query, _) => json!({ "readOnlyHint": true }),
            (Kind::Command, effect) => json!({
                "readOnlyHint": false,
                "destructiveHint": effect.is_none_or(|effect| effect.destructive),
                "idempotentHint": effect.is_some_and(|effect| effect.idempotent),
                "openWorldHint": false,
            }),
        }
    }

    /// The names of the fields of its input, and whether any is required.
    fn fields(&self) -> (Vec<&str>, bool) {
        let names = (self.input.get("properties").and_then(Value::as_object))
            .map(|properties| properties.keys().map(String::as_str).collect())
            .unwrap_or_default();
        let required = (self.input.get("required").and_then(Value::as_array))
            .is_some_and(|required| !required.is_empty());
        (names, required)
    }
}

/// The name an assistant calls an operation by: the operation's, with its dots as underscores (`playback_now-playing`).
/// The names of tools that language models take are letters, digits, `_` and `-` only, while an operation's name has
/// dots and never an underscore, so the one is always found from the other.
pub fn tool_name(operation: &str) -> String {
    operation.replace('.', "_")
}

/// Whether an assistant is offered an operation: only one that its list names.
pub fn offered(operation: &str, kind: Kind) -> bool {
    match kind {
        Kind::Query => OFFERED_QUERIES.iter().any(|(name, _)| *name == operation),
        Kind::Command => OFFERED_COMMANDS.iter().any(|(name, _)| *name == operation),
    }
}

/// Why an operation is not offered, if it is refused.
pub fn refusal(operation: &str) -> Option<&'static str> {
    (REFUSED.iter())
        .find(|(name, _)| *name == operation)
        .map(|(_, reason)| *reason)
}

/// Every operation of the API as a tool, offered or not, in the order of their names.
pub fn every_operation() -> Vec<Tool> {
    // Every schema whole, so that a client resolves no reference: an assistant passes the schema on to its model,
    // and not every client resolves `$ref`. Only a type that contains itself would still be referred to, and its
    // definitions then go with each schema that names them.
    let mut settings = SchemaSettings::draft2020_12();
    settings.inline_subschemas = true;
    let mut generator = settings.into_generator();
    let operations = jukelet_api::document::operations(&mut generator);
    let definitions = generator.take_definitions(true);
    operations
        .into_iter()
        .map(|operation| {
            let mut input = operation.input;
            let description = match input.as_object_mut() {
                Some(schema) => schema.remove("description"),
                None => None,
            };
            if refers(&input) && !definitions.is_empty() {
                input["$defs"] = Value::Object(definitions.clone());
            }
            let mut description = (description.as_ref().and_then(Value::as_str))
                .unwrap_or(operation.name)
                .to_owned();
            if operation.kind == Kind::Command {
                description.push_str(&marks(operation.name, operation.by_token));
            }
            Tool {
                operation: operation.name,
                kind: operation.kind,
                name: tool_name(operation.name),
                description,
                input,
                by_token: operation.by_token,
            }
        })
        .collect()
}

/// What a command's description says after the API's documentation: that it cannot be undone, where [`EFFECTS`] says
/// so, and that a person confirms it first, where the operation says so (ADR 0023: tool descriptions mark destructive
/// operations).
fn marks(operation: &str, by_token: ByToken) -> String {
    let mut marks = String::new();
    if effect(operation).is_some_and(|effect| effect.destructive) {
        marks.push_str("\n\nDestructive: what it changes cannot be undone.");
    }
    if by_token == ByToken::Confirmed {
        marks.push_str(
            "\n\nA person confirms it first: called with a token, it is not made at once. The answer says that it \
             waits for a signed-in person to confirm it in the WebUI, with an identifier; `confirmation_list` with \
             that identifier says later whether it was made.",
        );
    }
    marks
}

/// Whether a schema refers to a definition anywhere inside it.
fn refers(schema: &Value) -> bool {
    match schema {
        Value::Object(fields) => fields
            .iter()
            .any(|(key, value)| key == "$ref" || refers(value)),
        Value::Array(values) => values.iter().any(refers),
        _ => false,
    }
}

/// The tools an assistant is offered, in the order of their names.
pub fn tools() -> Vec<Tool> {
    (every_operation().into_iter())
        .filter(|tool| offered(tool.operation, tool.kind))
        .collect()
}

/// Where the resources of the queries are: `jukelet://queries/<operation>`, with the query's fields after `?`.
pub const RESOURCES: &str = "jukelet://queries/";

/// The queries an assistant is offered that need no field.
fn bare_resources(tools: &[Tool]) -> Vec<Value> {
    (tools.iter())
        .filter(|tool| tool.kind == Kind::Query && !tool.fields().1)
        .map(|tool| {
            json!({
                "uri": format!("{RESOURCES}{}", tool.operation),
                "name": tool.operation,
                "description": tool.description,
                "mimeType": "application/json",
            })
        })
        .collect()
}

/// Resources of a query with its fields given, each with what it is: a part of an answer an assistant reads often on
/// its own. Each is listed where its query is offered, and only without a token: the node shows a token of the
/// configuration only what a token may change without a person's confirmation, the screens, and refuses it a section
/// of the profiles.
pub const NAMED_RESOURCES: &[(&str, &str, &str)] = &[(
    "config.get",
    "section=profiles",
    "The household's profiles as the configuration says them: their names, screens and settings. Only the profiles \
     a station offers are given; every other profile, a private one among them, is left out, and where the \
     configuration names one it reads `private`.",
)];

/// The queries an assistant is offered that need no field, as `resources/list` describes them, and, where `named`,
/// the resources of [`NAMED_RESOURCES`] whose queries are offered.
pub fn resources(tools: &[Tool], named: bool) -> Vec<Value> {
    let mut listed = bare_resources(tools);
    for (operation, fields, description) in NAMED_RESOURCES.iter().filter(|_| named) {
        if tools
            .iter()
            .any(|tool| tool.kind == Kind::Query && tool.operation == *operation)
        {
            listed.push(json!({
                "uri": format!("{RESOURCES}{operation}?{fields}"),
                "name": format!("{operation}?{fields}"),
                "description": description,
                "mimeType": "application/json",
            }));
        }
    }
    listed
}

/// The queries an assistant is offered that take fields, as `resources/templates/list` describes them: the fields
/// go after `?` as RFC 6570's form-style expansion writes them.
pub fn resource_templates(tools: &[Tool]) -> Vec<Value> {
    (tools.iter())
        .filter(|tool| tool.kind == Kind::Query)
        .filter_map(|tool| {
            let (fields, _) = tool.fields();
            (!fields.is_empty()).then(|| {
                json!({
                    "uriTemplate": format!("{RESOURCES}{}{{?{}}}", tool.operation, fields.join(",")),
                    "name": tool.operation,
                    "description": tool.description,
                    "mimeType": "application/json",
                })
            })
        })
        .collect()
}

/// The arguments of a query as the query's part of its address, from `?`; nothing for none. A field is a text, a
/// number or a yes or no, as a query's fields are; anything else is said back.
pub fn query_string(arguments: &Map<String, Value>) -> Result<String, String> {
    let mut pairs = Vec::new();
    for (field, value) in arguments {
        let value = match value {
            Value::Null => continue,
            Value::String(text) => text.clone(),
            Value::Number(number) => number.to_string(),
            Value::Bool(yes) => yes.to_string(),
            Value::Array(_) | Value::Object(_) => {
                return Err(format!(
                    "the field '{field}' is not a text, a number or true or false, which are all a query takes"
                ));
            }
        };
        pairs.push((field.as_str(), value));
    }
    if pairs.is_empty() {
        return Ok(String::new());
    }
    serde_urlencoded::to_string(&pairs)
        .map(|encoded| format!("?{encoded}"))
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// F-MCP-1, ADR 0007: an operation of the API is offered to an assistant, or there is a stated reason why it is
    /// not. An operation added to the API is offered to no assistant until someone decides whether it may be.
    #[test]
    fn every_operation_is_offered_or_refused_for_a_reason() {
        let every = every_operation();
        // The tools are made from the one list of the API's operations, which the node serves and checks callers by.
        let names: Vec<(&str, Kind)> = every
            .iter()
            .map(|tool| (tool.operation, tool.kind))
            .collect();
        assert_eq!(names, jukelet_api::document::names());
        let listed = |list: &[(&str, &str)], operation: &str| {
            list.iter().any(|(name, _)| *name == operation)
        };
        for tool in &every {
            let lists = [
                listed(OFFERED_QUERIES, tool.operation),
                listed(OFFERED_COMMANDS, tool.operation),
                listed(REFUSED, tool.operation),
            ];
            let on = lists.iter().filter(|on| **on).count();
            assert!(
                on != 0,
                "`{}` is an operation of the API that MCP neither offers nor refuses (F-MCP-1). In \
                 crates/jukelet-host/src/mcp/catalogue.rs, add it to {} with why an assistant may call it{}, or to \
                 REFUSED with the reason an assistant is told; then write docs/reference/mcp-tools.md again with \
                 JUKELET_UPDATE_MCP_TOOLS=1 cargo test -p jukelet-host --lib page_of_the_tools",
                tool.operation,
                match tool.kind {
                    Kind::Query => "OFFERED_QUERIES",
                    Kind::Command => "OFFERED_COMMANDS",
                },
                match tool.kind {
                    Kind::Query => "",
                    Kind::Command => " and to EFFECTS with what it does to the household",
                },
            );
            assert_eq!(
                on, 1,
                "{} is to be on exactly one of OFFERED_QUERIES, OFFERED_COMMANDS and REFUSED, with a reason",
                tool.operation
            );
            // What a token never makes is a person's (ADR 0023): no assistant is offered it, with a token or without.
            assert!(
                !(offered(tool.operation, tool.kind) && tool.by_token == ByToken::Never),
                "{} is never made with a token, and is to be in REFUSED",
                tool.operation
            );
            assert_eq!(
                offered(tool.operation, tool.kind),
                !lists[2],
                "{} is offered as a {:?}",
                tool.operation,
                tool.kind
            );
        }
        // Every operation the lists name is one of the API's, of the kind its list says, and each is named once.
        let named: Vec<&str> = (OFFERED_QUERIES
            .iter()
            .chain(OFFERED_COMMANDS)
            .chain(REFUSED))
        .map(|(name, _)| *name)
        .collect();
        for name in &named {
            assert!(
                every.iter().any(|tool| tool.operation == *name),
                "{name} is not an operation of the API"
            );
            assert_eq!(
                named.iter().filter(|other| *other == name).count(),
                1,
                "{name}"
            );
        }
        for (list, kind) in [
            (OFFERED_QUERIES, Kind::Query),
            (OFFERED_COMMANDS, Kind::Command),
        ] {
            for (name, _) in list {
                let tool = every.iter().find(|tool| tool.operation == *name).unwrap();
                assert_eq!(tool.kind, kind, "{name}");
            }
        }
        for (name, reason) in OFFERED_QUERIES
            .iter()
            .chain(OFFERED_COMMANDS)
            .chain(REFUSED)
        {
            assert!(!reason.is_empty(), "{name} has no reason");
        }
    }

    /// The schema of the configuration is a resource whole and a template by section, and its texts are the
    /// program's own.
    #[test]
    fn the_schema_of_the_configuration_is_read_whole_or_by_section() {
        let tools = tools();
        let uris: Vec<Value> = (resources(&tools, true).into_iter())
            .map(|resource| resource["uri"].clone())
            .collect();
        assert!(
            uris.contains(&json!("jukelet://queries/config.schema")),
            "{uris:?}"
        );
        let templates: Vec<Value> = (resource_templates(&tools).into_iter())
            .map(|template| template["uriTemplate"].clone())
            .collect();
        assert!(
            templates.contains(&json!("jukelet://queries/config.schema{?section}")),
            "{templates:?}"
        );
        for operation in PROGRAMS_OWN {
            assert!(offered(operation, Kind::Query), "{operation}");
        }
        assert!(programs_own("config.schema") && !programs_own("node.overview"));
    }

    /// What an assistant is told of an operation names no decision or plan of the project, nor a row of one, which the
    /// assistant cannot read and which will not last; requirements, scenarios and ADRs may be named.
    #[test]
    fn no_tool_names_a_decision_or_a_plan() {
        for tool in every_operation() {
            for text in [tool.description.clone(), tool.input.to_string()] {
                assert!(
                    !text.contains("plan of")
                        && !text.contains("plan-0")
                        && !names_a_decision(&text)
                        && !names_a_row(&text),
                    "{}: {text}",
                    tool.operation
                );
            }
        }
        assert!(names_a_decision("take the mark away (D0)."));
        assert!(!names_a_decision(
            "ADR 0023, F-RULE-6, S-09, ID3, a D or 3D"
        ));
        for row in [
            "the entries of a series (row B6).",
            "Rows H8 and H9 say so",
            "row E1a",
        ] {
            assert!(names_a_row(row), "{row}");
        }
        for text in [
            "a row of keys, B6 on it",
            "the arrow B6",
            "rows of 5 keys",
            "row b6",
            "row BB6",
        ] {
            assert!(!names_a_row(text), "{text}");
        }
    }

    /// Whether a text names a row of a plan: `row` or `rows`, as a word, then a capital letter, digits and at most a
    /// small letter, as a word of its own.
    fn names_a_row(text: &str) -> bool {
        let words: Vec<&str> = text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .collect();
        words.windows(2).any(|pair| {
            let mut name = pair[1].chars();
            let row = pair[0].eq_ignore_ascii_case("row") || pair[0].eq_ignore_ascii_case("rows");
            let letter = name.next().is_some_and(|c| c.is_ascii_uppercase());
            let rest: String = name.collect();
            let digits = rest.trim_end_matches(|c: char| c.is_ascii_lowercase());
            row && letter
                && !digits.is_empty()
                && digits.chars().all(|c| c.is_ascii_digit())
                && rest.len() - digits.len() <= 1
        })
    }

    /// Whether a text has a `D` and digits as a word of its own, as a decision is named.
    fn names_a_decision(text: &str) -> bool {
        let chars: Vec<char> = text.chars().collect();
        (0..chars.len()).any(|at| {
            let starts = chars[at] == 'D' && (at == 0 || !chars[at - 1].is_alphanumeric());
            let digits = chars[at + 1..]
                .iter()
                .take_while(|c| c.is_ascii_digit())
                .count();
            let ends = chars
                .get(at + 1 + digits)
                .is_none_or(|c| !c.is_alphanumeric());
            starts && digits > 0 && ends
        })
    }

    /// The operations ADR 0023 names as privileged for users, tokens and sign-ins, or that change the configuration,
    /// are not offered, nor a switch of profile that skips the PIN a key asks for, nor the answer to a confirmation;
    /// what a person confirms first of the rest is offered, and waits for that person.
    #[test]
    fn what_needs_a_confirmation_or_skips_a_check_is_not_offered() {
        let tools = tools();
        for name in [
            "config.change",
            "confirmation.approve",
            "confirmation.deny",
            "account.sign-in.begin",
            "account.sign-in.finish",
            "account.sign-in.complete",
            "account.sign-out",
            "station.switch-profile",
            "series.restart",
            "setup.finish",
            "user.list",
            "user.create",
            "audit.log",
            "user.set-role",
            "token.make",
            "token.list",
            "token.revoke",
        ] {
            assert!(
                !tools.iter().any(|tool| tool.operation == name),
                "{name} is offered"
            );
        }
        let commands: Vec<&str> = (tools.iter())
            .filter(|tool| tool.kind == Kind::Command)
            .map(|tool| tool.operation)
            .collect();
        assert_eq!(
            commands,
            [
                "behaviour.clear",
                "behaviour.set",
                "collection.add",
                "collection.create",
                "collection.move-item",
                "collection.remove",
                "collection.remove-item",
                "config.undo",
                "counters.reset",
                "favourite.set",
                "item.update",
                "playback.next",
                "playback.pause",
                "playback.play",
                "playback.previous",
                "playback.resume",
                "playback.set-volume",
                "playback.stop",
                "profile.attach-screen",
                "profile.create",
                "profile.detach-screen",
                "profile.remove",
                "profile.set-home",
                "profile.update",
                "rule.add",
                "rule.remove",
                "rule.update",
                "scene.run",
                "screen.create",
                "screen.remove",
                "screen.update",
                "station.start-mode",
                "station.stop-mode",
                "surface.press",
                "tile.add",
                "tile.bind",
                "tile.hide-for",
                "tile.move",
                "tile.remove",
                "tile.show-for",
                "tile.unbind",
                "tile.update",
            ]
        );
        for tool in &tools {
            // A removal, a rule and a mode wait for a person by their names; the rest by what they change.
            let waits = [
                "counters.reset",
                "screen.remove",
                "tile.remove",
                "profile.remove",
                "collection.remove",
            ];
            if !waits.contains(&tool.operation)
                && !tool.operation.starts_with("station.")
                && !tool.operation.starts_with("rule.")
            {
                assert_eq!(tool.by_token, ByToken::Allowed, "{}", tool.operation);
            }
        }
        let queries = tools.iter().filter(|tool| tool.kind == Kind::Query).count();
        assert_eq!(queries, OFFERED_QUERIES.len());
    }

    /// A tool's name is one a language model takes, and leads back to one operation.
    #[test]
    fn a_tool_is_named_as_models_take_names() {
        let every = every_operation();
        for tool in &every {
            assert!(
                (1..=64).contains(&tool.name.len())
                    && (tool.name.chars())
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
                "{}",
                tool.name
            );
            assert!(!tool.operation.contains('_'), "{}", tool.operation);
            assert_eq!(
                every.iter().filter(|other| other.name == tool.name).count(),
                1
            );
        }
        assert_eq!(tool_name("playback.now-playing"), "playback_now-playing");
    }

    /// MCP: an input schema is an object at its root, refers to nothing outside itself, and describes the operation
    /// as the API's documentation does.
    #[test]
    fn a_tool_takes_an_object_described_whole() {
        for tool in every_operation() {
            assert_eq!(tool.input["type"], "object", "{}", tool.operation);
            if refers(&tool.input) {
                assert!(tool.input.get("$defs").is_some(), "{}", tool.operation);
            }
            assert!(
                tool.description
                    .starts_with(&format!("`{}`", tool.operation)),
                "{}: {}",
                tool.operation,
                tool.description
            );
        }
        let press = (tools().into_iter())
            .find(|tool| tool.operation == "surface.press")
            .unwrap();
        assert_eq!(press.input["required"], json!(["surface", "key"]));
        // The gesture's kinds are in the schema itself.
        assert!(
            press.input.to_string().contains("long-press"),
            "{}",
            press.input
        );
        assert_eq!(press.listed()["annotations"]["readOnlyHint"], false);
    }

    /// ADR 0023, MCP's tool annotations (2026-07-28): every command offered says what it does to the household; one
    /// that cannot be undone is marked destructive in its annotations and its description, and one a person confirms
    /// first says so in its description. A query is read-only, and says nothing more.
    #[test]
    fn a_command_says_whether_it_destroys_and_whether_a_person_confirms_it() {
        for (name, _) in OFFERED_COMMANDS {
            assert!(
                effect(name).is_some(),
                "{name} is to say its effect in EFFECTS"
            );
        }
        for (name, _) in EFFECTS {
            assert!(
                offered(name, Kind::Command),
                "{name} is not an offered command"
            );
        }
        for tool in tools() {
            let annotations = tool.listed()["annotations"].clone();
            match tool.kind {
                Kind::Query => assert_eq!(annotations, json!({ "readOnlyHint": true })),
                Kind::Command => {
                    let destructive = effect(tool.operation).unwrap().destructive;
                    assert_eq!(annotations["readOnlyHint"], false);
                    assert_eq!(
                        annotations["destructiveHint"], destructive,
                        "{}",
                        tool.operation
                    );
                    assert_eq!(
                        tool.description.contains("Destructive:"),
                        destructive,
                        "{}",
                        tool.operation
                    );
                    assert_eq!(
                        tool.description.contains("A person confirms it first"),
                        tool.by_token == ByToken::Confirmed,
                        "{}",
                        tool.operation
                    );
                }
            }
        }
        let tools = tools();
        let find = |name: &str| tools.iter().find(|tool| tool.operation == name).unwrap();
        let reset = find("counters.reset").listed()["annotations"].clone();
        assert_eq!(
            reset,
            json!({
                "readOnlyHint": false, "destructiveHint": true, "idempotentHint": true, "openWorldHint": false
            })
        );
        let press = find("surface.press").listed()["annotations"].clone();
        assert_eq!(press["destructiveHint"], false);
        assert_eq!(press["idempotentHint"], false);
        assert!(
            find("station.start-mode")
                .description
                .contains("A person confirms it first")
        );
    }

    #[test]
    fn queries_are_resources_by_their_fields() {
        let tools = tools();
        let resources = resources(&tools, true);
        let uris: Vec<&str> = (resources.iter())
            .filter_map(|resource| resource["uri"].as_str())
            .collect();
        assert!(
            uris.contains(&"jukelet://queries/node.overview"),
            "{uris:?}"
        );
        assert!(!uris.contains(&"jukelet://queries/playback.now-playing"));
        let templates = resource_templates(&tools);
        let templates: Vec<&str> = (templates.iter())
            .filter_map(|template| template["uriTemplate"].as_str())
            .collect();
        assert!(
            templates.contains(&"jukelet://queries/playback.now-playing{?output}"),
            "{templates:?}"
        );
        assert!(
            !templates
                .iter()
                .any(|template| template.contains("surface.press"))
        );
    }

    #[test]
    fn a_query_takes_texts_numbers_and_yes_or_no() {
        let arguments = |value: Value| value.as_object().unwrap().clone();
        assert_eq!(
            query_string(&arguments(json!({
                "source": "radio", "query": "jazz & blues", "limit": 5, "station": null
            }))),
            Ok("?limit=5&query=jazz+%26+blues&source=radio".into())
        );
        assert_eq!(
            query_string(&arguments(json!({ "output": "speaker/kitchen" }))),
            Ok("?output=speaker%2Fkitchen".into())
        );
        assert_eq!(query_string(&Map::new()), Ok(String::new()));
        assert!(query_string(&arguments(json!({ "source": ["radio"] }))).is_err());
    }

    /// The reference page of the tools, `docs/reference/mcp-tools.md`, is what this module offers. After a change to
    /// the API or to what is offered, write it again and commit it with the change:
    ///
    /// ```sh
    /// JUKELET_UPDATE_MCP_TOOLS=1 cargo test -p jukelet-host --lib page_of_the_tools
    /// ```
    #[test]
    fn the_page_of_the_tools_is_what_is_offered() {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/reference/mcp-tools.md");
        let generated = page();
        if std::env::var_os("JUKELET_UPDATE_MCP_TOOLS").is_some() {
            std::fs::write(&path, &generated).unwrap();
            return;
        }
        let stored = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            stored == generated,
            "{} is not what the code generates. If the change is intended, regenerate it with\n  \
             JUKELET_UPDATE_MCP_TOOLS=1 cargo test -p jukelet-host --lib page_of_the_tools\nand commit it.",
            path.display()
        );
    }

    #[test]
    fn a_summary_leaves_out_the_identifiers_in_parentheses() {
        let tool = |operation: &'static str, description: &str| Tool {
            operation,
            kind: Kind::Query,
            name: tool_name(operation),
            description: description.into(),
            input: json!({ "type": "object" }),
            by_token: ByToken::Allowed,
        };
        assert_eq!(
            summary(&tool(
                "station.blocked",
                "`station.blocked`: the interactions a station blocked (S-09, F-RULE-5, D0 of a made-up plan): \
                 wrong PINs. More follows."
            )),
            "The interactions a station blocked: wrong PINs."
        );
        assert_eq!(
            summary(&tool(
                "station.mode",
                "`station.mode`: the mode, if one is (a mode of\nthe configuration)."
            )),
            "The mode, if one is (a mode of the configuration)."
        );
    }

    /// The reference page of what an assistant is offered, in Markdown.
    fn page() -> String {
        let every = every_operation();
        let tools = tools();
        let mut page = String::from(
            "<!-- Generated from the code: JUKELET_UPDATE_MCP_TOOLS=1 cargo test -p jukelet-host --lib \
             page_of_the_tools -->\n\n\
             # MCP tools\n\n\
             What an AI assistant is offered, by the node at `/mcp` on the local network and by `jukelet mcp` on an \
             assistant's\n\
             machine; [An AI assistant](../run/assistant.md) says how to connect one. Each tool is an operation of \
             the node's API,\n\
             named as the operation with its dots as underscores, and takes the operation's fields. A tool that \
             reads asks a\n\
             query of the node; one that changes something sends a command.\n\n\
             With a token, a tool is offered only where the token may call it: its column Scope names the scopes \
             that let a token\n\
             call it, as far as the token's user may (`any` for every scope), for a user without private \
             profiles of its\n\
             own, whom `control` also lets act as those. Where a tool names a profile, the node answers it only \
             for one the\n\
             token may view or act as. The node's `/mcp` always needs a token; `jukelet mcp` without one is offered \
             every tool below\n\
             but those a person confirms first and `confirmation_list`, as nothing of its own waits.\n\n\
             A tool that a person confirms first is not made when an assistant calls it: the answer says that it \
             waits, with an\n\
             identifier, and a signed-in person approves or denies it in the WebUI within 15 minutes \
             ([Confirm what an\n\
             assistant asks](../use/confirm.md)). `confirmation_list` with the identifier says what became of it. A \
             tool marked\n\
             destructive changes what cannot be undone, and its annotation `destructiveHint` says so.\n\n\
             ## Tools\n\n\
             | Tool | Kind | What it does | Fields | Scope | Marks |\n\
             |---|---|---|---|---|---|\n",
        );
        for tool in &tools {
            let kind = match tool.kind {
                Kind::Query => "reads",
                Kind::Command => "changes",
            };
            page.push_str(&row(&[
                &format!("`{}`", tool.name),
                kind,
                &summary(tool),
                &fields(tool),
                &scopes(tool),
                &marked(tool),
            ]));
        }
        page.push_str(
            "\n## Resources\n\n\
             A query that needs no field is also a resource:\n\n",
        );
        for resource in resources(&tools, false) {
            page.push_str(&format!("- `{}`\n", resource["uri"].as_str().unwrap()));
        }
        page.push_str(
            "\nWithout a token, a part of a query's answer is a resource too; with one, the node shows the \
             configuration's\n\
             screens only, which a token may change without a person's confirmation:\n\n",
        );
        for (operation, fields, _) in NAMED_RESOURCES {
            page.push_str(&format!("- `{RESOURCES}{operation}?{fields}`\n"));
        }
        page.push_str(
            "\nA query that takes fields is also a resource template, its fields after `?`:\n\n",
        );
        for template in resource_templates(&tools) {
            page.push_str(&format!(
                "- `{}`\n",
                template["uriTemplate"].as_str().unwrap()
            ));
        }
        page.push_str(
            "\n## Changes told\n\n\
             What an output plays can be watched: `jukelet mcp` takes `resources/subscribe` and \
             `subscriptions/listen`, the\n\
             node's `/mcp` takes `subscriptions/listen` and answers it with an event stream. The resource watched \
             is\n\
             `jukelet://queries/playback.now-playing?output=<output>`; when what a read of it shows changes, the \
             assistant is\n\
             told `notifications/resources/updated` with that address alone, and reads it again. No other resource \
             is watched,\n\
             and no change of a list is told.\n",
        );
        page.push_str(
            "\n## Not offered\n\n\
             An assistant that asks for one of these is told why, and the node is not asked.\n\n\
             | Tool | Why |\n\
             |---|---|\n",
        );
        for tool in every
            .iter()
            .filter(|tool| !offered(tool.operation, tool.kind))
        {
            let reason = refusal(tool.operation).unwrap_or("it is not offered");
            page.push_str(&row(&[&format!("`{}`", tool.name), &sentence(reason)]));
        }
        page
    }

    /// The scopes of a token that let it call a tool, as the node tells a token what it may call
    /// (`permissions::callable`), for an administrator without private profiles of its own: the fewest scopes that do,
    /// each set with `+` and the sets with `or`, or `any` where each scope alone does.
    fn scopes(tool: &Tool) -> String {
        use crate::caller::{Caller, Grants, Role};
        use crate::permissions;
        use jukelet_api::token::Scope;
        use std::collections::BTreeSet;
        let words = [
            (Scope::Read, "read"),
            (Scope::Control, "control"),
            (Scope::Administration, "administration"),
        ];
        let allows = |set: &[Scope]| {
            let user = Caller::user(
                "ada",
                Role::Administrator,
                None,
                BTreeSet::new(),
                BTreeSet::new(),
            );
            let limit = Grants::of_token(set, None, &BTreeSet::new());
            let caller = user.unwrap().with_token("assistant", &limit).unwrap();
            permissions::callable(&caller, Some(false)).contains(&tool.operation)
        };
        // Every set of scopes, the smaller first, and of them those that allow it and hold none smaller that does.
        let mut sets: Vec<Vec<usize>> = (1..8_usize)
            .map(|bits| (0..3).filter(|bit| bits & (1 << bit) != 0).collect())
            .collect();
        sets.sort_by_key(Vec::len);
        let mut fewest: Vec<Vec<usize>> = Vec::new();
        for set in sets {
            let scopes: Vec<Scope> = set.iter().map(|index| words[*index].0).collect();
            if allows(&scopes)
                && !fewest
                    .iter()
                    .any(|smaller| smaller.iter().all(|index| set.contains(index)))
            {
                fewest.push(set);
            }
        }
        if fewest.len() == 3 && fewest.iter().all(|set| set.len() == 1) {
            return "any".into();
        }
        let shown: Vec<String> = (fewest.iter())
            .map(|set| {
                set.iter()
                    .map(|index| words[*index].1)
                    .collect::<Vec<_>>()
                    .join(" + ")
            })
            .collect();
        match shown.is_empty() {
            true => "none".into(),
            false => shown.join(" or "),
        }
    }

    /// What a tool's row says of it beyond what it does: whether it cannot be undone, and whether a person confirms it
    /// first.
    fn marked(tool: &Tool) -> String {
        let mut marks = Vec::new();
        if effect(tool.operation).is_some_and(|effect| effect.destructive) {
            marks.push("destructive");
        }
        if tool.by_token == ByToken::Confirmed {
            marks.push("a person confirms it first");
        }
        match marks.is_empty() {
            true => "–".into(),
            false => marks.join("; "),
        }
    }

    fn row(cells: &[&str]) -> String {
        for cell in cells {
            assert!(!cell.contains('|') && !cell.contains('\n'), "{cell}");
        }
        format!("| {} |\n", cells.join(" | "))
    }

    /// The fields of a tool's input, those it needs first.
    fn fields(tool: &Tool) -> String {
        let (names, _) = tool.fields();
        let required: Vec<&str> = (tool.input.get("required").and_then(Value::as_array))
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let quoted = |names: Vec<&str>| {
            (names.iter())
                .map(|name| format!("`{name}`"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let needed: Vec<&str> = (names.iter())
            .copied()
            .filter(|name| required.contains(name))
            .collect();
        let optional: Vec<&str> = (names.iter())
            .copied()
            .filter(|name| !required.contains(name))
            .collect();
        match (needed.is_empty(), optional.is_empty()) {
            (true, true) => "–".into(),
            (false, true) => quoted(needed),
            (true, false) => format!("optional: {}", quoted(optional)),
            (false, false) => format!("{}; optional: {}", quoted(needed), quoted(optional)),
        }
    }

    /// The first sentence of what the API says of an operation, without the operation's name in front of it and
    /// without the identifiers of requirements and decisions in parentheses, which a reader of the page does not need.
    fn summary(tool: &Tool) -> String {
        let text = tool.description.replace('\n', " ");
        let text = (text.strip_prefix(&format!("`{}`: ", tool.operation))).unwrap_or(&text);
        let mut rest = match text.find(". ") {
            Some(end) => &text[..=end],
            None => text,
        };
        let mut summary = String::new();
        while let Some(open) = rest.find(" (") {
            let Some(length) = rest[open..].find(')') else {
                break;
            };
            let inside = &rest[open + 2..open + length];
            summary.push_str(&rest[..open]);
            if !inside.split(", ").all(identifier) {
                summary.push_str(&rest[open..=open + length]);
            }
            rest = &rest[open + length + 1..];
        }
        summary.push_str(rest);
        sentence(&summary)
    }

    /// Whether a part of a parenthesis names a requirement, a scenario, an ADR or a decision: `F-RULE-5`, `S-09`,
    /// `ADR 0015`, or a `D` and its number, alone or with the words that follow it.
    fn identifier(part: &str) -> bool {
        let digits = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_digit());
        let decision = (part.strip_prefix('D'))
            .is_some_and(|rest| digits(rest.split(' ').next().unwrap_or_default()));
        let record = part.strip_prefix("ADR ").is_some_and(digits);
        let requirement = part.rsplit_once('-').is_some_and(|(prefix, number)| {
            digits(number)
                && !prefix.is_empty()
                && prefix.chars().all(|c| c.is_ascii_uppercase() || c == '-')
        });
        decision || record || requirement
    }

    /// A text with a capital at its start and a full stop at its end.
    fn sentence(text: &str) -> String {
        let text = text.trim();
        let mut chars = text.chars();
        let mut sentence: String = match chars.next() {
            Some(first) => first.to_uppercase().chain(chars).collect(),
            None => String::new(),
        };
        if !sentence.ends_with('.') {
            sentence.push('.');
        }
        sentence
    }
}
