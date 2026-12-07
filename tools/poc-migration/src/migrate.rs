//! From the PoC's configuration to documents of Jukelet's layer `files` (`docs/config-schema.md`, section 9).
//!
//! What Jukelet reads today is written into the documents. What it does not read yet is never left out
//! unsaid: each such element is a [`Pending`] with the reason and what it waits for, and is written to the file of
//! pending elements in the form the documents will take it.

use crate::poc::{self, Continue, Entry, GenreType, Kind};
use crate::yaml::{Yaml, map, texts};
use jukelet_plugin_api::naming::device_word;
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization::UnicodeNormalization;

/// The names of the files written.
pub const HOUSEHOLD: &str = "household.yaml";
pub const SCREENS: &str = "screens.yaml";
/// Not a document of the layer: the layer reads files that end in `.yaml` or `.yml`.
pub const PENDING: &str = "migration-pending.yaml.txt";
pub const REPORT: &str = "migration-report.txt";

/// What an element waits for.
const SPOTIFY: &str = "the household's Spotify app and accounts: the migration with --spotify write, and the \
                       source's `client-id` and `accounts` added (`jukelet accounts spotify-app`)";
const SPOTIFY_ITEMS: &str = "the migration: overrides of Spotify's items by the identifiers the source gives them \
                             since row C1 of docs/plan-0.4.md, which it does not write yet (row F1)";
const SEARCHED: &str = "the household: the item found once, as in the service's app, and written as `item`; the \
                        migration looks nothing up, and a node's search of the catalogue is row E3 of \
                        docs/plan-0.4.md";
const SPOTIFY_LIBRARY: &str = "the migration: placements that explore the shelves of the Spotify source's tree, \
                               which it offers since row C2 of docs/plan-0.4.md and the migration does not write \
                               yet (row F1)";
const ARTISTS: &str = "what an artist's key does and shows, which no row of docs/plan-0.4.md builds; top tracks are \
                       for the parity list of row F2 (D94)";
const NEXT_ALBUM: &str = "the parity list of row F2 of docs/plan-0.4.md (D94): no value of `core.next` continues \
                          a key of a library screen with its album";
const NEXT_DEFAULT: &str = "the parity list of row F2 of docs/plan-0.4.md (D94): nothing continues a single track \
                            with its album, or with its artist's tracks, unasked";
const REMOTE_PICTURES: &str = "pictures read from an address: not planned in a row yet (docs/config-schema.md, \
                               section 10)";

// Why an element waits, and for what.
const WHY_REMOTE_PICTURE: (&str, &str) = (
    "Jukelet reads pictures from files of the configuration's folder only",
    REMOTE_PICTURES,
);
const WHY_PICTURE: (&str, &str) = (
    "a picture is a PNG or JPEG file named by its path below the configuration's folder, without \
     '..': copy the file there and name it at this place as `icon: { file: … }`",
    "the household: nothing in the plans",
);
const WHY_SPOTIFY_ITEM: (&str, &str) = (
    "the documents name no Spotify source while they hold no app and accounts of the household's: \
     a node does not start a source `spotify` without its `client-id` and an account",
    SPOTIFY,
);
const WHY_ARTIST_SETTINGS: (&str, &str) = (
    "the entry sets what a press on the artist does and what the artist's screen shows; Jukelet \
     has no behaviours of an artist yet",
    ARTISTS,
);
const WHY_ITEM_OVERRIDES: (&str, &str) = (
    "labels, icons and hiding of single tracks and episodes are overrides of items, \
     `items.<identifier>`, and an item's identifier is derived from what its source calls it, \
     which the migration does not derive from the PoC's identifiers yet",
    SPOTIFY_ITEMS,
);
const WHY_FAVOURITES: (&str, &str) = (
    "the PoC's heart marks a track in the Spotify account, and its key 'Ulubione utwory' lists \
     the account's liked tracks. The documents have the keys with Jukelet's own favourites, which \
      a profile keeps on the node; what the account holds is not among them. A mark is written to \
      the account too where the source has the permission `favourites` and the profile the \
      behaviour `core.favourite.to-account` (row C2 of docs/plan-0.4.md)",
    "the household: the permission and the behaviour, if marks are to reach the account",
);
const WHY_EVERY_ARTIST: (&str, &str) = (
    "the settings say what a press on any artist does and what an artist's screen shows; Jukelet \
     has no behaviours of an artist yet",
    ARTISTS,
);
const WHY_DEFAULT_NEXT: (&str, &str) = (
    "neither the entry nor what it is in has `continue`: the PoC then follows the track with the \
     rest of its album, or with its artist's tracks when the album has that one track. A \
     placement of a library screen plays its item alone",
    NEXT_DEFAULT,
);
const WHY_LIMIT_RECORDING: (&str, &str) = (
    "the recording of the limit's words belongs to the rule that says them, and the rule waits: \
     it is to be written with the rule, and the file copied below the folder of the documents",
    SPOTIFY,
);
/// What an artist or a show among a rule's `items` covers, which differs from what the PoC counts.
const COVERS: &str = " An artist named among a rule's `items` covers the albums and tracks the Spotify source \
                      keeps under it, those whose first artist it is, and a show its episodes (row C2 of \
                      docs/plan-0.4.md); the PoC counts every tile of such a genre.";
const WHY_LIMIT_NOT_SET: (&str, &str) = (
    "the number of the limit is not in config.yaml: the PoC keeps it, with the grace period, in \
     the state of its settings page, and limits nothing until it is set there. Run the migration \
     with --story-limit (and --story-grace) to have the rule written",
    "the household: the limit's number",
);
const WHY_LIMIT_OF_NOTHING: (&str, &str) = (
    "every item the limit counts waits for the Spotify source, and a limit without items would \
     count and close everything. The rule is to be written once its items are, with them as its \
     `items`",
    SPOTIFY,
);
const WHY_LIMIT_ITEMS: (&str, &str) = (
    "these items of the genres with the limit wait for the Spotify source; until they are written \
      and added here, the limit neither counts nor closes them",
    SPOTIFY,
);
const WHY_LIMIT_MESSAGE: (&str, &str) = (
    "a press on a closed key plays a recorded message in the PoC, whose words are in no file of \
     it. Run the migration with --story-say and --language to have them written as the rule's \
     `say`, and with --story-recording for the recording itself",
    "the household: the words of the message",
);

/// Whether Spotify's items are written into the documents before the program has a Spotify source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spotify {
    /// Into the file of pending elements; the documents hold what a node applies today.
    Pending,
    /// Into the documents, as section 4 of the schema writes them, with a source `spotify` that names its plugin
    /// only. `jukelet config check` accepts them; a node starts the source once the household adds the client ID
    /// of its app and its accounts.
    Write,
}

/// What the PoC keeps outside `config.yaml`, in its environment and in the state of its settings page, and what
/// Jukelet needs that the PoC does not have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// The speaker (the PoC's `SONOS_SPEAKER`) as the Sonos plugin names it: its room as a word.
    pub sonos: String,
    /// Addresses of speakers that a search does not find (the PoC's `SONOS_IP`).
    pub sonos_hosts: Vec<String>,
    /// The folder of the local files (the PoC's `SONOS_MEDIA_DIR`).
    pub media: Option<String>,
    /// The highest volume the volume keys set (the PoC's `STREAMBOX_MAX_VOLUME`).
    pub max_volume: i64,
    /// The step of a volume key (the PoC's `STREAMBOX_VOLUME_STEP`).
    pub volume_step: i64,
    /// The daily limit of the PoC's settings page; without it the PoC limits nothing.
    pub story_limit: Option<i64>,
    /// The seconds a story plays before it counts, of the PoC's settings page.
    pub story_grace: Option<i64>,
    /// The key and the name of the one profile: the PoC has no profiles.
    pub profile: String,
    pub profile_name: String,
    /// What a press on a story hears once the limit is reached: the household's words, said in `language`. The PoC
    /// plays a recording (its `STREAMBOX_STORY_LIMIT_MESSAGE`), whose words no file of it holds.
    pub story_say: Option<String>,
    /// The recording of those words, a sound file below the folder of the configuration.
    pub story_recording: Option<String>,
    pub language: Option<String>,
    pub timezone: Option<String>,
    pub spotify: Spotify,
    /// The Spotify Connect device the PoC plays on when no speaker is set: its `SPOTIFY_PREFERRED_DEVICE`, or the
    /// name of the machine it runs on without it. Written as a commented output, which the household confirms.
    pub spotify_device: Option<String>,
}

impl Options {
    /// The PoC's own defaults, for the speaker given.
    pub fn new(sonos: &str) -> Self {
        Self {
            sonos: sonos.to_owned(),
            sonos_hosts: Vec::new(),
            media: None,
            max_volume: 70,
            volume_step: 10,
            story_limit: None,
            story_grace: None,
            profile: "family".to_owned(),
            profile_name: "Family".to_owned(),
            story_say: None,
            story_recording: None,
            language: None,
            timezone: None,
            spotify: Spotify::Pending,
            spotify_device: None,
        }
    }

    fn check(&self) -> Result<(), String> {
        let key = |text: &str| {
            !text.is_empty()
                && !text.starts_with('-')
                && (text.chars()).all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        };
        if !key(&self.sonos) {
            return Err(format!(
                "the speaker '{}' is not written as the Sonos plugin names it: its room as a word, in lower-case \
                 letters, digits and hyphens ('Pokój Mii' is 'pokoj-mii')",
                self.sonos
            ));
        }
        for host in &self.sonos_hosts {
            jukelet_plugin_sonos::check_host(host)
                .map_err(|reason| format!("--sonos-host: {reason}"))?;
        }
        if !key(&self.profile) {
            return Err(format!(
                "the profile's key '{}' is not a key: lower-case letters, digits and hyphens",
                self.profile
            ));
        }
        if self.profile_name.trim().is_empty() {
            return Err("the profile needs a name".to_owned());
        }
        // The name is written into a comment of the documents and into the report, where a control character
        // would break the line or the terminal that shows it.
        if let Some(device) = &self.spotify_device
            && device.chars().any(char::is_control)
        {
            return Err(format!(
                "the Spotify Connect device {device:?} has a control character: give its name as the service's app \
                 shows it"
            ));
        }
        if let Some(device) = &self.spotify_device
            && device_word(device).is_empty()
        {
            return Err(format!(
                "the Spotify Connect device '{device}' has no letter or digit, by which the output would name it"
            ));
        }
        let within = |what: &str, value: i64, from: i64, to: i64| {
            if (from..=to).contains(&value) {
                Ok(())
            } else {
                Err(format!("{what} is from {from} to {to}, not {value}"))
            }
        };
        let spoken = (self.language.as_deref())
            .and_then(|tag| tag.split('-').next())
            .is_some_and(|primary| ["en", "pl"].contains(&primary.to_lowercase().as_str()));
        match (&self.story_say, &self.story_recording) {
            (Some(words), _) if words.trim().is_empty() => {
                return Err("the words of the limit are not empty".to_owned());
            }
            (Some(_), _) if !spoken => {
                return Err(
                    "the words of the limit are said in the household's language: name it with --language, as pl \
                     or en, the languages the node speaks"
                        .to_owned(),
                );
            }
            (None, Some(_)) => {
                return Err(
                    "a recording is of the words of the limit: give them with --story-say"
                        .to_owned(),
                );
            }
            _ => {}
        }
        if let Some(file) = &self.story_recording {
            let lower = file.to_lowercase();
            let sound = ["aac", "flac", "mp3", "ogg", "opus", "wav"]
                .iter()
                .any(|kind| lower.ends_with(&format!(".{kind}")));
            let inside = !file.starts_with('/')
                && !file.contains(['\\', ':'])
                && file.split('/').all(|part| !part.is_empty() && part != "..");
            if !sound || !inside {
                return Err(format!(
                    "the recording '{file}' is not a sound file (aac, flac, mp3, ogg, opus or wav) named by its \
                     path below the folder of the configuration, without '..'"
                ));
            }
        }
        within("the highest volume", self.max_volume, 1, 100)?;
        within("the volume step", self.volume_step, 1, 50)?;
        within(
            "the grace period, in seconds,",
            self.story_grace.unwrap_or(60),
            0,
            600,
        )?;
        // Nothing of a limit without its number: a half of a limit is not written, and nothing given is dropped.
        let of_the_limit = [
            ("--story-grace", self.story_grace.is_some()),
            ("--story-say", self.story_say.is_some()),
            ("--story-recording", self.story_recording.is_some()),
        ];
        if let Some((option, _)) =
            (of_the_limit.iter()).find(|(_, given)| *given && self.story_limit.is_none())
        {
            return Err(format!(
                "{option} is of the daily limit, which is written when its number is given: add --story-limit"
            ));
        }
        within("the daily limit", self.story_limit.unwrap_or(0), 0, 50)
    }
}

/// An element of the PoC's configuration that the documents do not hold yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    /// What kind of element it is; the report counts by it.
    pub kind: &'static str,
    /// Where it is in the PoC's configuration.
    pub from: String,
    /// Where it belongs in Jukelet's.
    pub at: String,
    pub reason: String,
    pub waits_for: &'static str,
    /// What is to be written at `at`, in the schema's form where the schema fixes one.
    pub write: Option<Yaml>,
    /// What the PoC's configuration says, where Jukelet has no form for it yet.
    pub poc: Option<Yaml>,
}

/// What a migration made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Migration {
    /// The files to write, each with its name and its text; the report is the last.
    pub files: Vec<(&'static str, String)>,
    /// What was carried over, by kind, with how many.
    pub carried: Vec<(&'static str, usize)>,
    pub pending: Vec<Pending>,
    /// What a person must know or do: differences in behaviour, files to copy.
    pub notes: Vec<String>,
    /// The picture files the documents name, by their paths below the folder of the configuration, which are their
    /// paths below the PoC's folder.
    pub pictures: Vec<String>,
    /// The picture files that only pending elements name: no document names them yet, so nothing checks them.
    pub pictures_pending: Vec<String>,
}

/// The picture files that icons name in what is written here, in the order they are met.
fn picture_files(written: &Yaml, found: &mut Vec<String>) {
    match written {
        Yaml::Map(fields) => {
            for (key, value) in fields {
                if let (true, Yaml::Map(icon)) = (key == "icon" || key == "core.icon", value) {
                    for (field, file) in icon {
                        if let (true, Yaml::Text(file)) = (field == "file", file) {
                            found.push(file.clone());
                        }
                    }
                }
                picture_files(value, found);
            }
        }
        Yaml::List(list) => list.iter().for_each(|value| picture_files(value, found)),
        _ => {}
    }
}

/// A text as a key: lower case, letters without their diacritics, anything else a hyphen.
pub fn slug(text: &str) -> String {
    let mut word = String::new();
    for character in text.nfd().flat_map(char::to_lowercase) {
        let plain = match character {
            'a'..='z' | '0'..='9' => Some(character),
            'ł' => Some('l'),
            'ø' => Some('o'),
            'đ' | 'ð' => Some('d'),
            'ı' => Some('i'),
            'ß' => {
                word.push('s');
                Some('s')
            }
            'æ' => {
                word.push('a');
                Some('e')
            }
            'œ' => {
                word.push('o');
                Some('e')
            }
            // The marks that the decomposition leaves after their letters.
            '\u{300}'..='\u{36f}' => continue,
            _ => None,
        };
        match plain {
            Some(letter) => word.push(letter),
            None if !word.is_empty() && !word.ends_with('-') => word.push('-'),
            None => {}
        }
    }
    let word = word.trim_end_matches('-');
    if word.is_empty() {
        "item".to_owned()
    } else {
        word.to_owned()
    }
}

/// `base`, or `base-2`, `base-3` and so on while the key is taken; the key is then taken.
fn free(taken: &mut BTreeSet<String>, base: &str) -> String {
    let mut key = base.to_owned();
    let mut number = 1;
    while !taken.insert(key.clone()) {
        number += 1;
        key = format!("{base}-{number}");
    }
    key
}

/// A screen being made.
struct Screen {
    key: String,
    name: String,
    behaviours: Vec<(String, Yaml)>,
    placements: Vec<(String, Yaml)>,
    /// The screens its placements open.
    opens: Vec<String>,
    /// Whether a placement of it plays something or does something.
    content: bool,
}

/// What an entry's placement is made with.
struct Place<'a> {
    screen: usize,
    order: i64,
    key: String,
    from: &'a str,
    label: Option<&'a str>,
    icon: Option<Yaml>,
}

struct Migrator<'a> {
    options: &'a Options,
    settings: poc::ArtistSettings,
    screens: Vec<Screen>,
    screen_keys: BTreeSet<String>,
    /// The radio stations, each with its key, name and address.
    stations: Vec<(String, String, String)>,
    /// The items the daily limit counts and closes, and whether some of them wait.
    limited: Vec<Yaml>,
    limited_pending: Vec<Yaml>,
    /// The entries of genres with the limit that are written by name only: their items are not known.
    limited_unnamed: Vec<String>,
    /// The artists that have no `continue`, their own or handed down.
    artists_without_next: usize,
    /// Whether `continue: artist` was written as `core.next: artist` anywhere.
    artist_next: bool,
    files: usize,
    spotify: usize,
    pending: Vec<Pending>,
    notes: Vec<String>,
}

fn item(source: &str, field: &str, id: &str) -> Yaml {
    map([("source", source.into()), (field, id.into())])
}

impl Migrator<'_> {
    fn wait(
        &mut self,
        kind: &'static str,
        from: &str,
        at: String,
        (reason, waits_for): (&str, &'static str),
        write: Option<Yaml>,
        poc: Option<Yaml>,
    ) {
        self.pending.push(Pending {
            kind,
            from: from.to_owned(),
            at,
            reason: reason.to_owned(),
            waits_for,
            write,
            poc,
        });
    }

    /// An icon as a placement writes it. A picture is a file below the folder of the configuration, as Jukelet
    /// reads pictures; any other waits.
    fn icon(
        &mut self,
        emoji: Option<&str>,
        image: Option<&str>,
        from: &str,
        at: &str,
    ) -> Option<Yaml> {
        let mut icon = Vec::new();
        if let Some(emoji) = emoji.filter(|emoji| !emoji.trim().is_empty()) {
            icon.push(("emoji".to_owned(), emoji.into()));
        }
        if let Some(image) = image.filter(|image| !image.is_empty()) {
            let path = image.strip_prefix("./").unwrap_or(image);
            let lower = path.to_lowercase();
            let remote = lower.starts_with("http://") || lower.starts_with("https://");
            let kind = [".png", ".jpg", ".jpeg"]
                .iter()
                .any(|end| lower.ends_with(end));
            let inside = !path.starts_with('/')
                && !path.contains(['\\', ':'])
                && path.split('/').all(|part| !part.is_empty() && part != "..");
            if remote {
                self.wait(
                    "remote-picture",
                    from,
                    format!("{at}.icon"),
                    WHY_REMOTE_PICTURE,
                    None,
                    Some(map([("image", image.into())])),
                );
            } else if kind && inside {
                icon.push(("file".to_owned(), path.into()));
            } else {
                self.wait(
                    "picture",
                    from,
                    format!("{at}.icon"),
                    WHY_PICTURE,
                    None,
                    Some(map([("image", image.into())])),
                );
            }
        }
        (!icon.is_empty()).then_some(Yaml::Map(icon))
    }

    /// What `continue` is in Jukelet, where it is written at a screen or a placement: the behaviour `core.next`
    /// of the same word, or for `album`, which no value of `core.next` is for a key of a library screen, nothing
    /// and a pending element.
    fn next(&mut self, mode: Continue, from: &str, at: &str) -> Option<(String, Yaml)> {
        if mode != Continue::Album {
            self.artist_next |= mode == Continue::Artist;
            return Some(("core.next".to_owned(), mode.word().into()));
        }
        self.wait(
            "continue",
            from,
            format!("{at}.behaviours"),
            (
                "the PoC plays the rest of the album after a track of Spotify, and nothing after anything else",
                NEXT_ALBUM,
            ),
            None,
            Some(map([("continue", mode.word().into())])),
        );
        None
    }

    fn screen(&mut self, base: &str, name: &str, next: Option<Continue>, from: &str) -> usize {
        let key = free(&mut self.screen_keys, base);
        let at = format!("screens.{key}");
        let behaviours = next
            .and_then(|mode| self.next(mode, from, &at))
            .into_iter()
            .collect();
        self.screens.push(Screen {
            key,
            name: name.to_owned(),
            behaviours,
            placements: Vec::new(),
            opens: Vec::new(),
            content: false,
        });
        self.screens.len() - 1
    }

    /// A placement of a screen; `fields` come after its order, label and icon.
    fn placement(&self, place: &Place, fields: Vec<(String, Yaml)>) -> Yaml {
        let mut placement = vec![("order".to_owned(), place.order.into())];
        if let Some(label) = place.label {
            placement.push(("label".to_owned(), label.into()));
        }
        if let Some(icon) = &place.icon {
            placement.push(("icon".to_owned(), icon.clone()));
        }
        placement.extend(fields);
        Yaml::Map(placement)
    }

    fn at(&self, place: &Place) -> String {
        format!(
            "screens.{}.placements.{}",
            self.screens[place.screen].key, place.key
        )
    }

    /// A placement that the documents hold.
    fn place(&mut self, place: &Place, fields: Vec<(String, Yaml)>) {
        let placement = self.placement(place, fields);
        let screen = &mut self.screens[place.screen];
        screen.placements.push((place.key.clone(), placement));
        screen.content = true;
    }

    /// A placement of an item of Spotify: in the documents if they are asked to hold Spotify's items, and pending
    /// otherwise. `more` are the placement's fields after its item; `poc` is what the PoC does with the entry that
    /// the placement does not say.
    fn spotify(
        &mut self,
        place: &Place,
        uri: &str,
        limited: bool,
        more: Vec<(String, Yaml)>,
        poc: Option<Yaml>,
    ) {
        let reference = item("spotify", "uri", uri);
        let mut fields = vec![("item".to_owned(), reference.clone())];
        fields.extend(more);
        self.spotify += 1;
        if self.options.spotify == Spotify::Write {
            if limited {
                self.limited.push(reference);
            }
            self.place(place, fields);
            return;
        }
        if limited {
            self.limited_pending.push(reference);
        }
        let write = self.placement(place, fields);
        self.wait(
            "spotify-item",
            place.from,
            self.at(place),
            WHY_SPOTIFY_ITEM,
            Some(write),
            poc,
        );
    }

    /// The entries of a genre or a collection as the placements of its screen. `next` is the `continue` the
    /// entries have from above, which the screen already holds.
    fn entries(
        &mut self,
        screen: usize,
        entries: &[Entry],
        genre: GenreType,
        next: Option<Continue>,
        limited: bool,
        path: &str,
    ) {
        let mut keys = BTreeSet::new();
        for (index, entry) in entries.iter().enumerate() {
            let from = format!("{path}[{index}]");
            let kind = entry.kind(genre);
            let key = free(
                &mut keys,
                &slug(
                    entry
                        .name()
                        .or(entry.spotify_id.as_deref())
                        .unwrap_or("item"),
                ),
            );
            let at = format!("screens.{}.placements.{key}", self.screens[screen].key);
            // The PoC shows an entry's emoji in place of its picture.
            let emoji = entry
                .icon
                .as_deref()
                .filter(|emoji| !emoji.trim().is_empty());
            let image = if emoji.is_some() {
                None
            } else {
                entry.image.as_deref()
            };
            if let (Some(_), Some(unseen)) = (
                emoji,
                entry.image.as_deref().filter(|image| !image.is_empty()),
            ) {
                self.notes.push(format!(
                    "{from}: the entry has an `icon` and an `image` ({unseen}). The PoC shows the emoji and never \
                     the picture, so the picture is not carried over."
                ));
            }
            let place = Place {
                screen,
                order: (index as i64 + 1) * 10,
                key,
                from: &from,
                label: entry.name(),
                icon: self.icon(emoji, image, &from, &at),
            };
            let unread = entry.unread(kind);
            if !unread.is_empty() {
                self.notes.push(format!(
                    "{from}: the PoC does not read {} for an entry of this kind, and neither are they carried over",
                    unread.join(", ")
                ));
            }
            // An entry's own `continue`; a collection hands it to its screen instead.
            let own = (entry.continuation)
                .filter(|mode| *mode != Continue::None || next != Some(Continue::None));
            // After an episode or a file the PoC plays more only with `group`: `artist` and `album` are of tracks.
            let idle = matches!(kind, Kind::Episode(_) | Kind::File(_))
                && matches!(own, Some(Continue::Artist | Continue::Album));
            if let (true, Some(mode)) = (idle, own) {
                self.notes.push(format!(
                    "{from}: `continue: {}` does nothing in the PoC for an entry that is not a track of Spotify, \
                     and is not carried over.",
                    mode.word()
                ));
            }
            let own = own.filter(|_| !idle);
            let without_next = entry.continuation.or(next).is_none();
            let behaviours = |migrator: &mut Self| -> Vec<(String, Yaml)> {
                (own.and_then(|mode| migrator.next(mode, &from, &at)))
                    .map(|next| ("behaviours".to_owned(), Yaml::Map(vec![next])))
                    .into_iter()
                    .collect()
            };
            match kind {
                Kind::File(path) => {
                    let reference = item("files", "path", path);
                    if limited {
                        self.limited.push(reference.clone());
                    }
                    let mut fields = vec![("item".to_owned(), reference)];
                    fields.extend(behaviours(self));
                    self.files += 1;
                    self.place(&place, fields);
                }
                Kind::Stream(url) => {
                    let known = (self.stations.iter()).find(|(_, _, other)| other == url);
                    let station = match known {
                        Some((key, ..)) => key.clone(),
                        None => {
                            let mut taken = (self.stations.iter())
                                .map(|(key, ..)| key.clone())
                                .collect();
                            let name = entry.name().unwrap_or("station");
                            let key = free(&mut taken, &slug(name));
                            self.stations
                                .push((key.clone(), name.to_owned(), url.to_owned()));
                            key
                        }
                    };
                    let reference = item("radio", "path", &format!("station/{station}"));
                    if limited {
                        self.limited.push(reference.clone());
                    }
                    self.place(&place, vec![("item".to_owned(), reference)]);
                }
                Kind::Collection(items) => {
                    let handed = entry.continuation.or(next);
                    let base = format!("{}-{}", self.screens[screen].key, place.key);
                    let name = entry.name().unwrap_or(&place.key).to_owned();
                    let below = self.screen(&base, &name, handed, &from);
                    self.entries(
                        below,
                        items,
                        genre,
                        handed,
                        limited,
                        &format!("{from}.items"),
                    );
                    let opened = self.screens[below].key.clone();
                    let placement =
                        self.placement(&place, vec![("screen".to_owned(), opened.as_str().into())]);
                    let above = &mut self.screens[screen];
                    above.placements.push((place.key.clone(), placement));
                    above.opens.push(opened);
                }
                Kind::Track(id) | Kind::Episode(id) => {
                    let what = if matches!(kind, Kind::Track(_)) {
                        "track"
                    } else {
                        "episode"
                    };
                    let fields = behaviours(self);
                    if what == "track" && without_next {
                        self.wait(
                            "continue-default",
                            &from,
                            format!("{at}.behaviours"),
                            WHY_DEFAULT_NEXT,
                            None,
                            Some(map([(
                                "continue",
                                "album, or artist after a single".into(),
                            )])),
                        );
                    }
                    self.spotify(
                        &place,
                        &format!("spotify:{what}:{id}"),
                        limited,
                        fields,
                        None,
                    );
                }
                Kind::Artist(id) => {
                    let effective = (entry.artist.over(&self.settings).iter())
                        .map(|(key, value)| match *key {
                            "top_tracks_limit" => ((*key).to_owned(), Yaml::Number(*value)),
                            _ => ((*key).to_owned(), Yaml::Bool(*value != 0)),
                        })
                        .collect();
                    let said = map([("settings", Yaml::Map(effective))]);
                    self.artists_without_next += usize::from(without_next);
                    let fields = behaviours(self);
                    self.spotify(
                        &place,
                        &format!("spotify:artist:{id}"),
                        limited,
                        fields,
                        Some(said),
                    );
                }
                Kind::Show(id) => {
                    self.spotify(
                        &place,
                        &format!("spotify:show:{id}"),
                        limited,
                        Vec::new(),
                        None,
                    );
                }
                Kind::Nothing => {
                    self.notes.push(format!(
                        "{from}: the entry has neither an identifier nor a name to search for. The PoC shows no \
                         key for it, and neither do the documents."
                    ));
                    continue;
                }
                Kind::Search { show } => {
                    let what = if show { "show" } else { "artist" };
                    if limited {
                        self.limited_unnamed.push(from.clone());
                    }
                    self.artists_without_next += usize::from(!show && without_next);
                    let fields = if show { Vec::new() } else { behaviours(self) };
                    self.spotify += 1;
                    let write = self.placement(&place, fields);
                    let reason = format!(
                        "the entry has no identifier: the PoC searches Spotify for the {what} by the name each \
                         time it builds the screen. A placement names its item, so the {what} is to be found \
                         once and written as `item`"
                    );
                    let said = map([("search", what.into())]);
                    self.wait(
                        "spotify-search",
                        &from,
                        at.clone(),
                        (&reason, SEARCHED),
                        Some(write),
                        Some(said),
                    );
                }
            }
            // What an entry says of an artist, of an artist's tracks and of a show's episodes.
            let artist = matches!(kind, Kind::Artist(_) | Kind::Search { show: false });
            let show = matches!(kind, Kind::Show(_) | Kind::Search { show: true });
            if artist && entry.artist.any() {
                self.wait(
                    "artist-settings",
                    &from,
                    at.clone(),
                    WHY_ARTIST_SETTINGS,
                    None,
                    Some(Yaml::Map(artist_settings(&entry.artist))),
                );
            }
            let mut overrides = Vec::new();
            for (track, emoji) in entry.track_icons.iter().flatten().filter(|_| artist) {
                overrides.push(map([
                    (
                        "item",
                        item("spotify", "uri", &format!("spotify:track:{track}")),
                    ),
                    ("core.icon", map([("emoji", emoji.into())])),
                ]));
            }
            for (episode, said) in entry.episodes.iter().flatten().filter(|_| show) {
                let Some(said) = said else { continue };
                let uri = format!("spotify:episode:{episode}");
                let mut values = vec![("item".to_owned(), item("spotify", "uri", &uri))];
                if let Some(label) = &said.label {
                    values.push(("core.label".to_owned(), label.into()));
                }
                let emoji = said
                    .icon
                    .as_deref()
                    .filter(|emoji| !emoji.trim().is_empty());
                let image = if emoji.is_some() {
                    None
                } else {
                    said.image.as_deref()
                };
                if let (Some(_), Some(unseen)) = (
                    emoji,
                    said.image.as_deref().filter(|image| !image.is_empty()),
                ) {
                    self.notes.push(format!(
                        "{from}: the episode {episode} has an `icon` and an `image` ({unseen}). The PoC shows the \
                         emoji and never the picture, so the picture is not carried over."
                    ));
                }
                if let Some(icon) = self.icon(
                    emoji,
                    image,
                    &from,
                    &format!("items (the episode {episode})"),
                ) {
                    values.push(("core.icon".to_owned(), icon));
                }
                if said.hide == Some(true) {
                    values.push(("core.hidden".to_owned(), true.into()));
                }
                if values.len() > 1 {
                    overrides.push(Yaml::Map(values));
                }
            }
            if !overrides.is_empty() {
                self.wait(
                    "item-overrides",
                    &from,
                    "items".to_owned(),
                    WHY_ITEM_OVERRIDES,
                    Some(Yaml::List(overrides)),
                    None,
                );
            }
        }
    }
}

/// The artist settings an entry writes itself.
fn artist_settings(settings: &poc::ArtistSettings) -> Vec<(String, Yaml)> {
    let flags = [
        ("autoplay", settings.autoplay),
        ("allow_navigation", settings.allow_navigation),
        ("show_albums", settings.show_albums),
        ("show_top_tracks", settings.show_top_tracks),
    ];
    let mut said: Vec<(String, Yaml)> = (flags.iter())
        .filter_map(|(key, value)| Some(((*key).to_owned(), Yaml::Bool((*value)?))))
        .collect();
    if let Some(limit) = settings.top_tracks_limit {
        said.push(("top_tracks_limit".to_owned(), limit.into()));
    }
    said
}

/// Makes the documents, the pending elements and the report from the text of a PoC's `config.yaml`.
pub fn migrate(text: &str, options: &Options) -> Result<Migration, String> {
    options.check()?;
    let config = poc::read(text)?;
    let settings = config.settings.unwrap_or_default();
    let mut migrator = Migrator {
        options,
        settings: settings.artist.clone().unwrap_or_default(),
        screens: Vec::new(),
        screen_keys: BTreeSet::new(),
        stations: Vec::new(),
        limited: Vec::new(),
        limited_pending: Vec::new(),
        limited_unnamed: Vec::new(),
        artists_without_next: 0,
        artist_next: false,
        files: 0,
        spotify: 0,
        pending: Vec::new(),
        notes: Vec::new(),
    };

    // The main screen: the PoC's fixed keys in its first row, then a key for each genre.
    let title = if config.main.title.trim().is_empty() {
        "Music Jukebox"
    } else {
        &config.main.title
    };
    let home = migrator.screen("home", title, None, "main");
    let step = options.volume_step;
    let fixed = [
        ("previous", map([("action", "playback.previous".into())])),
        (
            "play-pause",
            map([("action", "playback.play-pause".into())]),
        ),
        ("next", map([("action", "playback.next".into())])),
        (
            "volume-down",
            map([
                ("action", "volume.step".into()),
                ("with", map([("by", (-step).into())])),
            ]),
        ),
        (
            "volume-up",
            map([
                ("action", "volume.step".into()),
                ("with", map([("by", step.into())])),
            ]),
        ),
        ("favourite", map([("action", "favourite.toggle".into())])),
        ("favourites", map([("collection", "favourites".into())])),
    ];
    for (index, (key, fields)) in fixed.into_iter().enumerate() {
        let Yaml::Map(fields) = fields else { continue };
        let place = Place {
            screen: home,
            order: (index as i64 + 1) * 10,
            key: key.to_owned(),
            from: "main",
            label: None,
            icon: None,
        };
        migrator.place(&place, fields);
    }
    let mut home_keys: BTreeSet<String> = (migrator.screens[home].placements.iter())
        .map(|(key, _)| key.clone())
        .collect();
    let mut limit_asked = false;
    for (index, (name, genre)) in config.genres.0.iter().enumerate() {
        let from = format!("genres.{name}");
        let label = genre
            .label
            .as_deref()
            .filter(|label| !label.is_empty())
            .unwrap_or(name);
        let limited = genre.daily_limit == Some(true);
        limit_asked |= limited;
        let screen = migrator.screen(&slug(name), label, genre.continuation, &from);
        migrator.entries(
            screen,
            &genre.artists,
            genre.kind.unwrap_or(GenreType::Music),
            genre.continuation,
            limited,
            &format!("{from}.artists"),
        );
        let key = free(&mut home_keys, &migrator.screens[screen].key.clone());
        let at = format!("screens.home.placements.{key}");
        let place = Place {
            screen: home,
            order: 100 + (index as i64 + 1) * 10,
            key,
            from: &from,
            label: Some(label),
            icon: migrator.icon(genre.icon.as_deref(), genre.image.as_deref(), &from, &at),
        };
        let opened = migrator.screens[screen].key.clone();
        let placement =
            migrator.placement(&place, vec![("screen".to_owned(), opened.as_str().into())]);
        migrator.screens[home]
            .placements
            .push((place.key.clone(), placement));
        migrator.screens[home].opens.push(opened);
    }

    // The keys of the PoC's main screen that are Spotify's own lists.
    for (key, name, what) in [
        (
            "followed-artists",
            "Ulubieni artyści",
            "the artists the account follows",
        ),
        ("playlists", "Moje playlisty", "the account's playlists"),
    ] {
        let reason = format!(
            "the key '{name}' opens {what}, which the Spotify source's tree offers as a shelf to `explore`"
        );
        migrator.wait(
            "spotify-library",
            "the main screen (a fixed key of the PoC's program)",
            format!("screens.home.placements.{key}"),
            (&reason, SPOTIFY_LIBRARY),
            None,
            None,
        );
    }
    migrator.wait(
        "spotify-library",
        "the main screen (fixed keys of the PoC's program)",
        "collections.favourites".to_owned(),
        WHY_FAVOURITES,
        None,
        None,
    );
    if settings
        .artist
        .as_ref()
        .is_some_and(poc::ArtistSettings::any)
    {
        migrator.wait(
            "artist-settings",
            "settings.artist",
            "behaviours".to_owned(),
            WHY_EVERY_ARTIST,
            None,
            settings
                .artist
                .as_ref()
                .map(|artist| Yaml::Map(artist_settings(artist))),
        );
    }

    // The daily limit: one count for every genre that has it, as in the PoC.
    let mut rules = Vec::new();
    let mut recorded = None;
    if let (Some(_), false) = (options.story_limit, limit_asked) {
        return Err(
            "--story-limit was given, and no genre of the configuration has `daily_limit: true`: the PoC would \
             limit nothing, and no rule can be written"
                .to_owned(),
        );
    }
    if limit_asked {
        let language = options.language.as_deref().unwrap_or_default();
        let recording = (options.story_say.as_ref())
            .zip(options.story_recording.as_ref())
            .map(|(words, file)| {
                map([
                    ("language", language.into()),
                    ("text", words.trim().into()),
                    ("file", file.into()),
                ])
            });
        let written = options.story_limit.is_some() && !migrator.limited.is_empty();
        // The rule as the documents hold it, or as they will once its items are written.
        let mut items = migrator.limited.clone();
        if !written {
            items.extend(migrator.limited_pending.iter().cloned());
        }
        let mut with = vec![(
            "limit".to_owned(),
            Yaml::Number(options.story_limit.unwrap_or(0)),
        )];
        if let Some(grace) = options.story_grace.filter(|grace| *grace != 60) {
            with.push(("grace".to_owned(), format!("{grace}s").into()));
        }
        with.push(("items".to_owned(), Yaml::List(items)));
        if let Some(words) = &options.story_say {
            with.push(("say".to_owned(), map([(language, words.trim().into())])));
        }
        let rule = map([
            ("scope", "household".into()),
            ("template", "daily-count-limit".into()),
            ("with", Yaml::Map(with)),
        ]);
        // What is not known of the items that wait.
        let uri = |item: &Yaml, kind: &str| {
            match item {
            Yaml::Map(fields) => fields.iter().any(|(_, value)| {
                matches!(value, Yaml::Text(uri) if uri.starts_with(&format!("spotify:{kind}:")))
            }),
            _ => false,
        }
        };
        let covering = |items: &[Yaml]| {
            items
                .iter()
                .any(|item| uri(item, "artist") || uri(item, "show"))
        };
        let mut unknown = String::new();
        if !migrator.limited_unnamed.is_empty() {
            unknown = format!(
                " The entries written by name only belong among them once their items are found: {}.",
                migrator.limited_unnamed.join(", ")
            );
        }
        if covering(&migrator.limited_pending) || !migrator.limited_unnamed.is_empty() {
            unknown.push_str(COVERS);
        }
        if written && covering(&migrator.limited) {
            migrator.notes.push(format!(
                "The rule of the daily limit names artists and shows.{COVERS}"
            ));
        }
        let waiting = Yaml::List(migrator.limited_pending.clone());
        match options.story_limit {
            None => migrator.wait(
                "limit",
                "daily_limit",
                "rules.daily-limit".to_owned(),
                WHY_LIMIT_NOT_SET,
                None,
                None,
            ),
            Some(_) if !written => {
                migrator.wait(
                    "limit",
                    "daily_limit",
                    "rules.daily-limit".to_owned(),
                    (
                        &format!("{}.{unknown}", WHY_LIMIT_OF_NOTHING.0),
                        WHY_LIMIT_OF_NOTHING.1,
                    ),
                    Some(rule),
                    None,
                );
                if let Some(recording) = recording {
                    migrator.wait(
                        "limit-recording",
                        "the PoC's environment (STREAMBOX_STORY_LIMIT_MESSAGE)",
                        "speech.recorded".to_owned(),
                        WHY_LIMIT_RECORDING,
                        Some(Yaml::List(vec![recording])),
                        None,
                    );
                }
            }
            Some(_) => {
                rules.push(("daily-limit".to_owned(), rule));
                if !migrator.limited_pending.is_empty() || !migrator.limited_unnamed.is_empty() {
                    migrator.wait(
                        "limit-items",
                        "daily_limit",
                        "rules.daily-limit.with.items".to_owned(),
                        (
                            &format!("{}.{unknown}", WHY_LIMIT_ITEMS.0),
                            WHY_LIMIT_ITEMS.1,
                        ),
                        (!migrator.limited_pending.is_empty()).then_some(waiting),
                        None,
                    );
                }
                if let (Some(_), Some(file)) = (&recording, &options.story_recording) {
                    migrator.notes.push(format!(
                        "The recording of the limit's words is named as {file}: copy it from the PoC's media \
                         folder into the folder of these documents, under that path."
                    ));
                } else if options.story_say.is_some() {
                    migrator.notes.push(
                        "The words of the limit are said by the profile's voice (`speech.voices`), which these \
                         documents do not set up; a profile without a voice hears nothing. The PoC plays a \
                         recording: --story-recording writes it."
                            .to_owned(),
                    );
                }
                recorded = recording;
            }
        }
        if options.story_say.is_none() {
            migrator.wait(
                "limit-message",
                "the PoC's environment (STREAMBOX_STORY_LIMIT_MESSAGE)",
                "rules.daily-limit.with.say".to_owned(),
                WHY_LIMIT_MESSAGE,
                None,
                None,
            );
        }
        migrator.notes.push(
            "The daily limit counts every listening, a repeat too (D106 of docs/plan-0.3.md); the PoC counts \
             each different story once a day."
                .to_owned(),
        );
        migrator.notes.push(
            "The daily limit closes the items it names; the PoC also closes the artists, shows and collections \
             of a genre with the limit. Jukelet shows 🌙 on a screen or a collection once everything in it is \
             closed."
                .to_owned(),
        );
    }
    if migrator.artists_without_next > 0 {
        migrator.notes.push(format!(
            "{} artists have no `continue`, their own or handed down. In the PoC a track pressed on such an \
             artist's screen is followed by the rest of its album, or by the artist's tracks when its album has \
             that one track; what follows it in Jukelet is settled with the artist's screen (rows C1 and C2 of \
             docs/plan-0.4.md, and D94).",
            migrator.artists_without_next
        ));
    }
    if migrator.artist_next {
        migrator.notes.push(
            "`continue: artist` is written as `core.next: artist`, which follows a track with the tracks of the \
             first 10 albums of its artist; the PoC follows it with the artist's top tracks, which a new app of \
             Spotify does not get (D171 and D205 of docs/plan-0.4.md)."
                .to_owned(),
        );
    }
    migrator.notes.push(
        "An episode, a local file and a radio station play alone in the PoC unless `continue: group` is over \
         them, as they do in Jukelet, where `continue: group` is written as `core.next: group`: nothing changes \
         for them."
            .to_owned(),
    );

    let Migrator {
        screens,
        stations,
        files,
        spotify,
        mut pending,
        mut notes,
        ..
    } = migrator;

    if files > 0 && options.media.is_none() {
        return Err(
            "the configuration has local files: name their folder with --media (the PoC's SONOS_MEDIA_DIR)"
                .to_owned(),
        );
    }

    // A screen with nothing to press yet, and every screen that only leads to such screens, is kept from the
    // profile, as the PoC hides a genre of which nothing plays.
    let by_key: BTreeMap<&str, &Screen> = screens
        .iter()
        .map(|screen| (screen.key.as_str(), screen))
        .collect();
    fn alive(screen: &Screen, by_key: &BTreeMap<&str, &Screen>) -> bool {
        screen.content || (screen.opens.iter()).any(|key| alive(by_key[key.as_str()], by_key))
    }
    let empty: Vec<&str> = (screens.iter())
        .filter(|screen| !alive(screen, &by_key))
        .map(|screen| screen.key.as_str())
        .collect();
    if !empty.is_empty() {
        notes.push(format!(
            "{} of the {} screens have nothing to press until what waits is written, and are not attached to the \
             profile, which hides them and the keys that open them: {}. Add each to `profiles.{}.screens` when \
             it has a placement, or remove that list once all have.",
            empty.len(),
            screens.len(),
            empty.join(", "),
            options.profile
        ));
    }

    // The document of the household.
    let mut household = vec![("layout-template".to_owned(), Yaml::from("main"))];
    if let Some(language) = &options.language {
        household.push(("language".to_owned(), language.into()));
    }
    if let Some(timezone) = &options.timezone {
        household.push(("timezone".to_owned(), timezone.into()));
    }
    let mut sources = Vec::new();
    if let Some(media) = options.media.as_ref().filter(|_| files > 0) {
        let settings = map([("roots", texts([media]))]);
        sources.push((
            "files".to_owned(),
            map([("plugin", "local-files".into()), ("settings", settings)]),
        ));
    }
    if !stations.is_empty() {
        let list = (stations.iter())
            .map(|(key, name, url)| {
                map([
                    ("key", key.into()),
                    ("name", name.into()),
                    ("url", url.into()),
                ])
            })
            .collect();
        // The PoC has no directory of stations.
        let settings = map([("directory", false.into()), ("stations", Yaml::List(list))]);
        sources.push((
            "radio".to_owned(),
            map([("plugin", "radio".into()), ("settings", settings)]),
        ));
    }
    if options.spotify == Spotify::Write && spotify > 0 {
        sources.push(("spotify".to_owned(), map([("plugin", "spotify".into())])));
        notes.push(
            "The documents name the source `spotify` with its plugin only. `jukelet config check` accepts them, and \
             a node does not start with them until the source names the household's app and its accounts, which \
             `jukelet accounts spotify-app` walks through, as:\n\
             \n        sources:\n          spotify:\n            plugin: spotify\n            settings: \
             { client-id: <the app's client ID> }\n            accounts: { family: {} }\n            \
             default-account: family\n\n    \
             An account is then signed in with `jukelet accounts sign-in spotify family`."
                .to_owned(),
        );
    }
    let mut sonos = vec![("plugin".to_owned(), Yaml::from("sonos"))];
    if !options.sonos_hosts.is_empty() {
        sonos.push((
            "settings".to_owned(),
            map([("hosts", texts(&options.sonos_hosts))]),
        ));
    }
    let mut profile = vec![
        ("name".to_owned(), Yaml::from(&options.profile_name)),
        ("home".to_owned(), "home".into()),
        (
            "volume".to_owned(),
            map([("max", options.max_volume.into())]),
        ),
    ];
    if !empty.is_empty() {
        let attached = (screens.iter())
            .filter(|screen| !empty.contains(&screen.key.as_str()))
            .map(|screen| Yaml::from(&screen.key))
            .collect();
        profile.push(("screens".to_owned(), Yaml::List(attached)));
    }
    let station = map([
        (
            "surfaces",
            Yaml::List(vec![map([("plugin", "streamdeck".into())])]),
        ),
        ("output", format!("sonos/{}", options.sonos).into()),
        ("default-profile", Yaml::from(&options.profile)),
    ]);
    let back = map([("anchor", "top-left".into()), ("action", "nav.back".into())]);
    let mut sections = vec![
        ("schema".to_owned(), Yaml::Number(1)),
        ("household".to_owned(), Yaml::Map(household)),
        ("sources".to_owned(), Yaml::Map(sources)),
        ("outputs".to_owned(), map([("sonos", Yaml::Map(sonos))])),
        ("stations".to_owned(), map([("jukebox", station)])),
        (
            "profiles".to_owned(),
            Yaml::Map(vec![(options.profile.clone(), Yaml::Map(profile))]),
        ),
        // The PoC's "back" is the first key of every screen but the main one, where that key is dark.
        (
            "templates".to_owned(),
            map([("main", map([("slots", map([("back", back)]))]))]),
        ),
    ];
    if settings
        .playlist
        .as_ref()
        .and_then(|playlist| playlist.autoplay)
        == Some(true)
    {
        sections.push((
            "behaviours".to_owned(),
            map([("playlist", map([("core.on-enter", "play".into())]))]),
        ));
        notes.push(
            "settings.playlist.autoplay is `behaviours.playlist.core.on-enter: play`, which acts on the playlists \
             of the Spotify source's accounts."
                .to_owned(),
        );
    }
    let favourites = map([
        ("name", "Ulubione utwory".into()),
        ("smart", map([("favourites-of", "profile".into())])),
    ]);
    sections.push(("collections".to_owned(), map([("favourites", favourites)])));
    notes.push(
        "The name of the collection of favourites, 'Ulubione utwory', is the Polish one the PoC's program has for \
         its key, whatever --language says; the names of genres and entries are the configuration's own."
            .to_owned(),
    );
    if let Some(recording) = recorded {
        sections.push((
            "speech".to_owned(),
            map([("recorded", Yaml::List(vec![recording]))]),
        ));
    }
    if !rules.is_empty() {
        sections.push(("rules".to_owned(), Yaml::Map(rules)));
    }
    let household = crate::yaml::document(
        "Written by jukelet-poc-migration from the configuration of the proof of concept (C-16).\n\
         The household, its devices and its rules. It is a hand-written document of the layer `files` from now \
         on:\nthe program never rewrites it (ADR 0005), and a later run of the migration refuses to replace it \
         unless told to.",
        &sections,
    );
    let household = with_connect_device(
        household,
        options,
        options.spotify == Spotify::Write && spotify > 0,
        &mut notes,
    );

    // The document of the screens.
    let written: Vec<(String, Yaml)> = (screens.iter())
        .map(|screen| {
            let mut fields = vec![("name".to_owned(), Yaml::from(&screen.name))];
            if !screen.behaviours.is_empty() {
                fields.push((
                    "behaviours".to_owned(),
                    Yaml::Map(screen.behaviours.clone()),
                ));
            }
            if !screen.placements.is_empty() {
                fields.push((
                    "placements".to_owned(),
                    Yaml::Map(screen.placements.clone()),
                ));
            }
            (screen.key.clone(), Yaml::Map(fields))
        })
        .collect();
    let screens_text = crate::yaml::document(
        "Written by jukelet-poc-migration from the configuration of the proof of concept (C-16).\n\
         The main screen, a screen for each genre and one for each collection inside a genre.",
        &[
            ("schema".to_owned(), Yaml::Number(1)),
            ("screens".to_owned(), Yaml::Map(written)),
        ],
    );

    // What is said of the rest of the PoC's file.
    notes.push(format!(
        "main.layout ({} rows of {} keys) is not carried over: a surface's grid is its device's, and the screens \
         are laid out for it.",
        config.main.layout.rows, config.main.layout.cols
    ));
    if let Some(buttons) = config
        .main
        .buttons
        .as_ref()
        .filter(|buttons| !buttons.is_empty())
    {
        notes.push(format!(
            "main.buttons ({} of them) is checked by the PoC's loader and used by nothing in its program; it is \
             not carried over.",
            buttons.len()
        ));
    }
    // The pictures the documents name, and those that only what waits names.
    let mut pictures = Vec::new();
    for (_, placement) in screens.iter().flat_map(|screen| &screen.placements) {
        picture_files(placement, &mut pictures);
    }
    let pictures: BTreeSet<String> = pictures.into_iter().collect();
    let mut pictures_pending = Vec::new();
    for write in pending.iter().filter_map(|element| element.write.as_ref()) {
        picture_files(write, &mut pictures_pending);
    }
    let pictures_pending: BTreeSet<String> = (pictures_pending.into_iter())
        .filter(|picture| !pictures.contains(picture))
        .collect();
    if !pictures.is_empty() {
        notes.push(format!(
            "{} pictures are named in the documents by the paths the PoC has them at, below its folder. \
             --pictures-from copies them into the folder of these documents, under the same paths; `jukelet \
             config check` names each that is missing.",
            pictures.len()
        ));
    }
    if !pictures_pending.is_empty() {
        notes.push(format!(
            "{} more pictures are named only by elements that wait. --pictures-from copies them too, so that \
             they are there when those elements are written; until then no document names them, and `jukelet \
             config check` says nothing of one that is missing.",
            pictures_pending.len()
        ));
    }
    notes.push(
        "The now-playing picture that the PoC draws on its play and pause key is not carried over: the key \
         shows ⏸ and ▶️. A placement or a slot with `widget: now-playing` shows what plays."
            .to_owned(),
    );
    pending.sort_by(|a, b| a.kind.cmp(b.kind));

    let placements = |keep: &dyn Fn(&Yaml) -> bool| -> usize {
        (screens.iter())
            .flat_map(|screen| &screen.placements)
            .filter(|(_, placement)| keep(placement))
            .count()
    };
    let has = |placement: &Yaml, key: &str| match placement {
        Yaml::Map(fields) => fields.iter().any(|(field, _)| field == key),
        _ => false,
    };
    let carried = vec![
        ("screens", screens.len()),
        (
            "keys that open a screen",
            placements(&|placement| has(placement, "screen")),
        ),
        (
            "keys of the PoC's main screen (playback, volume, favourites)",
            7,
        ),
        ("local files", files),
        ("radio stations", stations.len()),
        (
            "items of Spotify (written, though no node applies them yet)",
            if options.spotify == Spotify::Write {
                placements(&|placement| {
                    matches!(placement, Yaml::Map(fields) if fields.iter().any(|(field, value)| {
                        field == "item" && has(value, "uri")
                    }))
                })
            } else {
                0
            },
        ),
        ("pictures the documents name", pictures.len()),
        (
            "rules",
            usize::from(sections.iter().any(|(key, _)| key == "rules")),
        ),
    ];

    let pending_text = pending_document(&pending);
    let mut migration = Migration {
        files: vec![
            (HOUSEHOLD, household),
            (SCREENS, screens_text),
            (PENDING, pending_text),
        ],
        carried,
        pending,
        notes,
        pictures: pictures.into_iter().collect(),
        pictures_pending: pictures_pending.into_iter().collect(),
    };
    let report = crate::report::text(&migration);
    migration.files.push((REPORT, report));
    Ok(migration)
}

/// The household's document with the PoC's Spotify Connect device as a commented output beside the Sonos output,
/// and a note of it. The output is left commented: the name is the PoC's, which the household's accounts may list
/// otherwise, and the output plays only over a source `spotify` with the household's app and accounts.
fn with_connect_device(
    mut household: String,
    options: &Options,
    source_written: bool,
    notes: &mut Vec<String>,
) -> String {
    let (name, word) = match &options.spotify_device {
        Some(name) => (format!("'{name}'"), device_word(name)),
        None => (
            "its SPOTIFY_PREFERRED_DEVICE, or the name of the machine it ran on without it, which --spotify-device \
             names here"
                .to_owned(),
            "<the device's name as a word>".to_owned(),
        ),
    };
    let source = if source_written {
        "which these documents name and which needs the household's app and accounts, as the report says"
    } else {
        "which these documents do not have yet, with the household's app and accounts"
    };
    let explanation = format!(
        "The PoC's Spotify Connect device, which it played on when no speaker was set, as an output that is not \
         used yet. The device's name as the PoC's configuration has it: {name}. The household confirms that its \
         accounts see the device by that name and gives `source` the key of its source `spotify`, {source}. It then \
         takes the `# ` away from the three lines below and, to play there, sets the station's `output` to \
         `spotify-connect/{word}`."
    );
    let mut block = String::new();
    for line in wrapped(&explanation, 120 - "  # ".len()) {
        block.push_str(&format!("  # {line}\n"));
    }
    for line in [
        "spotify-connect:",
        "  plugin: spotify-connect",
        "  settings: { source: spotify }",
    ] {
        block.push_str(&format!("  # {line}\n"));
    }
    // The outputs are followed by the stations, which every document of the household has.
    if let Some(at) = household.find("\n\nstations:") {
        household.insert_str(at + 1, &block);
    }
    notes.push(format!(
        "{HOUSEHOLD} holds the PoC's Spotify Connect device as a commented output `spotify-connect` beside the \
         Sonos output. A node does not use it until the household confirms the device's name ({name}), gives \
         `source` the key of a source `spotify` with its app and accounts{}, and takes the `# ` away; a station \
         then plays there with `output: spotify-connect/{word}`.",
        if source_written {
            ""
        } else {
            ", which these documents do not have yet"
        }
    ));
    household
}

/// A text in lines of at most `width` characters, broken between words.
fn wrapped(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}

/// The file of pending elements: YAML, and no document of the layer.
fn pending_document(pending: &[Pending]) -> String {
    let list = (pending.iter())
        .map(|element| {
            let mut fields = vec![
                ("kind".to_owned(), Yaml::from(element.kind)),
                ("from".to_owned(), Yaml::from(&element.from)),
                ("at".to_owned(), Yaml::from(&element.at)),
                ("reason".to_owned(), Yaml::from(&element.reason)),
                ("waits-for".to_owned(), Yaml::from(element.waits_for)),
            ];
            if let Some(write) = &element.write {
                fields.push(("write".to_owned(), write.clone()));
            }
            if let Some(poc) = &element.poc {
                fields.push(("poc".to_owned(), poc.clone()));
            }
            Yaml::Map(fields)
        })
        .collect();
    crate::yaml::document(
        "Written by jukelet-poc-migration: what the configuration of the proof of concept holds and the\n\
         documents beside this file do not hold yet. It is not a document of the configuration: the layer\n\
         `files` reads files that end in `.yaml` or `.yml`, and this one does not.\n\
         \n\
         Each element says where it is in the PoC's configuration (`from`), where it belongs in Jukelet's\n\
         (`at`), why it is not there (`reason`) and what it waits for (`waits-for`). `write` is what is to be\n\
         written at that place, in the schema's form where the schema's draft fixes one: an item of Spotify as\n\
         `{ source: spotify, uri: … }`, an override of an item as its values with the item they are for, since\n\
         the key of `items` is an identifier that only the source's plugin can say. `poc` is what the PoC's\n\
         configuration says where Jukelet has no form for it yet.\n\
         \n\
         The PoC's config.yaml stays the source: a later run of the migration, by a version that knows the\n\
         Spotify source, writes these elements into the documents.",
        &[("pending".to_owned(), Yaml::List(list))],
    )
}
