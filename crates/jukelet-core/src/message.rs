//! What the node says, as the core names it (ADR 0024, ADR 0034, D36): a message of the core's own catalogues by its
//! key, and the values it is said with. The core formats nothing: a host formats a message in a language with the
//! catalogue of that language, which is Fluent text kept with the core ([`catalogue`]).
//!
//! The languages are those the core's messages are written in ([`Language`]). A profile is spoken to in the one of its
//! language tag, its own or the household's (D119), and in English where that is another language.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

/// A language of the core's messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Language {
    /// English, the language of a household that names none.
    #[default]
    En,
    /// Polish.
    Pl,
}

impl Language {
    /// Every language of the core's messages, in the order the documents name them.
    pub const ALL: [Language; 2] = [Language::En, Language::Pl];

    /// The language's tag, as a configuration writes it: `en`, `pl`.
    pub fn tag(self) -> &'static str {
        match self {
            Language::En => "en",
            Language::Pl => "pl",
        }
    }
}

impl fmt::Display for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.tag())
    }
}

impl Language {
    /// The language of the core's messages a profile is spoken to in, from its language tag (D119): the one of the
    /// tag's primary subtag, in any case (`pl`, `pl-PL`, `PL`), and English for a tag of any other language or for
    /// none.
    pub fn of(tag: Option<&str>) -> Language {
        let primary = tag
            .and_then(|tag| tag.split('-').next())
            .unwrap_or_default();
        (Language::ALL.into_iter())
            .find(|language| language.tag().eq_ignore_ascii_case(primary))
            .unwrap_or_default()
    }
}

/// The catalogue of the core's messages in a language, as Fluent text.
pub fn catalogue(language: Language) -> &'static str {
    match language {
        Language::En => include_str!("../messages/en.ftl"),
        Language::Pl => include_str!("../messages/pl.ftl"),
    }
}

/// The message that says the household's own words as they are written, as the feedback of a rule gives them (D110):
/// its value `words` is the text.
pub const HOUSEHOLD_WORDS: &str = "household-words";

/// What plays now, by its title alone (F-ACT-8): its value `title` is the title.
pub const NOW_PLAYING: &str = "now-playing";

/// What plays now, by its title and its artist (F-ACT-8): its values `title` and `artist`.
pub const NOW_PLAYING_BY: &str = "now-playing-by";

/// What plays now, by its artist alone, as a station that names the artist and not the song (F-ACT-8): its value
/// `artist`.
pub const NOW_PLAYING_ARTIST: &str = "now-playing-artist";

/// That a station does not say what it plays (F-ACT-8).
pub const STATION_DOES_NOT_SAY: &str = "station-does-not-say";

/// The household's time, from a clock it trusts (F-ACT-10): its values `hour` (a number, 0 to 23) and `minute` (text,
/// two digits).
pub const TIME_NOW: &str = "time-now";

/// The household's time, from a clock not synchronised or the last time known moved on by running time (F-ACT-10): its
/// values as [`TIME_NOW`]'s.
pub const TIME_ABOUT: &str = "time-about";

/// That the node does not know the time: it has not read a clock since it started (F-ACT-10).
pub const TIME_UNKNOWN: &str = "time-unknown";

/// Who is listening: the station's active profile (F-ACT-10): its value `name`, the profile's name.
pub const LISTENING: &str = "listening";

/// That a private profile is listening, which the station does not name (F-ACT-10, C-04).
pub const LISTENING_PRIVATE: &str = "listening-private";

/// The name of a key, as it is drawn (F-ACT-9): its value `name`.
pub const TILE_NAME: &str = "tile-name";

/// That an item was pinned to a screen of the library (F-EXP-6): its value `screen`, the screen's name.
pub const PINNED: &str = "pinned";

/// The plural category of a whole number in a language of the node's messages, as CLDR gives it for integers: in
/// English `one` for 1 and `other` else; in Polish `one` for 1, `few` for 2 to 4 but 12 to 14 after the tens, and
/// `many` else. What the household's words for a number say is chosen by it (D111).
pub fn plural(language: Language, n: u32) -> Plural {
    match language {
        Language::En if n == 1 => Plural::One,
        Language::En => Plural::Other,
        Language::Pl if n == 1 => Plural::One,
        Language::Pl if (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100)) => {
            Plural::Few
        }
        Language::Pl => Plural::Many,
    }
}

/// A plural category (CLDR).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plural {
    One,
    Few,
    Many,
    Other,
}

impl Plural {
    /// The categories a whole number takes in `language`: the forms the household's words for a number must give,
    /// or else give `other` (D111).
    pub fn of(language: Language) -> &'static [Plural] {
        match language {
            Language::En => &[Plural::One, Plural::Other],
            Language::Pl => &[Plural::One, Plural::Few, Plural::Many],
        }
    }

    /// The category's name, as the household writes it.
    pub fn name(self) -> &'static str {
        match self {
            Plural::One => "one",
            Plural::Few => "few",
            Plural::Many => "many",
            Plural::Other => "other",
        }
    }
}

/// A message of the core's catalogues and the values it is said with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// The message's key in every catalogue, as `now-playing`.
    pub key: String,
    /// The values its placeables and its plural and select expressions take, by name.
    pub values: Vec<(String, Value)>,
}

impl Message {
    /// The message of this key, with no values.
    pub fn new(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            values: Vec::new(),
        }
    }

    /// The message with one value more.
    pub fn with(mut self, name: impl Into<String>, value: Value) -> Self {
        self.values.push((name.into(), value));
        self
    }
}

/// A value of a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// A whole number, which a plural expression chooses by.
    Number(i64),
    /// A text said as it is, as a title.
    Text(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_is_spoken_to_in_the_language_of_its_primary_subtag_or_in_english() {
        assert_eq!(Language::of(Some("pl")), Language::Pl);
        assert_eq!(Language::of(Some("pl-PL")), Language::Pl);
        assert_eq!(Language::of(Some("PL")), Language::Pl);
        assert_eq!(Language::of(Some("en-GB")), Language::En);
        assert_eq!(Language::of(Some("de")), Language::En);
        assert_eq!(Language::of(Some("plx")), Language::En);
        assert_eq!(Language::of(None), Language::En);
    }
}
