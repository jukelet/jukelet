//! `jukelet history list`, `jukelet history export` and `jukelet history delete`: what a profile listened to on a
//! running node (ADR 0017, F-STAT-5, NF-PRIV-1), read through the query `history.list` page by page, oldest first.
//! `list` prints a line a play; `export` writes every play of the period as CSV or as JSON, the plays as the API
//! writes them. `delete` deletes the plays of the period, or the whole history, through the command `history.delete`
//! part by part, and says what still holds them.

use crate::Said;
use crate::status::{command, read};
use jukelet_api::history::{Deleted, Listened, Origin, Play, Recording};
use jukelet_api::rules::Confidence;
use std::fmt::Write;

/// The form `export` writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Csv,
    Json,
}

/// What `history list` and `history export` ask for: a profile and, if given, the first and last household dates of
/// the period.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub profile: String,
    pub from: Option<String>,
    pub to: Option<String>,
    pub node: String,
}

/// What the node has of a profile's history in a period: whether it records it now, the plays, and how many plays
/// without a date it left out of the period.
struct Read {
    state: Recording,
    plays: Vec<Play>,
    undated: u64,
}

pub fn list(asked: &Asked) -> Said {
    match read_all(asked) {
        Ok(read) => Said {
            out: lines(&asked.profile, &read),
            ..Said::default()
        },
        Err(problem) => failed(&problem),
    }
}

pub fn export(asked: &Asked, format: Format) -> Said {
    let read = match read_all(asked) {
        Ok(read) => read,
        Err(problem) => return failed(&problem),
    };
    let out = match format {
        Format::Csv => csv(&read.plays),
        Format::Json => match serde_json::to_string_pretty(&read.plays) {
            Ok(json) => json + "\n",
            Err(error) => return failed(&format!("the plays cannot be written as JSON: {error}")),
        },
    };
    // Beside what is written, so that the file has the plays alone.
    let notes = match undated(read.undated) {
        Some(note) => format!("jukelet: {note}\n"),
        None => String::new(),
    };
    Said {
        out,
        notes,
        ..Said::default()
    }
}

/// What a deletion of history does not reach, for the person who asked for it.
const NOT_DELETED: &str = "\
jukelet: A deletion of history does not reach, and these still say what the profile played:
- the backups made with jukeletd backup and the exports made with jukeletd export or jukelet history export
  before it: delete those too;
- the state-damaged-... files the node kept after finding state.db damaged;
- the audit trail, which keeps that the history was deleted, and by whom, and may name the profile elsewhere;
- with --from and --to, the end of a play noted hundreds of plays after its start: when it ended and how long
  it was heard;
- the profile's progress (which items, how far, which finished), its places in series, its favourites and the
  counters of its limits;
- the log of the rules, which notes the plays a rule refused, by item;
- the node's log in the system's journal, which notes each press, what the device showed and what played;
- how many entries the history ever had, and how many records its statistics had, kept under their names
  history/<profile> and interactions/<profile>;
- what the file system or the memory card keeps of the places where the data was.
";

pub fn delete(asked: &Asked) -> Said {
    let (mut entries, mut days) = (0, 0);
    let mut after: Option<u64> = None;
    loop {
        let mut body = serde_json::json!({ "profile": asked.profile });
        for (name, value) in [("from", &asked.from), ("to", &asked.to)] {
            if let Some(value) = value {
                body[name] = value.as_str().into();
            }
        }
        if let Some(after) = after {
            body["after"] = after.into();
        }
        let part = (command(&asked.node, "history.delete", &body)).and_then(|answer| {
            serde_json::from_value::<Deleted>(answer).map_err(|error| {
                format!("the node answered history.delete with what is not a deletion: {error}")
            })
        });
        let part = match part {
            Ok(part) => part,
            // What the parts before deleted stays deleted.
            Err(problem) if entries > 0 || days > 0 => {
                return failed(&format!(
                    "{problem}; {entries} entries of the history of {} and the totals of {} were deleted before, \
                     the rest was not",
                    asked.profile,
                    count_of_days(days)
                ));
            }
            Err(problem) => return failed(&problem),
        };
        entries += part.entries;
        days += part.days.unwrap_or(0);
        match part.more_after {
            Some(more) if !reads_on(after, &part) => {
                let after = after.unwrap_or_default();
                return failed(&format!(
                    "the node answered history.delete after {after} with more after {more}, which does not read on"
                ));
            }
            Some(more) => after = Some(more),
            None => break,
        }
    }
    let period = match (&asked.from, &asked.to) {
        (None, None) => String::new(),
        (Some(from), None) => format!(" from {from} on"),
        (None, Some(to)) => format!(" up to {to}"),
        (Some(from), Some(to)) => format!(" from {from} to {to}"),
    };
    let profile = &asked.profile;
    let out = match (entries, days) {
        (0, 0) => format!("The history of {profile}{period} had nothing to delete.\n"),
        (entries, 0) => format!(
            "The history of {profile}{period} is deleted: {entries} entries, a start and an end of each play.\n"
        ),
        (0, days) => format!(
            "The history of {profile}{period} is deleted: it had no plays left, and the totals of {} were deleted.\n",
            count_of_days(days)
        ),
        (entries, days) => format!(
            "The history of {profile}{period} is deleted: {entries} entries, a start and an end of each play, and \
             the totals of {}.\n",
            count_of_days(days)
        ),
    };
    Said {
        out,
        notes: NOT_DELETED.into(),
        ..Said::default()
    }
}

/// Whether a part of a deletion that answers a position to go on after, asked after `after`, goes on: a node that
/// answers a position it was already asked after would be asked the same for ever, unless the part deleted totals, of
/// which a node deletes a bounded number a part, and which a part that read no entry deletes alone.
fn reads_on(after: Option<u64>, part: &Deleted) -> bool {
    match (after, part.more_after) {
        (Some(after), Some(more)) => more > after || (more == after && part.days.is_some()),
        _ => true,
    }
}

/// A number of days, in words.
fn count_of_days(days: u64) -> String {
    match days {
        1 => "1 day".into(),
        days => format!("{days} days"),
    }
}

fn failed(problem: &str) -> Said {
    Said {
        problems: format!("jukelet: {problem}\n"),
        ..Said::default()
    }
}

/// The argument of `history.list` for what is asked and the position to read on after, its values encoded as a URL's
/// query encodes them.
fn argument(asked: &Asked, after: Option<u64>) -> String {
    let wanted = [
        ("profile", Some(asked.profile.clone())),
        ("from", asked.from.clone()),
        ("to", asked.to.clone()),
        ("after", after.map(|after| after.to_string())),
    ];
    let given: Vec<(&str, String)> = (wanted.into_iter())
        .filter_map(|(name, value)| Some((name, value?)))
        .collect();
    let encoded = serde_urlencoded::to_string(given).expect("names and texts encode");
    format!("?{encoded}")
}

/// Every play the node has of the period, answer by answer.
fn read_all(asked: &Asked) -> Result<Read, String> {
    let mut plays = Vec::new();
    let mut undated = 0;
    let mut after: Option<u64> = None;
    loop {
        let listed: Listened = read(&asked.node, "history.list", &argument(asked, after))?;
        plays.extend(listed.plays);
        undated += listed.undated.unwrap_or_default();
        match listed.more_after {
            // A node that answers a position it was already asked after would be asked the same for ever.
            Some(more) if after.is_some_and(|after| more <= after) => {
                let after = after.unwrap_or_default();
                return Err(format!(
                    "the node answered history.list after {after} with more after {more}, which does not read on"
                ));
            }
            Some(more) => after = Some(more),
            None => {
                return Ok(Read {
                    state: listed.state,
                    plays,
                    undated,
                });
            }
        }
    }
}

/// What a person should know of the plays without a date that a period left out.
fn undated(count: u64) -> Option<String> {
    match count {
        0 => None,
        1 => Some(
            "1 play from before the node read the clock has no date and is left out of the period; without --from \
             and --to it is listed"
                .into(),
        ),
        count => Some(format!(
            "{count} plays from before the node read the clock have no date and are left out of the period; without \
             --from and --to they are listed"
        )),
    }
}

fn lines(profile: &str, read: &Read) -> String {
    let mut out = String::new();
    if read.state == Recording::NotRecorded {
        let _ = writeln!(out, "The history of {profile} is not recorded now.");
    }
    for play in &read.plays {
        let _ = writeln!(out, "{}", line(play));
    }
    if read.plays.is_empty() {
        let _ = writeln!(out, "The history of {profile} has no plays.");
    }
    if let Some(note) = undated(read.undated) {
        let _ = writeln!(out, "{note}.");
    }
    out
}

/// One play as a line: its position; when it started and how sure that time is; what played, where and by whom; and
/// how long it was heard.
fn line(play: &Play) -> String {
    let when = play
        .started
        .as_deref()
        .unwrap_or("before the clock was read");
    let sure = match play.confidence {
        Some(Confidence::Uncertain) => " (time uncertain)",
        _ => "",
    };
    let at = play
        .station
        .as_ref()
        .map_or(String::new(), |station| format!(" at {station}"));
    let heard = match &play.end {
        Some(end) => format!(
            "heard {}{}",
            minutes(end.heard_ms),
            if end.finished { ", finished" } else { "" }
        ),
        None => "no end recorded".into(),
    };
    format!(
        "{}  {when}{sure}  {} on {}{at}, {}; {heard}",
        play.position,
        play.title,
        play.output,
        origin(&play.origin)
    )
}

fn origin(origin: &Origin) -> String {
    match origin {
        Origin::Device => "pressed on the device".into(),
        Origin::Remote => "played from the remote".into(),
        Origin::Rule { rule } => format!("played by the rule {rule}"),
        Origin::Queue => "went on by itself".into(),
    }
}

/// Milliseconds as minutes and seconds, as `3:07`.
fn minutes(millis: u64) -> String {
    let seconds = millis / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// The plays as CSV (RFC 4180): a header, then a line a play. A play without an end has its last three fields empty.
fn csv(plays: &[Play]) -> String {
    let mut out = String::from(
        "position,session,started,confidence,date,item,title,output,station,origin,rule,ended,heard-ms,finished\r\n",
    );
    for play in plays {
        let (origin, rule) = match &play.origin {
            Origin::Device => ("device", String::new()),
            Origin::Remote => ("remote", String::new()),
            Origin::Rule { rule } => ("rule", rule.to_string()),
            Origin::Queue => ("queue", String::new()),
        };
        let confidence = match play.confidence {
            Some(Confidence::Trusted) => "trusted",
            Some(Confidence::Uncertain) => "uncertain",
            None => "",
        };
        let (ended, heard, finished) = match &play.end {
            Some(end) => (
                end.at.clone().unwrap_or_default(),
                end.heard_ms.to_string(),
                end.finished.to_string(),
            ),
            None => (String::new(), String::new(), String::new()),
        };
        let fields = [
            play.position.to_string(),
            play.session.clone(),
            play.started.clone().unwrap_or_default(),
            confidence.into(),
            play.date.clone().unwrap_or_default(),
            play.item.to_string(),
            play.title.clone(),
            play.output.to_string(),
            (play.station.as_ref()).map_or(String::new(), ToString::to_string),
            origin.into(),
            rule,
            ended,
            heard,
            finished,
        ];
        let fields: Vec<String> = fields.iter().map(|field| quoted(field)).collect();
        out.push_str(&fields.join(","));
        out.push_str("\r\n");
    }
    out
}

/// A field of CSV: with a `'` before it where a spreadsheet would take it for a formula, and in quotes, with its
/// quotes doubled, where it holds a comma, a quote or a line break. A spreadsheet takes for a formula a field that
/// starts with `=`, `+`, `-` or `@`, also after spaces, tabs or line breaks, and one that starts with a tab or a
/// carriage return; the `'` makes it text, which a title, a name or a key in the history must stay.
fn quoted(field: &str) -> String {
    let formula = field.starts_with(['\t', '\r'])
        || (field.trim_start_matches([' ', '\t', '\r', '\n'])).starts_with(['=', '+', '-', '@']);
    let field = match formula {
        true => format!("'{field}"),
        false => field.into(),
    };
    match field.contains([',', '"', '\r', '\n']) {
        true => format!("\"{}\"", field.replace('"', "\"\"")),
        false => field,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jukelet_api::history::End;

    fn play() -> Play {
        Play {
            position: 3,
            session: "ses_00000000000000000000000001".into(),
            item: "itm_00000000000000000000000002".parse().unwrap(),
            title: "The Story, \"Part 1\"".into(),
            output: "living-room".parse().unwrap(),
            station: Some("hall".parse().unwrap()),
            origin: Origin::Device,
            started: Some("2026-12-03T12:00:00Z".into()),
            confidence: Some(Confidence::Trusted),
            date: Some("2026-12-03".into()),
            end: Some(End {
                at: Some("2026-12-03T12:03:07Z".into()),
                heard_ms: 187_000,
                finished: true,
            }),
        }
    }

    /// A part of a deletion reads on when its position grows, or stays where a part deleted totals alone; one that
    /// stays without having deleted totals, or goes back, would be asked the same for ever.
    #[test]
    fn a_deletion_reads_on_while_its_position_grows_or_it_deletes_totals() {
        let part = |days, more_after| Deleted {
            entries: 0,
            days,
            more_after,
        };
        assert!(reads_on(None, &part(None, Some(0))));
        assert!(reads_on(Some(7), &part(None, Some(8))));
        assert!(reads_on(Some(7), &part(Some(1_000), Some(7))));
        assert!(reads_on(Some(7), &part(None, None)));
        assert!(!reads_on(Some(7), &part(None, Some(7))));
        assert!(!reads_on(Some(7), &part(Some(1_000), Some(6))));
    }

    #[test]
    fn a_play_says_when_what_where_and_how_long() {
        assert_eq!(
            line(&play()),
            "3  2026-12-03T12:00:00Z  The Story, \"Part 1\" on living-room at hall, pressed on the device; heard 3:07, \
             finished"
        );
        let play = Play {
            station: None,
            origin: Origin::Rule {
                rule: "wake-up".parse().unwrap(),
            },
            started: None,
            confidence: None,
            end: None,
            ..play()
        };
        assert_eq!(
            line(&play),
            "3  before the clock was read  The Story, \"Part 1\" on living-room, played by the rule wake-up; no end \
             recorded"
        );
    }

    #[test]
    fn csv_quotes_what_needs_it_and_leaves_an_end_that_is_missing_empty() {
        let unended = Play {
            position: 4,
            origin: Origin::Queue,
            end: None,
            title: "Plain".into(),
            ..play()
        };
        assert_eq!(
            csv(&[play(), unended]),
            "position,session,started,confidence,date,item,title,output,station,origin,rule,ended,heard-ms,finished\r\n\
             3,ses_00000000000000000000000001,2026-12-03T12:00:00Z,trusted,2026-12-03,itm_00000000000000000000000002,\
             \"The Story, \"\"Part 1\"\"\",living-room,hall,device,,2026-12-03T12:03:07Z,187000,true\r\n\
             4,ses_00000000000000000000000001,2026-12-03T12:00:00Z,trusted,2026-12-03,itm_00000000000000000000000002,\
             Plain,living-room,hall,queue,,,,\r\n"
        );
    }

    /// A field a spreadsheet would take for a formula gets a `'` before it, also after spaces, tabs or line breaks,
    /// and so does one that starts with a tab or a carriage return; a field that only holds such a sign later does not.
    #[test]
    fn csv_keeps_a_spreadsheet_from_taking_a_field_for_a_formula() {
        let cases = [
            ("=1+2", "'=1+2"),
            ("+48 123", "'+48 123"),
            ("-ish", "'-ish"),
            ("@SUM(A1:A9)", "'@SUM(A1:A9)"),
            ("  =HYPERLINK(\"x\")", "\"'  =HYPERLINK(\"\"x\"\")\""),
            ("\t-3", "'\t-3"),
            ("\tquiet", "'\tquiet"),
            ("\r=y", "\"'\r=y\""),
            ("\n@x", "\"'\n@x\""),
            ("=1,2", "\"'=1,2\""),
            ("Plain-text = fine", "Plain-text = fine"),
            ("2026-12-03", "2026-12-03"),
            ("", ""),
        ];
        for (field, written) in cases {
            assert_eq!(quoted(field), written, "{field:?}");
        }
        let play = Play {
            title: "=cmd|' /C calc'!A0".into(),
            ..play()
        };
        assert!(
            csv(&[play]).contains(",'=cmd|' /C calc'!A0,"),
            "the title is text"
        );
    }

    /// The query's values are encoded, so that what a person typed is not taken for another field.
    #[test]
    fn the_query_encodes_what_it_is_asked() {
        let asked = Asked {
            profile: "mia".into(),
            from: Some("2026-12-01&to=2027-01-01".into()),
            to: None,
            node: "127.0.0.1:7878".into(),
        };
        assert_eq!(
            argument(&asked, Some(7)),
            "?profile=mia&from=2026-12-01%26to%3D2027-01-01&after=7"
        );
        let asked = Asked {
            from: None,
            ..asked
        };
        assert_eq!(argument(&asked, None), "?profile=mia");
    }

    #[test]
    fn plays_without_a_date_left_out_are_said() {
        assert_eq!(undated(0), None);
        assert_eq!(
            undated(1).as_deref(),
            Some(
                "1 play from before the node read the clock has no date and is left out of the period; without \
                 --from and --to it is listed"
            )
        );
        assert!(undated(3).unwrap().starts_with("3 plays from before"));
    }
}
