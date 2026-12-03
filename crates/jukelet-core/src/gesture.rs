//! Gestures (F-ACT-7): a press, a long press and a double press, formed from the moments a key goes down and comes up
//! and from the time that passes, which the core is told of (D27, D57 to D60).
//!
//! A key held for [`Timings::long_press_ms`] is a long press. If the key binds a long press, it acts while the key is
//! still held; otherwise the release does what `core.gesture.long-press` says. A key that binds a double press waits,
//! after its release, for [`Timings::double_press_ms`]: a second press within that window is a double press, which
//! acts at once, and a window that passes without one is a press. Only such a key waits; every other key acts on its
//! release, so that the press-feedback budget holds for them. A waiting key is drawn as pressed meanwhile (D58).
//!
//! A release of a key whose press the core did not see, as of a device that reports releases only, is a press.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::ops::RangeInclusive;

/// How a key was pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Gesture {
    /// Pressed and released before a long press, and not followed by a second press where a key binds a double one.
    #[default]
    Press,
    /// Held for the household's time of a long press.
    LongPress,
    /// Pressed twice within the household's window, on a key that binds a double press.
    DoublePress,
}

/// How long a key is held before its press is a long one, by default (D27).
pub const LONG_PRESS_MS: u32 = 600;
/// How soon a second press must follow the first to make a double press, by default (D27).
pub const DOUBLE_PRESS_MS: u32 = 300;
/// The times of a long press a household may set, in milliseconds (D59).
pub const LONG_PRESS_RANGE: RangeInclusive<u32> = 300..=2000;
/// The windows of a double press a household may set, in milliseconds (D59).
pub const DOUBLE_PRESS_RANGE: RangeInclusive<u32> = 150..=600;

/// The household's times of the gestures (`household.gestures`, D59).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Timings {
    /// How long a key is held before its press is a long one.
    pub long_press_ms: u32,
    /// How soon after a release a second press makes a double press.
    pub double_press_ms: u32,
}

impl Default for Timings {
    fn default() -> Self {
        Self {
            long_press_ms: LONG_PRESS_MS,
            double_press_ms: DOUBLE_PRESS_MS,
        }
    }
}

/// Which gestures a key has actions of its own for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Binds {
    pub(crate) long_press: bool,
    pub(crate) double_press: bool,
}

/// What came of a key going down or up, or of time passing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Formed {
    /// The key acts as this gesture says.
    Act { key: usize, gesture: Gesture },
    /// The key was released and waits for a second press; it is drawn as pressed meanwhile.
    Waits { key: usize },
}

/// A key that is down.
#[derive(Debug, Clone, Copy)]
struct Held {
    /// How long it has been down, as far as the core was told.
    for_ms: u32,
    /// What the key binds, as it was when the key went down.
    binds: Binds,
    /// Nothing more comes of this press: it woke the surface, it was the second of a double press, or its long press
    /// acted while it was held.
    spent: bool,
}

/// A key released that waits for a second press.
#[derive(Debug, Clone, Copy)]
struct Waiting {
    key: usize,
    for_ms: u32,
}

/// What the keys of one surface are doing.
#[derive(Debug, Clone, Default)]
pub(crate) struct Keys {
    held: BTreeMap<usize, Held>,
    waiting: Option<Waiting>,
}

impl Keys {
    /// The key went down, and the press only woke the surface: its release does nothing.
    pub(crate) fn woke(&mut self, key: usize) {
        self.held.insert(
            key,
            Held {
                for_ms: 0,
                binds: Binds::default(),
                spent: true,
            },
        );
    }

    /// The key went down; `binds` says which gestures it has actions of its own for. A key that waits for a second
    /// press and goes down again makes a double press; a press on another key ends the wait as a press first.
    pub(crate) fn down(&mut self, key: usize, binds: Binds) -> Vec<Formed> {
        let mut formed = Vec::new();
        if let Some(waiting) = self.waiting.take() {
            if waiting.key == key {
                self.held.insert(
                    key,
                    Held {
                        for_ms: 0,
                        binds,
                        spent: true,
                    },
                );
                return alloc::vec![Formed::Act {
                    key,
                    gesture: Gesture::DoublePress,
                }];
            }
            formed.push(Formed::Act {
                key: waiting.key,
                gesture: Gesture::Press,
            });
        }
        self.held.insert(
            key,
            Held {
                for_ms: 0,
                binds,
                spent: false,
            },
        );
        formed
    }

    /// The key came up. `binds` is what it binds now, for a key whose press the core did not see.
    pub(crate) fn up(&mut self, key: usize, binds: Binds, timings: Timings) -> Vec<Formed> {
        let held = self.held.remove(&key).unwrap_or(Held {
            for_ms: 0,
            binds,
            spent: false,
        });
        if held.spent {
            return Vec::new();
        }
        let gesture = match held.for_ms >= timings.long_press_ms {
            true => Gesture::LongPress,
            false if held.binds.double_press => {
                // A press on another key that waits ended its wait when this one went down.
                self.waiting = Some(Waiting { key, for_ms: 0 });
                return alloc::vec![Formed::Waits { key }];
            }
            false => Gesture::Press,
        };
        alloc::vec![Formed::Act { key, gesture }]
    }

    /// Time went by: a key that binds a long press and is held long enough acts, and a wait for a second press that
    /// is over makes a press.
    pub(crate) fn time_passed(&mut self, millis: u32, timings: Timings) -> Vec<Formed> {
        let mut formed = Vec::new();
        for (&key, held) in self.held.iter_mut().filter(|(_, held)| !held.spent) {
            held.for_ms = held.for_ms.saturating_add(millis);
            if held.binds.long_press && held.for_ms >= timings.long_press_ms {
                held.spent = true;
                formed.push(Formed::Act {
                    key,
                    gesture: Gesture::LongPress,
                });
            }
        }
        if let Some(waiting) = &mut self.waiting {
            waiting.for_ms = waiting.for_ms.saturating_add(millis);
            if waiting.for_ms >= timings.double_press_ms {
                let key = waiting.key;
                self.waiting = None;
                formed.push(Formed::Act {
                    key,
                    gesture: Gesture::Press,
                });
            }
        }
        formed
    }

    /// Forgets a key that waits for a second press, as when the surface's screen changed under it: its first press is
    /// not done. Says which key it was.
    pub(crate) fn forget_waiting(&mut self) -> Option<usize> {
        self.waiting.take().map(|waiting| waiting.key)
    }

    /// Whether the key is down, as far as the core saw it go down.
    pub(crate) fn holds(&self, key: usize) -> bool {
        self.held.contains_key(&key)
    }

    /// The key that waits for a second press, if one does.
    pub(crate) fn waiting(&self) -> Option<usize> {
        self.waiting.map(|waiting| waiting.key)
    }

    /// Whether anything here depends on time going by: a key that is down and may become a long press, or a key that
    /// waits for a second press.
    pub(crate) fn waits(&self) -> bool {
        self.waiting.is_some() || self.held.values().any(|held| !held.spent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Binds = Binds {
        long_press: false,
        double_press: false,
    };

    fn binds(long_press: bool, double_press: bool) -> Binds {
        Binds {
            long_press,
            double_press,
        }
    }

    fn act(key: usize, gesture: Gesture) -> Vec<Formed> {
        alloc::vec![Formed::Act { key, gesture }]
    }

    #[test]
    fn a_key_without_gestures_of_its_own_acts_on_its_release() {
        let mut keys = Keys::default();
        let timings = Timings::default();
        assert!(keys.down(3, NONE).is_empty());
        assert!(keys.time_passed(599, timings).is_empty());
        assert_eq!(keys.up(3, NONE, timings), act(3, Gesture::Press));
        assert!(!keys.waits());
    }

    #[test]
    fn a_key_held_long_without_a_long_press_of_its_own_is_a_long_press_on_its_release() {
        let mut keys = Keys::default();
        let timings = Timings::default();
        keys.down(3, NONE);
        assert!(keys.time_passed(600, timings).is_empty());
        assert_eq!(keys.up(3, NONE, timings), act(3, Gesture::LongPress));
    }

    #[test]
    fn a_long_press_of_its_own_acts_while_the_key_is_held_and_its_release_does_nothing() {
        let mut keys = Keys::default();
        let timings = Timings::default();
        keys.down(3, binds(true, false));
        assert!(keys.time_passed(580, timings).is_empty());
        assert_eq!(keys.time_passed(20, timings), act(3, Gesture::LongPress));
        assert!(keys.time_passed(1000, timings).is_empty());
        assert!(keys.up(3, binds(true, false), timings).is_empty());
    }

    #[test]
    fn a_key_with_a_double_press_waits_after_its_release_and_a_second_press_acts_at_once() {
        let mut keys = Keys::default();
        let timings = Timings::default();
        let double = binds(false, true);
        keys.down(3, double);
        assert_eq!(
            keys.up(3, double, timings),
            alloc::vec![Formed::Waits { key: 3 }]
        );
        assert!(keys.waits());
        assert!(keys.time_passed(299, timings).is_empty());
        assert_eq!(keys.down(3, double), act(3, Gesture::DoublePress));
        assert!(keys.up(3, double, timings).is_empty());
        assert!(!keys.waits());
    }

    #[test]
    fn a_window_that_passes_without_a_second_press_makes_a_press() {
        let mut keys = Keys::default();
        let timings = Timings::default();
        let double = binds(false, true);
        keys.down(3, double);
        keys.up(3, double, timings);
        assert_eq!(keys.time_passed(300, timings), act(3, Gesture::Press));
        assert!(!keys.waits());
    }

    #[test]
    fn a_press_on_another_key_ends_the_wait_as_a_press_first() {
        let mut keys = Keys::default();
        let timings = Timings::default();
        let double = binds(false, true);
        keys.down(3, double);
        keys.up(3, double, timings);
        assert_eq!(keys.down(4, NONE), act(3, Gesture::Press));
        assert_eq!(keys.up(4, NONE, timings), act(4, Gesture::Press));
    }

    #[test]
    fn a_release_whose_press_was_not_seen_is_a_press_and_one_that_woke_the_surface_does_nothing() {
        let mut keys = Keys::default();
        let timings = Timings::default();
        assert_eq!(keys.up(5, NONE, timings), act(5, Gesture::Press));
        keys.woke(5);
        assert!(!keys.waits());
        assert!(keys.up(5, NONE, timings).is_empty());
    }

    #[test]
    fn the_household_sets_the_times() {
        let mut keys = Keys::default();
        let timings = Timings {
            long_press_ms: 1000,
            double_press_ms: 150,
        };
        keys.down(1, binds(true, true));
        assert!(keys.time_passed(999, timings).is_empty());
        assert_eq!(keys.time_passed(1, timings), act(1, Gesture::LongPress));
        keys.up(1, binds(true, true), timings);
        keys.down(1, binds(true, true));
        assert_eq!(
            keys.up(1, binds(true, true), timings),
            alloc::vec![Formed::Waits { key: 1 }]
        );
        assert_eq!(keys.time_passed(150, timings), act(1, Gesture::Press));
    }
}
