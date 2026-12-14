//! The setup of a node without users and the operations on its users and their tokens (ADR 0023), as the API asks for
//! them.
//!
//! A node that has no user waits for its first administrator: it makes a setup code ([`SetupCode`]), says it in its
//! log and on its console, and shows it on its control surfaces when the page of the setup asks for it. Whoever enters
//! the code with a name and a password makes the first administrator, and from then on the node makes no code while it
//! has a user. After [`WRONG_ENTRIES`] wrong codes it makes a new one and says it again.
//!
//! Whether the node waits is worked out from its users at each call, as they are read at each call: they may change
//! outside the node, by another program or by hand. A node whose users are all gone waits again: the next call that
//! asks makes a new code and says it, and until the node has a user, only the setup code makes one. Each code the node
//! makes is written to the audit trail first, by the node itself: `setup-code-made` as it begins to wait, and
//! `setup-code-replaced` in place of one entered wrong too often. One the trail cannot record is not made, and the node
//! tries again at the next call that asks; the log says the failure once, until the trail takes an entry again.
//!
//! The operations of the setup are open to anyone while the node waits for its first administrator, and to a signed-in
//! caller after; those on users need the permission to administer the node, but a user's own password, which the user
//! may change too. A change of a user's password ends the user's other sessions, as [`Users::set_password`] says.
//!
//! A signed-in user makes, lists and revokes its own tokens, and one that may administer the node lists and revokes
//! every user's; making or revoking one with a token is refused until a person can confirm it
//! ([`jukelet_api::ByToken::Confirmed`]). A token's making and revoking are traced as a change of the users is,
//! never with its secret, and each command a token calls is counted before the node checks it, and written with the
//! others of its token and command once an hour ([`Node::token_used`]).
//!
//! What changes the users is written to the audit trail with who asked: the user's name, and its role where it got one,
//! never a password or the setup code. The entry is written once the change is found possible and before the users are
//! kept, as a change of the configuration's is: a change the trail cannot record is not made (`not-audited`), and one
//! whose users then cannot be kept is followed by an entry `users-not-changed`. A change that changes nothing, as a
//! role a user has already, and a refused one, as a wrong setup code, write nothing.

use super::Node;
use crate::caller::Caller;
use crate::setup::{SetupCode, WRONG_ENTRIES};
use crate::users::{Refused, TokenTime, Trace, User, Users, Wanted};
use jukelet_api::audit::Audited;
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::setup::{FinishSetup, SetupNeeded, SetupStatus, ShowSetupCode};
use jukelet_api::token::{
    DAYS, DAYS_MOST, ListTokens, MadeToken, MakeToken, RevokeToken, TokenList,
};
use jukelet_api::user::{CreateUser, ListUsers, RemoveUser, SetPassword, SetRole, UserList};
use jukelet_core::{Input, Notice};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

/// How long after the first of them the calls of one token to one command are written to the audit trail as one entry.
pub(crate) const TOKEN_USES_FOR: Duration = Duration::from_secs(60 * 60);

/// The calls made with tokens that the audit trail does not have yet, by user, token and command.
pub(crate) type TokenUses = BTreeMap<(String, String, String), Uses>;

/// The calls of one token to one command that the audit trail does not have yet.
#[derive(Debug)]
pub(crate) struct Uses {
    calls: u64,
    /// When the first was made, in milliseconds since 1970 in UTC.
    since: u64,
    /// How long the node had run when they are next written.
    due: Duration,
}

/// How long the control surfaces show the setup code when the page of the setup asks.
pub const SHOWN_FOR_MILLIS: u64 = 120_000;

/// Where the setup of a node stands.
#[derive(Debug, Default)]
pub(super) struct Setup {
    /// The code that makes the first administrator, while the node waits for one and has made it.
    code: Option<SetupCode>,
    /// How many wrong codes were entered since the code was made: [`WRONG_ENTRIES`] once the code is void, until the
    /// next is made.
    wrong: u32,
    /// Whether the last code tried could not be written to the audit trail, which the log said.
    unrecorded: bool,
}

impl Node {
    /// Gives the node the place where its users are kept, in place of its memory, where a node keeps them without
    /// being given one. A node that has no user there makes its setup code and says it, in its log and on its console
    /// ([`take_console`](Self::take_console)).
    pub fn use_users(&mut self, users: Users) {
        self.users = users;
        self.setup = Setup::default();
        if let Err(error) = self.needs_setup() {
            self.log.push(match error.reason.as_deref() {
                Some("users-not-kept") => format!(
                    "{}; until they can, no one can be set up or sign in",
                    error.message
                ),
                _ => error.message,
            });
        }
    }

    /// Where the node keeps its users and their sessions, for the server that signs them in.
    pub fn users(&self) -> Users {
        self.users.clone()
    }

    /// The lines for the console of the program that runs the node since the last call: the setup code, each time
    /// one is made. A program prints them where whoever started it reads, as on standard output.
    pub fn take_console(&mut self) -> Vec<String> {
        std::mem::take(&mut self.console)
    }

    /// Whether the node waits for its first administrator: it has no user now. A node that waits has its setup code,
    /// made and said if it had none; a node that has a user has none, and its surfaces no longer show one.
    pub(crate) fn needs_setup(&mut self) -> Result<bool, Error> {
        if self.users.any().map_err(not_kept)? {
            self.setup.wrong = 0;
            if self.setup.code.take().is_some() {
                self.step(Input::EndNotice);
                self.pump();
            }
            return Ok(false);
        }
        self.setup_code()?;
        Ok(true)
    }

    /// The setup code; if there is none, a new one: the audit trail is told, and then the code is made and said. It is
    /// the code the node begins to wait with, or the one in place of a code entered wrong too often. A code the trail
    /// cannot record is not made; the log says so once, until the trail takes one.
    fn setup_code(&mut self) -> Result<SetupCode, Error> {
        if let Some(code) = &self.setup.code {
            return Ok(code.clone());
        }
        let code = new_code()?;
        let what = match self.setup.wrong >= WRONG_ENTRIES {
            true => Audited::SetupCodeReplaced {
                wrong: self.setup.wrong,
            },
            false => Audited::SetupCodeMade,
        };
        let say = !self.setup.unrecorded;
        let written = self.audit_saying(&Caller::local(), what, say);
        self.setup.unrecorded = written.is_none();
        if written.is_none() {
            return Err(Error {
                kind: ErrorKind::Unavailable,
                message: "no setup code was made: the audit trail could not record it; the node's log says why"
                    .into(),
                reason: Some("not-audited".into()),
            });
        }
        Ok(self.say_code(code))
    }

    /// Takes `code` for the setup code and says it.
    fn say_code(&mut self, code: SetupCode) -> SetupCode {
        // The one place the code is said in words, where only someone at the device reads it.
        let said = format!(
            "No one is set up yet. Open Jukelet's web page and enter the setup code {}.",
            code.shown()
        );
        self.log.push(said.clone());
        self.console.push(said);
        self.setup.code = Some(code.clone());
        self.setup.wrong = 0;
        code
    }

    /// `setup.status`: whether the node waits for its first administrator.
    pub fn setup_status(&mut self, caller: &Caller) -> Result<SetupNeeded, Error> {
        let needed = self.needs_setup()?;
        crate::permissions::check::<SetupStatus>(caller, Some(needed))?;
        Ok(SetupNeeded { needed })
    }

    /// `setup.show-code`: shows the setup code on every control surface attached now, for two minutes or until a key of
    /// it is pressed.
    pub fn show_setup_code(&mut self, caller: &Caller) -> Result<(), Error> {
        let needed = self.needs_setup()?;
        crate::permissions::check::<ShowSetupCode>(caller, Some(needed))?;
        if !needed {
            return Err(setup_done());
        }
        let code = self.setup_code()?;
        self.step(Input::ShowNotice {
            notice: notice(&code),
            millis: SHOWN_FOR_MILLIS,
        });
        self.pump();
        Ok(())
    }

    /// `setup.finish`: makes the first administrator with the setup code, and writes it to the audit trail. A wrong
    /// code changes no user and is not written.
    pub fn finish_setup(
        &mut self,
        caller: &Caller,
        finish: &FinishSetup,
    ) -> Result<jukelet_api::user::User, Error> {
        let needed = self.needs_setup()?;
        crate::permissions::check::<FinishSetup>(caller, Some(needed))?;
        if !needed {
            return Err(setup_done());
        }
        crate::users::valid_name(&finish.name).map_err(|why| refused(Refused::Name(why)))?;
        crate::users::valid_password(&finish.password)
            .map_err(|why| refused(Refused::Password(why)))?;
        let code = self.setup_code()?;
        if !code.is(&finish.code) {
            self.setup.wrong += 1;
            let left = WRONG_ENTRIES.saturating_sub(self.setup.wrong);
            let message = match left {
                0 => {
                    self.log.push(format!(
                        "the setup code was entered wrong {WRONG_ENTRIES} times: a new one is made in its place"
                    ));
                    // The code guessed at is void now, whether a new one can be made or not.
                    self.setup.code = None;
                    match self.setup_code() {
                        Ok(code) => {
                            self.step(Input::ChangeNotice {
                                notice: notice(&code),
                            });
                            self.pump();
                            format!(
                                "this is not the setup code; after {WRONG_ENTRIES} wrong ones the node made a new one, \
                                 which it shows where it showed the last"
                            )
                        }
                        Err(error) => {
                            self.step(Input::EndNotice);
                            self.pump();
                            format!(
                                "this is not the setup code; after {WRONG_ENTRIES} wrong ones it is void, and no new \
                                 one could be made yet: {}",
                                error.message
                            )
                        }
                    }
                }
                left => format!(
                    "this is not the setup code; after {left} more wrong ones the node makes a new one"
                ),
            };
            return Err(Error {
                kind: ErrorKind::Permission,
                message,
                reason: Some("setup-code-wrong".into()),
            });
        }
        let finished = Audited::SetupFinished {
            user: finish.name.clone(),
        };
        let user = self.traced(caller, finished, |users, trace| {
            users.create_first_traced(&finish.name, &finish.password, trace)
        })?;
        self.setup = Setup::default();
        self.step(Input::EndNotice);
        self.pump();
        self.log.push(format!(
            "'{}' is the node's first administrator; the setup code is no longer valid",
            user.name
        ));
        Ok(api_user(user))
    }

    /// `user.list`: every user, without a password.
    pub fn list_users(&mut self, caller: &Caller) -> Result<UserList, Error> {
        crate::permissions::check::<ListUsers>(caller, None)?;
        let users = self.users.list().map_err(refused)?;
        Ok(UserList {
            users: users.into_iter().map(api_user).collect(),
        })
    }

    /// `user.create`: makes a user, once the node has its first administrator. While the node has no user it is
    /// refused, also when its users were taken away while it runs: its first is made with the setup code.
    pub fn create_user(
        &mut self,
        caller: &Caller,
        create: &CreateUser,
    ) -> Result<jukelet_api::user::User, Error> {
        crate::permissions::check::<CreateUser>(caller, None)?;
        if self.needs_setup()? {
            return Err(refused(Refused::NoUsers));
        }
        let created = Audited::UserCreated {
            user: create.name.clone(),
            role: create.role,
        };
        let user = self.traced(caller, created, |users, trace| {
            users.create_traced(&create.name, create.role.into(), &create.password, trace)
        })?;
        self.log.push(format!(
            "the user '{}' is made, {}",
            user.name,
            role_name(user.role)
        ));
        Ok(api_user(user))
    }

    /// `user.remove`: takes a user away, unless it is the last administrator, and ends its sessions.
    pub fn remove_user(&mut self, caller: &Caller, remove: &RemoveUser) -> Result<(), Error> {
        crate::permissions::check::<RemoveUser>(caller, None)?;
        let removed = Audited::UserRemoved {
            user: remove.name.clone(),
        };
        self.traced(caller, removed, |users, trace| {
            users.remove_traced(&remove.name, trace)
        })?;
        self.log
            .push(format!("the user '{}' is taken away", remove.name));
        Ok(())
    }

    /// `user.set-role`: gives a user another role, unless it is the last administrator, and ends its sessions. The
    /// role it has already changes nothing, ends no session and is not written to the audit trail.
    pub fn set_user_role(&mut self, caller: &Caller, set: &SetRole) -> Result<(), Error> {
        crate::permissions::check::<SetRole>(caller, None)?;
        let role = set.role.into();
        let given = Audited::UserRoleSet {
            user: set.name.clone(),
            role: set.role,
        };
        self.traced(caller, given, |users, trace| {
            users.set_role_traced(&set.name, role, trace)
        })?;
        self.log.push(format!(
            "the user '{}' is {} now",
            set.name,
            role_name(role)
        ));
        Ok(())
    }

    /// `user.set-password`: gives a user a new password, and ends the user's sessions but the one the change is made
    /// in. The password is not said in the log, nor in the audit trail.
    ///
    /// A user who sets its own password gives the one it has, which is checked first: a session alone, as of a browser
    /// left signed in, does not let whoever has it lock the user out. An administrator who sets another user's, this
    /// machine, and `jukeletd user password` on the device, give none.
    pub fn set_user_password(&mut self, caller: &Caller, set: &SetPassword) -> Result<(), Error> {
        crate::permissions::check::<SetPassword>(caller, None)?;
        crate::permissions::may_change_user(caller, &set.name)?;
        if caller.user_name() == Some(set.name.as_str()) {
            let Some(current) = &set.current_password else {
                return Err(Error {
                    kind: ErrorKind::Validation,
                    message: "a user who sets its own password gives the one it has in `current-password`".into(),
                    reason: Some("current-password-needed".into()),
                });
            };
            if self
                .users
                .check(&set.name, current)
                .map_err(refused)?
                .is_none()
            {
                return Err(Error {
                    kind: ErrorKind::Authentication,
                    message: "the password the user has now is not the one given".into(),
                    reason: Some("current-password-wrong".into()),
                });
            }
        }
        let given = Audited::UserPasswordSet {
            user: set.name.clone(),
        };
        let keep = caller.session();
        self.traced(caller, given, |users, trace| {
            users.set_password_traced(&set.name, &set.password, keep, trace)
        })?;
        self.log
            .push(format!("the user '{}' has a new password", set.name));
        Ok(())
    }

    /// `token.make`: makes a token for the caller's user, and gives its secret this once. The token is written to the
    /// audit trail before it is kept, without its secret, and one the trail cannot record is not made.
    pub fn make_token(&mut self, caller: &Caller, make: &MakeToken) -> Result<MadeToken, Error> {
        crate::permissions::check::<MakeToken>(caller, None)?;
        let user = caller.user_name().ok_or_else(|| {
            no_user("a token belongs to a user, and the caller is none: sign in to make one")
        })?;
        let user = user.to_owned();
        let invalid = |message: String| Error {
            kind: ErrorKind::Validation,
            message,
            reason: Some("invalid-token".into()),
        };
        if make.scopes.is_empty() {
            return Err(invalid(
                "a token has one scope at least: `read`, `control` or `administration`".into(),
            ));
        }
        let days = make.days.unwrap_or(DAYS);
        if !(1..=DAYS_MOST).contains(&days) {
            return Err(invalid(format!(
                "a token lasts 1 to {DAYS_MOST} days, not {days}"
            )));
        }
        // A profile the user may not act as is answered as a key that is no profile, so that the answer does not say
        // that it is one.
        let unknown = (make.profiles.iter().flatten())
            .find(|profile| !crate::permissions::may_act_as(caller, profile));
        if let Some(profile) = unknown {
            return Err(Error {
                kind: ErrorKind::Validation,
                message: format!("there is no profile '{profile}' the user may act as"),
                reason: Some("no-such-profile".into()),
            });
        }
        // A node that never had a trusted time judges a token's end by a time that may be far off: a token made then
        // could last far longer than its days once the time is put right.
        if self.time_never_trusted() {
            return Err(Error {
                kind: ErrorKind::Unavailable,
                message: "the node has never had a trusted time, by which a token's end is judged: make the token \
                          once the node has the time from the network, a time source or a clock that kept running"
                    .into(),
                reason: Some("time-never-trusted".into()),
            });
        }
        let at = self.token_time();
        let wanted = Wanted {
            name: &make.name,
            scopes: &make.scopes,
            profiles: make.profiles.as_deref(),
            expires: self.token_end(caller, &user, make.days, at.now),
            within: (caller.token().zip(caller.token_limit()))
                .map(|(name, limit)| crate::users::Asking { name, limit }),
        };
        let made = Audited::TokenMade {
            user: user.clone(),
            name: make.name.clone(),
            scopes: make
                .scopes
                .iter()
                .copied()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            profiles: (make.profiles.as_ref()).map(|profiles| {
                profiles
                    .iter()
                    .cloned()
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect()
            }),
            expires: crate::node::utc(wanted.expires.saturating_mul(1000)),
        };
        let (token, secret) = self.traced(caller, made, |users, trace| {
            users.make_token_traced(&user, &wanted, at, trace)
        })?;
        self.log
            .push(format!("the user '{user}' made the token '{}'", token.name));
        Ok(MadeToken { token, secret })
    }

    /// When a token that `make` makes for the caller's user `user` at `now` ends, in seconds since 1970: `days` after
    /// `now`. One a token makes without its days ends when that token ends, if that is sooner, so that it does not
    /// outlive it: days that would are refused (`token-gives-more`).
    fn token_end(&self, caller: &Caller, user: &str, days: Option<u32>, now: u64) -> u64 {
        let end = now.saturating_add(u64::from(days.unwrap_or(DAYS)) * 24 * 60 * 60);
        let asker = (caller.token()).filter(|_| days.is_none());
        let asker_ends =
            asker.and_then(|name| self.users.token_ends(user, name, now).ok().flatten());
        asker_ends.map_or(end, |ends| end.min(ends))
    }

    /// When the token `make` would make for `caller` now ends, in seconds since 1970, as [`Node::make_token`] would
    /// make it: kept with a call that waits for a person, who is shown it. None for a caller without a user and for
    /// days out of bounds.
    pub fn token_ends(&self, caller: &Caller, make: &MakeToken) -> Option<u64> {
        let user = caller.user_name()?;
        if !(1..=DAYS_MOST).contains(&make.days.unwrap_or(DAYS)) {
            return None;
        }
        Some(self.token_end(caller, user, make.days, self.token_time().now))
    }

    /// `token.list`: the tokens that have not ended, of the caller's user, or of every user for a caller that may
    /// administer the node.
    pub fn list_tokens(&mut self, caller: &Caller) -> Result<TokenList, Error> {
        crate::permissions::check::<ListTokens>(caller, None)?;
        let now = self.token_time().now;
        let tokens = match (caller.grants().administer, caller.user_name()) {
            (true, _) => self.users.tokens(None, now),
            (false, Some(user)) => self.users.tokens(Some(user), now),
            (false, None) => Ok(Vec::new()),
        };
        Ok(TokenList {
            tokens: tokens.map_err(refused)?,
        })
    }

    /// `token.revoke`: ends a token of the caller's user, or of another user for a caller that may administer the node.
    pub fn revoke_token(&mut self, caller: &Caller, revoke: &RevokeToken) -> Result<(), Error> {
        crate::permissions::check::<RevokeToken>(caller, None)?;
        let user = match (&revoke.user, caller.user_name()) {
            (Some(user), _) => user.clone(),
            (None, Some(user)) => user.to_owned(),
            (None, None) => return Err(no_user("name the user whose token it is")),
        };
        crate::permissions::may_change_user(caller, &user)?;
        let revoked = Audited::TokenRevoked {
            user: user.clone(),
            name: revoke.name.clone(),
        };
        self.traced(caller, revoked, |users, trace| {
            users.revoke_token_traced(&user, &revoke.name, trace)
        })?;
        self.log.push(format!(
            "the token '{}' of the user '{user}' is revoked",
            revoke.name
        ));
        Ok(())
    }

    /// Whether the node's time is uncertain and the node never had a trusted one, since it started or in the time it
    /// kept; false for a node without a clock, which takes the system's as trusted ([`Node::token_time`]).
    fn time_never_trusted(&self) -> bool {
        let uncertain = (self.core.now())
            .is_some_and(|now| now.confidence != jukelet_core::time::Confidence::Trusted);
        uncertain && self.core.trusted_ms().is_none()
    }

    /// The time tokens are judged by ([`TokenTime`]): the time service's, when it is trusted; while it is uncertain, the
    /// last trusted time moved on by the time the node ran, where it had one, as a clock set ahead makes the time it
    /// reports ahead too (ADR 0033), and else the time it reports. A node without a clock judges by the system's, which
    /// it takes as trusted: it has nothing better.
    pub fn token_time(&self) -> TokenTime {
        match self.core.now() {
            Some(now) if now.confidence == jukelet_core::time::Confidence::Trusted => {
                TokenTime::trusted(now.unix_ms / 1000)
            }
            Some(now) => TokenTime::uncertain(self.core.trusted_ms().unwrap_or(now.unix_ms) / 1000),
            None => TokenTime::trusted(self.stamp().0 / 1000),
        }
    }

    /// Counts that `caller` calls the command `operation` with its token, before the command is checked and read;
    /// nothing for a caller without a token. The calls of one token to one command are written to the audit trail as
    /// one entry with their count, [`TOKEN_USES_FOR`] after the first of them, when the trail is read and when the node
    /// stops ([`Node::write_token_uses`]): a program that calls a command each second writes one entry an hour, not
    /// thousands.
    pub fn token_used(&mut self, caller: &Caller, operation: &str) {
        let (Some(user), Some(token)) = (caller.user_name(), caller.token()) else {
            return;
        };
        let since = self.stamp().0;
        let due = self.running + TOKEN_USES_FOR;
        let key = (user.to_owned(), token.to_owned(), operation.to_owned());
        let uses = (self.token_uses.entry(key)).or_insert(Uses {
            calls: 0,
            since,
            due,
        });
        uses.calls = uses.calls.saturating_add(1);
    }

    /// Writes to the audit trail the calls made with tokens that are due, or all of them when `all`, one entry for each
    /// token and command. Calls the trail does not take stay counted, with the next made, and are tried again after
    /// another [`TOKEN_USES_FOR`]; the log says it once each time.
    pub(crate) fn write_token_uses(&mut self, all: bool) {
        let running = self.running;
        let due: Vec<_> = (self.token_uses.iter())
            .filter(|(_, uses)| all || uses.due <= running)
            .map(|(key, _)| key.clone())
            .collect();
        let mut said = false;
        for key in due {
            let Some(uses) = self.token_uses.get(&key) else {
                continue;
            };
            let (user, token, operation) = key.clone();
            let used = Audited::TokenUsed {
                operation,
                calls: uses.calls,
                since: super::api::utc(uses.since),
            };
            let who = jukelet_api::audit::Who::User {
                name: user,
                token: Some(token),
            };
            match self.audit_by(who, used, !said) {
                Some(_) => drop(self.token_uses.remove(&key)),
                None => {
                    said = true;
                    if let Some(uses) = self.token_uses.get_mut(&key) {
                        uses.due = running + TOKEN_USES_FOR;
                    }
                }
            }
        }
    }

    /// Makes a `change` of the users that `caller` asked for, tracing it as `what`: the entry is written once the change
    /// is found possible and before the users are kept, and a change the trail cannot record is not made. One whose
    /// users then cannot be kept gets a second entry that says it was not made.
    fn traced<T>(
        &mut self,
        caller: &Caller,
        what: Audited,
        change: impl FnOnce(&Users, Trace<'_>) -> Result<T, Refused>,
    ) -> Result<T, Error> {
        let users = self.users.clone();
        let mut entry = None;
        let changed = change(&users, &mut || match self.audit(caller, what.clone()) {
            Some(position) => {
                entry = Some(position);
                Ok(())
            }
            None => Err(Refused::Untraced),
        });
        match (changed, entry) {
            (Ok(out), _) => Ok(out),
            // Traced and then not kept: the trail says the change that it has was not made.
            (Err(not_kept), Some(entry)) => {
                // Should the trail not take this either, the log says so; the answer is the refusal.
                let _ = self.audit(caller, Audited::UsersNotChanged { entry });
                Err(refused(not_kept))
            }
            (Err(not_made), None) => Err(refused(not_made)),
        }
    }
}

/// A new setup code, from the system's randomness.
fn new_code() -> Result<SetupCode, Error> {
    SetupCode::new().map_err(|reason| Error {
        kind: ErrorKind::Unavailable,
        message: format!("no setup code can be made: {reason}"),
        reason: Some("no-randomness".into()),
    })
}

/// The notice that shows a setup code on the control surfaces: each group of the code on a row.
fn notice(code: &SetupCode) -> Notice {
    Notice {
        name: "Setup".into(),
        words: "Setup code".into(),
        groups: code.groups(),
    }
}

/// The refusal of a call about a user's token by a caller without a user, which names none.
fn no_user(message: &str) -> Error {
    Error {
        kind: ErrorKind::Validation,
        message: message.into(),
        reason: Some("no-user".into()),
    }
}

fn setup_done() -> Error {
    Error {
        kind: ErrorKind::Conflict,
        message: "the node has a user already: its setup is done".into(),
        reason: Some("setup-done".into()),
    }
}

/// The error of the API for what the users refused.
fn refused(refused: Refused) -> Error {
    let (kind, reason) = match &refused {
        Refused::Name(_) => (ErrorKind::Validation, "invalid-name"),
        Refused::Password(_) => (ErrorKind::Validation, "invalid-password"),
        Refused::NoSuchUser => (ErrorKind::Validation, "no-such-user"),
        Refused::Exists => (ErrorKind::Conflict, "user-exists"),
        Refused::LastAdministrator => (ErrorKind::Conflict, "last-administrator"),
        Refused::NotFirst => (ErrorKind::Conflict, "setup-done"),
        Refused::NoUsers => (ErrorKind::Conflict, "setup-needed"),
        Refused::TokenExists => (ErrorKind::Conflict, "token-exists"),
        Refused::NoSuchToken => (ErrorKind::Validation, "no-such-token"),
        Refused::TooManyTokens => (ErrorKind::Conflict, "too-many-tokens"),
        Refused::TokenCannotAct(_) => (ErrorKind::Validation, "acting-profile-left-out"),
        Refused::TokenGivesMore => (ErrorKind::Permission, "token-gives-more"),
        Refused::NotKept(_) => return not_kept(refused),
        Refused::Untraced => {
            return Error {
                kind: ErrorKind::Unavailable,
                message: "the change was not made: the audit trail could not record it; the node's log says why"
                    .into(),
                reason: Some("not-audited".into()),
            };
        }
    };
    Error {
        kind,
        message: refused.to_string(),
        reason: Some(reason.into()),
    }
}

/// The users cannot be read or written where they are kept.
fn not_kept(refused: Refused) -> Error {
    Error {
        kind: ErrorKind::Unavailable,
        message: format!("the users cannot be read or kept: {refused}"),
        reason: Some("users-not-kept".into()),
    }
}

fn api_user(user: User) -> jukelet_api::user::User {
    jukelet_api::user::User {
        name: user.name,
        role: user.role.into(),
        acting_profile: user.acting_profile,
        own_profiles: user.own_profiles.into_iter().collect(),
        permitted_profiles: user.permitted_profiles.into_iter().collect(),
    }
}

/// A role in words, with its article.
fn role_name(role: crate::users::Role) -> &'static str {
    match role {
        crate::users::Role::Administrator => "an administrator",
        crate::users::Role::Member => "a member",
        crate::users::Role::Guest => "a guest",
    }
}
