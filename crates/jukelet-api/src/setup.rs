//! The setup of a node without users (ADR 0023): its first administrator is made by whoever enters the setup code that
//! only the device shows, in its log, on its console and, when asked, on its control surfaces.

use crate::user::User;
use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `setup.status`: whether the node waits for its first administrator.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SetupStatus {}

impl Operation for SetupStatus {
    const NAME: &'static str = "setup.status";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::Setup;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = SetupNeeded;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SetupNeeded {
    /// Whether the node has no user yet: `setup.finish` makes the first, an administrator.
    pub needed: bool,
}

/// `setup.show-code`: shows the setup code on every control surface attached to the node, for two minutes or until a
/// key of it is pressed, in place of what each shows; then each shows what it showed before. Refused with `conflict`
/// once the node has a user (`setup-done`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ShowSetupCode {}

impl Operation for ShowSetupCode {
    const NAME: &'static str = "setup.show-code";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::Setup;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = ();
}

/// `setup.finish`: makes the node's first user, an administrator, with the setup code the device shows. The code is
/// read without regard to case, spaces or the hyphen, with `I` and `L` as `1` and `O` as `0`. Refused with
/// `validation` for a name or a password that breaks the rules of `user.create` (`invalid-name`, `invalid-password`),
/// with `permission` for a wrong code (`setup-code-wrong`; after five the node makes a new code and shows it where it
/// showed the last), and with `conflict` once the node has a user (`setup-done`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct FinishSetup {
    /// The setup code, as `7KQM-2XRB`.
    pub code: String,
    pub name: String,
    pub password: String,
}

/// The code and the password are not shown: a command that is printed, as in a log or a failed assertion, does not
/// give them away.
impl core::fmt::Debug for FinishSetup {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("FinishSetup")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl Operation for FinishSetup {
    const NAME: &'static str = "setup.finish";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::Setup;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = User;
}
