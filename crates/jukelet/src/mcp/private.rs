//! What an assistant is not told of private profiles (F-PRF-3, C-04, threat model 4.8).
//!
//! The program asks the node as the machine's local caller, which may see every profile, so the node names a private
//! profile in its answers. An assistant is given only the profiles that a station offers, which no private profile
//! is: whatever else an answer names reads `private`, or is not given. A profile that no station offers is treated as
//! private whatever it is, so that what cannot be told apart is withheld rather than named.
//!
//! Each operation an assistant is offered has a [`Rule`] in [`RULES`], and an offered operation without one makes a
//! test fail and is answered with nothing, so that an operation added to the catalogue reaches no assistant before
//! someone decides what of a private profile it names.

use crate::status::Problem;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

/// What an answer says in place of a private profile, as a device does (C-04).
pub const PRIVATE: &str = "private";

/// Why a profile an assistant named is not asked about. It says the same of a private profile, of one that no station
/// offers and of one the household does not have, so that the answer does not tell which a key is.
pub const NOT_OFFERED: &str = "Not asked: an assistant is answered only about the profiles that a station offers, and \
                               no station offers this one.";

/// Why an answer is not given: it is about the station's active profile, which is private.
pub const ACTIVE_IS_PRIVATE: &str = "Not answered: the answer is about the station's active profile, which is a \
                                     private profile. An assistant is not told about a private profile.";

/// Why nothing is given where the node did not say which profiles its stations offer.
pub const OFFER_UNKNOWN: &str = "Not answered: the node did not say which profiles its stations offer, so nothing that \
                                 can name a profile is given to an assistant.";

/// Why an operation is not answered when no rule says what of a private profile it names.
pub const UNDECIDED: &str = "Not answered: this program does not know yet what this operation says of private \
                             profiles.";

/// How an operation can name a profile, and what of it an assistant is not told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// It names no profile but those a station offers; why.
    NamesNone(&'static str),
    /// It is about the profile its field `profile` names, or without it about the station's active one, which its
    /// answer names in `profile` where it names one. A profile that no station offers is not asked about, and an
    /// answer about one is not given.
    AboutProfile,
    /// `station.profile`: the station's active profile, which reads `private` if no station offers it.
    ActiveProfile,
    /// `playback.now-playing`: the owner of what an output plays. A session whose owner no station offers is said
    /// only to play or be paused, for `private`: not what it plays, which is the profile's (F-SES-6).
    Owner,
    /// `screen.users`: the profiles that use a screen, of which only those a station offers are named.
    Users,
    /// `station.blocked`: wrong PINs and locked switches, each for a profile, which reads `private` if no station
    /// offers it.
    Blocked,
}

/// The rule of each operation an assistant is offered.
pub const RULES: &[(&str, Rule)] = &[
    (
        "account.notices",
        Rule::NamesNone("accounts of sources, by the configuration's keys"),
    ),
    ("behaviour.explain", Rule::AboutProfile),
    ("history.list", Rule::AboutProfile),
    (
        "node.compatibility",
        Rule::NamesNone("outputs and the forms of items they play"),
    ),
    (
        "node.overview",
        Rule::NamesNone("surfaces, outputs, stations and sources"),
    ),
    ("playback.now-playing", Rule::Owner),
    ("profile.favourites", Rule::AboutProfile),
    ("rules.explain", Rule::AboutProfile),
    (
        "rules.log",
        Rule::NamesNone("what rules did, by the rules' keys and the stations"),
    ),
    ("screen.users", Rule::Users),
    ("series.entries", Rule::AboutProfile),
    ("source.search", Rule::AboutProfile),
    ("station.blocked", Rule::Blocked),
    (
        "station.mode",
        Rule::NamesNone("a station's mode, by the configuration's key"),
    ),
    ("station.profile", Rule::ActiveProfile),
    (
        "surface.screen",
        Rule::NamesNone(
            "what the surface shows, as a person at it sees it: `private` for a private profile, `another profile` \
             for the owner of its session, and the title of what plays, which the room hears too (threat model 4.8)",
        ),
    ),
    (
        "surface.press",
        Rule::NamesNone("a press answers nothing but that it was made"),
    ),
    (
        "playback.stop",
        Rule::NamesNone("a stop answers nothing but that it was made"),
    ),
    ("favourite.set", Rule::AboutProfile),
];

/// Which profiles the stations offer, and which of the profiles active on a station none offers.
#[derive(Debug, Default, PartialEq)]
pub struct Offer {
    /// The profiles that some station offers, which an assistant is told about.
    pub offered: BTreeSet<String>,
    /// The profiles active on a station that no station offers: private ones, in a configuration that is valid.
    pub unnamed: BTreeSet<String>,
}

/// The rule of an operation, if one is decided.
pub fn rule(operation: &str) -> Option<Rule> {
    (RULES.iter())
        .find(|(name, _)| *name == operation)
        .map(|(_, rule)| *rule)
}

/// Whether an operation needs to know which profiles the stations offer.
pub fn needs_offer(rule: Rule) -> bool {
    !matches!(rule, Rule::NamesNone(_))
}

/// Why the node is not asked at all: the arguments name a profile that no station offers.
pub fn before(rule: Rule, arguments: &Map<String, Value>, offer: &Offer) -> Option<&'static str> {
    match (rule, arguments.get("profile")) {
        (Rule::AboutProfile, Some(Value::String(profile))) if !offer.offered.contains(profile) => {
            Some(NOT_OFFERED)
        }
        // A profile that is not a text is the node's to refuse, as for any argument of the wrong type.
        _ => None,
    }
}

/// The node's answer as an assistant is given it, or why it is not given.
pub fn after(rule: Rule, mut answer: Value, offer: &Offer) -> Result<Value, &'static str> {
    let hidden = |profile: &Value| {
        profile
            .as_str()
            .is_some_and(|profile| !offer.offered.contains(profile))
    };
    match rule {
        Rule::NamesNone(_) => {}
        Rule::AboutProfile => {
            if hidden(&answer["profile"]) {
                return Err(ACTIVE_IS_PRIVATE);
            }
        }
        // Fields are changed only where they are, so that an answer keeps its shape.
        Rule::ActiveProfile => {
            if let Some(active) = answer.get_mut("active")
                && hidden(&active["key"])
            {
                *active = json!({ "key": PRIVATE, "name": PRIVATE });
            }
        }
        Rule::Owner => {
            if let Some(now) = answer.get_mut("now")
                && hidden(&now["owner"])
            {
                *now = json!({ "state": now["state"].clone(), "owner": PRIVATE });
            }
        }
        Rule::Users => {
            if let Some(profiles) = answer.get_mut("profiles").and_then(Value::as_array_mut) {
                profiles.retain(|profile| !hidden(profile));
            }
        }
        Rule::Blocked => {
            let entries = answer.get_mut("blocked").and_then(Value::as_array_mut);
            for entry in entries.into_iter().flatten() {
                if let Some(profile) =
                    (entry.get_mut("what")).and_then(|what| what.get_mut("profile"))
                    && hidden(profile)
                {
                    *profile = json!(PRIVATE);
                }
            }
        }
    }
    Ok(answer)
}

/// The node's refusal as an assistant is given it. A refusal of a question about a station's active profile names
/// that profile by its key, as `the profile 'key'`; where no station offers it, it reads `'private'`.
pub fn refusal(mut problem: Problem, offer: &Offer) -> Problem {
    for key in &offer.unnamed {
        let named = format!("'{key}'");
        let unnamed = format!("'{PRIVATE}'");
        if let Some(message) = &mut problem.message {
            *message = message.replace(&named, &unnamed);
        }
        problem.said = problem.said.replace(&named, &unnamed);
    }
    problem
}

/// Which profiles the stations offer, from the node's overview and each station's `station.profile`; nothing where
/// an answer does not say.
pub fn offered(overview: &Value, mut profiles: impl FnMut(&str) -> Option<Value>) -> Option<Offer> {
    let mut offer = Offer::default();
    let mut active = BTreeSet::new();
    for station in overview["stations"].as_array()? {
        let answer = profiles(station.as_str()?)?;
        for profile in answer["selectable"].as_array()? {
            offer.offered.insert(profile["key"].as_str()?.to_owned());
        }
        active.insert(answer["active"]["key"].as_str()?.to_owned());
    }
    offer.unnamed = active.difference(&offer.offered).cloned().collect();
    Some(offer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::catalogue::{OFFERED_COMMANDS, OFFERED_QUERIES};

    fn offered() -> Offer {
        Offer {
            offered: ["family", "mia"].map(String::from).into(),
            unnamed: ["dad"].map(String::from).into(),
        }
    }

    /// Every operation an assistant is offered has a rule, and every rule is of an operation it is offered.
    #[test]
    fn every_offered_operation_has_a_rule_for_private_profiles() {
        let offered: Vec<&str> = (OFFERED_QUERIES.iter().chain(OFFERED_COMMANDS))
            .map(|(name, _)| *name)
            .collect();
        for operation in &offered {
            assert!(
                rule(operation).is_some(),
                "{operation} is offered to an assistant: RULES is to say what of a private profile it names"
            );
        }
        for (operation, _) in RULES {
            assert!(
                offered.contains(operation),
                "{operation} has a rule but is not offered"
            );
        }
    }

    #[test]
    fn a_private_active_profile_and_its_session_are_not_named() {
        let answer = json!({
            "station": "hall",
            "active": { "key": "dad", "name": "Dad" },
            "default": "family",
            "selectable": [{ "key": "family", "name": "Family" }, { "key": "mia", "name": "Mia" }],
        });
        let given = after(Rule::ActiveProfile, answer.clone(), &offered()).unwrap();
        assert_eq!(
            given["active"],
            json!({ "key": "private", "name": "private" })
        );
        assert_eq!(given["selectable"], answer["selectable"]);

        let playing = json!({ "output": "speaker", "now": {
            "item": "itm_0000000000000000000000000a", "title": "So What", "state": "paused", "owner": "dad",
            "stream": "http://files.example/so-what.mp3",
        } });
        let given = after(Rule::Owner, playing, &offered()).unwrap();
        assert_eq!(
            given,
            json!({ "output": "speaker", "now": { "state": "paused", "owner": "private" } })
        );
        // What a profile a station offers plays is given whole.
        let playing = json!({ "output": "speaker", "now": { "title": "So What", "state": "playing", "owner": "mia" } });
        assert_eq!(
            after(Rule::Owner, playing.clone(), &offered()).unwrap(),
            playing
        );
        let silent = json!({ "output": "speaker" });
        assert_eq!(
            after(Rule::Owner, silent.clone(), &offered()).unwrap(),
            silent
        );
    }

    /// A private profile, one no station offers and one the household does not have are refused in the same words,
    /// before the node is asked.
    #[test]
    fn a_profile_no_station_offers_is_not_asked_about() {
        let asking = |profile: &str| {
            let arguments = json!({ "profile": profile });
            before(
                Rule::AboutProfile,
                arguments.as_object().unwrap(),
                &offered(),
            )
        };
        assert_eq!(asking("dad"), Some(NOT_OFFERED));
        assert_eq!(asking("nobody"), Some(NOT_OFFERED));
        assert_eq!(asking("mia"), None);
        assert_eq!(before(Rule::AboutProfile, &Map::new(), &offered()), None);
        assert_eq!(
            after(
                Rule::AboutProfile,
                json!({ "profile": "dad", "favourites": [] }),
                &offered()
            ),
            Err(ACTIVE_IS_PRIVATE)
        );
        let mias = json!({ "profile": "mia", "favourites": [] });
        assert_eq!(
            after(Rule::AboutProfile, mias.clone(), &offered()),
            Ok(mias)
        );
    }

    /// A refusal about the station's active profile, which is private, names it `private`.
    #[test]
    fn a_refusal_names_no_private_active_profile() {
        let message = "the rule 'evenings' does not let the profile 'dad' explore the source 'catalogue' on the \
                       station 'hall', so it may not search it";
        let problem = Problem {
            kind: Some("restriction".into()),
            reason: Some("explore-denied".into()),
            message: Some(message.into()),
            said: format!("the node refused: {message}"),
        };
        let given = refusal(problem, &offered());
        let unnamed = "the rule 'evenings' does not let the profile 'private' explore the source 'catalogue' on \
                       the station 'hall', so it may not search it";
        assert_eq!(given.message.as_deref(), Some(unnamed));
        assert_eq!(given.said, format!("the node refused: {unnamed}"));
        assert_eq!(given.reason.as_deref(), Some("explore-denied"));
    }

    #[test]
    fn lists_name_only_the_profiles_a_station_offers() {
        let used = json!({ "screen": "stories", "profiles": ["dad", "family"] });
        assert_eq!(
            after(Rule::Users, used, &offered()).unwrap()["profiles"],
            json!(["family"])
        );
        let blocked = json!({ "station": "hall", "blocked": [
            { "position": 1, "at": "2026-12-12T08:00:00Z", "what": { "kind": "wrong-pin", "profile": "dad", "failures": 1 } },
            { "position": 2, "at": "2026-12-12T08:01:00Z", "what": { "kind": "locked", "seconds": 300 } },
            { "position": 3, "at": "2026-12-12T08:02:00Z", "what": { "kind": "refused", "profile": "mia" } },
        ] });
        let given = after(Rule::Blocked, blocked, &offered()).unwrap();
        let whats: Vec<&Value> = (given["blocked"].as_array().unwrap().iter())
            .map(|entry| &entry["what"])
            .collect();
        assert_eq!(
            whats,
            [
                &json!({ "kind": "wrong-pin", "profile": "private", "failures": 1 }),
                &json!({ "kind": "locked", "seconds": 300 }),
                &json!({ "kind": "refused", "profile": "mia" }),
            ]
        );
    }

    #[test]
    fn the_offer_is_every_station_s_selectable_profiles() {
        let overview = json!({ "stations": ["hall", "kitchen"] });
        let found = super::offered(&overview, |station| {
            Some(match station {
                "hall" => json!({
                    "active": { "key": "dad" }, "selectable": [{ "key": "family" }, { "key": "mia" }],
                }),
                _ => json!({
                    "active": { "key": "leo" }, "selectable": [{ "key": "family" }, { "key": "leo" }],
                }),
            })
        });
        assert_eq!(
            found,
            Some(Offer {
                offered: ["family", "leo", "mia"].map(String::from).into(),
                unnamed: ["dad"].map(String::from).into(),
            })
        );
        // A station whose profiles are not said leaves the offer unknown.
        assert_eq!(super::offered(&overview, |_| None), None);
        assert_eq!(super::offered(&json!({}), |_| None), None);
    }
}
