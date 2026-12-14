//! `jukelet audit log`: the audit trail of a running node (ADR 0023), through the query `audit.log`, oldest first:
//! who changed the configuration and who signed accounts in and out, never with the content.

use crate::Said;
use crate::status::read;
use jukelet_api::audit::{Audited, Edited, Entry, Trail, Who};
use jukelet_api::node::InstanceKind;
use jukelet_api::rules::Confidence;
use jukelet_api::token::Scope;
use jukelet_api::user::Role;
use std::fmt::Write;

pub fn log(node: &str) -> Said {
    match lines(node) {
        Ok(out) => Said {
            out,
            ..Said::default()
        },
        Err(problem) => Said {
            problems: format!("jukelet: {problem}\n"),
            ..Said::default()
        },
    }
}

fn lines(node: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut after: Option<u64> = None;
    loop {
        let argument = after.map_or(String::new(), |after| format!("?after={after}"));
        let trail: Trail = read(node, "audit.log", &argument)?;
        for entry in &trail.entries {
            let _ = writeln!(out, "{}", line(entry));
        }
        match trail.more_after {
            // A node that answers a position it was already asked after would be asked the same for ever.
            Some(more) if after.is_some_and(|after| more <= after) => {
                let after = after.unwrap_or_default();
                return Err(format!(
                    "the node answered audit.log after {after} with more after {more}, which does not read on"
                ));
            }
            Some(more) => after = Some(more),
            None => break,
        }
    }
    if out.is_empty() {
        out.push_str("The audit trail has nothing yet.\n");
    }
    Ok(out)
}

/// One entry as a line: its position, which a later entry may name; when, how sure that time is; who; and what to
/// what.
fn line(entry: &Entry) -> String {
    let sure = match entry.confidence {
        Some(Confidence::Uncertain) => " (time uncertain)",
        _ => "",
    };
    let who = match &entry.who {
        Who::Local => "this machine".to_string(),
        Who::User { name, token: None } => format!("the user {name}"),
        Who::User {
            name,
            token: Some(token),
        } => format!("the user {name} with the token {token}"),
        Who::Integration { key } => format!("the integration {key}"),
    };
    format!(
        "{}  {}{sure}  {who}: {}",
        entry.position,
        entry.at,
        what(&entry.what)
    )
}

fn what(what: &Audited) -> String {
    match what {
        Audited::ConfigChanged { edits } => {
            let edits: Vec<String> = (edits.iter())
                .map(|edit| match edit {
                    Edited::Set { path } => format!("set {}", path.join(".")),
                    Edited::Drop { path } => format!("dropped {}", path.join(".")),
                })
                .collect();
            format!("changed the configuration: {}", edits.join("; "))
        }
        Audited::ConfigNotChanged { entry } => {
            format!("the change of the configuration of entry {entry} was not made after all")
        }
        Audited::ConfigUndone { step } => {
            format!("undid the step {step} of the configuration's history")
        }
        Audited::ConfigReverted { step } => {
            format!("took back the step {step} of the configuration's history")
        }
        Audited::ConfigRestored { before } => {
            format!("brought the configuration back to what it was before the step {before}")
        }
        Audited::ConfigHistoryDeleted => "deleted the history of the configuration".into(),
        Audited::SignedIn { source, account } => {
            format!("signed in the account {account} of the source {source}")
        }
        Audited::SignedOut { source, account } => {
            format!("signed out the account {account} of the source {source}")
        }
        Audited::SetupFinished { user } => {
            format!("set the node up with the setup code: {user} is its first administrator")
        }
        Audited::SetupCodeMade => "made a setup code, as the node has no user".into(),
        Audited::SetupCodeReplaced { wrong } => {
            format!("made a new setup code, as the last was entered wrong {wrong} times")
        }
        Audited::UserCreated { user, role } => {
            format!("created the user {user} as {}", role_name(*role))
        }
        Audited::UserRemoved { user } => format!("took the user {user} away"),
        Audited::UserRoleSet { user, role } => {
            format!("changed {user}'s role to {}", role_word(*role))
        }
        Audited::UserPasswordSet { user } => format!("gave the user {user} a new password"),
        Audited::TokenMade {
            user,
            name,
            scopes,
            profiles,
            expires,
        } => {
            let scopes: Vec<&str> = scopes.iter().map(|scope| scope_word(*scope)).collect();
            let profiles = match profiles {
                Some(profiles) => {
                    let profiles: Vec<String> = profiles.iter().map(ToString::to_string).collect();
                    format!(", for the profiles {}", profiles.join(", "))
                }
                None => String::new(),
            };
            format!(
                "made the token {name} of {user} ({}{profiles}), until {expires}",
                scopes.join(", ")
            )
        }
        Audited::TokenRevoked { user, name } => format!("revoked the token {name} of {user}"),
        Audited::TokenUsed {
            operation,
            calls,
            since,
        } => match calls {
            1 => format!("called {operation} at {since}"),
            calls => format!("called {operation} {calls} times since {since}"),
        },
        Audited::UsersNotChanged { entry } => {
            format!("the change of the users of entry {entry} was not made after all")
        }
        Audited::StateReplacedCleared => {
            "cleared what the node said of the damaged state database it replaced".into()
        }
        Audited::StateReplacedNotCleared { entry } => {
            format!("the clearing of entry {entry} was not made after all")
        }
        Audited::PluginRestarted {
            instance,
            name,
            station,
        } => {
            let kind = match instance {
                InstanceKind::Source => "source",
                InstanceKind::Output => "output",
                InstanceKind::Surface => "surface",
                InstanceKind::Integration => "integration",
            };
            let station = station
                .as_ref()
                .map_or_else(String::new, |station| format!(" of the station {station}"));
            format!("had the {kind} {name}{station} made anew, as it had failed")
        }
        Audited::ConfirmationAsked { id, operation } => {
            format!("asked for {operation}, which waits for a person to confirm it ({id})")
        }
        Audited::ConfirmationApproved { id, operation } => {
            format!("approved {operation}, which waited for a person ({id})")
        }
        Audited::ConfirmationDenied { id, operation } => {
            format!("denied {operation}, which waited for a person ({id}); it was not made")
        }
        Audited::ConfirmationExpired { id, operation } => {
            format!("{operation} waited for a person in vain and was not made ({id})")
        }
        Audited::HistoryDeleted { profile, from, to } => {
            let period = match (from, to) {
                (None, None) => "all of it".to_owned(),
                (Some(from), None) => format!("from {from} on"),
                (None, Some(to)) => format!("up to {to}"),
                (Some(from), Some(to)) => format!("from {from} to {to}"),
            };
            format!("deleted the history of {profile}, {period}")
        }
    }
}

/// A scope of a token in a word, as the API writes it.
fn scope_word(scope: Scope) -> &'static str {
    match scope {
        Scope::Read => "read",
        Scope::Control => "control",
        Scope::Administration => "administration",
    }
}

/// A role in a word, as the API writes it.
fn role_word(role: Role) -> &'static str {
    match role {
        Role::Administrator => "administrator",
        Role::Member => "member",
        Role::Guest => "guest",
    }
}

/// A role in words, with its article.
fn role_name(role: Role) -> &'static str {
    match role {
        Role::Administrator => "an administrator",
        Role::Member => "a member",
        Role::Guest => "a guest",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_says_when_who_and_what() {
        let entry = Entry {
            position: 3,
            at: "2026-12-11T19:00:00Z".into(),
            confidence: Some(Confidence::Trusted),
            who: Who::Local,
            what: Audited::ConfigChanged {
                edits: vec![
                    Edited::Set {
                        path: vec!["screens".into(), "stories".into(), "name".into()],
                    },
                    Edited::Drop {
                        path: vec!["stations".into(), "hall".into(), "brightness".into()],
                    },
                ],
            },
        };
        assert_eq!(
            line(&entry),
            "3  2026-12-11T19:00:00Z  this machine: changed the configuration: set screens.stories.name; dropped \
             stations.hall.brightness"
        );
        let entry = Entry {
            position: 4,
            at: "2026-12-11T19:00:01Z".into(),
            confidence: Some(Confidence::Uncertain),
            who: Who::User {
                name: "mum".into(),
                token: None,
            },
            what: Audited::SignedOut {
                source: "spotify".parse().unwrap(),
                account: "family".into(),
            },
        };
        assert_eq!(
            line(&entry),
            "4  2026-12-11T19:00:01Z (time uncertain)  the user mum: signed out the account family of the source \
             spotify"
        );
        let entry = Entry {
            position: 5,
            at: "2026-12-11T19:00:02Z".into(),
            confidence: Some(Confidence::Trusted),
            who: Who::Local,
            what: Audited::ConfigNotChanged { entry: 3 },
        };
        assert_eq!(
            line(&entry),
            "5  2026-12-11T19:00:02Z  this machine: the change of the configuration of entry 3 was not made after all"
        );
    }

    #[test]
    fn the_entries_of_users_say_the_user_and_the_role_alone() {
        let lines: Vec<String> = [
            Audited::SetupFinished { user: "ada".into() },
            Audited::UserCreated {
                user: "bob".into(),
                role: Role::Member,
            },
            Audited::UserRoleSet {
                user: "bob".into(),
                role: Role::Guest,
            },
            Audited::UserPasswordSet { user: "bob".into() },
            Audited::UserRemoved { user: "bob".into() },
            Audited::UsersNotChanged { entry: 7 },
            Audited::SetupCodeMade,
            Audited::SetupCodeReplaced { wrong: 5 },
        ]
        .iter()
        .map(what)
        .collect();
        assert_eq!(
            lines,
            [
                "set the node up with the setup code: ada is its first administrator",
                "created the user bob as a member",
                "changed bob's role to guest",
                "gave the user bob a new password",
                "took the user bob away",
                "the change of the users of entry 7 was not made after all",
                "made a setup code, as the node has no user",
                "made a new setup code, as the last was entered wrong 5 times",
            ]
        );
    }

    #[test]
    fn the_entries_of_a_cleared_replacement_say_what_was_cleared() {
        assert_eq!(
            what(&Audited::StateReplacedCleared),
            "cleared what the node said of the damaged state database it replaced"
        );
        assert_eq!(
            what(&Audited::StateReplacedNotCleared { entry: 4 }),
            "the clearing of entry 4 was not made after all"
        );
    }

    #[test]
    fn the_entry_of_a_restart_names_the_instance() {
        let restarted = |instance, name: &str, station: Option<&str>| Audited::PluginRestarted {
            instance,
            name: name.into(),
            station: station.map(|station| station.parse().unwrap()),
        };
        assert_eq!(
            what(&restarted(
                InstanceKind::Surface,
                "virtual-surface/0",
                Some("hall")
            )),
            "had the surface virtual-surface/0 of the station hall made anew, as it had failed"
        );
        assert_eq!(
            what(&restarted(InstanceKind::Output, "kitchen", None)),
            "had the output kitchen made anew, as it had failed"
        );
    }
}
