//! What of the configuration a caller of the API is not shown (F-CFG-6, threat model 4.8 and 4.9): what can grant
//! access, and the keys of the profiles it may not be told of.
//!
//! Secrets are kept apart from the configuration and named in it as `{ secret: <name> }`, but nothing stops a person
//! from writing one into a document: a password in a plugin's settings, a token in an address or a header. So what
//! `config.get` answers is the configuration with these values left out, each by a rule of what it is, not by a guess
//! of the household's:
//!
//! - a text value of a header of an HTTP request (`http-requests.<key>.headers.<name>`), where credentials go;
//! - every value of a member of a plugin's settings whose name says, by one of its words however they are written, that
//!   it holds a password, a token, a secret, a credential or a key, as `password`, `client-secret` or `privateKey`,
//!   unless it is a map that names a secret; `key` alone is the key of something, as a radio station's, and is shown.
//!   The keys of the household's own maps, as an item `secret-garden`, are names and are not read so;
//! - of every address in a text, what the node's log leaves out of it ([`jukelet_plugin_api::log::text`]): the name
//!   and password before its host, its query and fragment, and a segment of its path that looks like a token;
//! - a text that names a profile the caller may not be told of, as the value of `profile`, `profiles`,
//!   `default-profile`, `selectable-profiles` or `favourites-of` does, which reads `private`, as a device shows it;
//!   the same words as the key of a screen or an item elsewhere are that thing's.
//!
//! A secret written plainly elsewhere, as in a request's body or under a member named otherwise, is not recognised,
//! as the log does not recognise it.
//!
//! What belongs to profiles the caller may not be told of alone is left out whole ([`owned`], [`leave_out`]): a rule
//! written for one, and a screen that only such profiles have, whose keys and items would name them as surely as their
//! keys. Where a value is written is said without the document's name ([`withhold_documents`]) where the name has the
//! key of such a profile in it. A key or a name of a document the household chose that names someone otherwise, on
//! an entry other profiles share, is shown: it is that entry's name.

use jukelet_api::config::Edit;
use jukelet_api::error::{Error, ErrorKind};
use jukelet_plugin_api::log;
use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// What stands for a value that can grant access, as the node's log writes it.
pub const SECRET: &str = "[secret]";

/// What stands for the key of a profile the caller may not be told of, as a device shows it.
pub const PRIVATE: &str = "private";

/// What stands for the name of a document where it is not said.
pub const WITHHELD_DOCUMENT: &str = "[withheld]";

/// Words of the name of a member that holds what grants access, in lower case.
const CREDENTIAL_WORDS: [&str; 14] = [
    "password",
    "passwords",
    "passwd",
    "passphrase",
    "pass",
    "pwd",
    "secret",
    "secrets",
    "token",
    "tokens",
    "credential",
    "credentials",
    "authorization",
    "auth",
];

/// The words of a member's name, in lower case: parted at `-`, `_`, `.` and white space, and where a lower-case
/// letter or a digit is followed by an upper-case one, as `privateKey` is `private` and `key`.
fn words(name: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut before: Option<char> = None;
    for c in name.chars() {
        let boundary = matches!(c, '-' | '_' | '.') || c.is_whitespace();
        let camel =
            c.is_uppercase() && before.is_some_and(|b| b.is_lowercase() || b.is_ascii_digit());
        if (boundary || camel) && !word.is_empty() {
            words.push(core::mem::take(&mut word));
        }
        if !boundary {
            word.extend(c.to_lowercase());
        }
        before = Some(c);
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// Whether a member of this name holds what grants access: one of its words is a credential's, or ends in `key` as
/// `apikey` does, or it is `key` after another word, as `access-key` and `privateKey` are, a number after it or not. A name that is `key` alone
/// is the key of something, as a radio station's or a feed's in their plugins' settings, and is shown.
fn credential(name: &str) -> bool {
    let words = words(name);
    (words.iter().enumerate()).any(|(index, word)| {
        // A number after a word, as `key2`, is one of several.
        let word = word.trim_end_matches(|c: char| c.is_ascii_digit());
        CREDENTIAL_WORDS.contains(&word)
            || (word.ends_with("key") && word != "key")
            || (word == "key" && index > 0)
    })
}

/// Whether a value names a secret, `{ secret: <name> }`, which is no secret itself.
fn names_a_secret(value: &Value) -> bool {
    matches!(value, Value::Object(map) if map.len() == 1 && map.get("secret").is_some_and(Value::is_string))
}

/// Leaves out of `document` what the rules of this module say, in place, and puts the path of each value it changed
/// into `withheld`. `hidden` are the keys of the profiles the caller may not be told of.
pub fn withhold(
    document: &mut Map<String, Value>,
    hidden: &BTreeSet<String>,
    withheld: &mut Vec<Vec<String>>,
) {
    withhold_untold(document, &|key| !hidden.contains(key), withheld);
}

/// [`withhold`] with the profiles the caller may be told of, `told`, in place of those it may not: every other key
/// where a profile is named reads `private`. A parameter of a rule's template, as `$profile`, names no profile yet,
/// and a word the configuration takes in place of a key, as a rule's `play` for `active`, names none.
pub fn withhold_untold(
    document: &mut Map<String, Value>,
    told: &dyn Fn(&str) -> bool,
    withheld: &mut Vec<Vec<String>>,
) {
    let mut walk = Walk {
        path: Vec::new(),
        told,
        withheld,
        by_value: false,
    };
    for (key, value) in document.iter_mut() {
        walk.path.push(key.clone());
        walk.value(value, Within::default());
        walk.path.pop();
    }
}

/// Whether the value `value` set at `path` of the configuration holds what [`withhold`] leaves out of what a caller is
/// shown: what can grant access, as a password in a plugin's settings, a header of an HTTP request or an address with
/// a password in it. The keys of profiles are not asked about.
pub fn grants_access(path: &[String], value: &Value) -> bool {
    let mut document = value.clone();
    for key in path.iter().rev() {
        let mut map = Map::new();
        map.insert(key.clone(), document);
        document = Value::Object(map);
    }
    let Value::Object(mut document) = document else {
        return false;
    };
    let mut withheld = Vec::new();
    withhold(&mut document, &BTreeSet::new(), &mut withheld);
    !withheld.is_empty()
}

/// The entries of `document`, a whole configuration, that belong to profiles `untold` alone, by their paths
/// `[section, key]`: a rule written for one (`scope: { profile }`), and a screen that only such profiles have. A
/// profile has its `home` and its `screens`, or every screen where it lists none, so where a profile that is told of
/// lists none, no screen is one profile's. An untold profile also has, however deep, the screens a placement of one of
/// its own opens (`screen`); a told profile does not, as the core hides a placement that opens a screen the profile
/// does not see. A screen of the profiles is known only where `document` has them. A profile is judged by its key
/// alone: where `document` is an answer the node masked already, `untold` takes `private` for such a profile too, as
/// [`masked`] does, while in the household's own documents `private` may be a profile's key like any other.
pub fn owned(document: &Map<String, Value>, untold: &dyn Fn(&str) -> bool) -> Vec<Vec<String>> {
    let mut owned = Vec::new();
    let entries = |section: &str| document.get(section).and_then(Value::as_object);
    for (key, rule) in entries("rules").into_iter().flatten() {
        if let Some(profile) = rule.pointer("/scope/profile").and_then(Value::as_str)
            && untold(profile)
        {
            owned.push(vec!["rules".to_owned(), key.clone()]);
        }
    }
    if let Some(profiles) = entries("profiles") {
        let screens = entries("screens");
        let all: BTreeSet<&str> = (screens.into_iter().flatten())
            .map(|(key, _)| key.as_str())
            .collect();
        // What a profile sees: its home and its screens, or every screen where it lists none.
        let sees = |profile: &Value| -> Option<BTreeSet<String>> {
            let listed = profile.get("screens").and_then(Value::as_array)?;
            let named = (listed.iter()).filter_map(|entry| {
                (entry.as_str()).or_else(|| entry.get("screen").and_then(Value::as_str))
            });
            let home = profile.get("home").and_then(Value::as_str);
            Some(named.chain(home).map(str::to_owned).collect())
        };
        // The screens the placements of `screen` open.
        let jumps = |screen: &str| -> Vec<String> {
            (screens.and_then(|screens| screens.get(screen)))
                .and_then(|screen| screen.get("placements"))
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .filter_map(|(_, placement)| placement.get("screen").and_then(Value::as_str))
                .map(str::to_owned)
                .collect()
        };
        let mut told_sees: BTreeSet<String> = BTreeSet::new();
        let mut told_all = false;
        let mut reached: BTreeSet<String> = BTreeSet::new();
        for (key, profile) in profiles {
            match (untold(key), sees(profile)) {
                (false, None) => told_all = true,
                (false, Some(seen)) => told_sees.extend(seen),
                (true, None) => reached.extend(all.iter().map(|key| (*key).to_owned())),
                (true, Some(seen)) => {
                    // A screen opened from one of its own is the untold profile's too, however deep, as the
                    // household wrote it for it; the core hides such a placement where the profile does not see
                    // the screen, so it reads the same.
                    let mut open: Vec<String> = seen.into_iter().collect();
                    while let Some(screen) = open.pop() {
                        if reached.insert(screen.clone()) {
                            open.extend(jumps(&screen));
                        }
                    }
                }
            }
        }
        if !told_all {
            for screen in all {
                if reached.contains(screen) && !told_sees.contains(screen) {
                    owned.push(vec!["screens".to_owned(), screen.to_owned()]);
                }
            }
        }
    }
    owned
}

/// What is untold in an answer the node masked already: what `untold` says, and `private`, which the node wrote in
/// place of a profile the caller may not be told of.
pub fn masked(untold: &dyn Fn(&str) -> bool) -> impl Fn(&str) -> bool + '_ {
    move |key| key == PRIVATE || untold(key)
}

/// Leaves the entries `owned` ([`owned`]) out of `document`, keys and all, and says of each only that something of
/// its section is withheld, by the section's path; what was withheld within one is no longer said. A placement shown
/// that opens a screen left out reads `private` there, and is withheld by its path.
pub fn leave_out(
    document: &mut Map<String, Value>,
    owned: &[Vec<String>],
    withheld: &mut Vec<Vec<String>>,
) {
    for path in owned {
        let [section, key] = path.as_slice() else {
            continue;
        };
        let entries = document.get_mut(section).and_then(Value::as_object_mut);
        if entries.and_then(|entries| entries.remove(key)).is_none() {
            continue;
        }
        withheld.retain(|within| !within.starts_with(path));
        let neutral = vec![section.clone()];
        if !withheld.contains(&neutral) {
            withheld.push(neutral);
        }
    }
    // A placement of a screen that is shown and opens one left out names it `private`, as a value that names a
    // profile does.
    let gone: BTreeSet<&str> = (owned.iter())
        .filter_map(|path| match path.as_slice() {
            [section, key] if section == "screens" => Some(key.as_str()),
            _ => None,
        })
        .collect();
    let screens = document.get_mut("screens").and_then(Value::as_object_mut);
    for (screen, written) in screens.into_iter().flatten() {
        let placements = written.get_mut("placements").and_then(Value::as_object_mut);
        for (key, placement) in placements.into_iter().flatten() {
            let Some(opened) = placement.get_mut("screen") else {
                continue;
            };
            if opened.as_str().is_some_and(|opened| gone.contains(opened)) {
                *opened = Value::String(PRIVATE.to_owned());
                let path = ["screens", screen, "placements", key, "screen"].map(str::to_owned);
                withheld.push(path.to_vec());
            }
        }
    }
}

/// Leaves out of `origins` those that `gone` says are of what is left out, and says no document's name where it could
/// name a profile the caller may not be told of: where the document's name has the key of one of `untold` as a part of
/// its own ([`names`]), as `dad.yaml` and `profiles/dad/` have, and where the value is withheld (`withheld`, a path
/// within an entry). A document's name is its path within `folder`, the folder of the household's documents, without
/// its extension: the folders the documents lie in, as `/home/<someone>/`, are the machine's, and a key that is a word
/// of them, as `home`, would otherwise withhold every document and so tell that it is a key. Of a document elsewhere,
/// as a pack's, or where the folder is not known, it is the whole path without the extension, as which of its folders
/// are the machine's is not known: a folder named after a profile, as `profiles/dad/`, is judged too, and a document
/// is withheld more often than it need be.
pub fn withhold_documents(
    origins: &mut Vec<jukelet_api::config::Origin>,
    gone: &dyn Fn(&[String]) -> bool,
    untold: &BTreeSet<String>,
    withheld: &[Vec<String>],
    folder: Option<&std::path::Path>,
) {
    origins.retain(|origin| !gone(&origin.path));
    for origin in origins.iter_mut() {
        let masked = (withheld.iter()).any(|path| path.len() > 1 && origin.path.starts_with(path));
        let name = document_name(&origin.document, folder);
        let named = untold.iter().any(|key| names(&name, key));
        if masked || named {
            origin.document = WITHHELD_DOCUMENT.to_owned();
            origin.line = None;
            origin.column = None;
        }
    }
}

/// What of a document's path is judged for whether it names a profile ([`withhold_documents`]): its path within
/// `folder`, or else the whole path, without the extension either way.
fn document_name(document: &str, folder: Option<&std::path::Path>) -> String {
    let path = std::path::Path::new(document);
    let within = folder.and_then(|folder| path.strip_prefix(folder).ok());
    within
        .unwrap_or(path)
        .with_extension("")
        .display()
        .to_string()
}

/// Whether a document's path names `key`: where the key's words are words of the path, one after the other, a word
/// being a run of letters `a` to `z` and digits, in any case, and every other character, a space or an apostrophe
/// too, lying between two. So `dad.yaml`, `Dad screens.yaml`, `dad's.yaml` and `profiles/big-sister/home.yaml` name
/// `dad` and `big-sister`, and `/home/jana/household.yaml` does not name `ana`.
fn names(document: &str, key: &str) -> bool {
    let words = |text: &str| -> Vec<String> {
        let text = text.to_lowercase();
        (text.split(|letter: char| !(letter.is_ascii_lowercase() || letter.is_ascii_digit())))
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let (document, key) = (words(document), words(key));
    !key.is_empty()
        && document
            .windows(key.len())
            .any(|window| window == key.as_slice())
}

/// Members whose values name a profile, or list profiles: where the key of a profile the caller may not be told of
/// reads `private`. A text of the same words elsewhere, as the key of a screen, is another thing's.
const NAMES_A_PROFILE: [&str; 5] = [
    "profile",
    "profiles",
    "default-profile",
    "selectable-profiles",
    "favourites-of",
];

/// Whether `path` leads to the free-form settings of a plugin's instance, or into them: the only maps whose members
/// a plugin names, and where it may take a password as plain text.
fn settings(path: &[String]) -> bool {
    let path: Vec<&str> = path.iter().map(String::as_str).collect();
    matches!(
        path.as_slice(),
        ["sources" | "outputs" | "integrations", _, "settings", ..]
            | ["stations", _, "surfaces", _, "settings", ..]
    )
}

/// What a value is within, as far as the rules need it.
#[derive(Debug, Clone, Default)]
struct Within {
    /// Under a member of a plugin's settings named as what grants access.
    secret: bool,
    /// The name of the member it is the value of, or an element of the list of.
    member: Option<String>,
    /// The path of the outermost list it is in: a list is one value to `config.change` and to the origins, so what
    /// is withheld in it is said of the list.
    list: Option<Vec<String>>,
    /// Within what a rule's action `play` is given (`{ do: play, with: { … } }`), where `active` and `household` are
    /// words for a profile, not keys.
    play: bool,
}

/// Whether `text`, the value of `member`, is a word the configuration takes in place of a profile's key there, which
/// names no profile of the household's: `active` and `household` for whom a rule's `play` plays, and `profile` for
/// the active profile whose favourites a collection holds.
fn reserved(member: &str, play: bool, text: &str) -> bool {
    match member {
        "profile" => play && matches!(text, "active" | "household"),
        "favourites-of" => text == "profile",
        _ => false,
    }
}

struct Walk<'a> {
    path: Vec<String>,
    told: &'a dyn Fn(&str) -> bool,
    withheld: &'a mut Vec<Vec<String>>,
    /// Whether a value withheld within a list is said by its own path, not the list's.
    by_value: bool,
}

impl Walk<'_> {
    fn withhold(&mut self, within: &Within) {
        let path = match self.by_value {
            true => self.path.clone(),
            false => within.list.clone().unwrap_or_else(|| self.path.clone()),
        };
        if !self.withheld.contains(&path) {
            self.withheld.push(path);
        }
    }

    fn value(&mut self, value: &mut Value, within: Within) {
        if names_a_secret(value) {
            return;
        }
        let header = matches!(self.path.as_slice(), [requests, _, headers, _]
            if requests == "http-requests" && headers == "headers");
        match value {
            Value::Object(map) => {
                let in_settings = settings(&self.path);
                let play = map.get("do").and_then(Value::as_str) == Some("play");
                for (key, value) in map.iter_mut() {
                    let below = Within {
                        secret: within.secret || (in_settings && credential(key)),
                        member: Some(key.clone()),
                        list: within.list.clone(),
                        play: within.play || (play && key == "with"),
                    };
                    self.path.push(key.clone());
                    self.value(value, below);
                    self.path.pop();
                }
            }
            Value::Array(values) => {
                let list = within.list.clone().or_else(|| Some(self.path.clone()));
                for (index, value) in values.iter_mut().enumerate() {
                    let below = Within {
                        list: list.clone(),
                        ..within.clone()
                    };
                    self.path.push(index.to_string());
                    self.value(value, below);
                    self.path.pop();
                }
            }
            // Whether something is on grants nothing.
            Value::Null | Value::Bool(_) => {}
            Value::String(_) | Value::Number(_) if within.secret || header => {
                *value = Value::String(SECRET.into());
                self.withhold(&within);
            }
            Value::String(text) => {
                let member = within.member.as_deref().unwrap_or_default();
                let profile = NAMES_A_PROFILE.contains(&member);
                let untold = text != PRIVATE
                    && !text.starts_with('$')
                    && !reserved(member, within.play, text)
                    && !(self.told)(text);
                let shown = match profile && untold {
                    true => PRIVATE.to_owned(),
                    false => log::text(text),
                };
                if shown != *text {
                    *text = shown;
                    self.withhold(&within);
                }
            }
            Value::Number(_) => {}
        }
    }
}

/// What of the household's documents a caller is not shown because it is a profile's it may not be told of, kept as it
/// is by every step made for that caller: no edit made for a caller changes anything withheld from it. A step of the
/// history made for a caller (a change, an undo, a revert, a restore, and each command that edits the documents) is
/// checked by [`Withholding::keeps`] before it is written, whatever paths it names, a whole section or the documents as
/// a whole too; what it writes back as it was shown, `private` in place of a profile's key, is put back first
/// ([`Withholding::unmasked`]). What grants access is not judged so: a caller that may edit it sets it anew.
///
/// What is withheld is judged where it is: an entry left out whole, a value that reads `private`, and an element of a
/// list that holds such a value, as a step of a rule's `then` that plays for a hidden profile. Such an element is known
/// by what it is, not by where it stands, so the caller may add, change, move and take away the other elements of its
/// list; only the element itself must stay as written.
#[derive(Debug, Clone)]
pub struct Withholding {
    /// The keys of the profiles the caller may not be told of.
    pub hidden: BTreeSet<String>,
}

/// What of a document is withheld, by kind.
#[derive(Debug, Default)]
struct Hidden {
    /// The entries left out whole, by their paths.
    entries: Vec<Vec<String>>,
    /// The values that read `private`, outside lists, by their paths: a profile's key, or a key that opens a screen left
    /// out.
    values: Vec<Vec<String>>,
    /// The lists with elements that hold such a value, by their paths, with the indices of those elements.
    lists: std::collections::BTreeMap<Vec<String>, BTreeSet<usize>>,
}

/// What a path of a document holds, as far as a step must keep it: its value, and where each value at or within it is
/// written (the layer and the document, not the line, which an edit elsewhere in the document moves).
type Kept = (Option<Value>, Vec<(Vec<String>, Option<String>)>);

impl Withholding {
    /// The document as the caller is shown it, as far as profiles go: what is profiles' it may not be told of alone
    /// left out, and their keys read `private` elsewhere; with what was withheld so.
    fn shown(&self, document: &Map<String, Value>) -> (Map<String, Value>, Hidden) {
        let untold = |key: &str| self.hidden.contains(key);
        let mut hidden = Hidden {
            entries: owned(document, &untold),
            ..Hidden::default()
        };
        let mut shown = document.clone();
        let mut jumps = Vec::new();
        leave_out(&mut shown, &hidden.entries, &mut jumps);
        // A section is listed for what was left out of it; what is left out is the entries.
        jumps.retain(|path| path.len() > 1);
        // What grants access is withheld of every caller, and is not this.
        let secrets = withheld_values(document, &|_| true);
        let told = |key: &str| !self.hidden.contains(key);
        let masked = withheld_values(&shown, &told);
        withhold(&mut shown, &self.hidden, &mut Vec::new());
        for path in jumps
            .into_iter()
            .chain(masked.into_iter().filter(|path| !secrets.contains(path)))
        {
            match outermost_list(document, &path) {
                Some((list, index)) => drop(hidden.lists.entry(list).or_default().insert(index)),
                None => hidden.values.push(path),
            }
        }
        (shown, hidden)
    }

    /// `edits` with each `private` that stands where the caller is shown `private` for a profile's key in `document`,
    /// the documents as they are, put back to that key: what was saved as it was shown changes nothing there. An
    /// element of a list is known by what it is: an element written as one that was shown is put back to what it
    /// stands for, wherever it now stands in its list.
    pub fn unmasked(&self, document: &Map<String, Value>, edits: &[Edit]) -> Vec<Edit> {
        let (shown, _) = self.shown(document);
        let mut edits = edits.to_vec();
        for edit in &mut edits {
            if let Edit::Set { path, value } = edit {
                unmask(value, &mut path.clone(), &shown, document);
            }
        }
        edits
    }

    /// Whether a step that takes the documents from `before` to `after` keeps what is withheld of either as it was: each
    /// entry left out and each value that reads `private`, with where it is written, and each element of a list that
    /// holds such a value, wherever it stands in its list; and whether what was withheld before is withheld after, as a
    /// profile the caller is told of that comes to have a hidden profile's screen would show it, as would one that comes
    /// to have no list of its screens, as it would see every screen. Refused otherwise: as at a key in use where an
    /// entry would change, which tells the caller no more than that something it is not shown has that key; as a value
    /// that holds something the caller is not shown where a value or an element would, or that a profile needs a list of
    /// its screens where it would have none. `origin` says where a path's value is written in each.
    pub fn keeps(
        &self,
        before: &Map<String, Value>,
        after: &Map<String, Value>,
        origin_before: &dyn Fn(&[String]) -> Option<String>,
        origin_after: &dyn Fn(&[String]) -> Option<String>,
    ) -> Result<(), Error> {
        let (_, mut hidden) = self.shown(before);
        let (_, also) = self.shown(after);
        // What was withheld stays withheld, as the same caller would be shown the documents after the step: a step
        // that lets a profile the caller is told of see a hidden profile's screen, or no longer have a value read
        // `private`, would show what it hides.
        let stays = hidden
            .entries
            .iter()
            .all(|entry| also.entries.contains(entry))
            && hidden.values.iter().all(|path| also.values.contains(path));
        hidden.entries.extend(also.entries.iter().cloned());
        hidden.values.extend(also.values.iter().cloned());
        let lists: BTreeSet<Vec<String>> = (hidden.lists.keys().chain(also.lists.keys()))
            .cloned()
            .collect();
        let kept = |document: &Map<String, Value>,
                    origin: &dyn Fn(&[String]) -> Option<String>,
                    path: &[String]|
         -> Kept {
            let value = at(document, path).cloned();
            let mut places = Vec::new();
            if let Some(value) = &value {
                placed(path.to_vec(), value, origin, &mut places);
            }
            (value, places)
        };
        let same = |path: &Vec<String>| {
            kept(before, origin_before, path) == kept(after, origin_after, path)
        };
        if !hidden.entries.iter().all(same) {
            return Err(taken());
        }
        if !hidden.values.iter().all(same) {
            return Err(withheld_value());
        }
        for list in &lists {
            // The elements that hold what is withheld, by what they are, wherever they stand.
            let elements = |document: &Map<String, Value>, of: &Hidden| -> Vec<String> {
                let values = at(document, list).and_then(Value::as_array);
                let indices = of.lists.get(list).into_iter().flatten();
                let mut held: Vec<String> = (indices.filter_map(|index| values?.get(*index)))
                    .map(Value::to_string)
                    .collect();
                held.sort();
                held
            };
            // A list is one value to where it is written: it stays in its document.
            let place = |document: &Map<String, Value>,
                         origin: &dyn Fn(&[String]) -> Option<String>| {
                at(document, list).map(|_| origin(list))
            };
            if elements(before, &hidden) != elements(after, &also)
                || place(before, origin_before) != place(after, origin_after)
            {
                return Err(withheld_value());
            }
        }
        if !stays {
            // A profile without a list of its screens sees every screen: one the caller is told of that comes to have
            // none, added so or with its list taken away, would see the hidden ones too. That is said as such, as it
            // tells no more than the refusal itself, that something withheld from the caller is there.
            let listless = |document: &Map<String, Value>| -> BTreeSet<String> {
                let profiles = document.get("profiles").and_then(Value::as_object);
                (profiles.into_iter().flatten())
                    .filter(|(key, profile)| {
                        !self.hidden.contains(*key)
                            && !profile.get("screens").is_some_and(Value::is_array)
                    })
                    .map(|(key, _)| key.clone())
                    .collect()
            };
            if !listless(after).is_subset(&listless(before)) {
                return Err(screens_needed());
            }
            return Err(withheld_value());
        }
        Ok(())
    }
}

/// The refusal of a step that would leave a profile the caller is told of without a list of its screens while a
/// screen is withheld from the caller: without one, the profile would see that screen too.
pub fn screens_needed() -> Error {
    Error {
        kind: ErrorKind::Conflict,
        message: "give this profile a list of its screens: without one it would see every screen, also screens you \
                  are not shown"
            .into(),
        reason: Some("screens-needed".into()),
    }
}

/// The refusal of a step that would change an entry left out for its caller: the words of a key in use, the same for a
/// rule and a screen, which tell no more than that the key is taken.
pub fn taken() -> Error {
    Error {
        kind: ErrorKind::Conflict,
        message: "this key is in use; choose another".into(),
        reason: Some("taken".into()),
    }
}

/// The refusal of a step that would change or take away a value the caller is shown as `private`, or the element of a
/// list that holds one.
pub fn withheld_value() -> Error {
    Error {
        kind: ErrorKind::Conflict,
        message:
            "this value holds something you are not shown; it cannot be changed or removed here"
                .into(),
        reason: Some("withheld".into()),
    }
}

/// The paths of the values of `document` that [`withhold_untold`] withholds with the profiles `told`, each by its own
/// path, within a list too.
fn withheld_values(document: &Map<String, Value>, told: &dyn Fn(&str) -> bool) -> Vec<Vec<String>> {
    let mut document = document.clone();
    let mut withheld = Vec::new();
    let mut walk = Walk {
        path: Vec::new(),
        told,
        withheld: &mut withheld,
        by_value: true,
    };
    for (key, value) in &mut document {
        walk.path.push(key.clone());
        walk.value(value, Within::default());
        walk.path.pop();
    }
    withheld
}

/// The outermost list on the way to `path` in `document`, by its path, and the index of the element `path` is in.
fn outermost_list(document: &Map<String, Value>, path: &[String]) -> Option<(Vec<String>, usize)> {
    let (first, rest) = path.split_first()?;
    let mut value = document.get(first)?;
    let mut within = vec![first.clone()];
    for key in rest {
        match value {
            Value::Array(values) => {
                return Some((within, key.parse().ok()?))
                    .filter(|(_, index)| *index < values.len());
            }
            Value::Object(map) => value = map.get(key)?,
            _ => return None,
        }
        within.push(key.clone());
    }
    None
}

/// The value at `path` of `document`; a list's element by its index.
fn at<'a>(document: &'a Map<String, Value>, path: &[String]) -> Option<&'a Value> {
    let (first, rest) = path.split_first()?;
    let mut value = document.get(first)?;
    for key in rest {
        value = match value {
            Value::Object(map) => map.get(key)?,
            Value::Array(values) => values.get(key.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(value)
}

/// Where each value at or within `path` is written, by `origin`; a list is one value.
fn placed(
    path: Vec<String>,
    value: &Value,
    origin: &dyn Fn(&[String]) -> Option<String>,
    places: &mut Vec<(Vec<String>, Option<String>)>,
) {
    match value {
        Value::Object(map) if !map.is_empty() => {
            for (key, value) in map {
                let mut below = path.clone();
                below.push(key.clone());
                placed(below, value, origin, places);
            }
        }
        _ => {
            let place = origin(&path);
            places.push((path, place));
        }
    }
}

/// Puts back, within `value` set at `path`, each `private` where `shown` has `private` for a key of `document`: in a
/// map by its place, and in a list by what an element is, as an element written as one `shown` has at some index is put
/// back to what `document` has at that index.
fn unmask(
    value: &mut Value,
    path: &mut Vec<String>,
    shown: &Map<String, Value>,
    document: &Map<String, Value>,
) {
    match value {
        Value::String(text) if text == PRIVATE => {
            let masked = at(shown, path).and_then(Value::as_str) == Some(PRIVATE);
            if let Some(written) =
                at(document, path).filter(|written| masked && written.as_str() != Some(PRIVATE))
            {
                *value = written.clone();
            }
        }
        Value::Object(map) => {
            for (key, value) in map.iter_mut() {
                path.push(key.clone());
                unmask(value, path, shown, document);
                path.pop();
            }
        }
        Value::Array(values) => {
            let shown_list = at(shown, path)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let written_list = at(document, path)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut taken = vec![false; shown_list.len()];
            for value in values.iter_mut() {
                // An element as it was shown, with what it stands for written otherwise: the first such not taken yet.
                let found = (0..shown_list.len()).find(|&index| {
                    !taken[index]
                        && shown_list[index] == *value
                        && written_list.get(index) != Some(value)
                });
                if let Some(index) = found {
                    taken[index] = true;
                    if let Some(written) = written_list.get(index) {
                        *value = written.clone();
                    }
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn withheld(document: Value, hidden: &[&str]) -> (Value, Vec<String>) {
        let Value::Object(mut document) = document else {
            panic!("a document is a map")
        };
        let hidden = hidden.iter().map(|key| (*key).to_owned()).collect();
        let mut paths = Vec::new();
        withhold(&mut document, &hidden, &mut paths);
        let paths = paths.into_iter().map(|path| path.join(".")).collect();
        (Value::Object(document), paths)
    }

    #[test]
    fn what_grants_access_is_left_out_and_said() {
        let (shown, paths) = withheld(
            json!({
                "http-requests": { "lights-off": {
                    "method": "POST",
                    "url": "https://hub.example/api/webhook/lights?token=made-up-token-1234",
                    "headers": {
                        "Authorization": "Bearer made-up-0123456789",
                        "X-Api-Key": { "secret": "hub-key" },
                    },
                    "body": "{\"state\":\"off\"}",
                } },
                "integrations": { "mqtt": {
                    "plugin": "mqtt",
                    "settings": {
                        "broker": "mqtt://jukelet:hunter2@broker.example:1883",
                        "user": "jukelet",
                        "password": "hunter2",
                    },
                } },
                "sources": { "spotify": {
                    "plugin": "spotify",
                    "settings": { "client-id": "0123456789abcdef", "client-secret": { "secret": "spotify" } },
                } },
                "outputs": { "kitchen": { "plugin": "made-up", "settings": { "api_token": 1234, "tokens": ["a", "b"] } } },
            }),
            &[],
        );
        assert_eq!(
            shown,
            json!({
                "http-requests": { "lights-off": {
                    "method": "POST",
                    "url": "https://hub.example/api/webhook/lights?…",
                    "headers": { "Authorization": SECRET, "X-Api-Key": { "secret": "hub-key" } },
                    "body": "{\"state\":\"off\"}",
                } },
                "integrations": { "mqtt": {
                    "plugin": "mqtt",
                    "settings": {
                        "broker": "mqtt://…@broker.example:1883",
                        "user": "jukelet",
                        "password": SECRET,
                    },
                } },
                "sources": { "spotify": {
                    "plugin": "spotify",
                    "settings": { "client-id": "0123456789abcdef", "client-secret": { "secret": "spotify" } },
                } },
                "outputs": { "kitchen": { "plugin": "made-up", "settings": { "api_token": SECRET, "tokens": [SECRET, SECRET] } } },
            })
        );
        let mut paths = paths;
        paths.sort();
        assert_eq!(
            paths,
            [
                "http-requests.lights-off.headers.Authorization",
                "http-requests.lights-off.url",
                "integrations.mqtt.settings.broker",
                "integrations.mqtt.settings.password",
                "outputs.kitchen.settings.api_token",
                // A list is one value, as `config.change` edits it.
                "outputs.kitchen.settings.tokens",
            ]
        );
    }

    /// A word the configuration takes in place of a profile's key names no profile, even where a profile hidden from
    /// the caller has the same key: a rule's `play` for `active` or `household`, a collection of the favourites of
    /// `profile`; and a parameter of a template is no key yet.
    #[test]
    fn a_word_in_place_of_a_key_is_shown() {
        let document = json!({
            "rules": { "evening": { "then": [
                { "do": "play", "with": { "item": "radio", "profile": "active" } },
                { "do": "play", "with": { "item": "radio", "profile": "household" } },
                { "do": "profile.switch", "with": { "profile": "household" } },
            ] } },
            "collections": { "liked": { "smart": { "favourites-of": "profile" } } },
            "rule-templates": { "back": { "rule": { "then": [{ "do": "profile.switch", "with": { "profile": "$profile" } }] } } },
        });
        let (shown, paths) = withheld(document.clone(), &["active", "household", "profile"]);
        let then = &shown["rules"]["evening"]["then"];
        assert_eq!(then[0]["with"]["profile"], "active");
        assert_eq!(then[1]["with"]["profile"], "household");
        // A switch names a profile by its key.
        assert_eq!(then[2]["with"]["profile"], PRIVATE);
        assert_eq!(
            shown["collections"]["liked"]["smart"]["favourites-of"],
            "profile"
        );
        assert_eq!(shown["rule-templates"], document["rule-templates"]);
        assert_eq!(paths, ["rules.evening.then"]);
    }

    /// A rule written for a hidden profile is its alone, and so is a screen that only hidden profiles have; a profile
    /// without `screens` has every screen, so a screen is no one's while such a profile is told of.
    #[test]
    fn what_belongs_to_hidden_profiles_alone_is_known() {
        let document = |family: Value| {
            let Value::Object(document) = json!({
                "profiles": {
                    "family": family,
                    "dad": { "home": "dad-audiobooks", "screens": ["dad-audiobooks", { "screen": "stories" }] },
                },
                "screens": { "stories": {}, "dad-audiobooks": {}, "unused": {} },
                "rules": {
                    "dad-bedtime": { "scope": { "profile": "dad" } },
                    "masked": { "scope": { "profile": PRIVATE } },
                    "family-quiet": { "scope": { "profile": "family" } },
                    "everyone": { "scope": "household" },
                },
            }) else {
                unreachable!()
            };
            document
        };
        let dad = |key: &str| key == "dad";
        let shared = document(json!({ "screens": ["stories"] }));
        let found = |document: &Map<String, Value>, untold: &dyn Fn(&str) -> bool| -> Vec<String> {
            (owned(document, untold).iter())
                .map(|path| path.join("."))
                .collect()
        };
        // In the household's documents, `private` is a key like any other.
        assert_eq!(
            found(&shared, &dad),
            ["rules.dad-bedtime", "screens.dad-audiobooks"]
        );
        // In an answer the node masked, `private` stands for a profile that is not told of.
        let dad = masked(&dad);
        assert_eq!(
            found(&shared, &dad),
            [
                "rules.dad-bedtime",
                "rules.masked",
                "screens.dad-audiobooks"
            ]
        );
        let every = document(json!({ "home": "stories" }));
        assert_eq!(found(&every, &dad), ["rules.dad-bedtime", "rules.masked"]);

        let mut shown = shared.clone();
        let mut paths = vec![vec![
            "rules".to_owned(),
            "dad-bedtime".to_owned(),
            "scope".to_owned(),
        ]];
        leave_out(&mut shown, &super::owned(&shared, &dad), &mut paths);
        assert_eq!(
            paths,
            [vec!["rules".to_owned()], vec!["screens".to_owned()]]
        );
        let rules: Vec<&String> = shown["rules"].as_object().unwrap().keys().collect();
        assert_eq!(rules, ["everyone", "family-quiet"]);
    }

    /// A document's name is judged within the folder of the household's documents, not by the folders of the machine
    /// it lies in: a hidden profile keyed `home` hides `home.yaml` and `profiles/home/…`, and not every document under
    /// `/home/`; a document elsewhere, or where the folder is not known, is judged by its file name.
    #[test]
    fn a_document_is_named_within_the_folder_of_the_household() {
        let origin = |document: &str| jukelet_api::config::Origin {
            path: vec!["screens".into(), "stories".into()],
            layer: "files".into(),
            document: document.into(),
            line: Some(3),
            column: Some(1),
        };
        let written = [
            "/home/made-up/jukelet/household.yaml",
            "/home/made-up/jukelet/home.yaml",
            "/home/made-up/jukelet/profiles/home/screens.yaml",
            "/home/made-up/jukelet/yaml.yaml",
            "/etc/jukelet/packs/home/stories.yaml",
            "/etc/jukelet/packs/radio/home.yaml",
        ];
        let judged = |untold: &[&str], folder: Option<&str>| -> Vec<bool> {
            let mut origins: Vec<_> = written.iter().map(|document| origin(document)).collect();
            let untold: BTreeSet<String> = untold.iter().map(|key| (*key).to_owned()).collect();
            withhold_documents(
                &mut origins,
                &|_| false,
                &untold,
                &[],
                folder.map(std::path::Path::new),
            );
            (origins.iter())
                .map(|origin| origin.document == WITHHELD_DOCUMENT)
                .collect()
        };
        let folder = Some("/home/made-up/jukelet");
        // Within the folder, the folders it lies in are not judged; a document elsewhere is judged by its whole path.
        assert_eq!(
            judged(&["home"], folder),
            [false, true, true, false, true, true]
        );
        assert_eq!(judged(&["made-up"], folder), [false; 6]);
        for key in ["etc", "jukelet", "packs"] {
            assert_eq!(
                judged(&[key], folder),
                [false, false, false, false, true, true],
                "{key}"
            );
        }
        assert_eq!(
            judged(&["yaml"], folder),
            [false, false, false, true, false, false]
        );
        assert_eq!(
            judged(&["radio"], folder),
            [false, false, false, false, false, true]
        );
        // Without the folder, each document is judged by its whole path, and a folder named after a profile with it.
        assert_eq!(judged(&["home"], None), [true; 6]);
        assert_eq!(
            judged(&["profiles"], None),
            [false, false, true, false, false, false]
        );
    }

    /// A screen that a placement of an untold profile's own screen opens is that profile's too, however deep; one that
    /// a shared screen opens is not a told profile's for that, as the core hides such a placement where the profile
    /// does not see the screen, and the placement that opens it reads `private`.
    #[test]
    fn a_screen_opened_from_an_untold_profile_s_own_is_its_own() {
        let Value::Object(document) = json!({
            "profiles": {
                "family": { "home": "stories", "screens": ["stories"] },
                "dad": { "home": "dad-audiobooks", "screens": ["dad-audiobooks", "stories"] },
            },
            "screens": {
                "stories": { "placements": {
                    "radio": { "item": "itm_radio" },
                    "audiobooks": { "screen": "dad-audiobooks" },
                } },
                "dad-audiobooks": { "placements": { "crime": { "screen": "dad-crime-novels" } } },
                "dad-crime-novels": { "placements": { "deeper": { "screen": "dad-noir" } } },
                "dad-noir": { "placements": { "back": { "screen": "stories" } } },
                "unused": {},
            },
        }) else {
            unreachable!()
        };
        let dad = |key: &str| key == "dad";
        let found: Vec<String> = (owned(&document, &dad).iter())
            .map(|path| path.join("."))
            .collect();
        assert_eq!(
            found,
            [
                "screens.dad-audiobooks",
                "screens.dad-crime-novels",
                "screens.dad-noir"
            ]
        );
        let mut shown = document.clone();
        let mut paths = Vec::new();
        leave_out(&mut shown, &owned(&document, &dad), &mut paths);
        let screens: Vec<&String> = shown["screens"].as_object().unwrap().keys().collect();
        assert_eq!(screens, ["stories", "unused"]);
        assert_eq!(
            shown["screens"]["stories"]["placements"]["audiobooks"]["screen"],
            PRIVATE
        );
        assert!(
            !shown["screens"].to_string().contains("dad"),
            "{}",
            shown["screens"]
        );
        assert!(
            paths.contains(
                &["screens", "stories", "placements", "audiobooks", "screen"]
                    .map(str::to_owned)
                    .to_vec()
            )
        );
        // A profile told of that sees every screen has each of them.
        let mut every = document.clone();
        every["profiles"]["family"] = json!({ "home": "stories" });
        assert!(owned(&every, &dad).is_empty());
    }

    /// A document names a profile by the words of its path, not by a key that is part of a word.
    #[test]
    fn a_document_names_a_profile_by_a_word_of_its_path() {
        assert!(!names("/home/jana/jukelet/household.yaml", "ana"));
        assert!(names("/home/jana/jukelet/ana.yaml", "ana"));
        assert!(names("/etc/jukelet/profiles/ana/home.yaml", "ana"));
        assert!(names("/etc/jukelet/Ana_screens.yaml", "ana"));
        assert!(names("/etc/jukelet/big-sister.yaml", "big-sister"));
        assert!(!names("/etc/jukelet/sister.yaml", "big-sister"));
        for document in [
            "/etc/jukelet/Dad screens.yaml",
            "/etc/jukelet/dad's.yaml",
            "/etc/jukelet/dad+mum.yaml",
            "/etc/jukelet/Ola (private).yaml",
        ] {
            let key = match document.contains("Ola") {
                true => "ola",
                false => "dad",
            };
            assert!(names(document, key), "{document}");
        }
        assert!(!names("/etc/jukelet/daddy.yaml", "dad"));
        let origin = |document: &str| jukelet_api::config::Origin {
            path: vec!["screens".into(), "stories".into()],
            layer: "files".into(),
            document: document.into(),
            line: Some(3),
            column: Some(1),
        };
        let mut origins = vec![
            origin("/home/jana/jukelet/household.yaml"),
            origin("/home/jana/jukelet/ana.yaml"),
        ];
        let untold: BTreeSet<String> = ["ana".to_owned()].into();
        let folder = std::path::Path::new("/home/jana/jukelet");
        withhold_documents(&mut origins, &|_| false, &untold, &[], Some(folder));
        let documents: Vec<&str> = origins
            .iter()
            .map(|origin| origin.document.as_str())
            .collect();
        assert_eq!(
            documents,
            ["/home/jana/jukelet/household.yaml", WITHHELD_DOCUMENT]
        );
        assert_eq!(origins[0].line, Some(3));
        assert_eq!(origins[1].line, None);
    }

    #[test]
    fn a_profile_that_may_not_be_told_of_reads_private() {
        let (shown, paths) = withheld(
            json!({ "rules": { "quiet": { "if": { "profile": "ola" } }, "loud": { "if": { "profile": "sam" } } } }),
            &["ola"],
        );
        assert_eq!(shown["rules"]["quiet"]["if"]["profile"], PRIVATE);
        assert_eq!(shown["rules"]["loud"]["if"]["profile"], "sam");
        assert_eq!(paths, ["rules.quiet.if.profile"]);
        // In a list, the list is what is said to be withheld, once, as an editor writes it whole.
        let (shown, paths) = withheld(
            json!({ "stations": { "hall": { "selectable-profiles": ["sam", "ola", "ola"] } } }),
            &["ola"],
        );
        assert_eq!(
            shown["stations"]["hall"]["selectable-profiles"],
            json!(["sam", PRIVATE, PRIVATE])
        );
        assert_eq!(paths, ["stations.hall.selectable-profiles"]);
        // A screen and an item of the same key as the profile are their own, and are shown.
        let screens = json!({
            "screens": { "ola": { "name": "Ola" } },
            "profiles": { "sam": { "home": "ola" } },
            "collections": { "hers": { "smart": { "favourites-of": "ola" } } },
        });
        let (shown, paths) = withheld(screens, &["ola"]);
        assert_eq!(shown["screens"]["ola"]["name"], "Ola");
        assert_eq!(shown["profiles"]["sam"]["home"], "ola");
        assert_eq!(
            shown["collections"]["hers"]["smart"]["favourites-of"],
            PRIVATE
        );
        assert_eq!(paths, ["collections.hers.smart.favourites-of"]);
    }

    /// A credential's name is read word by word, however it is written.
    #[test]
    fn a_credential_s_name_is_read_by_its_words() {
        for name in [
            "password",
            "privateKey",
            "private_key",
            "access-key",
            "encryption-key",
            "apiKey",
            "apikey",
            "pass",
            "pwd",
            "clientSecret",
            "client-secret",
            "refresh_token",
            "authToken",
            "Authorization",
            "basic-auth",
            "credentials",
            "sshKey2",
        ] {
            assert!(credential(name), "{name}");
        }
        for name in [
            "key",
            "keys",
            "broker",
            "user",
            "passive",
            "stations",
            "token-bucket-size",
            "url",
            "hosts",
        ] {
            let expected = name == "token-bucket-size";
            assert_eq!(credential(name), expected, "{name}");
        }
        assert_eq!(words("sshKey2"), ["ssh", "key2"]);
        assert_eq!(words("HTTPHeader"), ["httpheader"]);
    }

    /// The keys the household gives its entities are names: a credential's name is read only in a plugin's settings.
    #[test]
    fn a_key_of_the_household_is_a_name_and_no_credential() {
        let document = json!({
            "items": { "secret-garden": { "source": "radio", "path": "garden" } },
            "http-requests": { "refresh-token": { "method": "POST", "url": "https://hub.example/refresh" } },
            "screens": { "passwords": { "name": "Passwords", "placements": {} } },
        });
        let (shown, paths) = withheld(document.clone(), &[]);
        assert_eq!(shown, document);
        assert!(paths.is_empty(), "{paths:?}");
        let (shown, paths) = withheld(
            json!({ "stations": { "hall": { "surfaces": [{ "plugin": "made-up", "settings": { "token": "made-up" } }] } } }),
            &[],
        );
        assert_eq!(
            shown["stations"]["hall"]["surfaces"][0]["settings"]["token"],
            SECRET
        );
        assert_eq!(paths, ["stations.hall.surfaces"]);
    }

    #[test]
    fn what_grants_nothing_is_shown_as_written() {
        let document = json!({
            "screens": { "stories": { "name": "Stories", "placements": { "radio": { "label": "Radio" } } } },
            "items": { "rain": { "source": "radio", "uri": "https://radio.example/live.aac" } },
            "household": { "configuration-history": true, "timezone": "Europe/Warsaw" },
        });
        let (shown, paths) = withheld(document.clone(), &["ola"]);
        assert_eq!(shown, document);
        assert!(paths.is_empty());
    }
}
