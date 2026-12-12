//! `jukelet rules log`: what the household's rules did (F-RULE-6, D104), as a running node journaled it, through the
//! query `rules.log`, oldest first, of one station or one rule when asked.

use crate::Said;
use crate::status::read;
use jukelet_api::rules::{
    Confidence, LogEntry, Logged, Outcome, RefusedBecause, RequestOutcome, Restricted, RuleDid,
    Skipped,
};
use std::fmt::Write;

pub fn log(node: &str, station: Option<&str>, rule: Option<&str>) -> Said {
    match lines(node, station, rule) {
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

fn lines(node: &str, station: Option<&str>, rule: Option<&str>) -> Result<String, String> {
    let mut out = String::new();
    let mut after = None;
    loop {
        let asked = [
            ("after", after.map(|after: u64| after.to_string())),
            ("station", station.map(Into::into)),
            ("rule", rule.map(Into::into)),
        ];
        let argument: Vec<String> = (asked.into_iter())
            .filter_map(|(name, value)| Some(format!("{name}={}", value?)))
            .collect();
        let argument = match argument.is_empty() {
            true => String::new(),
            false => format!("?{}", argument.join("&")),
        };
        let logged: Logged = read(node, "rules.log", &argument)?;
        for entry in &logged.entries {
            let _ = writeln!(out, "{}", line(entry));
        }
        match logged.more_after {
            Some(more) => after = Some(more),
            None => break,
        }
    }
    if out.is_empty() {
        out.push_str("The rule log has nothing of that.\n");
    }
    Ok(out)
}

/// One entry as a line: when, how sure that time is, and what happened.
fn line(entry: &LogEntry) -> String {
    let at = entry.at.as_deref().unwrap_or("before the clock was read");
    let sure = match entry.confidence {
        Some(Confidence::Uncertain) => " (time uncertain)",
        _ => "",
    };
    format!("{at}{sure}  {}", what(&entry.what))
}

/// What became of an action, as a line of the log says it.
fn became(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Done => "done".to_string(),
        Outcome::Held { to, rule: Some(by) } => format!("held at {to} % by the rule {by}"),
        Outcome::Held { to, rule: None } => format!("held at {to} % by the profile's ceiling"),
        Outcome::Refused { reason, rule } => {
            let by = (rule.as_ref()).map_or(String::new(), |by| format!(" by the rule {by}"));
            format!("refused{by}: {}", because(*reason))
        }
    }
}

fn what(what: &RuleDid) -> String {
    match what {
        RuleDid::Fired { rule, station } => format!("{station}: the rule {rule} fired"),
        RuleDid::Acted {
            rule,
            station,
            action,
            // A scene is done; its steps say what became of each.
            outcome: _,
            scene: Some(scene),
            steps,
        } => {
            let steps: Vec<String> = (steps.iter())
                .map(|step| format!("{} {}", step.action, became(&step.outcome)))
                .collect();
            format!("{station}: {rule} {action} {scene}: {}", steps.join("; "))
        }
        RuleDid::Acted {
            rule,
            station,
            action,
            outcome,
            ..
        } => format!("{station}: {rule} {action}, {}", became(outcome)),
        RuleDid::ScheduleSkipped { rule, moment, why } => {
            let why = match why {
                Skipped::Uncertain => "the time was uncertain",
                Skipped::Late => "it was longer ago than its catch-up",
            };
            format!("the schedule of {rule} at {moment} was skipped: {why}")
        }
        RuleDid::ChainCut { rule, station } => {
            format!("{station}: {rule} was not fired: too many rules set one another off")
        }
        RuleDid::TimerRanOut { station, timer } => format!("{station}: the timer {timer} ran out"),
        RuleDid::OverrunOver { rule, station } => {
            format!(
                "{station}: the overrun of {rule} was over; what it denies faded out and stopped"
            )
        }
        RuleDid::QueueRefused {
            rule,
            station,
            item,
        } => format!("{station}: the rule {rule} ended a queue before {item}"),
        RuleDid::Restricted {
            rule,
            station,
            command,
        } => match command {
            Restricted::Play { item } => {
                format!("{station}: the rule {rule} refused to play {item}")
            }
            Restricted::Volume { to: None } => {
                format!("{station}: the rule {rule} kept the volume from going up")
            }
            Restricted::Volume { to: Some(to) } => {
                format!("{station}: the rule {rule} held the volume at {to} %")
            }
            Restricted::Explore { node } => {
                format!("{station}: the rule {rule} refused to explore {node}")
            }
            Restricted::Open { screen } => {
                format!("{station}: the rule {rule} refused to open the screen {screen}")
            }
            Restricted::Resume { output } => format!(
                "{station}: the rule {rule} refused to go on with what someone else plays on {output}"
            ),
        },
        RuleDid::RequestDone {
            rule,
            station,
            request,
            outcome,
        } => {
            let outcome = match outcome {
                RequestOutcome::Answered { status } => format!("answered {status}"),
                RequestOutcome::Failed { reason } => format!("not answered: {reason}"),
            };
            format!("{station}: {rule} http.request {request}, {outcome}")
        }
    }
}

fn because(reason: RefusedBecause) -> &'static str {
    match reason {
        RefusedBecause::Restricted => "a rule denies it",
        RefusedBecause::UnknownItem => "the item is not known",
        RefusedBecause::OutputUnavailable => "the output is not there",
        RefusedBecause::NotPlayable => "the output cannot play the item",
        RefusedBecause::Offline => "the item needs a connection that is away",
        RefusedBecause::AuthorisationNeeded => "the item needs an account that is not signed in",
        RefusedBecause::AtCeiling => "the volume is at its ceiling",
        RefusedBecause::Silent => "the volume is at 0",
        RefusedBecause::VolumeUnknown => "the output has not said its volume",
        RefusedBecause::NoClock => "the node has not read a clock",
        RefusedBecause::NotRunning => "the timer does not run",
        RefusedBecause::Unselectable => "the profile cannot be chosen on the station",
        RefusedBecause::Locked => "switching to the profile is locked after wrong PINs",
        RefusedBecause::NoAlarm => "its source does not let the item play by itself at a set time",
        RefusedBecause::AccountBusy => "the item's account streams on another output",
        RefusedBecause::OwnerNotActive => {
            "it plays for a private profile that is no longer active on the station"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jukelet_api::rules::SceneStep;

    #[test]
    fn an_entry_says_when_and_what() {
        let entry = LogEntry {
            position: 3,
            at: Some("2026-12-04T19:00:00Z".into()),
            confidence: Some(Confidence::Uncertain),
            what: RuleDid::Acted {
                rule: "evening".parse().unwrap(),
                station: "hall".parse().unwrap(),
                action: "volume.set".into(),
                outcome: Outcome::Held {
                    to: 30,
                    rule: Some("quiet".parse().unwrap()),
                },
                scene: None,
                steps: Vec::new(),
            },
        };
        assert_eq!(
            line(&entry),
            "2026-12-04T19:00:00Z (time uncertain)  hall: evening volume.set, held at 30 % by the rule quiet"
        );
        let entry = LogEntry {
            position: 4,
            at: None,
            confidence: None,
            what: RuleDid::Acted {
                rule: "sleep".parse().unwrap(),
                station: "hall".parse().unwrap(),
                action: "timer.start".into(),
                outcome: Outcome::Refused {
                    reason: RefusedBecause::NoClock,
                    rule: None,
                },
                scene: None,
                steps: Vec::new(),
            },
        };
        assert_eq!(
            line(&entry),
            "before the clock was read  hall: sleep timer.start, refused: the node has not read a clock"
        );
        // A scene a rule ran is one line, with its steps (D130).
        let entry = LogEntry {
            position: 3,
            at: Some("2026-12-04T19:00:00Z".into()),
            confidence: Some(Confidence::Trusted),
            what: RuleDid::Acted {
                rule: "evening".parse().unwrap(),
                station: "hall".parse().unwrap(),
                action: "scene.run".into(),
                outcome: Outcome::Done,
                scene: Some("good-night".parse().unwrap()),
                steps: vec![
                    SceneStep {
                        action: "volume.set".into(),
                        outcome: Outcome::Done,
                    },
                    SceneStep {
                        action: "play".into(),
                        outcome: Outcome::Refused {
                            reason: RefusedBecause::Restricted,
                            rule: Some("mia-limit".parse().unwrap()),
                        },
                    },
                ],
            },
        };
        assert_eq!(
            line(&entry),
            "2026-12-04T19:00:00Z  hall: evening scene.run good-night: volume.set done; play refused by the rule \
             mia-limit: a rule denies it"
        );
        let entry = LogEntry {
            position: 5,
            at: None,
            confidence: None,
            what: RuleDid::RequestDone {
                rule: "bell".parse().unwrap(),
                station: "hall".parse().unwrap(),
                request: "lights-off".parse().unwrap(),
                outcome: RequestOutcome::Failed {
                    reason: "connection refused".into(),
                },
            },
        };
        assert_eq!(
            line(&entry),
            "before the clock was read  hall: bell http.request lights-off, not answered: connection refused"
        );
    }
}
