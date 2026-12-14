//! Playback: what an output plays.

use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use jukelet_domain::id::{ConfigKey, ItemId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `playback.now-playing`: what Jukelet is playing on an output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct NowPlaying {
    #[schemars(with = "String")]
    pub output: ConfigKey,
}

impl Operation for NowPlaying {
    const NAME: &'static str = "playback.now-playing";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::SignedIn;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Playing;
}

/// The playback of an output. Only what Jukelet started is reported: a speaker that someone started from a
/// phone plays nothing here (F-SES-8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Playing {
    #[schemars(with = "String")]
    pub output: ConfigKey,
    /// The output's volume in per cent, as the output last reported it, whoever set it; none while it has reported
    /// none, as before it attached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<u8>,
    /// The item and its state, or nothing if the output plays nothing of Jukelet's.
    pub now: Option<Now>,
    /// While nothing of Jukelet's plays, the profile whose session the output let go of while it held it paused, which
    /// `playback.resume` and the key of play and pause play again for that profile from where it was left; a private
    /// profile reads `private` as `owner` does. Only in `playback.now-playing`, not in the stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub left_owner: Option<ConfigKey>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Now {
    #[schemars(with = "String")]
    pub item: ItemId,
    pub title: String,
    pub state: State,
    /// The profile that owns the session: the one that was active on the station when it started (F-SES-1). A private
    /// profile reads `private` to a caller that may not see it (F-PRF-3, C-04), and so does one that the household no
    /// longer has, which may have been private.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub owner: Option<ConfigKey>,
    /// The address of the stream the output was handed, if it was handed one. An output that is a browser
    /// plays this address itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<String>,
}

/// `playback.stop`: stop what Jukelet plays on an output. Succeeds also when the output is silent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Stop {
    #[schemars(with = "String")]
    pub output: ConfigKey,
}

impl Operation for Stop {
    const NAME: &'static str = "playback.stop";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::ControlPlayback;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = ();
}

/// `playback.set-volume`: set an output's volume, in per cent from 0 to 100, as a key of the station that plays on it
/// does with `volume.set`: a volume above the ceiling of the station's active profile, or of a rule that binds the
/// station, is set to that ceiling. A fade that a press would end ends. A sleep timer counts the time since someone was
/// at the station's devices, so a call does not put it off; one whose fade the call ended counts again from the call,
/// and stops what plays after its time. The answer is the volume the output was asked for, below the one asked where a
/// ceiling held it; what the output reports it took is told in `playback.now-playing` and in the stream. An output that
/// is not attached is refused with `no-such-output`, one on which no station plays with `no-station`, and a volume
/// above 100 with `malformed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SetVolume {
    #[schemars(with = "String")]
    pub output: ConfigKey,
    #[schemars(range(max = 100))]
    pub percent: u8,
}

impl Operation for SetVolume {
    const NAME: &'static str = "playback.set-volume";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::ControlPlayback;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = VolumeSet;
}

/// What `playback.set-volume` asked the output for: the volume asked, or the ceiling that held it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct VolumeSet {
    #[schemars(range(max = 100))]
    pub percent: u8,
}

/// `playback.play`: play an item on an output as a key of the station that plays on it would: for the station's active
/// profile, which `station.profile` names, into whose history and counts it goes, checked as that key's press is, by
/// the profile's rules and limits, the sign-in of its account, and an account that streams elsewhere. It starts where
/// that profile left it, as `core.resume` says, and plays alone, without the entries of a list after it. To play for
/// another profile, switch the station to it first. The item is one a key of the station stands for now, as its
/// active profile sees the screens (its own and those it opens: a screen's placements, and the entries of a list or a
/// series a surface of the station shows); any other is refused with `not-playable` and `unknown-item`, as one the
/// household does not have, also one the profile does not see. As a call, it ends a fade a press would end, and a sleep
/// timer counts on, as for `playback.set-volume`; a refused call changes nothing. What the output reports is told in
/// `playback.now-playing` and in the stream.
///
/// Refused with `unavailable` and `no-such-output` for an output that is not attached, `validation` and `no-station`
/// for one on which no station plays, `restriction` and `restricted` (naming the rule) where a rule denies the item,
/// `unavailable` with `offline`, `authorisation-needed` or `account-busy` where its source cannot play it now, and
/// `not-playable` where the output cannot play it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Play {
    #[schemars(with = "String")]
    pub output: ConfigKey,
    #[schemars(with = "String")]
    pub item: ItemId,
}

impl Operation for Play {
    const NAME: &'static str = "playback.play";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::ControlPlayback;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = ();
}

/// `playback.pause`: pause what plays on an output, Jukelet's or what someone else plays there, as the key of play and
/// pause of the station on the output does; a pause always works. Succeeds and changes nothing where it is paused
/// already. The answer comes once the output was asked; whether it paused is told in `playback.now-playing` and in the
/// stream. Refused with `conflict` and `nothing-to-pause` where nothing plays or is paused, while what was asked for
/// still starts, and while an announcement plays over it; with `no-such-output` and `no-station` as `playback.play` is.
///
/// A pause or a going on that the output has not answered yet, asked by a key of the station or by a call, is waited
/// for, at most 5 seconds: the same asked again succeeds and changes nothing, and the other is refused with `conflict`
/// and `waiting-for-output`, to be asked again once the output has answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Pause {
    #[schemars(with = "String")]
    pub output: ConfigKey,
}

impl Operation for Pause {
    const NAME: &'static str = "playback.pause";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::ControlPlayback;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = ();
}

/// `playback.resume`: go on with what is paused on an output, Jukelet's or someone else's, as the key of play and pause
/// of the station on the output does, checked as that key's press is for the station's active profile: a rule that
/// denies the item, or everything, now refuses it (`restriction`, `restricted`, naming the rule), and so do the sign-in
/// and an account that streams elsewhere. What the output let go of while it was paused plays again from where it was
/// left. It never plays again what ended, whatever the key's `replay` says. Succeeds and changes nothing where it plays
/// already. Refused with `conflict` and `nothing-to-resume` where nothing is paused, and while an announcement plays
/// over it; with `no-such-output` and `no-station` as `playback.play` is. A pause or a going on the output has not
/// answered yet is waited for as `playback.pause` says (`waiting-for-output`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Resume {
    #[schemars(with = "String")]
    pub output: ConfigKey,
}

impl Operation for Resume {
    const NAME: &'static str = "playback.resume";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::ControlPlayback;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = ();
}

/// `playback.next`: the next entry of the list what plays on an output came from, as the station's key of next does:
/// for the session's owner, from where `core.resume` says, past the entries the output does not play. Refused with
/// `conflict` and `nothing-to-skip` where what plays came from no list, as an item played by `playback.play`, or is its
/// last entry; with `restriction` where a rule of the station's active profile denies the entry; with `no-such-output`
/// and `no-station` as `playback.play` is. An entry the node does not know yet is asked of its source first. Where the
/// source answers at once, what comes of it is the call's answer. Where it answers later, the call answers at once with
/// `waiting` true: what then plays is told in `playback.now-playing` and in the stream, and an entry refused then is
/// refused as a press's is, in the node's log, with nobody to answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Next {
    #[schemars(with = "String")]
    pub output: ConfigKey,
}

impl Operation for Next {
    const NAME: &'static str = "playback.next";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::ControlPlayback;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = SkipAsked;
}

/// `playback.previous`: the entry before in the list what plays on an output came from, as the station's key of
/// previous does: once an item has played 5 seconds, or at the first entry, it plays again from its start. Refused
/// as `playback.next` is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Previous {
    #[schemars(with = "String")]
    pub output: ConfigKey,
}

impl Operation for Previous {
    const NAME: &'static str = "playback.previous";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::ControlPlayback;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = SkipAsked;
}

/// What `playback.next` and `playback.previous` did: asked the output for the entry, or, with `waiting`, asked the
/// entry's source first, which has not answered yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SkipAsked {
    pub waiting: bool,
}

/// The state of what is playing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// Asked for, not audible yet.
    Starting,
    Playing,
    Paused,
}
