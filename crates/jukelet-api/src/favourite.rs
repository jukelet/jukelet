//! Favourites (F-ACT-14): the items a profile marked as its own, kept on the node, and the command with which
//! a user marks one or takes the mark away without a device.

use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, ItemId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `profile.favourites`: the favourites of a profile, the one it marked last first. They are read by whoever may mark
/// them, with the same permission: a caller that may control playback and act as the profile, as one that may view its
/// history, or the owner of a private profile, who may activate it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Favourites {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
}

impl Operation for Favourites {
    const NAME: &'static str = "profile.favourites";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::ControlProfile;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = FavouriteList;
}

/// The favourites of a profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct FavouriteList {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    /// The one marked last first.
    pub favourites: Vec<Favourite>,
}

/// A favourite of a profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Favourite {
    #[schemars(with = "String")]
    pub item: ItemId,
    /// Its title, as its source describes it; nothing for an item the node does not know now, such as an entry of a
    /// list that no surface shows. The mark stays until it is taken away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// `favourite.set`: mark an item as a favourite of a profile, or take the mark away. The item is one the node
/// knows or an entry of a series, as for `progress.finish`; marking another is refused with `unknown-item`. Taking a mark
/// away is never refused, so that a favourite whose item is gone can be taken away. Asking for what is so already
/// changes nothing and succeeds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SetFavourite {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    #[schemars(with = "String")]
    pub item: ItemId,
    pub favourite: bool,
}

impl Operation for SetFavourite {
    const NAME: &'static str = "favourite.set";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::ControlProfile;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = ();
}
