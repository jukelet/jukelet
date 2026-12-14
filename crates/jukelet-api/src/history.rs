//! The history of what each profile listened to and the statistics made of it (ADR 0017, F-STAT-2 to F-STAT-4,
//! F-STAT-7): read through the API, never shown on a device.

use crate::rules::Confidence;
use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, ItemId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `history.list`: what a profile listened to, oldest first, a play to an entry. A play starts when its item was first
/// heard and ends when it stopped, was replaced, the profile's history was switched off or the node shut down. Its
/// date is the household date it started on, and a period of `from` and `to`, both household dates as ISO 8601 writes
/// them and both in it, gives only the plays that started on those dates; `from` after `to` is refused. A play from
/// before the node first read a clock has no date: it is left out of every period, and the answer counts those it
/// left out, while it comes in an answer without a period. `after` gives only the plays after a position an earlier
/// answer gave. One answer gives at most a hundred plays and reads at most a part of the history, so that it holds
/// the node for a short time whatever the period: it may give fewer plays, or none, and say where to read on. Only a
/// caller that may view the profile reads its history; anyone else is answered `no-such-profile`, as for a profile the
/// household does not have. A profile whose history is not kept answers `not-recorded`, with what was recorded before
/// it was switched off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "HistoryList")]
pub struct List {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
}

impl Operation for List {
    const NAME: &'static str = "history.list";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::ViewProfile;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Listened;
}

/// `history.delete`: delete what a profile listened to, of a period or whole, and the totals of those days (F-STAT-5,
/// NF-PRIV-1, ADR 0017). `from` and `to` are household dates as in `history.list`, and a play goes with the period it
/// started in, its start and its end; an end that comes more than 500 entries after the last entry a part reads stays,
/// and a reader passes it over. A play without a date is in no period, and only a deletion without one takes it. A
/// deletion without a period takes the whole history and all its totals, and with them the record that the profile has
/// one; a play of the profile that is playing now is recorded no further. The history of a profile the configuration
/// no longer has may be deleted too.
///
/// One call deletes a bounded part, so that it holds the node for a short time: a call that leaves more to delete, of
/// the plays or of their totals, answers where to go on, and the next call asks with `after`. Each part is written to
/// the store in one batch, with its entry in the audit trail (the profile and the period, never what was deleted), that
/// a purge is owed, and that the automatic snapshots taken before it are to be replaced. A part that goes on from the
/// call before it, by the same caller, after the position that call answered, within a minute, needs no entry of its
/// own; every other call has one. The node purges once it is idle, or at its next start for a large database; until
/// then what was deleted may be read back from the database file. Backups and exports made before keep what they hold:
/// whoever deletes a history deletes those too.
///
/// Whoever may correct the profile's progress and counters may delete its history: an administrator, a member, or a
/// program on the node's machine, of a profile whose history it may view or a private profile of its own. Any other
/// caller is refused with `permission` whatever profile it names, also one acting for a token, as a deletion cannot be
/// undone, so that the answer tells nothing of which profiles have a history. A profile the caller may not act as is
/// answered `no-such-profile`, as one the household does not have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "HistoryDelete")]
pub struct Delete {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
}

impl Operation for Delete {
    const NAME: &'static str = "history.delete";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditRules;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = Deleted;
}

/// What a part of a deletion did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "HistoryDeleted")]
pub struct Deleted {
    /// How many entries of the history this part deleted: a play is a start and an end.
    pub entries: u64,
    /// How many days' totals this part deleted; missing where it deleted none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<u64>,
    /// The position to ask `after` to go on from, when the history may hold more of what is deleted. Missing when the
    /// deletion is done. It grows from part to part, but for a part that deleted totals alone and read no entry, which
    /// answers the position it was asked after.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more_after: Option<u64>,
}

/// What a profile listened to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "HistoryListed")]
pub struct Listened {
    /// Whether the node records the profile's history now.
    pub state: Recording,
    pub plays: Vec<Play>,
    /// The position to ask `after` to read on from, when the history may have more than this answer gave. A further
    /// answer may then be empty. Missing when the answer read the history to its end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more_after: Option<u64>,
    /// How many plays without a date this answer left out of the period asked for, of the part of the history it read;
    /// missing when it left none out. An answer without a period gives them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undated: Option<u64>,
}

/// Whether the node records a profile's history (F-STAT-6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(rename = "HistoryRecording")]
pub enum Recording {
    /// What the profile listens to is recorded.
    Recorded,
    /// Nothing is recorded for the profile: the household's history is off, or the profile's.
    NotRecorded,
}

/// One play: its position in the profile's history; the item and its title as it was asked for; the speaker and the
/// station; what started it; when it started, as the time service had it, in UTC as RFC 3339 writes it, with the
/// confidence of that time and the household date; and, once it ended, when, how long it was heard and whether the
/// profile finished the item with it. A play without an end has not ended yet; or its end was lost, as to a power cut
/// or a write the store did not take; or its end comes so far on in the history that the answer did not read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "HistoryPlay")]
pub struct Play {
    pub position: u64,
    /// The identifier of the play's session, which names it in the history.
    pub session: String,
    #[schemars(with = "String")]
    pub item: ItemId,
    pub title: String,
    #[schemars(with = "String")]
    pub output: ConfigKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub station: Option<ConfigKey>,
    pub origin: Origin,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<Confidence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<End>,
}

/// What started a play (F-STAT-2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "HistoryOrigin")]
pub enum Origin {
    /// A press on a surface of a station.
    Device,
    /// A user of the remote.
    Remote,
    /// A rule, by its name in the configuration.
    Rule {
        #[schemars(with = "String")]
        rule: ConfigKey,
    },
    /// A queue that went on by itself after the item before.
    Queue,
}

/// How a play ended: when, in UTC as RFC 3339 writes it (missing before the node first read a clock), how long its item
/// was heard in milliseconds, pauses and announcements left out, and whether the profile finished the item with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "HistoryEnd")]
pub struct End {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    pub heard_ms: u64,
    pub finished: bool,
}

/// `statistics.listening`: how long a profile listened on each household date of a period, and how many plays started
/// on it (F-STAT-3, ADR 0017), for a chart: the dates from `from` to `to`, both household dates as ISO 8601 writes them
/// and both in the period, at most 366 of them; `from` after `to` is refused. The answer is made of the totals the node
/// keeps of the profile's history, a record a day, and not of the plays themselves, so that it stays quick for a long
/// period. One answer reads at most a megabyte of them, so that it holds the node for a short time: where the period's
/// records are larger, as for a year of days of much variety, it gives the days up to where it stopped and says where
/// to go on (`more-from`), which the next call asks as its `from`.
///
/// What it does not count: plays recorded since the node last added to the totals, which it does every quarter of an
/// hour; the time heard of a play whose end is not added yet, as one that still plays; plays from before the node
/// first read a clock, which have no date; and what the profile played while its history was not kept, as nothing is
/// recorded then. A play counts to the date it started on, also when it is heard past midnight. The dates before those
/// whose totals the household keeps (`kept-from`) are not given, nor the dates after the present one; while the node
/// does not go by the present date, as while it waits to trust a date its clock jumped ahead to, it cuts neither.
///
/// The totals of plays follow the profile's history, not its switch of statistics, which is of presses and the like:
/// a profile whose history is not kept answers `not-recorded`, with what was counted before it was switched off. Only
/// a caller that may view the profile's history reads them; anyone else is answered `no-such-profile`, as for a
/// profile the household does not have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsListening")]
pub struct Listening {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    pub from: String,
    pub to: String,
}

impl Operation for Listening {
    const NAME: &'static str = "statistics.listening";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::ViewProfile;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = ListeningDays;
}

/// How long a profile listened, day by day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsListened")]
pub struct ListeningDays {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    /// Whether the node records the profile's history now, of which the totals are made.
    pub state: Recording,
    /// The first date of the period whose totals the household still keeps, where the period begins before it: the
    /// totals of the dates before it have been erased, or are erased at the node's next trim. Missing where the period
    /// begins within what the household keeps, and where the node does not go by a present date: it knows none, or
    /// waits to trust one its clock jumped ahead to, by which it erases nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept_from: Option<String>,
    /// Each date of the period, oldest first, from the first one kept to the last one that is not after the present
    /// date; a date with no plays counts none, and a date whose totals the node could not read is marked so, without
    /// numbers, so that a chart shows a gap and not a day without listening.
    pub days: Vec<DayListened>,
    /// The sum of the days given whose totals the node read.
    pub all: Count,
    /// How many dates' totals the node could not read: the days marked `unreadable`, which `all` does not count.
    /// Missing where it read every one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreadable: Option<u64>,
    /// The date to ask from to read on, where this answer stopped before the period's last date; `days` and `all` are
    /// of the dates before it. Missing where the answer gives the whole period.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more_from: Option<String>,
}

/// How many plays started on a household date and how long they were heard; neither where the node could not read
/// the date's totals, which `unreadable` then says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsDay")]
pub struct DayListened {
    pub date: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plays: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heard_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub unreadable: bool,
}

/// Plays and how long they were heard, in milliseconds, pauses and announcements left out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsCount")]
pub struct Count {
    pub plays: u64,
    pub heard_ms: u64,
}

/// `statistics.top`: what a profile played most in a period (F-STAT-3, ADR 0017): its items, the artists of those
/// items and the series they are entries of, at most `limit` of each (10 without it, from 1 to 100), ranked by plays
/// or by the time heard (`by`, plays without it). The period is of at most 31 dates, as the answer reads each day's
/// whole totals while the node waits for it; what is not counted and who may ask are as for `statistics.listening`.
///
/// The totals of a day name at most a hundred items, a hundred artists and a hundred series; the plays of those the
/// day met after them count to the day's `other` of their kind, which no row holds. A row sums only the days that
/// named it, so on a day of much variety an item may count less than it was played. A play of an item without an
/// artist, or that is in no series, counts to no row and to no `other` of that kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsTop")]
pub struct Top {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    pub from: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<RankBy>,
}

impl Operation for Top {
    const NAME: &'static str = "statistics.top";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::ViewProfile;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Ranked;
}

/// What a ranking puts first: the most plays, or the most time heard; the other, and then the key, decides a tie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(rename = "StatisticsRankBy")]
pub enum RankBy {
    Plays,
    Heard,
}

/// What a profile played most.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsRanked")]
pub struct Ranked {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    /// Whether the node records the profile's history now, of which the totals are made.
    pub state: Recording,
    /// As in `statistics.listening`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept_from: Option<String>,
    /// Every play of the period.
    pub all: Count,
    pub items: RankedItems,
    pub artists: RankedItems,
    pub series: RankedSeries,
    /// How many dates' totals the node could not read, of which nothing is counted; missing where it read every one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreadable: Option<u64>,
}

/// The items, or the artists, played most: the rows ranked; `rest`, what the rows past the limit counted; and
/// `other`, what the days counted without naming it. The rows, `rest` and `other` together count every play of the
/// kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsRankedItems")]
pub struct RankedItems {
    pub rows: Vec<RankedItem>,
    pub rest: Count,
    pub other: Count,
}

/// An item, or an artist, with its title where the node knows it now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsRankedItem")]
pub struct RankedItem {
    #[schemars(with = "String")]
    pub item: ItemId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub plays: u64,
    pub heard_ms: u64,
}

/// The series played most, as [`RankedItems`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsRankedSeries")]
pub struct RankedSeries {
    pub rows: Vec<RankedOneSeries>,
    pub rest: Count,
    pub other: Count,
}

/// A series, by its key, with its name where the configuration still has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsRankedOneSeries")]
pub struct RankedOneSeries {
    #[schemars(with = "String")]
    pub series: ConfigKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub plays: u64,
    pub heard_ms: u64,
}

/// `statistics.blocked`: the presses a rule refused a profile in a period, by the rule and day by day, and how often
/// wrong PINs locked a station's switching while it was active (F-STAT-3, ADR 0017). The period is as for
/// `statistics.listening`, of at most 366 dates, and so are the dates given, `kept-from`, the dates marked
/// `unreadable` and `more-from`: one answer reads at most a megabyte of records, and the rules and the switching it
/// sums are of the dates it gives, so that a dashboard adds the answers of a long period up.
///
/// The node counts these only while the profile's statistics are counted (`statistics`, as `history.status` says it):
/// what the profile did while they were off is not counted, and a profile whose statistics are not counted now answers
/// with what was counted before. Nor are the presses of the last quarter of an hour, which the node has not yet added
/// to the totals. The totals of a day name at most a hundred rules; the presses of those the day met after them count
/// to `other`. Who may ask is as for `statistics.listening`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsBlocked")]
pub struct Blocked {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    pub from: String,
    pub to: String,
}

impl Operation for Blocked {
    const NAME: &'static str = "statistics.blocked";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::ViewProfile;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = BlockedCounts;
}

/// The presses a rule refused a profile, and the locked switching.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsBlockedCounted")]
pub struct BlockedCounts {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    /// Whether the node counts the profile's statistics now, of which these totals are made.
    pub statistics: Counting,
    /// As in `statistics.listening`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept_from: Option<String>,
    /// Each date given, oldest first, with how many presses a rule refused on it; a date whose totals the node could
    /// not read is marked so, without a number.
    pub days: Vec<DayBlocked>,
    /// The rules that refused presses on the dates given, most first, the key deciding a tie.
    pub rules: Vec<RuleBlocked>,
    /// The refused presses of rules a day did not name, past the hundred it names.
    pub other: u64,
    /// The switching locked on the dates given.
    pub switching: Switching,
    /// As in `statistics.listening`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreadable: Option<u64>,
    /// As in `statistics.listening`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more_from: Option<String>,
}

/// How many presses a rule refused on a household date; none where the node could not read the date's totals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsBlockedDay")]
pub struct DayBlocked {
    pub date: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<u64>,
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub unreadable: bool,
}

/// A rule, by its key, with the presses it refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsBlockedRule")]
pub struct RuleBlocked {
    #[schemars(with = "String")]
    pub rule: ConfigKey,
    pub presses: u64,
}

/// How often wrong PINs locked a station's switching to profiles with a PIN while the profile was active (`locked`),
/// and how often a press then asked for such a profile while it was locked (`refused`); which profile is not counted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsSwitching")]
pub struct Switching {
    pub locked: u64,
    pub refused: u64,
}

/// `statistics.limits`: how far a profile's counters of limits got on each household date of a period, with the limit
/// a rule compared each with (F-STAT-3, ADR 0017), for a chart of the use of limits. The period and what the answer
/// gives of it, the switch of statistics and who may ask are as for `statistics.blocked`.
///
/// A counter's count goes to the totals once its date has ended, also where the node was off at midnight, so the
/// present date has none; a counter that counted nothing on a date has none there. The count is the
/// counter's at the end of the date, in items or in whole minutes; the limit is the least count a rule compared it with
/// then, and is missing where no rule did. The totals of a day name at most a hundred counters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsLimits")]
pub struct Limits {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    pub from: String,
    pub to: String,
}

impl Operation for Limits {
    const NAME: &'static str = "statistics.limits";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::ViewProfile;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = LimitDays;
}

/// How far a profile's counters got, day by day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsLimitDays")]
pub struct LimitDays {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    /// Whether the node counts the profile's statistics now, of which these totals are made.
    pub statistics: Counting,
    /// As in `statistics.listening`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept_from: Option<String>,
    /// Each date given, oldest first, with its counters in the order of their keys; none on a date that counted none,
    /// and a date whose totals the node could not read is marked so.
    pub days: Vec<DayLimits>,
    /// As in `statistics.listening`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreadable: Option<u64>,
    /// As in `statistics.listening`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more_from: Option<String>,
}

/// The counters of a household date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsLimitDay")]
pub struct DayLimits {
    pub date: String,
    pub counters: Vec<CounterCounted>,
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub unreadable: bool,
}

/// A counter of limits at the end of a date: its key, its count, whether it counts minutes, and its limit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsCounter")]
pub struct CounterCounted {
    pub counter: String,
    pub count: u32,
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub minutes: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// `statistics.unused`: the placements of the configuration the node runs that no profile counted pressed in a period
/// (F-STAT-3, S-10), so that a dashboard can offer to edit or remove them; `screen.users` says which profiles use a
/// screen before a placement is removed from it. The period is of at most 31 dates, as the answer reads every day of
/// each profile it counts, and is otherwise as for `statistics.listening`; a longer one is the placements unused in each
/// of its parts.
///
/// It counts the profiles that the caller may view and whose statistics the node counts now, as `history.status` says
/// it: the one `profile` names, or without it every such profile, which the answer names (`profiles`); those the caller
/// may view whose statistics are not counted are named apart (`not-counted`), as their presses are not recorded. A
/// placement is listed where a profile counted sees it, on a screen attached to the profile or of a mode, and not
/// hidden for it, and none of those profiles pressed it on a date given. A placement that a profile not counted sees is
/// not listed, as nothing says whether that profile pressed it: the answer counts those a profile counted sees too
/// (`seen-not-counted`), so that a dashboard can say why they are missing. A placement added during the period, and one of a profile whose statistics were switched on
/// during it, may be listed though it was not there to press before. Presses of the last quarter of an hour are not yet
/// counted. A profile's day whose totals the node could not read, or that counted presses past the 500 placements a day
/// names, cannot say that a placement was not pressed: the answer counts them (`unreadable`, `past-named`), and a
/// placement it lists may have been pressed then. A period with no date given lists no placement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsUnused")]
pub struct Unused {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub profile: Option<ConfigKey>,
    pub from: String,
    pub to: String,
}

impl Operation for Unused {
    const NAME: &'static str = "statistics.unused";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::ViewProfile;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = UnusedPlacements;
}

/// The placements no profile counted pressed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsUnusedPlacements")]
pub struct UnusedPlacements {
    /// The profile asked about, where the call named one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub profile: Option<ConfigKey>,
    /// The profiles whose presses are counted, in the order of their keys.
    #[schemars(with = "Vec<String>")]
    pub profiles: Vec<ConfigKey>,
    /// The profiles the caller may view whose statistics are not counted now, in the order of their keys.
    #[schemars(with = "Vec<String>")]
    pub not_counted: Vec<ConfigKey>,
    /// As in `statistics.listening`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept_from: Option<String>,
    /// The first and the last date given: those of the period from the first one kept to the last that is not after
    /// the present date. Missing where the period has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<String>,
    /// The placements not pressed, by screen and placement in the order of their keys.
    pub placements: Vec<UnusedPlacement>,
    /// How many days of the profiles counted the node could not read the totals of; missing where it read every one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreadable: Option<u64>,
    /// How many days of the profiles counted had presses on more placements than a day names; missing where none had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub past_named: Option<u64>,
    /// How many placements that a profile counted sees are not listed because a profile named in `not-counted` sees
    /// them too; missing where there are none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_not_counted: Option<u64>,
}

/// A placement not pressed: its screen and its key, what it reads, as its label or the title of its item where the
/// node knows it, and the profiles counted that see it, in the order of their keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "StatisticsUnusedPlacement")]
pub struct UnusedPlacement {
    #[schemars(with = "String")]
    pub screen: ConfigKey,
    pub placement: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[schemars(with = "Vec<String>")]
    pub profiles: Vec<ConfigKey>,
}

/// `history.status`: what the node keeps of a profile's history and statistics (F-STAT-1, F-STAT-5, F-STAT-6): whether
/// it records them now, the household's switches and periods, the oldest household date of the plays it still keeps
/// and of their totals, and the first dates the household keeps as of the present date, before which the node erases
/// what it holds at its next trim. Who may ask is as for `history.list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "HistoryStatus")]
pub struct Status {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
}

impl Operation for Status {
    const NAME: &'static str = "history.status";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::ViewProfile;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Kept;
}

/// What the node keeps of a profile's history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "HistoryKept")]
pub struct Kept {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    /// Whether the node records what the profile listens to now.
    pub history: Recording,
    /// Whether the node counts what the profile does now (presses, refused presses, locks and the counts of limits).
    pub statistics: Counting,
    /// The household's switches: history and statistics are kept for no profile while they are off.
    pub household: Switches,
    /// How long the household keeps plays (`detail`) and their totals (`totals`), as the configuration writes a
    /// period: `90d`, `3y`, or `none` for plays kept only until the totals are made of them.
    pub retention: Retention,
    /// The household date of the oldest play the history keeps; missing where it keeps none with a date.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oldest_play: Option<String>,
    /// The oldest household date with totals; missing where there are none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oldest_totals: Option<String>,
    /// The first household dates of plays and of totals that the household keeps as of the present date; missing
    /// while the node does not go by that date: it knows none, or waits to trust one its clock jumped ahead to, by
    /// which it erases nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keeps_from: Option<KeepsFrom>,
}

/// Whether the node counts a profile's statistics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(rename = "StatisticsCounting")]
pub enum Counting {
    /// What the profile does is counted.
    Counted,
    /// Nothing is counted for the profile: the household's statistics are off, or its history, or the profile's.
    NotCounted,
}

/// The household's switches of history and statistics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "HistorySwitches")]
pub struct Switches {
    pub history: bool,
    pub statistics: bool,
}

/// The household's periods of retention.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "HistoryRetention")]
pub struct Retention {
    pub detail: String,
    pub totals: String,
}

/// The first household dates the household keeps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "HistoryKeepsFrom")]
pub struct KeepsFrom {
    pub today: String,
    pub detail: String,
    pub totals: String,
}
