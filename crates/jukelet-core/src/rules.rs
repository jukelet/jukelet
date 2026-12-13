//! Rules (ADR 0009, row B1 of 0.3): standing restrictions, checked in the command gate.
//!
//! A rule has a **scope**, which says whom it binds, an optional **condition**, a tree of `all`, `any` and `not` over
//! typed predicates, and the **restrictions** it sets while the condition holds. Restrictions are computed, not
//! stored: for every command the core asks which restrictions apply to the command's context ([`Facts`]) and checks
//! the command against them. When several apply, the strictest value wins per key, and the answer names the rule,
//! which is what the feedback, the log and the API's `rules.explain` use.
//!
//! The keys built here are `play: deny` with an item filter (D95), `volume.max`, and `explore: deny` with a filter of
//! nodes (row E5, D123), which is checked when a node of a tree is opened or shown. A rule may keep a counter
//! ([`crate::counter`], row B3), which conditions read. A rule with a **trigger** (`when`) does one-off **actions**
//! instead of restrictions (row B2, D100 to D103): when its trigger fires and its condition holds, its actions run
//! through the command gate as a press does, for the active profile of each station it acts on. Templates came with
//! B4. A mode's own rules (row B5, D157) bind only on a station where the mode is active, as if each had the
//! condition `mode`, and a rule starts and stops a mode with `mode.start` and `mode.stop`.
//!
//! Who is bound (ADR 0009): a rule of a profile binds the commands of a station while the profile is the one acting
//! there; a rule of a station binds the commands of its surfaces; a rule of an output binds every command that
//! targets the output, whoever issues it; a rule of the household binds all. A user of the remote is bound only by
//! the rules of the output and of the household (ADR 0013, F-SES-2): see [`Acting`].
//!
//! Time of day comes from the time service, also when the time is uncertain (ADR 0018): the uncertain time is the
//! last known one moved on by running time, so a restriction that held at the last known time holds until running
//! time leaves its window. Before the node has read any clock, a condition on the time of day does not hold (D98).

use crate::counter::{Counter, Today};
use crate::message::Language;
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use jukelet_domain::item::ItemType;
pub use jukelet_domain::screen::Command;
use jukelet_domain::tree::NodeAt;

use crate::time::Date;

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
    /// What must hold for the restrictions to apply, or for the actions to run when the trigger fires; nothing for
    /// always.
    pub condition: Option<Condition>,
    /// At least one, for a rule without a trigger; none for one with a trigger.
    pub restrictions: Vec<Restriction>,
    /// The counter the rule keeps, which any rule's conditions may read.
    pub counter: Option<Counter>,
    /// What sets the rule's actions off (D100); nothing for a rule of restrictions.
    pub trigger: Option<Trigger>,
    /// What the rule does when its trigger fires, in order, at least one (D101); none for a rule of restrictions.
    pub actions: Vec<Action>,
    /// For a trigger of the time of day: whether it fires while the time is uncertain (`when-uncertain: fire`, D103).
    pub fire_when_uncertain: bool,
    /// For a trigger of the time of day: how late it may still fire, in milliseconds, after a jump of the clock to a
    /// trusted time (`catch-up`, D103); 0 for not at all.
    pub catch_up_ms: u32,
    /// The mode whose own rule this is: it binds only on a station where that mode is active (D157); nothing for a
    /// rule of the household.
    pub mode: Option<ConfigKey>,
}

/// What sets a rule's actions off (D100).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trigger {
    /// `time`: the household's time of day reaches `minute` after midnight, on the days of the week in `days`.
    Time { minute: u16, days: Days },
    /// `inactivity`: nobody pressed a key of a station for this many milliseconds while its output played.
    Inactivity { ms: u32 },
    /// `playback`: an item that the filter selects started, ended or was stopped on an output.
    Playback {
        event: PlaybackEvent,
        filter: ItemFilter,
    },
    /// `press`: a key with this placement of a screen of the configuration was pressed, after the press was handled.
    Press { screen: ConfigKey, placement: Slug },
    /// `profile: switched`: the active profile of a station changed, to `to` if it is given.
    ProfileSwitched { to: Option<ConfigKey> },
    /// `timer`: a timer of this name that a rule started ran out on a station (D102).
    Timer(ConfigKey),
    /// `webhook`: the incoming webhook of this name was called (F-ACT-4, D45).
    Webhook(Slug),
}

/// What happened to an item on an output, for [`Trigger::Playback`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlaybackEvent {
    /// `started`: it was asked to play, by a press, a rule or a queue that goes on by itself.
    Started,
    /// `ended`: it played to its end and the output stopped by itself.
    Ended,
    /// `stopped`: it stopped before its end: Jukelet or someone stopped it, or took the output over.
    Stopped,
}

impl PlaybackEvent {
    pub const ALL: [PlaybackEvent; 3] = [
        PlaybackEvent::Started,
        PlaybackEvent::Ended,
        PlaybackEvent::Stopped,
    ];

    /// The word the configuration writes.
    pub fn as_str(self) -> &'static str {
        match self {
            PlaybackEvent::Started => "started",
            PlaybackEvent::Ended => "ended",
            PlaybackEvent::Stopped => "stopped",
        }
    }
}

/// Days of the week, Monday the first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Days(u8);

impl Days {
    /// The words the configuration writes, Monday first.
    pub const WORDS: [&'static str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

    /// Every day.
    pub const ALL: Days = Days(0b111_1111);

    /// No day, to add days to.
    pub const NONE: Days = Days(0);

    /// These days and the day `index` after Monday, 0 to 6.
    pub fn with(self, index: usize) -> Self {
        Days(self.0 | (1 << (index % 7)))
    }

    /// Whether `date` is one of the days.
    pub fn has(self, date: Date) -> bool {
        // 1970-01-01 was a Thursday, the fourth day after Monday counted from 0.
        let index = (date.days() + 3).rem_euclid(7);
        self.0 & (1 << index) != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// A one-off action of a rule (D101).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// `volume.set`: the volume of the station's output to this per cent, within the station's ceiling.
    VolumeSet(u8),
    /// `volume.step`: the volume up or down by this many points, within the station's ceiling.
    VolumeStep(i8),
    /// `play`: the item plays on the station's output, checked as the station's active profile's command, and
    /// belongs to the profile `profile` says, or without one to the profile the rule is written for, else to the
    /// station's active profile where a press set the rule off, and else to the household's profile (F-SES-9,
    /// ADR 0014, ADR 0043). It starts where `core.resume` says for that profile, or goes on from where it is when
    /// the output already plays it for that profile.
    Play {
        item: ItemId,
        profile: Option<PlayFor>,
    },
    /// `profile.switch`: the profile becomes the station's active profile, if the station can have it.
    SwitchProfile(ConfigKey),
    /// `playback.stop`, `timer.start`, `timer.cancel` and `http.request`, which a press does too (D126).
    Command(Command),
    /// `scene.run`: the steps of the scene, with the scenes it runs put in their places, each run as an action of
    /// the rule is (D128); none of them is a scene.
    Scene {
        scene: ConfigKey,
        steps: Vec<Action>,
    },
    /// `mode.start`: the mode becomes the station's active one, in place of one that is active, until `end` (D158).
    StartMode { mode: ConfigKey, end: ModeEnd },
    /// `mode.stop`: the station's active mode ends; with a mode, only if that one is active (D158).
    StopMode(Option<ConfigKey>),
}

/// What a press or a scene would do that a caller may be held back from, found before any of it runs: the profiles it
/// would make a station's active one or that a `play` of its rules names to play for, whether such a `play` plays for
/// the household's profile, whether it would start or stop a mode, and the household's HTTP requests that the actions
/// of its rules or of the scene send.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reach {
    pub profiles: Vec<ConfigKey>,
    pub household: bool,
    pub modes: bool,
    pub requests: Vec<ConfigKey>,
}

impl Reach {
    /// What these actions of a rule or a scene reach.
    pub fn of(actions: &[Action]) -> Self {
        let mut reach = Self::default();
        reach.add(actions);
        reach
    }

    /// Adds what these actions reach, those of the scenes they run included.
    pub fn add(&mut self, actions: &[Action]) {
        for action in actions {
            match action {
                Action::SwitchProfile(profile) => self.profiles.push(profile.clone()),
                Action::StartMode { .. } | Action::StopMode(_) => self.modes = true,
                Action::Scene { steps, .. } => self.add(steps),
                Action::Command(Command::Request(request)) => self.requests.push(request.clone()),
                // A `play` for a profile it names plays into that profile's history, as a press would after a switch
                // to it. So does one for the household's profile where that is a profile of the household's own, which
                // whoever asks knows; the profile the core makes for a household without one keeps no history. One for
                // the station's active profile plays where the press does.
                Action::Play {
                    profile: Some(PlayFor::Profile(profile)),
                    ..
                } => self.profiles.push(profile.clone()),
                Action::Play {
                    profile: Some(PlayFor::Household),
                    ..
                } => self.household = true,
                Action::VolumeSet(_)
                | Action::VolumeStep(_)
                | Action::Play { .. }
                | Action::Command(_) => {}
            }
        }
    }
}

/// When a mode that `mode.start` starts ends by itself (D158).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeEnd {
    /// Not by itself: when a rule or someone stops it, or another mode starts.
    Never,
    /// `until`: the next time the household's time of day is this many minutes after midnight.
    At(u16),
    /// `for`: this many milliseconds after it starts.
    After(u64),
}

impl Action {
    /// The action as the configuration writes it in `do`.
    pub fn name(&self) -> &'static str {
        match self {
            Action::VolumeSet(_) => "volume.set",
            Action::VolumeStep(_) => "volume.step",
            Action::Play { .. } => "play",
            Action::SwitchProfile(_) => "profile.switch",
            Action::Command(command) => command.name(),
            Action::Scene { .. } => "scene.run",
            Action::StartMode { .. } => "mode.start",
            Action::StopMode(_) => "mode.stop",
        }
    }
}

/// How late a schedule may fire after its time and still be on time: the host reads the clock every few seconds, and
/// a busy node a little later (D103).
pub const ON_TIME_MS: u64 = 60_000;

/// What becomes of a schedule when the time moves from `before` to `now`, both in milliseconds since 1970 in UTC, in a
/// zone `offset_s` ahead of UTC (D103).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    /// Its time did not come between them, or not on one of its days.
    No,
    /// Its time came, at `at`: it fires.
    Fire { at: u64 },
    /// Its time came while the time is uncertain, and the rule does not say `when-uncertain: fire`.
    Uncertain { at: u64 },
    /// Its time came longer ago than the rule makes up for, as after a jump of the clock: it is skipped.
    Missed { at: u64 },
}

impl Rule {
    /// What becomes of the rule's schedule, if it has one, when the time moves from `before` to `now` with the
    /// confidence `trusted`.
    pub fn due(&self, before: u64, now: u64, offset_s: i32, trusted: bool) -> Due {
        let Some(Trigger::Time { minute, days }) = &self.trigger else {
            return Due::No;
        };
        // The last moment since `before` on one of its days: a week back at most, since every day comes again in one.
        let mut at = last_at(now, offset_s, *minute);
        for _ in 0..7 {
            if at <= before || days.has(date_of(at, offset_s)) {
                break;
            }
            at = at.saturating_sub(86_400_000);
        }
        if at <= before || !days.has(date_of(at, offset_s)) {
            return Due::No;
        }
        if !trusted && !self.fire_when_uncertain {
            return Due::Uncertain { at };
        }
        match now - at <= ON_TIME_MS.max(u64::from(self.catch_up_ms)) {
            true => Due::Fire { at },
            false => Due::Missed { at },
        }
    }
}

/// The last moment at or before `now` at which the household's time of day was `minute`, in milliseconds since 1970
/// in UTC.
pub fn last_at(now: u64, offset_s: i32, minute: u16) -> u64 {
    const DAY_MS: i64 = 86_400_000;
    let local = now as i64 + i64::from(offset_s) * 1000;
    let mut at = local.div_euclid(DAY_MS) * DAY_MS + i64::from(minute) * 60_000;
    if at > local {
        at -= DAY_MS;
    }
    (at - i64::from(offset_s) * 1000).max(0) as u64
}

/// The household's date of a time in milliseconds since 1970 in UTC.
pub(crate) fn date_of(unix_ms: u64, offset_s: i32) -> Date {
    let local = unix_ms as i64 + i64::from(offset_s) * 1000;
    Date::from_days(local.div_euclid(86_400_000) as i32)
}

impl Rule {
    /// Whether the clock sets the rule off: a time of day (`time`) or a timer that runs out (`timer`). Such a rule
    /// plays nothing that its source does not let play by itself at a set time (`no-alarm`, ADR 0015).
    pub fn clocked(&self) -> bool {
        matches!(self.trigger, Some(Trigger::Time { .. } | Trigger::Timer(_)))
    }

    /// The items the rule's actions play, those of its scenes' steps included.
    pub fn plays(&self) -> impl Iterator<Item = ItemId> + '_ {
        fn walk(actions: &[Action], found: &mut Vec<ItemId>) {
            for action in actions {
                match action {
                    Action::Play { item, .. } => found.push(*item),
                    Action::Scene { steps, .. } => walk(steps, found),
                    _ => {}
                }
            }
        }
        let mut found = Vec::new();
        walk(&self.actions, &mut found);
        found.into_iter()
    }

    /// The counter whose count "how many are left?" counts down for this rule, and the least count the rule's
    /// condition compares it with (`at-least`): what is left is that count less the counter's (D111). The counter is
    /// the rule's own if its condition compares it, else the first its condition compares, as a mode's rule compares
    /// the household's (D157). A comparison under `not` holds until the count is reached, a count still to reach rather
    /// than one used up, and is passed over. None for a rule whose condition compares no counter so.
    pub fn threshold(&self) -> Option<(&Slug, u32)> {
        fn walk<'a>(condition: &'a Condition, negated: bool, found: &mut Vec<(&'a Slug, u32)>) {
            match condition {
                Condition::All(all) | Condition::Any(all) => all
                    .iter()
                    .for_each(|condition| walk(condition, negated, found)),
                Condition::Not(condition) => walk(condition, !negated, found),
                Condition::CounterAtLeast { counter, at_least } if !negated => {
                    found.push((counter, *at_least))
                }
                Condition::CounterAtLeast { .. }
                | Condition::TimeBetween { .. }
                | Condition::Mode(_) => {}
            }
        }
        let mut found = Vec::new();
        walk(self.condition.as_ref()?, false, &mut found);
        let own = (self.counter.as_ref()).map(|counter| &counter.name);
        let counter = (found.iter())
            .find(|(counter, _)| Some(*counter) == own)
            .or(found.first())
            .map(|(counter, _)| *counter)?;
        let least = (found.iter())
            .filter(|(named, _)| *named == counter)
            .map(|(_, at_least)| *at_least)
            .min()?;
        Some((counter, least))
    }

    /// Whether the rule may bind `profile`: it binds the household, a station or an output, or that profile.
    pub fn may_bind(&self, profile: &ConfigKey) -> bool {
        !matches!(&self.scope, Scope::Profile(bound) if bound != profile)
    }

    /// Whether the rule binds a command in this context: its scope does, and a mode's own rule only where the mode
    /// is active (D157). Its condition is asked apart.
    pub fn binds(&self, facts: &Facts<'_>) -> bool {
        self.scope.binds(facts) && (self.mode.as_ref()).is_none_or(|mode| facts.mode == Some(mode))
    }
}

/// Whom what a rule plays belongs to (F-SES-9, ADR 0043).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayFor {
    /// This profile.
    Profile(ConfigKey),
    /// The profile active on the station when the rule plays: `profile: active`.
    Active,
    /// The household's profile: `profile: household`.
    Household,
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
    /// `mode`: this mode is active on the station of the command (D157).
    Mode(ConfigKey),
}

/// A restriction a rule sets, and the feedback shown when it bites (F-RULE-5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restriction {
    pub limit: Limit,
    pub feedback: Feedback,
    /// For `play: deny`: how what plays when it starts to hold is stopped; it plays on without it (D132).
    pub stop: Option<Overrun>,
}

/// How a `play: deny` stops what it denies that plays when it starts to hold (D132, C-08): that goes on for `after_ms`,
/// then fades out over `fade_ms` and stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Overrun {
    pub after_ms: u32,
    pub fade_ms: u32,
}

/// A restriction key with its value (ADR 0009).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Limit {
    /// `play: deny`: the items the filter selects do not play. Stricter is a deny over none.
    PlayDeny(ItemFilter),
    /// `volume.max`: the ceiling of the volume keys and of `volume.set`, in per cent. Stricter is lower.
    VolumeMax(u8),
    /// `explore: deny`: the nodes of trees the filter selects are not explored (F-EXP-7, D123). Any deny that selects a
    /// node holds.
    ExploreDeny(NodeFilter),
    /// `unlock`: of each of these series, only the entries up to the first one the profile has not finished are shown
    /// and played (F-PRG-3, D155). Any that holds denies.
    Unlock(Vec<ConfigKey>),
}

impl Limit {
    /// The restriction key, as the configuration writes it.
    pub fn key(&self) -> &'static str {
        match self {
            Limit::PlayDeny(_) => "play",
            Limit::VolumeMax(_) => "volume.max",
            Limit::ExploreDeny(_) => "explore",
            Limit::Unlock(_) => "unlock",
        }
    }
}

/// Which nodes of trees an `explore: deny` selects (D123): those inside one of `nodes`, or every node without them,
/// except those inside one of `except`. A node is inside another that is itself, that it was reached through, or of
/// the same source or tree whose key continues the other's after a `/`, as a folder's below it; a node that names no
/// key, `<source>`, holds the whole tree.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NodeFilter {
    pub nodes: Vec<NodeAt>,
    pub except: Vec<NodeAt>,
}

/// Whether `node`, reached through `route`, is inside `named`, as [`NodeFilter`] says.
fn inside(named: &NodeAt, node: &NodeAt, route: &[NodeAt]) -> bool {
    let holds = |node: &NodeAt| {
        node.source == named.source
            && match (&named.node, &node.node) {
                (None, _) => true,
                (Some(_), None) => false,
                (Some(named), Some(key)) => {
                    key == named
                        || key
                            .strip_prefix(named.as_str())
                            .is_some_and(|rest| rest.starts_with('/'))
                }
            }
    };
    core::iter::once(node).chain(route).any(holds)
}

impl NodeFilter {
    /// Whether the filter selects `node`, which was reached through `route`, the nearest first.
    pub fn selects(&self, node: &NodeAt, route: &[NodeAt]) -> bool {
        let named =
            self.nodes.is_empty() || (self.nodes.iter()).any(|named| inside(named, node, route));
        named && !(self.except.iter()).any(|allowed| inside(allowed, node, route))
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

/// What a restriction shows and says when it bites (F-RULE-5, D97). A refused key is marked whatever the feedback; the
/// badge names what the panel and the device show beside it, and `say` what is said to the profile that pressed, in
/// its language, in the household's own words (D110): nothing in a language it has no words for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Feedback {
    pub badge: FeedbackBadge,
    pub say: BTreeMap<Language, String>,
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
            Limit::PlayDeny(_) | Limit::ExploreDeny(_) | Limit::Unlock(_) => FeedbackBadge::Lock,
            Limit::VolumeMax(_) => FeedbackBadge::Max,
        };
        Feedback {
            badge,
            say: BTreeMap::new(),
        }
    }
}

/// The context of a command, which rules are checked against.
#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    /// Who acts.
    pub acting: Acting<'a>,
    /// The output it targets.
    pub output: &'a ConfigKey,
    /// The household's time of day in minutes after midnight, as the time service reports it; nothing before the node
    /// has read a clock.
    pub minute: Option<u16>,
    /// The counts of the household date.
    pub counts: Today<'a>,
    /// The mode active on the station, if one is (D157).
    pub mode: Option<&'a ConfigKey>,
}

/// Who acts in a command, as the rules see it (F-SES-2): whose rules bind it, and whose counts their conditions compare.
#[derive(Debug, Clone, Copy)]
pub enum Acting<'a> {
    /// The station: a press on one of its surfaces, or a rule's action on it, for `profile`, the profile active
    /// there; or a queue that goes on by itself, for its owner. The rules of the profile, of the station, of its output
    /// and of the household bind it, and their conditions compare the profile's counts.
    Station {
        station: &'a ConfigKey,
        profile: &'a ConfigKey,
    },
    /// A user of the remote (ADR 0013): only the rules of the output and of the household bind it, and their conditions
    /// compare the counts of `owner`, the profile that what the user plays belongs to, as its counts do (F-SES-1).
    User { owner: &'a ConfigKey },
}

impl<'a> Acting<'a> {
    /// The profile whose counts the conditions compare.
    pub fn counted(&self) -> &'a ConfigKey {
        match self {
            Acting::Station { profile, .. } => profile,
            Acting::User { owner } => owner,
        }
    }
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
    /// Whether the rule binds a command in the context, or acts on its station.
    pub fn binds(&self, facts: &Facts<'_>) -> bool {
        match self {
            Scope::Household => true,
            Scope::Profile(bound) => {
                matches!(facts.acting, Acting::Station { profile, .. } if profile == bound)
            }
            Scope::Station(bound) => {
                matches!(facts.acting, Acting::Station { station, .. } if station == bound)
            }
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
                facts.counts.count(facts.acting.counted(), counter) >= *at_least
            }
            Condition::Mode(mode) => facts.mode == Some(mode),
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

    /// The rules with a trigger, by their index, which [`Rules::get`] takes.
    pub fn triggered(&self) -> impl Iterator<Item = (usize, &Rule)> {
        (self.rules.iter().enumerate()).filter(|(_, rule)| rule.trigger.is_some())
    }

    /// The rule at an index that [`Rules::triggered`] gave.
    pub fn get(&self, index: usize) -> Option<&Rule> {
        self.rules.get(index)
    }

    /// The restrictions that apply in the context, with their rules, in the order of the rules' keys: those of the
    /// rules that bind it and whose conditions hold.
    pub fn applying<'a>(
        &'a self,
        facts: &'a Facts<'a>,
    ) -> impl Iterator<Item = (&'a Rule, &'a Restriction)> + 'a {
        (self.rules.iter())
            .filter(move |rule| rule.binds(facts))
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
    /// first, each once. A mode's rules are among them whether the mode is active or not: a count is the profile's,
    /// wherever it listens, and a mode is active on a station (D157).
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
                Condition::CounterAtLeast { .. }
                | Condition::TimeBetween { .. }
                | Condition::Mode(_) => {}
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
                    feedback: restriction.feedback.clone(),
                }),
                _ => None,
            })
    }

    /// The rule `play: deny` that refuses anything played in the context: one that names no item and no type, so
    /// selects every item. What someone else plays on an output is no item the household knows, and only such a
    /// restriction can say that it is denied, as a quiet hour or a used-up time limit does (F-SES-2, F-SES-3).
    pub fn denial_of_anything(&self, facts: &Facts<'_>) -> Option<Denial> {
        self.applying(facts)
            .find_map(|(rule, restriction)| match &restriction.limit {
                Limit::PlayDeny(filter) if filter.items.is_empty() && filter.types.is_empty() => {
                    Some(Denial {
                        rule: rule.key.clone(),
                        feedback: restriction.feedback.clone(),
                    })
                }
                _ => None,
            })
    }

    /// What `play: deny` says in the context: the restrictions that apply, with their rules, which the keys of a
    /// station show before a press (D145).
    pub fn play_denials(&self, facts: &Facts<'_>) -> PlayDenials {
        let denies = (self.applying(facts))
            .filter_map(|(rule, restriction)| match &restriction.limit {
                Limit::PlayDeny(filter) => Some(Deny {
                    rule: rule.key.clone(),
                    feedback: restriction.feedback.clone(),
                    filter: filter.clone(),
                    stop: restriction.stop,
                }),
                _ => None,
            })
            .collect();
        PlayDenials { denies }
    }

    /// What `explore: deny` says in the context: the restrictions that apply, with their rules.
    pub fn exploration(&self, facts: &Facts<'_>) -> Exploration {
        let denies = (self.applying(facts))
            .filter_map(|(rule, restriction)| match &restriction.limit {
                Limit::ExploreDeny(filter) => Some((
                    rule.key.clone(),
                    restriction.feedback.clone(),
                    filter.clone(),
                )),
                _ => None,
            })
            .collect();
        Exploration {
            denies,
            parents: BTreeMap::new(),
        }
    }

    /// The series that `unlock` holds for in the context (D155), each with the first rule that names it and its
    /// feedback, in the order of the rules' keys.
    pub fn unlocking(&self, facts: &Facts<'_>) -> Vec<(ConfigKey, Denial)> {
        let mut unlocking: Vec<(ConfigKey, Denial)> = Vec::new();
        for (rule, restriction) in self.applying(facts) {
            let Limit::Unlock(series) = &restriction.limit else {
                continue;
            };
            for series in series {
                if !unlocking.iter().any(|(known, _)| known == series) {
                    let denial = Denial {
                        rule: rule.key.clone(),
                        feedback: restriction.feedback.clone(),
                    };
                    unlocking.push((series.clone(), denial));
                }
            }
        }
        unlocking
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
                    feedback: restriction.feedback.clone(),
                });
            }
        }
        lowest
    }
}

/// The `play: deny` restrictions that apply in a context, with their rules in the order of their keys: what a station's
/// keys show of a limit before they are pressed (D145).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayDenials {
    denies: Vec<Deny>,
}

/// A `play: deny` that applies, with its rule.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Deny {
    rule: ConfigKey,
    feedback: Feedback,
    filter: ItemFilter,
    stop: Option<Overrun>,
}

impl PlayDenials {
    /// Whether nothing is denied.
    pub fn is_empty(&self) -> bool {
        self.denies.is_empty()
    }

    /// The rule that refuses to play `played`, as [`Rules::denial`] says it in the same context.
    pub fn denial(&self, played: &Played<'_>) -> Option<Denial> {
        (self.denies.iter()).find_map(|deny| {
            deny.filter.selects(played).then(|| Denial {
                rule: deny.rule.clone(),
                feedback: deny.feedback.clone(),
            })
        })
    }

    /// The rules with an overrun that apply, each with it and whether it denies `played` (D132).
    pub fn overruns<'a>(
        &'a self,
        played: Option<&'a Played<'a>>,
    ) -> impl Iterator<Item = (&'a ConfigKey, Overrun, bool)> + 'a {
        (self.denies.iter()).filter_map(move |deny| {
            let denies = played.is_some_and(|played| deny.filter.selects(played));
            Some((&deny.rule, deny.stop?, denies))
        })
    }
}

/// The `explore: deny` restrictions that apply in a context, with their rules in the order of their keys: what a
/// station's active profile may explore now (F-EXP-7, D123, D124).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Exploration {
    denies: Vec<(ConfigKey, Feedback, NodeFilter)>,
    /// The parent of each node of a tree of the configuration that has one, whose keys say nothing of where they are
    /// (D115): a node is inside its parents however it is reached.
    parents: BTreeMap<NodeAt, NodeAt>,
}

impl Exploration {
    /// The same, with the parents of the nodes of the trees of the configuration, each child to its parent.
    pub fn with_parents(self, parents: BTreeMap<NodeAt, NodeAt>) -> Self {
        Self { parents, ..self }
    }

    /// Whether nothing is denied.
    pub fn is_open(&self) -> bool {
        self.denies.is_empty()
    }

    /// The rule that denies exploring `node`, reached through `route` (the nearest first), if one does: the first that
    /// selects it.
    pub fn denial(&self, node: &NodeAt, route: &[NodeAt]) -> Option<Denial> {
        let mut through = route.to_vec();
        let mut at = node;
        while let Some(parent) = self.parents.get(at)
            && through.len() <= route.len() + self.parents.len()
        {
            through.push(parent.clone());
            at = parent;
        }
        (self.denies.iter())
            .find(|(_, _, filter)| filter.selects(node, &through))
            .map(|(rule, feedback, _)| Denial {
                rule: rule.clone(),
                feedback: feedback.clone(),
            })
    }

    /// The rule that denies exploring any node of the tree of `source`, the first that does: one that selects the top
    /// of the tree, or a node of the tree that it names and does not except. A search of the source's catalogue finds
    /// what every branch of its tree holds, so this is what refuses it: a profile limited to some branches of a
    /// source, or kept from one of them, does not search the source. The source's own tree only: a tree of the
    /// configuration that lists the source's nodes is another tree, which the source's search does not open.
    pub fn denial_of_source(&self, source: &ConfigKey) -> Option<Denial> {
        let top = NodeAt {
            source: source.clone(),
            node: None,
        };
        (self.denies.iter())
            .find(|(_, _, filter)| {
                let named = (filter.nodes.iter()).filter(|named| named.source == *source);
                (core::iter::once(&top).chain(named)).any(|node| filter.selects(node, &[]))
            })
            .map(|(rule, feedback, _)| Denial {
                rule: rule.clone(),
                feedback: feedback.clone(),
            })
    }

    /// The rule that refuses opening `node`, reached through `route`: as [`denial`](Self::denial) says, except that the
    /// top of a tree that shows the branches the rules let be explored opens (D124).
    pub fn refusal(&self, node: &NodeAt, route: &[NodeAt]) -> Option<Denial> {
        let branches = node.node.is_none()
            && (self.roots(&node.source)).is_some_and(|roots| !roots.is_empty());
        match branches {
            true => None,
            false => self.denial(node, route),
        }
    }

    /// For the top of the tree of `source`, which a rule denies: the nodes of that tree that the rules let be explored
    /// and name as `except`, in the order the rules name them, each once (D124). They stand for the top, so that a
    /// profile limited to some branches finds them where the tree begins. Nothing where the top is not denied.
    pub fn roots(&self, source: &ConfigKey) -> Option<Vec<NodeAt>> {
        let top = NodeAt {
            source: source.clone(),
            node: None,
        };
        self.denial(&top, &[])?;
        let mut roots: Vec<NodeAt> = Vec::new();
        let named = (self.denies.iter())
            .flat_map(|(_, _, filter)| filter.except.iter())
            .filter(|allowed| allowed.source == *source);
        for allowed in named {
            if !roots.contains(allowed) && self.denial(allowed, &[]).is_none() {
                roots.push(allowed.clone());
            }
        }
        Some(roots)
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
            acting: Acting::Station { station, profile },
            output,
            minute,
            counts: crate::counter::Today::NONE,
            mode: None,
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
                    say: BTreeMap::new(),
                },
                stop: None,
            }],
            counter: None,
            trigger: None,
            actions: Vec::new(),
            fire_when_uncertain: false,
            catch_up_ms: 0,
            mode: None,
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

    fn at(text: &str) -> NodeAt {
        text.parse().unwrap()
    }

    #[test]
    fn a_node_filter_selects_nodes_inside_those_it_names_but_not_inside_except() {
        let filter = NodeFilter {
            nodes: vec![at("radio/tag/rock")],
            except: vec![at("radio/tag/rock/soft")],
        };
        assert!(filter.selects(&at("radio/tag/rock"), &[]));
        assert!(filter.selects(&at("radio/tag/rock/classic"), &[]));
        // A key that only begins as the other does is not inside it.
        assert!(!filter.selects(&at("radio/tag/rockabilly"), &[]));
        assert!(!filter.selects(&at("radio/tag/rock/soft"), &[]));
        assert!(!filter.selects(&at("radio/tag/rock/soft/ballads"), &[]));
        // An opaque key is inside the node it was reached through.
        assert!(filter.selects(&at("radio/station/1"), &[at("radio/tag/rock")]));
        assert!(!filter.selects(&at("radio/station/1"), &[at("radio/tag/jazz")]));
        // Another source is not.
        assert!(!filter.selects(&at("files/tag/rock"), &[]));
    }

    #[test]
    fn a_node_filter_without_nodes_selects_everything_but_except() {
        let filter = NodeFilter {
            nodes: Vec::new(),
            except: vec![at("radio/tag/children"), at("files")],
        };
        assert!(filter.selects(&at("radio"), &[]));
        assert!(filter.selects(&at("radio/tag/rock"), &[]));
        assert!(!filter.selects(&at("radio/tag/children"), &[]));
        // A source named whole holds its whole tree, the top included.
        assert!(!filter.selects(&at("files"), &[]));
        assert!(!filter.selects(&at("files/Stories"), &[]));
    }

    #[test]
    fn the_top_of_a_tree_under_except_shows_the_allowed_branches_of_every_rule_that_are_not_denied_by_another()
     {
        let deny = |filter: NodeFilter| {
            (
                key("r"),
                Feedback {
                    badge: FeedbackBadge::Lock,
                    say: BTreeMap::new(),
                },
                filter,
            )
        };
        let exploration = Exploration {
            denies: vec![
                deny(NodeFilter {
                    nodes: Vec::new(),
                    except: vec![
                        at("radio/tag/children"),
                        at("radio/tag/rock"),
                        at("files/x"),
                    ],
                }),
                deny(NodeFilter {
                    nodes: Vec::new(),
                    except: vec![at("radio/tag/children")],
                }),
            ],
            parents: BTreeMap::new(),
        };
        // Allowlists intersect: rock is denied by the second rule.
        assert_eq!(
            exploration.roots(&key("radio")),
            Some(vec![at("radio/tag/children")])
        );
        assert_eq!(exploration.refusal(&at("radio"), &[]), None);
        assert!(exploration.refusal(&at("radio/tag/rock"), &[]).is_some());
        // Under no allowlist of its own, a top that is denied shows nothing and is refused.
        assert_eq!(exploration.roots(&key("podcasts")), Some(Vec::new()));
        assert!(exploration.refusal(&at("podcasts"), &[]).is_some());
        assert_eq!(Exploration::default().roots(&key("radio")), None);
    }
}
