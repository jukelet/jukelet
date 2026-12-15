//! What an assistant is not told of private profiles (F-PRF-3, C-04, threat model 4.8).
//!
//! The program asks the node as the machine's local caller, which may see every profile, or with a token, whose user
//! may see private profiles too, so the node can name a private profile in its answers. An assistant is given only
//! the profiles that a station offers, which no private profile is: whatever else an answer names reads `private`, or
//! is not given. A profile that no station offers is treated as private whatever it is, the household's own profile
//! among them, so that what cannot be told apart is withheld rather than named: no answer an assistant is offered
//! says whether a profile is private.
//!
//! An assistant is not in the room. What a private profile plays is not given to it, not even as a device shows it,
//! and neither is what the surfaces of a station show while a private profile listens there.
//!
//! Each operation an assistant is offered has a [`Rule`] in [`RULES`], and an offered operation without one makes a
//! test fail and is answered with nothing, so that an operation added to the catalogue reaches no assistant before
//! someone decides what of a private profile it names.

use super::Problem;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// What an answer says in place of a private profile, as a device does (C-04).
pub const PRIVATE: &str = "private";

/// Why a profile an assistant named is not asked about. It says the same of a private profile, of one that no station
/// offers and of one the household does not have, so that the answer does not tell which a key is.
pub const NOT_OFFERED: &str = "Not asked: an assistant is answered only about the profiles that a station offers, and \
                               no station offers this one.";

/// Why an answer is not given: it is about the station's active profile, which is private.
pub const ACTIVE_IS_PRIVATE: &str = "Not answered: the answer is about the station's active profile, which is a \
                                     private profile. An assistant is not told about a private profile.";

/// Why a press is not made: the surface's station listens as a private profile, for which it would be made.
pub const PRESS_FOR_PRIVATE: &str = "Not pressed: a press acts for the active profile of the surface's station, which \
                                     is a private profile. Nothing is done for a private profile for an assistant.";

/// Why a command is not made: it acts on a station whose active profile is private, for which it would be made.
pub const ON_PRIVATE: &str = "Not done: the command acts on a station for its active profile, which is a private \
                              profile. Nothing is done for a private profile for an assistant.";

/// Why a key of playback is not pressed: the output plays the session of a private profile, on which it would act.
pub const PLAYS_FOR_PRIVATE: &str = "Not done: the output plays the session of a private profile, which the command \
                                     would act on. Nothing is done for a private profile for an assistant.";

/// Why a key of playback is not pressed: the node did not say whose session the output plays.
pub const OWNER_UNKNOWN: &str = "Not done: the node did not say whose session the output plays, so the command is not \
                                 made, as it might act on a private profile's session.";

/// Why a call that names no profile is not asked: it is about a station's active profile, which is private.
pub const ACTIVE_NOT_ASKED: &str = "Not asked: without a profile, the question is about the station's active profile, \
                                    which is a private profile. An assistant is not told about a private profile.";

/// Why what a surface shows is not given: its station listens as a private profile, whose screens it shows.
pub const SCREEN_OF_PRIVATE: &str = "Not answered: the surface shows the screens of its station's active profile, \
                                     which is a private profile. An assistant is not told about a private profile.";

/// What an assistant is given in place of what a call that waited for a person answered, where no rule says what of a
/// private profile that answer names.
pub const RESULT_WITHHELD: &str =
    "Not given: what this call answered is not given to an assistant.";

/// What an assistant is told in place of the arguments of a call that waited, where its operation is no tool.
pub const ARGUMENTS_WITHHELD: &str =
    "Not given: what this call was sent is not given to an assistant, as its operation is no tool.";

/// Why nothing is given where the node did not say which profiles its stations offer.
pub const OFFER_UNKNOWN: &str = "Not answered: the node did not say which profiles its stations offer, so nothing that \
                                 can name a profile is given to an assistant.";

/// Why the placements no profile pressed are not asked for without a profile: the node would count every profile, also
/// one that no station offers.
pub const PROFILE_NEEDED: &str = "Not asked: an assistant asks for the tiles not pressed about one profile, which a \
                                  station offers. Name the profile.";

/// Why the answer of a change of the configuration is not given: its edits name a private profile.
pub const EDITS_OF_PRIVATE: &str = "Not answered: what the change edits names a profile that no station offers. An \
                                    assistant is not told about a private profile. Ask `config_undo` to take back a \
                                    change that was made.";

/// Why an operation is not answered when no rule says what of a private profile it names.
pub const UNDECIDED: &str = "Not answered: this program does not know yet what this operation says of private \
                             profiles.";

/// How an operation can name a profile, and what of it an assistant is not told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// It names no profile but those a station offers; why.
    NamesNone(&'static str),
    /// It is about the profile its field `profile` names, which its answer names in `profile` where it names one. A
    /// profile that no station offers is not asked about, and an answer about one is not given.
    AboutProfile,
    /// As [`Rule::AboutProfile`], and without a profile about the active one of the station its field `station`
    /// names, or of the node's first station, the first that `node.overview` lists. Such a call is not asked while
    /// that profile is private, as the node would run it as the private profile (its account, its rules) even if its
    /// answer were withheld.
    AboutActive,
    /// `surface.press`: a press acts as a finger's on the device, for the active profile of the surface's station. It
    /// is not made while that is a private profile, for which it would play with its account, count against its limits
    /// and go to its history. The active profiles are read before the press is sent, so a switch to a private profile
    /// in the moment between the two makes the press act for it. That is accepted: only a caller of the API with the
    /// grant makes a private profile active, the press is then one that a person at the device could make as well, and
    /// its answer tells the assistant nothing of the profile. Closing the moment would take a press that the node makes
    /// only while a given profile is active, which the API does not have.
    Press,
    /// A command on the station its field `station` names, or on the one that plays on the output its field `output`
    /// names: `scene.run`, whose steps act for the station's active profile, and `playback.set-volume`, which the
    /// ceiling of that profile bounds. It is not made while that is a private profile, as a press is not, and its
    /// answer names nothing.
    OnStation,
    /// A key of playback on the output its field `output` names (`playback.play`, `playback.pause`, `playback.resume`,
    /// `playback.next`, `playback.previous`), which acts as a key of a station on the output does: for its active
    /// profile, on the session that plays there. It is not made while a station on the output listens as a profile no
    /// station offers, nor while the output plays the session of such a profile, which it would pause, go on with or
    /// move through, also after the station left that profile. As for a press, what plays is read before the command
    /// is sent, and the moment between the two is accepted.
    OnPlayback,
    /// `surface.screen`: the keys of a surface. While its station listens as a private profile, which the surface
    /// shows the screens of, it is not asked. While the station's output plays a private profile's session, the keys
    /// it lights say nothing of what plays: the now-playing key reads as playing for `private`, without its title or
    /// the address of its image, and an item key reads as idle.
    Screen,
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
    /// `statistics.unused`: the placements that the profiles it counts did not press, with those profiles. It is asked
    /// only with a profile, and is then as [`Rule::AboutProfile`]: without one the node counts every profile whose
    /// statistics it counts, private ones too for the program's caller. Every call without one is refused in the same
    /// words, so that the refusal says nothing of which profiles the household has.
    Unused,
    /// `confirmation.list`: the calls of the assistant's token that waited for a person, with the fields it sent and,
    /// once made, what each answered. That answer is given as its operation's own rule would give it, and withheld
    /// where that rule withholds it or where the operation has none; neither an error nor what the call was sent names
    /// a private profile, and what a call that is no tool was sent is not given. The list holds the token's own calls
    /// alone, so it names no other user or token.
    Confirmations,
    /// `config.get`: the configuration, which the node gives without what grants access and without the profiles the
    /// caller may not be told of. Of the section `profiles` only the profiles a station offers are given, with where
    /// their values are written; every other profile's key reads `private` where the configuration names one, by the
    /// node's own rule of what names a profile ([`crate::config::withheld`]), as if the caller might not be told of it.
    Configuration,
    /// `screen.get`: a screen's tiles, each with the profiles it names, as a key that switches to one does; the key of
    /// a profile that no station offers reads `private` in a tile, which is listed under its own key as `config.get`
    /// lists it.
    Tiles,
    /// A command that changes the configuration one thing at a time and answers its edits and the lines it changed.
    /// Its fields name no profile, or one that a station offers, at any depth: a `profile` and the keys of a map
    /// `profiles` anywhere in its arguments are checked as `profile` is for [`Rule::AboutProfile`]; but taking a tile away also takes it out of the lists of the profiles that hid it, a
    /// private profile's among them. An answer whose edits change a profile that no station offers is not given,
    /// whether the change was made or only looked at, and its patch is withheld where the profiles its lines name,
    /// as the node says them, are not all offered.
    Edits,
    /// `profile.create`, a command as [`Rule::Edits`] is whose `profile` is the key of the profile it makes, which no
    /// station offers yet: it is not read as a profile the arguments name, and the node, judging the call for an
    /// assistant, refuses a key any profile has alike.
    Creates,
}

/// The rule of each operation an assistant is offered.
pub const RULES: &[(&str, Rule)] = &[
    (
        "account.notices",
        Rule::NamesNone("accounts of sources, by the configuration's keys"),
    ),
    ("confirmation.list", Rule::Confirmations),
    ("behaviour.explain", Rule::AboutActive),
    ("config.get", Rule::Configuration),
    (
        "config.schema",
        Rule::NamesNone("the program's schema of the configuration, the same in every household"),
    ),
    ("history.list", Rule::AboutProfile),
    ("history.status", Rule::AboutProfile),
    ("statistics.listening", Rule::AboutProfile),
    ("statistics.top", Rule::AboutProfile),
    ("statistics.blocked", Rule::AboutProfile),
    ("statistics.limits", Rule::AboutProfile),
    ("statistics.unused", Rule::Unused),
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
    ("rules.explain", Rule::AboutActive),
    (
        "rules.log",
        Rule::NamesNone("what rules did, by the rules' keys and the stations"),
    ),
    ("screen.users", Rule::Users),
    ("series.entries", Rule::AboutProfile),
    ("source.search", Rule::AboutActive),
    ("station.blocked", Rule::Blocked),
    (
        "station.mode",
        Rule::NamesNone("a station's mode, by the configuration's key"),
    ),
    ("station.profile", Rule::ActiveProfile),
    ("surface.screen", Rule::Screen),
    ("tree.list", Rule::AboutActive),
    ("surface.press", Rule::Press),
    ("screen.get", Rule::Tiles),
    (
        "screen.list",
        Rule::NamesNone("the screens of the library, which are every profile's"),
    ),
    (
        "config.undo",
        Rule::NamesNone("an undo answers the step it took back"),
    ),
    ("screen.create", Rule::Edits),
    ("screen.update", Rule::Edits),
    ("screen.remove", Rule::Edits),
    ("tile.add", Rule::Edits),
    ("tile.update", Rule::Edits),
    ("tile.move", Rule::Edits),
    ("tile.remove", Rule::Edits),
    ("tile.bind", Rule::Edits),
    ("tile.unbind", Rule::Edits),
    ("tile.hide-for", Rule::Edits),
    ("tile.show-for", Rule::Edits),
    ("behaviour.set", Rule::Edits),
    ("behaviour.clear", Rule::Edits),
    ("profile.create", Rule::Creates),
    ("profile.update", Rule::Edits),
    ("profile.remove", Rule::Edits),
    ("profile.attach-screen", Rule::Edits),
    ("profile.detach-screen", Rule::Edits),
    ("profile.set-home", Rule::Edits),
    ("item.update", Rule::Edits),
    ("collection.create", Rule::Edits),
    ("collection.add", Rule::Edits),
    ("collection.remove-item", Rule::Edits),
    ("collection.move-item", Rule::Edits),
    ("collection.remove", Rule::Edits),
    ("rule.add", Rule::Edits),
    ("rule.update", Rule::Edits),
    ("rule.remove", Rule::Edits),
    (
        "playback.stop",
        Rule::NamesNone("a stop answers nothing but that it was made"),
    ),
    ("favourite.set", Rule::AboutProfile),
    ("playback.set-volume", Rule::OnStation),
    ("scene.run", Rule::OnStation),
    ("playback.play", Rule::OnPlayback),
    ("playback.pause", Rule::OnPlayback),
    ("playback.resume", Rule::OnPlayback),
    ("playback.next", Rule::OnPlayback),
    ("playback.previous", Rule::OnPlayback),
    ("station.start-mode", Rule::OnStation),
    ("station.stop-mode", Rule::OnStation),
    ("counters.reset", Rule::AboutProfile),
];

/// Which profiles the stations offer, and which of the profiles active on a station none offers.
#[derive(Debug, Default, PartialEq)]
pub struct Offer {
    /// The profiles that some station offers, which an assistant is told about.
    pub offered: BTreeSet<String>,
    /// The profiles active on a station that no station offers: private ones, in a configuration that is valid.
    pub unnamed: BTreeSet<String>,
    /// Each station by its key: its active profile, its output and its surfaces.
    pub stations: BTreeMap<String, Station>,
    /// The node's first station, which a call that names none is about: the first that `node.overview` lists, as it
    /// lists the stations in the order the node keeps them.
    pub first: Option<String>,
}

/// A station as the node describes it.
#[derive(Debug, Default, PartialEq)]
pub struct Station {
    pub active: String,
    pub output: Option<String>,
    pub surfaces: Vec<String>,
}

impl Offer {
    /// Whether a station, or without one the node's first, listens as a profile that no station offers.
    fn listens_unnamed(&self, station: Option<&str>) -> bool {
        (station.or(self.first.as_deref()))
            .and_then(|station| self.stations.get(station))
            .is_some_and(|station| self.unnamed.contains(&station.active))
    }

    /// The station a call names by its key, or else by its output.
    fn station_named(&self, station: Option<&str>, output: Option<&str>) -> Option<&Station> {
        match (station, output) {
            (Some(station), _) => self.stations.get(station),
            (None, Some(output)) => {
                (self.stations.values()).find(|station| station.output.as_deref() == Some(output))
            }
            (None, None) => None,
        }
    }

    /// The station a surface belongs to.
    fn station_of(&self, surface: &str) -> Option<&Station> {
        (self.stations.values())
            .find(|station| station.surfaces.iter().any(|named| named == surface))
    }

    /// The output that a surface's presses play on, if the node names the surface.
    pub fn output_of(&self, surface: &str) -> Option<&str> {
        self.station_of(surface)?.output.as_deref()
    }
}

/// The rule of an operation, if one is decided.
pub fn rule(operation: &str) -> Option<Rule> {
    (RULES.iter())
        .find(|(name, _)| *name == operation)
        .map(|(_, rule)| *rule)
}

/// Why a key of playback is not pressed on the output whose answer of `playback.now-playing` is `now`: what plays
/// there is the session of a profile that no station offers, or the node did not say whose it is. Nothing where the
/// output plays nothing of Jukelet's, as where someone else plays, whose session has no owner and is not reported, or
/// the session of a profile a station offers. What the output let go of while it held it paused (`left-owner`) counts
/// as a session of its owner, which a going on plays again.
pub fn plays_for_unnamed(now: Option<&Value>, offer: &Offer) -> Option<&'static str> {
    let Some(now) = now.filter(|now| now["state"] != "pending") else {
        return Some(OWNER_UNKNOWN);
    };
    match now.get("now") {
        // What the output let go of while it held it paused goes on for its owner, as a session that plays does.
        Some(Value::Null) => match now.get("left-owner") {
            None | Some(Value::Null) => None,
            Some(owner) => match owner.as_str() {
                Some(owner) if offer.offered.contains(owner) => None,
                Some(_) => Some(PLAYS_FOR_PRIVATE),
                None => Some(OWNER_UNKNOWN),
            },
        },
        Some(playing) => match playing["owner"].as_str() {
            Some(owner) if offer.offered.contains(owner) => None,
            Some(_) => Some(PLAYS_FOR_PRIVATE),
            None => Some(OWNER_UNKNOWN),
        },
        None => Some(OWNER_UNKNOWN),
    }
}

/// Whether an operation needs to know which profiles the stations offer.
pub fn needs_offer(rule: Rule) -> bool {
    !matches!(rule, Rule::NamesNone(_))
}

/// Why the node is not asked at all: the arguments name a profile that no station offers, or the call is about a
/// station that listens as one.
pub fn before(rule: Rule, arguments: &Map<String, Value>, offer: &Offer) -> Option<&'static str> {
    if rule == Rule::Creates {
        let mut named = arguments.clone();
        named.remove("profile");
        return before(Rule::Edits, &named, offer);
    }
    let text = |field: &str| arguments.get(field).and_then(Value::as_str);
    // A change names profiles wherever its arguments do, as the node reads them (`profiles_named`): an action's
    // `with`, a binding's steps, a behaviour's value, by every field that names a profile.
    if rule == Rule::Edits {
        let mut named = std::collections::BTreeSet::new();
        crate::config::withheld::profiles_named(&Value::Object(arguments.clone()), &mut named);
        if named.iter().any(|profile| !offer.offered.contains(profile)) {
            return Some(NOT_OFFERED);
        }
    }
    match (rule, arguments.get("profile")) {
        (
            Rule::AboutProfile | Rule::AboutActive | Rule::Unused | Rule::Edits,
            Some(Value::String(profile)),
        ) if !offer.offered.contains(profile) => Some(NOT_OFFERED),
        (Rule::Unused, None | Some(Value::Null)) => Some(PROFILE_NEEDED),
        (Rule::AboutActive, None | Some(Value::Null)) if offer.listens_unnamed(text("station")) => {
            Some(ACTIVE_NOT_ASKED)
        }
        (Rule::OnStation, _)
            if (offer.station_named(text("station"), text("output")))
                .is_some_and(|station| offer.unnamed.contains(&station.active)) =>
        {
            Some(ON_PRIVATE)
        }
        (Rule::OnPlayback, _)
            if text("output").is_some_and(|output| {
                (offer.stations.values()).any(|station| {
                    station.output.as_deref() == Some(output)
                        && offer.unnamed.contains(&station.active)
                })
            }) =>
        {
            Some(ON_PRIVATE)
        }
        (Rule::Screen | Rule::Press, _)
            if (text("surface").and_then(|surface| offer.station_of(surface)))
                .is_some_and(|station| offer.unnamed.contains(&station.active)) =>
        {
            Some(match rule {
                Rule::Press => PRESS_FOR_PRIVATE,
                _ => SCREEN_OF_PRIVATE,
            })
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
        // What a surface shows is given by [`screen`], which needs what its output plays.
        Rule::NamesNone(_) | Rule::Screen | Rule::Press | Rule::OnStation | Rule::OnPlayback => {}
        Rule::Confirmations => {
            let calls = answer
                .get_mut("confirmations")
                .and_then(Value::as_array_mut);
            for call in calls.into_iter().flatten() {
                let own = call["operation"].as_str().and_then(self::rule);
                // What the call was sent may name a private profile, as one a token's call named by itself: it is
                // read as `private` where it names one, and not given at all where the operation is no tool.
                if let Some(arguments) = call.get_mut("arguments") {
                    match own {
                        Some(_) => masked(arguments, false, offer, None),
                        None => *arguments = json!(ARGUMENTS_WITHHELD),
                    }
                }
                if let Some(result) = call.get_mut("result").filter(|result| !result.is_null()) {
                    *result = match own {
                        // Not one of its own kind, so that the rule cannot call itself.
                        Some(Rule::Confirmations) | None => json!(RESULT_WITHHELD),
                        Some(own) => {
                            after(own, result.take(), offer).unwrap_or_else(|why| json!(why))
                        }
                    };
                }
                if let Some(message) = call.pointer_mut("/error/message")
                    && let Some(text) = message.as_str()
                {
                    *message = json!(unnamed(text, offer));
                }
            }
        }
        Rule::AboutProfile | Rule::AboutActive => {
            if hidden(&answer["profile"]) {
                return Err(ACTIVE_IS_PRIVATE);
            }
        }
        // The node judged the answer for an assistant, as it judges `config.get`'s: every profile no station offers
        // is withheld already, its documents' names too, which the bridge cannot judge, so it is not judged again.
        Rule::Creates => return after(Rule::Edits, answer, offer),
        Rule::Edits if answer["judged-for-assistant"] == true => {}
        Rule::Edits => {
            let edits = answer.get("edits").and_then(Value::as_array);
            let names_hidden = (edits.into_iter().flatten()).any(|edit| {
                let path = (edit.as_object().and_then(|edit| edit.values().next()))
                    .and_then(|edit| edit.get("path"))
                    .and_then(Value::as_array);
                path.is_some_and(|path| {
                    path.first() == Some(&json!("profiles")) && path.get(1).is_some_and(hidden)
                })
            });
            if names_hidden {
                return Err(EDITS_OF_PRIVATE);
            }
            // The node says which of the household's profiles the change names, of those the caller may be told of,
            // read where the configuration takes a profile's key and never from a label: the patch is withheld where
            // one of them is not offered, as the node withholds it from a caller who may not be told of one.
            let names_unoffered = (answer.get("profiles").and_then(Value::as_array))
                .is_some_and(|profiles| profiles.iter().any(hidden));
            if names_unoffered {
                answer["patch"] = json!("");
                answer["patch-withheld"] = json!(true);
                // Which of the edits name such a profile, by a tile that names it, is the node's to know: all of
                // them are withheld, and counted, as the node withholds those it knows of.
                let shown = (answer.get("edits").and_then(Value::as_array)).map_or(0, Vec::len);
                let withheld = (answer.get("edits-withheld").and_then(Value::as_u64)).unwrap_or(0);
                answer["edits"] = json!([]);
                if shown > 0 || withheld > 0 {
                    answer["edits-withheld"] = json!(withheld + shown as u64);
                }
                if let Some(object) = answer.as_object_mut() {
                    object.remove("profiles");
                }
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
        // Asked about one profile a station offers alone, the answer counts and names no other.
        Rule::Unused => {
            let counted = answer.get("profiles").and_then(Value::as_array);
            if hidden(&answer["profile"]) || counted.into_iter().flatten().any(hidden) {
                return Err(ACTIVE_IS_PRIVATE);
            }
        }
        Rule::Configuration => configuration(&mut answer, offer, None),
        Rule::Tiles => {
            // Each tile under its key, as the node shows it to a caller who may not be told of a profile: only the
            // key of a profile no station offers reads `private`, in its `profiles` and wherever a value names it.
            let tiles = answer.get_mut("tiles").and_then(Value::as_array_mut);
            let told = |key: &str| offer.offered.contains(key);
            for tile in tiles.into_iter().flatten() {
                if let Some(tile) = tile.as_object_mut() {
                    crate::config::withheld::withhold_untold(tile, &told, &mut Vec::new());
                }
                let profiles = tile.get_mut("profiles").and_then(Value::as_array_mut);
                for profile in profiles.into_iter().flatten() {
                    if hidden(profile) {
                        *profile = json!(PRIVATE);
                    }
                }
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

/// [`Rule::Configuration`]: `answer` of `config.get` without the profiles no station offers. What may be named is
/// the profiles offered, not what the answer happens to hold, so a section without `profiles` names no other one.
/// `whole` is the whole configuration as the node gives it to the same caller, where the answer is one section of
/// it: a text names a profile only where it is the key of one of its profiles, so a word that names none, as a rule's
/// `play` for `active`, reads as written. Where the profiles are not known, as by a token, which the node does not show
/// them, every text where a profile is named reads `private` unless a station offers it.
pub fn configuration(answer: &mut Value, offer: &Offer, whole: Option<&Value>) {
    use crate::config::withheld;
    use jukelet_api::config::Origin;
    let whole = whole.unwrap_or(answer).clone();
    let whole_document = whole.get("configuration").and_then(Value::as_object);
    let profile_keys: Option<BTreeSet<String>> = whole_document
        .and_then(|document| document.get("profiles"))
        .and_then(Value::as_object)
        .map(|profiles| profiles.keys().cloned().collect());
    let keys: Option<BTreeSet<String>> = profile_keys.as_ref().map(|profile_keys| {
        (profile_keys.iter().cloned())
            .chain(offer.offered.iter().cloned())
            .chain(offer.unnamed.iter().cloned())
            .collect()
    });
    let told = |key: &str| {
        offer.offered.contains(key) || keys.as_ref().is_some_and(|keys| !keys.contains(key))
    };
    let offered = |key: &str| offer.offered.contains(key);
    // The keys of the profiles that are not told of, as far as they are known: the documents' and those that run.
    let untold_keys: BTreeSet<String> = (keys.iter().flatten())
        .chain(offer.unnamed.iter())
        .filter(|key| !offered(key))
        .cloned()
        .collect();
    let gone = |path: &[String]| matches!(path, [section, profile, ..] if section == "profiles" && !offered(profile));
    let origins_of = |answer: &Value| -> Vec<Origin> {
        serde_json::from_value(answer["origins"].clone()).unwrap_or_default()
    };
    let mut withheld_paths: Vec<Vec<String>> =
        (answer["withheld"].as_array().into_iter().flatten())
            .filter_map(|path| serde_json::from_value(path.clone()).ok())
            .collect();
    withheld_paths.retain(|path| !gone(path));
    let Some(document) = answer
        .get_mut("configuration")
        .and_then(Value::as_object_mut)
    else {
        return;
    };
    if let Some(profiles) = document.get_mut("profiles").and_then(Value::as_object_mut) {
        profiles.retain(|key, _| offered(key));
    }
    let renamed = withheld::withhold_untold(document, &told, &mut withheld_paths);
    if answer.get("origins").is_some() {
        let mut origins = origins_of(answer);
        // An entry keyed by a profile not offered is shown under `private`: so is where its values are written.
        withheld::rename_origins(&mut origins, &renamed);
        // The bridge does not know the folder of the household's documents. Where the node judged their paths within
        // it, as for an assistant, their names are not judged again: a folder the documents lie in, as `/home/dad/`,
        // would otherwise withhold every one. Where it did not, as an older node does not, their whole paths are.
        let judged = answer["judged-for-assistant"] == true;
        let untold_names = match judged {
            true => BTreeSet::new(),
            false => untold_keys.clone(),
        };
        withheld::withhold_documents(&mut origins, &gone, &untold_names, &withheld_paths, None);
        answer["origins"] = json!(origins);
    }
    if let Some(fields) = answer.as_object_mut() {
        match withheld_paths.is_empty() {
            true => fields.remove("withheld"),
            false => fields.insert("withheld".into(), json!(withheld_paths)),
        };
    }
}

/// What an output plays, as the answers of `playback.now-playing` asked before and after a screen say it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Played {
    /// The same item in each, for the same profile, which a station offers.
    Named,
    /// Nothing of Jukelet's in each.
    Silent,
    /// A session of a profile that no station offers, in one of them.
    Private,
    /// An answer was not given, or they do not say the same.
    Unknown,
}

fn played(playing: &[Option<Value>], offer: &Offer) -> Played {
    let Some(nows) = (playing.iter())
        .map(|answer| answer.as_ref().map(|answer| &answer["now"]))
        .collect::<Option<Vec<&Value>>>()
    else {
        return Played::Unknown;
    };
    fn owner(now: &Value) -> Option<&str> {
        now["owner"].as_str()
    }
    if (nows.iter()).any(|now| owner(now).is_some_and(|owner| !offer.offered.contains(owner))) {
        return Played::Private;
    }
    if nows.iter().all(|now| now.is_null()) {
        return Played::Silent;
    }
    let first = nows[0];
    let same = |now: &&Value| {
        owner(now).is_some() && owner(now) == owner(first) && now["item"] == first["item"]
    };
    match nows.iter().all(same) {
        true => Played::Named,
        false => Played::Unknown,
    }
}

/// What `surface.screen` says of a key as the node words it: the now-playing key's words begin so while it shows what
/// plays, and a key's state follows its name in them.
const NOW_PLAYING: &str = "now playing, ";

/// The states of a key lit by what its output plays, as `live` says them, and as its words do.
const LIT: [(&str, &str); 4] = [
    ("starting", "starting"),
    ("playing", "playing"),
    ("paused", "paused"),
    ("failed", "did not play"),
];

/// What a surface shows as an assistant is given it: `answer` of `surface.screen`, with `playing` the answers of
/// `playback.now-playing`, asked before and after it, for the output the surface's presses play on, each none where
/// the node did not say. The keys lit by a session of a profile that no station offers, or by one that the answers do
/// not name alike, say nothing of what plays: the now-playing key reads as playing, paused or starting, for `private`
/// where an answer says so, without a title, and the key of the item that plays reads as it does while it does not
/// play. A key lit while the output plays nothing of Jukelet's shows what someone else plays there, which no profile
/// owns, and is given, unless it shows a start that did not play, whose profile no answer says. The images of the keys
/// are not given then either: each is found by a hash, which differs while a key shows what plays.
pub fn screen(mut answer: Value, playing: &[Option<Value>], offer: &Offer) -> Value {
    let played = played(playing, offer);
    let hidden: &[&str] = match played {
        Played::Named => return answer,
        Played::Silent => &["failed"],
        Played::Private | Played::Unknown => &["starting", "playing", "paused", "failed"],
    };
    let owner = match played {
        Played::Private => format!(", for {PRIVATE}"),
        _ => String::new(),
    };
    let Some(keys) = answer.get_mut("keys").and_then(Value::as_array_mut) else {
        return answer;
    };
    let lit = |key: &Value| {
        (key["live"].as_str())
            .filter(|live| hidden.contains(live))
            .map(str::to_owned)
    };
    if !keys.iter().any(|key| lit(key).is_some()) {
        return answer;
    }
    for key in keys.iter_mut() {
        key["tile"] = json!("");
        let Some(live) = lit(key) else {
            continue;
        };
        let state = (LIT.iter())
            .find(|(said, _)| *said == live)
            .map_or("", |(_, words)| *words);
        let text = key["text"].as_str().unwrap_or_default().to_owned();
        if text.starts_with(NOW_PLAYING) {
            key["label"] = json!("");
            key["text"] = json!(format!("{NOW_PLAYING}{state}{owner}"));
            if let Some(key) = key.as_object_mut() {
                key.remove("artwork-as-given");
            }
        } else {
            key["live"] = json!("idle");
            let mut words: Vec<&str> = text.split(", ").collect();
            // The state follows the name, and the badges after it are never a state's words.
            if let Some(at) = words.iter().rposition(|word| *word == state) {
                words.remove(at);
            }
            key["text"] = json!(words.join(", "));
        }
    }
    answer
}

/// The node's refusal as an assistant is given it. A refusal of a question about a station's active profile names
/// that profile by its key, as `the profile 'key'`; where no station offers it, it reads `'private'`.
pub fn refusal(mut problem: Problem, offer: &Offer) -> Problem {
    if let Some(message) = &mut problem.message {
        *message = unnamed(message, offer);
    }
    problem.said = unnamed(&problem.said, offer);
    problem
}

/// `value` with each profile it names that no station offers read as `private`: a string under a field `profile` or
/// `profiles`, where `profile` says it is under one, and anywhere a profile active on a station that no station offers;
/// the key of an entry of a map keyed by profiles, as a screen's behaviours for one profile are written, as `config.get`
/// shows it ([`crate::config::withheld::withhold_keys`]); and a profile's key in an edit's `path` through such a map.
/// Where a map is in the configuration is known by `at`, from an edit's `path` beside its `value`: a map `profiles`
/// elsewhere, as a screen keyed `profiles`, is another thing's and is kept as written.
fn masked(value: &mut Value, profile: bool, offer: &Offer, at: Option<&[String]>) {
    let keyed =
        |map: &[String]| map == ["profiles"] || crate::config::withheld::keyed_by_profiles(map);
    let below = |key: &str| {
        at.map(|at| {
            let mut below = at.to_vec();
            below.push(key.to_owned());
            below
        })
    };
    match value {
        Value::String(text) => {
            if (profile && !offer.offered.contains(text.as_str()))
                || offer.unnamed.contains(text.as_str())
            {
                *text = PRIVATE.to_owned();
            }
        }
        Value::Array(each) => {
            for (index, value) in each.iter_mut().enumerate() {
                masked(value, profile, offer, below(&index.to_string()).as_deref());
            }
        }
        Value::Object(fields) => {
            let told = |key: &str| offer.offered.contains(key) && !offer.unnamed.contains(key);
            if at.is_some_and(keyed) {
                crate::config::withheld::withhold_keys(fields, &told);
            }
            // An edit's path, as written, says where its value is.
            let edit_path: Option<Vec<String>> = (fields.get("path").and_then(Value::as_array))
                .filter(|_| fields.contains_key("value"))
                .map(|keys| {
                    (keys.iter())
                        .map(|key| key.as_str().unwrap_or_default().to_owned())
                        .collect()
                });
            for (name, value) in fields.iter_mut() {
                if let ("path", Value::Array(keys)) = (name.as_str(), &mut *value) {
                    let written: Vec<String> = (keys.iter())
                        .map(|key| key.as_str().unwrap_or_default().to_owned())
                        .collect();
                    for (index, key) in keys.iter_mut().enumerate().skip(1) {
                        if keyed(&written[..index]) && key.as_str().is_some_and(|key| !told(key)) {
                            *key = json!(PRIVATE);
                        }
                    }
                }
                let at = match (name.as_str(), &edit_path) {
                    ("value", Some(path)) => Some(path.clone()),
                    _ => below(name),
                };
                masked(
                    value,
                    matches!(name.as_str(), "profile" | "profiles"),
                    offer,
                    at.as_deref(),
                );
            }
        }
        _ => {}
    }
}

/// `text` with each private profile it names, quoted, read as `private`.
fn unnamed(text: &str, offer: &Offer) -> String {
    let mut text = text.to_owned();
    for key in &offer.unnamed {
        text = text.replace(&format!("'{key}'"), &format!("'{PRIVATE}'"));
    }
    text
}

/// Which profiles the stations offer, from the node's overview and each station's `station.profile`; nothing where
/// an answer does not say.
pub fn offered(overview: &Value, mut profiles: impl FnMut(&str) -> Option<Value>) -> Option<Offer> {
    let mut offer = Offer::default();
    let stations = overview["stations"].as_array()?;
    offer.first = stations.first().and_then(Value::as_str).map(str::to_owned);
    for key in stations {
        let key = key.as_str()?;
        let answer = profiles(key)?;
        for profile in answer["selectable"].as_array()? {
            offer.offered.insert(profile["key"].as_str()?.to_owned());
        }
        let details = (overview["station-details"].as_array().into_iter().flatten())
            .find(|details| details["station"] == key);
        let station = Station {
            active: answer["active"]["key"].as_str()?.to_owned(),
            output: details.and_then(|details| details["output"].as_str().map(str::to_owned)),
            surfaces: (details
                .and_then(|details| details["surfaces"].as_array())
                .into_iter())
            .flatten()
            .filter_map(|surface| surface.as_str().map(str::to_owned))
            .collect(),
        };
        offer.stations.insert(key.to_owned(), station);
    }
    offer.unnamed = (offer.stations.values())
        .map(|station| station.active.clone())
        .filter(|active| !offer.offered.contains(active))
        .collect();
    Some(offer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::catalogue::{OFFERED_COMMANDS, OFFERED_QUERIES};

    fn station(active: &str, output: &str, surface: &str) -> Station {
        Station {
            active: active.into(),
            output: Some(output.into()),
            surfaces: vec![surface.into()],
        }
    }

    /// The hall listens as Dad, who is private, and the kitchen as Mia.
    fn offered() -> Offer {
        Offer {
            offered: ["family", "mia"].map(String::from).into(),
            unnamed: ["dad"].map(String::from).into(),
            stations: [
                ("hall".into(), station("dad", "speaker", "deck")),
                ("kitchen".into(), station("mia", "radio", "shelf")),
            ]
            .into(),
            first: Some("hall".into()),
        }
    }

    fn arguments(arguments: Value) -> Map<String, Value> {
        arguments.as_object().unwrap().clone()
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

    /// What a call that waited answered is given as its operation's own rule gives it: withheld where that rule
    /// withholds it, and where the operation has no rule an assistant is held to, as a token's secret; an error names
    /// no private profile.
    #[test]
    fn what_a_call_that_waited_answered_is_given_as_its_own_rule_gives_it() {
        let answer = json!({ "confirmations": [
            { "id": "a", "operation": "token.make", "state": "done", "arguments": { "name": "more", "profiles": ["dad"] },
              "result": { "secret": "jukelet-made-up", "token": { "name": "more" } } },
            { "id": "b", "operation": "counters.reset", "state": "done", "result": { "profile": "dad" },
              "arguments": { "profile": "dad", "counter": "daily" } },
            { "id": "c", "operation": "counters.reset", "state": "done", "result": { "profile": "mia" },
              "arguments": { "profile": "mia", "counter": "daily" } },
            { "id": "d", "operation": "station.start-mode", "state": "done", "result": null },
            { "id": "e", "operation": "station.start-mode", "state": "failed",
              "error": { "kind": "validation", "message": "the profile 'dad' is busy", "reason": "busy" } },
        ] });
        let given = after(Rule::Confirmations, answer, &offered()).unwrap();
        let calls = given["confirmations"].as_array().unwrap();
        assert_eq!(calls[0]["result"], json!(RESULT_WITHHELD));
        assert!(!given.to_string().contains("jukelet-made-up"), "{given}");
        assert_eq!(calls[1]["result"], json!(ACTIVE_IS_PRIVATE));
        assert_eq!(calls[2]["result"], json!({ "profile": "mia" }));
        assert_eq!(calls[3]["result"], Value::Null);
        assert_eq!(
            calls[4]["error"]["message"],
            "the profile 'private' is busy"
        );
        assert_eq!(calls[4]["id"], "e");
        // What a call was sent names no private profile either, and is not given for an operation that is no tool.
        assert_eq!(calls[0]["arguments"], json!(ARGUMENTS_WITHHELD));
        assert_eq!(
            calls[1]["arguments"],
            json!({ "profile": PRIVATE, "counter": "daily" })
        );
        assert_eq!(
            calls[2]["arguments"],
            json!({ "profile": "mia", "counter": "daily" })
        );
        assert!(!given.to_string().contains("dad"), "{given}");
    }

    /// A change whose patch names a profile no station offers, as the node says, is answered without its patch.
    #[test]
    fn a_patch_that_names_a_private_profile_is_withheld() {
        let answer = |profiles: Value| json!({ "key": "radio", "made": true, "edits": [], "patch": "+      radio: {}", "profiles": profiles });
        let given = after(Rule::Edits, answer(json!(["mia", "dad"])), &offered()).unwrap();
        assert_eq!(
            given,
            json!({ "key": "radio", "made": true, "edits": [], "patch": "", "patch-withheld": true })
        );
        let offered_only = answer(json!(["mia"]));
        assert_eq!(
            after(Rule::Edits, offered_only.clone(), &offered()),
            Ok(offered_only)
        );
        // The edits go with the patch, counted with those the node withheld: a renumbering names a tile by its key.
        let renumbered = json!({ "key": "radio", "made": true,
            "edits": [{ "set": { "path": ["screens", "home", "placements", "papa", "order"], "value": 20 } }],
            "edits-withheld": 1, "patch": "", "patch-withheld": true, "profiles": ["dad"] });
        assert_eq!(
            after(Rule::Edits, renumbered, &offered()).unwrap(),
            json!({ "key": "radio", "made": true, "edits": [], "edits-withheld": 2, "patch": "",
                "patch-withheld": true })
        );
    }

    /// A change that names a profile no station offers anywhere in its arguments is not asked of the node, whether the
    /// profile is there or not: in an action's `with`, among a binding's steps, as a key of a map `profiles`.
    #[test]
    fn a_change_that_names_a_private_profile_anywhere_is_not_asked() {
        let asked = |value: Value| before(Rule::Edits, &arguments(value), &offered());
        let switch =
            |profile: &str| json!({ "do": "profile.switch", "with": { "profile": profile } });
        assert_eq!(
            asked(json!({ "screen": "home", "content": { "action": switch("dad") } })),
            Some(NOT_OFFERED)
        );
        assert_eq!(
            asked(
                json!({ "screen": "home", "tile": "t", "gesture": "press", "action": [switch("mia"), switch("dad")] })
            ),
            Some(NOT_OFFERED)
        );
        assert_eq!(
            asked(json!({ "behaviour": "core.next", "value": { "profiles": { "dad": "none" } } })),
            Some(NOT_OFFERED)
        );
        assert_eq!(
            asked(json!({ "screen": "home", "content": { "action": switch("mia") } })),
            None
        );
        // Every field that names a profile, as the node reads them: a behaviour's value, a tile's action.
        assert_eq!(
            asked(json!({ "behaviour": "core.favourites", "value": { "favourites-of": "dad" } })),
            Some(NOT_OFFERED)
        );
        assert_eq!(
            asked(json!({ "screen": "home",
                "content": { "action": { "do": "play", "with": { "favourites-of": "dad" } } } })),
            Some(NOT_OFFERED)
        );
        assert_eq!(
            asked(
                json!({ "behaviour": "x.y", "value": { "selectable-profiles": ["mia", "dad"] } })
            ),
            Some(NOT_OFFERED)
        );
        assert_eq!(
            asked(json!({ "behaviour": "x.y", "value": { "default-profile": "dad" } })),
            Some(NOT_OFFERED)
        );
    }

    /// A tile that names a profile no station offers is listed under its key, as the household wrote it, with the
    /// profile's key read `private`; a change whose edits reach such a profile is not answered, made or not.
    #[test]
    fn a_tile_or_a_change_names_no_private_profile() {
        let switch = |profile: &str| {
            json!({ "tile": profile, "order": 10, "label": profile, "profiles": [profile],
                    "content": { "action": { "do": "profile.switch", "with": { "profile": profile } } } })
        };
        let screen = json!({ "screen": "home", "tiles": [switch("dad"), switch("mia"), { "tile": "radio", "order": 30 }] });
        let given = after(Rule::Tiles, screen, &offered()).unwrap();
        let masked = json!({ "tile": "dad", "order": 10, "label": "dad", "profiles": ["private"],
                "content": { "action": { "do": "profile.switch", "with": { "profile": "private" } } } });
        assert_eq!(given["tiles"][0], masked);
        assert_eq!(given["tiles"][1], switch("mia"));
        assert_eq!(given["tiles"][2], json!({ "tile": "radio", "order": 30 }));

        let edited = |profile: &str| {
            json!({ "key": "radio", "made": true, "edits": [
                { "set": { "path": ["screens", "home", "placements", "radio", "label"], "value": "Radio" } },
                { "drop": { "path": ["profiles", profile, "screens"] } },
            ] })
        };
        assert_eq!(
            after(Rule::Edits, edited("dad"), &offered()),
            Err(EDITS_OF_PRIVATE)
        );
        assert_eq!(
            after(Rule::Edits, edited("mia"), &offered()),
            Ok(edited("mia"))
        );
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

    /// An assistant asks for the placements not pressed only about a profile a station offers, and every call without
    /// one is refused in the same words, whatever the household's profiles, so that the refusal tells nothing of them.
    #[test]
    fn unused_placements_are_asked_about_one_profile_a_station_offers() {
        let asking =
            |arguments: Value| before(Rule::Unused, arguments.as_object().unwrap(), &offered());
        assert_eq!(asking(json!({ "profile": "dad" })), Some(NOT_OFFERED));
        assert_eq!(asking(json!({ "profile": "mia" })), None);
        assert_eq!(
            asking(json!({ "from": "2026-12-08" })),
            Some(PROFILE_NEEDED)
        );
        assert_eq!(asking(json!({ "profile": null })), Some(PROFILE_NEEDED));
        let unused = |profile: &str| {
            json!({ "profile": profile, "profiles": [profile], "not-counted": [], "placements": [
                { "screen": "stories", "placement": "sam", "profiles": [profile] },
            ] })
        };
        assert_eq!(
            after(Rule::Unused, unused("dad"), &offered()),
            Err(ACTIVE_IS_PRIVATE)
        );
        assert_eq!(
            after(Rule::Unused, unused("mia"), &offered()),
            Ok(unused("mia"))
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
        // The kitchen's output and surfaces are not said.
        let overview = json!({
            "stations": ["hall", "kitchen"],
            "station-details": [{ "station": "hall", "output": "speaker", "surfaces": ["deck"] }],
        });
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
                stations: [
                    ("hall".into(), station("dad", "speaker", "deck")),
                    (
                        "kitchen".into(),
                        Station {
                            active: "leo".into(),
                            ..Station::default()
                        }
                    ),
                ]
                .into(),
                first: Some("hall".into()),
            })
        );
        // A station whose profiles are not said leaves the offer unknown.
        assert_eq!(super::offered(&overview, |_| None), None);
        assert_eq!(super::offered(&json!({}), |_| None), None);
    }

    /// A call without a profile is about the active profile of its station, or of the node's first: it is not asked
    /// while that is a private profile, as the node would run it as that profile.
    #[test]
    fn a_call_about_a_private_active_profile_is_not_asked() {
        let asking = |given: Value| before(Rule::AboutActive, &arguments(given), &offered());
        assert_eq!(asking(json!({ "station": "hall" })), Some(ACTIVE_NOT_ASKED));
        assert_eq!(
            asking(json!({ "station": "hall", "profile": null })),
            Some(ACTIVE_NOT_ASKED)
        );
        assert_eq!(asking(json!({})), Some(ACTIVE_NOT_ASKED));
        // Without a station it is about the first, whatever another station listens as.
        let mut kitchen_first = offered();
        kitchen_first.first = Some("kitchen".into());
        assert_eq!(before(Rule::AboutActive, &Map::new(), &kitchen_first), None);
        let hall = arguments(json!({ "station": "hall" }));
        assert_eq!(
            before(Rule::AboutActive, &hall, &kitchen_first),
            Some(ACTIVE_NOT_ASKED)
        );
        assert_eq!(asking(json!({ "station": "kitchen" })), None);
        assert_eq!(asking(json!({ "station": "hall", "profile": "mia" })), None);
        assert_eq!(
            asking(json!({ "station": "hall", "profile": "dad" })),
            Some(NOT_OFFERED)
        );
        // A station the node does not have is the node's to refuse.
        assert_eq!(asking(json!({ "station": "attic" })), None);
        let mut public = offered();
        public.unnamed.clear();
        public.stations.get_mut("hall").unwrap().active = "family".into();
        assert_eq!(before(Rule::AboutActive, &Map::new(), &public), None);
        // Without a profile, the answer names the station's.
        assert_eq!(
            after(
                Rule::AboutActive,
                json!({ "profile": "dad", "items": [] }),
                &offered()
            ),
            Err(ACTIVE_IS_PRIVATE)
        );
    }

    /// The surfaces of a station that listens as a private profile show its screens, and a press on them acts for it.
    #[test]
    fn the_surfaces_of_a_private_profile_are_neither_read_nor_pressed() {
        let deck = arguments(json!({ "surface": "deck", "key": 0 }));
        let shelf = arguments(json!({ "surface": "shelf", "key": 0 }));
        assert_eq!(
            before(Rule::Screen, &deck, &offered()),
            Some(SCREEN_OF_PRIVATE)
        );
        assert_eq!(
            before(Rule::Press, &deck, &offered()),
            Some(PRESS_FOR_PRIVATE)
        );
        assert_eq!(before(Rule::Screen, &shelf, &offered()), None);
        assert_eq!(before(Rule::Press, &shelf, &offered()), None);
        assert_eq!(offered().output_of("shelf"), Some("radio"));
        // A surface the node does not name is the node's to refuse.
        let attic = arguments(json!({ "surface": "attic" }));
        assert_eq!(before(Rule::Press, &attic, &offered()), None);
    }

    /// A scene and a volume act on a station for its active profile: neither is asked while that is a private profile,
    /// whether the call names the station or its output.
    #[test]
    fn nothing_is_done_on_a_station_of_a_private_profile() {
        let asking = |given: Value| before(Rule::OnStation, &arguments(given), &offered());
        assert_eq!(
            asking(json!({ "station": "hall", "scene": "calm" })),
            Some(ON_PRIVATE)
        );
        assert_eq!(
            asking(json!({ "output": "speaker", "percent": 20 })),
            Some(ON_PRIVATE)
        );
        assert_eq!(
            asking(json!({ "station": "kitchen", "scene": "calm" })),
            None
        );
        assert_eq!(asking(json!({ "output": "radio", "percent": 20 })), None);
        // A station or an output the node does not name is the node's to refuse.
        assert_eq!(asking(json!({ "station": "attic", "scene": "calm" })), None);
        assert_eq!(asking(json!({ "output": "attic", "percent": 20 })), None);
        assert_eq!(
            after(Rule::OnStation, Value::Null, &offered()),
            Ok(Value::Null)
        );
    }

    /// A key of playback is not pressed on an output whose station listens as a private profile, nor on one that plays
    /// a private profile's session while its station listens as a profile a station offers.
    #[test]
    fn no_key_of_playback_acts_on_a_private_profile_s_session() {
        let asking = |given: Value| before(Rule::OnPlayback, &arguments(given), &offered());
        assert_eq!(asking(json!({ "output": "speaker" })), Some(ON_PRIVATE));
        assert_eq!(asking(json!({ "output": "radio" })), None);
        let now = |owner: Option<&str>| match owner {
            Some(owner) => json!({ "now": { "state": "paused", "owner": owner } }),
            None => json!({ "now": null }),
        };
        // Mia listens in the kitchen, where dad's session is still paused: it is not gone on with.
        assert_eq!(
            plays_for_unnamed(Some(&now(Some("dad"))), &offered()),
            Some(PLAYS_FOR_PRIVATE)
        );
        // The household's own profile, which no station offers, counts as private too.
        assert_eq!(
            plays_for_unnamed(Some(&now(Some("household"))), &offered()),
            Some(PLAYS_FOR_PRIVATE)
        );
        assert_eq!(plays_for_unnamed(Some(&now(Some("mia"))), &offered()), None);
        // Nothing of Jukelet's plays, as where someone else plays, which `playback.now-playing` does not report: nothing
        // of a profile's to guard.
        assert_eq!(plays_for_unnamed(Some(&now(None)), &offered()), None);
        // What the output let go of while paused is played again for its owner by a going on.
        let left = |owner: &str| json!({ "now": null, "left-owner": owner });
        assert_eq!(
            plays_for_unnamed(Some(&left("dad")), &offered()),
            Some(PLAYS_FOR_PRIVATE)
        );
        assert_eq!(plays_for_unnamed(Some(&left("mia")), &offered()), None);
        // What the node did not say is not taken for nothing: no answer, one still pending, a session without an
        // owner, an answer without `now`.
        for unread in [
            None,
            Some(json!({ "state": "pending" })),
            Some(json!({ "now": { "state": "playing" } })),
            Some(json!({ "output": "speaker" })),
        ] {
            assert_eq!(
                plays_for_unnamed(unread.as_ref(), &offered()),
                Some(OWNER_UNKNOWN),
                "{unread:?}"
            );
        }
    }

    /// A screen as the node words it while the speaker plays the radio: its key and the now-playing key are lit.
    fn shown(live: &str, state: &str) -> Value {
        json!({ "screen": "stories", "name": "Stories", "keys": [
            { "tile": "a1", "label": "Radio", "live": live, "text": format!("Radio, {state}, favourite"),
              "double-press": false },
            { "tile": "b2", "label": "Made-up Radio", "live": live, "artwork-as-given": true, "double-press": false,
              "text": format!("now playing, Made-up Radio, {state}, for another profile") },
            { "tile": "c3", "label": "Sam", "live": "idle", "text": "Sam", "double-press": false },
        ] })
    }

    fn playing(item: &str, owner: &str) -> Option<Value> {
        Some(json!({ "output": "speaker", "now": {
            "item": item, "title": "Made-up Radio", "state": "playing", "owner": owner,
        } }))
    }

    const RADIO: &str = "itm_0000000000000000000000000a";
    const SAM: &str = "itm_0000000000000000000000000b";

    /// Keys lit by a private profile's session say nothing of what plays, nor does any key's image.
    #[test]
    fn a_screen_says_nothing_of_what_a_private_profile_plays() {
        let masked = |owner: &str| {
            json!({ "screen": "stories", "name": "Stories", "keys": [
                { "tile": "", "label": "Radio", "live": "idle", "text": "Radio, favourite", "double-press": false },
                { "tile": "", "label": "", "live": "playing", "text": format!("now playing, playing{owner}"),
                  "double-press": false },
                { "tile": "", "label": "Sam", "live": "idle", "text": "Sam", "double-press": false },
            ] })
        };
        let lit = shown("playing", "playing");
        let dads = [playing(RADIO, "dad"), playing(RADIO, "dad")];
        assert_eq!(
            screen(lit.clone(), &dads, &offered()),
            masked(", for private")
        );
        // A session that was Mia's before the screen and is Dad's after it is not named either.
        let changed = [playing(RADIO, "mia"), playing(RADIO, "dad")];
        assert_eq!(
            screen(lit.clone(), &changed, &offered()),
            masked(", for private")
        );
        // Answers that do not say the same, or one not given, name no owner and give no title.
        let changed = [playing(SAM, "mia"), playing(RADIO, "mia")];
        assert_eq!(screen(lit.clone(), &changed, &offered()), masked(""));
        assert_eq!(
            screen(lit.clone(), &[None, playing(RADIO, "mia")], &offered()),
            masked("")
        );
        // What Mia plays is given whole.
        let mias = [playing(RADIO, "mia"), playing(RADIO, "mia")];
        assert_eq!(screen(lit.clone(), &mias, &offered()), lit);
        // A screen that shows nothing lit is given whole, also while a private profile's session plays.
        let idle = json!({ "screen": "stories", "keys": [
            { "tile": "c3", "label": "Sam", "live": "idle", "text": "Sam", "double-press": false },
        ] });
        assert_eq!(screen(idle.clone(), &dads, &offered()), idle);
    }

    /// While the output plays nothing of Jukelet's, a lit key shows what someone else plays there, which is given, or
    /// a start that did not play, whose profile no answer says, which is not.
    #[test]
    fn a_screen_gives_what_no_profile_plays_and_no_start_that_did_not_play() {
        let silent = [
            Some(json!({ "output": "speaker" })),
            Some(json!({ "output": "speaker" })),
        ];
        let foreign = shown("playing", "playing");
        assert_eq!(screen(foreign.clone(), &silent, &offered()), foreign);
        let failed = screen(shown("failed", "did not play"), &silent, &offered());
        assert_eq!(failed["keys"][0]["text"], "Radio, favourite");
        assert_eq!(failed["keys"][0]["live"], "idle");
        assert_eq!(failed["keys"][1]["text"], "now playing, did not play");
        assert!(!failed.to_string().contains("Made-up Radio"), "{failed}");
    }

    /// The bridge does not know the folder of the household's documents: it judges each document by its whole path,
    /// so a folder named after a profile it is not told of is not read, also where the node did not judge it, as an
    /// older one does not.
    #[test]
    fn a_document_in_a_folder_named_after_an_untold_profile_is_withheld() {
        let origin = |document: &str| json!({ "path": ["screens", "stories"], "layer": "files", "document": document, "line": 3, "column": 1 });
        let mut answer = json!({
            "configuration": {
                "profiles": {
                    "family": { "name": "Family", "home": "stories", "screens": ["stories"] },
                },
                "screens": { "stories": { "name": "Stories", "placements": {} } },
            },
            "origins": [
                origin("/home/x/jukelet/household.yaml"),
                origin("/home/x/jukelet/profiles/dad/screens.yaml"),
            ],
        });
        configuration(&mut answer, &offered(), None);
        let origins = answer["origins"].as_array().unwrap();
        assert_eq!(origins[0]["document"], "/home/x/jukelet/household.yaml");
        assert_eq!(origins[0]["line"], 3);
        assert_eq!(
            origins[1]["document"],
            crate::config::withheld::WITHHELD_DOCUMENT
        );
        assert!(origins[1].get("line").is_none(), "{answer}");
    }

    /// Where the node judged the documents for an assistant, within the folder of the household's documents, the bridge
    /// does not judge their whole paths again: a folder they lie in, named as a profile is, withholds none of them.
    #[test]
    fn a_document_the_node_judged_is_not_judged_again() {
        let answer = |judged: bool| {
            let mut answer = json!({
                "configuration": {
                    "profiles": {
                        "family": { "name": "Family", "home": "stories", "screens": ["stories"] },
                    },
                    "screens": { "stories": { "name": "Stories", "placements": {} } },
                },
                "origins": [{
                    "path": ["screens", "stories"],
                    "layer": "files",
                    "document": "/home/dad/jukelet/home.yaml",
                    "line": 3,
                }],
            });
            if judged {
                answer["judged-for-assistant"] = json!(true);
            }
            configuration(&mut answer, &offered(), None);
            answer["origins"][0]["document"].clone()
        };
        assert_eq!(answer(true), "/home/dad/jukelet/home.yaml");
        assert_eq!(answer(false), crate::config::withheld::WITHHELD_DOCUMENT);
    }

    /// The arguments of a call held for a person name a profile no station offers, Grandma's, neither as the key of an
    /// entry of a map `profiles`, as a tile's behaviours for her, nor in an edit's path through such a map.
    #[test]
    fn a_call_s_arguments_name_no_unoffered_profile_by_a_map_key() {
        let mut arguments = json!({ "edits": [
            { "set": {
                "path": ["screens", "stories", "placements", "radio", "behaviours"],
                "value": { "profiles": { "grandma": { "core.next": "group" }, "mia": { "core.next": "artist" } } },
            } },
            { "drop": { "path": ["screens", "stories", "behaviours", "profiles", "grandma", "core.next"] } },
            { "drop": { "path": ["screens", "grandma", "name"] } },
        ] });
        masked(&mut arguments, false, &offered(), None);
        assert_eq!(
            arguments["edits"][0]["set"]["value"]["profiles"],
            json!({ "private": { "core.next": "group" }, "mia": { "core.next": "artist" } })
        );
        assert_eq!(
            arguments["edits"][1]["drop"]["path"],
            json!([
                "screens",
                "stories",
                "behaviours",
                "profiles",
                "private",
                "core.next"
            ])
        );
        // A screen keyed as the profile is that screen's.
        assert_eq!(
            arguments["edits"][2]["drop"]["path"],
            json!(["screens", "grandma", "name"])
        );
    }

    /// A map `profiles` that is not keyed by profiles, as a screen keyed `profiles`, is shown as written in a held
    /// call's arguments; the household's section `profiles` set whole is keyed by them.
    #[test]
    fn a_screen_keyed_profiles_in_a_call_s_arguments_is_shown_as_written() {
        let screen =
            json!({ "name": "Profiles", "placements": { "grandma": { "label": "Grandma" } } });
        let mut arguments = json!({ "edits": [
            { "set": { "path": ["screens"], "value": { "profiles": screen.clone() } } },
            { "set": { "path": [], "value": { "profiles": { "grandma": { "name": "G" }, "mia": { "name": "M" } } } } },
        ] });
        masked(&mut arguments, false, &offered(), None);
        assert_eq!(arguments["edits"][0]["set"]["value"]["profiles"], screen);
        assert_eq!(
            arguments["edits"][1]["set"]["value"]["profiles"],
            json!({ "private": { "name": "G" }, "mia": { "name": "M" } })
        );
    }
}
