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
//! long as the profile's `return` says (F-PRF-8, F-PRF-12); a profile without one stays. Staying while the profile's
//! own session plays needs sessions (row D1), and returning at a set time needs the clock of 0.3. PINs and private
//! profiles come with the further rows of stage A of `docs/plan-0.2.md`.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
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
    /// while this one is active (F-PRF-8, F-PRF-12); nothing for never. The default profile itself does not return.
    pub return_after: Option<u32>,
    /// Whether switching to this profile on a device asks for its PIN (F-PRF-4, D26). A switch through the API does
    /// not.
    pub pin: bool,
    /// Whether the station stays in this profile, without counting the time, while the profile's own session on the
    /// station's output starts or plays (F-PRF-12, ADR 0013): the return counts from when it stops or pauses.
    pub stays_while_playing: bool,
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
    /// Three wrong PINs lock for five minutes: enough for a parent who mistypes, too few to guess one of 10 000.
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
