//! What an assistant is offered: a tool for each operation of the API it may call, and each query once more as a
//! resource. Both are made from the API's own list of operations ([`jukelet_api::document::operations`]) and their
//! schemas. An operation is offered only when it is named in [`OFFERED_QUERIES`] or [`OFFERED_COMMANDS`], and one
//! named in neither nor in [`REFUSED`] makes a test fail, so that an operation added to the API reaches no assistant
//! before someone decides whether it may (F-MCP-1, ADR 0007).
//!
//! These lists are the most an assistant is offered: what the household's state says, and of the commands those that
//! do what a key on the device does and can be undone. Until a confirmation outside the conversation exists (F-MCP-7),
//! nothing else is, whatever may call it. With a token (ADR 0023), the node decides within them: a tool is offered
//! only where the node says the token may call its operation, and the node refuses the token everything else.
//! Without one, the program asks as the machine's local caller, which may do everything, so the lists alone decide;
//! then they guide an assistant that keeps to the protocol, and stop nothing that can itself reach the node from this
//! machine.

use jukelet_api::Kind;
use schemars::generate::SchemaSettings;
use serde_json::{Map, Value, json};

/// The queries an assistant may call, each with why it may.
pub const OFFERED_QUERIES: &[(&str, &str)] = &[
    (
        "account.notices",
        "which accounts of sources need a person, without anything kept of their sign-ins",
    ),
    (
        "behaviour.explain",
        "the value of a behaviour and where it comes from",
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
        "statistics.listening",
        "how long a profile listened each day, for a profile a station offers: never a private profile's",
    ),
    (
        "statistics.top",
        "what a profile played most, for a profile a station offers: never a private profile's",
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

/// The commands an assistant may call, each with why it may.
pub const OFFERED_COMMANDS: &[(&str, &str)] = &[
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
];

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
        "config.get",
        "its answer names the household's profiles, private ones among them for a caller that may see them, and an \
         assistant is not told of those; the configuration is offered to an assistant with the resources the \
         adapter on the network brings",
    ),
    (
        "config.overrides",
        "its answer holds values of the configuration as they are written, which can hold an address with a \
         password",
    ),
    (
        "config.change",
        "a change of the configuration waits for proposals with a preview and a confirmation outside the \
         conversation",
    ),
    (
        "config.history",
        "its steps hold values of the configuration as they are written, which can hold an address with a password",
    ),
    (
        "config.undo",
        "taking a change of the configuration back changes it, which waits for proposals with a preview and a \
         confirmation outside the conversation",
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
        "counters.reset",
        "resetting a count lifts a limit, which waits for a confirmation outside the conversation",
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
        "station.start-mode",
        "a mode changes which rules bind a station, and no key on the device starts one",
    ),
    (
        "station.stop-mode",
        "ending a mode can lift its rules, and no key on the device stops one",
    ),
    (
        "station.switch-profile",
        "the command does not ask for the PIN a profile may have; pressing the profile's key with `surface_press` \
         switches to a profile without a PIN, and opens the PIN screen on the device for one with a PIN, where a \
         person enters it",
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
}

impl Tool {
    /// The tool as `tools/list` describes it.
    pub fn listed(&self) -> Value {
        json!({
            "name": self.name,
            "description": self.description,
            "inputSchema": self.input,
            // A query reads; a command changes something on the node.
            "annotations": { "readOnlyHint": self.kind == Kind::Query },
        })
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
            Tool {
                operation: operation.name,
                kind: operation.kind,
                name: tool_name(operation.name),
                description: (description.as_ref().and_then(Value::as_str))
                    .unwrap_or(operation.name)
                    .to_owned(),
                input,
            }
        })
        .collect()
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

/// The queries an assistant is offered that need no field, as `resources/list` describes them.
pub fn resources(tools: &[Tool]) -> Vec<Value> {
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
        let listed = |list: &[(&str, &str)], operation: &str| {
            list.iter().any(|(name, _)| *name == operation)
        };
        for tool in &every {
            let lists = [
                listed(OFFERED_QUERIES, tool.operation),
                listed(OFFERED_COMMANDS, tool.operation),
                listed(REFUSED, tool.operation),
            ];
            assert_eq!(
                lists.iter().filter(|on| **on).count(),
                1,
                "{} is to be on exactly one of OFFERED_QUERIES, OFFERED_COMMANDS and REFUSED, with a reason",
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
        let uris: Vec<Value> = (resources(&tools).into_iter())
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

    /// The operations ADR 0023 and F-MCP-7 name as privileged, or that change the configuration, are not offered,
    /// nor a switch of profile that skips the PIN a key asks for.
    #[test]
    fn what_needs_a_confirmation_or_skips_a_check_is_not_offered() {
        let tools = tools();
        for name in [
            "config.change",
            "counters.reset",
            "account.sign-in.begin",
            "account.sign-in.finish",
            "account.sign-in.complete",
            "account.sign-out",
            "station.switch-profile",
            "station.start-mode",
            "station.stop-mode",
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
                "favourite.set",
                "playback.next",
                "playback.pause",
                "playback.play",
                "playback.previous",
                "playback.resume",
                "playback.set-volume",
                "playback.stop",
                "scene.run",
                "surface.press"
            ]
        );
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

    #[test]
    fn queries_are_resources_by_their_fields() {
        let tools = tools();
        let resources = resources(&tools);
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
             every tool below.\n\n\
             ## Tools\n\n\
             | Tool | Kind | What it does | Fields | Scope |\n\
             |---|---|---|---|---|\n",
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
            ]));
        }
        page.push_str(
            "\n## Resources\n\n\
             A query that needs no field is also a resource:\n\n",
        );
        for resource in resources(&tools) {
            page.push_str(&format!("- `{}`\n", resource["uri"].as_str().unwrap()));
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
