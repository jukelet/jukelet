//! Announcements (ADR 0021, F-OUT-7, F-PRG-9): a short sound heard on an output over what it plays, after which
//! what played goes on as it was.
//!
//! An announcement is asked for with [`Input::Announce`](crate::Input::Announce): a [`Request`] names the output, the
//! clip, its kind, its priority and how long it may wait. Requests wait per output in the order of their priority,
//! and of their arrival within one; a newer request of a kind replaces one of that kind that waits, so that repeated
//! presses do not stack, and one that has waited longer than it may is dropped. One announcement plays at a time on
//! an output, and none while a request of Jukelet's starts there: it waits until that one is heard or over.
//!
//! The output declares the strategies it has ([`Strategies`], with
//! [`Input::OutputAnnounces`](crate::Input::OutputAnnounces)). The core takes the first of [`Strategy::ORDER`]
//! that the output declares and that what it plays allows: content whose source asks that nothing is heard over it
//! (`no-overlap`) allows neither overlay, and `when-silent` needs an output that plays nothing of Jukelet's or has it
//! paused. Without one, the announcement is not spoken, and the core says so ("cannot speak now"); it never waits for
//! a strategy.
//!
//! - **Overlays** (`native-overlay`, `duck`): the output plays the clip over what it plays, and restores it by itself
//!   ([`Effect::Overlay`](crate::Effect::Overlay)).
//! - **`pause-resume`**: the core records where the session is, has the output play the clip as a request in its
//!   place ([`Effect::PlayClip`](crate::Effect::PlayClip)), and then plays the session's item again from there, a
//!   live stream from its start. The output that reports the session stopped because the clip replaced it has not
//!   ended the session. A restore that the output does not make audible within
//!   [`STARTING_TIMEOUT`](crate::STARTING_TIMEOUT) is tried once more, and then given up: the session is left paused
//!   where it was, and going on plays it again from there.
//! - **`when-silent`**: the clip plays as a request while nothing of Jukelet's plays. A paused session that the clip
//!   replaces on the output stays paused, and going on plays it again from where it was.
//!
//! While an announcement plays over a session, or until the session is restored, the session is
//! [`Interrupted`](crate::SessionState::Interrupted): not a takeover, progress goes on, and its tiles show it as
//! playing. A press that plays something else, or stops, ends the interruption: what was recorded is not restored. A
//! press on play and pause meanwhile is refused.

use crate::SurfaceId;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;
use jukelet_domain::id::ConfigKey;
use jukelet_domain::playback::{Form, NotPlayable};

/// How long a clip may be heard before the core takes it as over: an output that never says that a clip ended must not
/// keep the next announcements and the restore waiting. Announcements are short; a minute is far beyond any.
pub const HEARD_AT_MOST: Duration = Duration::from_secs(60);

/// How many times the core plays an interrupted session again before it leaves it paused (ADR 0021: retried once).
pub const RESTORE_TRIES: u8 = 2;

/// The ways an output can make an announcement heard, as it declares them (contract 0.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Strategies {
    pub native_overlay: bool,
    pub duck: bool,
    pub pause_resume: bool,
    pub when_silent: bool,
}

impl Strategies {
    /// Whether the output declares `strategy`.
    pub fn has(self, strategy: Strategy) -> bool {
        match strategy {
            Strategy::NativeOverlay => self.native_overlay,
            Strategy::Duck => self.duck,
            Strategy::PauseResume => self.pause_resume,
            Strategy::WhenSilent => self.when_silent,
        }
    }
}

/// A way to make an announcement heard (ADR 0021).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Strategy {
    /// The output mixes the clip over what it plays, or lowers it, and restores it by itself.
    NativeOverlay,
    /// The output lowers what it plays, plays the clip on a second channel, and restores the volume.
    Duck,
    /// The core ends what plays, plays the clip, and plays the item again from where it was.
    PauseResume,
    /// The clip plays only while nothing plays.
    WhenSilent,
}

impl Strategy {
    /// The order in which the core tries them.
    pub const ORDER: [Strategy; 4] = [
        Strategy::NativeOverlay,
        Strategy::Duck,
        Strategy::PauseResume,
        Strategy::WhenSilent,
    ];

    /// Whether the output plays the clip over what it plays, by itself.
    pub fn overlays(self) -> bool {
        matches!(self, Strategy::NativeOverlay | Strategy::Duck)
    }
}

/// The sound of an announcement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clip {
    /// The forms the clip can be had in, in order of preference, resolved against the output as an item's are.
    pub forms: Vec<Form>,
    /// What it says, for an output that shows what it plays and for the log.
    pub title: String,
}

/// An announcement asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub output: ConfigKey,
    pub clip: Clip,
    /// What it is, such as `now-playing`: a newer request of a kind replaces one of it that waits.
    pub kind: String,
    /// Higher goes first.
    pub priority: u8,
    /// How long it may wait for the output, in milliseconds, before it is dropped.
    pub within_ms: u64,
    /// The surface whose press asked for it, which says so when it is not spoken.
    pub surface: Option<SurfaceId>,
}

/// Why an announcement was not spoken ("cannot speak now", F-RULE-5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unspoken {
    /// The output is not there.
    OutputUnavailable,
    /// The output plays none of the clip's forms.
    NotPlayable(NotPlayable),
    /// The output declares no strategy that what it plays allows.
    NoStrategy,
    /// It waited longer than it may.
    TooLate,
    /// A newer request of its kind took its place while it waited.
    Replaced,
    /// The output did not make it heard.
    NotHeard,
    /// The profile it was said to has no voice, nor has the household, and its text no recording (F-ACT-11).
    NoVoice,
    /// Its sound could not be made, and why, as the host said it.
    NotMade(String),
}
