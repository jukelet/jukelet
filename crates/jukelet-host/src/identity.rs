//! The identity data of a node (F-PRF-4, D26): the PINs of its profiles and the secrets its HTTP requests name
//! (F-ACT-4, D45), which are not configuration (ADR 0005, ADR 0006, F-CFG-6). They are kept in the file [`IDENTITY`]
//! of the node's state folder (ADR 0028), which is written whole and readable by the service's user only: the PINs as
//! Argon2id hashes, set with `jukeletd pin`, the secrets as they are, since a request sends them, set with
//! `jukeletd secret`, the tokens of incoming webhooks, made with `jukeletd hook`, and what a source keeps of the
//! sign-in of an account at its service (F-CFG-10, D87 of `plan-0.4.md`), written by the node when someone signs in
//! and when the service renews what it gave ([`SignIns`]), and the users of the node with their roles and the hashes
//! of their passwords, the sessions they signed in to, the browsers they signed in on and the hashes of their tokens'
//! secrets ([`crate::users`]).

use crate::users::{self, DeviceRecord, Record, SessionRecord, Sessions, TokenRecord};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The name of the file of identity data in the node's state folder.
pub const IDENTITY: &str = "identity.json";

/// How many digits a PIN has: as many as the screen of its digits takes.
pub use jukelet_core::profile::PIN_DIGITS;

/// The file as written.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: u32,
    /// The hash of each profile's PIN, by the key of the profile, in the form of the PHC string format.
    #[serde(default)]
    pins: BTreeMap<String, String>,
    /// Each secret, by its name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    secrets: BTreeMap<String, String>,
    /// The token of each incoming webhook, by its name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    hooks: BTreeMap<String, String>,
    /// What a source keeps of the sign-in of each account, by `<source>/<account>`: a text only its plugin reads.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    sign_ins: BTreeMap<String, String>,
    /// Each user, by its name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    users: BTreeMap<String, Record>,
    /// Each session a user signed in to, by the hash of its token.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    sessions: BTreeMap<String, SessionRecord>,
    /// Each browser users signed in on, by the hash of its token.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    devices: BTreeMap<String, DeviceRecord>,
    /// Each token of a user, by the hash of its secret.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    tokens: BTreeMap<String, TokenRecord>,
}

/// The identity data of a node, as its file has them.
#[derive(Debug)]
pub struct Identity {
    path: PathBuf,
    pins: BTreeMap<String, String>,
    secrets: BTreeMap<String, String>,
    hooks: BTreeMap<String, String>,
    sign_ins: BTreeMap<String, String>,
    users: BTreeMap<String, Record>,
    sessions: Sessions,
}

/// How many random bytes a webhook's token has: 256 bits, written as 64 hexadecimal digits.
const TOKEN_BYTES: usize = 32;

impl Identity {
    /// Reads the identity data in the state folder `folder`; a folder without the file has none yet.
    pub fn open(folder: &Path) -> Result<Self, String> {
        Self::read(folder.join(IDENTITY))
    }

    /// Reads the file at `path`.
    fn read(path: PathBuf) -> Result<Self, String> {
        let cannot = |reason: String| {
            format!(
                "the identity data '{}' cannot be read: {reason}",
                path.display()
            )
        };
        let (pins, secrets, hooks, sign_ins, users, sessions) = match std::fs::read(&path) {
            Ok(bytes) => {
                let document: Document =
                    serde_json::from_slice(&bytes).map_err(|error| cannot(error.to_string()))?;
                if document.schema != 1 {
                    return Err(cannot(format!(
                        "it is of schema {}, and this program reads 1",
                        document.schema
                    )));
                }
                // A hash that is not one could never be matched, and every PIN would count as wrong: the file is
                // refused instead (found by the review of A3).
                for (profile, hash) in &document.pins {
                    if PasswordHash::new(hash).is_err() {
                        return Err(cannot(format!(
                            "the PIN of the profile '{profile}' is not a hash this program can check"
                        )));
                    }
                }
                // A secret edited in by hand is held to what `set_secret` takes, so that what is sent is one line and
                // what is said of a request can leave it out.
                for (name, secret) in &document.secrets {
                    if valid_secret_name(name).is_err() || !valid_secret(secret) {
                        return Err(cannot(format!(
                            "the secret '{name}' is not one this program takes: a name of one lower-case word, \
                             and a value of one line, not empty"
                        )));
                    }
                }
                for (name, token) in &document.hooks {
                    if valid_secret_name(name).is_err() || !valid_token(token) {
                        return Err(cannot(format!(
                            "the token of the webhook '{name}' is not one this program made"
                        )));
                    }
                }
                for (name, kept) in &document.sign_ins {
                    if !valid_sign_in_name(name) || !valid_secret(kept) {
                        return Err(cannot(format!(
                            "the sign-in '{name}' is not one this program kept"
                        )));
                    }
                }
                // A user edited in by hand is held to what the program keeps: a name it would take, and a password
                // that some password matches.
                for (name, record) in &document.users {
                    users::valid_name(name).map_err(&cannot)?;
                    if let Some(why) = record.invalid() {
                        return Err(cannot(format!(
                            "the user '{name}' is not one this program keeps: {why}"
                        )));
                    }
                }
                // A session is kept by the hash of its token, which no one finds a token for; one of a name that is
                // no user's any more is no one's, and the next change of the users takes it away.
                for (hash, session) in &document.sessions {
                    if !valid_token(hash) || users::valid_name(&session.user).is_err() {
                        return Err(cannot(
                            "a session is not one this program kept: the hash of a token and a user's name".into(),
                        ));
                    }
                }
                for (hash, device) in &document.devices {
                    if !valid_token(hash)
                        || (device.users.iter()).any(|user| users::valid_name(user).is_err())
                    {
                        return Err(cannot(
                            "a browser is not one this program kept: the hash of a token and users' names".into(),
                        ));
                    }
                }
                for (hash, token) in &document.tokens {
                    if let Some(why) = (!valid_token(hash))
                        .then_some("it is not kept by the hash of a secret")
                        .or_else(|| token.invalid())
                    {
                        return Err(cannot(format!(
                            "a token is not one this program kept: {why}"
                        )));
                    }
                }
                (
                    document.pins,
                    document.secrets,
                    document.hooks,
                    document.sign_ins,
                    document.users,
                    Sessions {
                        open: document.sessions,
                        devices: document.devices,
                        tokens: document.tokens,
                    },
                )
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Default::default(),
            Err(error) => return Err(cannot(error.to_string())),
        };
        Ok(Self {
            path,
            pins,
            secrets,
            hooks,
            sign_ins,
            users,
            sessions,
        })
    }

    /// The users, by their names, and their sessions and the browsers they signed in on.
    pub(crate) fn users(&self) -> (&BTreeMap<String, Record>, &Sessions) {
        (&self.users, &self.sessions)
    }

    /// Changes the users and their sessions as [`change_if`](Self::change_if) changes the identity data: `change` says,
    /// beside its answer, whether it changed anything, and the file is written only if it did.
    pub(crate) fn change_users<T>(
        &mut self,
        change: impl FnOnce(&mut BTreeMap<String, Record>, &mut Sessions) -> (T, bool),
    ) -> Result<T, String> {
        self.change_if(|now| change(&mut now.users, &mut now.sessions))
    }

    /// What is kept of the sign-in of the account of a source, if anything.
    pub fn sign_in(&self, source: &str, account: &str) -> Option<&str> {
        (self.sign_ins.get(&format!("{source}/{account}"))).map(String::as_str)
    }

    /// The source and the account of every sign-in something is kept of, in the order of their names.
    pub fn sign_ins(&self) -> impl Iterator<Item = (&str, &str)> {
        // An account's key has no `/`, whatever the key of a source has.
        (self.sign_ins.keys()).filter_map(|name| name.rsplit_once('/'))
    }

    /// Keeps this of the sign-in of the account of a source, one line that is not empty, and writes the file.
    pub fn set_sign_in(&mut self, source: &str, account: &str, kept: &str) -> Result<(), String> {
        let name = format!("{source}/{account}");
        if !valid_sign_in_name(&name) {
            return Err(format!(
                "'{name}' cannot name a sign-in: a source and an account, each as the configuration names it"
            ));
        }
        if !valid_secret(kept) {
            return Err("what is kept of a sign-in is one line, and not empty".into());
        }
        self.change(|now| drop(now.sign_ins.insert(name, kept.to_owned())))
    }

    /// Forgets the sign-in of the account of a source and writes the file; says whether one was kept. Where none
    /// is kept under these keys nothing is written and nothing is made: whoever asks with keys of their own
    /// making leaves the state folder as it was.
    pub fn clear_sign_in(&mut self, source: &str, account: &str) -> Result<bool, String> {
        let name = format!("{source}/{account}");
        // What the file has now says so without holding it for a change, which would make the file to hold.
        let now = Self::read(self.path.clone())?;
        if !now.sign_ins.contains_key(&name) {
            *self = now;
            return Ok(false);
        }
        // Another program may have forgotten it meanwhile: that is decided on what the file has when it is held.
        self.change_if(|now| {
            let kept = now.sign_ins.remove(&name).is_some();
            (kept, kept)
        })
    }

    /// The name of the webhook whose token this is, if one is. Every token is compared whole, so that how long the
    /// answer takes does not say how much of a guess was right.
    pub fn webhook_of(&self, token: &str) -> Option<&str> {
        let mut found = None;
        for (name, kept) in &self.hooks {
            if same(kept.as_bytes(), token.as_bytes()) {
                found = Some(name.as_str());
            }
        }
        found
    }

    /// Makes a new token for the webhook of this name, which replaces the one it had, and writes the file; returns
    /// the token.
    pub fn make_webhook(&mut self, name: &str) -> Result<String, String> {
        valid_secret_name(name).map_err(|_| {
            format!("'{name}' cannot name a webhook: one lower-case word, as `door-bell`")
        })?;
        let mut bytes = [0; TOKEN_BYTES];
        getrandom::fill(&mut bytes)
            .map_err(|error| format!("no random token can be made: {error}"))?;
        let token: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        self.change(|now| drop(now.hooks.insert(name.to_owned(), token.clone())))?;
        Ok(token)
    }

    /// Takes the webhook of this name away, and writes the file; says whether there was one.
    pub fn clear_webhook(&mut self, name: &str) -> Result<bool, String> {
        self.change(|now| now.hooks.remove(name).is_some())
    }

    /// The secret of this name, if one is set.
    pub fn secret(&self, name: &str) -> Option<&str> {
        self.secrets.get(name).map(String::as_str)
    }

    /// Sets the secret of this name, and writes the file. A secret is one line, not empty.
    pub fn set_secret(&mut self, name: &str, value: &str) -> Result<(), String> {
        valid_secret_name(name)?;
        if !valid_secret(value) {
            return Err("a secret is one line, and not empty".into());
        }
        self.change(|now| drop(now.secrets.insert(name.to_owned(), value.to_owned())))
    }

    /// Takes the secret of this name away and writes the file; says whether there was one.
    pub fn clear_secret(&mut self, name: &str) -> Result<bool, String> {
        self.change(|now| now.secrets.remove(name).is_some())
    }

    /// Whether the profile has a PIN.
    pub fn has_pin(&self, profile: &str) -> bool {
        self.pins.contains_key(profile)
    }

    /// Whether `pin` is the profile's PIN; never for a profile without one. It takes as long as the hash is meant to
    /// take: tens of milliseconds on a desktop, more on a small board.
    pub fn check_pin(&self, profile: &str, pin: &str) -> bool {
        (self.pins.get(profile)).is_some_and(|hash| {
            Argon2::default()
                .verify_password(pin.as_bytes(), hash.as_str())
                .is_ok()
        })
    }

    /// Gives the profile this PIN, of [`PIN_DIGITS`] digits, and writes the file.
    pub fn set_pin(&mut self, profile: &str, pin: &str) -> Result<(), String> {
        valid_pin(pin)?;
        let hash = Argon2::default()
            .hash_password(pin.as_bytes())
            .map_err(|error| format!("the PIN cannot be hashed: {error}"))?;
        // The hash takes long and is made before the file is held.
        let hash = hash.to_string();
        self.change(|now| drop(now.pins.insert(profile.to_owned(), hash)))
    }

    /// Takes the profile's PIN away and writes the file; says whether it had one.
    pub fn clear_pin(&mut self, profile: &str) -> Result<bool, String> {
        self.change(|now| now.pins.remove(profile).is_some())
    }

    /// Reads a copy of identity data from the file at `path`, as `jukeletd backup` writes one, and checks it as
    /// [`open`](Self::open) checks a node's own (F-CFG-10). A file that is not there is an error here.
    pub fn read_copy(path: &Path) -> Result<Self, String> {
        if !path.is_file() {
            return Err(format!(
                "the identity data '{}' cannot be read: there is no such file",
                path.display()
            ));
        }
        Self::read(path.to_owned())
    }

    /// Makes the identity data of the state folder `folder` those of `copy`, every PIN, secret, webhook, sign-in and user,
    /// and writes the file, readable by its owner only, as every change is written. What the folder had is not read,
    /// so a file that cannot be read any more is replaced too.
    ///
    /// The users' tokens are not put back: a copy older than the folder's data would bring back tokens revoked since,
    /// and lose those made since, and nobody could tell which from the list. Every user makes its tokens again. Returns
    /// how many tokens the copy had.
    pub fn put_back(folder: &Path, copy: Self) -> Result<usize, String> {
        let mut put = Self {
            path: folder.join(IDENTITY),
            ..copy
        };
        let tokens = std::mem::take(&mut put.sessions.tokens).len();
        let _held = put.hold()?;
        put.write()?;
        Ok(tokens)
    }

    /// Changes the identity data and writes the file, so that no change of another program is undone: nobody else
    /// changes the file meanwhile, and the change is made to what the file has now, not to what this program read
    /// before. Afterwards these are the data as written; a change that cannot be written is not made.
    ///
    /// Programs wait for each other at a file beside the data, which the system locks for one of them at a time and
    /// which stays. Where the system cannot lock a file the change is made without waiting, as before.
    fn change<T>(&mut self, change: impl FnOnce(&mut Self) -> T) -> Result<T, String> {
        self.change_if(|now| (change(now), true))
    }

    /// As [`change`](Self::change), for a change that says, beside its answer, whether it changed anything: the
    /// file is written only if it did.
    fn change_if<T>(&mut self, change: impl FnOnce(&mut Self) -> (T, bool)) -> Result<T, String> {
        let _held = self.hold()?;
        let mut now = Self::read(self.path.clone())?;
        let (out, changed) = change(&mut now);
        if changed {
            now.write()?;
        }
        *self = now;
        // The file is let go when `_held` is dropped, here.
        Ok(out)
    }

    /// Waits until this program holds the file beside the data that programs wait at, and returns it: the system lets
    /// go of it when it is dropped. Where the system cannot lock a file, it is returned without waiting.
    fn hold(&self) -> Result<std::fs::File, String> {
        let cannot = |error: std::io::Error| {
            format!(
                "the identity data '{}' cannot be held for a change: {error}",
                self.path.display()
            )
        };
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder).map_err(cannot)?;
        }
        let mut beside = self.path.clone().into_os_string();
        beside.push(".lock");
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(false);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let held = options.open(PathBuf::from(beside)).map_err(cannot)?;
        match held.lock() {
            Err(error) if error.kind() != std::io::ErrorKind::Unsupported => {
                return Err(cannot(error));
            }
            _ => {}
        }
        Ok(held)
    }

    /// Writes the file whole: beside itself first, readable by its owner only and made durable, and then in its
    /// place, so that a power cut leaves the old file or the new one.
    fn write(&self) -> Result<(), String> {
        let cannot = |error: std::io::Error| {
            format!(
                "the identity data cannot be written to '{}': {error}",
                self.path.display()
            )
        };
        let document = Document {
            schema: 1,
            pins: self.pins.clone(),
            secrets: self.secrets.clone(),
            hooks: self.hooks.clone(),
            sign_ins: self.sign_ins.clone(),
            users: self.users.clone(),
            sessions: self.sessions.open.clone(),
            devices: self.sessions.devices.clone(),
            tokens: self.sessions.tokens.clone(),
        };
        let text = serde_json::to_vec_pretty(&document).map_err(|error| error.to_string())?;
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder).map_err(cannot)?;
        }
        let mut beside = self.path.clone().into_os_string();
        beside.push(".new");
        let beside = PathBuf::from(beside);
        let written = (|| {
            // A file left beside it, by a write that stopped or by hand, is taken away first, so that the new one is
            // created, with the mode below, and does not keep the mode of the old.
            match std::fs::remove_file(&beside) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let mut file = options.open(&beside)?;
            file.write_all(&text)?;
            file.sync_all()?;
            std::fs::rename(&beside, &self.path)
        })();
        if written.is_err() {
            let _ = std::fs::remove_file(&beside);
        }
        written.map_err(cannot)
    }
}

/// Fills `bytes` with random bytes of the system's, as the secrets of the identity data are made of; for a plugin
/// that needs some for a sign-in, since a plugin has no way to the system of its own.
pub fn random(bytes: &mut [u8]) -> Result<(), String> {
    getrandom::fill(bytes).map_err(|error| format!("the system gave no random bytes: {error}"))
}

/// Whether `name` can name a sign-in: `<source>/<account>`, each a key as the configuration writes one.
fn valid_sign_in_name(name: &str) -> bool {
    name.split_once('/').is_some_and(|(source, account)| {
        source.parse::<jukelet_domain::id::ConfigKey>().is_ok()
            && account.parse::<jukelet_domain::id::Slug>().is_ok()
    })
}

/// Where the sign-ins of the accounts of sources are kept while a node runs: the identity data of its state folder,
/// or, for a node without one, the node's memory, where they end with it.
///
/// The node reads its identity data once, at its start, and `jukeletd pin` and its like write the file while the
/// node runs. A sign-in is therefore kept by reading the file, changing the one sign-in and writing the file, so
/// that nothing else in it is put back to what it was; every change of the identity data, by this program or
/// another, waits for the one before.
#[derive(Debug, Clone)]
pub struct SignIns(Kept);

#[derive(Debug, Clone)]
enum Kept {
    File(PathBuf),
    Memory(std::sync::Arc<std::sync::Mutex<BTreeMap<String, String>>>),
}

impl Default for SignIns {
    fn default() -> Self {
        Self::in_memory()
    }
}

impl SignIns {
    /// In the identity data of the state folder `folder`.
    pub fn in_folder(folder: &Path) -> Self {
        Self(Kept::File(folder.to_owned()))
    }

    /// In the node's memory only.
    pub fn in_memory() -> Self {
        Self(Kept::Memory(std::sync::Arc::default()))
    }

    /// Whether what is kept outlives the node.
    pub fn lasting(&self) -> bool {
        matches!(self.0, Kept::File(_))
    }

    /// What is kept of the sign-in of the account of a source, if anything.
    pub fn load(&self, source: &str, account: &str) -> Result<Option<String>, String> {
        match &self.0 {
            Kept::File(folder) => {
                Ok((Identity::open(folder)?.sign_in(source, account)).map(str::to_owned))
            }
            Kept::Memory(kept) => {
                let kept = kept
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                Ok(kept.get(&format!("{source}/{account}")).cloned())
            }
        }
    }

    /// The source and the account of every sign-in something is kept of, in the order of their names: those of
    /// accounts and sources the configuration no longer has among them, which nothing else lists.
    pub fn kept(&self) -> Result<Vec<(String, String)>, String> {
        let owned = |(source, account): (&str, &str)| (source.to_owned(), account.to_owned());
        match &self.0 {
            Kept::File(folder) => Ok(Identity::open(folder)?.sign_ins().map(owned).collect()),
            Kept::Memory(kept) => {
                let kept = kept
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                Ok((kept.keys())
                    .filter_map(|name| name.rsplit_once('/'))
                    .map(owned)
                    .collect())
            }
        }
    }

    /// Keeps this of the sign-in, in place of what was kept.
    pub fn save(&self, source: &str, account: &str, text: &str) -> Result<(), String> {
        match &self.0 {
            Kept::File(folder) => Identity::open(folder)?.set_sign_in(source, account, text),
            Kept::Memory(kept) => {
                let mut kept = kept
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                kept.insert(format!("{source}/{account}"), text.to_owned());
                Ok(())
            }
        }
    }

    /// Forgets the sign-in; none kept is no failure.
    pub fn clear(&self, source: &str, account: &str) -> Result<(), String> {
        self.forget(source, account).map(drop)
    }

    /// Forgets the sign-in, and says whether one was kept.
    pub fn forget(&self, source: &str, account: &str) -> Result<bool, String> {
        match &self.0 {
            Kept::File(folder) => Identity::open(folder)?.clear_sign_in(source, account),
            Kept::Memory(kept) => {
                let mut kept = kept
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                Ok(kept.remove(&format!("{source}/{account}")).is_some())
            }
        }
    }
}

/// Checks that `profile` can be the key of a profile, as the configuration writes keys.
pub fn valid_profile(profile: &str) -> Result<(), String> {
    (profile.parse::<jukelet_domain::id::ConfigKey>())
        .map(drop)
        .map_err(|error| format!("'{profile}' is not the key of a profile: {error}"))
}

/// Checks that `name` can name a secret, as a request writes it: one lower-case word.
pub fn valid_secret_name(name: &str) -> Result<(), String> {
    (name.parse::<jukelet_domain::id::Slug>())
        .map(drop)
        .map_err(|_| format!("'{name}' cannot name a secret: one lower-case word, as `ha-token`"))
}

/// Whether a token is one [`Identity::make_webhook`] makes.
fn valid_token(token: &str) -> bool {
    token.len() == 2 * TOKEN_BYTES && token.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Whether two byte strings are the same, compared in a time that depends on their lengths only.
pub(crate) fn same(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && (left.iter().zip(right)).fold(0, |differ, (left, right)| differ | (left ^ right)) == 0
}

/// Whether a secret's value is one a request may send: one line, not empty.
fn valid_secret(value: &str) -> bool {
    !value.is_empty() && !value.contains(['\r', '\n'])
}

/// Checks that a PIN is [`PIN_DIGITS`] digits.
pub fn valid_pin(pin: &str) -> Result<(), String> {
    if pin.len() == PIN_DIGITS && pin.bytes().all(|byte| byte.is_ascii_digit()) {
        Ok(())
    } else {
        Err(format!("a PIN is {PIN_DIGITS} digits"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("jukelet-identity-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    #[test]
    fn a_copy_put_back_brings_no_token_back() {
        let from = folder("copy-tokens");
        let users = crate::users::Users::in_folder(&from);
        users.create_first("ada", "made-up password").unwrap();
        let wanted = crate::users::Wanted {
            name: "assistant",
            scopes: &[jukelet_api::token::Scope::Read],
            profiles: None,
            expires: u64::MAX,
            within: None,
        };
        let at = crate::users::TokenTime::trusted(1_000);
        let (_, secret) = (users.make_token_traced("ada", &wanted, at, &mut || Ok(()))).unwrap();
        let copy = Identity::read_copy(&from.join(IDENTITY)).unwrap();
        let to = folder("put-back-tokens");
        std::fs::create_dir_all(&to).unwrap();
        assert_eq!(Identity::put_back(&to, copy), Ok(1));
        let put = crate::users::Users::in_folder(&to);
        assert_eq!(put.tokens(None, 1_000).unwrap(), []);
        assert!(put.token(&secret, 1_000).unwrap().is_none());
        // The users come back, with their passwords.
        assert!(put.check("ada", "made-up password").unwrap().is_some());
        let _ = std::fs::remove_dir_all(&from);
        let _ = std::fs::remove_dir_all(&to);
    }

    #[test]
    fn a_pin_is_kept_as_a_hash_and_checked() {
        let folder = folder("kept");
        let mut identity = Identity::open(&folder).unwrap();
        assert!(!identity.has_pin("leo"));
        assert!(!identity.check_pin("leo", "1234"));
        // A file left beside it, readable by everyone, does not give the new file its mode.
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("identity.json.new"), "left").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let open = std::fs::Permissions::from_mode(0o644);
            std::fs::set_permissions(folder.join("identity.json.new"), open).unwrap();
        }

        identity.set_pin("leo", "1234").unwrap();
        let written = std::fs::read_to_string(folder.join(IDENTITY)).unwrap();
        assert!(written.contains("$argon2id$"), "{written}");
        assert!(!written.contains("1234"), "{written}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(folder.join(IDENTITY))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        // Read again, as a node that starts.
        let identity = Identity::open(&folder).unwrap();
        assert!(identity.has_pin("leo"));
        assert!(identity.check_pin("leo", "1234"));
        assert!(!identity.check_pin("leo", "4321"));
        assert!(!identity.check_pin("mia", "1234"));

        let mut identity = identity;
        assert_eq!(identity.clear_pin("leo"), Ok(true));
        assert_eq!(identity.clear_pin("leo"), Ok(false));
        assert!(!Identity::open(&folder).unwrap().has_pin("leo"));
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// What a place for sign-ins does, whichever it is.
    fn keeps_sign_ins(kept: &SignIns) {
        assert_eq!(kept.load("spotify", "family"), Ok(None));
        assert_eq!(kept.clear("spotify", "family"), Ok(()));
        kept.save("spotify", "family", "made-up-one").unwrap();
        kept.save("spotify", "kids", "made-up-two").unwrap();
        kept.save("other", "family", "made-up-three").unwrap();
        // A copy is a hand on the same place, and each account of each source has its own.
        let copy = kept.clone();
        assert_eq!(
            copy.load("spotify", "family"),
            Ok(Some("made-up-one".into()))
        );
        assert_eq!(copy.load("spotify", "kids"), Ok(Some("made-up-two".into())));
        assert_eq!(
            copy.load("other", "family"),
            Ok(Some("made-up-three".into()))
        );
        copy.save("spotify", "family", "made-up-four").unwrap();
        assert_eq!(
            kept.load("spotify", "family"),
            Ok(Some("made-up-four".into()))
        );
        let named = |source: &str, account: &str| (source.to_owned(), account.to_owned());
        assert_eq!(
            kept.kept(),
            Ok(vec![
                named("other", "family"),
                named("spotify", "family"),
                named("spotify", "kids")
            ])
        );
        assert_eq!(kept.forget("spotify", "family"), Ok(true));
        assert_eq!(kept.forget("spotify", "family"), Ok(false));
        assert_eq!(
            kept.kept(),
            Ok(vec![named("other", "family"), named("spotify", "kids")])
        );
        assert_eq!(copy.load("spotify", "family"), Ok(None));
        assert_eq!(copy.load("spotify", "kids"), Ok(Some("made-up-two".into())));
    }

    /// Two writers of one file: a node that keeps what its sources renew, and a program that read the file once
    /// and sets secrets and a PIN one after another, as `jukeletd pin` does while the node runs. Neither undoes
    /// the other, though each writes the file whole.
    #[test]
    fn two_programs_that_change_the_identity_data_do_not_undo_each_other() {
        let folder = folder("two-writers");
        let kept = SignIns::in_folder(&folder);
        let mut other = Identity::open(&folder).unwrap();
        let renewals = std::thread::spawn(move || {
            for round in 0..40 {
                (kept.save("spotify", "family", &format!("made-up-{round}"))).unwrap();
                (kept.save("spotify", &format!("account-{round}"), "made-up")).unwrap();
            }
        });
        for round in 0..40 {
            (other.set_secret(&format!("secret-{round}"), "made-up")).unwrap();
        }
        other.set_pin("leo", "1234").unwrap();
        renewals.join().unwrap();
        let identity = Identity::open(&folder).unwrap();
        assert_eq!(identity.sign_in("spotify", "family"), Some("made-up-39"));
        for round in 0..40 {
            assert!(
                identity
                    .sign_in("spotify", &format!("account-{round}"))
                    .is_some()
            );
            assert!(identity.secret(&format!("secret-{round}")).is_some());
        }
        assert!(identity.check_pin("leo", "1234"));
        // The file that programs wait at is the owner's only, as the data are.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let lock = std::fs::metadata(folder.join("identity.json.lock")).unwrap();
            assert_eq!(lock.permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn forgetting_a_sign_in_that_is_not_kept_writes_nothing() {
        // A state folder without identity data stays without: no file, no file to wait at, no folder.
        let none = folder("forget-nothing");
        let kept = SignIns::in_folder(&none);
        assert_eq!(kept.forget("made-up", "nobody"), Ok(false));
        assert!(!none.exists());

        // Identity data that has other things is not written again: the file is the one it was.
        let some = folder("forget-nothing-of-some");
        let kept = SignIns::in_folder(&some);
        kept.save("spotify", "family", "made-up-one").unwrap();
        let file = some.join("identity.json");
        let written = |file: &Path| {
            let said = std::fs::metadata(file).unwrap();
            #[cfg(unix)]
            let which = std::os::unix::fs::MetadataExt::ino(&said);
            #[cfg(not(unix))]
            let which = 0;
            (
                which,
                said.modified().unwrap(),
                std::fs::read(file).unwrap(),
            )
        };
        let before = written(&file);
        assert_eq!(kept.forget("spotify", "nobody"), Ok(false));
        assert_eq!(kept.forget("made-up", "family"), Ok(false));
        assert_eq!(written(&file), before);
        // One that is kept is forgotten, and the file written.
        assert_eq!(kept.forget("spotify", "family"), Ok(true));
        assert_ne!(written(&file).2, before.2);
        let _ = std::fs::remove_dir_all(&some);
    }

    #[test]
    fn sign_ins_are_kept_in_memory_and_in_the_identity_data_alike() {
        let memory = SignIns::in_memory();
        assert!(!memory.lasting());
        keeps_sign_ins(&memory);

        let folder = folder("sign-ins");
        let file = SignIns::in_folder(&folder);
        assert!(file.lasting());
        keeps_sign_ins(&file);
        // In the file they outlive the program, beside what else is there, and neither undoes the other: a PIN set
        // by another run of the program after this one read the file is still there after a sign-in is kept.
        let mut identity = Identity::open(&folder).unwrap();
        assert_eq!(identity.sign_in("spotify", "kids"), Some("made-up-two"));
        identity.set_pin("leo", "1234").unwrap();
        file.save("spotify", "family", "made-up-five").unwrap();
        let identity = Identity::open(&folder).unwrap();
        assert!(identity.has_pin("leo"));
        assert_eq!(identity.sign_in("spotify", "family"), Some("made-up-five"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(folder.join(IDENTITY)).unwrap();
            assert_eq!(mode.permissions().mode() & 0o777, 0o600);
        }

        // What cannot be kept is refused and changes nothing; a file with a sign-in nobody could have kept is not
        // read.
        assert!(file.save("spotify", "family", "two\nlines").is_err());
        assert!(file.save("spotify", "family", "").is_err());
        assert!(file.save("Spotify", "family", "made-up").is_err());
        assert!(file.save("spotify", "a/b", "made-up").is_err());
        assert_eq!(
            file.load("spotify", "family"),
            Ok(Some("made-up-five".into()))
        );
        std::fs::write(
            folder.join(IDENTITY),
            r#"{"schema":1,"sign_ins":{"no source":"made-up"}}"#,
        )
        .unwrap();
        assert!(file.load("spotify", "family").is_err());
        assert!(file.save("spotify", "family", "made-up").is_err());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_pin_is_four_digits_and_a_file_not_understood_is_refused() {
        for wrong in ["123", "12345", "12a4", "", "١٢٣٤"] {
            assert!(valid_pin(wrong).is_err(), "{wrong}");
        }
        let folder = folder("refused");
        let mut identity = Identity::open(&folder).unwrap();
        assert!(identity.set_pin("leo", "12").is_err());
        assert!(!folder.join(IDENTITY).exists());

        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(IDENTITY), "{ \"schema\": 2 }").unwrap();
        let refused = Identity::open(&folder).unwrap_err();
        assert!(refused.contains("schema 2"), "{refused}");
        std::fs::write(folder.join(IDENTITY), "not json").unwrap();
        assert!(Identity::open(&folder).is_err());
        std::fs::write(
            folder.join(IDENTITY),
            "{ \"schema\": 1, \"pins\": { \"mia\": \"garbage\" } }",
        )
        .unwrap();
        let refused = Identity::open(&folder).unwrap_err();
        assert!(refused.contains("'mia' is not a hash"), "{refused}");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_secret_is_kept_beside_the_pins_and_cleared() {
        let folder = folder("secrets");
        let mut identity = Identity::open(&folder).unwrap();
        assert_eq!(identity.secret("ha-token"), None);
        identity.set_pin("leo", "1234").unwrap();
        identity
            .set_secret("ha-token", "Bearer made-up-token")
            .unwrap();
        assert!(identity.set_secret("Not A Name", "x").is_err());
        assert!(identity.set_secret("two-lines", "a\nb").is_err());
        assert!(identity.set_secret("empty", "").is_err());
        let read = Identity::open(&folder).unwrap();
        assert_eq!(read.secret("ha-token"), Some("Bearer made-up-token"));
        assert!(read.check_pin("leo", "1234"));
        let mut read = read;
        assert!(read.clear_secret("ha-token").unwrap());
        assert!(!read.clear_secret("ha-token").unwrap());
        assert_eq!(Identity::open(&folder).unwrap().secret("ha-token"), None);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_secret_edited_in_by_hand_is_held_to_the_same_rules() {
        let folder = folder("by-hand");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join(IDENTITY),
            r#"{ "schema": 1, "secrets": { "hook": "" } }"#,
        )
        .unwrap();
        assert!(Identity::open(&folder).is_err());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_webhook_has_a_token_of_its_own_that_names_it() {
        let folder = folder("hooks");
        let mut identity = Identity::open(&folder).unwrap();
        let bell = identity.make_webhook("door-bell").unwrap();
        let other = identity.make_webhook("lights").unwrap();
        assert_eq!(bell.len(), 64);
        assert_ne!(bell, other);
        let read = Identity::open(&folder).unwrap();
        assert_eq!(read.webhook_of(&bell), Some("door-bell"));
        assert_eq!(read.webhook_of(&other), Some("lights"));
        assert_eq!(read.webhook_of(&bell[..63]), None);
        assert_eq!(read.webhook_of(""), None);
        let mut read = read;
        let again = read.make_webhook("door-bell").unwrap();
        assert_eq!(read.webhook_of(&bell), None, "a new token replaces the old");
        assert_eq!(read.webhook_of(&again), Some("door-bell"));
        assert!(read.clear_webhook("door-bell").unwrap());
        assert_eq!(read.webhook_of(&again), None);
        assert!(read.make_webhook("Door Bell").is_err());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
