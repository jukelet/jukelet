//! Content packs (F-COL-2, threat model 4.6): the manifest, the sections a pack may have, its namespace, and that it
//! refers only to what it defines itself.

use jukelet_core::config::Document;
use jukelet_core::config::pack::{
    self, Gathered, Manifest, ManifestDocument, Misfit, Namespacing, PluginRequirement, Written,
    gather, provided,
};
use jukelet_domain::id::Slug;
use serde_json::{Map, Value, json};

/// A manifest read from JSON, as a host reads it from YAML.
fn manifest(written: Value) -> Result<Manifest, Vec<String>> {
    let written: ManifestDocument =
        serde_json::from_value(written).expect("the manifest has the shape");
    pack::manifest(&written).map_err(|problems| {
        (problems.into_iter())
            .map(|problem| format!("{}: {}", problem.path, problem.message))
            .collect()
    })
}

/// The documents of a pack, each named by its number.
fn gathered(documents: &[Value]) -> Gathered {
    let names: Vec<String> = (0..documents.len())
        .map(|number| format!("{number}.yaml"))
        .collect();
    let written: Vec<Written<'_>> = (documents.iter().zip(&names))
        .map(|(content, name)| Written {
            name,
            content: content.as_object().expect("a document is a map"),
        })
        .collect();
    gather(&written)
}

/// What a pack may not say, as `<document>: <path>: <message>`.
fn refused(gathered: &Gathered) -> Vec<String> {
    (gathered.problems.iter())
        .map(|problem| {
            format!(
                "{}: {}: {}",
                problem.document, problem.path, problem.message
            )
        })
        .collect()
}

/// What is wrong with what the documents define, as a host finds it: the rules of templates made, the model read and
/// validated.
fn validated(documents: &[Value]) -> Vec<String> {
    let (refused, validated) = checked(documents);
    assert_eq!(refused, Vec::<String>::new());
    validated
}

/// What a pack may not say, and what is wrong with what it defines, as a host finds them: each template made into a
/// rule as it is, the rules of templates made, the model read and validated.
fn checked(documents: &[Value]) -> (Vec<String>, Vec<String>) {
    checked_requiring(documents, &[])
}

/// What a pack that requires `plugins` may not say, and what is wrong with what it defines, as [`checked`] finds them.
fn checked_requiring(documents: &[Value], plugins: &[&str]) -> (Vec<String>, Vec<String>) {
    let gathered = gathered(documents);
    let plugins: Vec<Slug> = plugins
        .iter()
        .map(|plugin| plugin.parse().unwrap())
        .collect();
    let defined = pack::defined(gathered.document.clone(), &plugins, |document| {
        serde_path_to_error::deserialize::<_, Document>(document).map_err(|error| Misfit {
            keys: (error.path().iter())
                .filter_map(|segment| match segment {
                    serde_path_to_error::Segment::Seq { index } => Some(index.to_string()),
                    serde_path_to_error::Segment::Map { key } => Some(key.clone()),
                    serde_path_to_error::Segment::Enum { variant } => Some(variant.clone()),
                    serde_path_to_error::Segment::Unknown => None,
                })
                .collect(),
            message: error.inner().to_string(),
        })
    });
    let validated = (defined.into_iter())
        .map(|problem| format!("{}: {}", problem.path, problem.message))
        .collect();
    (refused(&gathered), validated)
}

fn the_manifest() -> Value {
    json!({
        "schema": 1,
        "id": "classic-tales",
        "name": { "en": " Classic fairy tales ", "pl": "Klasyczne bajki" },
        "version": "1.2.0",
        "licence": "CC0-1.0",
        "authors": ["A. Teller"],
        "requires": {
            "plugins": [{ "id": "podcasts", "version": ">=0.4" }, { "id": "radio" }],
            "capabilities": ["render.colour-emoji"],
        },
        "provides": { "screens": ["stories"], "trees": ["tales"] },
    })
}

/// A pack that uses every section it may have, and refers within itself only.
fn the_pack() -> Vec<Value> {
    vec![
        json!({
            "schema": 1,
            "screens": {
                "stories": {
                    "name": "Stories",
                    "placements": {
                        "grimm": { "order": 10, "label": "Grimm", "screen": "grimm" },
                        "tales": { "order": 20, "label": "All tales", "explore": "tales/grimm" },
                        "ours": { "order": 30, "label": "Ours", "collection": "ours" },
                    },
                },
                "grimm": {
                    "name": "Grimm",
                    "template": "tales",
                    "placements": {
                        "wolf": { "order": 10, "label": "The wolf", "item": "itm_0000000000000000000000000a" },
                    },
                },
            },
            "templates": { "tales": { "slots": { "back": { "anchor": "bottom-left", "action": "nav.back" } } } },
        }),
        json!({
            "schema": 1,
            "collections": {
                "ours": {
                    "name": "Ours",
                    "static": ["itm_0000000000000000000000000a", "itm_0000000000000000000000000b"],
                },
            },
            "trees": {
                "tales": {
                    "roots": [{ "key": "grimm", "name": "Grimm", "items": ["itm_0000000000000000000000000a"] }],
                },
            },
            "modes": {
                "bedtime": {
                    "name": "Bedtime",
                    "screens": ["stories"],
                    "rules": {
                        "late": {
                            "scope": "household",
                            "template": "after",
                            "with": { "from": "19:00", "until": "07:00" },
                        },
                    },
                },
            },
            "rule-templates": {
                "after": {
                    "parameters": { "from": { "type": "time" }, "until": { "type": "time" } },
                    "rule": {
                        "if": { "time-between": ["$from", "$until"] },
                        "then": [{ "restrict": { "play": "deny" } }],
                    },
                },
            },
            "scenes": { "lights-down": { "steps": [{ "do": "playback.stop" }] } },
        }),
    ]
}

#[test]
fn a_manifest_says_what_the_pack_is() {
    let manifest = manifest(the_manifest()).unwrap();
    assert_eq!(manifest.namespace.as_str(), "classic-tales");
    assert_eq!(
        manifest.name["en"], "Classic fairy tales",
        "without the spaces around it"
    );
    assert_eq!(manifest.name["pl"], "Klasyczne bajki");
    assert_eq!(manifest.version, semver_version("1.2.0"));
    assert_eq!(manifest.licence.as_deref(), Some("CC0-1.0"));
    assert_eq!(manifest.authors, ["A. Teller"]);
    let plugins: Vec<(&str, String)> = (manifest.plugins.iter())
        .map(|PluginRequirement { plugin, versions }| (plugin.as_str(), versions.to_string()))
        .collect();
    assert_eq!(
        plugins,
        [("podcasts", ">=0.4".into()), ("radio", "*".into())]
    );
    assert_eq!(manifest.capabilities, ["render.colour-emoji"]);
    assert_eq!(manifest.provides["screens"][0].as_str(), "stories");

    // Only the namespace, a name and a version are needed.
    let least = json!({ "schema": 1, "id": "radio-pl", "name": { "pl": "Polskie radio" }, "version": "0.1.0" });
    let least = self::manifest(least).unwrap();
    assert_eq!(least.licence, None);
    assert!(least.plugins.is_empty() && least.provides.is_empty());
}

fn semver_version(text: &str) -> semver::Version {
    text.parse().unwrap()
}

#[test]
fn a_manifest_is_refused_with_every_reason() {
    let written = json!({
        "schema": 2,
        "id": "classic-tales",
        "name": { "english": "Tales", "pl": "  " },
        "version": "1.2",
        "licence": " ",
        "authors": ["", "B. Teller"],
        "requires": {
            "plugins": [
                { "id": "podcasts", "version": "at least 0.4" },
                { "id": "radio" },
                { "id": "radio", "version": "^1" },
                { "id": "podcasts" },
            ],
            "capabilities": ["colour-emoji", "render.Colour", "usb.hid", "usb.hid"],
        },
        "provides": { "profiles": ["kids"], "items": [], "screens": ["stories", "stories"] },
    });
    let problems = manifest(written).unwrap_err();
    assert_eq!(
        problems,
        [
            "schema: this program reads schema 1, the manifest says 2",
            "name.english: a language is a language tag, as 'pl' or 'en-GB'; found 'english'",
            "name.pl: a name is not empty",
            "version: a version is three numbers, as '1.2.0'; found '1.2': unexpected end of input while parsing \
             minor version number",
            "licence: a licence is named, as 'CC0-1.0'; without one, leave it out",
            "authors.0: an author is named",
            "requires.plugins.0.version: the versions are written as Cargo writes them, as '>=0.4' or '^1.2'; found \
             'at least 0.4': unexpected character 'a' while parsing major version number",
            "requires.plugins.2.id: the plugin 'radio' is required once",
            "requires.plugins.3.id: the plugin 'podcasts' is required once",
            "requires.capabilities.0: a capability is lower-case words with dots between them, as \
             'render.colour-emoji'; found 'colour-emoji'",
            "requires.capabilities.1: a capability is lower-case words with dots between them, as \
             'render.colour-emoji'; found 'render.Colour'",
            "requires.capabilities.3: the capability 'usb.hid' is required once",
            "provides.items: a pack provides entities of screens, templates, series, collections, trees, modes, \
             rule-templates, scenes; found 'items'",
            "provides.profiles: a pack provides entities of screens, templates, series, collections, trees, modes, \
             rule-templates, scenes; found 'profiles'",
            "provides.screens.1: 'stories' is listed once",
        ]
    );
    // A name is needed in some language.
    let nameless = json!({ "schema": 1, "id": "x", "name": {}, "version": "1.0.0" });
    assert_eq!(
        manifest(nameless).unwrap_err(),
        [
            "name: a pack has a name in at least one language, as 'name: { en: Classic fairy tales }'"
        ]
    );
}

#[test]
fn a_manifest_knows_no_more_than_it_reads() {
    // The draft's keys that this version does not read are refused rather than passed over.
    for (key, value) in [
        ("attach-suggestion", json!({ "profile-template": "child" })),
        ("content-check", json!({ "availability": true })),
    ] {
        let mut written = the_manifest();
        written[key] = value;
        let error = serde_json::from_value::<ManifestDocument>(written).unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with(&format!("unknown field `{key}`")),
            "{error}"
        );
    }
    let mut written = the_manifest();
    written["requires"]["schema"] = json!(">=1");
    let error = serde_json::from_value::<ManifestDocument>(written).unwrap_err();
    assert!(
        error.to_string().starts_with("unknown field `schema`"),
        "{error}"
    );
    // The namespace is one lower-case word.
    let mut written = the_manifest();
    written["id"] = json!("classic/tales");
    assert!(serde_json::from_value::<ManifestDocument>(written).is_err());
}

#[test]
fn a_pack_has_only_the_sections_it_may_have() {
    let pack = gathered(&[json!({
        "schema": 1,
        "sources": { "radio": { "plugin": "radio" } },
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": { "output": "speaker/hall" } },
        "profiles": { "kids": { "name": "Kids", "home": "stories" } },
        "rules": { "night": { "scope": "household" } },
        "http-requests": { "ping": { "url": "http://example.invalid/" } },
        "household": { "language": "pl" },
        "behaviours": { "household": { "core.on-enter": "play" } },
        "plugins": { "radio": {} },
        "packs": { "other-pack": {} },
        "playlists": {},
        "screens": { "stories": { "name": "Stories" } },
    })]);
    assert_eq!(
        refused(&pack),
        [
            "0: behaviours: a pack cannot have 'behaviours', the values for the whole household and for item types; \
             it sets behaviours on its own entities",
            "0: household: a pack cannot have 'household': what holds for the whole household is the household's own",
            "0: http-requests: a pack cannot have 'http-requests': it sends nothing over the network",
            "0: outputs: a pack cannot have 'outputs': the household's sources, outputs and stations are its own",
            "0: packs: a pack cannot have 'packs': it is data, installs nothing, and names the plugins it needs \
             in its manifest",
            "0: playlists: a pack has no section 'playlists'; its sections are screens, templates, series, \
             collections, trees, modes, rule-templates, scenes",
            "0: plugins: a pack cannot have 'plugins': it is data, installs nothing, and names the plugins it needs \
             in its manifest",
            "0: profiles: a pack cannot have 'profiles': the household attaches what a pack provides to its own \
             profiles",
            "0: rules: a pack cannot have 'rules', which would hold without the household choosing them; it may have \
             'rule-templates', which a rule of the household names",
            "0: sources: a pack cannot have 'sources': the household's sources, outputs and stations are its own",
            "0: stations: a pack cannot have 'stations': the household's sources, outputs and stations are its own",
        ]
    );
    // What is refused is left out of what the pack defines; what it may have is there.
    let sections: Vec<&str> = pack.document.keys().map(String::as_str).collect();
    assert_eq!(sections, ["schema", "screens"]);
    // A section is a map of entities.
    let pack = gathered(&[json!({ "schema": 1, "screens": ["stories"] })]);
    assert_eq!(
        refused(&pack),
        ["0: screens: a section is a map, of entities by their keys"]
    );
}

#[test]
fn every_document_of_a_pack_says_its_schema() {
    let pack = gathered(&[json!({ "screens": {} }), json!({ "schema": 2 })]);
    assert_eq!(
        refused(&pack),
        [
            "0: schema: a document says its schema, as in 'schema: 1'",
            "1: schema: this program reads schema 1, the document says 2",
        ]
    );
}

#[test]
fn the_keys_of_a_pack_are_written_without_a_namespace() {
    let pack = gathered(&[json!({
        "schema": 1,
        "screens": { "other-pack/stories": { "name": "Not ours" }, "classic-tales/grimm": { "name": "Ours" } },
        "rule-templates": { "other-pack/after": {} },
        "modes": { "night": { "name": "Night", "rules": { "other-pack/loud": { "scope": "household" } } } },
    })]);
    assert_eq!(
        refused(&pack),
        [
            "0: modes.night.rules.other-pack/loud: a pack writes its keys without a namespace, as 'loud': the node puts \
             them in the pack's own",
            "0: rule-templates.other-pack/after: a pack writes its keys without a namespace, as 'after': the node puts \
             them in the pack's own",
            "0: screens.classic-tales/grimm: a pack writes its keys without a namespace, as 'grimm': the node puts \
             them in the pack's own",
            "0: screens.other-pack/stories: a pack writes its keys without a namespace, as 'stories': the node puts \
             them in the pack's own",
        ]
    );
    assert!(!pack.defines("screens", "stories"));
    // What is refused is left out, so that the model is not also given it.
    assert_eq!(pack.document["modes"]["night"]["rules"], json!({}));
}

#[test]
fn a_pack_removes_nothing() {
    let pack = gathered(&[json!({
        "schema": 1,
        "$remove": true,
        "screens": {
            "$remove": true,
            "stories": { "name": "Stories", "placements": { "sam": { "$remove": true } } },
        },
        "trees": { "tales": { "roots": [{ "key": "a", "name": "A", "$remove": true }] } },
    })]);
    let marker = "a pack removes nothing, since the layers below it are not its own: '$remove' is not written in a pack";
    assert_eq!(
        refused(&pack),
        [
            format!("0: $remove: {marker}"),
            format!("0: screens.$remove: {marker}"),
            format!("0: screens.stories.placements.sam.$remove: {marker}"),
            format!("0: trees.tales.roots.0.$remove: {marker}"),
        ]
    );
    // The markers are taken out, so that the model is not also given a key it does not know.
    assert_eq!(
        pack.document["screens"]["stories"]["placements"]["sam"],
        json!({})
    );
    assert_eq!(
        pack.document["trees"]["tales"]["roots"][0],
        json!({ "key": "a", "name": "A" })
    );
}

#[test]
fn a_pack_sets_no_values_on_items_and_brings_no_speech() {
    // A value on an item holds wherever the household shows the item; a recording is said in the place of its text,
    // whoever says it, the node's PIN prompts included.
    let pack = gathered(&[json!({
        "schema": 1,
        "items": {
            "itm_0000000000000000000000000a": {
                "core.hidden": true,
                "core.label": "Bajka",
                "core.favourite.to-account": true,
            },
        },
        "speech": {
            "voices": { "say": { "command": ["say", "{text}"] } },
            "recorded": [{ "language": "en", "text": "Enter the PIN", "file": "pin.ogg" }],
        },
    })]);
    assert_eq!(
        refused(&pack),
        [
            "0: items: a pack cannot have 'items': a value set on an item holds wherever the household shows the item, \
             as an item is nobody's; a pack sets its values on its own screens and placements, and a placement has a \
             label and an icon of its own",
            "0: speech: a pack cannot have 'speech': a recording is said in the place of its text whoever says it, the \
             node's own messages included, and a voice runs a program",
        ]
    );
    let sections: Vec<&str> = pack.document.keys().map(String::as_str).collect();
    assert_eq!(sections, ["schema"]);
}

#[test]
fn an_entity_of_a_pack_is_in_one_of_its_documents() {
    let pack = gathered(&[
        json!({ "schema": 1, "screens": { "stories": { "name": "Stories" } } }),
        json!({ "schema": 1, "screens": { "stories": { "name": "Tales" }, "grimm": { "name": "Grimm" } } }),
    ]);
    assert_eq!(
        refused(&pack),
        ["1: screens.stories: this is also in 0.yaml; in a pack an entity is in one document"]
    );
    assert_eq!(pack.document["screens"]["stories"]["name"], "Stories");
    // Where a problem is, by the entity its path leads into.
    assert_eq!(pack.document_of("screens.grimm.name"), Some(1));
    assert_eq!(pack.document_of("screens.stories"), Some(0));
    assert_eq!(pack.document_of("screens"), Some(0));
    assert_eq!(pack.document_of("screens.grimm[0].name"), Some(1));
    assert_eq!(pack.document_of("trees.tales"), None);
}

#[test]
fn a_pack_that_refers_only_to_itself_is_valid() {
    // Validated as a configuration of its own, a pack has no station, which a node needs and which is the
    // household's; that is no problem of the pack's.
    assert_eq!(validated(&the_pack()), Vec::<String>::new());
    let pack = gathered(&the_pack());
    let manifest = manifest(the_manifest()).unwrap();
    assert!(provided(&manifest, &pack).is_empty());
}

#[test]
fn a_pack_refers_to_nothing_the_household_defines() {
    let pack = json!({
        "schema": 1,
        "screens": {
            "stories": {
                "name": "Stories",
                "template": "household-template",
                "placements": {
                    "home": { "order": 10, "screen": "home" },
                    "radio": { "order": 20, "item": { "source": "radio", "uri": "radio:station/1" } },
                    "music": { "order": 30, "explore": "files/Music" },
                    "other": { "order": 40, "collection": "other-pack/ours" },
                },
            },
        },
        "modes": {
            "bedtime": {
                "name": "Bedtime",
                "screens": ["music"],
                "rules": { "quiet": { "scope": { "profile": "mia" }, "then": [{ "restrict": { "volume.max": 30 } }] } },
            },
        },
        "collections": { "mine": { "name": "Mine", "smart": { "favourites-of": "dad" } } },
    });
    assert_eq!(
        validated(&[pack]),
        [
            "screens.stories.placements.radio.item.source: the pack requires no plugin 'radio': a pack names the \
             plugin of an item's source, one that its manifest requires (`requires.plugins`), and the node plays the \
             item from the household's source of it",
            "screens.stories.placements.home.screen: there is no screen 'home'",
            "screens.stories.placements.music.explore: there is no tree 'files' in the pack: a pack explores only its \
             own trees, as a source's tree is the household's library",
            "screens.stories.placements.other.collection: there is no collection 'other-pack/ours'",
            "screens.stories.template: there is no template 'household-template'",
            "collections.mine.smart.favourites-of: there is no profile 'dad'; `profile` is the active one",
            "modes.bedtime.rules.quiet.scope.profile: there is no profile 'mia'",
            "modes.bedtime.screens.0: there is no screen 'music' in screens",
        ]
    );
}

/// A pack that plays from sources: an item of a placement, of a tree and of a scene, a series made from a feed, a
/// collection of a feed's newest episodes, an item a template plays by default and one a rule of its mode gives the
/// template, each at the plugin the pack requires.
fn playing_from_sources() -> Value {
    json!({
        "schema": 1,
        "screens": {
            "stories": {
                "name": "Stories",
                "placements": {
                    "news": { "order": 10, "item": { "source": "radio", "path": "station/1" } },
                    "grimm": { "order": 20, "series": "grimm" },
                    "newest": { "order": 30, "collection": "newest" },
                    "tales": { "order": 40, "explore": "tales" },
                },
            },
        },
        "series": {
            "grimm": {
                "name": "Grimm",
                "recipe": { "from": { "source": "podcasts", "uri": "https://feeds.example/grimm.xml" } },
            },
        },
        "collections": {
            "newest": {
                "name": "Newest",
                "smart": {
                    "latest-children-of": { "source": "podcasts", "uri": "https://feeds.example/grimm.xml" },
                    "limit": 3,
                },
            },
        },
        "trees": {
            "tales": {
                "roots": [{ "key": "radio", "name": "Radio", "items": [{ "source": "radio", "path": "station/2" }] }],
            },
        },
        "scenes": {
            "news": { "steps": [{ "do": "play", "with": { "item": { "source": "radio", "path": "station/1" } } }] },
        },
        "rule-templates": {
            "wake": {
                "parameters": {
                    "at": { "type": "time" },
                    "story": { "type": "item", "default": { "source": "radio", "path": "station/3" } },
                },
                "rule": { "when": { "time": "$at" }, "then": [{ "do": "play", "with": { "item": "$story" } }] },
            },
        },
        "modes": {
            "morning": {
                "name": "Morning",
                "rules": {
                    "wake": {
                        "scope": "household",
                        "template": "wake",
                        "with": { "at": "07:00", "story": { "source": "radio", "path": "station/4" } },
                    },
                },
            },
        },
    })
}

#[test]
fn a_pack_plays_from_the_plugins_it_requires() {
    let pack = playing_from_sources();
    assert_eq!(
        checked_requiring(std::slice::from_ref(&pack), &["podcasts", "radio"]),
        (Vec::new(), Vec::new())
    );
    // What it plays of a plugin it does not require is refused where it is, and said once.
    let (refused, validated) = checked_requiring(&[pack], &["podcasts"]);
    assert_eq!(refused, Vec::<String>::new());
    let unrequired = "the pack requires no plugin 'radio': a pack names the plugin of an item's source, one that its \
                      manifest requires (`requires.plugins`), and the node plays the item from the household's source \
                      of it";
    let mut expected: Vec<String> = [
        "modes.morning.rules.wake.with.story.source",
        "rule-templates.wake.parameters.story.default.source",
        "scenes.news.steps.0.with.item.source",
        "screens.stories.placements.news.item.source",
        "trees.tales.roots.0.items.0.source",
    ]
    .iter()
    .map(|path| format!("{path}: {unrequired}"))
    .collect();
    expected.sort();
    let mut validated = validated;
    validated.sort();
    assert_eq!(validated, expected);
}

#[test]
fn a_pack_explores_no_source_s_tree() {
    // A source's tree is the household's library: the pack's placements, its trees and the restrictions of its rules
    // name nodes of the pack's own trees only, whichever plugin it requires, and the source that stands for the
    // household's while the pack is checked is out of reach too.
    let pack = json!({
        "schema": 1,
        "screens": {
            "stories": {
                "name": "Stories",
                "placements": {
                    "all": { "order": 10, "explore": "files" },
                    "music": { "order": 20, "explore": "files/Music" },
                    "stand-in": { "order": 30, "explore": "plugin/files" },
                    "other": { "order": 40, "explore": "other-pack/tales" },
                    "own": { "order": 50, "explore": "tales/grimm" },
                },
            },
        },
        "trees": {
            "tales": {
                "roots": [{
                    "key": "grimm",
                    "name": "Grimm",
                    "items": ["itm_00000000000000000000000000"],
                    "children": [{ "key": "music", "name": "Music", "from": ["files/Music"] }],
                }],
            },
        },
        "modes": {
            "quiet": {
                "name": "Quiet",
                "rules": {
                    "deny": {
                        "scope": "household",
                        "then": [{ "restrict": { "explore": "deny", "nodes": ["files/Music", "tales/grimm"] } }],
                    },
                },
            },
        },
    });
    let (refused, validated) = checked_requiring(&[pack], &["files"]);
    assert_eq!(
        refused,
        [
            "0: trees.tales.roots.0.children.0.from: a pack's tree lists no node of a source's tree: a source's tree is \
             the household's library, and of a source a pack reaches only the items and the containers it names",
        ]
    );
    let elsewhere = |path: &str, tree: &str| {
        format!(
            "{path}: there is no tree '{tree}' in the pack: a pack explores only its own trees, as a source's tree is \
             the household's library"
        )
    };
    let mut validated = validated;
    validated.sort();
    let mut expected = vec![
        elsewhere("modes.quiet.rules.deny.then.0.restrict.nodes.0", "files"),
        elsewhere("screens.stories.placements.all.explore", "files"),
        elsewhere("screens.stories.placements.music.explore", "files"),
        elsewhere("screens.stories.placements.other.explore", "other-pack"),
        elsewhere("screens.stories.placements.stand-in.explore", "plugin"),
        // The node whose `from` is taken out lists nothing else.
        "trees.tales.roots.0.children.0: a node has children, items or nodes to list `from`".into(),
    ];
    expected.sort();
    assert_eq!(validated, expected);
}

#[test]
fn a_pack_s_template_writes_the_plugin_of_a_source_itself() {
    // A hole in `source` would be filled with one of the household's sources by the rule the household makes; the
    // whole item may be a hole, as the household's item is the household's to give.
    let pack = json!({
        "schema": 1,
        "rule-templates": {
            "wake": {
                "parameters": {
                    "at": { "type": "time" },
                    "source": { "type": "key", "default": "radio" },
                    "story": { "type": "item" },
                },
                "rule": {
                    "when": { "time": "$at" },
                    "then": [
                        { "do": "play", "with": { "item": { "source": "$source", "path": "station/1" } } },
                        { "do": "play", "with": { "item": "$story" } },
                    ],
                },
            },
        },
    });
    let (refused, _) = checked_requiring(&[pack], &["radio"]);
    assert_eq!(
        refused,
        [
            "0: rule-templates.wake.rule.then.0.with.item.source: a pack writes the plugin of an item's source itself: \
             the rule a household makes from the template would put a source of the household's in a hole",
        ]
    );
}

#[test]
fn a_pack_names_no_whole_source() {
    // A series of the root of a source, however it is written, an item without a URI, and the default of a template's
    // hole and a value a rule of its mode gives one, each empty; a hole the household fills is its own to give, and a
    // folder whose name starts with a dot is a folder.
    let pack = json!({
        "schema": 1,
        "series": {
            "all": { "name": "All", "recipe": { "from": { "source": "files", "path": "" } } },
            "root": { "name": "Root", "recipe": { "from": { "source": "files", "path": "/" } } },
            "here": { "name": "Here", "recipe": { "from": { "source": "files", "path": "." } } },
            "dot": { "name": "Dot", "recipe": { "from": { "source": "files", "path": "./" } } },
            "spaces": { "name": "Spaces", "recipe": { "from": { "source": "files", "path": "  " } } },
            "both": { "name": "Both", "recipe": { "from": { "source": "files", "path": " /./ " } } },
            "tales": { "name": "Tales", "recipe": { "from": { "source": "files", "path": "Tales" } } },
            "hidden": { "name": "Hidden", "recipe": { "from": { "source": "files", "path": "./.Tales" } } },
        },
        "screens": {
            "stories": {
                "name": "Stories",
                "placements": { "nothing": { "order": 10, "item": { "source": "podcasts", "uri": "" } } },
            },
        },
        "rule-templates": {
            "wake": {
                "parameters": {
                    "at": { "type": "time" },
                    "folder": { "type": "text" },
                    "story": { "type": "item", "default": { "source": "files", "path": "" } },
                },
                "rule": {
                    "when": { "time": "$at" },
                    "then": [
                        { "do": "play", "with": { "item": "$story" } },
                        { "do": "play", "with": { "item": { "source": "files", "path": "$folder" } } },
                    ],
                },
            },
        },
        "modes": {
            "morning": {
                "name": "Morning",
                "rules": {
                    "wake": {
                        "scope": "household",
                        "template": "wake",
                        "with": { "at": "07:00", "folder": "Tales", "story": { "source": "files", "path": "" } },
                    },
                },
            },
        },
    });
    let (refused, _) = checked_requiring(&[pack], &["files", "podcasts"]);
    let whole = "a pack names a folder or an item of a source, not the whole source: that is the household's library";
    let mut expected: Vec<String> = [
        "modes.morning.rules.wake.with.story.path",
        "rule-templates.wake.parameters.story.default.path",
        "screens.stories.placements.nothing.item.uri",
        "series.all.recipe.from.path",
        "series.both.recipe.from.path",
        "series.dot.recipe.from.path",
        "series.here.recipe.from.path",
        "series.root.recipe.from.path",
        "series.spaces.recipe.from.path",
    ]
    .iter()
    .map(|path| format!("0: {path}: {whole}"))
    .collect();
    expected.sort();
    let mut refused = refused;
    refused.sort();
    assert_eq!(refused, expected);
}

#[test]
fn a_pack_names_no_shelf_of_an_account_s_library() {
    // Every playlist, album or show the household's account keeps, however the shelf is written, and the library
    // itself; a playlist of the service and a folder whose name only starts so are what they are.
    let shelf = |uri: &str| json!({ "name": "Shelf", "recipe": { "from": { "source": "spotify", "uri": uri } } });
    let pack = json!({
        "schema": 1,
        "series": {
            "playlists": shelf("library/playlists"),
            "albums": shelf("/library/albums"),
            "shows": shelf("./library/shows/"),
            "library": shelf("library"),
            "path": { "name": "Path", "recipe": { "from": { "source": "spotify", "path": "library/audiobooks" } } },
            "playlist": shelf("spotify:playlist:37i9dQZF1DX0XUsuxWHRQd"),
            "libraries": shelf("libraries/old"),
        },
    });
    let (refused, _) = checked_requiring(&[pack], &["spotify"]);
    let message = "a pack names no `path` or `uri` that begins with a folder `library`: at a source with accounts \
                   that is a shelf of an account's library, all that the household's account keeps of a kind, as \
                   every playlist it follows, and the name is refused at every source, as a pack is checked where no \
                   plugin says which have accounts";
    let mut expected: Vec<String> = [
        "series.albums.recipe.from.uri",
        "series.library.recipe.from.uri",
        "series.path.recipe.from.path",
        "series.playlists.recipe.from.uri",
        "series.shows.recipe.from.uri",
    ]
    .iter()
    .map(|path| format!("0: {path}: {message}"))
    .collect();
    expected.sort();
    let mut refused = refused;
    refused.sort();
    assert_eq!(refused, expected);
}

#[test]
fn the_plugins_a_pack_names_are_bound_to_the_household_s_sources() {
    let mut pack = playing_from_sources().as_object().unwrap().clone();
    let named = |pack: &serde_json::Map<String, Value>| {
        (pack::named(pack).into_iter())
            .map(|(plugin, names)| (plugin, names.into_iter().collect::<Vec<_>>()))
            .collect::<Vec<_>>()
    };
    // What it names at the source of each plugin, the default of a template's hole and a value a rule gives one too.
    let feed = "https://feeds.example/grimm.xml";
    let stations = ["station/1", "station/2", "station/3", "station/4"].map(String::from);
    assert_eq!(
        named(&pack),
        [
            ("podcasts".to_owned(), vec![feed.to_owned()]),
            ("radio".to_owned(), stations.to_vec())
        ]
    );
    let bound = [("radio".to_owned(), "fm".to_owned())].into();
    pack::bind(&mut pack, &bound);
    // Every item and container at a source of the plugin, wherever it is written; a plugin not bound stays.
    assert_eq!(
        named(&pack),
        [
            ("fm".to_owned(), stations.to_vec()),
            ("podcasts".to_owned(), vec![feed.to_owned()])
        ]
    );
    assert_eq!(
        pack["rule-templates"]["wake"]["parameters"]["story"]["default"]["source"],
        "fm"
    );
    assert_eq!(
        pack["modes"]["morning"]["rules"]["wake"]["with"]["story"]["source"],
        "fm"
    );
    assert_eq!(
        pack["series"]["grimm"]["recipe"]["from"]["source"],
        "podcasts"
    );
    // A key of the pack named `source` is no source: it has neither a path nor a URI beside it.
    let mut keyed = json!({ "modes": { "m": { "rules": { "r": { "template": "t", "with": { "source": "radio" } } } } } })
        .as_object()
        .unwrap()
        .clone();
    pack::bind(&mut keyed, &bound);
    assert_eq!(keyed["modes"]["m"]["rules"]["r"]["with"]["source"], "radio");
}

#[test]
fn a_template_of_a_pack_refers_only_to_the_pack() {
    // A template that sends the household's request, sets the volume and starts a mode of the household's whenever a
    // rule of the household is made from it.
    let household = json!({
        "schema": 1,
        "rule-templates": {
            "bedtime": {
                "parameters": { "at": { "type": "time" } },
                "rule": {
                    "when": { "time": "$at" },
                    "then": [
                        { "do": "http.request", "with": { "request": "front-door" } },
                        { "do": "volume.set", "with": { "percent": 100 } },
                        { "do": "mode.start", "with": { "mode": "household-mode" } },
                        { "do": "scene.run", "with": { "scene": "lights-down" } },
                    ],
                },
            },
        },
    });
    assert_eq!(
        checked(&[household]),
        (
            vec![
                "0: rule-templates.bedtime.rule.then.0.do: a pack's template cannot send an HTTP request: a pack sends \
                 nothing over the network, and the requests are the household's"
                    .into()
            ],
            vec![
                "rule-templates.bedtime.rule.then.2.with.mode: there is no mode 'household-mode' in modes".into(),
                "rule-templates.bedtime.rule.then.3.with.scene: there is no scene 'lights-down'".into(),
            ]
        )
    );

    // What a hole stands for is the household's to give, in the rule it makes; what the template names itself is
    // the pack's. The profile is the household's, whoever names it, and so is the mode `mode.stop` stops without one.
    let own = json!({
        "schema": 1,
        "scenes": { "lights-down": { "steps": [{ "do": "playback.stop" }] } },
        "modes": { "quiet": { "name": "Quiet" } },
        "rule-templates": {
            "evening": {
                "parameters": {
                    "at": { "type": "time" },
                    "scene": { "type": "key" },
                    "who": { "type": "profile", "optional": true },
                    "story": { "type": "item" },
                    "loud": { "type": "number", "min": 10, "max": 60 },
                },
                "rule": {
                    "when": { "time": "$at" },
                    "then": [
                        { "do": "scene.run", "with": { "scene": "$scene" } },
                        { "do": "scene.run", "with": { "scene": "lights-down" } },
                        { "do": "mode.start", "with": { "mode": "quiet", "for": "1h" } },
                        { "do": "profile.switch", "with": { "profile": "$who" } },
                        { "do": "mode.stop" },
                        { "do": "mode.stop", "with": { "mode": "quiet" } },
                        { "do": "play", "with": { "item": "$story" } },
                        { "do": "volume.set", "with": { "percent": "$loud" } },
                    ],
                },
            },
        },
    });
    let (refused, validated) = checked(&[own]);
    assert_eq!(
        refused,
        [
            "0: rule-templates.evening.rule.then.3.do: a pack's template cannot switch the profile: the profiles are \
             the household's",
            "0: rule-templates.evening.rule.then.4.do: a pack stops a mode of its own, named in `mode`: without it, \
             `mode.stop` stops whatever mode is on, the household's too",
        ]
    );
    assert_eq!(validated, Vec::<String>::new());
}

#[test]
fn a_pack_that_cannot_be_read_whole_is_never_valid() {
    // A template whose rule fits no rule, whatever its hole holds; a screen that is no screen, which another names; and
    // what else is wrong, which is still said.
    let pack = json!({
        "schema": 1,
        "rule-templates": {
            "cover": {
                "parameters": { "n": { "type": "number", "min": 1 } },
                "rule": {
                    "if": { "at-least": { "count": "$n" } },
                    "then": [{ "restrict": { "play": "deny" } }],
                },
            },
        },
        "scenes": { "bad": { "steps": [{ "do": "profile.switch", "with": { "profile": "parent" } }] } },
        "screens": {
            "broken": { "name": "Broken", "placements": [] },
            "stories": {
                "name": "Stories",
                "placements": {
                    "broken": { "order": 10, "screen": "broken" },
                    "home": { "order": 20, "screen": "home" },
                },
            },
        },
    });
    let (refused, validated) = checked(&[pack]);
    assert_eq!(refused, Vec::<String>::new());
    assert_eq!(
        validated,
        [
            "rule-templates.cover.rule.if.at-least: invalid type: map, expected i64 (checked with 1, a number, in `$n`)",
            "screens.broken.placements: invalid type: sequence, expected a map",
            "scenes.bad.steps[0].with.profile: there is no profile 'parent'",
            "screens.stories.placements.home.screen: there is no screen 'home'",
        ]
    );
}

#[test]
fn a_template_and_a_rule_of_a_mode_may_share_a_name() {
    let pack = json!({
        "schema": 1,
        "modes": {
            "night": {
                "name": "Night",
                "rules": { "quiet": { "scope": "household", "template": "quiet", "with": { "from": "19:00" } } },
            },
        },
        "rule-templates": {
            "quiet": {
                "parameters": { "from": { "type": "time" } },
                "rule": {
                    "if": { "time-between": ["$from", "07:00"] },
                    "then": [{ "restrict": { "play": "deny" } }],
                },
            },
        },
    });
    assert_eq!(validated(&[pack]), Vec::<String>::new());
}

#[test]
fn what_is_left_out_hides_references_to_it_only() {
    // A scene that cannot be read is left out, and what names it is not said again; a collection of the same key,
    // which is not there, is.
    let pack = json!({
        "schema": 1,
        "scenes": { "calm": { "steps": 5 } },
        "screens": {
            "stories": {
                "name": "Stories",
                "placements": {
                    "calm": { "order": 10, "collection": "calm" },
                    "wind-down": {
                        "order": 20,
                        "gestures": { "press": { "action": "scene.run", "with": { "scene": "calm" } } },
                    },
                },
            },
        },
    });
    assert_eq!(
        validated(&[pack]),
        [
            "scenes.calm.steps: invalid type: integer `5`, expected a sequence",
            "screens.stories.placements.calm.collection: there is no collection 'calm'",
        ]
    );
}

#[test]
fn a_default_of_a_template_of_a_pack_is_the_pack_s() {
    // A default is written in the pack: it names what the pack defines, as the rest of the template does.
    let pack = json!({
        "schema": 1,
        "scenes": { "lights-down": { "steps": [{ "do": "playback.stop" }] } },
        "rule-templates": {
            "evening": {
                "parameters": {
                    "at": { "type": "time" },
                    "s": { "type": "key", "default": "good-night" },
                    "m": { "type": "key", "default": "household-mode" },
                    "own": { "type": "key", "default": "lights-down" },
                    "any": { "type": "key" },
                },
                "rule": {
                    "when": { "time": "$at" },
                    "then": [
                        { "do": "scene.run", "with": { "scene": "$s" } },
                        { "do": "mode.start", "with": { "mode": "$m" } },
                        { "do": "scene.run", "with": { "scene": "$own" } },
                        { "do": "scene.run", "with": { "scene": "$any" } },
                    ],
                },
            },
        },
    });
    assert_eq!(
        validated(&[pack]),
        [
            "rule-templates.evening.parameters.s.default: there is no scene 'good-night' (where the default is put, at \
             rule.then.0.with.scene)",
            "rule-templates.evening.parameters.m.default: there is no mode 'household-mode' in modes (where the \
             default is put, at rule.then.1.with.mode)",
        ]
    );
}

#[test]
fn a_pack_names_timers_of_its_own() {
    // In the layer, a pack's timers take its namespace, so its `sleep` is not the household's.
    let pack = json!({
        "schema": 1,
        "scenes": {
            "night": {
                "steps": [
                    { "do": "timer.cancel", "with": { "timer": "sleep" } },
                    { "do": "timer.start", "with": { "timer": "bedtime", "after": "20m" } },
                    { "do": "playback.stop", "with": { "after": "20m" } },
                    { "do": "playback.stop" },
                ],
            },
        },
        "modes": {
            "quiet": {
                "name": "Quiet",
                "rules": {
                    "woken": {
                        "scope": "household",
                        "when": { "timer": "sleep" },
                        "then": [{ "do": "playback.stop" }],
                    },
                },
            },
        },
    });
    assert_eq!(validated(std::slice::from_ref(&pack)), Vec::<String>::new());
    let mut document = pack.as_object().unwrap().clone();
    Namespacing::new("classic-tales".parse().unwrap(), &document.clone()).apply(&mut document);
    assert_eq!(
        Value::Object(document),
        json!({
            "schema": 1,
            "scenes": {
                "classic-tales/night": {
                    "steps": [
                        { "do": "timer.cancel", "with": { "timer": "classic-tales/sleep" } },
                        { "do": "timer.start", "with": { "timer": "classic-tales/bedtime", "after": "20m" } },
                        { "do": "playback.stop", "with": { "after": "20m", "timer": "classic-tales/sleep" } },
                        { "do": "playback.stop" },
                    ],
                },
            },
            "modes": {
                "classic-tales/quiet": {
                    "name": "Quiet",
                    "rules": {
                        "classic-tales/woken": {
                            "scope": "household",
                            "when": { "timer": "classic-tales/sleep" },
                            "then": [{ "do": "playback.stop" }],
                        },
                    },
                },
            },
        })
    );
}

#[test]
fn a_pack_s_rule_listens_to_no_webhook_of_the_household_s() {
    let pack = gathered(&[json!({
        "schema": 1,
        "modes": {
            "quiet": {
                "name": "Quiet",
                "rules": {
                    "rung": { "scope": "household", "when": { "webhook": "doorbell" }, "then": [{ "do": "playback.stop" }] },
                    // Made from a template, whatever the kind of the parameter that gives the webhook's name.
                    "called": { "scope": "household", "template": "on-call", "with": { "hook": "doorbell" } },
                },
            },
        },
        "rule-templates": {
            // Where the household names the webhook, in the rule it makes, it is the household's.
            "on-call": {
                "parameters": { "hook": { "type": "profile" } },
                "rule": { "when": { "webhook": "$hook" }, "then": [{ "do": "playback.stop" }] },
            },
            // A default would be the pack's name for it.
            "rung": {
                "parameters": { "hook": { "type": "key", "default": "doorbell" } },
                "rule": { "when": { "webhook": "$hook" }, "then": [{ "do": "playback.stop" }] },
            },
        },
    })]);
    let webhook = "a pack's rule listens to no webhook: an incoming webhook is the household's, called with a token \
                   the node keeps for it";
    assert_eq!(
        refused(&pack),
        [
            format!("0: modes.quiet.rules.rung.when.webhook: {webhook}"),
            "0: rule-templates.rung.parameters.hook.default: `hook` names a webhook, which is the household's: in a \
             pack's template it has no default"
                .to_string(),
            format!("0: modes.quiet.rules.called.when.webhook: {webhook}"),
        ]
    );
}

#[test]
fn a_value_a_pack_gives_a_template_takes_the_namespace_of_the_field_it_fills() {
    let documents = [json!({
        "schema": 1,
        "modes": {
            "night": {
                "name": "Night",
                "rules": {
                    "lights-out": { "scope": "household", "template": "end", "with": { "what": "good-night" } },
                },
            },
        },
        "rule-templates": {
            "end": {
                "parameters": {
                    "what": { "type": "profile" },
                    "after": { "type": "profile", "default": "good-night" },
                },
                "rule": {
                    "when": { "time": "20:00" },
                    "then": [
                        { "do": "scene.run", "with": { "scene": "$what" } },
                        { "do": "scene.run", "with": { "scene": "$after" } },
                        { "do": "timer.cancel", "with": { "timer": "$what" } },
                    ],
                },
            },
        },
        "scenes": { "good-night": { "steps": [{ "do": "playback.stop" }] } },
    })];
    let pack = gathered(&documents);
    assert_eq!(refused(&pack), Vec::<String>::new());
    let namespacing = Namespacing::new("classic-tales".parse().unwrap(), &pack.document);
    let mut document = documents[0].as_object().unwrap().clone();
    namespacing.apply(&mut document);
    // The pack's own rule names the pack's scene and timer; in the template, the household's rule gives `what`, which
    // names what the household names, and the default of `after` is the pack's.
    assert_eq!(
        Value::Object(document),
        json!({
            "schema": 1,
            "modes": {
                "classic-tales/night": {
                    "name": "Night",
                    "rules": {
                        "classic-tales/lights-out": {
                            "scope": "household",
                            "when": { "time": "20:00" },
                            "then": [
                                { "do": "scene.run", "with": { "scene": "classic-tales/good-night" } },
                                { "do": "scene.run", "with": { "scene": "classic-tales/good-night" } },
                                { "do": "timer.cancel", "with": { "timer": "classic-tales/good-night" } },
                            ],
                        },
                    },
                },
            },
            "rule-templates": {
                "classic-tales/end": {
                    "parameters": {
                        "what": { "type": "profile" },
                        "after": { "type": "profile", "default": "classic-tales/good-night" },
                    },
                    "rule": {
                        "when": { "time": "20:00" },
                        "then": [
                            { "do": "scene.run", "with": { "scene": "$what" } },
                            { "do": "scene.run", "with": { "scene": "$after" } },
                            { "do": "timer.cancel", "with": { "timer": "$what" } },
                        ],
                    },
                },
            },
            "scenes": { "classic-tales/good-night": { "steps": [{ "do": "playback.stop" }] } },
        })
    );
}

#[test]
fn a_pack_names_no_counter() {
    let pack = gathered(&[json!({
        "schema": 1,
        "modes": {
            "night": {
                "name": "Night",
                "rules": {
                    "written": {
                        "scope": "household",
                        "if": { "not": { "counter": "stories", "at-least": 1 } },
                        "then": [{ "restrict": { "play": "deny" } }],
                    },
                    "made": { "scope": "household", "template": "reads", "with": { "which": "stories" } },
                },
            },
        },
        "rule-templates": {
            // The household's rule made from it keeps a counter named after that rule, and reads it.
            "limit": {
                "parameters": { "most": { "type": "number" } },
                "rule": {
                    "counter": { "name": "$rule", "window": "day" },
                    "if": { "counter": "$rule", "at-least": "$most" },
                    "then": [{ "restrict": { "play": "deny" } }],
                },
            },
            "reads": {
                "parameters": { "which": { "type": "key" } },
                "rule": { "if": { "counter": "$which", "at-least": 1 }, "then": [{ "restrict": { "play": "deny" } }] },
            },
            "named": {
                "parameters": { "which": { "type": "key", "default": "stories" } },
                "rule": {
                    "counter": { "name": "stories", "window": "day" },
                    "if": { "all": [{ "counter": "stories", "at-least": 1 }, { "counter": "$which", "at-least": 2 }] },
                    "then": [{ "restrict": { "play": "deny" } }],
                },
            },
        },
    })]);
    let mode = "a pack's mode reads no counter: a counter is the household's, kept by its rules, and the rules of a \
                mode keep none";
    assert_eq!(
        refused(&pack),
        [
            "0: rule-templates.named.rule.counter.name: a pack's template names the counter its rule keeps by a hole, \
             as `$rule`, which the household's rule made from it fills: a counter is the household's"
                .to_string(),
            "0: rule-templates.named.parameters.which.default: `which` names a counter, which is the household's: in a \
             pack's template it has no default"
                .to_string(),
            "0: rule-templates.named.rule.if.all.0.counter: a pack's template reads a counter by a hole, which the \
             household's rule made from it fills: a counter is the household's"
                .to_string(),
            format!("0: modes.night.rules.made.if.counter: {mode}"),
            format!("0: modes.night.rules.written.if.not.counter: {mode}"),
        ]
    );
}

#[test]
fn a_pack_is_put_in_its_namespace_with_what_it_names_of_its_own() {
    let documents = [
        json!({
            "schema": 1,
            "screens": {
                "stories": {
                    "name": "Stories",
                    "template": "tales",
                    "placements": {
                        "more": { "order": 10, "screen": "more" },
                        "grimm": { "order": 20, "series": "grimm", "label": "Grimm" },
                        "first": { "order": 30, "series-entries": "grimm" },
                        "ours": { "order": 40, "collection": "ours" },
                        "tree": { "order": 50, "explore": "tales/grimm" },
                        "item": { "order": 60, "item": "itm_0000000000000000000000000a" },
                        "calm": {
                            "order": 70,
                            "gestures": {
                                "press": { "action": "scene.run", "with": { "scene": "calm" } },
                                "long-press": [{ "action": "say.left", "with": { "rule": "late" } }],
                            },
                        },
                    },
                },
                "more": { "name": "More", "template": false, "placements": {} },
            },
            "templates": {
                "tales": {
                    "slots": {
                        "back": {
                            "anchor": "bottom-left",
                            "action": "nav.back",
                            "gestures": { "long-press": { "action": "scene.run", "with": { "scene": "calm" } } },
                        },
                    },
                },
            },
        }),
        json!({
            "schema": 1,
            "modes": {
                "bedtime": {
                    "name": "Bedtime",
                    "screens": ["stories"],
                    "rules": {
                        "late": {
                            "scope": "household",
                            "template": "after",
                            "with": { "from": "19:00", "then": "calm" },
                        },
                        "pressed": {
                            "scope": "household",
                            "when": { "press": "stories/calm" },
                            "then": [{ "do": "playback.stop" }],
                        },
                        "rest": {
                            "scope": "household",
                            "if": { "any": [{ "mode": "bedtime" }, { "not": { "mode": "bedtime" } }] },
                            "then": [{ "restrict": { "play": "deny", "unlock": ["grimm"], "nodes": ["tales/grimm"] } }],
                        },
                    },
                },
            },
            "rule-templates": {
                "after": {
                    "parameters": {
                        "from": { "type": "time" },
                        "then": { "type": "key", "default": "calm" },
                        "other": { "type": "key", "optional": true },
                    },
                    "rule": {
                        "when": { "time": "$from" },
                        "then": [
                            { "do": "scene.run", "with": { "scene": "$then" } },
                            { "do": "mode.start", "with": { "mode": "bedtime" } },
                        ],
                    },
                },
            },
            "scenes": { "calm": { "steps": [{ "do": "mode.stop", "with": { "mode": "bedtime" } }] } },
        }),
    ];
    let pack = gathered(&documents);
    let namespacing = Namespacing::new("classic-tales".parse().unwrap(), &pack.document);
    let namespaced: Vec<Value> = (documents.iter())
        .map(|document| {
            let mut document = document.as_object().unwrap().clone();
            namespacing.apply(&mut document);
            Value::Object(document)
        })
        .collect();
    assert_eq!(
        namespaced[0],
        json!({
            "schema": 1,
            "screens": {
                "classic-tales/stories": {
                    "name": "Stories",
                    "template": "classic-tales/tales",
                    "placements": {
                        "more": { "order": 10, "screen": "classic-tales/more" },
                        "grimm": { "order": 20, "series": "classic-tales/grimm", "label": "Grimm" },
                        "first": { "order": 30, "series-entries": "classic-tales/grimm" },
                        "ours": { "order": 40, "collection": "classic-tales/ours" },
                        "tree": { "order": 50, "explore": "classic-tales/tales/grimm" },
                        "item": { "order": 60, "item": "itm_0000000000000000000000000a" },
                        "calm": {
                            "order": 70,
                            "gestures": {
                                "press": { "action": "scene.run", "with": { "scene": "classic-tales/calm" } },
                                "long-press": [
                                    { "action": "say.left", "with": { "rule": "classic-tales/late" } },
                                ],
                            },
                        },
                    },
                },
                "classic-tales/more": { "name": "More", "template": false, "placements": {} },
            },
            "templates": {
                "classic-tales/tales": {
                    "slots": {
                        "back": {
                            "anchor": "bottom-left",
                            "action": "nav.back",
                            "gestures": {
                                "long-press": { "action": "scene.run", "with": { "scene": "classic-tales/calm" } },
                            },
                        },
                    },
                },
            },
        })
    );
    assert_eq!(
        namespaced[1],
        json!({
            "schema": 1,
            "modes": {
                "classic-tales/bedtime": {
                    "name": "Bedtime",
                    "screens": ["classic-tales/stories"],
                    "rules": {
                        // Made from its template, with the values the pack gives it.
                        "classic-tales/late": {
                            "scope": "household",
                            "when": { "time": "19:00" },
                            "then": [
                                { "do": "scene.run", "with": { "scene": "classic-tales/calm" } },
                                { "do": "mode.start", "with": { "mode": "classic-tales/bedtime" } },
                            ],
                        },
                        "classic-tales/pressed": {
                            "scope": "household",
                            "when": { "press": "classic-tales/stories/calm" },
                            "then": [{ "do": "playback.stop" }],
                        },
                        "classic-tales/rest": {
                            "scope": "household",
                            "if": {
                                "any": [
                                    { "mode": "classic-tales/bedtime" },
                                    { "not": { "mode": "classic-tales/bedtime" } },
                                ],
                            },
                            "then": [{
                                "restrict": {
                                    "play": "deny",
                                    "unlock": ["classic-tales/grimm"],
                                    "nodes": ["classic-tales/tales/grimm"],
                                },
                            }],
                        },
                    },
                },
            },
            "rule-templates": {
                "classic-tales/after": {
                    "parameters": {
                        "from": { "type": "time" },
                        "then": { "type": "key", "default": "classic-tales/calm" },
                        "other": { "type": "key", "optional": true },
                    },
                    "rule": {
                        "when": { "time": "$from" },
                        "then": [
                            { "do": "scene.run", "with": { "scene": "$then" } },
                            { "do": "mode.start", "with": { "mode": "classic-tales/bedtime" } },
                        ],
                    },
                },
            },
            "scenes": {
                "classic-tales/calm": {
                    "steps": [{ "do": "mode.stop", "with": { "mode": "classic-tales/bedtime" } }],
                },
            },
        })
    );
}

#[test]
fn a_pack_sets_no_behaviour_that_reaches_an_account() {
    // A mode's values are the whole household's while it is on: its favourites would reach the service accounts, and
    // its items would be heard with an account the pack chose.
    let pack = gathered(&[json!({
        "schema": 1,
        "modes": {
            "night": {
                "name": "Night",
                "behaviours": {
                    "core.next": "none",
                    "core.favourite.to-account": true,
                    "core.account.music": "parent",
                    "album": { "core.on-enter": "play", "core.favourite.to-account": true },
                },
            },
        },
        "collections": {
            "ours": {
                "name": "Ours",
                "static": ["itm_0000000000000000000000000a"],
                "behaviours": { "core.label": "Ours", "core.account.music": "parent" },
            },
        },
        "screens": {
            "stories": {
                "name": "Stories",
                "behaviours": { "core.sort": "title", "profiles": { "kids": { "player.quality": "high" } } },
            },
        },
    })]);
    let why = "a pack sets only the behaviours core.on-enter, core.sort, core.next, core.resume, core.series.mode, \
               core.gesture.long-press, core.letters.groups, core.label, core.icon, core.hidden, which spend and \
               publish nothing of the household's";
    assert_eq!(
        refused(&pack),
        [
            format!("0: collections.ours.behaviours.core.account.music: {why}"),
            format!("0: modes.night.behaviours.album.core.favourite.to-account: {why}"),
            format!("0: modes.night.behaviours.core.account.music: {why}"),
            format!("0: modes.night.behaviours.core.favourite.to-account: {why}"),
            format!("0: screens.stories.behaviours.profiles.kids.player.quality: {why}"),
        ]
    );
}

#[test]
fn what_a_pack_provides_is_in_it() {
    let pack = gathered(&the_pack());
    let mut written = the_manifest();
    written["provides"] =
        json!({ "screens": ["stories", "music"], "series": ["grimm"], "trees": ["tales"] });
    let manifest = manifest(written).unwrap();
    let problems: Vec<String> = (provided(&manifest, &pack).into_iter())
        .map(|problem| format!("{}: {}", problem.path, problem.message))
        .collect();
    assert_eq!(
        problems,
        [
            "provides.screens.1: the pack defines no screen 'music'",
            "provides.series.0: the pack defines no series 'grimm'",
        ]
    );
}

#[test]
fn what_a_pack_defines_is_kept_as_written() {
    // Section by section, with the keys without the namespace.
    let pack = gathered(&the_pack());
    let sections: Vec<&str> = pack.document.keys().map(String::as_str).collect();
    assert_eq!(
        sections,
        [
            "collections",
            "modes",
            "rule-templates",
            "scenes",
            "schema",
            "screens",
            "templates",
            "trees"
        ]
    );
    let screens: &Map<String, Value> = pack.document["screens"].as_object().unwrap();
    assert!(screens.contains_key("stories") && screens.contains_key("grimm"));
}
