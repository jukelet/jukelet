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
//!   the same words as the key of a screen or an item elsewhere are that thing's;
//! - the key of such a profile in a map keyed by profiles ([`keyed_by_profiles`]), as a screen's, a tile's or an
//!   item's behaviours for one profile are written (`behaviours.profiles.<profile>`, `items.<item>.profiles.<profile>`):
//!   the entry stays listed, under `private`, or `private-2`, `private-3` and on where several are in one map, in the
//!   map's order and never a key the map has already ([`stand_in`]).
//!
//! A secret written plainly elsewhere, as in a request's body or under a member named otherwise, is not recognised,
//! as the log does not recognise it.
//!
//! What belongs to a profile the caller may not be told of stays listed under its key, with the profile's key read
//! `private` in it: a rule written for one, and a screen that only such profiles have. Where a value is written is
//! said without the document's name ([`withhold_documents`]) where the name has the key of such a profile in it. A key
//! or a name of a document the household chose that names someone is shown: it is that entry's name.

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

/// The entries of maps keyed by profiles whose keys [`withhold`] wrote in place of a profile's, each by its path as
/// written and its path as shown (`…, profiles, dad` and `…, profiles, private`).
pub type Renamed = Vec<(Vec<String>, Vec<String>)>;

/// Leaves out of `document` what the rules of this module say, in place, and puts the path of each value it changed,
/// and of each entry whose key it changed, as the caller is shown it, into `withheld`. `hidden` are the keys of the
/// profiles the caller may not be told of. Answers the entries whose keys it changed, so that what says where a value
/// is written says it by the path the caller is shown ([`rename_origins`]).
pub fn withhold(
    document: &mut Map<String, Value>,
    hidden: &BTreeSet<String>,
    withheld: &mut Vec<Vec<String>>,
) -> Renamed {
    withhold_untold(document, &|key| !hidden.contains(key), withheld)
}

/// [`withhold`] with the profiles the caller may be told of, `told`, in place of those it may not: every other key
/// where a profile is named reads `private`. A parameter of a rule's template, as `$profile`, names no profile yet,
/// and a word the configuration takes in place of a key, as a rule's `play` for `active`, names none.
pub fn withhold_untold(
    document: &mut Map<String, Value>,
    told: &dyn Fn(&str) -> bool,
    withheld: &mut Vec<Vec<String>>,
) -> Renamed {
    let mut walk = Walk {
        path: Vec::new(),
        shown: Vec::new(),
        told,
        withheld,
        by_value: false,
        renamed: Vec::new(),
    };
    walk.document(document);
    walk.renamed
}

/// `origins` with the path of each value within an entry [`withhold`] renamed (`renamed`) as the caller is shown it,
/// so that where a value is written does not name the profile its entry is keyed by.
pub fn rename_origins(origins: &mut [jukelet_api::config::Origin], renamed: &Renamed) {
    for origin in origins {
        origin.path = shown_path(&origin.path, renamed, true);
    }
}

/// `path` with an entry's key [`withhold`] renamed put in, by `renamed`: as the caller is shown it (`to_shown`), or as
/// it is written.
fn shown_path(path: &[String], renamed: &Renamed, to_shown: bool) -> Vec<String> {
    let found = renamed.iter().find_map(|(written, shown)| {
        let (from, to) = match to_shown {
            true => (written, shown),
            false => (shown, written),
        };
        path.starts_with(from).then_some((from.len(), to))
    });
    match found {
        Some((length, to)) => to.iter().chain(&path[length..]).cloned().collect(),
        None => path.to_vec(),
    }
}

/// Whether the map at `path` is keyed by profiles: a rung's values for one profile (ADR 0010), `behaviours.profiles`
/// of a screen, a tile or a collection, and `items.<item>.profiles` ("Behaviours as built"). The section `profiles` is
/// not judged so: a profile the caller may not be told of is left out of it whole.
pub fn keyed_by_profiles(path: &[String]) -> bool {
    match path {
        [.., before, last] if last == "profiles" => {
            before == "behaviours" || (path.len() == 3 && path[0] == "items")
        }
        _ => false,
    }
}

/// Whether `key` is what stands for a profile's key as the key of an entry ([`withhold`]): `private`, or `private-2`,
/// `private-3` and on. Such a key is not taken for a profile's, as `private` is not where a value names one: validation
/// refuses a profile keyed `private` or `private-` with a number ([`jukelet_core::profile::stands_in`]), so it was
/// withheld already, or names no profile.
pub fn stand_in(key: &str) -> bool {
    jukelet_core::profile::stands_in(key)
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

/// Leaves out of `origins` those that `gone` says are of what is left out, as a hidden profile's own entry, and says no
/// document's name where it could name a profile the caller may not be told of: where the document's name has the key
/// of one of `untold` as a part of its own ([`names`]), as `dad.yaml` and `profiles/dad/` have, and where the value is
/// withheld (`withheld`, a path within an entry). A document's name is its path within `folder`, the folder of the
/// household's documents, without its extension: the folders the documents lie in, as `/home/<someone>/`, are the
/// machine's, and a key that is a word of them, as `home`, would otherwise withhold every document and so tell that it
/// is a key. Of a document elsewhere, as a pack's, or where the folder is not known, it is the whole path without the
/// extension, as which of its folders are the machine's is not known: a folder named after a profile, as
/// `profiles/dad/`, is judged too, and a document is withheld more often than it need be.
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
        if masked || names_untold(&origin.document, untold, folder) {
            origin.document = WITHHELD_DOCUMENT.to_owned();
            origin.line = None;
            origin.column = None;
        }
    }
}

/// Whether the name of `document` names one of `untold`, as [`withhold_documents`] judges it: its path within
/// `folder`, or else the whole path, without the extension, holding a key's words ([`names`]). A document so named
/// reads [`WITHHELD_DOCUMENT`] wherever a caller is told of it, in `config.get`'s origins and in a change's patch.
pub fn names_untold(
    document: &str,
    untold: &BTreeSet<String>,
    folder: Option<&std::path::Path>,
) -> bool {
    let name = document_name(document, folder);
    untold.iter().any(|key| names(&name, key))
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

/// Whether `text`, the value of `member` (`play` within what a rule's or a key's step `play` is given), names a
/// profile of the household's: `member` is one of [`NAMES_A_PROFILE`], and `text` is neither a parameter of a rule's
/// template, as `$profile`, which names no profile yet, nor a word the configuration takes in place of a key there
/// ([`reserved`]). [`withhold`] and [`profiles_named`] both ask it, so that what one reads as a profile the other does.
fn names_a_profile(member: &str, play: bool, text: &str) -> bool {
    NAMES_A_PROFILE.contains(&member) && !text.starts_with('$') && !reserved(member, play, text)
}

/// Whether the members of `map`, at `key`, are within what a step `play` is given (`{ do: play, with: { … } }`).
fn plays(map: &Map<String, Value>, key: &str) -> bool {
    key == "with" && map.get("do").and_then(Value::as_str) == Some("play")
}

/// The profiles a value of the configuration names, at any depth, by the rules [`withhold`] reads them with: a text
/// that names one ([`names_a_profile`]), or a list of such, and the keys of a map `profiles`, as a screen's or a
/// tile's behaviours for a profile are written.
pub fn profiles_named(value: &Value, named: &mut BTreeSet<String>) {
    fn walk(value: &Value, member: Option<&str>, play: bool, named: &mut BTreeSet<String>) {
        match value {
            Value::String(text)
                if member.is_some_and(|member| names_a_profile(member, play, text)) =>
            {
                named.insert(text.clone());
            }
            Value::Array(values) => {
                for value in values {
                    walk(value, member, play, named);
                }
            }
            Value::Object(map) => {
                if member == Some("profiles") {
                    named.extend(map.keys().cloned());
                }
                for (key, value) in map {
                    walk(value, Some(key), play || plays(map, key), named);
                }
            }
            _ => {}
        }
    }
    walk(value, None, false, named);
}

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

/// Renames, in `map`, a map keyed by profiles, each key that names a profile not `told`, and answers each such key with
/// what stands for it: `private`, then `private-2`, `private-3` and on, in the map's order, never a key the map keeps.
/// A key that stands for one already ([`stand_in`]), and a parameter of a template, as `$profile`, are kept.
pub fn withhold_keys(
    map: &mut Map<String, Value>,
    told: &dyn Fn(&str) -> bool,
) -> Vec<(String, String)> {
    let untold: Vec<String> = (map.keys())
        .filter(|key| names_a_profile("profiles", false, key) && !stand_in(key) && !told(key))
        .cloned()
        .collect();
    let mut taken: BTreeSet<String> = (map.keys())
        .filter(|key| !untold.contains(key))
        .cloned()
        .collect();
    let mut number = 1;
    let mut stand_ins = Vec::new();
    for key in untold {
        let shown = loop {
            let shown = match number {
                1 => PRIVATE.to_owned(),
                number => format!("{PRIVATE}-{number}"),
            };
            number += 1;
            if !taken.contains(&shown) {
                break shown;
            }
        };
        taken.insert(shown.clone());
        stand_ins.push((key, shown));
    }
    if !stand_ins.is_empty() {
        for (key, value) in core::mem::take(map) {
            let key = (stand_ins.iter())
                .find(|(written, _)| *written == key)
                .map_or(key, |(_, shown)| shown.clone());
            map.insert(key, value);
        }
    }
    stand_ins
}

struct Walk<'a> {
    /// Where the walk is, as written.
    path: Vec<String>,
    /// Where the walk is, as the caller is shown it: with an entry's key renamed.
    shown: Vec<String>,
    told: &'a dyn Fn(&str) -> bool,
    withheld: &'a mut Vec<Vec<String>>,
    /// Whether what is withheld is said by its own path as written, also within a list, not as the caller is shown
    /// it: for what judges the documents as they are written.
    by_value: bool,
    /// The entries whose keys were renamed.
    renamed: Renamed,
}

impl Walk<'_> {
    fn document(&mut self, document: &mut Map<String, Value>) {
        for (key, value) in document.iter_mut() {
            self.path.push(key.clone());
            self.shown.push(key.clone());
            self.value(value, Within::default());
            self.path.pop();
            self.shown.pop();
        }
    }

    /// Where the walk is, as what is withheld is said.
    fn here(&self) -> Vec<String> {
        match self.by_value {
            true => self.path.clone(),
            false => self.shown.clone(),
        }
    }

    fn withhold(&mut self, within: &Within) {
        let path = match self.by_value {
            true => self.path.clone(),
            false => within.list.clone().unwrap_or_else(|| self.shown.clone()),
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
                let stand_ins = match keyed_by_profiles(&self.path) {
                    true => withhold_keys(map, self.told),
                    false => Vec::new(),
                };
                let in_settings = settings(&self.path);
                let play = map.get("do").and_then(Value::as_str) == Some("play");
                for (key, value) in map.iter_mut() {
                    let written = (stand_ins.iter())
                        .find(|(_, shown)| shown == key)
                        .map_or_else(|| key.clone(), |(written, _)| written.clone());
                    let below = Within {
                        secret: within.secret || (in_settings && credential(&written)),
                        member: Some(written.clone()),
                        list: within.list.clone(),
                        play: within.play || (play && written == "with"),
                    };
                    self.path.push(written.clone());
                    self.shown.push(key.clone());
                    if written != *key {
                        self.renamed.push((self.path.clone(), self.shown.clone()));
                        self.withhold(&within);
                    }
                    self.value(value, below);
                    self.path.pop();
                    self.shown.pop();
                }
            }
            Value::Array(values) => {
                let list = within.list.clone().or_else(|| Some(self.here()));
                for (index, value) in values.iter_mut().enumerate() {
                    let below = Within {
                        list: list.clone(),
                        ..within.clone()
                    };
                    self.path.push(index.to_string());
                    self.shown.push(index.to_string());
                    self.value(value, below);
                    self.path.pop();
                    self.shown.pop();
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
                let profile = names_a_profile(member, within.play, text);
                let untold = text != PRIVATE && !(self.told)(text);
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
/// What is withheld is judged where it is: a value that reads `private`, an entry of a map keyed by profiles whose key
/// reads so, as a screen's behaviours for a hidden profile, and an element of a list that holds such a value, as a step
/// of a rule's `then` that plays for a hidden profile. Such an element is known by what it is, not by where it stands,
/// so the caller may add, change, move and take away the other elements of its list; only the element itself must stay
/// as written. Such an entry is known by its key as written: the caller may change the other entries of its map, and
/// writes the map back with the keys it was shown.
#[derive(Debug, Clone)]
pub struct Withholding {
    /// The keys of the profiles the caller may not be told of.
    pub hidden: BTreeSet<String>,
}

/// What of a document is withheld, by kind.
#[derive(Debug, Default)]
struct Hidden {
    /// The values that read `private`, outside lists, by their paths: a profile's key; and the entries of maps keyed
    /// by profiles whose keys read so, by their paths as written.
    values: Vec<Vec<String>>,
    /// The lists with elements that hold such a value, by their paths, with the indices of those elements.
    lists: std::collections::BTreeMap<Vec<String>, BTreeSet<usize>>,
}

/// What a path of a document holds, as far as a step must keep it: its value, and where each value at or within it is
/// written (the layer and the document, not the line, which an edit elsewhere in the document moves).
type Kept = (Option<Value>, Vec<(Vec<String>, Option<String>)>);

impl Withholding {
    /// `document`, the household's layers merged as written, as the caller is shown it: [`withhold`] with the profiles
    /// it may not be told of. `config.get` shows the documents so, and [`Withholding::unmasked`] reads what a caller
    /// writes back against the same, so that each entry's stand-in key, numbered in its map's order, stands for the
    /// same profile in both.
    pub fn show(
        &self,
        document: &mut Map<String, Value>,
        withheld: &mut Vec<Vec<String>>,
    ) -> Renamed {
        withhold(document, &self.hidden, withheld)
    }

    /// The document as the caller is shown it, as far as profiles go: their keys read `private`; with what was
    /// withheld so, and the entries whose keys were renamed.
    fn shown(&self, document: &Map<String, Value>) -> (Map<String, Value>, Hidden, Renamed) {
        let mut hidden = Hidden::default();
        let mut shown = document.clone();
        // What grants access is withheld of every caller, and is not this.
        let (secrets, _) = withheld_values(document, &|_| true);
        let told = |key: &str| !self.hidden.contains(key);
        let (masked, _) = withheld_values(&shown, &told);
        let renamed = self.show(&mut shown, &mut Vec::new());
        for path in masked.into_iter().filter(|path| !secrets.contains(path)) {
            match outermost_list(document, &path) {
                Some((list, index)) => drop(hidden.lists.entry(list).or_default().insert(index)),
                None => hidden.values.push(path),
            }
        }
        (shown, hidden, renamed)
    }

    /// `edits` with each `private` that stands where the caller is shown `private` for a profile's key in `document`,
    /// the documents as they are, put back to that key: what was saved as it was shown changes nothing there. An
    /// element of a list is known by what it is: an element written as one that was shown is put back to what it
    /// stands for, wherever it now stands in its list. The key of an entry the caller is shown in place of a profile's,
    /// as `private-2`, is put back too, in the paths of the edits and in the maps they write.
    pub fn unmasked(&self, document: &Map<String, Value>, edits: &[Edit]) -> Vec<Edit> {
        let (shown, _, renamed) = self.shown(document);
        (edits.iter())
            .map(|edit| match edit {
                Edit::Set { path, value } => {
                    let written = shown_path(path, &renamed, false);
                    let mut value = value.clone();
                    let mut at = Places {
                        written: written.clone(),
                        shown: path.clone(),
                    };
                    unmask(&mut value, &mut at, &shown, document, &renamed);
                    Edit::Set {
                        path: written,
                        value,
                    }
                }
                Edit::Drop { path } => Edit::Drop {
                    path: shown_path(path, &renamed, false),
                },
            })
            .collect()
    }

    /// The values a step that takes the documents from `before` to `after` writes anew where a profile is named that
    /// name no profile the caller may be told of, by their paths, each with the key written: a profile's it may not be
    /// told of, and a key no profile has; where a value is not as it was, and within a list, an element that the list
    /// had not before, wherever it stood; and an entry of a map keyed by profiles that the map had not before, keyed
    /// so. Both are answered alike ([`super::Editor`] judges them with a key nowhere in the documents in their place),
    /// so that what the caller may write tells it nothing of which hidden profiles there are, also where the
    /// configuration does not check that a profile is named, as a plugin's setting `profile`. An entry that was there
    /// is the caller's to keep as it was ([`Withholding::keeps`]), as a value that was there is.
    pub fn written(
        &self,
        before: &Map<String, Value>,
        after: &Map<String, Value>,
    ) -> Vec<WrittenKey> {
        let profiles: BTreeSet<&str> = (after.get("profiles").and_then(Value::as_object))
            .into_iter()
            .flat_map(|profiles| profiles.keys().map(String::as_str))
            .collect();
        let told = |key: &str| profiles.contains(key) && !self.hidden.contains(key);
        let (secrets, _) = withheld_values(after, &|_| true);
        let (values, entries) = withheld_values(after, &told);
        let mut written = Vec::new();
        for path in values {
            if secrets.contains(&path) || entries.contains(&path) {
                continue;
            }
            let Some(key) = at(after, &path).and_then(Value::as_str) else {
                continue;
            };
            let new = match outermost_list(after, &path) {
                Some((list, index)) => {
                    let element = |document: &Map<String, Value>, index: usize| {
                        at(document, &list)
                            .and_then(Value::as_array)
                            .and_then(|values| values.get(index))
                            .cloned()
                    };
                    let mine = element(after, index);
                    let count = |document: &Map<String, Value>| {
                        (at(document, &list)
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten())
                        .filter(|value| Some(*value) == mine.as_ref())
                        .count()
                    };
                    count(after) > count(before)
                }
                None => at(before, &path) != at(after, &path),
            };
            if new {
                written.push(WrittenKey {
                    path,
                    key: key.to_owned(),
                    entry: false,
                });
            }
        }
        for path in entries {
            if at(before, &path).is_none()
                && let Some(key) = path.last().cloned()
            {
                written.push(WrittenKey {
                    path,
                    key,
                    entry: true,
                });
            }
        }
        written
    }

    /// Whether a step that takes the documents from `before` to `after` keeps what is withheld of either as it was: each
    /// value that reads `private`, with where it is written, and each element of a list that holds such a value,
    /// wherever it stands in its list. Refused otherwise, as a value that holds something the caller is not shown.
    /// `origin` says where a path's value is written in each.
    pub fn keeps(
        &self,
        before: &Map<String, Value>,
        after: &Map<String, Value>,
        origin_before: &dyn Fn(&[String]) -> Option<String>,
        origin_after: &dyn Fn(&[String]) -> Option<String>,
    ) -> Result<(), Error> {
        let (_, mut hidden, _) = self.shown(before);
        let (_, also, _) = self.shown(after);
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
        Ok(())
    }
}

/// A key a step writes anew where a profile is named that names no profile the caller may be told of
/// ([`Withholding::written`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenKey {
    /// The path of the value that is the key, or of the entry keyed by it in a map keyed by profiles.
    pub path: Vec<String>,
    /// The key written.
    pub key: String,
    /// Whether it is the key of an entry, not a value.
    pub entry: bool,
}

/// The edits that put `swapped`'s key in place of each key of `written` ([`Withholding::written`]) in `after`: a
/// value by its path, an entry by taking it away and setting it under the other key, with the keys within it swapped
/// as well, and a list as a whole, as an edit takes a list.
pub fn swapping(
    after: &Map<String, Value>,
    written: &[WrittenKey],
    swapped: &dyn Fn(&str) -> String,
) -> Vec<Edit> {
    // Every value swapped first, so that an entry or a list moved or set whole carries the swaps within it.
    let mut document = Value::Object(after.clone());
    for WrittenKey { path, key, .. } in written.iter().filter(|written| !written.entry) {
        if let Some(value) = at_mut(&mut document, path) {
            *value = Value::String(swapped(key));
        }
    }
    // Within an entry moved, a value is set with it.
    let moved = |path: &[String]| {
        (written.iter()).any(|other| {
            other.entry && other.path.len() < path.len() && path.starts_with(&other.path)
        })
    };
    let mut lists: Vec<(Vec<String>, Value)> = Vec::new();
    let mut edits = Vec::new();
    // An entry within an entry moved is renamed where it is, so that the one moved carries it.
    for WrittenKey { path, key, .. } in written
        .iter()
        .filter(|written| written.entry && moved(&written.path))
    {
        let parent = &path[..path.len() - 1];
        if let Some(Value::Object(map)) = at_mut(&mut document, parent)
            && let Some(value) = map.remove(key)
        {
            map.insert(swapped(key), value);
        }
    }
    let Value::Object(document) = document else {
        return Vec::new();
    };
    for WrittenKey { path, key, entry } in written {
        let mut other = path.clone();
        if let Some(last) = other.last_mut() {
            *last = swapped(key);
        }
        // What is within an entry moved, a list as much as a value, is set with it.
        let list = outermost_list(after, path);
        if moved(path) || list.as_ref().is_some_and(|(list, _)| moved(list)) {
            continue;
        }
        match list {
            Some((list, _)) => {
                let at_list = match lists.iter().position(|(known, _)| *known == list) {
                    Some(index) => index,
                    None => {
                        let value = at(&document, &list).cloned().unwrap_or(Value::Null);
                        lists.push((list.clone(), value));
                        lists.len() - 1
                    }
                };
                let within = &path[list.len()..];
                if *entry {
                    let (_, parent) = within.split_last().unwrap_or((key, within));
                    if let Some(Value::Object(map)) = at_mut(&mut lists[at_list].1, parent)
                        && let Some(value) = map.remove(key)
                    {
                        map.insert(swapped(key), value);
                    }
                }
            }
            None if *entry => {
                edits.push(Edit::Drop { path: path.clone() });
                edits.push(Edit::Set {
                    path: other,
                    value: at(&document, path).cloned().unwrap_or(Value::Null),
                });
            }
            None => edits.push(Edit::Set {
                path: path.clone(),
                value: Value::String(swapped(key)),
            }),
        }
    }
    edits.extend(
        lists
            .into_iter()
            .map(|(path, value)| Edit::Set { path, value }),
    );
    edits
}

/// The value at `path` within `value`; a list's element by its index.
fn at_mut<'a>(value: &'a mut Value, path: &[String]) -> Option<&'a mut Value> {
    let mut value = value;
    for key in path {
        value = match value {
            Value::Object(map) => map.get_mut(key)?,
            Value::Array(values) => values.get_mut(key.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(value)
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
/// path as written, within a list too, and of the entries whose keys it renames among them, also apart.
fn withheld_values(
    document: &Map<String, Value>,
    told: &dyn Fn(&str) -> bool,
) -> (Vec<Vec<String>>, Vec<Vec<String>>) {
    let mut document = document.clone();
    let mut withheld = Vec::new();
    let mut walk = Walk {
        path: Vec::new(),
        shown: Vec::new(),
        told,
        withheld: &mut withheld,
        by_value: true,
        renamed: Vec::new(),
    };
    walk.document(&mut document);
    let entries = walk.renamed.into_iter().map(|(path, _)| path).collect();
    (withheld, entries)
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

/// Where a value of an edit is set: its path as written, and as the caller is shown it.
struct Places {
    written: Vec<String>,
    shown: Vec<String>,
}

impl Places {
    fn push(&mut self, written: &str, shown: &str) {
        self.written.push(written.to_owned());
        self.shown.push(shown.to_owned());
    }

    fn pop(&mut self) {
        self.written.pop();
        self.shown.pop();
    }
}

/// Puts back, within `value` set at `at`, each `private` where `shown` has `private` for a key of `document`: in a
/// map by its place, and in a list by what an element is, as an element written as one `shown` has at some index is put
/// back to what `document` has at that index; and in a map keyed by profiles, each key of an entry the caller is shown
/// in place of a profile's (`renamed`), unless the map has that profile's key besides.
fn unmask(
    value: &mut Value,
    at_path: &mut Places,
    shown: &Map<String, Value>,
    document: &Map<String, Value>,
    renamed: &Renamed,
) {
    match value {
        Value::String(text) if text == PRIVATE => {
            let masked = at(shown, &at_path.shown).and_then(Value::as_str) == Some(PRIVATE);
            if let Some(written) = at(document, &at_path.written)
                .filter(|written| masked && written.as_str() != Some(PRIVATE))
            {
                *value = written.clone();
            }
        }
        Value::Object(map) => {
            // The keys as written of the entries the caller is shown under other keys here.
            let entry = |key: &str| {
                let mut path = at_path.shown.clone();
                path.push(key.to_owned());
                (renamed.iter())
                    .find(|(_, shown)| *shown == path)
                    .and_then(|(written, _)| written.last().cloned())
            };
            if keyed_by_profiles(&at_path.written) {
                let keys: Vec<(String, String)> = (map.keys())
                    .filter_map(|key| Some((key.clone(), entry(key)?)))
                    .filter(|(_, written)| !map.contains_key(written))
                    .collect();
                if !keys.is_empty() {
                    for (key, value) in core::mem::take(map) {
                        let key = (keys.iter())
                            .find(|(shown, _)| *shown == key)
                            .map_or(key, |(_, written)| written.clone());
                        map.insert(key, value);
                    }
                }
            }
            for (key, value) in map.iter_mut() {
                let mut path = at_path.written.clone();
                path.push(key.clone());
                let shown_key = (renamed.iter())
                    .find(|(written, _)| *written == path)
                    .and_then(|(_, shown)| shown.last().cloned())
                    .unwrap_or_else(|| key.clone());
                at_path.push(key, &shown_key);
                unmask(value, at_path, shown, document, renamed);
                at_path.pop();
            }
        }
        Value::Array(values) => {
            let shown_list = at(shown, &at_path.shown)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let written_list = at(document, &at_path.written)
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

    /// A rule written for a hidden profile, and a screen that only hidden profiles have, are listed under their keys,
    /// with the profile's key read `private` in them: a key the household chose is that entry's name.
    #[test]
    fn what_belongs_to_a_hidden_profile_alone_is_listed_with_private() {
        let document = json!({
            "profiles": {
                "family": { "home": "stories", "screens": ["stories"] },
                "dad": { "home": "dad-audiobooks", "screens": ["dad-audiobooks", { "screen": "stories" }] },
            },
            "screens": {
                "stories": { "placements": { "audiobooks": { "screen": "dad-audiobooks" } } },
                "dad-audiobooks": { "placements": {} },
            },
            "rules": {
                "dad-bedtime": { "scope": { "profile": "dad" } },
                "family-quiet": { "scope": { "profile": "family" } },
            },
        });
        let (shown, paths) = withheld(document.clone(), &["dad"]);
        assert_eq!(shown["rules"]["dad-bedtime"]["scope"]["profile"], PRIVATE);
        assert_eq!(
            shown["rules"]["family-quiet"],
            document["rules"]["family-quiet"]
        );
        assert_eq!(shown["screens"], document["screens"]);
        assert!(
            paths.contains(&"rules.dad-bedtime.scope.profile".to_owned()),
            "{paths:?}"
        );
        assert!(
            !paths.iter().any(|path| path.starts_with("screens")),
            "{paths:?}"
        );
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

    /// A word the configuration takes in place of a profile's key, or a parameter of a rule's template, names no
    /// profile to [`profiles_named`], and is shown as written by [`withhold`] where a profile of that key is hidden:
    /// both read profiles by the one rule.
    #[test]
    fn a_word_for_a_profile_names_none() {
        let words = json!({ "rules": { "r": { "then": [
            { "do": "play", "with": { "item": "radio", "profile": "active" } },
            { "do": "play", "with": { "item": "radio", "profile": "household" } },
            { "do": "profile.switch", "with": { "profile": "$profile" } },
        ] } }, "collections": { "mine": { "smart": { "favourites-of": "profile" } } } });
        let mut named = BTreeSet::new();
        profiles_named(&words, &mut named);
        assert_eq!(named, BTreeSet::new());
        let hidden = ["active", "household", "profile", "$profile"];
        assert_eq!(withheld(words.clone(), &hidden), (words, Vec::new()));

        // Outside a step `play`, `active` is a profile's key as any other.
        let switch = json!({ "rules": { "r": { "then": [
            { "do": "profile.switch", "with": { "profile": "active" } },
        ] } } });
        let mut named = BTreeSet::new();
        profiles_named(&switch, &mut named);
        assert_eq!(named, BTreeSet::from(["active".to_owned()]));
        let (shown, paths) = withheld(switch, &["active"]);
        assert_eq!(
            shown["rules"]["r"]["then"][0]["with"]["profile"],
            json!(PRIVATE)
        );
        assert_eq!(paths.len(), 1);
    }

    /// A hidden profile's key as the key of an entry of a map keyed by profiles, as a screen's behaviours for it, reads
    /// `private`, the entry listed as written, and its path is said as the caller is shown it.
    #[test]
    fn a_hidden_profile_s_key_of_an_entry_reads_private() {
        let label = json!({ "core.label": "Bajki" });
        let (shown, paths) = withheld(
            json!({ "screens": { "stories": { "behaviours": { "profiles": {
                "dad": label.clone(), "mia": { "core.label": "Mia's" },
            } } } } }),
            &["dad"],
        );
        let profiles = &shown["screens"]["stories"]["behaviours"]["profiles"];
        assert_eq!(
            *profiles,
            json!({ "private": label, "mia": { "core.label": "Mia's" } })
        );
        assert_eq!(paths, ["screens.stories.behaviours.profiles.private"]);
    }

    /// Several hidden profiles in one map read `private`, `private-2` and on, in the map's order; a tile's and an
    /// item's maps are keyed by profiles too.
    #[test]
    fn hidden_profiles_of_one_map_read_private_and_a_number() {
        let document = json!({
            "screens": { "stories": { "placements": { "radio": { "behaviours": { "profiles": {
                "dad": { "core.hidden": true }, "mum": { "core.hidden": false }, "mia": { "core.label": "R" },
            } } } } } },
            "items": { "itm_0000000000000000000000000a": { "profiles": {
                "mum": { "core.label": "M" }, "dad": { "core.label": "D" },
            } } },
        });
        let (shown, mut paths) = withheld(document, &["dad", "mum"]);
        let tile = &shown["screens"]["stories"]["placements"]["radio"]["behaviours"]["profiles"];
        assert_eq!(
            *tile,
            json!({
                "private": { "core.hidden": true },
                "private-2": { "core.hidden": false },
                "mia": { "core.label": "R" },
            })
        );
        let item = &shown["items"]["itm_0000000000000000000000000a"]["profiles"];
        assert_eq!(
            *item,
            json!({ "private": { "core.label": "D" }, "private-2": { "core.label": "M" } })
        );
        paths.sort();
        assert_eq!(
            paths,
            [
                "items.itm_0000000000000000000000000a.profiles.private",
                "items.itm_0000000000000000000000000a.profiles.private-2",
                "screens.stories.placements.radio.behaviours.profiles.private",
                "screens.stories.placements.radio.behaviours.profiles.private-2",
            ]
        );
    }

    /// A key the map has already, as `private` (which no profile may be keyed by, but documents not valid yet may
    /// write), is not written over: a hidden profile's entry beside it takes the next number.
    #[test]
    fn a_hidden_profile_s_entry_beside_a_key_private_takes_another() {
        let (shown, paths) = withheld(
            json!({ "screens": { "stories": { "behaviours": { "profiles": {
                "dad": { "core.label": "D" }, "private": { "core.label": "P" },
            } } } } }),
            &["dad"],
        );
        assert_eq!(
            shown["screens"]["stories"]["behaviours"]["profiles"],
            json!({ "private": { "core.label": "P" }, "private-2": { "core.label": "D" } })
        );
        assert_eq!(paths, ["screens.stories.behaviours.profiles.private-2"]);
    }

    /// A told profile's key is left as written, and so is a key that names no profile: a template's parameter. A map
    /// `profiles` that is not keyed by profiles, as a screen keyed `profiles`, is another thing's.
    #[test]
    fn a_told_profile_s_entry_is_left_alone() {
        let document = json!({
            "screens": {
                "stories": { "behaviours": { "profiles": { "mia": { "core.label": "M" }, "$profile": {} } } },
                "profiles": { "name": "Profiles", "placements": { "dad": { "label": "Dad" } } },
            },
        });
        let (shown, paths) = withheld(document.clone(), &["dad", "$profile"]);
        assert_eq!(shown, document);
        assert!(paths.is_empty(), "{paths:?}");
        assert!(stand_in("private") && stand_in("private-2") && stand_in("private-13"));
        for key in ["private-", "private-x", "privates", "private-eye"] {
            assert!(!stand_in(key), "{key}");
        }
    }

    /// Where a value within such an entry is written is said by the path the caller is shown.
    #[test]
    fn an_origin_within_a_hidden_profile_s_entry_is_said_as_shown() {
        let Value::Object(mut document) = json!({ "screens": { "stories": { "behaviours": { "profiles": {
            "dad": { "core.label": "D" },
        } } } } }) else {
            unreachable!()
        };
        let renamed = withhold(&mut document, &["dad".to_owned()].into(), &mut Vec::new());
        let path = |keys: &[&str]| keys.iter().map(|key| (*key).to_owned()).collect::<Vec<_>>();
        let mut origins = vec![jukelet_api::config::Origin {
            path: path(&[
                "screens",
                "stories",
                "behaviours",
                "profiles",
                "dad",
                "core.label",
            ]),
            layer: "files".into(),
            document: "/home/made-up/jukelet/home.yaml".into(),
            line: Some(4),
            column: Some(7),
        }];
        rename_origins(&mut origins, &renamed);
        assert_eq!(
            origins[0].path,
            path(&[
                "screens",
                "stories",
                "behaviours",
                "profiles",
                "private",
                "core.label"
            ])
        );
    }

    fn map(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            _ => panic!("a document is a map"),
        }
    }

    /// The map written back as it was shown puts back the keys it stands for, and keeps the hidden entries; changing or
    /// dropping one, by its key shown or as written, or adding one, changes what is withheld.
    #[test]
    fn a_hidden_profile_s_entry_is_kept_by_its_key() {
        let withholding = Withholding {
            hidden: ["dad".to_owned(), "mum".to_owned()].into(),
        };
        let before = map(json!({
            "profiles": { "dad": {}, "mum": {}, "mia": {} },
            "screens": { "stories": { "behaviours": { "profiles": {
                "dad": { "core.label": "D" }, "mum": { "core.label": "M" }, "mia": { "core.label": "Mia" },
            } } } },
        }));
        let behaviours = ["screens", "stories", "behaviours"]
            .map(String::from)
            .to_vec();
        let at_private = |keys: &[&str]| {
            let mut path = behaviours.clone();
            path.push("profiles".into());
            path.extend(keys.iter().map(|key| (*key).to_owned()));
            path
        };
        let as_shown = json!({ "profiles": {
            "private": { "core.label": "D" }, "private-2": { "core.label": "M" }, "mia": { "core.label": "Mine" },
        } });
        let unmasked = withholding.unmasked(
            &before,
            &[Edit::Set {
                path: behaviours.clone(),
                value: as_shown,
            }],
        );
        let Edit::Set { value, .. } = &unmasked[0] else {
            panic!("{unmasked:?}")
        };
        assert_eq!(
            value["profiles"],
            json!({ "dad": { "core.label": "D" }, "mum": { "core.label": "M" }, "mia": { "core.label": "Mine" } })
        );
        // A path through a key shown is put back to the key it stands for.
        let unmasked = withholding.unmasked(
            &before,
            &[Edit::Drop {
                path: at_private(&["private-2"]),
            }],
        );
        assert_eq!(
            unmasked,
            [Edit::Drop {
                path: at_private(&["mum"])
            }]
        );
        let place = |_: &[String]| Some("home.yaml".to_owned());
        let after = |edit: &dyn Fn(&mut Map<String, Value>)| {
            let mut after = before.clone();
            edit(&mut after);
            after
        };
        let entries = |document: &mut Map<String, Value>| -> Map<String, Value> {
            map(document["screens"]["stories"]["behaviours"]["profiles"].take())
        };
        let with_entries = |document: &mut Map<String, Value>, entries: Map<String, Value>| {
            document["screens"]["stories"]["behaviours"]["profiles"] = Value::Object(entries);
        };
        let kept = after(&|document| {
            let mut kept = entries(document);
            kept["mia"] = json!({ "core.label": "Mine" });
            with_entries(document, kept);
        });
        assert!(withholding.keeps(&before, &kept, &place, &place).is_ok());
        let changed = after(&|document| {
            let mut changed = entries(document);
            changed["dad"] = json!({ "core.label": "Other" });
            with_entries(document, changed);
        });
        let dropped = after(&|document| {
            let mut dropped = entries(document);
            dropped.remove("mum");
            with_entries(document, dropped);
        });
        for after in [changed, dropped] {
            let refused = withholding
                .keeps(&before, &after, &place, &place)
                .unwrap_err();
            assert_eq!(refused.reason.as_deref(), Some("withheld"));
        }
        // An entry added under a hidden profile's key, or a key no profile has, is written anew, alike.
        for key in ["dad", "nobody"] {
            let mut without = before.clone();
            let mut gone = entries(&mut without);
            gone.remove("dad");
            with_entries(&mut without, gone);
            let mut added = without.clone();
            let mut more = entries(&mut added);
            more.insert(key.into(), json!({ "core.label": "New" }));
            with_entries(&mut added, more);
            let written = withholding.written(&without, &added);
            assert_eq!(
                written,
                [WrittenKey {
                    path: at_private(&[key]),
                    key: key.into(),
                    entry: true,
                }]
            );
            let swapped = swapping(&added, &written, &|key| format!("{key}-0"));
            assert_eq!(
                swapped,
                [
                    Edit::Drop {
                        path: at_private(&[key])
                    },
                    Edit::Set {
                        path: at_private(&[&format!("{key}-0")]),
                        value: json!({ "core.label": "New" }),
                    },
                ]
            );
        }
        // An entry that was there is not written anew: it is kept as it was.
        assert!(withholding.written(&before, &kept).is_empty());
    }

    /// A new entry under a hidden profile's key that holds a value naming another hidden profile is moved under its
    /// stand-in key with that value swapped within it, as one under a key no profile has holding another such key.
    #[test]
    fn an_entry_moved_carries_the_keys_swapped_within_it() {
        let withholding = Withholding {
            hidden: ["dad".to_owned(), "grandma".to_owned()].into(),
        };
        let before = map(json!({
            "profiles": { "dad": {}, "grandma": {}, "mia": {} },
            "screens": { "stories": { "behaviours": { "profiles": { "mia": { "core.next": "group" } } } } },
        }));
        let edits = |entry: &str, inner: &str| {
            let mut after = before.clone();
            after["screens"]["stories"]["behaviours"]["profiles"][entry] =
                json!({ "core.next": { "do": "profile.switch", "with": { "profile": inner } } });
            let written = withholding.written(&before, &after);
            let edits = swapping(&after, &written, &|key| format!("{key}-0"));
            serde_json::to_string(&edits)
                .unwrap()
                .replace(inner, "<inner>")
                .replace(entry, "<entry>")
        };
        let hidden = edits("dad", "grandma");
        assert_eq!(hidden, edits("nobody", "nobody2"));
        assert!(hidden.contains("<inner>-0"), "{hidden}");
        assert!(!hidden.contains("\"<inner>\""), "{hidden}");
    }

    /// A new entry under a hidden profile's key whose value holds a list naming another hidden profile is moved whole
    /// under its stand-in key, the list within it swapped, as one under a key no profile has holding another such key:
    /// the list is not set again under the key as written.
    #[test]
    fn an_entry_moved_carries_a_list_swapped_within_it() {
        let withholding = Withholding {
            hidden: ["dad".to_owned(), "grandma".to_owned()].into(),
        };
        let before = map(json!({
            "profiles": { "dad": {}, "grandma": {}, "mia": {} },
            "screens": { "stories": { "behaviours": { "profiles": { "mia": { "core.next": "group" } } } } },
        }));
        let edits = |entry: &str, inner: &str| {
            let mut after = before.clone();
            after["screens"]["stories"]["behaviours"]["profiles"][entry] = json!({ "core.on-enter": [
                { "do": "say.time" },
                { "do": "profile.switch", "with": { "profile": inner } },
            ] });
            let written = withholding.written(&before, &after);
            let edits = swapping(&after, &written, &|key| format!("{key}-0"));
            serde_json::to_string(&edits)
                .unwrap()
                .replace(inner, "<inner>")
                .replace(entry, "<entry>")
        };
        let hidden = edits("dad", "grandma");
        assert_eq!(hidden, edits("nobody", "nobody2"));
        assert!(hidden.contains("<inner>-0"), "{hidden}");
        assert!(
            !hidden.contains("\"<entry>\",\"core.on-enter\""),
            "{hidden}"
        );
    }
}
