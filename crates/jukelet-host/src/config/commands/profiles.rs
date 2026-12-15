//! `profile.*`: a profile's settings and its screens, each made into the edits of `config.change`.

use super::{
    Compiled, Context, Written, free_key, icon_value, key_from, no_such_profile, profile_screens,
    refused, remove, replacing, screen, set, under,
};
use crate::config::withheld::{keyed_by_profiles, profiles_named, stand_in};
use jukelet_api::error::Error;
use jukelet_api::profile::{
    AttachScreen, CreateProfile, DetachScreen, ProfilePart, ProfileReturn, RemoveProfile, SetHome,
    UpdateProfile,
};
use jukelet_core::profile::HOUSEHOLD;

/// The words the configuration or the node takes in place of a profile's key, which no profile is made with: the
/// household's own profile, the active profile of `play`, and the active profile of `favourites-of`. What stands for a
/// private profile's key, `private` and `private-` with a number, is refused by the configuration ([`stand_in`]).
const RESERVED: [&str; 3] = [HOUSEHOLD, "active", "profile"];
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

fn profiles(written: &Written) -> Option<&Map<String, Value>> {
    written.get("profiles").and_then(Value::as_object)
}

/// The profile `key` as written, or the refusal of one there is not, which is also the refusal of one the caller may
/// not be told of: the node asks that before a command is made into edits.
fn profile<'a>(written: &'a Written, key: &str) -> Result<&'a Map<String, Value>, Error> {
    (profiles(written).and_then(|profiles| profiles.get(key)))
        .and_then(Value::as_object)
        .ok_or_else(|| no_such_profile(key))
}

/// The refusal of a key a new profile cannot have, said alike whoever has it: a profile the caller is told of, one it
/// may not be told of, or one a pack or the defaults have that the household took away. That the key is in use is all
/// it tells (D670).
fn key_taken(key: &str) -> Error {
    refused(
        "key-taken",
        format!(
            "the key '{key}' is in use, or kept by a pack or the defaults; give the new profile another key"
        ),
    )
}

fn return_value(given: &ProfileReturn) -> Value {
    let mut value = Map::new();
    value.insert(
        "after-inactivity".into(),
        json!(given.after_inactivity.clone()),
    );
    if given.stay_while_own_session_plays {
        value.insert("stay-while-own-session-plays".into(), json!(true));
    }
    Value::Object(value)
}

/// `profile.create`.
pub fn create_profile(
    written: &Written,
    command: &CreateProfile,
    context: &Context,
) -> Result<Compiled, Error> {
    // Taken: a key the documents write, the node runs (the household's own profile, which the core makes where the
    // documents write none) or a pack or the defaults keep, and the words the configuration takes in place of a
    // profile's key.
    let taken = |key: &str| {
        RESERVED.contains(&key)
            || stand_in(key)
            || (context.runs)(key)
            || profiles(written).is_some_and(|profiles| profiles.contains_key(key))
            || under(context.below, &["profiles", key]).is_some()
    };
    let key = match &command.profile {
        Some(key) if taken(&key.to_string()) => return Err(key_taken(&key.to_string())),
        Some(key) => key.to_string(),
        // A name whose key would stand for a private profile's, as "Private", which every number after it does too, is
        // given a key of its own kind: `profile-2` and on.
        None => {
            let name = (key_from(&command.name).is_none_or(|key| !stand_in(&key)))
                .then_some(command.name.as_str());
            free_key(name, "profile", taken)
        }
    };
    let home = command.home.to_string();
    screen(written, &home)?;
    let mut value = Map::new();
    value.insert("name".into(), json!(command.name));
    value.insert("home".into(), json!(home));
    if let Some(listed) = &command.screens {
        let mut list = vec![home.clone()];
        for screen_key in listed {
            let screen_key = screen_key.to_string();
            screen(written, &screen_key)?;
            if !list.contains(&screen_key) {
                list.push(screen_key);
            }
        }
        value.insert("screens".into(), json!(list));
    }
    if let Some(icon) = &command.icon {
        value.insert("icon".into(), icon_value(icon)?);
    }
    if let Some(language) = &command.language {
        value.insert("language".into(), json!(language));
    }
    if let Some(voice) = &command.voice {
        value.insert("voice".into(), json!(voice.to_string()));
    }
    if let Some(max) = command.volume_max {
        value.insert("volume".into(), json!({ "max": max }));
    }
    if let Some(history) = command.history {
        value.insert("history".into(), json!(history));
    }
    if let Some(statistics) = command.statistics {
        value.insert("statistics".into(), json!(statistics));
    }
    if let Some(given) = &command.return_to_default {
        value.insert("return".into(), return_value(given));
    }
    Ok(Compiled {
        edits: vec![set(&["profiles", &key], Value::Object(value))],
        creates: Some(key.clone()),
        key,
        ..Compiled::default()
    })
}

/// The members of a profile a part of it is written as.
fn part_field(part: ProfilePart) -> &'static str {
    match part {
        ProfilePart::Icon => "icon",
        ProfilePart::Language => "language",
        ProfilePart::Voice => "voice",
        ProfilePart::VolumeMax => "volume",
        ProfilePart::History => "history",
        ProfilePart::Statistics => "statistics",
        ProfilePart::Return => "return",
    }
}

/// `profile.update`.
pub fn update_profile(
    written: &Written,
    command: &UpdateProfile,
    context: &Context,
) -> Result<Compiled, Error> {
    let key = command.profile.to_string();
    let found = profile(written, &key)?;
    let given = |part: ProfilePart| match part {
        ProfilePart::Icon => command.icon.is_some(),
        ProfilePart::Language => command.language.is_some(),
        ProfilePart::Voice => command.voice.is_some(),
        ProfilePart::VolumeMax => command.volume_max.is_some(),
        ProfilePart::History => command.history.is_some(),
        ProfilePart::Statistics => command.statistics.is_some(),
        ProfilePart::Return => command.return_to_default.is_some(),
    };
    if let Some(part) = command.unset.iter().find(|part| given(**part)) {
        return Err(refused(
            "malformed",
            format!(
                "the profile's {} is either given or unset, not both",
                part_field(*part)
            ),
        ));
    }
    let below = |field: &str| under(context.below, &["profiles", &key, field]);
    let mut edits = Vec::new();
    if let Some(name) = &command.name {
        edits.push(set(&["profiles", &key, "name"], json!(name)));
    }
    if let Some(icon) = &command.icon {
        edits.push(set(
            &["profiles", &key, "icon"],
            replacing(below("icon"), icon_value(icon)?),
        ));
    }
    if let Some(language) = &command.language {
        edits.push(set(&["profiles", &key, "language"], json!(language)));
    }
    if let Some(voice) = &command.voice {
        edits.push(set(&["profiles", &key, "voice"], json!(voice.to_string())));
    }
    if let Some(max) = command.volume_max {
        edits.push(set(&["profiles", &key, "volume", "max"], json!(max)));
    }
    if let Some(history) = command.history {
        edits.push(set(&["profiles", &key, "history"], json!(history)));
    }
    if let Some(statistics) = command.statistics {
        edits.push(set(&["profiles", &key, "statistics"], json!(statistics)));
    }
    if let Some(given) = &command.return_to_default {
        edits.push(set(
            &["profiles", &key, "return"],
            replacing(below("return"), return_value(given)),
        ));
    }
    for part in &command.unset {
        let field = part_field(*part);
        if found.contains_key(field) {
            edits.push(remove(&["profiles", &key, field]));
        }
    }
    Ok(Compiled {
        key,
        edits,
        ..Compiled::default()
    })
}

/// Where a value of `merged` that names `profile` is, said as a refusal says it: `the station 'kitchen'`, `the rule
/// 'r'`, or the dotted path of the entity for what has no word of its own. A profile the caller may not be told of
/// is "a profile".
fn naming(section: &str, entity: Option<&str>, hidden: &dyn Fn(&str) -> bool) -> String {
    let Some(entity) = entity else {
        return match section {
            "household" => "the household's settings".into(),
            other => format!("'{other}'"),
        };
    };
    match section {
        "stations" => format!("the station '{entity}'"),
        "rules" => format!("the rule '{entity}'"),
        "screens" => format!("the screen '{entity}'"),
        "collections" => format!("the collection '{entity}'"),
        "scenes" => format!("the scene '{entity}'"),
        "modes" => format!("the mode '{entity}'"),
        "templates" => format!("the layout template '{entity}'"),
        "series" => format!("the series '{entity}'"),
        "integrations" => format!("the integration '{entity}'"),
        "profiles" if hidden(entity) => "a profile".into(),
        "profiles" => format!("the profile '{entity}'"),
        other => format!("'{other}.{entity}'"),
    }
}

/// The paths of the maps `profiles` that key a value by `profile`, at any depth below the top of the configuration and
/// outside the profile's own entry: a screen's, a tile's, an item's, a mode's or a collection's values for one profile.
fn keyed_by(value: &Value, path: &mut Vec<String>, profile: &str, found: &mut Vec<Vec<String>>) {
    let Value::Object(map) = value else {
        return;
    };
    for (key, inner) in map {
        path.push(key.clone());
        if keyed_by_profiles(path)
            && let Some(keyed) = inner.as_object()
            && keyed.contains_key(profile)
        {
            let mut at = path.clone();
            at.push(profile.to_owned());
            found.push(at);
        }
        keyed_by(inner, path, profile, found);
        path.pop();
    }
}

/// `profile.remove`. The values the household keeps for the profile on screens, tiles, items, modes and collections
/// (`behaviours.profiles.<profile>`, `items.<item>.profiles.<profile>`) go with it, as [`Compiled::detached`] edits,
/// checked as `config.change` checks them; anything else that names it refuses the removal with `profile-in-use`.
pub fn remove_profile(
    written: &Written,
    command: &RemoveProfile,
    context: &Context,
) -> Result<Compiled, Error> {
    let key = command.profile.to_string();
    profile(written, &key)?;
    let mut keyed = Vec::new();
    let mut root = Vec::new();
    for (section, value) in written {
        if section == "profiles" {
            continue;
        }
        root.push(section.clone());
        keyed_by(value, &mut root, &key, &mut keyed);
        root.pop();
    }
    // What remains once those values are gone, and the profile's own entry, may name it nowhere else.
    let mut rest = written.clone();
    for path in &keyed {
        let (last, parent) = path.split_last().expect("a path has keys");
        let mut value = rest.get_mut(&parent[0]);
        for step in &parent[1..] {
            value = value.and_then(|value| value.get_mut(step));
        }
        if let Some(Value::Object(map)) = value {
            map.remove(last);
        }
    }
    for (section, value) in &rest {
        let entities: Vec<(Option<&str>, &Value)> = match value.as_object() {
            Some(map) if section != "household" => map
                .iter()
                .map(|(key, value)| (Some(key.as_str()), value))
                .collect(),
            _ => vec![(None, value)],
        };
        for (entity, value) in entities {
            if section == "profiles" && entity == Some(key.as_str()) {
                continue;
            }
            let mut named = BTreeSet::new();
            // Read as the member it is, so that a station's `default-profile` names its profile.
            let member = entity.unwrap_or(section);
            profiles_named(
                &Value::Object(Map::from_iter([(member.to_owned(), value.clone())])),
                &mut named,
            );
            // The keys of the section `profiles` are the profiles themselves, which name no other.
            if section == "profiles" {
                named.clear();
                profiles_named(value, &mut named);
            }
            if named.contains(&key) {
                return Err(refused(
                    "profile-in-use",
                    format!(
                        "the profile '{key}' cannot be removed: {} names it",
                        naming(section, entity, context.hidden)
                    ),
                ));
            }
        }
    }
    let detached = (keyed.iter())
        .map(|path| {
            let keys: Vec<&str> = path.iter().map(String::as_str).collect();
            remove(&keys)
        })
        .collect();
    Ok(Compiled {
        edits: vec![remove(&["profiles", &key])],
        detached,
        key,
        ..Compiled::default()
    })
}

/// `profile.attach-screen`: nothing for a profile without a list, which has every screen.
pub fn attach_screen(written: &Written, command: &AttachScreen) -> Result<Compiled, Error> {
    let key = command.profile.to_string();
    let screen_key = command.screen.to_string();
    screen(written, &screen_key)?;
    let (mut list, listed) = profile_screens(written, &key)?;
    let has = |entry: &Value| {
        entry.as_str() == Some(&screen_key)
            || entry.get("screen").and_then(Value::as_str) == Some(&screen_key)
    };
    let edits = match listed && !list.iter().any(has) {
        true => {
            list.push(json!(screen_key));
            vec![set(&["profiles", &key, "screens"], Value::Array(list))]
        }
        false => Vec::new(),
    };
    Ok(Compiled {
        key,
        edits,
        ..Compiled::default()
    })
}

/// `profile.detach-screen`.
pub fn detach_screen(written: &Written, command: &DetachScreen) -> Result<Compiled, Error> {
    let key = command.profile.to_string();
    let screen_key = command.screen.to_string();
    let found = profile(written, &key)?;
    screen(written, &screen_key)?;
    let (list, listed) = profile_screens(written, &key)?;
    if !listed {
        return Err(refused(
            "screens-list-needed",
            format!("the profile '{key}' sees every screen; give it a list of its screens first"),
        ));
    }
    if found.get("home").and_then(Value::as_str) == Some(&screen_key) {
        return Err(refused(
            "screen-in-use",
            format!(
                "the screen '{screen_key}' is the home screen of the profile '{key}'; make another its home first"
            ),
        ));
    }
    let kept: Vec<Value> = (list.iter())
        .filter(|entry| {
            entry.as_str() != Some(&screen_key)
                && entry.get("screen").and_then(Value::as_str) != Some(&screen_key)
        })
        .cloned()
        .collect();
    let edits = match kept.len() == list.len() {
        true => Vec::new(),
        false => vec![set(&["profiles", &key, "screens"], Value::Array(kept))],
    };
    Ok(Compiled {
        key,
        edits,
        ..Compiled::default()
    })
}

/// `profile.set-home`.
pub fn set_home(written: &Written, command: &SetHome) -> Result<Compiled, Error> {
    let key = command.profile.to_string();
    let screen_key = command.screen.to_string();
    let found = profile(written, &key)?;
    screen(written, &screen_key)?;
    let (list, listed) = profile_screens(written, &key)?;
    let attached = list.iter().any(|entry| {
        entry.as_str() == Some(&screen_key)
            || entry.get("screen").and_then(Value::as_str) == Some(&screen_key)
    });
    if listed && !attached {
        return Err(refused(
            "screen-not-attached",
            format!(
                "the screen '{screen_key}' is not among the screens of the profile '{key}'; attach it first"
            ),
        ));
    }
    let edits = match found.get("home").and_then(Value::as_str) == Some(&screen_key) {
        true => Vec::new(),
        false => vec![set(&["profiles", &key, "home"], json!(screen_key))],
    };
    Ok(Compiled {
        key,
        edits,
        ..Compiled::default()
    })
}
