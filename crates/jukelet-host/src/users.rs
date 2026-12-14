//! The users of a node (F-USR-1, ADR 0023): the people who manage it through the WebUI, the API and MCP, each with a
//! name, a role (ADR 0013, ADR 0036) and a password. They are identity data, kept apart from the configuration
//! (F-CFG-10) in the file of [`crate::identity`], under `users`, by name.
//!
//! Users change while a node runs, and `jukeletd user password` changes a password beside a running node, so the node
//! reads them where they are kept each time it needs them ([`Users`]), as it reads the sign-ins of accounts. Each change
//! is made to what the file has when it is held, so that no change of another program is undone.
//!
//! A password is kept as an Argon2id hash in the PHC string format, made as a PIN's hash is, and checked by the same
//! verifier, which compares in constant time. It is never kept as it was given, and nothing this module returns or
//! prints has it or its hash: [`User`] has neither, and the record that has the hash leaves it out when printed.
//!
//! A user who signs in gets a session (ADR 0023): a token of [`TOKEN_BYTES`] random bytes, which the browser keeps as
//! a cookie and the node keeps as its SHA-256 hash only, so that the identity data do not give a session away. A
//! session ends when the user signs out, [`SESSION_DAYS`] days after it was last used, and when the user is taken
//! away, gets another role or a new password; a user who changes its own password keeps the session it changed it
//! in. When a session was last used is written at most once a day, so that a session in use does not write the file
//! at each request.
//!
//! The browser a user signs in on is remembered too: it gets a token of its own, which it sends with each sign-in only,
//! and the node keeps the hash of the token with the names of the users who signed in on it. A browser a user signed in
//! on before tries again under its own count of failures, apart from the tries of strangers (see the server's
//! throttle). It is forgotten for a user that is taken away or gets a new password, and [`DEVICE_DAYS`] days after a
//! user last signed in on it; a user is remembered on [`DEVICES_PER_USER`] browsers at most.

pub use crate::caller::Role;
use crate::caller::{Caller, NotPermittedToAct};
use crate::identity::Identity;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use jukelet_domain::id::ConfigKey;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

mod tokens;

pub(crate) use tokens::TokenRecord;
pub use tokens::{
    Asking, Carried, Hashed, TOKENS_PER_USER, TokenTime, Wanted, secret_form, valid_token_name,
};

/// The most characters a user's name has.
pub const NAME_LENGTH: usize = 32;

/// The fewest characters a password has.
pub const PASSWORD_LEAST: usize = 8;

/// The most characters a password has: enough for a passphrase, and a bound on what is hashed.
pub const PASSWORD_MOST: usize = 128;

/// How many random bytes the token of a session has: 256 bits, written as 64 hexadecimal digits.
pub const TOKEN_BYTES: usize = 32;

/// How many days after it was last used a session ends.
pub const SESSION_DAYS: u64 = 30;

/// How many sessions a user has at most: signing in once more ends the one used longest ago.
pub const SESSIONS_PER_USER: usize = 16;

/// How many days after a user last signed in on a browser the browser is forgotten.
pub const DEVICE_DAYS: u64 = 365;

/// On how many browsers a user is remembered at most: signing in on one more forgets the one signed in on longest ago.
pub const DEVICES_PER_USER: usize = 16;

const DAY_SECONDS: u64 = 24 * 60 * 60;

/// A session as the identity data keep it, by the hash of its token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SessionRecord {
    /// The name of the user who signed in.
    pub(crate) user: String,
    /// When the session was last used, in seconds since 1970, to the day.
    used: u64,
    /// Whether it was opened on a page loaded over HTTPS, so that its cookie is for HTTPS only whenever it is sent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    secure: bool,
}

/// A browser users signed in on, as the identity data keep it, by the hash of its token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DeviceRecord {
    /// The names of the users who signed in on it.
    pub(crate) users: BTreeSet<String>,
    /// When a user last signed in on it, in seconds since 1970.
    used: u64,
}

/// The sessions of the users and the browsers they signed in on, as one place keeps them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Sessions {
    /// Each session, by the hash of its token.
    pub(crate) open: BTreeMap<String, SessionRecord>,
    /// Each browser users signed in on, by the hash of its token.
    pub(crate) devices: BTreeMap<String, DeviceRecord>,
    /// Each token of a user, by the hash of its secret.
    pub(crate) tokens: BTreeMap<String, TokenRecord>,
}

/// What a sign-in opened: the token of the session, and the token of the browser it was made on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub token: String,
    pub device: String,
}

/// A user as the identity data keep it, by its name.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Record {
    role: Role,
    /// The hash of the password, in the PHC string format.
    password: String,
    /// The profile that owns what the user plays from the remote; none for the household's profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    acting_profile: Option<ConfigKey>,
    /// The user's own private profiles.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    own_profiles: BTreeSet<ConfigKey>,
    /// The profiles the user is permitted besides its own.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    permitted_profiles: BTreeSet<ConfigKey>,
}

/// The hash is left out, so that a record printed, as in a log or a failed assertion, does not give it away.
impl fmt::Debug for Record {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Record")
            .field("role", &self.role)
            .field("acting_profile", &self.acting_profile)
            .field("own_profiles", &self.own_profiles)
            .field("permitted_profiles", &self.permitted_profiles)
            .finish_non_exhaustive()
    }
}

impl Record {
    /// Why a record read from the identity data cannot be the user's: a password that is not a hash this program can
    /// check, which no password would ever match.
    pub(crate) fn invalid(&self) -> Option<&'static str> {
        match PasswordHash::new(&self.password) {
            Ok(hash) if hash.algorithm.as_str() == "argon2id" => None,
            _ => Some("its password is not an Argon2id hash this program can check"),
        }
    }

    fn user(&self, name: &str) -> User {
        User {
            name: name.to_owned(),
            role: self.role,
            acting_profile: self.acting_profile.clone(),
            own_profiles: self.own_profiles.clone(),
            permitted_profiles: self.permitted_profiles.clone(),
        }
    }
}

/// A user as the node tells it: everything but the password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    /// The name the user signs in with, which never changes: what an audit trail records of the user.
    pub name: String,
    pub role: Role,
    /// The profile that owns what the user plays from the remote; none for the household's profile.
    pub acting_profile: Option<ConfigKey>,
    /// The user's own private profiles; none until private profiles are built.
    pub own_profiles: BTreeSet<ConfigKey>,
    /// The profiles the user is permitted besides its own, whose history it may view.
    pub permitted_profiles: BTreeSet<ConfigKey>,
}

impl User {
    /// The caller of the API that this user is once signed in (ADR 0023): its grants are those of its role, its own
    /// private profiles and the profiles it is permitted, and it acts as its acting profile. Refused for an acting
    /// profile the user may neither view nor activate.
    pub fn caller(&self) -> Result<Caller, NotPermittedToAct> {
        Caller::user(
            self.name.clone(),
            self.role,
            self.acting_profile.clone(),
            self.own_profiles.clone(),
            self.permitted_profiles.clone(),
        )
    }
}

impl From<jukelet_api::user::Role> for Role {
    fn from(role: jukelet_api::user::Role) -> Self {
        use jukelet_api::user::Role as Api;
        match role {
            Api::Administrator => Self::Administrator,
            Api::Member => Self::Member,
            Api::Guest => Self::Guest,
        }
    }
}

impl From<Role> for jukelet_api::user::Role {
    fn from(role: Role) -> Self {
        match role {
            Role::Administrator => Self::Administrator,
            Role::Member => Self::Member,
            Role::Guest => Self::Guest,
        }
    }
}

/// Why something was not done with the users.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The name cannot name a user; the text says why.
    Name(String),
    /// The password is not one a user may have; the text says why.
    Password(String),
    /// There is a user of this name already.
    Exists,
    /// There is no user of this name.
    NoSuchUser,
    /// The change would leave the node without an administrator.
    LastAdministrator,
    /// The first administrator was to be made, and the node has a user already.
    NotFirst,
    /// A user was to be made, and the node has none yet: its first, an administrator, is made with the setup code.
    NoUsers,
    /// The identity data cannot be read or written; the text says why.
    NotKept(String),
    /// The change was not made, as the audit trail could not record it (see [`Trace`]).
    Untraced,
    /// The user has a token of this name already.
    TokenExists,
    /// The user has no token of this name.
    NoSuchToken,
    /// The user has as many tokens as a user may have.
    TooManyTokens,
    /// The token could not act as the profile its user acts as.
    TokenCannotAct(ConfigKey),
    /// A token asked for a token that would give more than it gives itself.
    TokenGivesMore,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::Name(why) | Refused::Password(why) | Refused::NotKept(why) => f.write_str(why),
            Refused::Exists => f.write_str("there is a user of this name already"),
            Refused::NoSuchUser => f.write_str("there is no user of this name"),
            Refused::LastAdministrator => f.write_str(
                "this is the node's last administrator: make another user an administrator first",
            ),
            Refused::NotFirst => f.write_str("the node has a user already"),
            Refused::NoUsers => f.write_str(
                "the node has no user yet: its first, an administrator, is made with the setup code",
            ),
            Refused::Untraced => f.write_str("the audit trail could not record the change"),
            Refused::TokenExists => f.write_str("the user has a token of this name already"),
            Refused::NoSuchToken => f.write_str("the user has no token of this name"),
            Refused::TooManyTokens => write!(
                f,
                "the user has {TOKENS_PER_USER} tokens already: revoke one first"
            ),
            Refused::TokenGivesMore => f.write_str(
                "a token makes only a token that gives no more than it does itself: no other scope, no profile it \
                 does not have, and no end after its own; its user makes such a token signed in",
            ),
            Refused::TokenCannotAct(profile) => write!(
                f,
                "the token could not act as the profile '{profile}' its user acts as: give it the scope `read`, or \
                 `control` for the user's own private profile, and the profile if it names any"
            ),
        }
    }
}

/// Checks that `name` can name a user: 1 to [`NAME_LENGTH`] characters, lower-case ASCII letters, digits and hyphens,
/// starting with a letter.
pub fn valid_name(name: &str) -> Result<(), String> {
    let starts = name.chars().next().is_some_and(|c| c.is_ascii_lowercase());
    let rest = (name.chars()).all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    match starts && rest && name.len() <= NAME_LENGTH {
        true => Ok(()),
        false => Err(format!(
            "'{name}' cannot name a user: 1 to {NAME_LENGTH} lower-case letters, digits and hyphens, starting with \
             a letter, as `ada` or `mum-2`"
        )),
    }
}

/// Checks that a password is one a user may have: [`PASSWORD_LEAST`] to [`PASSWORD_MOST`] characters, any characters.
/// What the password is is not said.
pub fn valid_password(password: &str) -> Result<(), String> {
    let characters = password.chars().count();
    match (PASSWORD_LEAST..=PASSWORD_MOST).contains(&characters) {
        true => Ok(()),
        false => Err(format!(
            "a password has {PASSWORD_LEAST} to {PASSWORD_MOST} characters, any characters; this one has \
             {characters}"
        )),
    }
}

/// The hash a password is kept as: Argon2id, as a PIN's. It takes as long as it is meant to: tens of milliseconds on
/// a desktop, more on a small board.
fn hash(password: &str) -> Result<String, Refused> {
    #[cfg(test)]
    tests::HASHED.with(|hashed| hashed.set(hashed.get() + 1));
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|error| Refused::NotKept(format!("the password cannot be hashed: {error}")))
}

/// Whether `password` is the one `hash` was made of, compared by the verifier of Argon2, in constant time.
fn verifies(password: &str, hash: &str) -> bool {
    Argon2::default()
        .verify_password(password.as_bytes(), hash)
        .is_ok()
}

/// A hash no password a user may have matches, which a password is checked against when there is no user of the name
/// given, so that the answer takes as long as for a user and does not say which names are users'. It is fixed, made
/// with the parameters [`hash`] uses, so that it is there and costs the same whatever the node can do when it starts.
/// It is the hash of a word shorter than any password a user may have.
const NO_ONE: &str = "$argon2id$v=19$m=19456,t=2,p=1$8cdEdZ4+FVnFHXUAwevpSQ$9VayXJ2Gx/rku+aBQ/4thLsK9f04XFtT8M4z5EqHrCs";

/// The number of administrators among the users.
fn administrators(users: &BTreeMap<String, Record>) -> usize {
    (users.values())
        .filter(|record| record.role == Role::Administrator)
        .count()
}

/// What a change of the users is given to do once it is found possible and before it is kept: a node writes the change
/// to its audit trail there (ADR 0023), and refuses it, so that it is not made, when the trail cannot have it. A change
/// that changes nothing, as a role a user has already, is not given to it.
pub type Trace<'a> = &'a mut dyn FnMut() -> Result<(), Refused>;

/// The [`Trace`] of a change that nothing traces, as of a program beside the node.
fn untraced() -> Result<(), Refused> {
    Ok(())
}

/// Where the users of a node are kept while it runs: the identity data of its state folder, read and changed each time,
/// or, for a node without one, the node's memory, where they end with it.
#[derive(Debug, Clone)]
pub struct Users(Kept);

#[derive(Debug, Clone)]
enum Kept {
    File(PathBuf),
    Memory(Arc<Mutex<(BTreeMap<String, Record>, Sessions)>>),
}

/// A session the node found for a token: the user it is of, the hash it is kept under, whether its time was renewed
/// now, so that the cookie is sent again with the time renewed, and whether it was opened over HTTPS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub user: User,
    pub hash: String,
    pub renewed: bool,
    pub secure: bool,
}

/// The hash a session is kept under: SHA-256 of its token, in hexadecimal digits.
pub fn session_hash(token: &str) -> String {
    hex(&Sha256::digest(token.as_bytes()))
}

/// The anti-forgery token of the session of `token`: every command of the session sends it in a header. It is made of
/// the token, so the node keeps nothing more, and a page reads it only from the node, which a page of another site
/// cannot do; it says nothing of the token, which no script reads.
pub fn anti_forgery(token: &str) -> String {
    let mut digest = Sha256::new();
    digest.update(b"jukelet anti-forgery\0");
    digest.update(token.as_bytes());
    hex(&digest.finalize())
}

/// A new token of [`TOKEN_BYTES`] random bytes, in hexadecimal digits.
fn new_token() -> Result<String, Refused> {
    let mut bytes = [0; TOKEN_BYTES];
    crate::identity::random(&mut bytes).map_err(Refused::NotKept)?;
    Ok(hex(&bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Whether `token` has the form of a session's token, which is all a cookie that is not one is checked against.
fn token_form(token: &str) -> bool {
    token.len() == 2 * TOKEN_BYTES
        && (token.bytes()).all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Takes away the sessions that ended, those of a name that is no user's and those not used for [`SESSION_DAYS`] days,
/// and forgets the browsers no user signed in on for [`DEVICE_DAYS`] days, and on each the names that are no user's. A
/// clock that went back ends none. Tokens are judged by the node's time, not by this clock: those of a name that is no
/// user's are taken away, and the others are left to [`Users::make_token_traced`].
fn prune(users: &BTreeMap<String, Record>, sessions: &mut Sessions, now: u64) {
    tokens::forget_tokens_of_no_user(users, sessions);
    sessions.open.retain(|_, session| {
        users.contains_key(&session.user)
            && now.saturating_sub(session.used) < SESSION_DAYS * DAY_SECONDS
    });
    sessions.devices.retain(|_, device| {
        device.users.retain(|user| users.contains_key(user));
        !device.users.is_empty() && now.saturating_sub(device.used) < DEVICE_DAYS * DAY_SECONDS
    });
}

/// Ends every session of the user `name` but the one kept under `keep`.
fn end_sessions_of(sessions: &mut Sessions, name: &str, keep: Option<&str>) {
    (sessions.open).retain(|hash, session| session.user != name || keep == Some(hash.as_str()));
}

/// Forgets every browser the user `name` signed in on, for that user.
fn forget_devices_of(sessions: &mut Sessions, name: &str) {
    sessions.devices.retain(|_, device| {
        device.users.remove(name);
        !device.users.is_empty()
    });
}

impl Default for Users {
    fn default() -> Self {
        Self::in_memory()
    }
}

impl Users {
    /// In the identity data of the state folder `folder`.
    pub fn in_folder(folder: &Path) -> Self {
        Self(Kept::File(folder.to_owned()))
    }

    /// In memory only.
    pub fn in_memory() -> Self {
        Self(Kept::Memory(Arc::default()))
    }

    /// Whether the users outlive the node.
    pub fn lasting(&self) -> bool {
        matches!(self.0, Kept::File(_))
    }

    /// Reads the users as they are now.
    fn read<T>(&self, read: impl FnOnce(&BTreeMap<String, Record>) -> T) -> Result<T, Refused> {
        self.read_sessions(|users, _| read(users))
    }

    /// Reads the users and their sessions as they are now.
    fn read_sessions<T>(
        &self,
        read: impl FnOnce(&BTreeMap<String, Record>, &Sessions) -> T,
    ) -> Result<T, Refused> {
        match &self.0 {
            Kept::File(folder) => {
                let identity = Identity::open(folder).map_err(Refused::NotKept)?;
                let (users, sessions) = identity.users();
                Ok(read(users, sessions))
            }
            Kept::Memory(kept) => {
                let kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                Ok(read(&kept.0, &kept.1))
            }
        }
    }

    /// Changes the users as they are now, as `change` decides on them, and keeps them if it says that it changed
    /// something, once `trace` took the change; whatever either refuses changes nothing.
    fn change<T>(
        &self,
        trace: Trace<'_>,
        change: impl FnOnce(&mut BTreeMap<String, Record>) -> Result<(T, bool), Refused>,
    ) -> Result<T, Refused> {
        self.change_sessions(trace, |users, _| change(users))
    }

    /// Changes the users and their sessions as they are now, as [`change`](Self::change) changes the users. A change of
    /// sessions alone is traced by nothing ([`untraced`]).
    fn change_sessions<T>(
        &self,
        trace: Trace<'_>,
        change: impl FnOnce(&mut BTreeMap<String, Record>, &mut Sessions) -> Result<(T, bool), Refused>,
    ) -> Result<T, Refused> {
        match &self.0 {
            Kept::File(folder) => {
                let mut identity = Identity::open(folder).map_err(Refused::NotKept)?;
                // What is refused leaves the file as it was, also when the closure changed it before refusing; the
                // users changed here are written only when the change is traced.
                let changed = identity.change_users(|users, sessions| {
                    let mut users_now = users.clone();
                    let mut sessions_now = sessions.clone();
                    match change(&mut users_now, &mut sessions_now) {
                        Ok((out, true)) => match trace() {
                            Ok(()) => {
                                *users = users_now;
                                *sessions = sessions_now;
                                (Ok(out), true)
                            }
                            Err(refused) => (Err(refused), false),
                        },
                        Ok((out, false)) => (Ok(out), false),
                        Err(refused) => (Err(refused), false),
                    }
                });
                changed.map_err(Refused::NotKept)?
            }
            Kept::Memory(kept) => {
                let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                let (users, sessions) = &mut *kept;
                let mut users_now = users.clone();
                let mut sessions_now = sessions.clone();
                let (out, changed) = change(&mut users_now, &mut sessions_now)?;
                if changed {
                    trace()?;
                    *users = users_now;
                    *sessions = sessions_now;
                }
                Ok(out)
            }
        }
    }

    /// Every user, in the order of their names.
    pub fn list(&self) -> Result<Vec<User>, Refused> {
        self.read(|users| {
            (users.iter())
                .map(|(name, record)| record.user(name))
                .collect()
        })
    }

    /// Whether the node has a user.
    pub fn any(&self) -> Result<bool, Refused> {
        self.read(|users| !users.is_empty())
    }

    /// The user of this name, if there is one.
    pub fn get(&self, name: &str) -> Result<Option<User>, Refused> {
        self.read(|users| users.get(name).map(|record| record.user(name)))
    }

    /// Makes a user, with no acting profile and no profiles of its own or permitted; refused while the node has no user,
    /// as its first is an administrator, made with [`create_first`](Self::create_first).
    pub fn create(&self, name: &str, role: Role, password: &str) -> Result<User, Refused> {
        self.make(name, role, password, false, &mut untraced)
    }

    /// [`create`](Self::create), traced.
    pub(crate) fn create_traced(
        &self,
        name: &str,
        role: Role,
        password: &str,
        trace: Trace<'_>,
    ) -> Result<User, Refused> {
        self.make(name, role, password, false, trace)
    }

    /// Makes the node's first user, an administrator; refused when the node has a user, also one made meanwhile by
    /// another program.
    pub fn create_first(&self, name: &str, password: &str) -> Result<User, Refused> {
        self.make(name, Role::Administrator, password, true, &mut untraced)
    }

    /// [`create_first`](Self::create_first), traced.
    pub(crate) fn create_first_traced(
        &self,
        name: &str,
        password: &str,
        trace: Trace<'_>,
    ) -> Result<User, Refused> {
        self.make(name, Role::Administrator, password, true, trace)
    }

    fn make(
        &self,
        name: &str,
        role: Role,
        password: &str,
        first: bool,
        trace: Trace<'_>,
    ) -> Result<User, Refused> {
        valid_name(name).map_err(Refused::Name)?;
        valid_password(password).map_err(Refused::Password)?;
        let refused = |users: &BTreeMap<String, Record>| {
            if first && !users.is_empty() {
                Err(Refused::NotFirst)
            } else if !first && users.is_empty() {
                Err(Refused::NoUsers)
            } else if users.contains_key(name) {
                Err(Refused::Exists)
            } else {
                Ok(())
            }
        };
        // The hash takes long and is made before the identity data are held, and only for a user that can be made
        // now; whether it can is asked again once they are held, as another program may have changed them meanwhile.
        self.read(refused)??;
        let record = Record {
            role,
            password: hash(password)?,
            acting_profile: None,
            own_profiles: BTreeSet::new(),
            permitted_profiles: BTreeSet::new(),
        };
        let user = record.user(name);
        self.change(trace, |users| {
            refused(users)?;
            users.insert(name.to_owned(), record);
            Ok(((), true))
        })?;
        Ok(user)
    }

    /// Takes a user away, ends its sessions and forgets the browsers it signed in on. The last administrator is not taken
    /// away.
    pub fn remove(&self, name: &str) -> Result<(), Refused> {
        self.remove_traced(name, &mut untraced)
    }

    /// [`remove`](Self::remove), traced.
    pub(crate) fn remove_traced(&self, name: &str, trace: Trace<'_>) -> Result<(), Refused> {
        self.change_sessions(trace, |users, sessions| {
            let record = users.get(name).ok_or(Refused::NoSuchUser)?;
            if record.role == Role::Administrator && administrators(users) == 1 {
                return Err(Refused::LastAdministrator);
            }
            users.remove(name);
            end_sessions_of(sessions, name, None);
            forget_devices_of(sessions, name);
            tokens::forget_tokens_of(sessions, name);
            Ok(((), true))
        })
    }

    /// Gives a user another role, and ends its sessions, so that it signs in again as what it is now. The last
    /// administrator keeps its role. The role a user has already changes nothing.
    pub fn set_role(&self, name: &str, role: Role) -> Result<(), Refused> {
        self.set_role_traced(name, role, &mut untraced)
    }

    /// [`set_role`](Self::set_role), traced.
    pub(crate) fn set_role_traced(
        &self,
        name: &str,
        role: Role,
        trace: Trace<'_>,
    ) -> Result<(), Refused> {
        self.change_sessions(trace, |users, sessions| {
            let administrators = administrators(users);
            let record = users.get_mut(name).ok_or(Refused::NoSuchUser)?;
            if record.role == role {
                return Ok(((), false));
            }
            if record.role == Role::Administrator && administrators == 1 {
                return Err(Refused::LastAdministrator);
            }
            record.role = role;
            end_sessions_of(sessions, name, None);
            Ok(((), true))
        })
    }

    /// Gives a user a new password, in place of the one it had, ends the user's sessions but the one kept under the hash
    /// `keep`, the session a user changes its own password in, and forgets the browsers it signed in on.
    pub fn set_password(
        &self,
        name: &str,
        password: &str,
        keep: Option<&str>,
    ) -> Result<(), Refused> {
        self.set_password_traced(name, password, keep, &mut untraced)
    }

    /// [`set_password`](Self::set_password), traced: by the node, and by a program beside it, as `jukeletd user
    /// password`, which writes to the node's audit trail itself.
    pub fn set_password_traced(
        &self,
        name: &str,
        password: &str,
        keep: Option<&str>,
        trace: Trace<'_>,
    ) -> Result<(), Refused> {
        valid_password(password).map_err(Refused::Password)?;
        // As when a user is made: no hash for a name that is no user's.
        if !self.read(|users| users.contains_key(name))? {
            return Err(Refused::NoSuchUser);
        }
        let hash = hash(password)?;
        self.change_sessions(trace, |users, sessions| {
            let record = users.get_mut(name).ok_or(Refused::NoSuchUser)?;
            record.password = hash;
            end_sessions_of(sessions, name, keep);
            forget_devices_of(sessions, name);
            Ok(((), true))
        })
    }

    /// Opens a session for the user `name`, who signed in at `now` (seconds since 1970), on the browser whose token is
    /// `device`, if it brought one, and returns the session's token, which only the one who signed in gets, and the
    /// browser's: the one it brought if the node knows it, else a new one. The browser is remembered for the user.
    /// Sessions that ended and browsers long unused are taken away meanwhile, and the user's oldest session and the
    /// browser it signed in on longest ago when it has [`SESSIONS_PER_USER`] or [`DEVICES_PER_USER`] already. `secure`
    /// says that the page signed in on was loaded over HTTPS.
    pub fn open_session(
        &self,
        name: &str,
        now: u64,
        device: Option<&str>,
        secure: bool,
    ) -> Result<Opened, Refused> {
        self.open_session_in_place_of(None, name, now, device, secure)
    }

    /// [`open_session`](Self::open_session), in place of the session of the token `ending`, if there is one: the browser
    /// signed in again. That session ends in the same change as the new one is opened, so that neither is kept without
    /// the other, and it leaves room for the new one before the user's oldest session would.
    pub fn open_session_in_place_of(
        &self,
        ending: Option<&str>,
        name: &str,
        now: u64,
        device: Option<&str>,
        secure: bool,
    ) -> Result<Opened, Refused> {
        let token = new_token()?;
        let hash = session_hash(&token);
        let brought = device.filter(|device| token_form(device));
        let made = new_token()?;
        let device = self.change_sessions(&mut untraced, |users, sessions| {
            if !users.contains_key(name) {
                return Err(Refused::NoSuchUser);
            }
            if let Some(ending) = ending.filter(|ending| token_form(ending)) {
                sessions.open.remove(&session_hash(ending));
            }
            prune(users, sessions, now);
            let mut own: Vec<(u64, String)> = (sessions.open.iter())
                .filter(|(_, session)| session.user == name)
                .map(|(hash, session)| (session.used, hash.clone()))
                .collect();
            own.sort();
            for (_, oldest) in own
                .iter()
                .take((own.len() + 1).saturating_sub(SESSIONS_PER_USER))
            {
                sessions.open.remove(oldest);
            }
            sessions.open.insert(
                hash,
                SessionRecord {
                    user: name.to_owned(),
                    used: now,
                    secure,
                },
            );
            // A browser the node does not know, as one whose token it forgot, gets a new token.
            let known =
                brought.filter(|device| sessions.devices.contains_key(&session_hash(device)));
            let device = known.map_or_else(|| made.clone(), ToOwned::to_owned);
            let device_hash = session_hash(&device);
            let mut on: Vec<(u64, String)> = (sessions.devices.iter())
                .filter(|(hash, record)| record.users.contains(name) && **hash != device_hash)
                .map(|(hash, record)| (record.used, hash.clone()))
                .collect();
            on.sort();
            for (_, oldest) in on
                .iter()
                .take((on.len() + 1).saturating_sub(DEVICES_PER_USER))
            {
                if let Some(record) = sessions.devices.get_mut(oldest) {
                    record.users.remove(name);
                }
            }
            sessions
                .devices
                .retain(|_, record| !record.users.is_empty());
            let record = sessions.devices.entry(device_hash).or_insert(DeviceRecord {
                users: BTreeSet::new(),
                used: now,
            });
            record.users.insert(name.to_owned());
            record.used = now;
            Ok((device, true))
        })?;
        Ok(Opened { token, device })
    }

    /// Whether the browser whose token is `device` is one the user `name` signed in on, and not long ago, at `now`; the
    /// hash its token is kept under if it is.
    pub fn device_of(&self, device: &str, name: &str, now: u64) -> Result<Option<String>, Refused> {
        if !token_form(device) {
            return Ok(None);
        }
        let hash = session_hash(device);
        self.read_sessions(|users, sessions| {
            let record = sessions.devices.get(&hash)?;
            (users.contains_key(name)
                && record.users.contains(name)
                && now.saturating_sub(record.used) < DEVICE_DAYS * DAY_SECONDS)
                .then(|| hash.clone())
        })
    }

    /// The session of `token` at `now`, if it has not ended, with its user as the user is now. When it was last used
    /// a day ago or more, its time is renewed and written.
    pub fn session(&self, token: &str, now: u64) -> Result<Option<Session>, Refused> {
        if !token_form(token) {
            return Ok(None);
        }
        let hash = session_hash(token);
        let alive = |users: &BTreeMap<String, Record>, sessions: &Sessions| {
            let session = sessions.open.get(&hash)?;
            let record = users.get(&session.user)?;
            (now.saturating_sub(session.used) < SESSION_DAYS * DAY_SECONDS)
                .then(|| (record.user(&session.user), session.used, session.secure))
        };
        let Some((user, used, secure)) = self.read_sessions(alive)? else {
            return Ok(None);
        };
        if now.saturating_sub(used) < DAY_SECONDS {
            return Ok(Some(Session {
                user,
                hash,
                renewed: false,
                secure,
            }));
        }
        // Renewed as the file has it when held, as another program may have ended the session meanwhile.
        let renewed = self.change_sessions(&mut untraced, |users, sessions| {
            let Some(found) = alive(users, sessions) else {
                return Ok((None, false));
            };
            if let Some(session) = sessions.open.get_mut(&hash) {
                session.used = now;
            }
            prune(users, sessions, now);
            Ok((Some(found), true))
        })?;
        Ok(renewed.map(|(user, _, secure)| Session {
            user,
            hash,
            renewed: true,
            secure,
        }))
    }

    /// Ends the session of `token`. Returns whether there was one.
    pub fn end_session(&self, token: &str) -> Result<bool, Refused> {
        if !token_form(token) {
            return Ok(false);
        }
        let hash = session_hash(token);
        self.change_sessions(&mut untraced, |_, sessions| {
            let ended = sessions.open.remove(&hash).is_some();
            Ok((ended, ended))
        })
    }

    /// The user of this name, if `password` is its password. A name that is no user's is checked against a hash all
    /// the same, so that the answer takes as long and does not say whether the name is a user's.
    pub fn check(&self, name: &str, password: &str) -> Result<Option<User>, Refused> {
        let found = self.read(|users| {
            (users.get(name)).map(|record| (record.user(name), record.password.clone()))
        })?;
        Ok(match found {
            Some((user, hash)) => verifies(password, &hash).then_some(user),
            None => {
                verifies(password, NO_ONE);
                None
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::IDENTITY;

    thread_local! {
        /// How many passwords this thread hashed.
        pub(super) static HASHED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("jukelet-users-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    /// What a place for users does, whichever it is.
    fn keeps_users(users: &Users) {
        assert_eq!(users.any(), Ok(false));
        assert_eq!(users.list(), Ok(Vec::new()));
        assert_eq!(users.check("ada", "made-up password"), Ok(None));
        assert_eq!(
            users.create("ada", Role::Administrator, "made-up password"),
            Err(Refused::NoUsers)
        );

        let ada = users.create_first("ada", "made-up password").unwrap();
        assert_eq!(ada.role, Role::Administrator);
        assert_eq!(
            users.create_first("bob", "another made-up one"),
            Err(Refused::NotFirst)
        );
        users
            .create("bob", Role::Member, "another made-up one")
            .unwrap();
        assert_eq!(
            users.create("bob", Role::Guest, "a third made-up one"),
            Err(Refused::Exists)
        );
        assert_eq!(users.any(), Ok(true));
        let names: Vec<String> = (users.list().unwrap().into_iter())
            .map(|user| user.name)
            .collect();
        assert_eq!(names, ["ada", "bob"]);
        assert_eq!(users.get("bob").unwrap().unwrap().role, Role::Member);
        assert_eq!(users.get("carol"), Ok(None));

        // A copy is a hand on the same place.
        let copy = users.clone();
        assert_eq!(
            copy.check("ada", "made-up password")
                .unwrap()
                .map(|user| user.name),
            Some("ada".to_owned())
        );
        assert_eq!(copy.check("ada", "made-up passworD"), Ok(None));
        assert_eq!(copy.check("bob", "made-up password"), Ok(None));
        copy.set_password("bob", "a new made-up one", None).unwrap();
        assert!(users.check("bob", "a new made-up one").unwrap().is_some());
        assert_eq!(users.check("bob", "another made-up one"), Ok(None));
        assert_eq!(
            users.set_password("carol", "made-up password", None),
            Err(Refused::NoSuchUser)
        );

        // The last administrator stays one, and stays.
        assert_eq!(
            users.set_role("ada", Role::Member),
            Err(Refused::LastAdministrator)
        );
        assert_eq!(users.remove("ada"), Err(Refused::LastAdministrator));
        assert_eq!(users.set_role("ada", Role::Administrator), Ok(()));
        users.set_role("bob", Role::Administrator).unwrap();
        users.set_role("ada", Role::Guest).unwrap();
        assert_eq!(users.remove("bob"), Err(Refused::LastAdministrator));
        users.remove("ada").unwrap();
        assert_eq!(users.remove("ada"), Err(Refused::NoSuchUser));
        assert_eq!(
            users.set_role("ada", Role::Member),
            Err(Refused::NoSuchUser)
        );
        let names: Vec<String> = (users.list().unwrap().into_iter())
            .map(|user| user.name)
            .collect();
        assert_eq!(names, ["bob"]);
    }

    #[test]
    fn users_are_kept_in_memory_and_in_the_identity_data_alike() {
        let memory = Users::in_memory();
        assert!(!memory.lasting());
        keeps_users(&memory);

        let folder = folder("kept");
        let file = Users::in_folder(&folder);
        assert!(file.lasting());
        keeps_users(&file);
        // In the file they outlive the program, beside what else is there, readable by its owner only, and the
        // password is a hash.
        let mut identity = Identity::open(&folder).unwrap();
        identity.set_pin("leo", "1234").unwrap();
        file.create("carol", Role::Guest, "made-up password")
            .unwrap();
        let written = std::fs::read_to_string(folder.join(IDENTITY)).unwrap();
        assert!(written.contains("\"carol\""), "{written}");
        assert!(written.contains("$argon2id$"), "{written}");
        assert!(!written.contains("made-up"), "{written}");
        assert!(Identity::open(&folder).unwrap().check_pin("leo", "1234"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(folder.join(IDENTITY)).unwrap();
            assert_eq!(mode.permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_name_and_a_password_are_held_to_their_rules_before_anything_is_kept() {
        for good in ["a", "ada", "mum-2", "x-", "a--b", &"a".repeat(NAME_LENGTH)] {
            assert_eq!(valid_name(good), Ok(()), "{good}");
        }
        for wrong in [
            "",
            "2ada",
            "-ada",
            "Ada",
            "ada_b",
            "ada b",
            "żaneta",
            "ada/b",
            &"a".repeat(NAME_LENGTH + 1),
        ] {
            assert!(valid_name(wrong).is_err(), "{wrong}");
        }
        // Characters are counted, not bytes, and none is refused for what it is.
        for good in [
            "12345678",
            "        ",
            "zażółć g",
            "🔑🔑🔑🔑🔑🔑🔑🔑",
            "tab\there\n",
            &"x".repeat(PASSWORD_MOST),
        ] {
            assert_eq!(valid_password(good), Ok(()), "{good:?}");
        }
        for wrong in [
            "",
            "1234567",
            "🔑🔑🔑🔑🔑🔑🔑",
            &"x".repeat(PASSWORD_MOST + 1),
        ] {
            let said = valid_password(wrong).unwrap_err();
            assert!(!wrong.is_empty() || said.contains("has 0"), "{said}");
            assert!(wrong.is_empty() || !said.contains(wrong), "{said}");
        }

        let folder = folder("refused");
        let users = Users::in_folder(&folder);
        assert!(matches!(
            users.create_first("Ada", "made-up password"),
            Err(Refused::Name(_))
        ));
        assert!(matches!(
            users.create_first("ada", "short"),
            Err(Refused::Password(_))
        ));
        assert!(!folder.exists(), "nothing refused makes the identity data");
        users.create_first("ada", "made-up password").unwrap();
        assert!(matches!(
            users.set_password("ada", "short", None),
            Err(Refused::Password(_))
        ));
        assert!(users.check("ada", "made-up password").unwrap().is_some());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn identity_data_with_a_user_this_program_would_not_keep_are_not_read() {
        let folder = folder("by-hand");
        std::fs::create_dir_all(&folder).unwrap();
        let users = Users::in_folder(&folder);
        let pin = Argon2::default()
            .hash_password(b"1234")
            .unwrap()
            .to_string();
        let refused = |document: String| {
            std::fs::write(folder.join(IDENTITY), document).unwrap();
            let refused = users.list().unwrap_err();
            assert!(matches!(&refused, Refused::NotKept(_)), "{refused:?}");
            refused.to_string()
        };
        let said = refused(format!(
            r#"{{"schema":1,"users":{{"Ada":{{"role":"administrator","password":"{pin}"}}}}}}"#
        ));
        assert!(said.contains("'Ada' cannot name a user"), "{said}");
        let said = refused(
            r#"{"schema":1,"users":{"ada":{"role":"administrator","password":"made-up"}}}"#.into(),
        );
        assert!(said.contains("not an Argon2id hash"), "{said}");
        assert!(!said.contains("made-up"), "{said}");
        // A hash of another function is not one of this program's.
        let other = "$pbkdf2-sha256$i=1000$c2FsdHNhbHQ$aGFzaGhhc2hoYXNoaGFzaGhhc2hoYXNoaGFzaGg";
        let said = refused(format!(
            r#"{{"schema":1,"users":{{"ada":{{"role":"administrator","password":"{other}"}}}}}}"#
        ));
        assert!(said.contains("not an Argon2id hash"), "{said}");
        refused(format!(
            r#"{{"schema":1,"users":{{"ada":{{"role":"king","password":"{pin}"}}}}}}"#
        ));
        refused(format!(
            r#"{{"schema":1,"users":{{"ada":{{"role":"guest","password":"{pin}","acting_profile":"No Key"}}}}}}"#
        ));
        refused(format!(
            r#"{{"schema":1,"users":{{"ada":{{"role":"guest","password":"{pin}","colour":"red"}}}}}}"#
        ));
        // One that is: the profiles read as keys, and every field but the role and the password may be left out.
        std::fs::write(
            folder.join(IDENTITY),
            format!(
                r#"{{"schema":1,"users":{{"ada":{{"role":"member","password":"{pin}","acting_profile":"dad",
                "own_profiles":["dad"],"permitted_profiles":["leo","mia"]}},"bob":{{"role":"guest","password":"{pin}"}}}}}}"#
            ),
        )
        .unwrap();
        let ada = users.get("ada").unwrap().unwrap();
        assert_eq!(ada.acting_profile, Some("dad".parse().unwrap()));
        assert_eq!(ada.own_profiles.len(), 1);
        assert_eq!(ada.permitted_profiles.len(), 2);
        assert!(users.check("ada", "1234").unwrap().is_some());
        // What a caller of the API takes: a member acts as its own private profile and views the history of those it
        // is permitted.
        let caller = ada.caller().unwrap();
        assert_eq!(caller.user_name(), Some("ada"));
        assert_eq!(caller.acting_profile(), ada.acting_profile.as_ref());
        assert!(caller.grants().see_profiles.allows(&"mia".parse().unwrap()));
        assert!(!caller.grants().see_profiles.allows(&"dad".parse().unwrap()));
        let bob = users.get("bob").unwrap().unwrap();
        assert_eq!((bob.role, bob.acting_profile.clone()), (Role::Guest, None));
        let acting = |profile: &str| crate::users::User {
            acting_profile: Some(profile.parse().unwrap()),
            ..bob.clone()
        };
        assert!(
            acting("leo").caller().is_err(),
            "a guest may act as no profile"
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_password_and_its_hash_are_never_printed() {
        let users = Users::in_memory();
        users.create_first("ada", "made-up password").unwrap();
        let printed = format!("{users:?} {:?}", users.list().unwrap());
        assert!(printed.contains("ada"), "{printed}");
        assert!(!printed.contains("made-up"), "{printed}");
        assert!(!printed.contains("argon2"), "{printed}");

        let folder = folder("printed");
        let kept = Users::in_folder(&folder);
        kept.create_first("ada", "made-up password").unwrap();
        let printed = format!("{:?}", Identity::open(&folder).unwrap());
        assert!(printed.contains("ada"), "{printed}");
        assert!(!printed.contains("argon2"), "{printed}");
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// Two writers of one file: a node that makes users through its API, and `jukeletd user password`, which sets a
    /// password while the node runs. Neither undoes the other, though each writes the file whole.
    #[test]
    fn two_programs_that_change_the_users_do_not_undo_each_other() {
        let folder = folder("two-writers");
        let node = Users::in_folder(&folder);
        node.create_first("ada", "made-up password").unwrap();
        let other = Users::in_folder(&folder);
        let making = std::thread::spawn(move || {
            for round in 0..6 {
                node.create(&format!("user-{round}"), Role::Member, "made-up password")
                    .unwrap();
            }
        });
        for round in 0..6 {
            other
                .set_password("ada", &format!("made-up password {round}"), None)
                .unwrap();
        }
        making.join().unwrap();
        let users = Users::in_folder(&folder);
        assert_eq!(users.list().unwrap().len(), 7);
        assert!(users.check("ada", "made-up password 5").unwrap().is_some());
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// The hash a name that is no user's is checked against is one the verifier takes, made with the parameters a
    /// user's password is hashed with, so that it costs as much; no password a user may have matches it.
    #[test]
    fn a_name_that_is_no_users_is_checked_against_a_hash_that_matches_no_password() {
        let parsed = PasswordHash::new(NO_ONE).expect("the hash is a PHC string");
        assert_eq!(parsed.algorithm.as_str(), "argon2id");
        let made = hash("made-up password").unwrap();
        let made = PasswordHash::new(&made).unwrap();
        assert_eq!(parsed.version, made.version);
        assert_eq!(parsed.params, made.params);
        for password in ["made-up password", "nonenone", "", "none!"] {
            assert!(!verifies(password, NO_ONE), "{password}");
        }
        let users = Users::in_memory();
        assert_eq!(users.check("nobody", "made-up password"), Ok(None));
    }

    /// A request that is refused for the users there are costs no hash, which takes long.
    #[test]
    fn a_refused_request_costs_no_hash() {
        let users = Users::in_memory();
        users.create_first("ada", "made-up password").unwrap();
        let before = HASHED.with(std::cell::Cell::get);
        assert_eq!(
            users.create_first("bob", "made-up password"),
            Err(Refused::NotFirst)
        );
        assert_eq!(
            users.create("ada", Role::Guest, "made-up password"),
            Err(Refused::Exists)
        );
        assert_eq!(
            users.set_password("bob", "made-up password", None),
            Err(Refused::NoSuchUser)
        );
        assert_eq!(HASHED.with(std::cell::Cell::get), before);
        users
            .set_password("ada", "a new made-up one", None)
            .unwrap();
        assert_eq!(HASHED.with(std::cell::Cell::get), before + 1);
    }

    /// What a place for users does with sessions, whichever it is.
    fn keeps_sessions(users: &Users) {
        const DAY: u64 = 24 * 60 * 60;
        let now = 1_800_000_000;
        users.create_first("ada", "made-up password").unwrap();
        users
            .create("bob", Role::Member, "made-up password")
            .unwrap();
        assert_eq!(
            users
                .open_session("eve", now, None, false)
                .map(|opened| opened.token),
            Err(Refused::NoSuchUser)
        );

        let token = users.open_session("ada", now, None, false).unwrap().token;
        assert!(token_form(&token), "{token}");
        let found = users.session(&token, now + 60).unwrap().unwrap();
        assert_eq!(
            (found.user.name.as_str(), found.hash.as_str(), found.renewed),
            ("ada", session_hash(&token).as_str(), false)
        );
        // What is not a token, or no session's, is none.
        assert_eq!(users.session("not a token", now), Ok(None));
        assert_eq!(users.session(&"0".repeat(64), now), Ok(None));
        // Used a day later, its time is renewed, and it lasts 30 days from then.
        assert!(users.session(&token, now + DAY).unwrap().unwrap().renewed);
        assert_eq!(
            users.session(&token, now + DAY + SESSION_DAYS * DAY),
            Ok(None)
        );
        let fresh = users.open_session("ada", now, None, false).unwrap().token;
        assert!(
            users
                .session(&fresh, now + SESSION_DAYS * DAY - 1)
                .unwrap()
                .is_some()
        );
        // A clock that went back ends nothing.
        let token = users.open_session("ada", now, None, false).unwrap().token;
        assert!(users.session(&token, now - DAY).unwrap().is_some());

        // Signing out ends a session, once.
        assert_eq!(users.end_session(&token), Ok(true));
        assert_eq!(users.end_session(&token), Ok(false));
        assert_eq!(users.session(&token, now), Ok(None));

        // Signing in again ends the session it replaces in the same change; one that cannot be opened ends nothing.
        let old = users.open_session("ada", now, None, false).unwrap().token;
        let new = (users.open_session_in_place_of(Some(&old), "ada", now, None, false))
            .unwrap()
            .token;
        assert_eq!(users.session(&old, now), Ok(None));
        assert!(users.session(&new, now).unwrap().is_some());
        assert_eq!(
            users
                .open_session_in_place_of(Some(&new), "eve", now, None, false)
                .map(|opened| opened.token),
            Err(Refused::NoSuchUser)
        );
        assert!(users.session(&new, now).unwrap().is_some());

        // A new password ends the user's sessions but the one it was changed in; another role, and taking the user
        // away, end them all.
        let kept = users.open_session("bob", now, None, false).unwrap().token;
        let other = users.open_session("bob", now, None, false).unwrap().token;
        let ada = users.open_session("ada", now, None, false).unwrap().token;
        users
            .set_password("bob", "a new made-up one", Some(&session_hash(&kept)))
            .unwrap();
        assert!(users.session(&kept, now).unwrap().is_some());
        assert_eq!(users.session(&other, now), Ok(None));
        assert!(
            users.session(&ada, now).unwrap().is_some(),
            "another user's stays"
        );
        users.set_role("bob", Role::Member).unwrap();
        assert!(
            users.session(&kept, now).unwrap().is_some(),
            "the same role is no change"
        );
        users.set_role("bob", Role::Guest).unwrap();
        assert_eq!(users.session(&kept, now), Ok(None));
        let again = users.open_session("bob", now, None, false).unwrap().token;
        assert_eq!(
            users.session(&again, now).unwrap().unwrap().user.role,
            Role::Guest
        );
        users.remove("bob").unwrap();
        assert_eq!(users.session(&again, now), Ok(None));

        // A user has at most so many sessions: one more ends the one used longest ago.
        users
            .create("cat", Role::Guest, "made-up password")
            .unwrap();
        let tokens: Vec<String> = (0..SESSIONS_PER_USER as u64)
            .map(|second| {
                users
                    .open_session("cat", now + second, None, false)
                    .unwrap()
                    .token
            })
            .collect();
        let newest = users
            .open_session("cat", now + 100, None, false)
            .unwrap()
            .token;
        assert_eq!(users.session(&tokens[0], now + 100), Ok(None));
        assert!(users.session(&tokens[1], now + 100).unwrap().is_some());
        assert!(users.session(&newest, now + 100).unwrap().is_some());
        // One opened in place of another of the user's takes that one's room, and ends no other.
        let again = users
            .open_session_in_place_of(Some(&newest), "cat", now + 101, None, false)
            .unwrap()
            .token;
        assert_eq!(users.session(&newest, now + 101), Ok(None));
        assert!(users.session(&tokens[1], now + 101).unwrap().is_some());
        assert!(users.session(&again, now + 101).unwrap().is_some());
    }

    #[test]
    fn sessions_are_kept_in_memory_and_in_the_identity_data_alike() {
        keeps_sessions(&Users::in_memory());
        let folder = folder("sessions");
        keeps_sessions(&Users::in_folder(&folder));
        // The identity data keep a session by the hash of its token only.
        let users = Users::in_folder(&folder);
        let opened = users
            .open_session("ada", 1_800_000_000, None, false)
            .unwrap();
        let text = std::fs::read_to_string(folder.join(IDENTITY)).unwrap();
        for token in [&opened.token, &opened.device] {
            assert!(!text.contains(token.as_str()), "{text}");
            assert!(text.contains(&session_hash(token)), "{text}");
        }
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// What a place for users does with the browsers they sign in on, whichever it is.
    fn keeps_devices(users: &Users) {
        const DAY: u64 = 24 * 60 * 60;
        let now = 1_800_000_000;
        users.create_first("ada", "made-up password").unwrap();
        users
            .create("bob", Role::Member, "made-up password")
            .unwrap();
        // A browser that brings no token, or one the node does not know, gets a new one, and is known by it for the
        // user who signed in on it.
        let first = users.open_session("ada", now, None, false).unwrap().device;
        assert!(token_form(&first), "{first}");
        let unknown = "0".repeat(64);
        let other = (users
            .open_session("ada", now, Some(&unknown), false)
            .unwrap())
        .device;
        assert_ne!(other, unknown);
        assert_eq!(
            users.device_of(&first, "ada", now),
            Ok(Some(session_hash(&first)))
        );
        assert_eq!(users.device_of(&first, "bob", now), Ok(None));
        assert_eq!(users.device_of("not a token", "ada", now), Ok(None));
        assert_eq!(users.device_of(&unknown, "ada", now), Ok(None));
        // Another user who signs in on it keeps its token, and is known on it too.
        let again = users.open_session("bob", now, Some(&first), false).unwrap();
        assert_eq!(again.device, first);
        assert!(users.device_of(&first, "bob", now).unwrap().is_some());
        // A browser is forgotten a year after a user last signed in on it, for a user with a new password, and for one
        // taken away.
        let late = now + DEVICE_DAYS * DAY;
        assert!(users.device_of(&first, "ada", late - 1).unwrap().is_some());
        assert_eq!(users.device_of(&first, "ada", late), Ok(None));
        users
            .set_password("ada", "a new made-up one", None)
            .unwrap();
        assert_eq!(users.device_of(&first, "ada", now), Ok(None));
        assert_eq!(users.device_of(&other, "ada", now), Ok(None));
        assert!(users.device_of(&first, "bob", now).unwrap().is_some());
        users.remove("bob").unwrap();
        assert_eq!(users.device_of(&first, "bob", now), Ok(None));
        // A user is remembered on so many browsers at most: one more forgets the one signed in on longest ago.
        let devices: Vec<String> = (0..DEVICES_PER_USER as u64)
            .map(|second| {
                users
                    .open_session("ada", now + second, None, false)
                    .unwrap()
                    .device
            })
            .collect();
        let newest = users
            .open_session("ada", now + 100, None, false)
            .unwrap()
            .device;
        assert_eq!(users.device_of(&devices[0], "ada", now + 100), Ok(None));
        assert!(
            users
                .device_of(&devices[1], "ada", now + 100)
                .unwrap()
                .is_some()
        );
        assert!(
            users
                .device_of(&newest, "ada", now + 100)
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn browsers_are_remembered_in_memory_and_in_the_identity_data_alike() {
        keeps_devices(&Users::in_memory());
        let folder = folder("devices");
        keeps_devices(&Users::in_folder(&folder));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_anti_forgery_token_is_made_of_the_session_s_and_tells_nothing_of_it() {
        let token = "a".repeat(64);
        let made = anti_forgery(&token);
        assert_eq!(made.len(), 64);
        assert_ne!(made, session_hash(&token));
        assert_ne!(made, anti_forgery(&"b".repeat(64)));
        assert_eq!(made, anti_forgery(&token));
    }
}
