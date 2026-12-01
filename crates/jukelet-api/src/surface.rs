//! Control surfaces: what a surface shows and what is pressed on it.
//!
//! A virtual surface in a browser reads its screen with [`Screen`], follows it on the stream, shows each tile's
//! image by its hash from `GET /api/v1/tiles/{hash}`, and sends input with [`Press`]. The texts make the same
//! screen usable without the images (ADR 0022).

use crate::{Kind, Operation};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
use jukelet_domain::screen::ScreenId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `surface.press`: a key of a surface was pressed.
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
    type Output = ();
}

/// How a key was pressed. Long and double presses are added with gestures (F-ACT-7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Gesture {
    #[default]
    Press,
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
    type Output = Shown;
}

/// The resolved screen of a surface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Shown {
    /// The screen the surface shows: a library screen's configuration key, the identifier of the container whose
    /// entries it lists (`itm_…`), the switcher of the station's profiles (`@profiles`), or the digits that ask for
    /// the PIN of a profile (`@pin/<profile>`). Other screens that the node makes itself are added to this text with
    /// the rows that make them, in a form that can be no configuration key.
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
}

/// What one key shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Key {
    /// The content hash of the rendered tile; the image is at `/api/v1/tiles/{hash}` and never changes.
    pub tile: String,
    /// The label on the tile; empty if it has none.
    pub label: String,
    pub live: Live,
    /// The tile in words, for assistive technology and as the accessible name of the button: "Fireman Sam,
    /// playing". Empty for an empty key.
    pub text: String,
}

/// The live state of a tile: `refused` when a press on it was refused because the item cannot be played now, and
/// `failed` when its item was asked for and did not play, because the node gave its start up.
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
        }
    }
}
