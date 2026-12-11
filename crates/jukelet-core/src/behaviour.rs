//! Behaviours: named settings whose value is found through a cascade of places (ADR 0010, F-BEH-1).
//!
//! A behaviour ("what happens when entering an album", "what plays next") has a [`Definition`]: a namespaced key,
//! the kind of its value, a built-in default, the item types it applies to and the places where a value may be
//! set. A configuration sets values at those places; [`Behaviours`] holds them and finds the value that applies
//! in a [`Context`], together with the [`Place`] it comes from, by walking the ladder of ADR 0010 from its highest
//! rung down:
//!
//! | Rung | Content | Audience | Written at |
//! |---|---|---|---|
//! | 1 | Built-in default | everyone | the definition |
//! | 2 | Household | everyone | `behaviours` |
//! | 3 | Item type | everyone | `behaviours.<type>` |
//! | 4 | Household | profile | `profiles.<p>.behaviours` |
//! | 5 | Item type | profile | `profiles.<p>.behaviours.<type>` |
//! | 6 | Screen | everyone | `screens.<s>.behaviours` |
//! | 7 | Screen | profile | `screens.<s>.behaviours.profiles.<p>` |
//! | 8 | Placement, item | everyone | `screens.<s>.placements.<k>.behaviours`, `items.<id>` |
//! | 9 | Placement, item | profile | the same, `.profiles.<p>` |
//!
//! On rungs 8 and 9 a placement wins over its item. Rung 10, a mode, comes with modes (milestone 0.3), and
//! collections, which share rungs 6 and 7 with screens, come with collections.
//!
//! The behaviours of the core and of plugins are registered with their features; [`Definitions::built_in`] has
//! those this program knows: the overrides of an item's name, icon and visibility ([`LABEL`], [`ICON`], [`HIDDEN`];
//! F-SRC-6), what entering a container does and how its entries are sorted ([`ON_ENTER`], [`SORT`]; F-BEH-2).

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::borrow::Borrow;
use core::fmt;
use core::str::FromStr;
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use jukelet_domain::item::ItemType;
use jukelet_domain::tile::{Icon, ImageRef};
use serde_json::{Map, Value as Json};

/// The key of a behaviour: a namespace and a name, each a lower-case word, separated by dots: `core.on-enter`,
/// `core.gesture.long-press`, `weather.units`. The namespace is `core` for the core's own behaviours and the
/// plugin's identifier for a plugin's (F-BEH-4).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BehaviourKey(String);

impl BehaviourKey {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for BehaviourKey {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let mut words = text.split('.');
        let valid = words.clone().count() >= 2 && words.all(|word| word.parse::<Slug>().is_ok());
        match valid {
            true => Ok(Self(text.into())),
            false => Err(format!(
                "a behaviour is written as '<namespace>.<name>' in lower-case words, as 'core.next'; found '{text}'"
            )),
        }
    }
}

// A key is looked up by its text, so that the core can name its own behaviours by constants.
impl Borrow<str> for BehaviourKey {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for BehaviourKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The value of a behaviour.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Value {
    Boolean(bool),
    /// Free text, or one of the words a [`Kind::OneOf`] allows.
    Text(String),
    /// An icon, or none: a default that leaves the icon as it would be without the behaviour.
    Icon(Option<Icon>),
}

impl Value {
    /// The value in the JSON data model, as configuration writes it.
    pub fn to_json(&self) -> Json {
        match self {
            Value::Boolean(value) => Json::Bool(*value),
            Value::Text(value) => Json::String(value.clone()),
            Value::Icon(None) => Json::Null,
            Value::Icon(Some(Icon::Emoji(emoji))) => serde_json::json!({ "emoji": emoji }),
            // Only the core draws a character, on a screen it makes: configuration writes none, and a character
            // reads as the text it is.
            Value::Icon(Some(Icon::Character(character))) => {
                serde_json::json!({ "emoji": character.to_string() })
            }
            Value::Icon(Some(Icon::Picture { image, instead, .. })) => {
                let mut icon = Map::new();
                if let Some(emoji) = instead {
                    icon.insert("emoji".into(), Json::String(emoji.clone()));
                }
                // A behaviour names files only: the artwork of an item is no value of the configuration.
                if let ImageRef::File(file) = image {
                    icon.insert("file".into(), Json::String(file.clone()));
                }
                Json::Object(icon)
            }
        }
    }
}

/// What values a behaviour takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// `true` or `false`.
    Boolean,
    /// Any text.
    Text,
    /// One of these words.
    OneOf(Vec<String>),
    /// An icon, written as a placement's: `{ emoji: … }`, `{ file: … }` or both, where the file is a picture and
    /// the emoji stands in for it while it cannot be had.
    Icon,
}

impl Kind {
    /// Reads a value as written for the behaviour `key`, or says why it is not one.
    fn read(&self, key: &BehaviourKey, written: &Json) -> Result<Value, String> {
        match (self, written) {
            (Kind::Boolean, Json::Bool(value)) => Ok(Value::Boolean(*value)),
            (Kind::Text, Json::String(value)) => Ok(Value::Text(value.clone())),
            (Kind::OneOf(words), Json::String(value)) if words.contains(value) => {
                Ok(Value::Text(value.clone()))
            }
            (Kind::Icon, Json::Object(icon)) => {
                read_icon(key, icon).map(|icon| Value::Icon(Some(icon)))
            }
            (Kind::Boolean, _) => Err(format!("'{key}' is true or false; found {written}")),
            (Kind::Text, _) => Err(format!("'{key}' is a text; found {written}")),
            (Kind::OneOf(words), _) => {
                let words = words.join(", ");
                Err(format!("'{key}' is one of {words}; found {written}"))
            }
            (Kind::Icon, _) => Err(format!(
                "'{key}' is an icon, as in {{ emoji: \"📖\" }} or {{ file: tiles/book.png }}; found {written}"
            )),
        }
    }

    fn admits(&self, value: &Value) -> bool {
        match (self, value) {
            (Kind::Boolean, Value::Boolean(_)) | (Kind::Text, Value::Text(_)) => true,
            (Kind::OneOf(words), Value::Text(value)) => words.contains(value),
            (Kind::Icon, Value::Icon(_)) => true,
            _ => false,
        }
    }
}

/// Reads an icon as a placement's icon is read: an emoji, a picture file, or both.
fn read_icon(key: &BehaviourKey, written: &Map<String, Json>) -> Result<Icon, String> {
    // `null` is no value, as for a placement's icon, so that a layer can drop the emoji of a picture.
    let text = |name: &str| match written.get(name) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::String(text)) => Ok(Some(text.clone())),
        Some(other) => Err(format!(
            "the {name} of the icon '{key}' is a text; found {other}"
        )),
    };
    if let Some(other) = written
        .keys()
        .find(|name| *name != "emoji" && *name != "file")
    {
        return Err(format!(
            "the icon '{key}' has an emoji, a file, or both; '{other}' is neither"
        ));
    }
    match (text("emoji")?, text("file")?) {
        (Some(emoji), None) => Ok(Icon::Emoji(emoji)),
        (instead, Some(file)) => Ok(Icon::Picture {
            image: ImageRef::File(crate::config::picture_file(&file)?),
            instead,
            as_given: false,
        }),
        (None, None) => Err("an icon has an emoji, a file, or both".into()),
    }
}

/// The places a value of a behaviour may be set at, by what it is attached to. Wherever a value may be set for
/// everyone, it may be set for one profile too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Places {
    /// Rungs 2 and 4.
    pub household: bool,
    /// Rungs 3 and 5.
    pub item_type: bool,
    /// Rungs 6 and 7.
    pub screen: bool,
    /// Rungs 8 and 9, on a placement.
    pub placement: bool,
    /// Rungs 8 and 9, on an item wherever it appears.
    pub item: bool,
}

impl Places {
    /// Every place of the ladder.
    pub const EVERYWHERE: Places = Places {
        household: true,
        item_type: true,
        screen: true,
        placement: true,
        item: true,
    };

    fn allows(self, content: Content) -> bool {
        match content {
            Content::Household => self.household,
            Content::ItemType => self.item_type,
            Content::Screen => self.screen,
            Content::Placement => self.placement,
            Content::Item => self.item,
        }
    }

    /// The places, as a person reads them: "the household, screens and placements".
    fn named(self) -> String {
        let names: Vec<&str> = (Content::ALL.into_iter())
            .filter(|content| self.allows(*content))
            .map(Content::plural)
            .collect();
        listed(&names)
    }
}

/// What a value is attached to, as [`Places`] names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Content {
    Household,
    ItemType,
    Screen,
    Placement,
    Item,
}

impl Content {
    const ALL: [Content; 5] = [
        Content::Household,
        Content::ItemType,
        Content::Screen,
        Content::Placement,
        Content::Item,
    ];

    fn plural(self) -> &'static str {
        match self {
            Content::Household => "the household",
            Content::ItemType => "item types",
            Content::Screen => "screens",
            Content::Placement => "placements",
            Content::Item => "items",
        }
    }
}

/// "a", "a and b", "a, b and c".
fn listed(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [only] => (*only).into(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// What a behaviour is: its key, the values it takes, the value it has where nothing sets one, the item types it
/// applies to and where a value may be set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Definition {
    pub key: BehaviourKey,
    pub kind: Kind,
    /// Rung 1. It is one of the values [`kind`](Self::kind) takes.
    pub default: Value,
    /// The item types whose rungs may set a value; none for every type.
    pub applies_to: Vec<ItemType>,
    pub places: Places,
}

impl Definition {
    fn applies_to(&self, item_type: ItemType) -> bool {
        self.applies_to.is_empty() || self.applies_to.contains(&item_type)
    }
}

/// `core.label`: the name an item is shown with in place of its source's, where its placement gives none; the
/// default, an empty text, leaves the source's name (F-SRC-6). Set on items only, for everyone or for one profile:
/// a placement has a `label` of its own.
pub const LABEL: &str = "core.label";
/// `core.icon`: the icon an item is shown with where its placement gives none; by default none (F-SRC-6). Set on
/// items only, as [`LABEL`] is.
pub const ICON: &str = "core.icon";
/// `core.hidden`: the item is not shown: a placement of it is left out of its screen, for everyone or for one
/// profile (F-SRC-6). Set on items only.
pub const HIDDEN: &str = "core.hidden";

/// `core.on-enter`: what a press on a container does (F-BEH-2): `list` shows its entries on a screen of their own,
/// `play` plays it as a whole where its source offers it so, and its entries one after another otherwise (D74), and
/// `play-and-list` plays it as `play` does and shows its entries as `list` does. A container is an item with
/// entries; the item types it is set by are [`CONTAINERS`]. An artist's entries are albums, so an artist plays the
/// tracks of the first albums its source lists for it. What plays after an entry is [`NEXT`].
pub const ON_ENTER: &str = "core.on-enter";
/// `core.sort`: the order of a container's entries on its list: `source`, as the source lists them, or `title`, by
/// their names as shown (F-BEH-2).
pub const SORT: &str = "core.sort";
/// The values of [`ON_ENTER`].
pub const LIST: &str = "list";
pub const PLAY: &str = "play";
pub const PLAY_AND_LIST: &str = "play-and-list";
/// The values of [`SORT`].
pub const AS_THE_SOURCE: &str = "source";
pub const BY_TITLE: &str = "title";
/// `core.next`: what plays after an entry of a container that a press started there comes to its end (F-BEH-2, D32;
/// row D3): `container`, the next entry of the container in the order of its list, `none`, nothing, `shuffle`, the
/// entries in an order drawn when the press started them, and `series`, the entries that follow it in the series it is
/// an entry of, or else the container's (row D4); `artist`, the albums of the entry's artist, which its source lists
/// once the entry plays, and `group`, the entries that follow it in the list it was pressed in and then those before
/// it, [`GROUPED`] at most (row C2, D32). These two are set on a library screen or a placement too, where a press of
/// any other value plays its item alone. After an entry that "continue series" started, every value but `none` plays
/// the series' next entries. The keys of `playback.next` and `playback.previous` go through the same order, whatever
/// it says.
pub const NEXT: &str = "core.next";
/// `core.resume`: whether an entry of a container starts where the listener left it (`true`), or from its start
/// (`false`, the default; D234). Only what is paused, or what plays, goes on from where it is whatever this says: a
/// press on play and pause, or on the item that the station's output holds paused or plays for its owner. Set, as
/// [`NEXT`] is, for everyone or a profile, on a container's type, a screen, the placement of a container, a container
/// itself or the type `series`; the press decides it for the queue it starts. An entry of a list reads the container
/// listed, and where nothing is set on it, its placement or its screen, the nearest container it is kept in that has a
/// value of its own. An item of the configuration reads the screen and the placement it was pressed at, and else the
/// household and the profile.
pub const RESUMES: &str = "core.resume";
/// `core.series.mode`: what "continue series" plays (F-PRG-3, ADR 0012): `next`, the first entry the active profile has
/// not finished, from its start; `resume`, the unfinished entry the profile played last, where it left it, or else as
/// `next` does. `unlock` is no mode but a rule, `restrict: { unlock }`, under which `next` holds (D155). Set for
/// everyone or a profile, on the type `series`, a screen or the placement of a series.
pub const SERIES_MODE: &str = "core.series.mode";
/// The values of [`SERIES_MODE`], its default first.
pub const NEXT_ENTRY: &str = "next";
pub const RESUME: &str = "resume";
/// `core.gesture.long-press`: what a long press does on a key that binds none of its own (F-ACT-7, D57): `press`, what a
/// press does, on the key's release; `none`, nothing, so that a listener who holds a key does not start it; or
/// `speak-name`, "what's this?", which says the key's name and does not do what it does (F-ACT-9).
pub const LONG_PRESS: &str = "core.gesture.long-press";
/// The values of [`LONG_PRESS`], its default first.
pub const AS_A_PRESS: &str = "press";
pub const SPEAK_NAME: &str = "speak-name";
/// `core.letters.groups`: what a key of a group of letters does on a screen of a search too small for every letter
/// (F-EXP-4, D121): `open`, it opens the group's letters, or `narrow`, it narrows the search at once to words whose next
/// letter is any of the group's. Set for the household or a profile: the screens of a search are made by the core, and
/// have no rungs of their own.
pub const LETTER_GROUPS: &str = "core.letters.groups";
/// The values of [`LETTER_GROUPS`], its default first.
pub const OPEN: &str = "open";
pub const NARROW: &str = "narrow";
/// `core.favourite.to-account`: a favourite that a profile marks or takes away is marked or taken away at the
/// account the profile hears the item with too (row C2 of plan 0.4), where the item's source is allowed to change
/// favourites on an account (`permissions: [favourites]`). By default it is not: a favourite is the node's own. Set for
/// the household, an item type or an item, for everyone or for one profile, as [`ACCOUNT`] is.
pub const FAVOURITE_TO_ACCOUNT: &str = "core.favourite.to-account";
/// `core.account.<source>`: the account the listener hears the items of the source `<source>` with (F-SRC-10), one of
/// the accounts the source's configuration names. There is one such behaviour for every source with accounts
/// ([`account`]); its default is the source's `default-account`, or its only account. Set for the household, an item
/// type or an item, for everyone or for one profile: a tile and a press on it must name the same account wherever
/// the item is shown, so screens and placements set none.
pub const ACCOUNT: &str = "core.account";

/// The key of the behaviour that names the account at `source`: `core.account.<source>`.
pub fn account_key(source: &Slug) -> String {
    format!("{ACCOUNT}.{source}")
}

/// The behaviour that names the account at `source`, one of `accounts`, `default` where nothing sets one.
pub fn account(source: &Slug, accounts: &[Slug], default: &Slug) -> Definition {
    Definition {
        key: BehaviourKey(account_key(source)),
        kind: Kind::OneOf(accounts.iter().map(Slug::to_string).collect()),
        default: Value::Text(default.to_string()),
        applies_to: vec![],
        places: Places {
            household: true,
            item_type: true,
            screen: false,
            placement: false,
            item: true,
        },
    }
}

/// The values of [`NEXT`], its default first.
pub const CONTAINER: &str = "container";
pub const NONE: &str = "none";
pub const SHUFFLE: &str = "shuffle";
pub const SERIES: &str = "series";
pub const ARTIST: &str = "artist";
pub const GROUP: &str = "group";
pub(crate) const NEXTS: [&str; 6] = [CONTAINER, NONE, SHUFFLE, SERIES, ARTIST, GROUP];
/// How many entries `group` plays after the one pressed at most, as the proof of concept did.
pub const GROUPED: usize = 10;
/// The item types whose rungs set [`ON_ENTER`], [`SORT`] and [`NEXT`]: the kinds of items that hold entries, a
/// collection among them (F-COL-1), and an artist, whose entries are albums.
pub const CONTAINERS: [ItemType; 6] = [
    ItemType::Artist,
    ItemType::Album,
    ItemType::Folder,
    ItemType::Playlist,
    ItemType::Podcast,
    ItemType::Collection,
];

/// The behaviours a node knows, by key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Definitions(BTreeMap<BehaviourKey, Definition>);

impl Definitions {
    /// The behaviours of this program: the overrides of an item's name, icon and visibility (F-SRC-6), what entering a
    /// container does and in which order its entries are listed (F-BEH-2), and what a long press does (F-ACT-7).
    pub fn built_in() -> Self {
        let on_items = Places {
            household: false,
            item_type: false,
            screen: false,
            placement: false,
            item: true,
        };
        let definition = |key: &str, kind: Kind, default: Value| Definition {
            key: key.parse().expect("the core's behaviours have valid keys"),
            kind,
            default,
            applies_to: vec![],
            places: on_items,
        };
        let containers = |key: &str, words: &[&str]| Definition {
            key: key.parse().expect("the core's behaviours have valid keys"),
            kind: Kind::OneOf(words.iter().copied().map(String::from).collect()),
            default: Value::Text(words[0].into()),
            applies_to: CONTAINERS.to_vec(),
            places: Places::EVERYWHERE,
        };
        Self::default()
            .with(definition(LABEL, Kind::Text, Value::Text(String::new())))
            .with(definition(ICON, Kind::Icon, Value::Icon(None)))
            .with(definition(HIDDEN, Kind::Boolean, Value::Boolean(false)))
            .with(containers(ON_ENTER, &[LIST, PLAY, PLAY_AND_LIST]))
            .with(containers(SORT, &[AS_THE_SOURCE, BY_TITLE]))
            .with(Definition {
                kind: Kind::OneOf(NEXTS.map(String::from).to_vec()),
                applies_to: (CONTAINERS.into_iter()).chain([ItemType::Series]).collect(),
                ..containers(NEXT, &[CONTAINER, NONE])
            })
            .with(Definition {
                kind: Kind::Boolean,
                default: Value::Boolean(false),
                applies_to: (CONTAINERS.into_iter()).chain([ItemType::Series]).collect(),
                ..containers(RESUMES, &[""])
            })
            // A series is no item: the mode is set everywhere but on items.
            .with(Definition {
                applies_to: vec![ItemType::Series],
                places: Places {
                    item: false,
                    ..Places::EVERYWHERE
                },
                ..containers(SERIES_MODE, &[NEXT_ENTRY, RESUME])
            })
            .with(Definition {
                applies_to: vec![],
                ..containers(LONG_PRESS, &[AS_A_PRESS, NONE, SPEAK_NAME])
            })
            .with(Definition {
                applies_to: vec![],
                places: Places {
                    household: true,
                    item_type: false,
                    screen: false,
                    placement: false,
                    item: false,
                },
                ..containers(LETTER_GROUPS, &[OPEN, NARROW])
            })
            .with(Definition {
                places: Places {
                    household: true,
                    item_type: true,
                    screen: false,
                    placement: false,
                    item: true,
                },
                ..definition(FAVOURITE_TO_ACCOUNT, Kind::Boolean, Value::Boolean(false))
            })
    }

    /// These definitions and `definition`, which takes the place of one with the same key.
    ///
    /// # Panics
    ///
    /// If the definition's default is not a value of its kind, or it has no place where a value may be set: that is a
    /// mistake in the program, not in a configuration.
    pub fn with(mut self, definition: Definition) -> Self {
        assert!(
            definition.kind.admits(&definition.default),
            "the default of '{}' is not one of its values",
            definition.key
        );
        assert!(
            Content::ALL
                .into_iter()
                .any(|content| definition.places.allows(content)),
            "'{}' has no place where a value may be set",
            definition.key
        );
        self.0.insert(definition.key.clone(), definition);
        self
    }

    pub fn get(&self, key: &str) -> Option<&Definition> {
        self.0.get(key)
    }

    /// The definitions in the order of their keys.
    pub fn iter(&self) -> impl Iterator<Item = &Definition> {
        self.0.values()
    }
}

/// Where a value comes from: a place of the ladder (ADR 0010).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Place {
    /// The definition's default.
    BuiltIn,
    /// The household's `behaviours`, or a profile's.
    Household { profile: Option<ConfigKey> },
    /// An item type in the household's `behaviours`, or in a profile's.
    ItemType {
        item_type: ItemType,
        profile: Option<ConfigKey>,
    },
    /// A screen, for everyone or for one profile.
    Screen {
        screen: ConfigKey,
        profile: Option<ConfigKey>,
    },
    /// A placement of a screen, for everyone or for one profile.
    Placement {
        screen: ConfigKey,
        placement: Slug,
        profile: Option<ConfigKey>,
    },
    /// An item wherever it appears, for everyone or for one profile.
    Item {
        item: ItemId,
        profile: Option<ConfigKey>,
    },
    /// A mode active on the station, for every item or for an item type (rung 10, D157).
    Mode {
        mode: ConfigKey,
        item_type: Option<ItemType>,
    },
}

impl Place {
    /// The rung of ADR 0010, from 1 to 10: the higher one wins.
    pub fn rung(&self) -> u8 {
        let (everyone, profile) = match self {
            Place::BuiltIn => return 1,
            Place::Mode { .. } => return 10,
            Place::Household { profile } => (2, profile),
            Place::ItemType { profile, .. } => (3, profile),
            Place::Screen { profile, .. } => return if profile.is_some() { 7 } else { 6 },
            Place::Placement { profile, .. } | Place::Item { profile, .. } => {
                return if profile.is_some() { 9 } else { 8 };
            }
        };
        if profile.is_some() {
            everyone + 2
        } else {
            everyone
        }
    }

    /// The keys of the configuration that lead to the map the value of `key` is written in, joined with dots, as
    /// problems of validation name them; none for the built-in default.
    pub fn path(&self, key: &BehaviourKey) -> Option<String> {
        let map = match self {
            Place::BuiltIn => return None,
            Place::Household { profile: None } => "behaviours".to_string(),
            Place::Household {
                profile: Some(profile),
            } => format!("profiles.{profile}.behaviours"),
            Place::ItemType {
                item_type,
                profile: None,
            } => format!("behaviours.{item_type}"),
            Place::ItemType {
                item_type,
                profile: Some(profile),
            } => format!("profiles.{profile}.behaviours.{item_type}"),
            Place::Screen { screen, profile } => {
                for_profile(format!("screens.{screen}.behaviours"), profile)
            }
            Place::Placement {
                screen,
                placement,
                profile,
            } => for_profile(
                format!("screens.{screen}.placements.{placement}.behaviours"),
                profile,
            ),
            Place::Item { item, profile } => for_profile(format!("items.{item}"), profile),
            Place::Mode {
                mode,
                item_type: None,
            } => format!("modes.{mode}.behaviours"),
            Place::Mode {
                mode,
                item_type: Some(item_type),
            } => format!("modes.{mode}.behaviours.{item_type}"),
        };
        Some(format!("{map}.{key}"))
    }
}

fn for_profile(path: String, profile: &Option<ConfigKey>) -> String {
    match profile {
        Some(profile) => format!("{path}.profiles.{profile}"),
        None => path,
    }
}

/// For whom and for what a value is asked: the listener's profile, and the item, its type, and the screen and
/// placement it is shown on. Whatever is not known is left out, and the rungs that need it are passed over.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Context<'a> {
    pub profile: Option<&'a ConfigKey>,
    pub item_type: Option<ItemType>,
    pub screen: Option<&'a ConfigKey>,
    /// A placement of [`screen`](Self::screen).
    pub placement: Option<&'a Slug>,
    pub item: Option<ItemId>,
    /// The mode active on the station the value is asked for, whose values are above all others (rung 10).
    pub mode: Option<&'a ConfigKey>,
}

/// A value and where it comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved<'a> {
    pub value: &'a Value,
    pub place: Place,
}

type Values = BTreeMap<BehaviourKey, Value>;

/// The values of the household or of one profile: for every item, and by item type.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Typed {
    all: Values,
    types: BTreeMap<ItemType, Values>,
}

/// The values of a screen, a placement or an item: for everyone, and by profile.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Audience {
    everyone: Values,
    profiles: BTreeMap<ConfigKey, Values>,
}

impl Audience {
    fn is_empty(&self) -> bool {
        self.everyone.is_empty() && self.profiles.is_empty()
    }
}

/// The places of the ladder from the highest down, without the built-in default.
#[derive(Debug, Clone, Copy)]
enum Rung {
    ModeType,
    Mode,
    PlacementForProfile,
    ItemForProfile,
    Placement,
    Item,
    ScreenForProfile,
    Screen,
    TypeForProfile,
    Profile,
    Type,
    Household,
}

/// The behaviours of a configuration: their definitions and every value it sets.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Behaviours {
    definitions: Definitions,
    household: Typed,
    /// Every profile of the configuration, also one that sets nothing.
    profiles: BTreeMap<ConfigKey, Typed>,
    screens: BTreeMap<ConfigKey, Audience>,
    placements: BTreeMap<ConfigKey, BTreeMap<Slug, Audience>>,
    items: BTreeMap<ItemId, Audience>,
    /// The values of the modes, each written as the household's are (rung 10).
    modes: BTreeMap<ConfigKey, Typed>,
}

impl Behaviours {
    /// No value set anywhere: every behaviour has its default.
    pub fn new(definitions: Definitions) -> Self {
        Self {
            definitions,
            ..Self::default()
        }
    }

    pub fn definitions(&self) -> &Definitions {
        &self.definitions
    }

    /// Every icon a value sets, wherever it is set, so that a host can read the pictures they name.
    pub fn icons(&self) -> impl Iterator<Item = &Icon> {
        fn of(values: &Values) -> impl Iterator<Item = &Icon> {
            values.values().filter_map(|value| match value {
                Value::Icon(icon) => icon.as_ref(),
                _ => None,
            })
        }
        fn typed(typed: &Typed) -> impl Iterator<Item = &Values> {
            core::iter::once(&typed.all).chain(typed.types.values())
        }
        fn audience(audience: &Audience) -> impl Iterator<Item = &Values> {
            core::iter::once(&audience.everyone).chain(audience.profiles.values())
        }
        let placements = self
            .placements
            .values()
            .flat_map(|placements| placements.values());
        (typed(&self.household))
            .chain(self.profiles.values().flat_map(typed))
            .chain(self.screens.values().flat_map(audience))
            .chain(placements.flat_map(audience))
            .chain(self.items.values().flat_map(audience))
            .chain(self.modes.values().flat_map(typed))
            .flat_map(of)
    }

    /// Whether the configuration has this profile, whether or not it sets values for it.
    pub fn has_profile(&self, profile: &ConfigKey) -> bool {
        self.profiles.contains_key(profile)
    }

    /// The value of the behaviour `key` in this context, from the highest rung that sets one, or its default;
    /// none if there is no such behaviour. This is [`resolve`](Self::resolve) without saying where the value comes
    /// from, for code that asks for many values at once, such as a screen's tiles.
    ///
    /// For an item of a type the behaviour does not apply to, the value is the default: no place sets it there.
    pub fn value(&self, key: &str, context: &Context) -> Option<&Value> {
        let definition = self.definitions.get(key)?;
        if !applies(definition, context) {
            return Some(&definition.default);
        }
        let set = (self.ladder(context).into_iter())
            .find_map(|(_, values)| values.and_then(|values| values.get(key)));
        Some(set.unwrap_or(&definition.default))
    }

    /// The value of the behaviour `key` in this context and where it comes from; none if there is no such
    /// behaviour.
    pub fn resolve(&self, key: &BehaviourKey, context: &Context) -> Option<Resolved<'_>> {
        self.explain(key, context)?.into_iter().next()
    }

    /// Every value of the behaviour `key` that applies in this context, from the highest rung down and ending with
    /// the default: the first is the value, and each one is what would apply if the places above it were cleared.
    /// None if there is no such behaviour. For an item of a type the behaviour does not apply to, the default alone.
    pub fn explain(&self, key: &BehaviourKey, context: &Context) -> Option<Vec<Resolved<'_>>> {
        let definition = self.definitions.get(key.as_str())?;
        let ladder = match applies(definition, context) {
            true => self.ladder(context).to_vec(),
            false => Vec::new(),
        };
        let mut found: Vec<Resolved> = (ladder.into_iter())
            .filter_map(|(rung, values)| {
                let value = values?.get(key)?;
                Some(Resolved {
                    value,
                    place: place(rung, context),
                })
            })
            .collect();
        found.push(Resolved {
            value: &definition.default,
            place: Place::BuiltIn,
        });
        Some(found)
    }

    /// The values of every rung that the context reaches, from the highest down.
    fn ladder(&self, context: &Context) -> [(Rung, Option<&Values>); 12] {
        fn for_profile<'s>(
            audience: Option<&'s Audience>,
            context: &Context,
        ) -> Option<&'s Values> {
            audience?.profiles.get(context.profile?)
        }
        fn everyone(audience: Option<&Audience>) -> Option<&Values> {
            audience.map(|audience| &audience.everyone)
        }
        fn by_type<'s>(typed: Option<&'s Typed>, context: &Context) -> Option<&'s Values> {
            typed?.types.get(&context.item_type?)
        }
        let placement = (context.screen.zip(context.placement))
            .and_then(|(screen, placement)| self.placements.get(screen)?.get(placement));
        let item = context.item.and_then(|item| self.items.get(&item));
        let screen = context.screen.and_then(|screen| self.screens.get(screen));
        let own = context
            .profile
            .and_then(|profile| self.profiles.get(profile));
        let mode = context.mode.and_then(|mode| self.modes.get(mode));
        [
            (Rung::ModeType, by_type(mode, context)),
            (Rung::Mode, mode.map(|mode| &mode.all)),
            (Rung::PlacementForProfile, for_profile(placement, context)),
            (Rung::ItemForProfile, for_profile(item, context)),
            (Rung::Placement, everyone(placement)),
            (Rung::Item, everyone(item)),
            (Rung::ScreenForProfile, for_profile(screen, context)),
            (Rung::Screen, everyone(screen)),
            (Rung::TypeForProfile, by_type(own, context)),
            (Rung::Profile, own.map(|own| &own.all)),
            (Rung::Type, by_type(Some(&self.household), context)),
            (Rung::Household, Some(&self.household.all)),
        ]
    }

    pub(crate) fn set_household(&mut self, values: Typed) {
        self.household = values;
    }

    pub(crate) fn set_mode(&mut self, mode: ConfigKey, values: Typed) {
        self.modes.insert(mode, values);
    }

    pub(crate) fn set_profile(&mut self, profile: ConfigKey, values: Typed) {
        self.profiles.insert(profile, values);
    }

    pub(crate) fn set_screen(&mut self, screen: ConfigKey, values: Audience) {
        if !values.is_empty() {
            self.screens.insert(screen, values);
        }
    }

    pub(crate) fn set_placement(&mut self, screen: ConfigKey, placement: Slug, values: Audience) {
        if !values.is_empty() {
            (self.placements.entry(screen).or_default()).insert(placement, values);
        }
    }

    pub(crate) fn set_item(&mut self, item: ItemId, values: Audience) {
        if !values.is_empty() {
            self.items.insert(item, values);
        }
    }
}

/// Whether the behaviour applies to the item of the context: it does unless the item's type is known and is not
/// one the definition names.
fn applies(definition: &Definition, context: &Context) -> bool {
    context
        .item_type
        .is_none_or(|item_type| definition.applies_to(item_type))
}

/// The place of a rung that a context reaches; the context has whatever the rung needs.
fn place(rung: Rung, context: &Context) -> Place {
    let profile = || context.profile.cloned();
    let screen = || context.screen.cloned().expect(REACHED);
    let item_type = || context.item_type.expect(REACHED);
    let placement = || context.placement.cloned().expect(REACHED);
    let item = || context.item.expect(REACHED);
    match rung {
        Rung::PlacementForProfile | Rung::Placement => Place::Placement {
            screen: screen(),
            placement: placement(),
            profile: matches!(rung, Rung::PlacementForProfile)
                .then(profile)
                .flatten(),
        },
        Rung::ItemForProfile | Rung::Item => Place::Item {
            item: item(),
            profile: matches!(rung, Rung::ItemForProfile).then(profile).flatten(),
        },
        Rung::ScreenForProfile | Rung::Screen => Place::Screen {
            screen: screen(),
            profile: matches!(rung, Rung::ScreenForProfile)
                .then(profile)
                .flatten(),
        },
        Rung::TypeForProfile | Rung::Type => Place::ItemType {
            item_type: item_type(),
            profile: matches!(rung, Rung::TypeForProfile).then(profile).flatten(),
        },
        Rung::Profile => Place::Household { profile: profile() },
        Rung::ModeType | Rung::Mode => Place::Mode {
            mode: context.mode.cloned().expect(REACHED),
            item_type: matches!(rung, Rung::ModeType).then(item_type),
        },
        Rung::Household => Place::Household { profile: None },
    }
}

/// A rung has a value only where the context reaches it, and then the context has what the rung needs.
const REACHED: &str = "a rung that has a value is one the context reaches";

/// Reads the values written at the places of a configuration and says what is wrong with them.
pub(crate) struct Reader<'a, P: FnMut(String, String)> {
    pub definitions: &'a Definitions,
    /// The profiles of the configuration, which values for one profile name.
    pub profiles: &'a BTreeSet<&'a ConfigKey>,
    pub problem: &'a mut P,
}

impl<P: FnMut(String, String)> Reader<'_, P> {
    /// The household's `behaviours`: values for every item, and maps by item type.
    pub fn household(&mut self, at: &str, written: &Map<String, Json>) -> Typed {
        self.typed(at, written, false)
    }

    /// A profile's `behaviours`, as the household's.
    pub fn profile(&mut self, at: &str, written: &Map<String, Json>) -> Typed {
        self.typed(at, written, true)
    }

    fn typed(&mut self, at: &str, written: &Map<String, Json>, profile: bool) -> Typed {
        let mut typed = Typed::default();
        for (name, value) in written {
            let path = format!("{at}.{name}");
            if name.contains('.') {
                if let Some((key, value)) = self.value(&path, name, value, Content::Household, None)
                {
                    typed.all.insert(key, value);
                }
                continue;
            }
            let Ok(item_type) = name.parse::<ItemType>() else {
                let message = match name.as_str() {
                    "profiles" if profile => String::from(
                        "there is no behaviour or item type 'profiles'; a profile's `behaviours` are its own, and \
                         another profile's are written in that profile",
                    ),
                    "profiles" => String::from(
                        "there is no behaviour or item type 'profiles'; the values of a profile are written in its \
                         own `behaviours`",
                    ),
                    _ => format!(
                        "there is no behaviour or item type '{name}'; a behaviour is written as \
                         '<namespace>.<name>', and the item types are {}",
                        item_types()
                    ),
                };
                (self.problem)(path, message);
                continue;
            };
            let Json::Object(map) = value else {
                (self.problem)(
                    path,
                    format!(
                        "the behaviours of an item type are a map, as in '{name}: {{ core.next: none }}'; found \
                         {value}"
                    ),
                );
                continue;
            };
            let values = self.values(&path, map, Content::ItemType, Some(item_type));
            if !values.is_empty() {
                typed.types.insert(item_type, values);
            }
        }
        typed
    }

    /// The `behaviours` of a screen or a placement, or an entry of `items`: values for everyone, and maps by
    /// profile under `profiles`.
    pub fn screen(&mut self, at: &str, written: &Map<String, Json>) -> Audience {
        self.audience(at, written, Content::Screen)
    }

    pub fn placement(&mut self, at: &str, written: &Map<String, Json>) -> Audience {
        self.audience(at, written, Content::Placement)
    }

    pub fn item(&mut self, at: &str, written: &Map<String, Json>) -> Audience {
        self.audience(at, written, Content::Item)
    }

    fn audience(&mut self, at: &str, written: &Map<String, Json>, content: Content) -> Audience {
        let mut audience = Audience::default();
        for (name, value) in written {
            let path = format!("{at}.{name}");
            if name != "profiles" {
                if let Some((key, value)) = self.untyped(&path, name, value, content) {
                    audience.everyone.insert(key, value);
                }
                continue;
            }
            let Json::Object(profiles) = value else {
                (self.problem)(
                    path,
                    format!("`profiles` is a map from a profile to its values; found {value}"),
                );
                continue;
            };
            for (profile, values) in profiles {
                let path = format!("{path}.{profile}");
                let known = (profile.parse::<ConfigKey>().ok())
                    .filter(|profile| self.profiles.contains(profile));
                let Some(profile) = known else {
                    (self.problem)(path, format!("there is no profile '{profile}'"));
                    continue;
                };
                let Json::Object(map) = values else {
                    (self.problem)(
                        path,
                        format!("the values of a profile are a map of behaviours; found {values}"),
                    );
                    continue;
                };
                let mut values = Values::new();
                for (name, value) in map {
                    let path = format!("{path}.{name}");
                    if let Some((key, value)) = self.untyped(&path, name, value, content) {
                        values.insert(key, value);
                    }
                }
                if !values.is_empty() {
                    audience.profiles.insert(profile, values);
                }
            }
        }
        audience
    }

    /// One value at a place that takes no maps by item type: a screen, a placement or an item.
    fn untyped(
        &mut self,
        path: &str,
        name: &str,
        written: &Json,
        content: Content,
    ) -> Option<(BehaviourKey, Value)> {
        if !name.contains('.') && name.parse::<ItemType>().is_ok() {
            let message = format!(
                "values by item type are written in the household's or a profile's `behaviours`; '{name}' is not a \
                 behaviour"
            );
            (self.problem)(path.into(), message);
            return None;
        }
        self.value(path, name, written, content, None)
    }

    /// The values of one map of behaviours.
    fn values(
        &mut self,
        at: &str,
        written: &Map<String, Json>,
        content: Content,
        item_type: Option<ItemType>,
    ) -> Values {
        let mut values = Values::new();
        for (name, value) in written {
            let path = format!("{at}.{name}");
            if let Some((key, value)) = self.value(&path, name, value, content, item_type) {
                values.insert(key, value);
            }
        }
        values
    }

    /// One value, written at `path` under the name `name`, for the place `content` and, at the rungs of item types,
    /// for `item_type`.
    fn value(
        &mut self,
        path: &str,
        name: &str,
        written: &Json,
        content: Content,
        item_type: Option<ItemType>,
    ) -> Option<(BehaviourKey, Value)> {
        let key = match name.parse::<BehaviourKey>() {
            Ok(key) => key,
            Err(message) => {
                (self.problem)(path.into(), message);
                return None;
            }
        };
        let Some(definition) = self.definitions.get(key.as_str()) else {
            let known: Vec<&str> = self.definitions.iter().map(|d| d.key.as_str()).collect();
            let message = match known.is_empty() {
                true => format!("there is no behaviour '{key}'; this program has none to set yet"),
                false => format!(
                    "there is no behaviour '{key}'; there are {}",
                    listed(&known)
                ),
            };
            (self.problem)(path.into(), message);
            return None;
        };
        if !definition.places.allows(content) {
            let message = format!(
                "the behaviour '{key}' is not set on {}; it is set on {}",
                content.plural(),
                definition.places.named()
            );
            (self.problem)(path.into(), message);
            return None;
        }
        if let Some(item_type) = item_type
            && !definition.applies_to(item_type)
        {
            let types: Vec<&str> = (definition.applies_to.iter())
                .map(|item_type| item_type.as_str())
                .collect();
            let message = format!(
                "the behaviour '{key}' applies to {}, not to {item_type}",
                listed(&types)
            );
            (self.problem)(path.into(), message);
            return None;
        }
        match definition.kind.read(&key, written) {
            Ok(value) => Some((key, value)),
            Err(message) => {
                (self.problem)(path.into(), message);
                None
            }
        }
    }
}

fn item_types() -> String {
    let names: Vec<&str> = ItemType::ALL.iter().map(|kind| kind.as_str()).collect();
    listed(&names)
}
