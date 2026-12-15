//! Profiles: who listens on the station (ADR 0013).
//!
//! A station has the profiles that can be chosen on it (F-PRF-9) and one of them active (F-PRF-5). It starts with its
//! default profile, and the active one decides the home screen of its surfaces and the ceiling of its volume keys.
//! Switching to another profile is a new listener at the station: every surface goes to the first page of that
//! profile's home screen, and forgets where it was before, so that nobody walks back into another listener's screens.
//! Surfaces that left are remembered at that home too.
//!
//! A profile may be switched to with a key of the profile (`profile.switch`) or through the API. While a profile other
//! than the default is active, the station goes back to its default when nobody has touched any of its surfaces for as
//! long as the profile's `return` says (F-PRF-8, F-PRF-12); a public profile without one stays, and may stay while its
//! own session plays.
//!
//! A private profile (F-PRF-3, ADR 0013) is no station's to offer: only a client of the API with the grant makes it
//! active, never a device or a rule. It always returns, after [`PRIVATE_RETURN_AFTER`] unless it says another time, and
//! does not stay while its session plays, so that a listener who comes after its user does not keep a station without
//! limits. A device switches the station away from it only if the profile allows it.
//!
//! A profile sees the screens of the library attached to it, or all of them, without the placements it hides on them,
//! and with the slots of its layout template on those that have no template of their own (F-SCR-1, F-SCR-3,
//! ADR 0011): [`ProfileScreens`].

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, Slug};
use jukelet_domain::screen::{Placement, Screen, Slot, Target};
use jukelet_domain::tile::Icon;

/// A listener profile as a station knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub key: ConfigKey,
    /// The name people read on the active-profile widget.
    pub name: String,
    pub icon: Option<Icon>,
    /// The screen the profile starts on, and goes to with "home".
    pub home: ConfigKey,
    /// The highest volume a press on a volume key asks for while the profile is active, in per cent; 100 for none.
    pub volume_ceiling: u8,
    /// After how many seconds without input on a surface of the station the station goes back to its default profile
    /// while this one is active (F-PRF-8, F-PRF-12); nothing for never, except for a private profile, which always
    /// returns ([`Profile::returns_after`]). The default profile itself does not return.
    pub return_after: Option<u32>,
    /// Whether switching to this profile on a device asks for its PIN (F-PRF-4, D26). A switch through the API does
    /// not.
    pub pin: bool,
    /// Whether the station stays in this profile, without counting the time, while the profile's own session on the
    /// station's output starts or plays (F-PRF-12, ADR 0013): the return counts from when it stops or pauses. A private
    /// profile never stays ([`Profile::stays_while_own_session_plays`]).
    pub stays_while_playing: bool,
    /// Whether the profile is private (F-PRF-3): offered on no station, made active only through the API, and named on
    /// no device.
    pub private: bool,
    /// Whether a device may switch the station away from this profile while it is private and active there: to a
    /// profile the station offers, with a key of that profile or its switcher (F-PRF-3). A public profile always lets
    /// it.
    pub switch_back: bool,
    /// Whether the profile may pin what it finds in exploration to a screen of the library (F-EXP-6): a long press on
    /// an item's tile there opens the item's menu for it.
    pub pin_items: bool,
    /// What of the library the profile sees.
    pub screens: ProfileScreens,
    /// The language of the profile, as a language tag (`pl`), or the household's where the profile has none of its
    /// own; none where neither has one. Its alphabet is what a search by letters shows (F-EXP-4, D119).
    pub language: Option<String>,
    /// The voice the profile is spoken to in, by its key in the configuration's voices, or the household's where the
    /// profile has none of its own; none where neither has one, and the node does not speak to it (F-ACT-11).
    pub voice: Option<ConfigKey>,
    /// Whether the node keeps the profile's history (F-STAT-1, F-STAT-6): where the household's switch and the
    /// profile's are both on. Without it nothing of the profile's listening is recorded; its progress and the counters
    /// of its limits are kept all the same (C-06).
    pub history: bool,
    /// Whether the node also records the profile's interactions for its statistics (F-STAT-2): never without
    /// [`history`](Self::history), and otherwise where the household's switch of statistics and the profile's are
    /// both on.
    pub statistics: bool,
}

/// What of the library of screens a profile sees (F-SCR-1, F-SCR-3): the screens attached to it, the placements it
/// hides on them, and its layout template's slots where it has one. The default sees the library as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileScreens {
    /// The screens attached to the profile; nothing for every screen of the library. A screen that is not attached
    /// is hidden for the profile, and so is every placement that opens it.
    pub attached: Option<BTreeSet<ConfigKey>>,
    /// The placements the profile hides, by screen.
    pub hidden: BTreeMap<ConfigKey, BTreeSet<Slug>>,
    /// The slots of the profile's layout template, by screen, for the screens that have no template of their own and
    /// so take the profile's: without the slots each screen drops. A screen that is not here has the slots the
    /// library gives it.
    pub slotted: BTreeMap<ConfigKey, Vec<Slot>>,
    /// The slots of the profile's layout template for the screens the node makes, as its PIN's digits; nothing for
    /// the household's.
    pub slots: Option<Vec<Slot>>,
}

impl ProfileScreens {
    /// Whether the profile sees the screen `key`, if the library has it.
    pub fn sees(&self, key: &ConfigKey) -> bool {
        (self.attached.as_ref()).is_none_or(|attached| attached.contains(key))
    }

    /// The screens of the library as the profile sees them: those attached to it, with the slots of its template,
    /// and without the placements it hides, those that open a screen it does not see, and those `hidden` names.
    pub fn of(
        &self,
        library: &BTreeMap<ConfigKey, Screen>,
        hidden: impl Fn(&ConfigKey, &Placement) -> bool,
    ) -> BTreeMap<ConfigKey, Screen> {
        (library.iter())
            .filter(|(key, _)| self.sees(key))
            .map(|(key, screen)| {
                let screen = match self.slotted.get(key) {
                    Some(slots) => screen.clone().with_slots(slots.iter().cloned()),
                    None => screen.clone(),
                };
                let own = self.hidden.get(key);
                let left_out = |placement: &Placement| {
                    own.is_some_and(|own| own.contains(&placement.key))
                        || matches!(&placement.target, Some(Target::Screen(to)) if !self.sees(to))
                        || hidden(key, placement)
                };
                let any = (screen.placements().iter()).any(&left_out);
                let shown = match any {
                    true => screen.without(left_out),
                    false => screen,
                };
                (key.clone(), shown)
            })
            .collect()
    }
}

impl Profile {
    /// A profile with this home, no icon and no volume ceiling.
    pub fn new(key: ConfigKey, name: impl Into<String>, home: ConfigKey) -> Self {
        Self {
            key,
            name: name.into(),
            icon: None,
            home,
            volume_ceiling: crate::LOUDEST,
            return_after: None,
            pin: false,
            stays_while_playing: false,
            private: false,
            switch_back: false,
            pin_items: false,
            screens: ProfileScreens::default(),
            language: None,
            voice: None,
            history: false,
            statistics: false,
        }
    }

    pub fn with_icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn with_volume_ceiling(mut self, percent: u8) -> Self {
        self.volume_ceiling = percent;
        self
    }

    /// A profile that the station leaves for its default after this many seconds without input.
    pub fn returning_after(mut self, seconds: u32) -> Self {
        self.return_after = Some(seconds);
        self
    }

    /// A profile that may pin what it finds in exploration.
    pub fn pinning_items(mut self) -> Self {
        self.pin_items = true;
        self
    }

    /// A profile that asks for its PIN when it is chosen on a device.
    pub fn with_pin(mut self) -> Self {
        self.pin = true;
        self
    }

    /// A profile that the station does not leave while the profile's own session starts or plays.
    pub fn staying_while_playing(mut self) -> Self {
        self.stays_while_playing = true;
        self
    }

    /// Keeps the profile's history, and with `statistics` its interactions as well.
    pub fn keeping_history(mut self, statistics: bool) -> Self {
        self.history = true;
        self.statistics = statistics;
        self
    }

    /// A private profile (F-PRF-3).
    pub fn kept_private(mut self) -> Self {
        self.private = true;
        self
    }

    /// A private profile that lets a device switch the station away from it (F-PRF-3).
    pub fn switching_back(mut self) -> Self {
        self.switch_back = true;
        self
    }

    /// After how many seconds without input on a surface of the station the station goes back from this profile to its
    /// default (F-PRF-8): `return_after`, and for a private profile that names no time [`PRIVATE_RETURN_AFTER`], as the
    /// return cannot be switched off for one.
    pub fn returns_after(&self) -> Option<u32> {
        match self.private {
            true => Some(self.return_after.unwrap_or(PRIVATE_RETURN_AFTER)),
            false => self.return_after,
        }
    }

    /// Whether the station stays in this profile while the profile's own session starts or plays (F-PRF-12): never for
    /// a private profile, which always returns.
    pub fn stays_while_own_session_plays(&self) -> bool {
        self.stays_while_playing && !self.private
    }

    /// Whether a device may switch the station away from this profile while it is active there (F-PRF-3): always from
    /// a public profile, and from a private one only if it allows it.
    pub fn lets_devices_switch(&self) -> bool {
        !self.private || self.switch_back
    }

    /// A profile that sees the library as `screens` says.
    pub fn with_screens(mut self, screens: ProfileScreens) -> Self {
        self.screens = screens;
        self
    }

    /// The household's profile as the core makes it where the household has none of its own (F-SES-9, ADR 0014): the
    /// owner of what plays when nobody names a profile for it. Its key is [`HOUSEHOLD`]. It sees no screen and has no
    /// volume ceiling, as no station offers it and no rule is written for it; it is never active on a station, so its
    /// home is never shown. It keeps no history and no statistics.
    pub fn household() -> Self {
        let key = household_key();
        Profile::new(key.clone(), "Household", key).with_screens(ProfileScreens {
            attached: Some(BTreeSet::new()),
            ..ProfileScreens::default()
        })
    }
}

/// After how many seconds without input a station goes back from a private profile that names no time of its own: half
/// an hour, as F-PRF-8 and scenario S-17 give it.
pub const PRIVATE_RETURN_AFTER: u32 = 30 * 60;

/// What answers and devices say in place of a private profile they do not name (F-PRF-3, C-04): the key of none of the
/// household's profiles, which the configuration refuses, so that the word never stands for a profile it could name.
pub const PRIVATE: &str = "private";

/// The keys no profile has, as JSON Schema's `pattern` writes them: [`PRIVATE`], and `private-` with a number after
/// it, as `private-2`, which stand for several private profiles where an answer lists them under their keys.
pub const STAND_IN_PATTERN: &str = "^private(-[0-9]+)?$";

/// Whether `key` is one of the keys no profile has ([`STAND_IN_PATTERN`]): what answers say in place of a private
/// profile's key.
pub fn stands_in(key: &str) -> bool {
    key == PRIVATE
        || key.strip_prefix("private-").is_some_and(|number| {
            !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit())
        })
}

/// The key of the household's profile where the household names none: a profile of the household's own so keyed is
/// it, as its key says, and without one the core makes it ([`Profile::household`]). The two share whatever the node
/// keeps by the key, as progress and favourites.
pub const HOUSEHOLD: &str = "household";

/// [`HOUSEHOLD`] as a key.
pub fn household_key() -> ConfigKey {
    ConfigKey::local(HOUSEHOLD.parse().expect("the household's key is a slug"))
}

/// The profiles of a station: those that can be chosen on it, in the order the configuration lists them, and the one
/// it starts with. The default profile is among the selectable ones; [`Profiles::new`] sees to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profiles {
    selectable: Vec<Profile>,
    default: usize,
    lockout: Lockout,
}

/// How many digits a PIN has. The screen of its digits takes it at the last one, so that a surface of six keys
/// needs no key to confirm it.
pub const PIN_DIGITS: usize = 4;

/// How many wrong PINs in a row lock the station's switching to profiles with a PIN, and for how long (F-PRF-10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lockout {
    /// Wrong PINs in a row, at least 1.
    pub failures: u32,
    /// How long the switching stays locked, in seconds.
    pub seconds: u32,
}

impl Default for Lockout {
    /// Three wrong PINs lock for five minutes: enough for a user who mistypes, too few to guess one of 10 000.
    fn default() -> Self {
        Self {
            failures: 3,
            seconds: 300,
        }
    }
}

impl Profiles {
    /// A station on which only this profile can be chosen.
    pub fn one(profile: Profile) -> Self {
        Self {
            selectable: vec![profile],
            default: 0,
            lockout: Lockout::default(),
        }
    }

    /// These selectable profiles, with the one whose key is `default` as the default. Nothing if `default` is not
    /// among them, or if two have the same key.
    pub fn new(selectable: Vec<Profile>, default: &ConfigKey) -> Option<Self> {
        let default = selectable
            .iter()
            .position(|profile| profile.key == *default)?;
        let distinct = (selectable.iter().enumerate()).all(|(at, profile)| {
            !selectable[..at]
                .iter()
                .any(|before| before.key == profile.key)
        });
        distinct.then_some(Self {
            selectable,
            default,
            lockout: Lockout::default(),
        })
    }

    /// These profiles, with this lockout after wrong PINs.
    pub fn with_lockout(mut self, lockout: Lockout) -> Self {
        self.lockout = lockout;
        self
    }

    /// How wrong PINs lock the switching on the station.
    pub fn lockout(&self) -> Lockout {
        self.lockout
    }

    pub fn selectable(&self) -> &[Profile] {
        &self.selectable
    }

    pub fn default_profile(&self) -> &Profile {
        &self.selectable[self.default]
    }

    pub fn get(&self, key: &ConfigKey) -> Option<&Profile> {
        self.selectable.iter().find(|profile| profile.key == *key)
    }
}
