//! Favourites marked at a source's account, or taken away there (row C2 of plan 0.4; [`Effect::MarkFavourite`]).
//!
//! A mark is asked of the source at once, as a press to play is. One the source cannot take now is kept, in memory
//! only, as the latest wish for its source, account and item: a later wish for the same item takes its place, and the
//! latest is always sent, since a mark asked twice is made once and the node cannot know what the account has
//! meanwhile. A source that answers `rate-limited` to a mark holds back the marks of that account for the seconds it
//! said, and nothing else of the source: its other calls are asked as before. A source that answers `timeout` is asked
//! again as time goes by. What is kept is sent once the wait is over, the oldest first, for [`MARK_KEPT_FOR`] at most,
//! and no more than [`MARKS_KEPT`] are kept; the permission and the profile's wish, under the modes it was made under
//! and those of the stations where the profile is active now, are read again before each send. The log says at each
//! step where the favourite is: kept to be sent, written, or given up, and then where it stays.
//!
//! [`Effect::MarkFavourite`]: jukelet_core::Effect::MarkFavourite

use super::{MARK_KEPT_FOR, MARKS_KEPT, Node};
use jukelet_core::config::SourcePermission;
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::types::Error as PluginError;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

/// A source, an account of it (none for a source without accounts) and an item at it.
type At = (ConfigKey, Option<String>, ItemId);

/// The marks the node keeps to send, and the waits that sources asked for marks of an account.
#[derive(Default)]
pub(super) struct Marks {
    wishes: BTreeMap<At, Wish>,
    waits: BTreeMap<(ConfigKey, Option<String>), Duration>,
    /// How many wishes were kept or replaced: each takes the next number, which orders wishes of the same age.
    made: u64,
}

/// The latest wish for an item at an account that could not be sent yet.
#[derive(Debug, Clone)]
struct Wish {
    /// Whether the item is to be marked or the mark taken away.
    favourite: bool,
    /// Who changed the favourite last, and the modes under which the profile's wish is read again.
    profile: ConfigKey,
    modes: Vec<Option<ConfigKey>>,
    /// The item's identifier at its source.
    external: String,
    /// Whether the source was asked for it and answered `timeout`: with no way in the contract to take a question
    /// back, the source may still make the change it was asked for after the wish is given up.
    asked: bool,
    /// The order of the press that made it among those of the same age, the first lowest.
    number: u64,
    /// How long it has been kept, and why it waits, as `, as …`, for the log when it is given up.
    kept: Duration,
    why: &'static str,
}

/// What a mark does, for the log.
fn what(favourite: bool) -> &'static str {
    match favourite {
        true => "marked as a favourite",
        false => "taken away from the favourites",
    }
}

/// Where the favourite stays when a mark was not written, for the log.
fn stays(favourite: bool) -> &'static str {
    match favourite {
        true => "it stays a favourite on the node only",
        false => "the node took it away, and it stays a favourite at the account",
    }
}

fn whose(account: &Option<String>) -> String {
    account
        .as_ref()
        .map_or_else(String::new, |account| format!(" '{account}'"))
}

impl Node {
    /// A favourite that `profile` changed, to be changed at the account the profile hears the item with too, under
    /// `modes` ([`Effect::MarkFavourite`](jukelet_core::Effect::MarkFavourite)).
    pub(super) fn mark_favourite(
        &mut self,
        profile: ConfigKey,
        modes: Vec<Option<ConfigKey>>,
        item: ItemId,
        favourite: bool,
    ) {
        let at = (self.config.items.iter())
            .find(|known| known.id == item)
            .map(|known| (known.source.clone(), known.external.clone()))
            .or_else(|| self.entries_at.get(&item).cloned());
        // An item the node has no title for is named by its identifier.
        let title = (self.titles.get(&item).cloned()).unwrap_or_else(|| item.to_string());
        let what = what(favourite);
        let Some((source, external)) = at else {
            self.log.push(format!(
                "the node does not know where '{title}' is at its source any more; it was not {what} at the \
                 account of '{profile}', only on the node"
            ));
            return;
        };
        if !self.may_mark(&source) {
            self.log.push(format!(
                "source '{source}' has not the permission 'favourites': '{title}' was not {what} at the account \
                 of '{profile}', only on the node"
            ));
            return;
        }
        // A source without accounts has no behaviour that names one, and is asked for no account.
        let accounts: BTreeSet<Option<String>> = (modes.iter())
            .map(|mode| {
                (self.core)
                    .account_of_profile(&source, &profile, mode.as_ref(), item)
                    .map(|account| account.to_string())
            })
            .collect();
        if accounts.len() > 1 {
            let named = (accounts.iter()).map(whose).collect::<Vec<_>>().join(",");
            self.log.push(format!(
                "source '{source}': the modes of the stations where '{profile}' is active name different accounts \
                 ({}): '{external}' was not {what} at any of them, only on the node",
                named.trim_start()
            ));
            return;
        }
        let account = accounts.into_iter().next().flatten();
        let at = (source.clone(), account.clone(), item);
        if let Some(wish) = self.marks.wishes.get_mut(&at) {
            // The latest wish takes the place of the one kept, and is sent in its turn.
            let kept = self::what(wish.favourite);
            wish.favourite = favourite;
            wish.profile = profile.clone();
            wish.modes = modes;
            wish.kept = Duration::ZERO;
            self.marks.made += 1;
            wish.number = self.marks.made;
            self.log.push(format!(
                "source '{source}': '{external}' is kept to be {what} at the account{} for '{profile}', in place \
                 of being {kept} there",
                whose(&account)
            ));
            return;
        }
        if self.marks.wishes.len() >= MARKS_KEPT
            && let Some(oldest) = (self.marks.wishes.iter())
                .min_by_key(|(_, wish)| (std::cmp::Reverse(wish.kept), wish.number))
                .map(|(at, _)| at.clone())
        {
            self.give_up_mark(&oldest, &format!(": more than {MARKS_KEPT} marks waited"));
        }
        self.marks.made += 1;
        let wish = Wish {
            number: self.marks.made,
            favourite,
            profile: profile.clone(),
            modes,
            external: external.clone(),
            asked: false,
            kept: Duration::ZERO,
            why: ", as the source asked the marks of the account to wait",
        };
        self.marks.wishes.insert(at.clone(), wish);
        match self.marks.waits.get(&(source.clone(), account.clone())) {
            None => self.send_mark(at),
            Some(left) => self.log.push(format!(
                "source '{source}' asked the marks of the account{} to wait: '{external}' is kept to be {what} \
                 there for '{profile}' in {} s",
                whose(&account),
                left.as_secs().max(1)
            )),
        }
    }

    /// Time went by: the waits of marks get shorter, what was kept too long is given up, and what no wait holds
    /// back any more is sent, the oldest first.
    pub(super) fn wait_for_marks(&mut self, elapsed: Duration) {
        (self.marks.waits).retain(|_, left| {
            *left = left.saturating_sub(elapsed);
            !left.is_zero()
        });
        let mut old = Vec::new();
        for (at, wish) in &mut self.marks.wishes {
            wish.kept += elapsed;
            if wish.kept > MARK_KEPT_FOR {
                old.push((at.clone(), wish.why));
            }
        }
        for (at, why) in old {
            let within = format!(" within {} min{why}", MARK_KEPT_FOR.as_secs() / 60);
            self.give_up_mark(&at, &within);
        }
        let mut due: Vec<((std::cmp::Reverse<Duration>, u64), At)> = (self.marks.wishes.iter())
            .map(|(at, wish)| ((std::cmp::Reverse(wish.kept), wish.number), at.clone()))
            .collect();
        due.sort_by_key(|(order, _)| *order);
        for (_, at) in due {
            if !self.marks.waits.contains_key(&(at.0.clone(), at.1.clone())) {
                self.send_mark(at);
            }
        }
    }

    /// The account of a source was signed out, or signed in after it was not: what was kept for it is not sent,
    /// for `why`, as `: …`, which the log says.
    pub(super) fn forget_marks(&mut self, source: &ConfigKey, account: &str, why: &str) {
        let of: Vec<At> = (self.marks.wishes.keys())
            .filter(|(at, kept, _)| at == source && kept.as_deref() == Some(account))
            .cloned()
            .collect();
        for at in of {
            self.give_up_mark(&at, why);
        }
        (self.marks.waits)
            .retain(|(at, kept), _| !(at == source && kept.as_deref() == Some(account)));
    }

    /// Gives up every mark that is kept, for `why`, as `: …`.
    pub(super) fn give_up_marks(&mut self, why: &str) {
        let kept: Vec<At> = self.marks.wishes.keys().cloned().collect();
        for at in kept {
            self.give_up_mark(&at, why);
        }
    }

    /// Whether the household lets `source` change favourites at its service.
    fn may_mark(&self, source: &ConfigKey) -> bool {
        (self.config.sources.get(source))
            .is_some_and(|written| written.permissions.contains(&SourcePermission::Favourites))
    }

    /// Asks the source for a mark that is kept, and keeps it again if it cannot be done yet.
    fn send_mark(&mut self, at: At) {
        let Some(wish) = self.marks.wishes.get(&at).cloned() else {
            return;
        };
        let (source, account, item) = &at;
        let Wish {
            favourite,
            ref profile,
            ref external,
            ..
        } = wish;
        let (what, whose) = (what(favourite), whose(account));
        if !self.config.sources.contains_key(source) {
            self.give_up_mark(&at, ": its source is no longer in the configuration");
            return;
        }
        if !self.may_mark(source) {
            self.give_up_mark(
                &at,
                ": its source has not the permission 'favourites' any more",
            );
            return;
        }
        // The wish holds under the modes the change was made under, and under those of the stations where the
        // profile is active now: a mode started meanwhile that wants no marks stops one not yet written.
        let now = self.core.modes_where_active(profile);
        let wished = |mode: &Option<ConfigKey>| {
            (self.core).favourite_to_account(profile, mode.as_ref(), *item)
        };
        let refused = match (wish.modes.iter()).all(wished) {
            false => Some("'core.favourite.to-account' does not say so any more".to_owned()),
            true => (now.iter()).find(|mode| !wished(mode)).map(|mode| match mode {
                Some(mode) => format!(
                    "the mode '{mode}' of a station where '{profile}' is active now wants no marks at the account"
                ),
                None => format!("'core.favourite.to-account' says no where '{profile}' is active now"),
            }),
        };
        if let Some(refused) = refused {
            self.give_up_mark(&at, &format!(": {refused}"));
            return;
        }
        // The account is the one the profile hears the item with at the send, under the same modes: a mark kept for
        // another account, or for one the configuration no longer has, is not sent.
        let configured = |kept: &str| {
            (self.config.sources.get(source))
                .is_some_and(|written| written.accounts.keys().any(|key| key.as_str() == kept))
        };
        if let Some(kept) = account
            && !configured(kept)
        {
            self.give_up_mark(&at, ": the account is no longer in the configuration");
            return;
        }
        let hears = |modes: &[Option<ConfigKey>]| -> BTreeSet<Option<String>> {
            (modes.iter())
                .map(|mode| {
                    (self.core)
                        .account_of_profile(source, profile, mode.as_ref(), *item)
                        .map(|account| account.to_string())
                })
                .collect()
        };
        let kept = BTreeSet::from([account.clone()]);
        let (then, now) = (hears(&wish.modes), hears(&now));
        let other = match (now != kept, then != kept) {
            (true, _) => Some((now, "")),
            (false, true) => Some((then, " under the modes it was changed under")),
            (false, false) => None,
        };
        if let Some((accounts, under)) = other {
            let named = (accounts.iter())
                .map(self::whose)
                .collect::<Vec<_>>()
                .join(",");
            let which = match accounts.len() {
                1 => "the account",
                _ => "the accounts",
            };
            let why = format!(": '{profile}' hears it with {which}{named}{under} now");
            self.give_up_mark(&at, &why);
            return;
        }
        let answer = match self.sources.get_mut(source) {
            Some(instance) => {
                (instance.plugin).set_favourite(external.clone(), favourite, account.clone())
            }
            None => Err(PluginError::Other(format!(
                "there is no source '{source}' any more"
            ))),
        };
        match answer {
            Ok(()) => {
                self.marks.wishes.remove(&at);
                self.log.push(format!(
                    "source '{source}': '{external}' {what} at the account{whose} of '{profile}'"
                ));
            }
            // Asked again at the next step: the answer is on its way.
            Err(PluginError::Timeout) => {
                if let Some(kept) = self.marks.wishes.get_mut(&at) {
                    kept.why = ", as the source did not answer";
                    if !std::mem::replace(&mut kept.asked, true) {
                        self.log.push(format!(
                            "source '{source}' has not answered yet: '{external}' is kept to be {what} at the \
                             account{whose} for '{profile}', and asked again"
                        ));
                    }
                }
            }
            // Neither the plugin's own count nor its service's wait is told apart in the contract: the source asks
            // the marks of this account to wait, and nothing else of it waits for that.
            Err(PluginError::RateLimited(seconds)) => {
                let wait = Duration::from_secs(u64::from(seconds.max(1)));
                let held = (self.marks.waits)
                    .entry((source.clone(), account.clone()))
                    .or_default();
                *held = (*held).max(wait);
                if let Some(kept) = self.marks.wishes.get_mut(&at) {
                    kept.why = ", as the source asked the marks of the account to wait";
                }
                self.log.push(format!(
                    "source '{source}' asks the marks of the account{whose} to wait {seconds} s: '{external}' is \
                     kept to be {what} there for '{profile}' then"
                ));
            }
            Err(error) => {
                let why = format!(": {error:?}");
                self.give_up_mark(&at, &why);
            }
        }
    }

    /// Drops a mark that is kept, and says why in the log (`why` follows the account, as `: …` or ` within …`) and
    /// where the favourite stays.
    fn give_up_mark(&mut self, at: &At, why: &str) {
        let Some(wish) = self.marks.wishes.remove(at) else {
            return;
        };
        let (source, account, _) = at;
        let unless = match wish.asked {
            true => ", unless the source still makes the change it was asked for before",
            false => "",
        };
        self.log.push(format!(
            "source '{source}': '{}' was not {} at the account{} of '{}'{why}; {}{unless}",
            wish.external,
            what(wish.favourite),
            whose(account),
            wish.profile,
            stays(wish.favourite)
        ));
    }
}
