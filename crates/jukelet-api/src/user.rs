//! The users of a node (F-USR-1, ADR 0023): the people who manage the household's jukebox through the WebUI, the API
//! and MCP, each with a role of ADR 0013, as ADR 0036 names them.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What a user may do (ADR 0013, ADR 0036). The node checks it on each operation.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    /// Everything: also users, tokens, plugins, sources, secrets and updates. A node always has one at least, once
    /// it is set up.
    Administrator,
    /// Plays from the remote, edits screens, series, cards, rules and limits, corrects progress and counters, views
    /// the history of the profiles it is permitted, activates its own private profile, overrides standing
    /// restrictions and manages public profiles. It does not manage users, tokens, plugins, sources, secrets or
    /// updates.
    Member,
    /// Plays within the limits of a party, which are not built yet; nothing else.
    Guest,
}
