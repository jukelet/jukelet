//! The tokens of a signed-in account and where they are kept (F-SRC-9, F-CFG-10).
//!
//! The service gives an access token that lasts an hour and a refresh token that gives further ones. The refresh
//! token ends six months after the listener signed in, whatever is done with it meanwhile, and does not say when it
//! was given: the day of the sign-in is kept beside it, since nothing else tells when it runs out.

use serde::{Deserialize, Serialize};

const DAY: u64 = 24 * 60 * 60;

/// How long a sign-in is taken to hold. The service says "6 months" and no number of days; the shortest six months
/// of a calendar are 181 days, and the node counts 180, so that it never names a day later than the service's.
pub const SIGN_IN_HOLDS: u64 = 180 * DAY;

/// How long before its end a sign-in is said to end soon, so that a household signs in again on a day it chooses
/// (S-19, R-01: "some weeks before expiry").
pub const SOON: u64 = 21 * DAY;

/// The tokens of one account, as they are kept. What a later version keeps beside them is passed over when an
/// earlier one reads them, so that going back a version does not sign every account out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub access: String,
    /// When the access token ends, in seconds since 1970.
    pub access_until: u64,
    pub refresh: String,
    /// When the listener signed in, in seconds since 1970: the six months count from here.
    pub signed_in: u64,
    /// What the listener allowed, as the service wrote it.
    #[serde(default)]
    pub scope: String,
    /// Whether the clock was not to be trusted when `signed_in` was read off it: the day the sign-in ends is
    /// then not known, and none is said.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub day_unsure: bool,
    /// The client ID of the app the listener signed in to: tokens are an app's, and those of another app are not
    /// a sign-in for this one. None in what was kept before this was recorded, which is taken for the app's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
}

/// Tokens are not shown.
impl core::fmt::Debug for Kept {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "Kept {{ signed_in: {}, access_until: {}, .. }}",
            self.signed_in, self.access_until
        )
    }
}

/// How a sign-in stands at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// It holds for this many whole days more.
    Holds { days: u64 },
    /// It ends within [`SOON`]: in this many whole days.
    EndsSoon { days: u64 },
    /// The day it was taken to end has come. The service decides: the tokens are used until it refuses them.
    Due,
    /// It holds, and the day it ends is not known: the clock was not to be trusted when the listener signed in.
    DayUnknown,
}

impl Kept {
    /// When the sign-in is taken to end, in seconds since 1970; none when the time of the sign-in was read off a
    /// clock that was not to be trusted. The six months count from the sign-in and a renewal does not say when
    /// that was, so a later reading of a better clock does not give the day: a day counted from then would be
    /// later than the service's.
    pub fn ends(&self) -> Option<u64> {
        (!self.day_unsure).then(|| self.signed_in.saturating_add(SIGN_IN_HOLDS))
    }

    /// How the sign-in stands at `now`, in seconds since 1970.
    pub fn standing(&self, now: u64) -> Standing {
        let Some(ends) = self.ends() else {
            return Standing::DayUnknown;
        };
        match ends.checked_sub(now) {
            None | Some(0) => Standing::Due,
            Some(left) if left <= SOON => Standing::EndsSoon { days: left / DAY },
            Some(left) => Standing::Holds { days: left / DAY },
        }
    }

    /// The tokens as one text, for a store that keeps texts.
    pub fn to_text(&self) -> String {
        serde_json::to_string(self).expect("tokens are text and numbers")
    }

    /// The tokens out of the text of [`Kept::to_text`]; the reason says nothing of the text.
    pub fn from_text(text: &str) -> Result<Self, String> {
        serde_json::from_str(text)
            .map_err(|error| format!("the kept tokens cannot be read ({:?})", error.classify()))
    }
}

/// Where the tokens of the accounts are kept: one text for each account, by the key the configuration gives the
/// account. The host keeps them with the node's identity data, which is written whole and readable by the service's
/// user only, as the secrets of HTTP requests are (F-CFG-10); never in a configuration file.
pub trait TokenStore {
    /// The text kept for an account, if any.
    fn load(&self, account: &str) -> Result<Option<String>, String>;
    /// Keeps the text for an account, in place of what was kept.
    fn save(&mut self, account: &str, text: &str) -> Result<(), String>;
    /// Forgets what is kept for an account; nothing kept is no failure.
    fn clear(&mut self, account: &str) -> Result<(), String>;
    /// Why what is kept here ends with the program, in words for the household, if it does: a store that takes
    /// every text and loses all of them at a restart says so, since no failure of `save` would.
    fn ends_with_the_program(&self) -> Option<String> {
        None
    }
}

/// A store in the memory of the program, for tests and for a node without a state folder, whose sign-ins end with
/// it.
#[derive(Debug, Default, Clone)]
pub struct InMemory(std::collections::BTreeMap<String, String>);

impl TokenStore for InMemory {
    fn load(&self, account: &str) -> Result<Option<String>, String> {
        Ok(self.0.get(account).cloned())
    }

    fn save(&mut self, account: &str, text: &str) -> Result<(), String> {
        self.0.insert(account.to_owned(), text.to_owned());
        Ok(())
    }

    fn clear(&mut self, account: &str) -> Result<(), String> {
        self.0.remove(account);
        Ok(())
    }

    fn ends_with_the_program(&self) -> Option<String> {
        Some("it is in the program's memory only".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept() -> Kept {
        Kept {
            access: "made-up-access".into(),
            access_until: 1_000_000 + 3600,
            refresh: "made-up-refresh".into(),
            signed_in: 1_000_000,
            scope: "user-library-read".into(),
            day_unsure: false,
            app: None,
        }
    }

    #[test]
    fn a_sign_in_stamped_by_a_clock_that_was_not_trusted_has_no_day() {
        let unsure = Kept {
            day_unsure: true,
            ..kept()
        };
        assert_eq!(unsure.ends(), None);
        // However long ago the clock says it was: neither a day nor "due" is said of it.
        for days in [0, 100, 179, 180, 400] {
            assert_eq!(
                unsure.standing(unsure.signed_in + days * DAY),
                Standing::DayUnknown
            );
        }
        assert_eq!(Kept::from_text(&unsure.to_text()), Ok(unsure));
        // What was kept before this was recorded is taken for sure, and a sure sign-in is written as before.
        assert!(!kept().to_text().contains("day_unsure"));
        assert_eq!(Kept::from_text(&kept().to_text()), Ok(kept()));
        assert_eq!(kept().ends(), Some(1_000_000 + SIGN_IN_HOLDS));
    }

    #[test]
    fn a_sign_in_ends_soon_three_weeks_before_and_is_due_after_180_days() {
        let kept = kept();
        let at = |days: u64, seconds: u64| kept.standing(kept.signed_in + days * DAY + seconds);
        assert_eq!(at(0, 0), Standing::Holds { days: 180 });
        assert_eq!(at(158, DAY - 1), Standing::Holds { days: 21 });
        assert_eq!(at(159, 0), Standing::EndsSoon { days: 21 });
        assert_eq!(at(179, 0), Standing::EndsSoon { days: 1 });
        assert_eq!(at(179, DAY - 1), Standing::EndsSoon { days: 0 });
        assert_eq!(at(180, 0), Standing::Due);
        assert_eq!(at(400, 0), Standing::Due);
        // A clock set before the sign-in does not shorten it.
        assert_eq!(kept.standing(0), Standing::Holds { days: 191 });
    }

    #[test]
    fn tokens_are_kept_as_text_and_never_shown() {
        let kept = kept();
        assert_eq!(Kept::from_text(&kept.to_text()), Ok(kept.clone()));
        let shown = format!("{kept:?}");
        assert!(!shown.contains("made-up"), "{shown}");
        let failed = Kept::from_text("{\"access\":\"made-up-access\"").unwrap_err();
        assert!(!failed.contains("made-up"), "{failed}");
        // What a later version wrote beside them is passed over.
        let later = kept.to_text().replacen('{', "{\"kept_by\":2,", 1);
        assert_eq!(Kept::from_text(&later), Ok(kept.clone()));

        let mut store = InMemory::default();
        assert_eq!(store.load("family"), Ok(None));
        store.save("family", &kept.to_text()).unwrap();
        assert_eq!(store.load("family"), Ok(Some(kept.to_text())));
        store.clear("family").unwrap();
        store.clear("family").unwrap();
        assert_eq!(store.load("family"), Ok(None));
    }
}
