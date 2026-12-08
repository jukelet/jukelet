//! Configuration documents read from YAML (ADR 0005, `docs/config-schema.md`).

use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::tile::Icon;
use jukelet_host::config::{Diagnostic, parse, read};

const HOUSEHOLD: &str = r#"
schema: 1

sources:
  files:
    plugin: local-files
    settings: { roots: [/media/stories] }

outputs:
  browser:
    plugin: simulated-output

stations:
  demo:
    output: browser/tab
    default-profile: family

profiles:
  family:
    name: Rodzina
    home: stories

screens:
  stories:
    name: Stories
    placements:
      bookworm:
        order: 20
        item: { source: files, path: stories/bookworm.mp3 }
        label: "Mól książkowy"
        icon: { emoji: "📖" }
      fireman-sam:
        order: 10
        item: { source: files, path: "Strażak Sam/01.mp3" }
      again:
        order: 30
        item: { source: files, path: stories/bookworm.mp3 }
      clock:
        order: 40
        label: "Która godzina?"
  music:
    name: Music
"#;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

/// The diagnostics of a document, as text.
fn problems(document: &str) -> Vec<String> {
    parse(document, "home.yaml")
        .expect_err("the document is not valid")
        .iter()
        .map(Diagnostic::to_string)
        .collect()
}

/// The household with one line replaced.
fn household_with(old: &str, new: &str) -> String {
    assert!(HOUSEHOLD.contains(old), "the fixture has no {old:?}");
    HOUSEHOLD.replacen(old, new, 1)
}

#[test]
fn a_document_becomes_a_configuration() {
    let config = parse(HOUSEHOLD, "home.yaml").expect("the household is valid");

    assert_eq!(config.stations[0].key, key("demo"));
    assert_eq!(
        (
            config.stations[0].output.clone(),
            config.stations[0].device.as_str()
        ),
        (key("browser"), "tab")
    );
    assert_eq!(
        (
            config.stations[0].profiles.default_profile().key.clone(),
            config.stations[0].profiles.default_profile().home.clone(),
        ),
        (key("family"), key("stories"))
    );
    assert_eq!(config.sources[&key("files")].plugin.as_str(), "local-files");
    assert_eq!(
        config.sources[&key("files")].settings["roots"][0],
        "/media/stories"
    );

    // Placements are in screen order, with their items resolved to identifiers.
    let stories = &config.screens[&key("stories")];
    assert_eq!(stories.name(), "Stories");
    let keys: Vec<&str> = stories
        .placements()
        .iter()
        .map(|placement| placement.key.as_str())
        .collect();
    assert_eq!(keys, ["fireman-sam", "bookworm", "again", "clock"]);
    let bookworm = &stories.placements()[1];
    assert_eq!(bookworm.label, "Mól książkowy");
    assert_eq!(bookworm.icon, Some(Icon::Emoji("📖".into())));
    let expected = ItemId::derive(&"local-files".parse().unwrap(), "stories/bookworm.mp3");
    assert_eq!(
        bookworm.item(),
        Some(expected),
        "the identifier comes from the source's kind and the path"
    );
    assert_eq!(
        stories.placements()[2].item(),
        Some(expected),
        "two placements may show one item"
    );
    assert_eq!(
        stories.placements()[3].item(),
        None,
        "a placement without an item"
    );
    assert!(config.screens[&key("music")].placements().is_empty());

    // Each item is listed once for the host to ask its source about.
    let externals: Vec<&str> = config
        .items
        .iter()
        .map(|item| item.external.as_str())
        .collect();
    assert_eq!(externals.len(), 2);
    assert!(
        externals.contains(&"stories/bookworm.mp3") && externals.contains(&"Strażak Sam/01.mp3")
    );
    assert!(config.items.iter().all(|item| item.source == key("files")));
}

#[test]
fn an_item_may_be_named_by_its_identifier_or_by_a_service_uri() {
    let by_id = household_with(
        "item: { source: files, path: \"Strażak Sam/01.mp3\" }",
        "item: itm_01hq3v8k2m9x7c4t6b5n0d1f2g",
    );
    let config = parse(&by_id, "home.yaml").unwrap();
    let item = config.screens[&key("stories")].placements()[0]
        .item()
        .unwrap();
    assert_eq!(item.to_string(), "itm_01hq3v8k2m9x7c4t6b5n0d1f2g");
    assert_eq!(
        config.items.len(),
        1,
        "an item named by identifier has no source to ask"
    );

    let by_uri = household_with(
        "item: { source: files, path: \"Strażak Sam/01.mp3\" }",
        "item: { source: files, uri: \"spotify:album:0000000000000000000L01\" }",
    );
    let config = parse(&by_uri, "home.yaml").unwrap();
    assert!(
        config
            .items
            .iter()
            .any(|item| item.external == "spotify:album:0000000000000000000L01")
    );
}

#[test]
fn a_mistake_in_writing_is_reported_with_its_line() {
    // S-25: the error names the file, the line and the reason.
    assert_eq!(
        problems("schema: 1\nscreens:\n  stories:\n    name: Stories\n    placements: [oops\n"),
        ["home.yaml:5:17: unclosed bracket '['"]
    );

    let unknown = problems(&household_with(
        "    name: Rodzina\n",
        "    name: Rodzina\n    colour: blue\n",
    ));
    assert_eq!(unknown.len(), 1);
    assert!(
        unknown[0].starts_with("home.yaml:21:5: profiles.family.colour: unknown field `colour`"),
        "{unknown:?}"
    );

    let wrong_type = problems(&household_with("order: 20", "order: soon"));
    assert!(
        wrong_type[0].starts_with(
            "home.yaml:28:16: screens.stories.placements.bookworm.order: invalid type: string \"soon\""
        ),
        "{wrong_type:?}"
    );

    let bad_key = problems(&household_with(
        "  stories:\n    name: Stories",
        "  Stories for children:\n    name: Stories",
    ));
    assert!(bad_key[0].starts_with("home.yaml:24:3: "), "{bad_key:?}");
    assert!(
        bad_key[0].contains("'Stories for children'") && bad_key[0].contains("a-z"),
        "{bad_key:?}"
    );

    let twice = problems(&household_with(
        "  music:\n    name: Music",
        "  stories:\n    name: Znowu",
    ));
    assert!(
        twice[0].contains("duplicate mapping key: stories"),
        "{twice:?}"
    );

    let missing = problems(&household_with("schema: 1\n", ""));
    assert_eq!(
        missing,
        ["home.yaml: schema: a document says its schema, as in 'schema: 1'"]
    );
    for not_a_map in ["", "# nothing yet\n", "- schema: 1\n", "schema\n"] {
        assert_eq!(
            problems(not_a_map),
            ["home.yaml: a document is a map of sections that says its schema, as in 'schema: 1'"],
            "{not_a_map:?}"
        );
    }

    // What a value lacks is shown at the value, and a value of the wrong shape inside a list is found.
    let nameless = problems(&household_with("    name: Rodzina\n", ""));
    assert_eq!(
        nameless,
        ["home.yaml:19:3: profiles.family: missing field `name`"]
    );
    let in_a_list = problems(&household_with(
        "    default-profile: family\n",
        "    default-profile: family\n    surfaces:\n      - { plugin: a }\n      - { plugin: b, extra: 1 }\n",
    ));
    assert!(
        in_a_list[0]
            .starts_with("home.yaml:19:22: stations.demo.surfaces.1.extra: unknown field `extra`"),
        "{in_a_list:?}"
    );
}

#[test]
fn every_contradiction_is_reported_at_once() {
    let document = HOUSEHOLD
        .replacen("schema: 1", "schema: 2", 1)
        .replacen("output: browser/tab", "output: kitchen/speaker", 1)
        .replacen("home: stories", "home: lullabies", 1)
        .replacen(
            "item: { source: files, path: \"Strażak Sam/01.mp3\" }",
            "item: { source: radio, uri: trojka }",
            1,
        )
        .replacen(
            "item: { source: files, path: stories/bookworm.mp3 }\n        label",
            "item: { source: files, path: a.mp3, uri: b }\n        label",
            1,
        );
    assert_eq!(
        problems(&document),
        [
            "home.yaml:2:9: schema: this program reads schema 1, the document says 2",
            "home.yaml:29:9: screens.stories.placements.bookworm.item: an item at a source has either a path or a uri",
            "home.yaml:34:25: screens.stories.placements.fireman-sam.item.source: there is no source 'radio'",
            "home.yaml:21:11: profiles.family.home: there is no screen 'lullabies'",
            "home.yaml:15:13: stations.demo.output: there is no output 'kitchen'",
        ]
    );
}

#[test]
fn a_node_has_stations_each_with_an_output_of_its_own_and_a_profile() {
    assert_eq!(
        problems("schema: 1\n"),
        ["home.yaml: stations: a node needs a station"]
    );

    // Two stations do not share an output (ADR 0013).
    let shared = household_with(
        "profiles:",
        "  kitchen:\n    output: browser/tab\n    default-profile: family\n\nprofiles:",
    );
    assert_eq!(
        problems(&shared),
        [
            "home.yaml:19:13: stations.kitchen.output: 'browser/tab' is the output of the station 'demo' already",
        ]
    );
    // A station refused for another reason takes no output, and names none to another station.
    let refused = household_with(
        "profiles:",
        "  aa:\n    output: browser/tab\n    default-profile: nobody\n\nprofiles:",
    );
    assert_eq!(
        problems(&refused),
        ["home.yaml:20:22: stations.aa.default-profile: there is no profile 'nobody'",]
    );
    let two = household_with(
        "profiles:",
        "  kitchen:\n    output: browser/kitchen\n    default-profile: family\n\nprofiles:",
    );
    let config = parse(&two, "home.yaml").expect("two stations, each with its output");
    assert_eq!(config.stations.len(), 2);

    let no_device = household_with("output: browser/tab", "output: browser");
    assert_eq!(
        problems(&no_device),
        [
            "home.yaml:15:13: stations.demo.output: an output is written as '<output>/<device>'; found 'browser'"
        ]
    );

    let no_profile = household_with("default-profile: family", "default-profile: mia");
    assert_eq!(
        problems(&no_profile),
        ["home.yaml:16:22: stations.demo.default-profile: there is no profile 'mia'"]
    );
}

/// The household with Mia, whose icon is a picture, and with these profiles selectable on its station.
fn with_selectable(selectable: &str) -> String {
    household_with(
        "    default-profile: family\n",
        &format!("    default-profile: family\n    selectable-profiles: {selectable}\n"),
    )
    .replacen(
        "profiles:\n",
        "profiles:\n  mia:\n    name: Mia\n    home: stories\n    icon: { file: mia.png, emoji: \"🦄\" }\n    \
         volume: { max: 30 }\n",
        1,
    )
}

#[test]
fn a_station_lists_the_profiles_that_can_be_chosen_on_it() {
    use jukelet_domain::tile::ImageRef;

    let config = parse(&with_selectable("[mia, family]"), "home.yaml").unwrap();
    let profiles = &config.stations[0].profiles;
    let keys: Vec<_> = (profiles.selectable().iter())
        .map(|profile| profile.key.clone())
        .collect();
    assert_eq!(keys, [key("mia"), key("family")]);
    assert_eq!(profiles.default_profile().key, key("family"));
    let mia = profiles.get(&key("mia")).unwrap();
    assert_eq!(
        (mia.name.as_str(), mia.volume_ceiling, mia.icon.clone()),
        (
            "Mia",
            30,
            Some(Icon::Picture {
                image: ImageRef::File("mia.png".into()),
                instead: Some("🦄".into()),
                as_given: false,
            })
        )
    );

    // The picture of a profile that can be chosen is one the node reads and watches.
    assert!(jukelet_host::pictures::in_config(&config).contains(&ImageRef::File("mia.png".into())));
    // So is that of a profile of another station than the first, as the core's part of row A5 will run them.
    let mut two = parse(HOUSEHOLD, "home.yaml").unwrap();
    assert!(!jukelet_host::pictures::in_config(&two).contains(&ImageRef::File("mia.png".into())));
    let mut kitchen = config.stations[0].clone();
    kitchen.key = key("kitchen");
    two.stations.push(kitchen);
    assert!(jukelet_host::pictures::in_config(&two).contains(&ImageRef::File("mia.png".into())));

    // Without a list, only the default profile can be chosen.
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    assert_eq!(config.stations[0].profiles.selectable().len(), 1);

    // Every mistake at once, at its line: a profile that is not there, one listed twice, and a list without the
    // default.
    let reported = problems(&with_selectable("[mia, leo, mia]"));
    let expected = [
        "stations.demo.selectable-profiles: the station's default profile 'family' can always be chosen on it; \
         list it too",
        "stations.demo.selectable-profiles.1: there is no profile 'leo'",
        "stations.demo.selectable-profiles.2: the profile 'mia' is listed twice",
    ];
    assert_eq!(reported.len(), expected.len(), "{reported:?}");
    for expected in expected {
        assert!(
            reported
                .iter()
                .any(|problem| problem.starts_with("home.yaml:17:") && problem.ends_with(expected)),
            "{expected} in {reported:?}"
        );
    }

    let blank = with_selectable("[family]").replacen(
        "icon: { file: mia.png, emoji: \"🦄\" }",
        "icon: {}",
        1,
    );
    assert!(
        problems(&blank)
            .iter()
            .any(|problem| problem
                .ends_with("profiles.mia.icon: an icon has an emoji, a file, or both")),
        "{:?}",
        problems(&blank)
    );
}

/// The household with Mia selectable, and this placement on the music screen.
fn with_music_placement(placement: &str) -> String {
    with_selectable("[family, mia]").replacen(
        "  music:\n    name: Music\n",
        &format!("  music:\n    name: Music\n    placements:\n      key: {placement}\n"),
        1,
    )
}

#[test]
fn a_key_switches_to_a_profile_and_is_named_and_drawn_as_the_profile() {
    use jukelet_domain::screen::Target;
    use jukelet_domain::tile::ImageRef;

    let placement_of = |document: &str| {
        let config = parse(document, "home.yaml").unwrap();
        config.screens[&key("music")].placements()[0].clone()
    };
    let to_mia = placement_of(&with_music_placement(
        "{ action: profile.switch, with: { profile: mia } }",
    ));
    assert_eq!(to_mia.target, Some(Target::Profile(key("mia"))));
    assert_eq!(to_mia.label, "Mia");
    assert_eq!(
        to_mia.icon,
        Some(Icon::Picture {
            image: ImageRef::File("mia.png".into()),
            instead: Some("🦄".into()),
            as_given: false,
        })
    );
    // The placement's own label and icon win.
    let own = placement_of(&with_music_placement(
        "{ action: profile.switch, with: { profile: mia }, label: Ja, icon: { emoji: \"🙋\" } }",
    ));
    assert_eq!(
        (own.label.as_str(), own.icon),
        ("Ja", Some(Icon::Emoji("🙋".into())))
    );
    // A profile the station does not offer is allowed: its key is marked unavailable on the device.
    let offered_nowhere = with_selectable("[family]").replacen(
        "  music:\n    name: Music\n",
        "  music:\n    name: Music\n    placements:\n      key: { action: profile.switch, with: { profile: mia } }\n",
        1,
    );
    assert_eq!(
        placement_of(&offered_nowhere).target,
        Some(Target::Profile(key("mia")))
    );

    let cases = [
        (
            "{ action: profile.switch }",
            "key.with: `profile.switch` names the profile it makes active",
        ),
        (
            "{ action: profile.switch, with: { profile: mia, by: 5 } }",
            "key.with: `profile.switch` takes `profile` in `with`, and nothing else",
        ),
        (
            "{ action: profile.switch, with: { profile: leo } }",
            "key.with.profile: there is no profile 'leo'",
        ),
        (
            "{ action: volume.step, with: { profile: mia } }",
            "key.with.profile: `volume.step` takes `by` in `with`, not `profile`",
        ),
    ];
    for (placement, expected) in cases {
        let reported = problems(&with_music_placement(placement));
        assert!(
            reported.iter().any(|problem| problem.contains(expected)),
            "{placement}: {reported:?}"
        );
    }
}

#[test]
fn a_profile_may_return_the_station_to_its_default_after_a_while_alone() {
    let returning = |written: &str| {
        with_selectable("[family, mia]").replacen(
            "    volume: { max: 30 }\n",
            &format!("    volume: {{ max: 30 }}\n    return: {{ after-inactivity: {written} }}\n"),
            1,
        )
    };
    let config = parse(&returning("30m"), "home.yaml").unwrap();
    assert_eq!(
        config.stations[0]
            .profiles
            .get(&key("mia"))
            .unwrap()
            .return_after,
        Some(1800)
    );
    let mia = config.stations[0].profiles.get(&key("mia")).unwrap();
    assert!(!mia.stays_while_playing);
    // Staying while the profile's own session plays (row D1).
    let config = parse(
        &returning("30m, stay-while-own-session-plays: true"),
        "home.yaml",
    )
    .unwrap();
    let mia = config.stations[0].profiles.get(&key("mia")).unwrap();
    assert_eq!(
        (mia.return_after, mia.stays_while_playing),
        (Some(1800), true)
    );
    let config = parse(&with_selectable("[family, mia]"), "home.yaml").unwrap();
    assert_eq!(
        config.stations[0]
            .profiles
            .get(&key("mia"))
            .unwrap()
            .return_after,
        None
    );

    for written in ["0m", "half-an-hour", "-5m"] {
        let reported = problems(&returning(written));
        assert!(
            reported.iter().any(|problem| problem.contains(
                "profiles.mia.return.after-inactivity: a time is a whole number above 0"
            )),
            "{written}: {reported:?}"
        );
    }
}

#[test]
fn a_mode_is_read_with_its_screens_and_a_rule_made_from_a_template() {
    // A mode's own rule is made from a template as the household's are, and binds only where the mode is active (D157).
    let with_mode = format!(
        "{HOUSEHOLD}\nmodes:\n  evening:\n    name: Evening\n    screens: [music]\n    rules:\n      evening-sleep: \
         {{ template: sleep-timer, scope: household, with: {{ after: 20m }} }}\n"
    );
    let config = parse(&with_mode, "home.yaml").expect("the document is valid");
    assert_eq!(config.modes.len(), 1);
    assert_eq!(config.modes[0].key, key("evening"));
    assert_eq!(config.modes[0].screens, [key("music")]);
    let rule = (config.rules.iter())
        .find(|rule| rule.key == key("evening-sleep"))
        .expect("the mode's rule is read");
    assert_eq!(rule.mode, Some(key("evening")));
    assert_eq!(
        rule.trigger,
        Some(jukelet_core::rules::Trigger::Inactivity { ms: 20 * 60_000 })
    );

    // A screen the configuration does not have is said where the mode names it.
    let wrong = with_mode.replace("screens: [music]", "screens: [nowhere]");
    let reported = problems(&wrong);
    assert!(
        reported
            .iter()
            .any(|problem| problem.contains("modes.evening.screens.0")
                && problem.contains("there is no screen 'nowhere'")),
        "{reported:?}"
    );
}

#[test]
fn a_file_is_read_from_disk() {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("config");
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("home.yaml");
    std::fs::write(&file, HOUSEHOLD).unwrap();
    assert_eq!(read(&file).unwrap().stations[0].key, key("demo"));

    let missing = read(folder.join("missing.yaml")).unwrap_err();
    assert_eq!(missing.len(), 1);
    assert!(
        missing[0]
            .file
            .as_deref()
            .unwrap()
            .ends_with("missing.yaml")
    );
    assert!(
        missing[0].message.starts_with("the file cannot be read"),
        "{}",
        missing[0]
    );
}

/// S-25: a contradiction in what a document says is shown where it is written, as a mistake in writing is.
#[test]
fn a_contradiction_is_reported_with_its_line() {
    // The value itself, where it is one word.
    let unknown_source = household_with(
        "item: { source: files, path: \"Strażak Sam/01.mp3\" }",
        "item:\n          source: radio\n          uri: trojka",
    );
    let found = parse(&unknown_source, "home.yaml").unwrap_err();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].position, Some((35, 19)));
    assert_eq!(
        unknown_source.lines().nth(34).unwrap(),
        "          source: radio",
        "line 35, and the value starts at column 19"
    );
    assert_eq!(
        found[0].to_string(),
        "home.yaml:35:19: screens.stories.placements.fireman-sam.item.source: there is no source 'radio'"
    );

    // A list is shown at its key, not at its first entry on the line below.
    let listed = household_with(
        "default-profile: family",
        "default-profile: family\n    selectable-profiles:\n      - leo",
    );
    let problems = parse(&listed, "home.yaml").unwrap_err();
    let unlisted = (problems.iter())
        .find(|problem| problem.to_string().contains("list it too"))
        .unwrap();
    assert_eq!(unlisted.position, Some((17, 5)));
    assert_eq!(listed.lines().nth(16).unwrap(), "    selectable-profiles:");

    // What is missing has no place of its own; the problem is shown at what it is missing from, and at
    // nothing if that is the whole file.
    let no_profile = household_with(
        "    default-profile: family\n",
        "    default-profile: nobody\n",
    );
    let found = parse(&no_profile, "home.yaml").unwrap_err();
    assert_eq!(
        found[0].path.as_deref(),
        Some("stations.demo.default-profile")
    );
    assert_eq!(found[0].position, Some((16, 22)));
    assert_eq!(
        parse("schema: 1\n", "home.yaml").unwrap_err()[0].position,
        None,
        "there is no station to point at"
    );
}

#[test]
fn places_are_found_in_every_way_of_writing_yaml() {
    // Flow style, quoted keys, a comment, a list, and a document marker in front.
    let document = "---\n# a household\nschema: 3\nsources: { files: { plugin: local-files } }\n\
                    outputs:\n  \"browser\": {plugin: simulated-output}\n\
                    stations:\n  demo:\n    surfaces:\n      - plugin: virtual-surface\n    \
                    output: nowhere/tab\n    default-profile: family\n\
                    profiles: {family: {name: F, home: gone}}\n";
    let found: Vec<String> = parse(document, "h.yaml")
        .unwrap_err()
        .iter()
        .map(Diagnostic::to_string)
        .collect();
    assert_eq!(
        found,
        [
            "h.yaml:3:9: schema: this program reads schema 1, the document says 3",
            "h.yaml:13:36: profiles.family.home: there is no screen 'gone'",
            "h.yaml:11:13: stations.demo.output: there is no output 'nowhere'",
        ]
    );
}

#[test]
fn a_station_says_how_bright_its_surfaces_are_and_when_they_dim() {
    use jukelet_core::light::{Dim, Light};

    let light = |station: &str| {
        let document = household_with("    default-profile: family\n", station);
        parse(&document, "home.yaml").map(|config| config.stations[0].light)
    };
    let with = |lines: &str| format!("    default-profile: family\n{lines}");

    // Nothing said: surfaces are left as they are.
    assert_eq!(light(&with("")), Ok(None));
    assert_eq!(
        light(&with("    brightness: 60\n")),
        Ok(Some(Light {
            awake: 60,
            dim: None
        }))
    );
    assert_eq!(
        light(&with(
            "    brightness: 60\n    dim: { after-inactivity: 2m, to: 5 }\n"
        )),
        Ok(Some(Light {
            awake: 60,
            dim: Some(Dim { after: 120, to: 5 })
        }))
    );
    // Dimming alone: a surface in use is as bright as it can be.
    for (written, seconds) in [("90s", 90), ("1h", 3600), ("15m", 900)] {
        let station = with(&format!(
            "    dim: {{ after-inactivity: {written}, to: 0 }}\n"
        ));
        assert_eq!(
            light(&station),
            Ok(Some(Light {
                awake: 100,
                dim: Some(Dim {
                    after: seconds,
                    to: 0
                })
            }))
        );
    }

    let refused = |lines: &str| {
        let document = household_with("    default-profile: family\n", &with(lines));
        problems(&document)
    };
    assert_eq!(
        refused("    brightness: 140\n"),
        [
            "home.yaml:17:17: stations.demo.brightness: a brightness is from 0 to 100 per cent; found 140"
        ]
    );
    assert_eq!(
        refused("    brightness: 20\n    dim: { after-inactivity: 2m, to: 50 }\n"),
        [
            "home.yaml:18:38: stations.demo.dim.to: a dimmed surface is darker than one in use, which is 20 \
             per cent; found 50"
        ]
    );
    // As bright as in use is not dimmed, and would only cost a press.
    assert!(
        refused("    brightness: 20\n    dim: { after-inactivity: 2m, to: 20 }\n")[0]
            .ends_with("found 20")
    );
    assert!(refused("    dim: { after-inactivity: 2m, to: 100 }\n")[0].ends_with("found 100"));
    for written in ["soon", "2", "0s", "-5m", "+5m", "2 m", "1d"] {
        let found = refused(&format!(
            "    dim: {{ after-inactivity: \"{written}\", to: 5 }}\n"
        ));
        assert_eq!(found.len(), 1, "{written}: {found:?}");
        assert!(
            found[0].contains("stations.demo.dim.after-inactivity")
                && found[0].ends_with(&format!("found '{written}'")),
            "{found:?}"
        );
    }
    // A key the reader does not know is refused, as everywhere.
    assert!(refused("    dim: { after: 2m, to: 5 }\n")[0].contains("unknown field `after`"));
}

#[test]
fn a_placement_may_open_a_screen_or_go_back_or_home() {
    use jukelet_domain::screen::{Action, Target};

    let document = HOUSEHOLD.replacen(
        "  music:\n    name: Music\n",
        "  music:\n    name: Music\n    placements:\n      \
         back: { action: nav.back }\n      home: { action: nav.home }\n      stories: { screen: stories }\n",
        1,
    );
    let config = parse(&document, "home.yaml").unwrap();
    let targets: Vec<Option<Target>> = config.screens[&key("music")]
        .placements()
        .iter()
        .map(|placement| placement.target.clone())
        .collect();
    assert_eq!(
        targets,
        [
            Some(Target::Action(Action::Back)),
            Some(Target::Action(Action::Home)),
            Some(Target::Screen(key("stories"))),
        ]
    );
}

#[test]
fn a_placement_opens_a_screen_that_is_there_and_stands_for_one_thing() {
    let document = HOUSEHOLD
        .replacen(
            "        label: \"Która godzina?\"\n",
            "        label: \"Która godzina?\"\n        screen: nowhere\n",
            1,
        )
        .replacen(
            "      again:\n        order: 30\n",
            "      again:\n        order: 30\n        action: nav.home\n",
            1,
        );
    assert_eq!(
        problems(&document),
        [
            "home.yaml:35:7: screens.stories.placements.again: a placement has an item, a collection, a screen, a \
             series, the entries of a series, a node to explore, an action or a widget, not several",
            "home.yaml:42:17: screens.stories.placements.clock.screen: there is no screen 'nowhere'",
        ]
    );

    let sideways = HOUSEHOLD.replacen(
        "        label: \"Która godzina?\"\n",
        "        label: \"Która godzina?\"\n        action: nav.sideways\n",
        1,
    );
    let found = problems(&sideways);
    assert!(
        found[0].starts_with(
            "home.yaml:41:17: screens.stories.placements.clock.action: unknown variant `nav.sideways`, \
             expected one of `nav.back`, `nav.home`, `volume.step`, `volume.set`, `tile.default`"
        ),
        "{found:?}"
    );
}

/// The household with a layout for the stories, written in its lines after the screen's name.
fn stories_laid_out(layout: &str) -> String {
    household_with(
        "    name: Stories\n",
        &format!("    name: Stories\n    layout:\n{layout}"),
    )
}

#[test]
fn a_screen_may_have_a_fixed_layout_with_a_variant_per_grid() {
    use jukelet_domain::layout::{Cell, Grid, Position};
    use jukelet_domain::screen::{Layout, Variant};

    let document = stories_laid_out(
        "      mode: fixed\n      variants:\n        \"3x2\": { clock: [1, 1], again: [2, 3] }\n        \
         4x1:\n          bookworm: [1, 4]\n",
    );
    let config = parse(&document, "home.yaml").unwrap();
    let stories = &config.screens[&key("stories")];
    let at = |row, column| Position { row, column };
    assert_eq!(
        stories.layout(),
        &Layout::Fixed(vec![
            Variant {
                grid: Grid::new(2, 3).unwrap(),
                positions: [("again", at(1, 2)), ("clock", at(0, 0))]
                    .map(|(placement, position)| (placement.parse().unwrap(), position))
                    .into(),
            },
            Variant {
                grid: Grid::new(1, 4).unwrap(),
                positions: [("bookworm".parse().unwrap(), at(0, 3))].into(),
            },
        ])
    );
    // Counted from 1 in the document and from 0 in the model: the clock is at the top left of a 3x2 grid.
    let labels: Vec<&str> = stories
        .page(Grid::new(2, 3).unwrap(), 0)
        .cells
        .iter()
        .map(|cell| match cell {
            Cell::Entry(index) => stories.placements()[*index].key.as_str(),
            _ => "",
        })
        .collect();
    assert_eq!(
        labels,
        ["clock", "fireman-sam", "bookworm", "", "", "again"]
    );

    // An automatic layout may be written out, and is what a screen without a layout has.
    let automatic = stories_laid_out("      mode: automatic\n");
    let config = parse(&automatic, "home.yaml").unwrap();
    assert_eq!(config.screens[&key("stories")].layout(), &Layout::Automatic);
    assert_eq!(config.screens[&key("music")].layout(), &Layout::Automatic);
}

#[test]
fn a_variant_says_only_what_it_can_mean_and_every_mistake_is_reported_with_its_line() {
    let document = stories_laid_out(
        "      mode: fixed\n      variants:\n        \
         3x1: { clock: [1, 1], again: [1, 2] }\n        \
         3x2:\n          again: [1, 1]\n          bookworm: [0, 2]\n          clock: [1, 1]\n          \
         fireman-sam: [3, 1]\n          nobody: [1, 2]\n        \
         5x3: { clock: [1, 6] }\n        \
         8by4: {}\n",
    );
    assert_eq!(
        problems(&document),
        [
            "home.yaml:29:9: screens.stories.layout.variants.3x1: the variant leaves 1 of its 3 keys free, and \
             the 2 placements it does not position need more than that; it has to leave two keys free for \
             turning the pages",
            "home.yaml:32:11: screens.stories.layout.variants.3x2.bookworm: a key is written as [row, column], \
             both counted from 1; found [0, 2]",
            "home.yaml:33:11: screens.stories.layout.variants.3x2.clock: the key at row 1, column 1 is given to \
             'again' already; a key shows one placement",
            "home.yaml:34:11: screens.stories.layout.variants.3x2.fireman-sam: row 3 is outside the grid 3x2, \
             which has 2 rows",
            "home.yaml:35:11: screens.stories.layout.variants.3x2.nobody: the screen has no placement 'nobody'",
            "home.yaml:36:16: screens.stories.layout.variants.5x3.clock: column 6 is outside the grid 5x3, which \
             has 5 columns",
            "home.yaml:37:9: screens.stories.layout.variants.8by4: a variant is named after its grid, as its \
             columns and rows, such as '8x4' or '3x2'; found '8by4'",
        ]
    );
}

#[test]
fn a_fixed_layout_has_a_variant_and_an_automatic_one_keeps_its_unused() {
    use jukelet_domain::screen::Layout;

    // Variants under an automatic layout are kept and not used, so that one value in a higher layer can turn a
    // fixed layout back to automatic; they are still checked.
    let unused = stories_laid_out("      variants: { 3x2: { clock: [1, 1] } }\n");
    let config = parse(&unused, "home.yaml").unwrap();
    assert_eq!(config.screens[&key("stories")].layout(), &Layout::Automatic);
    assert_eq!(
        problems(&stories_laid_out(
            "      mode: automatic\n      variants: { 3x2: { clock: [1, 4] } }\n"
        )),
        [
            "home.yaml:28:26: screens.stories.layout.variants.3x2.clock: column 4 is outside the grid 3x2, which \
          has 3 columns"
        ]
    );
    let none = "home.yaml:26:5: screens.stories.layout: a fixed layout has a variant for at least one grid, such \
                as '8x4'";
    assert_eq!(problems(&stories_laid_out("      mode: fixed\n")), [none]);
    assert_eq!(
        problems(&stories_laid_out("      mode: fixed\n      variants: {}\n")),
        [none]
    );

    // Of the rules for a new placement only `end` is built (F-SCR-4), which is also what holds without it.
    parse(&stories_laid_out("      new-placement: end\n"), "home.yaml").unwrap();

    // What the schema draft says of layouts and is not built is refused, as is a position that is no pair.
    for (layout, expected) in [
        (
            "      sort: alphabetical\n",
            "screens.stories.layout.sort: unknown field `sort`",
        ),
        (
            "      mode: grid\n",
            "screens.stories.layout.mode: unknown variant `grid`",
        ),
        (
            "      new-placement: alphabetical\n",
            "screens.stories.layout.new-placement: unknown variant `alphabetical`",
        ),
        (
            "      new-placement: first-free\n",
            "screens.stories.layout.new-placement: unknown variant `first-free`",
        ),
        (
            "      mode: fixed\n      variants: { 3x2: { clock: [1, 1, 1] } }\n",
            "screens.stories.layout.variants.3x2.clock: invalid length 3",
        ),
    ] {
        let found = problems(&stories_laid_out(layout));
        assert!(
            found.len() == 1 && found[0].contains(expected),
            "{layout:?}: {found:?}"
        );
    }
}

/// The household with a template section and a household template, written after its screens.
fn with_templates(templates: &str) -> String {
    format!("{HOUSEHOLD}{templates}")
}

/// The keys of a screen's slots and where they are, as the model has them.
fn slots_of(config: &jukelet_core::config::Config, screen: &str) -> Vec<String> {
    config.screens[&key(screen)]
        .slots()
        .iter()
        .map(|slot| format!("{} {}", slot.key, slot.anchor))
        .collect()
}

const NAVIGATION: &str = "\
household:
  layout-template: navigation
templates:
  navigation:
    slots:
      back: { anchor: top-left, action: nav.back }
      home: { anchor: \"row 1, last\", action: nav.home }
      earlier: { anchor: \"row -1, column -2\", action: nav.previous-page }
      later: { anchor: bottom-right, action: nav.next-page }
  sparse:
    slots:
      back: { anchor: bottom-left, action: nav.back }
";

#[test]
fn screens_inherit_the_household_template_and_may_choose_another_drop_slots_or_opt_out() {
    use jukelet_domain::layout::Direction;
    use jukelet_domain::screen::{Action, SlotContent};

    let config = parse(&with_templates(NAVIGATION), "home.yaml").unwrap();
    // In the order of the slots' keys, which is the order in which slots on one key of a small grid give way.
    assert_eq!(
        slots_of(&config, "stories"),
        [
            "back top-left",
            "earlier row -1, column -2",
            "home top-right",
            "later bottom-right"
        ]
    );
    let stories = &config.screens[&key("stories")];
    assert_eq!(
        stories
            .slots()
            .iter()
            .map(|slot| slot.content)
            .collect::<Vec<_>>(),
        [
            SlotContent::Action(Action::Back),
            SlotContent::Paging(Direction::Previous),
            SlotContent::Action(Action::Home),
            SlotContent::Paging(Direction::Next),
        ]
    );
    assert_eq!(slots_of(&config, "music").len(), 4);

    // A screen chooses another template, drops slots of its own, or has none.
    let chosen = with_templates(NAVIGATION).replacen(
        "    name: Music\n",
        "    name: Music\n    template: sparse\n",
        1,
    );
    let config = parse(&chosen, "home.yaml").unwrap();
    assert_eq!(slots_of(&config, "music"), ["back bottom-left"]);
    let dropped = with_templates(NAVIGATION).replacen(
        "    name: Music\n",
        "    name: Music\n    slots: { home: false, earlier: false, back: true }\n",
        1,
    );
    let config = parse(&dropped, "home.yaml").unwrap();
    assert_eq!(
        slots_of(&config, "music"),
        ["back top-left", "later bottom-right"]
    );
    let none = with_templates(NAVIGATION).replacen(
        "    name: Music\n",
        "    name: Music\n    template: false\n    slots: { home: false }\n",
        1,
    );
    let config = parse(&none, "home.yaml").unwrap();
    assert_eq!(slots_of(&config, "music"), [] as [&str; 0]);
    assert_eq!(slots_of(&config, "stories").len(), 4);

    // Without a household template a screen has slots only if it names a template.
    let unused =
        with_templates(&NAVIGATION.replace("household:\n  layout-template: navigation\n", ""));
    let config = parse(&unused, "home.yaml").unwrap();
    assert_eq!(slots_of(&config, "stories"), [] as [&str; 0]);
}

#[test]
fn a_template_says_only_what_it_can_mean_and_every_mistake_is_reported_with_its_line() {
    let document = with_templates(
        "\
household:
  layout-template: nowhere
templates:
  wrong:
    slots:
      a: { anchor: top-middle, action: nav.back }
      b: { anchor: dial 1, action: nav.home }
      c: { anchor: \"row 0, last\", action: nav.home }
      d: { anchor: top-left, action: nav.back }
      e: { anchor: \"row 1, column 1\", action: nav.home }
      f: { anchor: bottom-left, action: nav.next-page }
      g: { anchor: bottom-right, action: nav.next-page }
",
    )
    .replacen(
        "    name: Music\n",
        "    name: Music\n    template: elsewhere\n    slots: { bakc: false }\n",
        1,
    );
    let anchor = "an anchor is a corner, such as 'top-left' or 'bottom-right', or a row and a column, such as \
                  'row 1, last' or 'row -1, column -3', counted from 1 and from the end when negative";
    assert_eq!(
        problems(&document),
        [
            format!("home.yaml:50:20: templates.wrong.slots.a.anchor: {anchor}; found 'top-middle'"),
            "home.yaml:51:20: templates.wrong.slots.b.anchor: slots on dials are not supported yet: no surface \
             has dials so far; an anchor is a key of the grid; found 'dial 1'"
                .into(),
            format!("home.yaml:52:20: templates.wrong.slots.c.anchor: {anchor}; found 'row 0, last'"),
            "home.yaml:54:20: templates.wrong.slots.e.anchor: the slot 'd' is at top-left already; a key holds \
             one slot"
                .into(),
            "home.yaml:56:42: templates.wrong.slots.g.action: the slot 'f' is the key to the next page already; \
             a template has one"
                .into(),
            "home.yaml:46:20: household.layout-template: there is no template 'nowhere'".into(),
            "home.yaml:43:15: screens.music.template: there is no template 'elsewhere'".into(),
            "home.yaml:44:20: screens.music.slots.bakc: no template has a slot 'bakc'".into(),
        ]
    );

    // What the schema draft says of templates and slots and is not built is refused, and so is `true` for a
    // screen's template, which names none.
    for (old, new, expected) in [
        (
            "nav.next-page }",
            "say.tile-name }",
            "templates.navigation.slots.later.action: unknown variant `say.tile-name`",
        ),
        (
            "nav.next-page }",
            "nav.next-page, with: { by: 5 } }",
            "templates.navigation.slots.later.with: only the actions `volume.step` and `playback.play-pause` take `with`",
        ),
        (
            "    name: Music\n",
            "    name: Music\n    template: true\n",
            "screens.music.template: invalid value: boolean `true`, expected the key of a template, or false for \
             none",
        ),
        (
            "    name: Music\n",
            "    name: Music\n    template: Sparse\n",
            "screens.music.template: ",
        ),
        (
            "  family:\n    name: Rodzina\n",
            "  family:\n    name: Rodzina\n    layout-template: true\n",
            "profiles.family.layout-template: invalid value: boolean `true`, expected the key of a template, or false \
             for none",
        ),
        (
            "household:\n",
            "household:\n  name: Home\n",
            "household.name: unknown field `name`",
        ),
    ] {
        let document = with_templates(NAVIGATION);
        assert!(document.contains(old), "{old:?}");
        let found = problems(&document.replacen(old, new, 1));
        assert!(
            found.len() == 1 && found[0].contains(expected),
            "{new:?}: {found:?}"
        );
    }
}

#[test]
fn a_variant_leaves_the_keys_of_the_slots_to_them_and_room_beside_them() {
    // On a 3 × 2 grid "back" is at the top left and "home" at the top right; the paging slots are the last two
    // keys of the bottom row.
    let laid_out = |variants: &str| {
        let document = stories_laid_out(&format!("      mode: fixed\n      variants:\n{variants}"));
        with_templates(NAVIGATION).replacen(HOUSEHOLD, &document, 1)
    };
    assert_eq!(
        problems(&laid_out(
            "        3x2: { clock: [1, 1], again: [1, 3], bookworm: [2, 2] }\n"
        )),
        [
            "home.yaml:29:31: screens.stories.layout.variants.3x2.again: the key at row 1, column 3 is the slot \
             'home' of the template 'navigation' on this grid; give the placement another key, or drop the slot \
             on this screen with `slots: { home: false }`",
            "home.yaml:29:46: screens.stories.layout.variants.3x2.bookworm: the key at row 2, column 2 is the \
             slot 'earlier' of the template 'navigation' on this grid; give the placement another key, or drop \
             the slot on this screen with `slots: { earlier: false }`",
            "home.yaml:29:16: screens.stories.layout.variants.3x2.clock: the key at row 1, column 1 is the slot \
             'back' of the template 'navigation' on this grid; give the placement another key, or drop the slot \
             on this screen with `slots: { back: false }`",
        ]
    );
    // Four placements on a 4 × 1 grid: "back" and "home" leave two keys, too few for paging keys and a placement.
    // On a 5 × 1 grid they leave three, and the variant takes two of them; the paging keys need two.
    assert_eq!(
        problems(&laid_out(
            "        4x1: { clock: [1, 2] }\n        5x1: { clock: [1, 2], again: [1, 3] }\n"
        )),
        [
            "home.yaml:29:9: screens.stories.layout.variants.4x1: the slots of the template 'navigation' leave 2 \
             of the 4 keys of this grid, which the 3 placements the variant does not position need for paging keys \
             and for themselves; drop slots on this screen, or remove the variant",
            "home.yaml:30:9: screens.stories.layout.variants.5x1: the variant leaves 1 of its 5 keys free beside \
             the 2 slots of the template 'navigation', and the 2 placements it does not position need more than \
             that; it has to leave two keys free for turning the pages",
        ]
    );
    // The same variants are good where the screen drops the slots, or has no template; and an automatic layout's
    // unused variants are not checked against the template.
    let dropping = laid_out("        3x2: { clock: [1, 1], again: [1, 3], bookworm: [2, 2] }\n")
        .replacen(
            "    name: Stories\n",
            "    name: Stories\n    slots: { back: false, home: false, earlier: false }\n",
            1,
        );
    parse(&dropping, "home.yaml").expect("the slots are dropped");
    let opted_out = laid_out("        4x1: { clock: [1, 2] }\n").replacen(
        "    name: Stories\n",
        "    name: Stories\n    template: false\n",
        1,
    );
    parse(&opted_out, "home.yaml").expect("the screen has no template");
    let unused =
        laid_out("        3x2: { clock: [1, 1] }\n").replacen("mode: fixed", "mode: automatic", 1);
    parse(&unused, "home.yaml").expect("the variant is not used");
}

#[test]
fn a_slot_that_holds_its_key_has_it_before_a_paging_slot_on_a_variants_grid() {
    // On one row the top left and the bottom left are one key; "back" has it, although the paging slot sorts first.
    let document = format!(
        "{}{}",
        stories_laid_out("      mode: fixed\n      variants:\n        6x1: { clock: [1, 1] }\n"),
        "household: { layout-template: row }\ntemplates:\n  row:\n    slots:\n      \
         aa: { anchor: bottom-left, action: nav.previous-page }\n      \
         back: { anchor: top-left, action: nav.back }\n"
    );
    let found = problems(&document);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("variants.6x1.clock: the key at row 1, column 1 is the slot 'back'"),
        "{found:?}"
    );
}

#[test]
fn two_slots_that_hold_one_key_of_a_variants_grid_are_refused() {
    // "home" three keys from the right is the top left of a 3 × 2 Mini, where "back" is.
    let template = "household: { layout-template: crowded }\ntemplates:\n  crowded:\n    slots:\n      \
                    back: { anchor: top-left, action: nav.back }\n      \
                    home: { anchor: \"row 1, column -3\", action: nav.home }\n";
    let fixed = format!(
        "{}{template}",
        stories_laid_out("      mode: fixed\n      variants:\n        3x2: { clock: [2, 3] }\n")
    );
    assert_eq!(
        problems(&fixed),
        [
            "home.yaml:29:9: screens.stories.layout.variants.3x2: on this grid the slots 'back' and 'home' of the \
             template 'crowded' are both at row 1, column 1, and 'home' would not be shown; move one of them, or \
             drop one on this screen with `slots: { home: false }`"
        ]
    );
    // On a grid without a variant validation cannot see it; neither does an automatic layout's unused variant
    // count, and a screen that drops one of the two is good.
    parse(
        &fixed.replacen("mode: fixed", "mode: automatic", 1),
        "home.yaml",
    )
    .expect("not used");
    let dropped = fixed.replacen(
        "    name: Stories\n",
        "    name: Stories\n    slots: { home: false }\n",
        1,
    );
    parse(&dropped, "home.yaml").expect("one slot is dropped");
}

#[test]
fn a_refused_template_says_what_it_found() {
    // A screen's template that is no key is quoted, as every other key is.
    let empty = with_templates(NAVIGATION).replacen(
        "    name: Music\n",
        "    name: Music\n    template: ''\n",
        1,
    );
    let found = problems(&empty);
    assert!(
        found.len() == 1 && found[0].contains("screens.music.template: '': "),
        "{found:?}"
    );
    let upper = empty.replacen("template: ''", "template: Sparse", 1);
    let found = problems(&upper);
    assert!(
        found.len() == 1 && found[0].contains("screens.music.template: 'Sparse': "),
        "{found:?}"
    );

    // A variant that leaves too little room on a grid where the template holds no key, only paging slots, is told
    // so without counting slots that hold nothing there.
    let paging_only = format!(
        "{}household: {{ layout-template: paging }}\ntemplates:\n  paging:\n    slots:\n      \
         later: {{ anchor: bottom-right, action: nav.next-page }}\n",
        stories_laid_out(
            "      mode: fixed\n      variants:\n        3x1: { clock: [1, 1], again: [1, 2] }\n"
        )
    );
    assert_eq!(
        problems(&paging_only),
        [
            "home.yaml:29:9: screens.stories.layout.variants.3x1: the variant leaves 1 of its 3 keys free, and \
             the 2 placements it does not position need more than that; it has to leave two keys free for turning \
             the pages"
        ]
    );
}

/// An icon is an emoji, a picture file relative to the folder of the configuration, or both, the emoji standing in
/// for the picture while it cannot be had (F-TILE-1).
#[test]
fn an_icon_is_an_emoji_a_picture_file_or_both() {
    use jukelet_domain::tile::ImageRef;

    let icon_of = |icon: &str| {
        let document = household_with("icon: { emoji: \"📖\" }", icon);
        let config = parse(&document, "home.yaml").unwrap();
        config.screens[&key("stories")].placements()[1].icon.clone()
    };
    assert_eq!(
        icon_of("icon: { file: tiles/Bookworm.JPEG }"),
        Some(Icon::Picture {
            image: ImageRef::File("tiles/Bookworm.JPEG".into()),
            instead: None,
            as_given: false,
        })
    );
    assert_eq!(
        icon_of("icon: { file: bookworm.png, emoji: \"📖\" }"),
        Some(Icon::Picture {
            image: ImageRef::File("bookworm.png".into()),
            instead: Some("📖".into()),
            as_given: false,
        })
    );
    assert_eq!(
        icon_of("icon: { emoji: \"📖\" }"),
        Some(Icon::Emoji("📖".into()))
    );
    // One file is one picture however it is written, and is read once (found by the review of B4).
    for written in ["./tiles/a.png", "././tiles/a.png", "tiles/./a.png"] {
        assert_eq!(
            icon_of(&format!("icon: {{ file: \"{written}\" }}")),
            Some(Icon::Picture {
                image: ImageRef::File("tiles/a.png".into()),
                instead: None,
                as_given: false,
            }),
            "{written}"
        );
    }
}

/// A path that would lead out of the folder of the configuration, a remote address, and a file of a kind that is not
/// read are refused at the line that writes them, all at once.
#[test]
fn a_picture_file_that_cannot_be_one_is_refused_with_its_line() {
    let cases = [
        ("../secret.png", "stays inside it"),
        ("tiles/../../secret.png", "stays inside it"),
        (
            "/etc/picture.png",
            "relative to the folder of the configuration",
        ),
        (
            "C:/pictures/a.png",
            "relative to the folder of the configuration",
        ),
        (
            "tiles\\\\a.png",
            "relative to the folder of the configuration",
        ),
        ("tiles//a.png", "no empty folder names"),
        (
            "https://example.org/a.png",
            "remote addresses are not read yet",
        ),
        ("tiles/a.svg", "SVG pictures are not read yet"),
        ("tiles/a.gif", "a PNG or JPEG picture"),
        ("tiles/a", "a PNG or JPEG picture"),
    ];
    for (path, reason) in cases {
        let document = household_with(
            "icon: { emoji: \"📖\" }",
            &format!("icon: {{ file: \"{path}\" }}"),
        );
        let found = problems(&document);
        assert_eq!(found.len(), 1, "{path}: {found:?}");
        assert!(
            found[0]
                .starts_with("home.yaml:31:23: screens.stories.placements.bookworm.icon.file: ")
                && found[0].contains(reason),
            "{path}: {found:?}"
        );
    }
    let empty = problems(&household_with("icon: { emoji: \"📖\" }", "icon: {}"));
    assert_eq!(
        empty,
        [
            "home.yaml:31:9: screens.stories.placements.bookworm.icon: an icon has an emoji, a file, or both"
        ]
    );
}

/// The now-playing widget (F-ACT-6) is written as the widget of a slot, or of a placement, whose label and icon it
/// shows while nothing plays. A slot has an action or a widget, a placement at most one thing; each mistake is
/// reported with its line.
#[test]
fn a_widget_is_written_in_a_slot_or_as_a_placement() {
    use jukelet_domain::screen::{SlotContent, Target};
    use jukelet_domain::tile::Widget;

    let document = with_templates(
        "\
templates:
  player:
    slots:
      now: { anchor: bottom-right, widget: now-playing }
",
    )
    .replacen(
        "    name: Music\n",
        "    name: Music\n    template: player\n    placements:\n      \
         playing: { widget: now-playing, label: Cisza, icon: { emoji: \"🎵\" } }\n",
        1,
    );
    let config = parse(&document, "home.yaml").unwrap();
    let music = &config.screens[&key("music")];
    assert_eq!(
        music.slots()[0].content,
        SlotContent::Widget(Widget::NowPlaying)
    );
    let playing = &music.placements()[0];
    assert_eq!(playing.target, Some(Target::Widget(Widget::NowPlaying)));
    assert_eq!(
        (playing.label.as_str(), &playing.icon),
        ("Cisza", &Some(Icon::Emoji("🎵".into())))
    );

    let wrong = with_templates(
        "\
templates:
  wrong:
    slots:
      both: { anchor: top-left, action: nav.back, widget: now-playing }
      neither: { anchor: top-right }
",
    )
    .replacen(
        "      again:\n        order: 30\n",
        "      again:\n        order: 30\n        widget: now-playing\n",
        1,
    );
    assert_eq!(
        problems(&wrong),
        [
            "home.yaml:47:7: templates.wrong.slots.both: a slot has an action or a widget, not both",
            "home.yaml:48:7: templates.wrong.slots.neither: a slot has an action or a widget",
            "home.yaml:35:7: screens.stories.placements.again: a placement has an item, a collection, a screen, a \
             series, the entries of a series, a node to explore, an action or a widget, not several",
        ]
    );

    // The other widgets of F-ACT-6 are not built, and are refused.
    let clock = household_with(
        "        label: \"Która godzina?\"\n",
        "        label: \"Która godzina?\"\n        widget: clock\n",
    );
    let found = problems(&clock);
    assert!(
        found[0].starts_with(
            "home.yaml:41:17: screens.stories.placements.clock.widget: unknown variant `clock`, expected \
             `now-playing`"
        ),
        "{found:?}"
    );
}

#[test]
fn the_household_says_when_an_item_is_finished() {
    use jukelet_core::progress::FinishedRule;
    let with = |rule: &str| format!("{HOUSEHOLD}household: {{ finished-rule: {rule} }}\n");
    assert_eq!(
        parse(HOUSEHOLD, "home.yaml").unwrap().finished_rule,
        FinishedRule::ListenedShare { permille: 900 }
    );
    assert_eq!(
        parse(&with("{ listened-share: 0.95 }"), "home.yaml")
            .unwrap()
            .finished_rule,
        FinishedRule::ListenedShare { permille: 950 }
    );
    assert_eq!(
        parse(&with("{ remaining: 30s }"), "home.yaml")
            .unwrap()
            .finished_rule,
        FinishedRule::Remaining { ms: 30_000 }
    );
    let cases = [
        (
            "{ listened-share: 1.5 }",
            "household.finished-rule.listened-share: a share is from 0.001 to 1",
        ),
        (
            "{ remaining: soon }",
            "household.finished-rule.remaining: a time is a whole number",
        ),
        (
            "{ listened-share: 0.0001 }",
            "household.finished-rule.listened-share: a share is from 0.001 to 1",
        ),
        (
            "{ listened-share: 0.9, remaining: 30s }",
            "household.finished-rule: a rule has exactly one of 'listened-share' and 'remaining'",
        ),
        ("{}", "household.finished-rule: a rule has exactly one of"),
    ];
    for (rule, expected) in cases {
        let reported = problems(&with(rule));
        assert!(
            reported.iter().any(|problem| problem.contains(expected)),
            "{rule}: {reported:?}"
        );
    }
}

#[test]
fn the_key_of_favourites_is_written_in_a_slot_or_as_a_placement_and_takes_no_icon_or_with() {
    use jukelet_domain::screen::{Action, SlotContent, Target};

    let document = with_templates(
        "\
templates:
  player:
    slots:
      heart: { anchor: bottom-right, action: favourite.toggle }
",
    )
    .replacen(
        "    name: Music\n",
        "    name: Music\n    template: player\n    placements:\n      \
         heart: { action: favourite.toggle, label: Lubię }\n",
        1,
    );
    let config = parse(&document, "home.yaml").unwrap();
    let music = &config.screens[&key("music")];
    assert_eq!(
        music.slots()[0].content,
        SlotContent::Action(Action::Favourite)
    );
    let heart = &music.placements()[0];
    assert_eq!(heart.target, Some(Target::Action(Action::Favourite)));
    assert_eq!(heart.label, "Lubię");

    let wrong = household_with(
        "        label: \"Która godzina?\"\n",
        "        label: \"Która godzina?\"\n        action: favourite.toggle\n        \
         icon: { emoji: \"💖\" }\n        with: { by: 1 }\n",
    );
    assert_eq!(
        problems(&wrong),
        [
            "home.yaml:43:9: screens.stories.placements.clock.with: only the actions `volume.step`, \
             `volume.set`, `playback.play-pause`, `profile.switch` and `say.left` take `with`",
            "home.yaml:42:9: screens.stories.placements.clock.icon: the key of `favourite.toggle` shows whether what \
             plays is a favourite, and takes no icon",
        ]
    );
}

#[test]
fn a_slot_gives_its_key_a_label_and_an_icon_as_a_placement_does() {
    use jukelet_domain::tile::ImageRef;

    let document = with_templates(
        "\
household:
  layout-template: deck
templates:
  deck:
    slots:
      oops: { anchor: \"row 1, column -2\", action: playback.oops, icon: { emoji: \"🙊\" } }
      what: { anchor: top-left, action: say.now-playing, label: \"Co gra?\" }
      now: { anchor: bottom-right, widget: now-playing, label: Cisza, icon: { emoji: \"🎵\", file: cisza.png } }
      pause: { anchor: bottom-left, action: playback.play-pause, label: Pauza }
      back: { anchor: top-right, action: nav.back }
",
    );
    let config = parse(&document, "home.yaml").unwrap();
    let looks: Vec<(String, &str, Option<Icon>)> = (config.screens[&key("stories")].slots().iter())
        .map(|slot| (slot.key.to_string(), slot.label.as_str(), slot.icon.clone()))
        .collect();
    let cisza = Icon::Picture {
        image: ImageRef::File("cisza.png".into()),
        instead: Some("🎵".into()),
        as_given: false,
    };
    assert_eq!(
        looks,
        [
            ("back".into(), "", None),
            ("now".into(), "Cisza", Some(cisza)),
            ("oops".into(), "", Some(Icon::Emoji("🙊".into()))),
            ("pause".into(), "Pauza", None),
            ("what".into(), "Co gra?", None),
        ]
    );
    // The picture of a slot is one the node reads and watches, as a placement's is.
    assert!(
        jukelet_host::pictures::in_config(&config).contains(&ImageRef::File("cisza.png".into()))
    );

    // Where a placement refuses an icon, so does a slot; a paging key takes neither; an icon is read as a placement's.
    let wrong = with_templates(
        "\
templates:
  wrong:
    slots:
      pause: { anchor: top-left, action: playback.play-pause, icon: { emoji: \"⏯\" } }
      heart: { anchor: top-right, action: favourite.toggle, icon: { emoji: \"💖\" } }
      later: { anchor: bottom-right, action: nav.next-page, label: Dalej, icon: { emoji: \"👉\" } }
      blank: { anchor: bottom-left, action: playback.oops, icon: {} }
      far: { anchor: \"row 2, column 2\", action: nav.home, icon: { file: ../home.png } }
",
    );
    assert_eq!(
        problems(&wrong),
        [
            "home.yaml:49:60: templates.wrong.slots.blank.icon: an icon has an emoji, a file, or both",
            "home.yaml:50:73: templates.wrong.slots.far.icon.file: a picture file is named by its path relative to \
             the folder of the configuration, with `/` between folders, and stays inside it: no `..` and no empty \
             folder names",
            "home.yaml:47:61: templates.wrong.slots.heart.icon: the key of `favourite.toggle` shows whether what \
             plays is a favourite, and takes no icon",
            "home.yaml:48:68: templates.wrong.slots.later.label: a key to the next or the previous page shows its \
             arrow and takes no label",
            "home.yaml:48:75: templates.wrong.slots.later.icon: a key to the next or the previous page shows its \
             arrow and takes no icon",
            "home.yaml:46:63: templates.wrong.slots.pause.icon: the key of `playback.play-pause` shows what a press \
             does, and takes no icon",
        ]
    );
    // A field a slot does not have is still refused, naming those it has.
    let odd = with_templates(
        "\
templates:
  odd:
    slots:
      home: { anchor: top-left, action: nav.home, colour: red }
",
    );
    assert_eq!(
        problems(&odd),
        [
            "home.yaml:46:51: templates.odd.slots.home.colour: unknown field `colour`, expected one of `anchor`, \
             `action`, `with`, `widget`, `label`, `icon`, `gestures`"
        ]
    );
}

#[test]
fn a_source_has_ten_requests_a_second_unless_it_says_how_many() {
    let config = parse(HOUSEHOLD, "home.yaml").expect("the document is valid");
    assert_eq!(config.sources[&key("files")].requests_per_second.get(), 10);
    let limited = household_with(
        "    plugin: local-files\n",
        "    plugin: local-files\n    requests-per-second: 3\n",
    );
    let config = parse(&limited, "home.yaml").expect("the document is valid");
    assert_eq!(config.sources[&key("files")].requests_per_second.get(), 3);
    let none = problems(&household_with(
        "    plugin: local-files\n",
        "    plugin: local-files\n    requests-per-second: 0\n",
    ));
    assert!(
        none[0].contains("sources.files.requests-per-second"),
        "{none:?}"
    );
}

#[test]
fn a_profile_speaks_its_own_language_or_the_households() {
    let languages = |household: &str, mia: &str| {
        let document = with_selectable("[family, mia]").replacen(
            "    volume: { max: 30 }\n",
            &format!("    volume: {{ max: 30 }}\n{mia}"),
            1,
        );
        format!("{document}\n{household}")
    };
    let language = |document: &str, profile: &str| {
        let config = parse(document, "home.yaml").unwrap();
        let profile = config.stations[0].profiles.get(&key(profile)).unwrap();
        profile.language.clone()
    };
    let both = languages("household: { language: pl }\n", "    language: en-GB\n");
    assert_eq!(language(&both, "mia").as_deref(), Some("en-GB"));
    assert_eq!(language(&both, "family").as_deref(), Some("pl"));
    let neither = languages("", "");
    assert_eq!(language(&neither, "family"), None);
    // A language the alphabets do not know is no problem: it searches with the Latin letters (D120).
    assert_eq!(
        language(&languages("household: { language: tlh }\n", ""), "mia").as_deref(),
        Some("tlh")
    );
    for written in ["polish", "p", "pl_PL", "pl-", "1x"] {
        let reported = problems(&languages("", &format!("    language: \"{written}\"\n")));
        assert!(
            reported.iter().any(|problem| problem.contains(
                "profiles.mia.language: a language is a language tag, as 'pl' or 'en-GB'"
            )),
            "{written}: {reported:?}"
        );
    }
    let reported = problems(&languages("household: { language: \"en GB\" }\n", ""));
    assert!(
        reported[0].contains("household.language: a language is a language tag"),
        "{reported:?}"
    );
}

#[test]
fn a_profile_may_pin_from_exploration_only_where_the_document_says_so() {
    let mia = |exploration: &str| {
        with_selectable("[family, mia]").replacen(
            "    volume: { max: 30 }\n",
            &format!("    volume: {{ max: 30 }}\n{exploration}"),
            1,
        )
    };
    let pins = |document: &str| {
        let config = parse(document, "home.yaml").unwrap();
        (config.stations[0].profiles.selectable().iter())
            .find(|profile| profile.key == key("mia"))
            .expect("the station offers the profile")
            .pin_items
    };
    assert!(!pins(&mia("")));
    assert!(!pins(&mia("    exploration: {}\n")));
    assert!(!pins(&mia("    exploration: { pin-items: false }\n")));
    assert!(pins(&mia("    exploration: { pin-items: true }\n")));

    // The other keys the schema draft gives exploration are not built: they are refused, not ignored.
    let found = problems(&mia("    exploration: { enabled: true }\n"));
    assert!(
        found.len() == 1
            && found[0].contains("profiles.mia.exploration.enabled: unknown field `enabled`"),
        "{found:?}"
    );
}
