//! Rules on a node (ADR 0009, row B1 of 0.3, D96): `rules.explain` answers with what the household's rules say now
//! for a profile on a station, and whether an item would be refused and by which rule.

mod common;

use common::*;
use jukelet_api::error::ErrorKind;
use jukelet_api::rules::{Explain, ItemVerdict, Restriction};
use jukelet_api::station::SwitchProfile;
use jukelet_domain::id::ConfigKey;
use jukelet_host::caller::Caller;
use serde_json::json;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

/// The household of the tests with the kid, who can be chosen, a ceiling of the station, and a rule that denies the
/// kid the episode of Strażak Sam.
fn household_with_rules() -> Household {
    let document = HOUSEHOLD.replace(
        "    default-profile: family\n",
        "    default-profile: family\n    selectable-profiles: [family, kid]\n",
    ) + r#"
rules:
  quiet-hall:
    scope: { station: demo }
    then:
      - restrict: { volume.max: 40 }
  kid-no-sam:
    scope: { profile: kid }
    then:
      - restrict: { play: deny, items: [ { source: catalogue, path: sam/1 } ] }
        feedback: { badge: limit }
"#;
    let document = document.replace(
        "  family: { name: Rodzina, home: stories }\n",
        "  family: { name: Rodzina, home: stories }\n  kid: { name: Kid, home: stories }\n",
    );
    household(&document)
}

fn explain() -> Explain {
    Explain {
        station: None,
        profile: None,
        item: None,
    }
}

#[test]
fn explain_gives_what_applies_now_and_the_ceiling() {
    let home = household_with_rules();
    let explained = home
        .node
        .explain_rules(&Caller::local(), &explain())
        .unwrap();
    assert_eq!(explained.station, key("demo"));
    assert_eq!(explained.profile, key("family"));
    assert_eq!(
        explained.restrictions,
        [Restriction {
            rule: key("quiet-hall"),
            key: "volume.max".into(),
            value: json!(40),
            badge: "max".into(),
        }]
    );
    assert_eq!(explained.volume_ceiling, 40);
    assert_eq!(explained.volume_ceiling_rule, Some(key("quiet-hall")));
    assert_eq!(explained.item, None);
}

#[test]
fn explain_says_which_rule_denies_an_item_for_the_profile_asked_about_or_active() {
    let mut home = household_with_rules();
    let sam = item("sam/1");
    // For the family, nothing denies the episode.
    let family = Explain {
        item: Some(sam),
        ..explain()
    };
    let verdict = home
        .node
        .explain_rules(&Caller::local(), &family)
        .unwrap()
        .item;
    assert_eq!(
        verdict,
        Some(ItemVerdict {
            item: sam,
            denied_by: None,
            badge: None,
        })
    );
    // For the kid, chosen in the query or active on the station, the kid's rule denies it.
    let kid = Explain {
        profile: Some(key("kid")),
        ..family
    };
    home.node
        .switch_profile(
            &Caller::local(),
            &SwitchProfile {
                station: key("demo"),
                profile: key("kid"),
            },
        )
        .unwrap();
    for query in [
        kid.clone(),
        Explain {
            profile: None,
            ..kid
        },
    ] {
        let explained = home.node.explain_rules(&Caller::local(), &query).unwrap();
        assert_eq!(explained.profile, key("kid"));
        assert_eq!(explained.restrictions.len(), 2);
        assert_eq!(
            explained
                .item
                .and_then(|item| item.denied_by.zip(item.badge)),
            Some((key("kid-no-sam"), "limit".into()))
        );
    }
}

/// D99: a rule on a folder denies what its source keeps inside it, though the node never listed the folder: the episode
/// is on a key of its own, and the catalogue says it is inside the folder of Strażak Sam.
#[test]
fn a_rule_on_a_folder_denies_what_the_source_keeps_in_it_unlisted() {
    let document = HOUSEHOLD.to_owned()
        + r#"
rules:
  no-sam:
    scope: household
    then:
      - restrict: { play: deny, items: [ { source: catalogue, path: sam } ] }
"#;
    let home = household(&document);
    let explained = (home.node)
        .explain_rules(
            &Caller::local(),
            &Explain {
                item: Some(item("sam/1")),
                ..explain()
            },
        )
        .unwrap();
    assert_eq!(
        explained.item.and_then(|item| item.denied_by),
        Some(key("no-sam"))
    );
}

#[test]
fn explain_refuses_what_the_node_does_not_know() {
    let home = household_with_rules();
    let reason = |query: &Explain| {
        let error = home
            .node
            .explain_rules(&Caller::local(), query)
            .unwrap_err();
        (error.kind, error.reason)
    };
    assert_eq!(
        reason(&Explain {
            station: Some(key("attic")),
            ..explain()
        }),
        (ErrorKind::Validation, Some("no-such-station".into()))
    );
    assert_eq!(
        reason(&Explain {
            profile: Some(key("nobody")),
            ..explain()
        }),
        (ErrorKind::Validation, Some("no-such-profile".into()))
    );
    assert_eq!(
        reason(&Explain {
            item: Some(item("never/listed")),
            ..explain()
        }),
        (ErrorKind::Validation, Some("no-such-item".into()))
    );
}

#[test]
fn explain_names_a_restriction_of_exploration() {
    let document = HOUSEHOLD.to_owned()
        + r#"
rules:
  no-sam-tree:
    scope: household
    then:
      - restrict: { explore: deny, nodes: [catalogue/sam] }
"#;
    let home = household(&document);
    let explained = home
        .node
        .explain_rules(&Caller::local(), &explain())
        .unwrap();
    assert_eq!(
        explained.restrictions,
        [Restriction {
            rule: key("no-sam-tree"),
            key: "explore".into(),
            value: json!("deny"),
            badge: "lock".into(),
        }]
    );
}

#[test]
fn explain_names_a_restriction_of_a_series_in_order() {
    let document = HOUSEHOLD.to_owned()
        + r#"
series:
  sam:
    name: Fireman Sam
    recipe: { from: { source: catalogue, path: sam } }
rules:
  sam-in-order:
    scope: household
    then:
      - restrict: { unlock: [sam] }
"#;
    let home = household(&document);
    let explained = home
        .node
        .explain_rules(&Caller::local(), &explain())
        .unwrap();
    assert_eq!(
        explained.restrictions,
        [Restriction {
            rule: key("sam-in-order"),
            key: "unlock".into(),
            value: json!(["sam"]),
            badge: "lock".into(),
        }]
    );
}
