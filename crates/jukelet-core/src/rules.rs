//! Rules (ADR 0009, row B1 of 0.3): standing restrictions, checked in the command gate.
//!
//! A rule has a **scope**, which says whom it binds, an optional **condition**, a tree of `all`, `any` and `not` over
//! typed predicates, and the **restrictions** it sets while the condition holds. Restrictions are computed, not
//! stored: for every command the core asks which restrictions apply to the command's context ([`Facts`]) and checks
//! the command against them. When several apply, the strictest value wins per key, and the answer names the rule,
//! which is what the feedback, the log and the API's `rules.explain` use.
//!
//! The keys built here are `play: deny` with an item filter (D95) and `volume.max`. A rule may keep a counter
//! ([`crate::counter`], row B3), which conditions read. Triggers and one-off actions come with row B2, templates with
//! B4 and modes with B5.
//!
//! Who is bound (ADR 0009): a rule of a profile binds the commands of a station while the profile is the one acting
//! there; a rule of a station binds the commands of its surfaces; a rule of an output binds every command that
//! targets the output, whoever issues it; a rule of the household binds all.
//!
//! Time of day comes from the time service, also when the time is uncertain (ADR 0018): the uncertain time is the
//! last known one moved on by running time, so a restriction that held at the last known time holds until running
//! time leaves its window. Before the node has read any clock, a condition on the time of day does not hold (D98).

use crate::counter::{Counter, Today};
use alloc::boxed::Box;
use alloc::collections::BTreeSet;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use jukelet_domain::item::ItemType;

/// The minutes of a day.
pub const DAY_MINUTES: u16 = 24 * 60;

/// The rules of the household, in the order of their keys: the first of several that are equally strict is named.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rules {
    rules: Vec<Rule>,
}

/// One rule, as the configuration sets it up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub key: ConfigKey,
    pub scope: Scope,
    /// What must hold for the restrictions to apply; nothing for always.
    pub condition: Option<Condition>,
    /// At least one.
    pub restrictions: Vec<Restriction>,
    /// The counter the rule keeps, which any rule's conditions may read.
    pub counter: Option<Counter>,
}

impl Rule {
    /// Whether the rule may bind `profile`: it binds the household, a station or an output, or that profile.
    pub fn may_bind(&self, profile: &ConfigKey) -> bool {
        !matches!(&self.scope, Scope::Profile(bound) if bound != profile)
    }
}

/// Whom a rule binds (ADR 0009, F-SES-3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// Every command.
    Household,
    /// The commands of a station while this profile acts there: it is the station's active profile, or the owner of
    /// the session whose queue goes on by itself.
    Profile(ConfigKey),
    /// The commands of the station's surfaces.
    Station(ConfigKey),
    /// The commands that target the output, whoever issues them.
    Output(ConfigKey),
}

/// A condition: a tree of `all`, `any` and `not` over predicates, each a pure function of the context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Condition {
    /// Every one holds; true for none.
    All(Vec<Condition>),
    /// At least one holds; false for none.
    Any(Vec<Condition>),
    Not(Box<Condition>),
    /// The household's time of day is from `from` up to `to`, in minutes after midnight; a window whose end is
    /// earlier than its start runs over midnight. `from` and `to` differ.
    TimeBetween {
        from: u16,
        to: u16,
    },
    /// The profile that acts has played at least this many items today of the counter (D106).
    CounterAtLeast {
        counter: Slug,
        at_least: u32,
    },
}

/// A restriction a rule sets, and the feedback shown when it bites (F-RULE-5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restriction {
    pub limit: Limit,
    pub feedback: Feedback,
}

/// A restriction key with its value (ADR 0009).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Limit {
    /// `play: deny`: the items the filter selects do not play. Stricter is a deny over none.
    PlayDeny(ItemFilter),
    /// `volume.max`: the ceiling of the volume keys and of `volume.set`, in per cent. Stricter is lower.
    VolumeMax(u8),
}

impl Limit {
    /// The restriction key, as the configuration writes it.
    pub fn key(&self) -> &'static str {
        match self {
            Limit::PlayDeny(_) => "play",
            Limit::VolumeMax(_) => "volume.max",
        }
    }
}

/// Which items a `play: deny` selects (D95): those it names, and every item inside one of them, at any depth, such as
/// the files of a folder of stories, whether its source says it is inside (D99) or the node listed it through it; and
/// those of the types it names. A filter that names neither selects every item.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemFilter {
    pub items: BTreeSet<ItemId>,
    pub types: BTreeSet<ItemType>,
}

impl ItemFilter {
    /// Whether the filter selects `played`.
    pub fn selects(&self, played: &Played<'_>) -> bool {
        if self.items.is_empty() && self.types.is_empty() {
            return true;
        }
        let named = core::iter::once(&played.item)
            .chain(played.ancestors)
            .chain(played.through)
            .any(|item| self.items.contains(item));
        named || (played.item_type).is_some_and(|kind| self.types.contains(&kind))
    }
}

/// What a restriction shows when it bites (F-RULE-5, D97). A refused key is marked whatever the feedback; the badge
/// names what the panel and the device show beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Feedback {
    pub badge: FeedbackBadge,
}

/// The badge of a restriction's feedback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FeedbackBadge {
    /// A limit is reached: 🌙, as the PoC's closed category.
    Limit,
    /// Locked: 🔒.
    Lock,
    /// At the volume's ceiling: "max".
    Max,
}

impl FeedbackBadge {
    pub const ALL: [FeedbackBadge; 3] = [
        FeedbackBadge::Limit,
        FeedbackBadge::Lock,
        FeedbackBadge::Max,
    ];

    /// The badge as the configuration writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            FeedbackBadge::Limit => "limit",
            FeedbackBadge::Lock => "lock",
            FeedbackBadge::Max => "max",
        }
    }
}

impl Feedback {
    /// The feedback of a restriction that names none: a lock for `play: deny`, "max" for `volume.max`.
    pub fn default_for(limit: &Limit) -> Self {
        let badge = match limit {
            Limit::PlayDeny(_) => FeedbackBadge::Lock,
            Limit::VolumeMax(_) => FeedbackBadge::Max,
        };
        Feedback { badge }
    }
}

/// The context of a command, which rules are checked against.
#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    /// The profile that acts.
    pub profile: &'a ConfigKey,
    /// The station the command comes from.
    pub station: &'a ConfigKey,
    /// The output it targets.
    pub output: &'a ConfigKey,
    /// The household's time of day in minutes after midnight, as the time service reports it; nothing before the node
    /// has read a clock.
    pub minute: Option<u16>,
    /// The counts of the household date.
    pub counts: Today<'a>,
}

/// An item a command would play.
#[derive(Debug, Clone, Copy)]
pub struct Played<'a> {
    pub item: ItemId,
    pub item_type: Option<ItemType>,
    /// The containers its source keeps it in, the nearest first (D99).
    pub ancestors: &'a [ItemId],
    /// The containers the node listed it through, the nearest first.
    pub through: &'a [ItemId],
}

/// The rule that refuses a command, and its feedback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Denial {
    pub rule: ConfigKey,
    pub feedback: Feedback,
}

/// The volume ceiling rules set, and the rule that sets it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ceiling {
    pub percent: u8,
    pub rule: ConfigKey,
    pub feedback: Feedback,
}

impl Scope {
    fn binds(&self, facts: &Facts<'_>) -> bool {
        match self {
            Scope::Household => true,
            Scope::Profile(profile) => profile == facts.profile,
            Scope::Station(station) => station == facts.station,
            Scope::Output(output) => output == facts.output,
        }
    }
}

impl Condition {
    /// Whether the condition holds in the context.
    pub fn holds(&self, facts: &Facts<'_>) -> bool {
        match self {
            Condition::All(all) => all.iter().all(|condition| condition.holds(facts)),
            Condition::Any(any) => any.iter().any(|condition| condition.holds(facts)),
            Condition::Not(condition) => !condition.holds(facts),
            Condition::TimeBetween { from, to } => {
                facts.minute.is_some_and(|minute| match from < to {
                    true => *from <= minute && minute < *to,
                    false => minute >= *from || minute < *to,
                })
            }
            Condition::CounterAtLeast { counter, at_least } => {
                facts.counts.count(facts.profile, counter) >= *at_least
            }
        }
    }
}

impl Rules {
    /// The rules, which the configuration's validation gives in the order of their keys.
    pub fn new(rules: Vec<Rule>) -> Self {
        Self { rules }
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Rule> {
        self.rules.iter()
    }

    /// The restrictions that apply in the context, with their rules, in the order of the rules' keys: those of the
    /// rules that bind it and whose conditions hold.
    pub fn applying<'a>(
        &'a self,
        facts: &'a Facts<'a>,
    ) -> impl Iterator<Item = (&'a Rule, &'a Restriction)> + 'a {
        (self.rules.iter())
            .filter(move |rule| rule.scope.binds(facts))
            .filter(move |rule| {
                (rule.condition.as_ref()).is_none_or(|condition| condition.holds(facts))
            })
            .flat_map(|rule| {
                rule.restrictions
                    .iter()
                    .map(move |restriction| (rule, restriction))
            })
    }

    /// The counts that the conditions of the rules that may bind `profile` compare `counter` with (`at-least`), lowest
    /// first, each once.
    pub fn limits(&self, counter: &Slug, profile: &ConfigKey) -> Vec<u32> {
        fn walk(condition: &Condition, counter: &Slug, found: &mut BTreeSet<u32>) {
            match condition {
                Condition::All(all) | Condition::Any(all) => all
                    .iter()
                    .for_each(|condition| walk(condition, counter, found)),
                Condition::Not(condition) => walk(condition, counter, found),
                Condition::CounterAtLeast {
                    counter: named,
                    at_least,
                } if named == counter => {
                    found.insert(*at_least);
                }
                Condition::CounterAtLeast { .. } | Condition::TimeBetween { .. } => {}
            }
        }
        let mut found = BTreeSet::new();
        let conditions = (self.rules.iter())
            .filter(|rule| rule.may_bind(profile))
            .filter_map(|rule| rule.condition.as_ref());
        for condition in conditions {
            walk(condition, counter, &mut found);
        }
        found.into_iter().collect()
    }

    /// The rule that refuses to play `played` in the context: the first that denies it, if any does.
    pub fn denial(&self, facts: &Facts<'_>, played: &Played<'_>) -> Option<Denial> {
        self.applying(facts)
            .find_map(|(rule, restriction)| match &restriction.limit {
                Limit::PlayDeny(filter) if filter.selects(played) => Some(Denial {
                    rule: rule.key.clone(),
                    feedback: restriction.feedback,
                }),
                _ => None,
            })
    }

    /// The lowest `volume.max` that applies in the context, and the first rule that sets it.
    pub fn ceiling(&self, facts: &Facts<'_>) -> Option<Ceiling> {
        let mut lowest: Option<Ceiling> = None;
        for (rule, restriction) in self.applying(facts) {
            if let Limit::VolumeMax(percent) = restriction.limit
                && lowest
                    .as_ref()
                    .is_none_or(|lowest| percent < lowest.percent)
            {
                lowest = Some(Ceiling {
                    percent,
                    rule: rule.key.clone(),
                    feedback: restriction.feedback,
                });
            }
        }
        lowest
    }
}

/// What the rules say in a context (D96): what the API's `rules.explain` answers, and a simulation will (F-RULE-6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Explanation {
    /// The household's time of day the conditions were evaluated at, in minutes after midnight; nothing before the node
    /// has read a clock.
    pub minute: Option<u16>,
    /// Every restriction that applies, with its rule's key, in the order of the rules' keys.
    pub applying: Vec<(ConfigKey, Restriction)>,
    /// The ceiling of the volume keys: the profile's, or the lowest `volume.max` that applies where that is lower, with
    /// its rule.
    pub ceiling: u8,
    pub ceiling_rule: Option<ConfigKey>,
    /// For an item asked about, the rule that denies it, if one does.
    pub denial: Option<Denial>,
}

/// The household's time of day, in minutes after midnight, of a time in milliseconds since 1970 in UTC with the zone's
/// offset in seconds.
pub fn minute_of_day(unix_ms: u64, offset_s: i32) -> u16 {
    let seconds = (unix_ms / 1000) as i64 + i64::from(offset_s);
    (seconds.rem_euclid(86_400) / 60) as u16
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn key(text: &str) -> ConfigKey {
        text.parse().unwrap()
    }

    fn facts<'a>(
        profile: &'a ConfigKey,
        station: &'a ConfigKey,
        output: &'a ConfigKey,
        minute: Option<u16>,
    ) -> Facts<'a> {
        Facts {
            profile,
            station,
            output,
            minute,
            counts: crate::counter::Today::NONE,
        }
    }

    fn ceiling(rule: &str, scope: Scope, condition: Option<Condition>, percent: u8) -> Rule {
        Rule {
            key: key(rule),
            scope,
            condition,
            restrictions: vec![Restriction {
                limit: Limit::VolumeMax(percent),
                feedback: Feedback {
                    badge: FeedbackBadge::Max,
                },
            }],
            counter: None,
        }
    }

    #[test]
    fn a_window_over_midnight_holds_on_both_sides_of_it() {
        let window = Condition::TimeBetween {
            from: 20 * 60,
            to: 7 * 60,
        };
        let (mia, station, output) = (key("mia"), key("room"), key("speaker"));
        let at = |minute| window.holds(&facts(&mia, &station, &output, minute));
        assert!(at(Some(20 * 60)));
        assert!(at(Some(23 * 60 + 59)));
        assert!(at(Some(0)));
        assert!(at(Some(7 * 60 - 1)));
        assert!(!at(Some(7 * 60)));
        assert!(!at(Some(12 * 60)));
        // D98: without any time, a condition on it does not hold.
        assert!(!at(None));
        let day = Condition::TimeBetween {
            from: 7 * 60,
            to: 20 * 60,
        };
        assert!(day.holds(&facts(&mia, &station, &output, Some(7 * 60))));
        assert!(!day.holds(&facts(&mia, &station, &output, Some(20 * 60))));
    }

    #[test]
    fn the_lowest_ceiling_of_the_rules_that_bind_wins_and_the_first_of_equals_is_named() {
        let rules = Rules::new(vec![
            ceiling("a-household", Scope::Household, None, 60),
            ceiling("b-dad", Scope::Profile(key("dad")), None, 10),
            ceiling("c-room", Scope::Output(key("speaker")), None, 30),
            ceiling("d-station", Scope::Station(key("room")), None, 30),
            ceiling(
                "e-not-now",
                Scope::Household,
                Some(Condition::Not(Box::new(Condition::All(vec![])))),
                5,
            ),
        ]);
        let (mia, station, output) = (key("mia"), key("room"), key("speaker"));
        let found = rules
            .ceiling(&facts(&mia, &station, &output, None))
            .unwrap();
        assert_eq!((found.percent, found.rule), (30, key("c-room")));
        let elsewhere = key("kitchen");
        let found = (rules.ceiling(&facts(&mia, &elsewhere, &elsewhere, None))).unwrap();
        assert_eq!((found.percent, found.rule), (60, key("a-household")));
    }

    #[test]
    fn a_filter_selects_its_items_what_was_listed_through_them_and_its_types() {
        let id = |name| ItemId::derive(&"files".parse().unwrap(), name);
        let (folder, story, song) = (id("stories"), id("stories/wolf"), id("songs/one"));
        let filter = ItemFilter {
            items: [folder].into(),
            types: [ItemType::Episode].into(),
        };
        let selects = |filter: &ItemFilter, item, item_type, through: &[ItemId]| {
            filter.selects(&Played {
                item,
                item_type,
                ancestors: &[],
                through,
            })
        };
        assert!(selects(&filter, folder, None, &[]));
        assert!(selects(&filter, story, Some(ItemType::File), &[folder]));
        assert!(selects(&filter, song, Some(ItemType::Episode), &[]));
        assert!(!selects(&filter, song, Some(ItemType::Track), &[story]));
        assert!(selects(&ItemFilter::default(), song, None, &[]));
        // An item its source keeps inside the folder named, which the node never listed through it.
        assert!(filter.selects(&Played {
            item: story,
            item_type: None,
            ancestors: &[folder],
            through: &[],
        }));
    }

    #[test]
    fn the_time_of_day_is_the_households() {
        // 2026-12-03 23:30 UTC is 00:30 in Warsaw (UTC+1).
        let unix_ms = 1_796_340_600_000;
        assert_eq!(minute_of_day(unix_ms, 0), 23 * 60 + 30);
        assert_eq!(minute_of_day(unix_ms, 3600), 30);
        assert_eq!(minute_of_day(unix_ms, -3600 * 5), 18 * 60 + 30);
    }
}
