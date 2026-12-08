//! Gestures (F-ACT-7): a press, a long press and a double press, formed from the moments a key goes down and comes up
//! and from the time that passes, which the core is told of (D27, D57 to D60).
//!
//! A key held for [`Timings::long_press_ms`] is a long press. If the key binds a long press, it acts while the key is
//! still held; otherwise the release does what `core.gesture.long-press` says. A key that binds a double press waits,
//! after its release, for [`Timings::double_press_ms`]: a second press within that window is a double press, which
//! acts at once, and a window that passes without one is a press. Only such a key waits; every other key acts on its
//! release, so that the press-feedback budget holds for them. A waiting key is drawn as pressed meanwhile (D58).
//!
//! A release of a key whose press the core did not see, as of a device that reports releases only, is a press, and a
//! second such release of a key that waits for a second press is its double press.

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

/// How long what a press changed can be undone by "oops", in milliseconds, unless the household says (D71).
pub const OOPS_MS: u32 = 300_000;

/// The times the household may give "oops", in milliseconds: from 30 s to 30 min (D71).
pub const OOPS_RANGE: RangeInclusive<u32> = 30_000..=1_800_000;

/// The household's times of the keys: of the gestures (`household.gestures`, D59) and of "oops"
/// (`household.oops-within`, D71).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Timings {
    /// How long a key is held before its press is a long one.
    pub long_press_ms: u32,
    /// How soon after a release a second press makes a double press.
    pub double_press_ms: u32,
    /// How long after a press "oops" undoes what it changed.
    pub oops_ms: u32,
}

impl Default for Timings {
    fn default() -> Self {
        Self {
            long_press_ms: LONG_PRESS_MS,
            double_press_ms: DOUBLE_PRESS_MS,
            oops_ms: OOPS_MS,
        }
    }
}

/// Which gestures a key has actions of its own for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Binds {
    pub(crate) long_press: bool,
    pub(crate) double_press: bool,
}

/// What came of a key going down or up, or of time passing. `view` is what the surface's keys stood for when the key
/// went down (the navigation's count of changes): the core acts only while they still stand for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Formed {
    /// The key acts as this gesture says.
    Act {
        key: usize,
        gesture: Gesture,
        view: u32,
    },
    /// The key was released and waits for a second press; it is drawn as pressed meanwhile.
    Waits { key: usize, view: u32 },
}

/// A key that is down.
#[derive(Debug, Clone, Copy)]
struct Held {
    /// How long it has been down, as far as the core was told.
    for_ms: u32,
    /// What the key binds, as it was when the key went down.
    binds: Binds,
    /// What the surface's keys stood for when it went down.
    view: u32,
    /// Nothing more comes of this press: it woke the surface, it was the second of a double press, its long press
    /// acted while it was held, or the key stands for something else now.
    spent: bool,
}

/// A key released that waits for a second press.
#[derive(Debug, Clone, Copy)]
struct Waiting {
    key: usize,
    for_ms: u32,
    view: u32,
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
                view: 0,
                spent: true,
            },
        );
    }

    /// The surface's keys stand for something else now (`view` changed): a key that waits for a second press is
    /// forgotten without its press, and the keys that are down do nothing more, since what they stood for is gone.
    /// Returns the keys whose press comes to nothing so, for the log.
    pub(crate) fn settle(&mut self, view: u32) -> Vec<usize> {
        let mut dropped = Vec::new();
        if let Some(waiting) = self.waiting.filter(|waiting| waiting.view != view) {
            self.waiting = None;
            dropped.push(waiting.key);
        }
        for (key, held) in
            (self.held.iter_mut()).filter(|(_, held)| held.view != view && !held.spent)
        {
            held.spent = true;
            dropped.push(*key);
        }
        dropped
    }

    /// The key went down; `binds` says which gestures it has actions of its own for, and `view` what the keys stand
    /// for now. A key that waits for a second press and goes down again makes a double press; a press on another key
    /// ends the wait as a press first.
    pub(crate) fn down(&mut self, key: usize, binds: Binds, view: u32) -> Vec<Formed> {
        // A key reported down again without coming up is still the same press.
        if self.held.contains_key(&key) {
            return Vec::new();
        }
        let mut formed = Vec::new();
        if let Some(waiting) = self.waiting.take() {
            if waiting.key == key {
                self.held.insert(
                    key,
                    Held {
                        for_ms: 0,
                        binds,
                        view,
                        spent: true,
                    },
                );
                return alloc::vec![Formed::Act {
                    key,
                    gesture: Gesture::DoublePress,
                    view: waiting.view,
                }];
            }
            formed.push(waiting.press());
        }
        self.held.insert(
            key,
            Held {
                for_ms: 0,
                binds,
                view,
                spent: false,
            },
        );
        formed
    }

    /// The key came up. `binds` and `view` are what it binds and what the keys stand for now, for a key whose press
    /// the core did not see. A key that waits for a second press acts first, before anything this one does.
    pub(crate) fn up(
        &mut self,
        key: usize,
        binds: Binds,
        view: u32,
        timings: Timings,
    ) -> Vec<Formed> {
        let seen = self.held.remove(&key);
        // On a device that reports releases only, a second release of the key that waits is its double press.
        if seen.is_none()
            && let Some(waiting) = self.waiting.filter(|waiting| waiting.key == key)
        {
            self.waiting = None;
            return alloc::vec![Formed::Act {
                key,
                gesture: Gesture::DoublePress,
                view: waiting.view,
            }];
        }
        let held = seen.unwrap_or(Held {
            for_ms: 0,
            binds,
            view,
            spent: false,
        });
        if held.spent {
            return Vec::new();
        }
        // Another key went down before this one waited and came up after (the keys overlapped).
        let mut formed: Vec<Formed> = self
            .waiting
            .take()
            .map(Waiting::press)
            .into_iter()
            .collect();
        let gesture = match held.for_ms >= timings.long_press_ms {
            true => Gesture::LongPress,
            false if held.binds.double_press => {
                self.waiting = Some(Waiting {
                    key,
                    for_ms: 0,
                    view: held.view,
                });
                formed.push(Formed::Waits {
                    key,
                    view: held.view,
                });
                return formed;
            }
            false => Gesture::Press,
        };
        formed.push(Formed::Act {
            key,
            gesture,
            view: held.view,
        });
        formed
    }

    /// Time went by: a key that binds a long press and is held long enough acts, after a key that waits for a second
    /// press, and a wait for a second press that is over makes a press.
    pub(crate) fn time_passed(&mut self, millis: u32, timings: Timings) -> Vec<Formed> {
        let mut formed = Vec::new();
        if let Some(waiting) = &mut self.waiting {
            waiting.for_ms = waiting.for_ms.saturating_add(millis);
        }
        for (&key, held) in self.held.iter_mut().filter(|(_, held)| !held.spent) {
            held.for_ms = held.for_ms.saturating_add(millis);
            if held.binds.long_press && held.for_ms >= timings.long_press_ms {
                held.spent = true;
                formed.extend(self.waiting.take().map(Waiting::press));
                formed.push(Formed::Act {
                    key,
                    gesture: Gesture::LongPress,
                    view: held.view,
                });
            }
        }
        if self
            .waiting
            .is_some_and(|waiting| waiting.for_ms >= timings.double_press_ms)
        {
            formed.extend(self.waiting.take().map(Waiting::press));
        }
        formed
    }

    /// Ends the wait of a key for a second press, as a press, for a client that chose a key and waited itself.
    pub(crate) fn finish_waiting(&mut self) -> Option<Formed> {
        self.waiting.take().map(Waiting::press)
    }

    /// Whether the key is down, as far as the core saw it go down.
    pub(crate) fn holds(&self, key: usize) -> bool {
        self.held.contains_key(&key)
    }

    /// Whether anything here depends on time going by: a key that is down and may become a long press, or a key that
    /// waits for a second press.
    pub(crate) fn waits(&self) -> bool {
        self.waiting.is_some() || self.held.values().any(|held| !held.spent)
    }
}

impl Waiting {
    /// The press that the wait ends with.
    fn press(self) -> Formed {
        Formed::Act {
            key: self.key,
            gesture: Gesture::Press,
            view: self.view,
        }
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
        alloc::vec![Formed::Act {
            key,
            gesture,
            view: 0
        }]
    }

    fn waits(key: usize) -> Vec<Formed> {
        alloc::vec![Formed::Waits { key, view: 0 }]
    }

    #[test]
    fn a_key_without_gestures_of_its_own_acts_on_its_release() {
        let mut keys = Keys::default();
        let timings = Timings::default();
        assert!(keys.down(3, NONE, 0).is_empty());
        assert!(keys.time_passed(599, timings).is_empty());
        assert_eq!(keys.up(3, NONE, 0, timings), act(3, Gesture::Press));
        assert!(!keys.waits());
    }

    #[test]
    fn a_key_held_long_without_a_long_press_of_its_own_is_a_long_press_on_its_release() {
        let mut keys = Keys::default();
        let timings = Timings::default();
        keys.down(3, NONE, 0);
        assert!(keys.time_passed(600, timings).is_empty());
        assert_eq!(keys.up(3, NONE, 0, timings), act(3, Gesture::LongPress));
    }

    #[test]
    fn a_long_press_of_its_own_acts_while_the_key_is_held_and_its_release_does_nothing() {
        let mut keys = Keys::default();
        let timings = Timings::default();
        keys.down(3, binds(true, false), 0);
        assert!(keys.time_passed(580, timings).is_empty());
        assert_eq!(keys.time_passed(20, timings), act(3, Gesture::LongPress));
        assert!(keys.time_passed(1000, timings).is_empty());
        assert!(keys.up(3, binds(true, false), 0, timings).is_empty());
    }

    #[test]
    fn a_key_with_a_double_press_waits_after_its_release_and_a_second_press_acts_at_once() {
        let mut keys = Keys::default();
        let timings = Timings::default();
        let double = binds(false, true);
        keys.down(3, double, 0);
        assert_eq!(keys.up(3, double, 0, timings), waits(3));
        assert!(keys.waits());
        assert!(keys.time_passed(299, timings).is_empty());
        assert_eq!(keys.down(3, double, 0), act(3, Gesture::DoublePress));
        assert!(keys.up(3, double, 0, timings).is_empty());
        assert!(!keys.waits());
    }

    #[test]
    fn a_window_that_passes_without_a_second_press_makes_a_press() {
        let mut keys = Keys::default();
        let timings = Timings::default();
        let double = binds(false, true);
        keys.down(3, double, 0);
        keys.up(3, double, 0, timings);
        assert_eq!(keys.time_passed(300, timings), act(3, Gesture::Press));
        assert!(!keys.waits());
    }

    #[test]
    fn a_press_on_another_key_ends_the_wait_as_a_press_first() {
        let mut keys = Keys::default();
        let timings = Timings::default();
        let double = binds(false, true);
        keys.down(3, double, 0);
        keys.up(3, double, 0, timings);
        assert_eq!(keys.down(4, NONE, 0), act(3, Gesture::Press));
        assert_eq!(keys.up(4, NONE, 0, timings), act(4, Gesture::Press));
    }

    #[test]
    fn a_release_whose_press_was_not_seen_is_a_press_and_one_that_woke_the_surface_does_nothing() {
        let mut keys = Keys::default();
        let timings = Timings::default();
        assert_eq!(keys.up(5, NONE, 0, timings), act(5, Gesture::Press));
        keys.woke(5);
        assert!(!keys.waits());
        assert!(keys.up(5, NONE, 0, timings).is_empty());
    }

    #[test]
    fn the_household_sets_the_times() {
        let mut keys = Keys::default();
        let timings = Timings {
            long_press_ms: 1000,
            double_press_ms: 150,
            ..Timings::default()
        };
        keys.down(1, binds(true, true), 0);
        assert!(keys.time_passed(999, timings).is_empty());
        assert_eq!(keys.time_passed(1, timings), act(1, Gesture::LongPress));
        keys.up(1, binds(true, true), 0, timings);
        keys.down(1, binds(true, true), 0);
        assert_eq!(keys.up(1, binds(true, true), 0, timings), waits(1));
        assert_eq!(keys.time_passed(150, timings), act(1, Gesture::Press));
    }

    #[test]
    fn a_key_that_waits_acts_before_any_other_key_does() {
        let mut keys = Keys::default();
        let timings = Timings::default();
        let double = binds(false, true);
        keys.down(4, binds(true, false), 0);
        keys.down(3, double, 0);
        keys.up(3, double, 0, timings);
        let mut first = act(3, Gesture::Press);
        first.extend(act(4, Gesture::LongPress));
        assert_eq!(keys.time_passed(600, timings), first);
        assert!(keys.up(4, binds(true, false), 0, timings).is_empty());

        keys.down(5, NONE, 0);
        keys.down(3, double, 0);
        keys.up(3, double, 0, timings);
        let mut first = act(3, Gesture::Press);
        first.extend(act(5, Gesture::Press));
        assert_eq!(keys.up(5, NONE, 0, timings), first);
    }

    #[test]
    fn keys_that_stand_for_something_else_now_do_nothing_more() {
        let mut keys = Keys::default();
        let timings = Timings::default();
        let double = binds(false, true);
        keys.down(3, double, 0);
        keys.up(3, double, 0, timings);
        keys.down(4, binds(true, false), 0);
        keys.settle(1);
        assert!(!keys.waits());
        assert!(keys.time_passed(1000, timings).is_empty());
        assert!(keys.up(4, binds(true, false), 1, timings).is_empty());
        // A press that went down on what the keys stand for now acts.
        keys.down(4, NONE, 1);
        assert_eq!(
            keys.up(4, NONE, 1, timings),
            alloc::vec![Formed::Act {
                key: 4,
                gesture: Gesture::Press,
                view: 1
            }]
        );
    }

    #[test]
    fn releases_alone_make_a_double_press_and_a_repeated_down_is_the_same_press() {
        let mut keys = Keys::default();
        let timings = Timings::default();
        let double = binds(false, true);
        assert_eq!(keys.up(3, double, 0, timings), waits(3));
        assert_eq!(keys.up(3, double, 0, timings), act(3, Gesture::DoublePress));
        assert!(!keys.waits());

        let long = binds(true, false);
        keys.down(4, long, 0);
        assert_eq!(keys.time_passed(600, timings), act(4, Gesture::LongPress));
        assert!(keys.down(4, long, 0).is_empty());
        assert!(keys.time_passed(600, timings).is_empty());
        assert!(keys.up(4, long, 0, timings).is_empty());
    }
}
