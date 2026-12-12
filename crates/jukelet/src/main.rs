//! The Jukelet command line (F-CFG-8, as far as milestone 0.1 goes).
//!
//! `jukelet config` reads the documents of a configuration from disk, as `jukeletd run` does, and needs no
//! running node: `check` says whether they would be applied, `show` prints what they merge to, and `diff`
//! lists what the managed layer overrides (ADR 0005); `schema` prints the JSON Schema they are written to, this
//! program's or a node's (F-CFG-2). `jukelet status` asks a running node what it has,
//! `jukelet matrix` which of the items it knows of its sources each of its outputs plays (F-OUT-5),
//! `jukelet counters reset` sets a count of a limit to 0 there (D108), and `jukelet rules log` prints what its rules
//! did (D104). `jukelet accounts` lists what the node has to say about the accounts of its sources, signs one in,
//! and walks through the registration of a household's Spotify app. `jukelet pack check` reads a content pack in a
//! folder and says whether it may be imported (F-COL-2).
//! `jukelet audit log` prints who changed what on the node (ADR 0023). `jukelet history list` prints what a profile
//! listened to, `jukelet history export` writes it as CSV or JSON, and `jukelet history delete` deletes it (F-STAT-5,
//! NF-PRIV-1). `jukelet mcp` serves the node's API
//! to an AI assistant on the same machine over the Model Context Protocol (F-MCP-6).

mod accounts;
mod audit;
mod config;
mod counters;
mod history;
mod matrix;
mod mcp;
mod pack;
mod rules;
mod status;

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
Usage: jukelet config check <configuration> [--managed <file>] [--packs <folder>]
       jukelet config show [--effective] <configuration> [--managed <file>] [--packs <folder>] [--origins]
       jukelet config diff <configuration> --managed <file> [--packs <folder>]
       jukelet config schema [--section <section>] [--node <host:port>]
       jukelet pack check <folder>
       jukelet pack import <folder> <configuration> --state <folder> [--managed <file>]
                           [--source <plugin>=<source>]... [--attach <profile>]... [--dry-run | --yes]
                           [--node <host:port>]
       jukelet status [--node <host:port>]
       jukelet matrix [--node <host:port>]
       jukelet counters reset <counter> --profile <profile> [--node <host:port>]
       jukelet rules log [--station <station>] [--rule <rule>] [--node <host:port>]
       jukelet audit log [--node <host:port>]
       jukelet history list --profile <profile> [--from <date>] [--to <date>] [--node <host:port>]
       jukelet history export --profile <profile> --format csv|json [--from <date>] [--to <date>]
                              [--node <host:port>]
       jukelet history delete --profile <profile> [--from <date>] [--to <date>] --yes [--node <host:port>]
       jukelet accounts notices [--node <host:port>]
       jukelet accounts sign-in <source> <account> [--node <host:port>]
       jukelet accounts sign-out <source> <account> [--node <host:port>]
       jukelet accounts spotify-app [--source <source>] [--node <host:port>]
       jukelet mcp [--node <host:port>]
       jukelet --version

  config check   Read a configuration and say whether a node would apply it, or what is wrong with it,
                 with file and line. Nothing is started and nothing is changed.
  config show    Print the effective configuration: what the layers merge to. It is printed as JSON, which
                 is YAML too. With --origins, one line per value, with the document and line that says it.
  config diff    List what the managed file overrides in the configuration, value by value.
  config schema  Print the JSON Schema of the configuration, with which an editor of YAML checks and completes
                 it: the whole, or with --section one section, as rules, with the definitions it uses. Without
                 --node it is this program's and no node is asked; with --node it is that node's, the one that
                 reads the household's configuration, which may be of another version than this program.
  pack check     Read a content pack in a folder, its manifest pack.yaml and its documents, and say whether it
                 may be imported, or what is wrong with it, with file and line. Nothing is imported.
  pack import    Show what a pack is, which of the household's sources it plays from and every folder and item
                 it names there, what to look at before importing it, and whether a node would run it; then,
                 once confirmed on the terminal, copy it into the node's folder of packs in --state. A pack
                 that a node would leave out is not imported. With --source, the household's source for a
                 plugin of the pack; with --attach, a profile that lists its screens gets the pack's. The
                 node that runs on --state keeps both. With --dry-run only what it would import is shown,
                 and with --yes it imports without asking.
  status         Ask a running node for its surfaces and outputs and what they do now.
  matrix         Ask a running node which of the items it knows of its sources each of its outputs
                 plays, and why not where it plays none or only some. The outputs are as their plugins
                 declare; of a source it shows the items placed and listed, not all the source has.
  counters reset Set a profile's count of a counter to 0 for today on a running node, as when a user
                 allows one more story.
  rules log      Print what the rules of a running node did, oldest first: what fired, what each action came
                 to, the schedules skipped and the presses a rule restricted, of one station or rule if asked.
  audit log      Print the audit trail of a running node, oldest first: who changed its configuration, who
                 signed accounts of its sources in and out, and who set it up and made, changed and took away
                 its users; with what they changed but not the values, the passwords or the setup code.
  history list   Print what a profile listened to on a running node, oldest first, a line a play: when,
                 what, on which speaker, what started it and how long it was heard. With --from and --to,
                 only the plays that started on those household dates (as 2026-12-03), both included.
  history export Write what a profile listened to as CSV or JSON, every play of the period, to standard
                 output, for a spreadsheet or another program.
  history delete Delete what a profile listened to on a running node: the plays that started on the dates
                 of --from and --to, or the whole history without them. It cannot be undone, and --yes says
                 so. Backups and exports made before still hold it.
  accounts notices
                 List what a running node has to say about the accounts of its sources: which are not signed
                 in, which sign-ins run out soon, which are not kept.
  accounts sign-in
                 Sign an account of a source in: prints the address to open in a browser and asks for the
                 address the browser is sent back to, which is read from the terminal and not from the
                 command line.
  accounts sign-out
                 Sign an account of a source out on the node: what the node keeps of its sign-in is taken
                 away. Do this before an account or its source is taken out of the configuration.
  accounts spotify-app
                 Walk through the registration of the household's app at Spotify, with the values to paste,
                 and check that the node runs the source (default key: spotify) with it.
  mcp            Serve a running node to an AI assistant on this machine over the Model Context Protocol,
                 on standard input and output: the assistant starts this command and reads what the node
                 has and does, presses keys, stops playback and marks favourites. It may change nothing
                 else.

  <configuration>   A file, or a folder with every *.yaml and *.yml file in and below it.
  <folder>          A pack's folder: pack.yaml at the top, and every other *.yaml and *.yml file in and below it.
  --managed <file>  The file with what was changed through the program; it need not exist.
  --packs <folder>  The folder of the content packs the household imported, one folder for each, named after
                    its namespace; a node keeps it in its state folder as packs. It need not exist.
  --state <folder>  The node's state folder, as jukeletd run is given it: its packs and managed.yaml.
  --node <host:port>
                    Where the node's API listens (default 127.0.0.1:7878).
";

/// What the command line asks for.
#[derive(Debug, PartialEq)]
enum Command {
    Check {
        files: PathBuf,
        managed: Option<PathBuf>,
        packs: Option<PathBuf>,
    },
    Show {
        files: PathBuf,
        managed: Option<PathBuf>,
        packs: Option<PathBuf>,
        origins: bool,
    },
    Diff {
        files: PathBuf,
        managed: PathBuf,
        packs: Option<PathBuf>,
    },
    Schema {
        section: Option<String>,
        node: Option<String>,
    },
    PackCheck {
        folder: PathBuf,
    },
    PackImport(pack::Import),
    Status {
        node: String,
    },
    Matrix {
        node: String,
    },
    RulesLog {
        station: Option<String>,
        rule: Option<String>,
        node: String,
    },
    AuditLog {
        node: String,
    },
    HistoryList(history::Asked),
    HistoryExport(history::Asked, history::Format),
    HistoryDelete(history::Asked),
    ResetCounter {
        counter: String,
        profile: String,
        node: String,
    },
    Notices {
        node: String,
    },
    SignIn {
        source: String,
        account: String,
        node: String,
    },
    SignOut {
        source: String,
        account: String,
        node: String,
    },
    SpotifyApp {
        source: String,
        node: String,
    },
    Mcp {
        node: String,
    },
    Version,
    Help,
}

/// What a command has to say, and whether all is well.
#[derive(Debug, Default, PartialEq)]
pub struct Said {
    /// For standard output: what was asked for.
    pub out: String,
    /// For standard error: what is wrong.
    pub problems: String,
    /// For standard error as well: what a person should know, with nothing being wrong.
    pub notes: String,
}

impl Said {
    fn well(&self) -> bool {
        self.problems.is_empty()
    }
}

/// The arguments of `pack import`, after its name.
fn import<'a>(mut arguments: impl Iterator<Item = &'a str>) -> Result<Command, String> {
    let (mut folders, mut state, mut managed) = (Vec::new(), None, None);
    let (mut sources, mut attach, mut confirm, mut node) = (
        Vec::new(),
        Vec::new(),
        pack::Confirm::Ask,
        "127.0.0.1:7878".to_string(),
    );
    while let Some(argument) = arguments.next() {
        match argument {
            "--state" => {
                state = Some(PathBuf::from(
                    arguments.next().ok_or("--state needs a value")?,
                ))
            }
            "--managed" => {
                managed = Some(PathBuf::from(
                    arguments.next().ok_or("--managed needs a value")?,
                ));
            }
            "--node" => node = arguments.next().ok_or("--node needs a value")?.into(),
            "--source" => {
                let chosen = arguments.next().ok_or("--source needs a value")?;
                let (plugin, source) = (chosen.split_once('='))
                    .filter(|(plugin, source)| !plugin.is_empty() && !source.is_empty())
                    .ok_or("--source is written <plugin>=<source>, as podcasts=feeds")?;
                if sources.iter().any(|(chosen, _)| chosen == plugin) {
                    return Err(format!(
                        "--source chooses a source of the plugin '{plugin}' twice: choose one"
                    ));
                }
                sources.push((plugin.to_string(), source.to_string()));
            }
            "--attach" => attach.push(
                arguments
                    .next()
                    .ok_or("--attach needs a value")?
                    .to_string(),
            ),
            "--dry-run" if confirm == pack::Confirm::Yes => {
                return Err("pack import takes --dry-run or --yes, not both".into());
            }
            "--yes" if confirm == pack::Confirm::DryRun => {
                return Err("pack import takes --dry-run or --yes, not both".into());
            }
            "--dry-run" => confirm = pack::Confirm::DryRun,
            "--yes" => confirm = pack::Confirm::Yes,
            option if option.starts_with('-') => {
                return Err(format!("pack import has no option '{option}'"));
            }
            path if folders.len() < 2 => folders.push(PathBuf::from(path)),
            extra => {
                return Err(format!(
                    "pack import takes a pack's folder and a configuration; '{extra}' is one more"
                ));
            }
        }
    }
    let mut folders = folders.into_iter();
    let (Some(folder), Some(files)) = (folders.next(), folders.next()) else {
        return Err("pack import needs a pack's folder and the household's configuration".into());
    };
    Ok(Command::PackImport(pack::Import {
        folder,
        files,
        state: state
            .ok_or("pack import needs --state: the state folder of the node it imports into")?,
        managed,
        sources,
        attach,
        node,
        confirm,
    }))
}

fn parse(arguments: &[String]) -> Result<Command, String> {
    let mut arguments = arguments.iter().map(String::as_str);
    match arguments.next() {
        None | Some("--help" | "-h" | "help") => Ok(Command::Help),
        Some("--version" | "-V") => Ok(Command::Version),
        Some("status") => {
            let mut node = "127.0.0.1:7878".to_string();
            while let Some(argument) = arguments.next() {
                match argument {
                    "--node" => node = arguments.next().ok_or("--node needs a value")?.into(),
                    other => return Err(format!("status has no argument '{other}'")),
                }
            }
            Ok(Command::Status { node })
        }
        Some("mcp") => {
            let mut node = "127.0.0.1:7878".to_string();
            while let Some(argument) = arguments.next() {
                match argument {
                    "--node" => node = arguments.next().ok_or("--node needs a value")?.into(),
                    other => return Err(format!("mcp has no argument '{other}'")),
                }
            }
            Ok(Command::Mcp { node })
        }
        Some("matrix") => {
            let mut node = "127.0.0.1:7878".to_string();
            while let Some(argument) = arguments.next() {
                match argument {
                    "--node" => node = arguments.next().ok_or("--node needs a value")?.into(),
                    other => return Err(format!("matrix has no argument '{other}'")),
                }
            }
            Ok(Command::Matrix { node })
        }
        Some("counters") => {
            match arguments.next() {
                Some("reset") => {}
                Some(other) => return Err(format!("there is no command 'counters {other}'")),
                None => return Err("counters needs one of: reset".into()),
            }
            let (mut counter, mut profile, mut node) = (None, None, "127.0.0.1:7878".to_string());
            while let Some(argument) = arguments.next() {
                match argument {
                    "--node" => node = arguments.next().ok_or("--node needs a value")?.into(),
                    "--profile" => {
                        profile = Some(arguments.next().ok_or("--profile needs a value")?.into());
                    }
                    option if option.starts_with('-') => {
                        return Err(format!("counters reset has no option '{option}'"));
                    }
                    name if counter.is_none() => counter = Some(name.into()),
                    extra => {
                        return Err(format!(
                            "counters reset takes one counter; '{extra}' is one more"
                        ));
                    }
                }
            }
            Ok(Command::ResetCounter {
                counter: counter.ok_or("counters reset needs the name of a counter")?,
                profile: profile.ok_or("counters reset needs --profile: whose count it is")?,
                node,
            })
        }
        Some("accounts") => {
            let action = arguments
                .next()
                .ok_or("accounts needs one of: notices, sign-in, sign-out, spotify-app")?;
            if !["notices", "sign-in", "sign-out", "spotify-app"].contains(&action) {
                return Err(format!("there is no command 'accounts {action}'"));
            }
            let (mut names, mut source, mut node) =
                (Vec::new(), None, "127.0.0.1:7878".to_string());
            while let Some(argument) = arguments.next() {
                match argument {
                    "--node" => node = arguments.next().ok_or("--node needs a value")?.into(),
                    "--source" if action == "spotify-app" => {
                        source = Some(
                            arguments
                                .next()
                                .ok_or("--source needs a value")?
                                .to_string(),
                        );
                    }
                    option if option.starts_with('-') => {
                        return Err(format!("accounts {action} has no option '{option}'"));
                    }
                    name => names.push(name.to_string()),
                }
            }
            let takes = match action {
                "sign-in" | "sign-out" => 2,
                _ => 0,
            };
            if names.len() != takes {
                return Err(match action {
                    "sign-in" | "sign-out" => format!(
                        "accounts {action} takes a source and an account, as: jukelet accounts {action} spotify \
                         family"
                    ),
                    _ => format!("accounts {action} has no argument '{}'", names[0]),
                });
            }
            let mut names = names.into_iter();
            Ok(match (action, names.next(), names.next()) {
                ("sign-in", Some(source), Some(account)) => Command::SignIn {
                    source,
                    account,
                    node,
                },
                ("sign-out", Some(source), Some(account)) => Command::SignOut {
                    source,
                    account,
                    node,
                },
                ("spotify-app", ..) => Command::SpotifyApp {
                    source: source.unwrap_or_else(|| "spotify".into()),
                    node,
                },
                _ => Command::Notices { node },
            })
        }
        Some("rules") => {
            match arguments.next() {
                Some("log") => {}
                Some(other) => return Err(format!("there is no command 'rules {other}'")),
                None => return Err("rules needs one of: log".into()),
            }
            let (mut station, mut rule, mut node) = (None, None, "127.0.0.1:7878".to_string());
            while let Some(argument) = arguments.next() {
                match argument {
                    "--node" => node = arguments.next().ok_or("--node needs a value")?.into(),
                    "--station" => {
                        station = Some(arguments.next().ok_or("--station needs a value")?.into());
                    }
                    "--rule" => rule = Some(arguments.next().ok_or("--rule needs a value")?.into()),
                    other => return Err(format!("rules log has no argument '{other}'")),
                }
            }
            Ok(Command::RulesLog {
                station,
                rule,
                node,
            })
        }
        Some("pack") => {
            match arguments.next() {
                Some("check") => {}
                Some("import") => return import(arguments),
                Some(other) => return Err(format!("there is no command 'pack {other}'")),
                None => return Err("pack needs one of: check, import".into()),
            }
            let mut folder = None;
            for argument in arguments {
                match argument {
                    option if option.starts_with('-') => {
                        return Err(format!("pack check has no option '{option}'"));
                    }
                    path if folder.is_none() => folder = Some(PathBuf::from(path)),
                    extra => {
                        return Err(format!(
                            "pack check takes one folder; '{extra}' is one more"
                        ));
                    }
                }
            }
            Ok(Command::PackCheck {
                folder: folder.ok_or("pack check needs a pack's folder")?,
            })
        }
        Some("audit") => {
            match arguments.next() {
                Some("log") => {}
                Some(other) => return Err(format!("there is no command 'audit {other}'")),
                None => return Err("audit needs one of: log".into()),
            }
            let mut node = "127.0.0.1:7878".to_string();
            while let Some(argument) = arguments.next() {
                match argument {
                    "--node" => node = arguments.next().ok_or("--node needs a value")?.into(),
                    other => return Err(format!("audit log has no argument '{other}'")),
                }
            }
            Ok(Command::AuditLog { node })
        }
        Some("history") => {
            let (command, export, delete) = match arguments.next() {
                Some("list") => ("history list", false, false),
                Some("export") => ("history export", true, false),
                Some("delete") => ("history delete", false, true),
                Some(other) => return Err(format!("there is no command 'history {other}'")),
                None => return Err("history needs one of: list, export, delete".into()),
            };
            let mut asked = history::Asked {
                profile: String::new(),
                from: None,
                to: None,
                node: "127.0.0.1:7878".into(),
            };
            let (mut profile, mut format, mut sure) = (None, None, false);
            while let Some(argument) = arguments.next() {
                let mut value = || {
                    (arguments.next())
                        .map(String::from)
                        .ok_or(format!("{argument} needs a value"))
                };
                match argument {
                    "--node" => asked.node = value()?,
                    "--profile" => profile = Some(value()?),
                    "--from" => asked.from = Some(value()?),
                    "--to" => asked.to = Some(value()?),
                    "--yes" if delete => sure = true,
                    "--format" if export => {
                        format = Some(match value()?.as_str() {
                            "csv" => history::Format::Csv,
                            "json" => history::Format::Json,
                            other => return Err(format!("--format is csv or json, not '{other}'")),
                        })
                    }
                    other => return Err(format!("{command} has no argument '{other}'")),
                }
            }
            asked.profile = profile.ok_or(format!("{command} needs --profile"))?;
            if delete && !sure {
                return Err(format!(
                    "history delete deletes the history of {} for good, and needs --yes to say so",
                    asked.profile
                ));
            }
            match (export, delete) {
                (true, _) => Ok(Command::HistoryExport(
                    asked,
                    format.ok_or("history export needs --format csv or --format json")?,
                )),
                (_, true) => Ok(Command::HistoryDelete(asked)),
                _ => Ok(Command::HistoryList(asked)),
            }
        }
        Some("config") => {
            let action = arguments
                .next()
                .ok_or("config needs one of: check, show, diff, schema")?;
            if action == "schema" {
                let (mut section, mut node) = (None, None);
                while let Some(argument) = arguments.next() {
                    match argument {
                        "--section" => {
                            section =
                                Some(arguments.next().ok_or("--section needs a value")?.into());
                        }
                        "--node" => {
                            node = Some(arguments.next().ok_or("--node needs a value")?.into())
                        }
                        other => return Err(format!("config schema has no argument '{other}'")),
                    }
                }
                return Ok(Command::Schema { section, node });
            }
            if !["check", "show", "diff"].contains(&action) {
                return Err(format!("there is no command 'config {action}'"));
            }
            let (mut files, mut managed, mut packs, mut origins) = (None, None, None, false);
            while let Some(argument) = arguments.next() {
                match argument {
                    "--managed" => {
                        let path = arguments.next().ok_or("--managed needs a value")?;
                        managed = Some(PathBuf::from(path));
                    }
                    "--packs" => {
                        let path = arguments.next().ok_or("--packs needs a value")?;
                        packs = Some(PathBuf::from(path));
                    }
                    "--origins" if action == "show" => origins = true,
                    // What `show` prints; ADR 0005 writes the command with it.
                    "--effective" if action == "show" => {}
                    option if option.starts_with('-') => {
                        return Err(format!("config {action} has no option '{option}'"));
                    }
                    path if files.is_none() => files = Some(PathBuf::from(path)),
                    extra => {
                        return Err(format!(
                            "config {action} takes one configuration; '{extra}' is one more"
                        ));
                    }
                }
            }
            let files = files.ok_or(format!(
                "config {action} needs a configuration: a file or a folder"
            ))?;
            Ok(match action {
                "check" => Command::Check {
                    files,
                    managed,
                    packs,
                },
                "show" => Command::Show {
                    files,
                    managed,
                    packs,
                    origins,
                },
                _ => Command::Diff {
                    files,
                    managed: managed
                        .ok_or("config diff needs --managed: the file with the overrides")?,
                    packs,
                },
            })
        }
        Some(other) => Err(format!("there is no command '{other}'")),
    }
}

fn main() -> ExitCode {
    // An argument that is not Unicode, as a file name on Unix may be, is refused in words.
    let arguments: Result<Vec<String>, _> = (std::env::args_os().skip(1))
        .map(std::ffi::OsString::into_string)
        .collect();
    let parsed = match &arguments {
        Ok(arguments) => parse(arguments),
        Err(odd) => Err(format!(
            "the argument {odd:?} is not Unicode text; a path that is not cannot be named here"
        )),
    };
    let said = match parsed {
        Ok(Command::Help) => Said {
            out: USAGE.into(),
            ..Said::default()
        },
        Ok(Command::Version) => Said {
            out: format!("jukelet {}\n", env!("CARGO_PKG_VERSION")),
            ..Said::default()
        },
        Ok(Command::Check {
            files,
            managed,
            packs,
        }) => config::check(&files, managed.as_deref(), packs.as_deref()),
        Ok(Command::Show {
            files,
            managed,
            packs,
            origins,
        }) => config::show(&files, managed.as_deref(), packs.as_deref(), origins),
        Ok(Command::Diff {
            files,
            managed,
            packs,
        }) => config::diff(&files, &managed, packs.as_deref()),
        Ok(Command::Schema { section, node }) => {
            config::schema(section.as_deref(), node.as_deref())
        }
        Ok(Command::PackCheck { folder }) => pack::check(&folder),
        Ok(Command::PackImport(asked)) => pack::import(
            &asked,
            &mut std::io::stdin().lock(),
            &mut std::io::stdout(),
            std::io::IsTerminal::is_terminal(&std::io::stdin()),
        ),
        Ok(Command::Status { node }) => status::status(&node),
        Ok(Command::Matrix { node }) => matrix::matrix(&node),
        Ok(Command::ResetCounter {
            counter,
            profile,
            node,
        }) => counters::reset(&node, &counter, &profile),
        Ok(Command::RulesLog {
            station,
            rule,
            node,
        }) => rules::log(&node, station.as_deref(), rule.as_deref()),
        Ok(Command::AuditLog { node }) => audit::log(&node),
        Ok(Command::HistoryList(asked)) => history::list(&asked),
        Ok(Command::HistoryExport(asked, format)) => history::export(&asked, format),
        Ok(Command::HistoryDelete(asked)) => history::delete(&asked),
        Ok(Command::Notices { node }) => accounts::notices(&node),
        Ok(Command::SignIn {
            source,
            account,
            node,
        }) => accounts::sign_in(
            &node,
            &source,
            &account,
            &mut std::io::stdin().lock(),
            &mut std::io::stdout(),
        ),
        Ok(Command::SignOut {
            source,
            account,
            node,
        }) => accounts::sign_out(&node, &source, &account),
        Ok(Command::SpotifyApp { source, node }) => accounts::spotify_app(
            &node,
            &source,
            &mut std::io::stdin().lock(),
            &mut std::io::stdout(),
        ),
        // Nothing but the protocol's messages goes to standard output; what is wrong goes to standard error below.
        Ok(Command::Mcp { node }) => mcp::serve(
            &node,
            &mut std::io::stdin().lock(),
            &mut std::io::stdout().lock(),
        ),
        Err(problem) => {
            let _ = write!(std::io::stderr(), "jukelet: {problem}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    // Whoever started the program may have stopped reading, as `jukelet config show | head` does.
    let _ = std::io::stdout().write_all(said.out.as_bytes());
    let _ = std::io::stderr().write_all(said.notes.as_bytes());
    let _ = std::io::stderr().write_all(said.problems.as_bytes());
    if said.well() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(line: &str) -> Result<Command, String> {
        parse(
            &line
                .split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn the_command_line() {
        assert_eq!(command(""), Ok(Command::Help));
        assert_eq!(
            command("config schema"),
            Ok(Command::Schema {
                section: None,
                node: None
            })
        );
        assert_eq!(
            command("config schema --node box.lan:7878 --section rules"),
            Ok(Command::Schema {
                section: Some("rules".into()),
                node: Some("box.lan:7878".into())
            })
        );
        assert!(command("config schema rules").is_err());
        assert!(command("config schema --section").is_err());
        assert_eq!(command("--version"), Ok(Command::Version));
        assert_eq!(
            command("accounts notices --node box.lan:7878"),
            Ok(Command::Notices {
                node: "box.lan:7878".into()
            })
        );
        assert_eq!(
            command("accounts sign-in spotify family"),
            Ok(Command::SignIn {
                source: "spotify".into(),
                account: "family".into(),
                node: "127.0.0.1:7878".into()
            })
        );
        assert_eq!(
            command("accounts spotify-app --source music"),
            Ok(Command::SpotifyApp {
                source: "music".into(),
                node: "127.0.0.1:7878".into()
            })
        );
        assert_eq!(
            command("accounts sign-out spotify kids"),
            Ok(Command::SignOut {
                source: "spotify".into(),
                account: "kids".into(),
                node: "127.0.0.1:7878".into()
            })
        );
        assert_eq!(
            command("accounts sign-out spotify"),
            Err(
                "accounts sign-out takes a source and an account, as: jukelet accounts sign-out spotify family"
                    .into()
            )
        );
        assert!(command("accounts sign-in spotify").is_err());
        assert!(command("accounts notices spotify").is_err());
        assert!(command("accounts sign-in spotify family --source x").is_err());
        assert_eq!(
            command("accounts forget"),
            Err("there is no command 'accounts forget'".into())
        );
        assert_eq!(
            command("config check home.d"),
            Ok(Command::Check {
                files: "home.d".into(),
                managed: None,
                packs: None
            })
        );
        assert_eq!(
            command("config show --effective --managed m.yaml home.yaml --origins"),
            Ok(Command::Show {
                files: "home.yaml".into(),
                managed: Some("m.yaml".into()),
                packs: None,
                origins: true
            })
        );
        assert_eq!(
            command("config diff home.d --managed m.yaml"),
            Ok(Command::Diff {
                files: "home.d".into(),
                managed: "m.yaml".into(),
                packs: None
            })
        );
        assert_eq!(
            command("config show home.d --packs state/packs --origins"),
            Ok(Command::Show {
                files: "home.d".into(),
                managed: None,
                packs: Some("state/packs".into()),
                origins: true
            })
        );
        assert_eq!(
            command("config check home.d --packs"),
            Err("--packs needs a value".into())
        );
        assert_eq!(
            command("config diff home.d"),
            Err("config diff needs --managed: the file with the overrides".into())
        );
        assert_eq!(
            command("config diff --effective home.d"),
            Err("config diff has no option '--effective'".into())
        );
        assert_eq!(
            command("config check --origins home.d"),
            Err("config check has no option '--origins'".into())
        );
        assert_eq!(
            command("config check"),
            Err("config check needs a configuration: a file or a folder".into())
        );
        assert_eq!(
            command("config check a b"),
            Err("config check takes one configuration; 'b' is one more".into())
        );
        assert_eq!(
            command("config"),
            Err("config needs one of: check, show, diff, schema".into())
        );
        assert_eq!(
            command("config undo"),
            Err("there is no command 'config undo'".into())
        );
        assert_eq!(
            command("status"),
            Ok(Command::Status {
                node: "127.0.0.1:7878".into()
            })
        );
        assert_eq!(
            command("matrix --node 127.0.0.1:9000"),
            Ok(Command::Matrix {
                node: "127.0.0.1:9000".into()
            })
        );
        assert_eq!(
            command("matrix all"),
            Err("matrix has no argument 'all'".into())
        );
        assert_eq!(
            command("status --node 127.0.0.1:9000"),
            Ok(Command::Status {
                node: "127.0.0.1:9000".into()
            })
        );
        assert_eq!(
            command("status now"),
            Err("status has no argument 'now'".into())
        );
        assert_eq!(
            command("counters reset stories-today --profile mia --node 127.0.0.1:9000"),
            Ok(Command::ResetCounter {
                counter: "stories-today".into(),
                profile: "mia".into(),
                node: "127.0.0.1:9000".into()
            })
        );
        assert_eq!(
            command("counters reset stories-today"),
            Err("counters reset needs --profile: whose count it is".into())
        );
        assert_eq!(
            command("counters reset --profile mia"),
            Err("counters reset needs the name of a counter".into())
        );
        assert_eq!(
            command("counters undo"),
            Err("there is no command 'counters undo'".into())
        );
        assert_eq!(
            command("rules log --station hall --node 127.0.0.1:9000"),
            Ok(Command::RulesLog {
                station: Some("hall".into()),
                rule: None,
                node: "127.0.0.1:9000".into()
            })
        );
        assert_eq!(
            command("rules log evening"),
            Err("rules log has no argument 'evening'".into())
        );
        assert_eq!(
            command("pack check classic-tales"),
            Ok(Command::PackCheck {
                folder: "classic-tales".into()
            })
        );
        assert_eq!(
            command("pack check"),
            Err("pack check needs a pack's folder".into())
        );
        assert_eq!(
            command("pack check a b"),
            Err("pack check takes one folder; 'b' is one more".into())
        );
        assert_eq!(
            command("pack check --managed m.yaml a"),
            Err("pack check has no option '--managed'".into())
        );
        assert_eq!(
            command("pack export a"),
            Err("there is no command 'pack export'".into())
        );
        assert_eq!(
            command("pack"),
            Err("pack needs one of: check, import".into())
        );
        assert_eq!(
            command(
                "pack import tales home.yaml --state state --source podcasts=feeds --attach mia --dry-run"
            ),
            Ok(Command::PackImport(pack::Import {
                folder: "tales".into(),
                files: "home.yaml".into(),
                state: "state".into(),
                managed: None,
                sources: vec![("podcasts".into(), "feeds".into())],
                attach: vec!["mia".into()],
                node: "127.0.0.1:7878".into(),
                confirm: pack::Confirm::DryRun,
            }))
        );
        assert_eq!(
            command("pack import tales home.yaml"),
            Err("pack import needs --state: the state folder of the node it imports into".into())
        );
        assert_eq!(
            command("pack import tales --state state"),
            Err("pack import needs a pack's folder and the household's configuration".into())
        );
        assert_eq!(
            command("pack import tales home.yaml --state s --source podcasts"),
            Err("--source is written <plugin>=<source>, as podcasts=feeds".into())
        );
        assert_eq!(
            command("pack import tales home.yaml --state s --yes --dry-run"),
            Err("pack import takes --dry-run or --yes, not both".into())
        );
        assert!(command("pack import tales home.yaml --state s --yes --yes").is_ok());
        assert_eq!(
            command(
                "pack import tales home.yaml --state s --source podcasts=feeds --source podcasts=pods"
            ),
            Err("--source chooses a source of the plugin 'podcasts' twice: choose one".into())
        );
        assert_eq!(
            command("audit log --node 127.0.0.1:9000"),
            Ok(Command::AuditLog {
                node: "127.0.0.1:9000".into()
            })
        );
        assert_eq!(
            command("audit log"),
            Ok(Command::AuditLog {
                node: "127.0.0.1:7878".into()
            })
        );
        assert_eq!(
            command("audit log --since yesterday"),
            Err("audit log has no argument '--since'".into())
        );
        assert_eq!(command("audit"), Err("audit needs one of: log".into()));
        assert_eq!(
            command("audit clear"),
            Err("there is no command 'audit clear'".into())
        );
        assert_eq!(
            command("mcp"),
            Ok(Command::Mcp {
                node: "127.0.0.1:7878".into()
            })
        );
        assert_eq!(
            command("mcp --node 127.0.0.1:9000"),
            Ok(Command::Mcp {
                node: "127.0.0.1:9000".into()
            })
        );
        assert_eq!(
            command("mcp stdio"),
            Err("mcp has no argument 'stdio'".into())
        );
        assert_eq!(command("serve"), Err("there is no command 'serve'".into()));
    }
}
