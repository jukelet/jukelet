//! Control surfaces: what a surface shows and what is pressed on it.
//!
//! A virtual surface in a browser reads its screen with [`Screen`], follows it on the stream, shows each tile's
//! image by its hash from `GET /api/v1/tiles/{hash}`, and sends input with [`Press`]. The texts make the same
//! screen usable without the images (ADR 0022).

use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, Slug};
use jukelet_domain::screen::ScreenId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `surface.press`: a key of a surface was pressed, by someone who sees its screen elsewhere. The key does what it does
/// on the device, but a sleep timer is treated as `playback.set-volume` treats it, since whoever pressed is not at the
/// station's devices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Press {
    #[schemars(with = "String")]
    pub surface: ConfigKey,
    /// The key, counted along the rows from the top left, starting at 0.
    pub key: u32,
    #[serde(default)]
    pub gesture: Gesture,
}

impl Operation for Press {
    const NAME: &'static str = "surface.press";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::ControlPlayback;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = ();
}

/// How a key was pressed (F-ACT-7). A key does for a long or a double press what it binds for it; a long press on a
/// key that binds none does what `core.gesture.long-press` says there, and a double press on such a key does what a
/// press does, once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Gesture {
    #[default]
    Press,
    LongPress,
    DoublePress,
}

/// `surface.screen`: what a surface shows now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Screen {
    #[schemars(with = "String")]
    pub surface: ConfigKey,
}

impl Operation for Screen {
    const NAME: &'static str = "surface.screen";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::SignedIn;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Shown;
}

/// The resolved screen of a surface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Shown {
    /// The screen the surface shows: a library screen's configuration key, the identifier of the container whose
    /// entries it lists (`itm_…`), the switcher of the station's profiles (`@profiles`), the digits that ask for the
    /// PIN of a profile (`@pin/<profile>`), or a node of a source's tree (`@tree/<source>/<node key>`, or
    /// `@tree/<source>` for the tree's roots), the letters that search a node of a tree (`@letters/<keys
    /// typed>[:<group>]/<node>`, the keys typed joined by `+`, `<node>` as after `@tree/`) or what the keys typed found
    /// there (`@found/<keys typed>/<node>`), or the entries of a series (`@series/<key>`).
    /// Other screens that the node makes itself are added to this text as they come, in a form that can
    /// be no configuration key.
    #[schemars(with = "String")]
    pub screen: ScreenId,
    /// The screen's name, as people read it.
    pub name: String,
    pub rows: u8,
    pub columns: u8,
    /// The page shown, counting from 0, and how many pages the screen has on this surface.
    pub page: u32,
    pub pages: u32,
    /// One entry per key, along the rows from the top left.
    pub keys: Vec<Key>,
    /// How long a key is held before its press is a long one, and how soon a second press must follow to make a double
    /// one, in milliseconds, as the household sets them (F-ACT-7): a client that waits itself uses them.
    pub long_press_ms: u32,
    pub double_press_ms: u32,
}

/// What one key shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Key {
    /// The content hash of the rendered tile; the image is at `/api/v1/tiles/{hash}` and never changes.
    pub tile: String,
    /// The tile's label, empty if it has none. The image may show it cut, or leave it out to give a picture room.
    pub label: String,
    pub live: Live,
    /// The tile in words, for assistive technology and as the accessible name of the button: "Fireman Sam,
    /// playing". Empty for an empty key.
    pub text: String,
    /// The key does something of its own for a double press (F-ACT-7). A client sends a single click on such a key as
    /// a press only once the window of a double press has passed without a second one, and two as a double press.
    pub double_press: bool,
    /// The image of the tile has a picture that its source lets be shown only as given (the policy
    /// `artwork-as-given` of the item): whole, with nothing over it, and a client that shows the image lays nothing
    /// over it either, no shade and no mark. Not said while the image has no picture, as before the node has it.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub artwork_as_given: bool,
    /// Why the last press on the key did not play, while the key shows it (`live` is `refused`): said of a play that
    /// was refused, not of a key refused for something else, as a volume already at its ceiling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<KeyRefusal>,
}

/// Why a press on a key did not play, in the words of the rule log, and what the reason names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct KeyRefusal {
    pub because: crate::rules::RefusedBecause,
    /// The source whose account it needs (`authorisation-needed`) or that streams elsewhere (`account-busy`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub source: Option<ConfigKey>,
    /// That account; none for `authorisation-needed` when the source's service refuses whichever is asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub account: Option<Slug>,
    /// The rule that denies the item (`restricted`), or that would play it at a set time (`no-alarm`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub rule: Option<ConfigKey>,
    /// The output that streams with the account (`account-busy`), or the one that is not attached
    /// (`output-unavailable`). Whose session plays there is not said: a profile may be private (F-SES-6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub output: Option<ConfigKey>,
}

/// The live state of a tile: `starting` while what a press asked for is not there yet, an item that is not audible
/// yet or a list that has not opened yet (ADR 0038); `refused` when a press on it was refused because the item cannot
/// be played now, `failed` when its item was asked for and did not play, because the node gave its start up, and
/// `pressed` while a key that has a double press waits to see whether a second press follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Live {
    #[default]
    Idle,
    Starting,
    Playing,
    Paused,
    Refused,
    Failed,
    /// The key was pressed and waits to see whether a second press follows, as a key with a double press does.
    Pressed,
}

impl From<jukelet_domain::tile::Live> for Live {
    fn from(live: jukelet_domain::tile::Live) -> Self {
        use jukelet_domain::tile::Live as Domain;
        match live {
            Domain::Idle => Self::Idle,
            Domain::Starting => Self::Starting,
            Domain::Playing => Self::Playing,
            Domain::Paused => Self::Paused,
            Domain::Refused => Self::Refused,
            Domain::Failed => Self::Failed,
            Domain::Pressed => Self::Pressed,
        }
    }
}
