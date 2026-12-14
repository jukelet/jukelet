//! The Jukelet daemon.
//!
//! `jukeletd demo` is a node with simulated devices and generated sound, for trying Jukelet and for working on
//! it without any hardware (NF-DEV-1). `jukeletd run` is a node with a configuration file and the devices that
//! are attached to this machine.

mod backup;
mod demo;
mod export;
mod history;
mod log;
#[cfg(feature = "spotify")]
mod made_up;
mod plugins;
mod query;
mod run;
mod snapshots;
mod sound;

pub(crate) use log::say;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
Usage: jukeletd demo [--lan] [--port <port>] [--dir <folder>] [--require-sign-in] [--made-up-service]
       jukeletd run <configuration> [--state <folder>] [--port <port>] [--loopback]
                    [--media <address>:<port>] [--hooks <address>:<port>]
                    [--untrusted-clock]
       jukeletd pin <profile> --state <folder> [--clear]
       jukeletd secret <name> --state <folder> [--clear]
       jukeletd hook <name> --state <folder> [--clear]
       jukeletd user password <name> --state <folder>
       jukeletd backup --state <folder> [--to <file>] [--identity <file>]
       jukeletd restore --state <folder> [--from <file>] [--identity <file>]
       jukeletd export --state <folder> --to <file>
       jukeletd history rebuild --state <folder>
       jukeletd query <name> [<key>=<value> ...] [--node <address>:<port>]
       jukeletd --version
       Every command also takes --log-time <on|off> and --detailed-log.

  demo           Start a node with simulated devices and generated sound, for this machine only. A program
                 or a browser of this machine may do everything there without signing in.
  --require-sign-in
                 Have every caller of the demo sign in, a browser of this machine too, as one of the local
                 network must on a node that runs; the setup code of its first user is printed.
  --made-up-service
                 Give the demo a Spotify source with the account `family` at a made-up service that this
                 program answers for itself, so that signing in from the WebUI can be tried without an
                 account at the service or a network. Its sign-in page is not served: a browser sent
                 there finds nothing, unless a test answers it.
  run            Start a node with a configuration and the devices of this machine. The configuration is
                 a file, or a folder with every *.yaml and *.yml file in and below it. An edit to it is
                 applied while the node runs, or reported and left out if it is not valid. What the
                 panel and the API change is written into it, keeping what is written around it, and
                 each change is kept in its history, in .jukelet beside the documents. Its WebUI and
                 API answer this machine and its local network: a person there signs in with a name and
                 a password; a program of this machine may do everything without. A node without users
                 prints a setup code, with which the first, an administrator, is made in the WebUI.
  --state <folder>
                 Where the node keeps what it writes itself: packs, the content packs the household
                 imported, one folder for each named after its namespace, below what the
                 configuration says, state.db, the state of the household, backups, the node's own
                 snapshots of it, one a day with the newest seven kept, and cache, what the sources
                 said of their items, which may be deleted. Without it the node keeps its state in
                 memory only. Keep it outside the configuration folder, or below a folder there whose
                 name starts with a dot. The managed.yaml an earlier version kept there is written
                 into the configuration at the start, and removed.
  --managed <file>
                 The managed.yaml of an earlier version by its own path, in place of the one in
                 --state: what it says is written into the configuration at the start, and it is
                 removed.
  --port <port>  The port of the WebUI and the API (default 7878; 0 picks a free one).
  --loopback     Serve the WebUI and the API to this machine only, on its loopback address, as before
                 the first user is set up on a machine that others share.
  --media <address>:<port>
                 Serve the local files the node hands to network speakers at this address of the local
                 network too, and nothing else there; 0.0.0.0 is every interface, named to the speakers by
                 the first private IPv4 address of an interface that is up when a file is handed out, so the
                 node starts before the network gives it one. Without it, only outputs on this machine can
                 fetch them.
  --hooks <address>:<port>
                 Take incoming webhooks at this address of the local network: POST /hooks/<token>
                 from senders on the local network, and nothing else there. A token is made with
                 `jukeletd hook`; a rule with `when: { webhook: <name> }` fires when it is called.
  --untrusted-clock
                 Never trust the clock of this machine, as if it were not synchronised: the time is the
                 last one the node kept, moved on by the time it runs, and the household's day changes
                 only by that count. On Linux the node asks the kernel whether the clock is
                 synchronised; elsewhere it trusts the clock unless told this.
  --lan          Start a persistent demo on the local network. Requires --dir with a new folder.
  --dir <folder> Where the demo keeps its sound files (default: a folder in the system's temporary directory).
  pin            Set the PIN of a profile whose configuration says `switch: { pin: required }`: four
                 digits, read from the first line of standard input, not shown when that is a
                 terminal, kept as a hash in identity.json in
                 the node's state folder, readable only by the user who runs it, which should be the
                 user the node runs as. The key is not checked against the configuration. With --clear,
                 take the profile's PIN away. A node reads the PINs when it starts.
  secret         Set a secret that the configuration names as `{ secret: <name> }`, in an HTTP request or
                 an integration's settings, as the password of an MQTT broker: one line, read from the
                 first line of standard input, not shown when that is a terminal, kept as it is in
                 identity.json in the node's state folder, beside the PINs, and never in a configuration
                 file. The name is not checked against the configuration. With --clear, take the secret
                 away. A node reads the secrets when it starts.
  hook           Make a new token for the incoming webhook of this name, which replaces any it had,
                 keep it in identity.json in the node's state folder, and print the path to call:
                 /hooks/<token>, at the address of --hooks. With --clear, take the webhook away.
                 A node reads the tokens when it starts.
  user password  Give a user of the node a new password, as when it is lost, the administrator's too:
                 8 to 128 characters, read from the first line of standard input, asked twice and not
                 shown when that is a terminal, kept as a hash in identity.json in the node's state
                 folder. It is the only way to a lost password, and it needs someone who can log in to
                 the machine. A running node takes the new password at once. The change is written to
                 the node's audit trail in state.db first, and nothing changes when it cannot be. Run it
                 as the user the node runs as, who must own the files it writes.
  backup         Copy the state and the identity data of a node's state folder, also while the node
                 runs, each into a new file: with --to, the state database, whole as it was at one
                 moment; with --identity, the identity data (identity.json: the PINs, secrets, tokens
                 of webhooks and sign-ins of accounts), readable only by the user who runs it. Keep
                 that one as a password. The copy of the state never holds the identity data, and a
                 node restored without them has no PIN, secret, webhook or sign-in. Nothing else of
                 the folder is copied: packs are configuration, kept with it, so copy them as files,
                 with the configuration and its history in .jukelet; the cache and the sounds of
                 speech are made again.
  restore        Put back what backup copied: the state database from the file of --from, the
                 identity data from the file of --identity. Each is checked first and replaces what
                 the folder has. A history deleted after the copy was taken is deleted again in it,
                 where the audit trail of the state database it replaces notes the deletion (the
                 trail keeps 90 days); it says which. Refused while a node runs on the folder: a
                 node holds the folder's lock, state.lock, while it runs, and the system lets it go
                 when the node ends, also when it crashes. Refused too where the folder cannot be
                 locked, as on NFS without its lock manager; a node runs there without the lock. Run
                 it as the user the node runs as, who must own what it puts back.
  export         Write the state of a node's state folder into a new file as JSON, also while the node
                 runs: every record and every journal of the state database as they were at one
                 moment, with the versions of its schema and of the format, readable only by the user
                 who runs it. It holds what the household did, as progress, favourites and the rule
                 log, and no identity data and no secret.
  history rebuild
                 Make the totals of each profile's history again from the plays the history holds, with
                 its index by day: those of the days it holds plays of, from that of its first play
                 dated up to the present on. The totals of other days, whose plays the household's
                 retention may have erased, stay as they were, and it says which. A node makes them as it
                 runs; this is for totals it cannot read. Refused while a node runs on the folder, as
                 restore is, and where this machine's clock is before every play of a history. Run it
                 as the user the node runs as.
  query          Ask a running node's API one of its queries, with its parameters as key=value, and
                 print the answer as JSON: `jukeletd query station.blocked station=living-room`.
                 The queries are those of schemas/openapi.json.
  --node <address>:<port>
                 The node to ask (default 127.0.0.1:7878).
  --log-time <on|off>
                 Whether each line the program writes to standard error starts with its time: the date,
                 the time of day to the millisecond and the offset. Without it, on unless standard
                 error goes to systemd's journal, which keeps the time itself.
  --detailed-log Also log each key going down and up, each position an output reports, each request
                 of the media server with the bytes it was sent, and each command sent to a Sonos
                 speaker or a Spotify Connect device with each change seen when asking it. Without
                 it, the log follows each press: its key, what the node decided, what the output was
                 handed and what it said after.
";

/// What a node has to say on the console, as the setup code of a node without users, as it is printed to standard
/// output, where whoever started the program reads it: each line apart from what came before.
pub(crate) fn console_text(lines: Vec<String>) -> String {
    lines
        .into_iter()
        .map(|line| format!("\n{line}\n"))
        .collect()
}

/// Prints what a node has to say on the console. Whoever started the program may have stopped reading; the node is
/// what matters.
pub(crate) fn print_console(lines: Vec<String>) {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(console_text(lines).as_bytes());
    let _ = out.flush();
}

/// A problem of a command that is run by hand, as the terminal is told it: at once and without a time, outside the
/// node's log, but with each address in it shown without its secrets, as the log shows it (NF-OBS-2).
fn shown(problem: &dyn std::fmt::Display) -> String {
    jukelet_plugin_api::log::text(&problem.to_string())
}

/// What the command line asks for.
#[derive(Debug, PartialEq)]
enum Command {
    Demo {
        lan: bool,
        port: u16,
        folder: Option<PathBuf>,
        /// Whether a caller of this machine signs in too.
        require_sign_in: bool,
        /// Whether the demo has a Spotify source at a made-up service.
        made_up_service: bool,
    },
    Run {
        files: PathBuf,
        /// The node's state folder (ADR 0028), where it keeps its state database.
        state: Option<PathBuf>,
        managed: Option<PathBuf>,
        port: u16,
        /// Whether the API serves this machine only.
        loopback: bool,
        media: Option<std::net::SocketAddr>,
        hooks: Option<std::net::SocketAddr>,
        /// Whether the machine's clock is never to be trusted (D44 of the plan of 0.3).
        untrusted_clock: bool,
    },
    Version,
    Help,
    Pin {
        profile: String,
        state: PathBuf,
        clear: bool,
    },
    Secret {
        name: String,
        state: PathBuf,
        clear: bool,
    },
    Hook {
        name: String,
        state: PathBuf,
        clear: bool,
    },
    /// A new password for a user (ADR 0023), as when it is lost.
    UserPassword {
        name: String,
        state: PathBuf,
    },
    Query {
        name: String,
        parameters: Vec<String>,
        node: String,
    },
    /// Copies of the state database and of the identity data, either or both (F-CFG-7, F-CFG-10).
    Backup {
        state: PathBuf,
        to: Option<PathBuf>,
        identity: Option<PathBuf>,
    },
    /// What `Backup` copied, put back.
    Restore {
        state: PathBuf,
        from: Option<PathBuf>,
        identity: Option<PathBuf>,
    },
    /// The state database as JSON (F-CFG-7).
    Export {
        state: PathBuf,
        to: PathBuf,
    },
    /// The totals of the histories made again from them (ADR 0017).
    HistoryRebuild {
        state: PathBuf,
    },
}

fn parse(arguments: &[String]) -> Result<Command, String> {
    let mut arguments = arguments.iter().map(String::as_str);
    match arguments.next() {
        None | Some("--help" | "-h" | "help") => Ok(Command::Help),
        Some("--version" | "-V") => Ok(Command::Version),
        Some("demo") => {
            let (mut port, mut folder, mut require_sign_in) = (7878, None, false);
            let mut lan = false;
            let mut made_up_service = false;
            while let Some(option) = arguments.next() {
                let mut value = || arguments.next().ok_or(format!("{option} needs a value"));
                match option {
                    "--lan" => lan = true,
                    "--require-sign-in" => require_sign_in = true,
                    "--made-up-service" => made_up_service = true,
                    "--port" => {
                        let text = value()?;
                        port = text
                            .parse()
                            .map_err(|_| format!("'{text}' is not a port"))?;
                    }
                    "--dir" => folder = Some(PathBuf::from(value()?)),
                    other => return Err(format!("demo has no option '{other}'")),
                }
            }
            if lan && (folder.is_none() || made_up_service || require_sign_in) {
                return Err(
                    "--lan needs --dir and cannot use --made-up-service or --require-sign-in"
                        .into(),
                );
            }
            Ok(Command::Demo {
                lan,
                port,
                folder,
                require_sign_in,
                made_up_service,
            })
        }
        Some(command @ ("pin" | "secret" | "hook")) => {
            let (mut profile, mut state, mut clear) = (None, None, false);
            while let Some(option) = arguments.next() {
                match option {
                    "--state" => {
                        let folder = arguments.next().ok_or("--state needs a value")?;
                        state = Some(PathBuf::from(folder));
                    }
                    "--clear" => clear = true,
                    option if option.starts_with('-') => {
                        return Err(format!("{command} has no option '{option}'"));
                    }
                    key if profile.is_none() => profile = Some(key.to_owned()),
                    extra if command == "pin" => {
                        return Err(format!("pin takes one profile; '{extra}' is one more"));
                    }
                    extra => {
                        return Err(format!("{command} takes one name; '{extra}' is one more"));
                    }
                }
            }
            if command == "hook" {
                return Ok(Command::Hook {
                    name: profile.ok_or("hook needs the name of a webhook")?,
                    state: state.ok_or(
                        "hook needs --state: the node's state folder, where webhooks are kept",
                    )?,
                    clear,
                });
            }
            if command == "secret" {
                return Ok(Command::Secret {
                    name: profile.ok_or("secret needs the name of a secret")?,
                    state: state.ok_or(
                        "secret needs --state: the node's state folder, where secrets are kept",
                    )?,
                    clear,
                });
            }
            Ok(Command::Pin {
                profile: profile.ok_or("pin needs the key of a profile")?,
                state: state
                    .ok_or("pin needs --state: the node's state folder, where PINs are kept")?,
                clear,
            })
        }
        Some("user") => {
            match arguments.next() {
                Some("password") => {}
                Some(other) => {
                    return Err(format!("user has no command '{other}'; it has password"));
                }
                None => return Err("user needs a command: password".into()),
            }
            let (mut name, mut state) = (None, None);
            while let Some(argument) = arguments.next() {
                match argument {
                    "--state" => {
                        let folder = arguments.next().ok_or("--state needs a value")?;
                        state = Some(PathBuf::from(folder));
                    }
                    option if option.starts_with('-') => {
                        return Err(format!("user password has no option '{option}'"));
                    }
                    named if name.is_none() => name = Some(named.to_owned()),
                    extra => {
                        return Err(format!(
                            "user password takes one name; '{extra}' is one more"
                        ));
                    }
                }
            }
            Ok(Command::UserPassword {
                name: name.ok_or("user password needs the name of a user")?,
                state: state.ok_or(
                    "user password needs --state: the node's state folder, where users are kept",
                )?,
            })
        }
        Some(command @ ("backup" | "restore")) => {
            let copy = if command == "backup" {
                "--to"
            } else {
                "--from"
            };
            let (mut state, mut database, mut identity) = (None, None, None);
            while let Some(option) = arguments.next() {
                let mut value = || {
                    (arguments.next().map(PathBuf::from)).ok_or(format!("{option} needs a value"))
                };
                match option {
                    "--state" => state = Some(value()?),
                    "--identity" => identity = Some(value()?),
                    named if named == copy => database = Some(value()?),
                    other if other.starts_with('-') => {
                        return Err(format!("{command} has no option '{other}'"));
                    }
                    other => {
                        return Err(format!(
                            "{command} names its folder and files with options, as --state <folder>; '{other}' \
                             follows none"
                        ));
                    }
                }
            }
            let state = state.ok_or(format!("{command} needs --state: the node's state folder"))?;
            if database.is_none() && identity.is_none() {
                return Err(format!(
                    "{command} needs {copy} <file>, --identity <file> or both"
                ));
            }
            Ok(match command {
                "backup" => Command::Backup {
                    state,
                    to: database,
                    identity,
                },
                _ => Command::Restore {
                    state,
                    from: database,
                    identity,
                },
            })
        }
        Some("export") => {
            let (mut state, mut to) = (None, None);
            while let Some(option) = arguments.next() {
                let mut value = || {
                    (arguments.next().map(PathBuf::from)).ok_or(format!("{option} needs a value"))
                };
                match option {
                    "--state" => state = Some(value()?),
                    "--to" => to = Some(value()?),
                    other if other.starts_with('-') => {
                        return Err(format!("export has no option '{other}'"));
                    }
                    other => {
                        return Err(format!(
                            "export names its folder and file with options, as --state <folder>; '{other}' follows \
                             none"
                        ));
                    }
                }
            }
            Ok(Command::Export {
                state: state.ok_or("export needs --state: the node's state folder")?,
                to: to.ok_or("export needs --to <file>: the new file it writes")?,
            })
        }
        Some("history") => {
            match arguments.next() {
                Some("rebuild") => {}
                Some(other) => {
                    return Err(format!("history has no command '{other}'; it has rebuild"));
                }
                None => return Err("history needs a command: rebuild".into()),
            }
            let mut state = None;
            while let Some(option) = arguments.next() {
                match option {
                    "--state" => {
                        let folder = arguments.next().ok_or("--state needs a value")?;
                        state = Some(PathBuf::from(folder));
                    }
                    other if other.starts_with('-') => {
                        return Err(format!("history rebuild has no option '{other}'"));
                    }
                    other => {
                        return Err(format!(
                            "history rebuild names its folder with --state <folder>; '{other}' follows no option"
                        ));
                    }
                }
            }
            Ok(Command::HistoryRebuild {
                state: state.ok_or("history rebuild needs --state: the node's state folder")?,
            })
        }
        Some("query") => {
            let (mut name, mut parameters, mut node) = (None, Vec::new(), None);
            while let Some(argument) = arguments.next() {
                match argument {
                    "--node" => node = Some(arguments.next().ok_or("--node needs a value")?),
                    option if option.starts_with('-') => {
                        return Err(format!("query has no option '{option}'"));
                    }
                    parameter if name.is_none() && parameter.contains('=') => {
                        return Err(format!(
                            "the name of the query comes first, as station.blocked; found '{parameter}'"
                        ));
                    }
                    named if name.is_none() => name = Some(named.to_owned()),
                    parameter if parameter.contains('=') => parameters.push(parameter.to_owned()),
                    other => {
                        return Err(format!("'{other}' is not a parameter written as key=value"));
                    }
                }
            }
            Ok(Command::Query {
                name: name.ok_or("query needs the name of a query, as station.blocked")?,
                parameters,
                node: node.unwrap_or("127.0.0.1:7878").to_owned(),
            })
        }
        Some("run") => {
            let (mut port, mut file, mut managed, mut state, mut media, mut hooks) =
                (7878, None, None, None, None, None);
            let (mut untrusted_clock, mut loopback) = (false, false);
            while let Some(argument) = arguments.next() {
                match argument {
                    "--loopback" => loopback = true,
                    "--managed" => {
                        let path = arguments.next().ok_or("--managed needs a value")?;
                        managed = Some(PathBuf::from(path));
                    }
                    "--state" => {
                        let folder = arguments.next().ok_or("--state needs a value")?;
                        state = Some(PathBuf::from(folder));
                    }
                    "--port" => {
                        let text = arguments.next().ok_or("--port needs a value")?;
                        port = text
                            .parse()
                            .map_err(|_| format!("'{text}' is not a port"))?;
                    }
                    "--media" => {
                        let text = arguments.next().ok_or("--media needs a value")?;
                        media = Some(text.parse().map_err(|_| {
                            format!("'{text}' is not an address and a port, as 0.0.0.0:7879")
                        })?);
                    }
                    "--hooks" => {
                        let text = arguments.next().ok_or("--hooks needs a value")?;
                        hooks = Some(text.parse().map_err(|_| {
                            format!("'{text}' is not an address and a port, as 0.0.0.0:7880")
                        })?);
                    }
                    "--untrusted-clock" => untrusted_clock = true,
                    option if option.starts_with('-') => {
                        return Err(format!("run has no option '{option}'"));
                    }
                    path if file.is_none() => file = Some(PathBuf::from(path)),
                    extra => {
                        return Err(format!(
                            "run takes one configuration; '{extra}' is one more"
                        ));
                    }
                }
            }
            let files = file.ok_or("run needs a configuration: a file or a folder")?;
            // The tokens of webhooks are in the identity data of the state folder; without one, none could be called.
            if hooks.is_some() && state.is_none() {
                return Err(
                    "--hooks needs --state: the tokens of webhooks are kept in the node's state folder".into(),
                );
            }
            // What an earlier version changed through the API was kept in a file of the node's folder, unless it was
            // named by itself; it is written into the configuration at the start.
            let managed = managed.or(state
                .as_ref()
                .map(|folder: &PathBuf| folder.join("managed.yaml")));
            Ok(Command::Run {
                files,
                state,
                managed,
                port,
                loopback,
                media,
                hooks,
                untrusted_clock,
            })
        }
        Some(other) => Err(format!("there is no command '{other}'")),
    }
}

/// Takes what the command line says of the program's log out of `arguments`, wherever it stands: it is the same for
/// every command.
fn logging(arguments: &mut Vec<String>) -> Result<(log::Times, bool), String> {
    let mut times = log::Times::Auto;
    while let Some(at) = arguments
        .iter()
        .position(|argument| argument == "--log-time")
    {
        let value = arguments.get(at + 1).ok_or("--log-time needs a value")?;
        times = log::Times::parse(value).map_err(|reason| format!("--log-time: {reason}"))?;
        arguments.drain(at..=at + 1);
    }
    let before = arguments.len();
    arguments.retain(|argument| argument != "--detailed-log");
    Ok((times, arguments.len() < before))
}

/// Listens from now on for the program being asked to end: Ctrl-C, or the signal a service manager sends. It is
/// called before the program starts its node, so that a request that follows the line saying it runs at once is
/// heard and not taken by the signal's default, which ends the program without stopping its node. Until
/// [`Ending::serving`], while the node starts, such a request ends the program at once, as the default did, so that
/// a start that hangs on a device can still be stopped. A node that is stopped after [`Ending::wait`] hands its
/// devices back; one that is killed cannot.
fn listen_for_the_end() -> Ending {
    use std::sync::atomic::Ordering;
    let serving = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (asked, waiting) = std::sync::mpsc::channel();
    let started = serving.clone();
    let listening = ctrlc::set_handler(move || {
        if started.load(Ordering::Acquire) {
            let _ = asked.send(());
        } else {
            say("asked to end while starting; stopped before serving");
            std::process::exit(1);
        }
    });
    Ending {
        serving,
        waiting: listening.is_ok().then_some(waiting),
    }
}

/// What tells the program to end, if anything can.
struct Ending {
    serving: std::sync::Arc<std::sync::atomic::AtomicBool>,
    waiting: Option<std::sync::mpsc::Receiver<()>>,
}

impl Ending {
    /// The node runs: from now on a request to end stops it, through [`Ending::wait`]. Called before the program says
    /// it runs.
    fn serving(&self) {
        self.serving
            .store(true, std::sync::atomic::Ordering::Release);
    }

    /// Waits until the program is asked to end.
    fn wait(self) {
        match self.waiting {
            Some(waiting) => drop(waiting.recv()),
            // Nothing tells this program to end; it runs until it is killed.
            None => loop {
                std::thread::park();
            },
        }
    }
}

fn main() -> ExitCode {
    // An argument that is not Unicode, as a file name on Unix may be, is refused in words.
    let mut arguments: Result<Vec<String>, _> = (std::env::args_os().skip(1))
        .map(std::ffi::OsString::into_string)
        .collect();
    let times = match &mut arguments {
        Ok(arguments) => logging(arguments),
        Err(_) => Ok((log::Times::Auto, false)),
    };
    let parsed = match (&arguments, times) {
        (Ok(arguments), Ok((times, detailed))) => {
            log::set_times(times);
            log::set_detailed(detailed);
            parse(arguments)
        }
        (_, Err(problem)) => Err(problem),
        (Err(odd), _) => Err(format!(
            "the argument {odd:?} is not Unicode text; a path that is not cannot be named here"
        )),
    };
    match parsed {
        Ok(Command::Help) => print!("{USAGE}"),
        Ok(Command::Version) => println!("jukeletd {}", env!("CARGO_PKG_VERSION")),
        Ok(Command::Demo {
            lan,
            port,
            folder,
            require_sign_in,
            made_up_service,
        }) => {
            let result = if lan {
                demo::network(port, folder.expect("checked by the parser"))
            } else {
                demo::run(port, folder, require_sign_in, made_up_service)
            };
            if let Err(problems) = result {
                for problem in problems {
                    say(&problem);
                }
                return ExitCode::FAILURE;
            }
        }
        Ok(Command::Run {
            files,
            state,
            managed,
            port,
            loopback,
            media,
            hooks,
            untrusted_clock,
        }) => {
            if let Err(problems) = run::run(
                &files,
                state.as_deref(),
                managed.as_deref(),
                (port, loopback),
                (media, hooks),
                untrusted_clock,
            ) {
                for problem in problems {
                    say(&problem);
                }
                return ExitCode::FAILURE;
            }
        }
        Ok(Command::Pin {
            profile,
            state,
            clear,
        }) => {
            if let Err(problem) = pin(&profile, &state, clear) {
                eprintln!("jukeletd: {}", shown(&problem));
                return ExitCode::FAILURE;
            }
        }
        Ok(Command::Hook { name, state, clear }) => {
            if let Err(problem) = hook(&name, &state, clear) {
                eprintln!("jukeletd: {}", shown(&problem));
                return ExitCode::FAILURE;
            }
        }
        Ok(Command::Secret { name, state, clear }) => {
            if let Err(problem) = secret(&name, &state, clear) {
                eprintln!("jukeletd: {}", shown(&problem));
                return ExitCode::FAILURE;
            }
        }
        Ok(Command::UserPassword { name, state }) => {
            if let Err(problem) = user_password(&name, &state) {
                eprintln!("jukeletd: {}", shown(&problem));
                return ExitCode::FAILURE;
            }
        }
        Ok(Command::Backup {
            state,
            to,
            identity,
        }) => {
            let done = backup::back_up(&state, to.as_deref(), identity.as_deref());
            if !told(done) {
                return ExitCode::FAILURE;
            }
        }
        Ok(Command::Restore {
            state,
            from,
            identity,
        }) => {
            let done = backup::restore(&state, from.as_deref(), identity.as_deref());
            if !told(done) {
                return ExitCode::FAILURE;
            }
        }
        Ok(Command::Export { state, to }) => {
            if !told(export::export(&state, &to)) {
                return ExitCode::FAILURE;
            }
        }
        Ok(Command::HistoryRebuild { state }) => {
            if !told(history::rebuild(&state)) {
                return ExitCode::FAILURE;
            }
        }
        Ok(Command::Query {
            name,
            parameters,
            node,
        }) => match query::ask(&node, &name, &parameters) {
            Ok(answer) => println!("{answer}"),
            Err(problem) => {
                eprintln!("jukeletd: {}", shown(&problem));
                return ExitCode::FAILURE;
            }
        },
        Err(problem) => {
            eprintln!("jukeletd: {}\n\n{USAGE}", shown(&problem));
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

/// Tells the terminal what a command run by hand did, or why it did not; says whether it did.
fn told(done: Result<Vec<String>, String>) -> bool {
    match done {
        Ok(said) => {
            for line in said {
                println!("{line}");
            }
            true
        }
        Err(problem) => {
            eprintln!("jukeletd: {}", shown(&problem));
            false
        }
    }
}

/// Sets or clears the PIN of a profile in the identity data of the state folder `state`; the PIN is the first line
/// of standard input.
fn pin(profile: &str, state: &std::path::Path, clear: bool) -> Result<(), String> {
    use jukelet_host::identity::{Identity, valid_pin, valid_profile};
    valid_profile(profile)?;
    let mut identity = Identity::open(state)?;
    if clear {
        let had = identity.clear_pin(profile)?;
        println!(
            "{}",
            if had {
                format!("The profile '{profile}' has no PIN now.")
            } else {
                format!("The profile '{profile}' had no PIN.")
            }
        );
        return Ok(());
    }
    // From a terminal the PIN is not shown as it is typed (D78 of the plan of 0.2); from a pipe it is read as it is.
    let line = if std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        eprint!("PIN of '{profile}' (four digits, not shown): ");
        rpassword::read_password()
    } else {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).map(|_| line)
    }
    .map_err(|error| format!("the PIN cannot be read from standard input: {error}"))?;
    let entered = line.trim_end_matches(['\r', '\n']);
    valid_pin(entered)?;
    identity.set_pin(profile, entered)?;
    println!(
        "The profile '{profile}' has a new PIN. Its key is not checked against the configuration: it is the key \
         of the profile whose configuration says `switch: {{ pin: required }}`."
    );
    Ok(())
}

/// Gives a user a new password in the identity data of the state folder `state`, as when it is lost: the only way to
/// one, for whoever can log in to the machine. The password is the first line of standard input; from a terminal it is
/// not shown and is asked twice, so that a slip of a finger does not lock the user out. The change is written to the
/// node's audit trail, in the state database of the folder, before the identity data, as the node writes its own
/// changes of users: by this machine, never the password. One the trail cannot record is not made.
fn user_password(name: &str, state: &std::path::Path) -> Result<(), String> {
    use jukelet_api::audit::Audited;
    use jukelet_host::audit;
    use jukelet_host::users::{Refused, Users, valid_password};
    let users = Users::in_folder(state);
    // Asked first, so that no one types a password for a name that is no user's.
    if users
        .get(name)
        .map_err(|refused| refused.to_string())?
        .is_none()
    {
        return Err(format!(
            "there is no user '{name}' in the identity data of {}",
            state.display()
        ));
    }
    let terminal = std::io::IsTerminal::is_terminal(&std::io::stdin());
    let read = |asked: &str| {
        let line = if terminal {
            eprint!("{asked}");
            rpassword::read_password()
        } else {
            let mut line = String::new();
            std::io::stdin().read_line(&mut line).map(|_| line)
        };
        line.map(|line| line.trim_end_matches(['\r', '\n']).to_owned())
            .map_err(|error| format!("the password cannot be read from standard input: {error}"))
    };
    let password = read(&format!(
        "New password of '{name}' (8 to 128 characters, not shown): "
    ))?;
    valid_password(&password)?;
    if terminal && read("The same again: ")? != password {
        return Err("the two passwords differ; nothing was changed".into());
    }
    let database = state.join(run::STATE_DATABASE);
    let mut trail = run::open_state(&database)
        .map_err(|problems| format!("nothing was changed: {}", problems.join("; ")))?;
    let mut entry = None;
    let mut untraced = None;
    let set = users.set_password_traced(name, &password, None, &mut || {
        let given = Audited::UserPasswordSet { user: name.into() };
        match audit::write_local(&mut trail, given) {
            Ok(position) => {
                entry = Some(position);
                Ok(())
            }
            Err(error) => {
                untraced = Some(error);
                Err(Refused::Untraced)
            }
        }
    });
    match (set, entry, untraced) {
        (Ok(()), _, _) => {}
        (Err(_), _, Some(error)) => {
            return Err(format!(
                "nothing was changed: the audit trail in '{}' cannot record the change: {error}",
                database.display()
            ));
        }
        // Written to the trail and then not kept: the trail says that the change it has was not made.
        (Err(refused), Some(entry), None) => {
            return Err(
                match audit::write_local(&mut trail, Audited::UsersNotChanged { entry }) {
                    Ok(_) => refused.to_string(),
                    Err(error) => format!(
                        "{refused}; the audit trail has the change, and could not be told it was not made: {error}"
                    ),
                },
            );
        }
        (Err(refused), None, None) => return Err(refused.to_string()),
    }
    println!("The user '{name}' has a new password; its sessions have ended.");
    Ok(())
}

/// Makes a new token for an incoming webhook, or takes the webhook away (F-ACT-4, D45).
fn hook(name: &str, state: &std::path::Path, clear: bool) -> Result<(), String> {
    use jukelet_host::identity::Identity;
    let mut identity = Identity::open(state)?;
    if clear {
        let had = identity.clear_webhook(name)?;
        println!(
            "{}",
            match had {
                true => format!("There is no webhook '{name}' now."),
                false => format!("There was no webhook '{name}'."),
            }
        );
        return Ok(());
    }
    let token = identity.make_webhook(name)?;
    println!(
        "The webhook '{name}' is called with POST /hooks/{token} at the address of --hooks. Keep the token as a \
         password: whoever has it sets off the webhook's rules. Its name is not checked against the configuration: \
         it is the name a rule writes as `when: {{ webhook: {name} }}`. A node that runs reads it when it starts \
         again."
    );
    Ok(())
}

/// Sets or clears a secret of the identity data in the state folder `state` (F-ACT-4, D45).
fn secret(name: &str, state: &std::path::Path, clear: bool) -> Result<(), String> {
    use jukelet_host::identity::{Identity, valid_secret_name};
    valid_secret_name(name)?;
    let mut identity = Identity::open(state)?;
    if clear {
        let had = identity.clear_secret(name)?;
        println!(
            "{}",
            match had {
                true => format!("There is no secret '{name}' now."),
                false => format!("There was no secret '{name}'."),
            }
        );
        return Ok(());
    }
    // From a terminal the secret is not shown as it is typed; from a pipe it is read as it is.
    let line = if std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        eprint!("Secret '{name}' (one line, not shown): ");
        rpassword::read_password()
    } else {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).map(|_| line)
    }
    .map_err(|error| format!("the secret cannot be read from standard input: {error}"))?;
    identity.set_secret(name, line.trim_end_matches(['\r', '\n']))?;
    println!(
        "The secret '{name}' is set. Its name is not checked against the configuration: it is the name a request \
         writes as `{{ secret: {name} }}`. A node that runs reads it when it starts again."
    );
    Ok(())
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
        assert_eq!(command("--help"), Ok(Command::Help));
        assert_eq!(command("--version"), Ok(Command::Version));
        assert_eq!(
            command("query station.blocked station=kitchen after=3"),
            Ok(Command::Query {
                name: "station.blocked".into(),
                parameters: vec!["station=kitchen".into(), "after=3".into()],
                node: "127.0.0.1:7878".into(),
            })
        );
        assert_eq!(
            command("query node.overview --node musicbox.example:7878"),
            Ok(Command::Query {
                name: "node.overview".into(),
                parameters: Vec::new(),
                node: "musicbox.example:7878".into(),
            })
        );
        assert!(command("query").is_err());
        assert!(command("query station.blocked kitchen").is_err());
        assert!(command("query station.blocked --port 1").is_err());
        assert!(
            command("query station=study station.blocked")
                .unwrap_err()
                .contains("the name of the query comes first")
        );
        assert_eq!(
            command("demo"),
            Ok(Command::Demo {
                lan: false,
                port: 7878,
                folder: None,
                require_sign_in: false,
                made_up_service: false,
            })
        );
        assert_eq!(
            command("demo --dir /tmp/jukelet --port 0"),
            Ok(Command::Demo {
                lan: false,
                port: 0,
                folder: Some("/tmp/jukelet".into()),
                require_sign_in: false,
                made_up_service: false,
            })
        );
        assert_eq!(
            command("demo --require-sign-in --port 0"),
            Ok(Command::Demo {
                lan: false,
                port: 0,
                folder: None,
                require_sign_in: true,
                made_up_service: false,
            })
        );
        assert_eq!(
            command("demo --made-up-service --port 0"),
            Ok(Command::Demo {
                lan: false,
                port: 0,
                folder: None,
                require_sign_in: false,
                made_up_service: true,
            })
        );
        assert!(command("demo --lan").is_err());
        assert!(matches!(
            command("demo --lan --dir sample"),
            Ok(Command::Demo { lan: true, .. })
        ));
        assert_eq!(command("demo --port"), Err("--port needs a value".into()));
        assert_eq!(
            command("demo --port seventy"),
            Err("'seventy' is not a port".into())
        );
        assert_eq!(
            command("demo --port 70000"),
            Err("'70000' is not a port".into())
        );
        assert_eq!(
            command("demo --loud"),
            Err("demo has no option '--loud'".into())
        );
        assert_eq!(command("serve"), Err("there is no command 'serve'".into()));
        assert_eq!(
            command("run home.yaml"),
            Ok(Command::Run {
                files: "home.yaml".into(),
                state: None,
                managed: None,
                port: 7878,
                loopback: false,
                media: None,
                hooks: None,
                untrusted_clock: false,
            })
        );
        assert_eq!(
            command("run --port 0 home.d --managed state/managed.yaml"),
            Ok(Command::Run {
                files: "home.d".into(),
                state: None,
                managed: Some("state/managed.yaml".into()),
                port: 0,
                loopback: false,
                media: None,
                hooks: None,
                untrusted_clock: false,
            })
        );
        assert_eq!(
            command("run home.yaml --loopback"),
            Ok(Command::Run {
                files: "home.yaml".into(),
                state: None,
                managed: None,
                port: 7878,
                loopback: true,
                media: None,
                hooks: None,
                untrusted_clock: false,
            })
        );
        assert_eq!(
            command("run home.yaml --untrusted-clock"),
            Ok(Command::Run {
                files: "home.yaml".into(),
                state: None,
                managed: None,
                port: 7878,
                loopback: false,
                media: None,
                hooks: None,
                untrusted_clock: true,
            })
        );
        assert_eq!(
            command("run home.yaml --media 0.0.0.0:7879"),
            Ok(Command::Run {
                files: "home.yaml".into(),
                state: None,
                managed: None,
                port: 7878,
                loopback: false,
                media: Some("0.0.0.0:7879".parse().unwrap()),
                hooks: None,
                untrusted_clock: false,
            })
        );
        assert_eq!(
            command("run home.yaml --media 7879"),
            Err("'7879' is not an address and a port, as 0.0.0.0:7879".into())
        );
        assert_eq!(
            command("run"),
            Err("run needs a configuration: a file or a folder".into())
        );
        assert_eq!(
            command("run home.d --state /var/lib/jukelet"),
            Ok(Command::Run {
                files: "home.d".into(),
                state: Some("/var/lib/jukelet".into()),
                managed: Some("/var/lib/jukelet/managed.yaml".into()),
                port: 7878,
                loopback: false,
                media: None,
                hooks: None,
                untrusted_clock: false,
            })
        );
        assert_eq!(
            command("run home.d --state state --managed elsewhere.yaml"),
            Ok(Command::Run {
                files: "home.d".into(),
                state: Some("state".into()),
                managed: Some("elsewhere.yaml".into()),
                port: 7878,
                loopback: false,
                media: None,
                hooks: None,
                untrusted_clock: false,
            })
        );
        assert_eq!(
            command("run home.yaml --state"),
            Err("--state needs a value".into())
        );
        assert_eq!(
            command("run home.yaml --managed"),
            Err("--managed needs a value".into())
        );
        assert_eq!(
            command("run a.yaml b.yaml"),
            Err("run takes one configuration; 'b.yaml' is one more".into())
        );
        assert_eq!(
            command("run a.yaml --dir x"),
            Err("run has no option '--dir'".into())
        );
    }

    #[test]
    fn a_secret_is_named_and_kept_in_the_state_folder() {
        assert_eq!(
            command("secret ha-token --state /var/lib/jukelet"),
            Ok(Command::Secret {
                name: "ha-token".into(),
                state: "/var/lib/jukelet".into(),
                clear: false,
            })
        );
        assert_eq!(
            command("secret ha-token --clear --state s"),
            Ok(Command::Secret {
                name: "ha-token".into(),
                state: "s".into(),
                clear: true,
            })
        );
        assert!(command("secret ha-token").is_err());
        assert!(command("secret a b --state s").is_err());
        assert!(command("secret --state s").is_err());
    }

    #[test]
    fn a_users_password_is_set_in_the_state_folder() {
        assert_eq!(
            command("user password ada --state /var/lib/jukelet"),
            Ok(Command::UserPassword {
                name: "ada".into(),
                state: "/var/lib/jukelet".into(),
            })
        );
        assert_eq!(
            command("user password --state s ada"),
            Ok(Command::UserPassword {
                name: "ada".into(),
                state: "s".into(),
            })
        );
        assert_eq!(
            command("user password ada"),
            Err(
                "user password needs --state: the node's state folder, where users are kept".into()
            )
        );
        assert!(command("user password --state s").is_err());
        assert!(command("user password ada bob --state s").is_err());
        assert!(command("user password ada --clear --state s").is_err());
        assert!(command("user remove ada --state s").is_err());
        assert!(command("user").is_err());
    }

    #[test]
    fn a_webhook_is_made_in_the_state_folder_and_taken_at_its_address() {
        assert_eq!(
            command("hook door-bell --state s"),
            Ok(Command::Hook {
                name: "door-bell".into(),
                state: "s".into(),
                clear: false,
            })
        );
        assert_eq!(
            command("hook door-bell --clear --state s"),
            Ok(Command::Hook {
                name: "door-bell".into(),
                state: "s".into(),
                clear: true,
            })
        );
        assert!(command("hook door-bell").is_err());
        assert!(command("hook a b --state s").is_err());
        let Ok(Command::Run { hooks, .. }) =
            command("run home.yaml --hooks 0.0.0.0:7880 --state s")
        else {
            panic!("run with --hooks is a command");
        };
        assert_eq!(hooks, Some("0.0.0.0:7880".parse().unwrap()));
        assert!(command("run home.yaml --hooks 7880 --state s").is_err());
        assert!(command("run home.yaml --hooks 0.0.0.0:7880").is_err());
    }

    #[test]
    fn an_export_names_the_state_folder_and_its_file() {
        assert_eq!(
            command("export --to state.json --state s"),
            Ok(Command::Export {
                state: "s".into(),
                to: "state.json".into(),
            })
        );
        assert_eq!(
            command("export --state s"),
            Err("export needs --to <file>: the new file it writes".into())
        );
        assert_eq!(
            command("export --to state.json"),
            Err("export needs --state: the node's state folder".into())
        );
        assert_eq!(
            command("export --state s --identity i.json"),
            Err("export has no option '--identity'".into())
        );
        assert_eq!(
            command("export s --to state.json"),
            Err(
                "export names its folder and file with options, as --state <folder>; 's' follows none"
                    .into()
            )
        );
    }

    #[test]
    fn a_rebuild_of_the_totals_names_the_state_folder() {
        assert_eq!(
            command("history rebuild --state s"),
            Ok(Command::HistoryRebuild { state: "s".into() })
        );
        assert_eq!(
            command("history rebuild"),
            Err("history rebuild needs --state: the node's state folder".into())
        );
        assert_eq!(
            command("history"),
            Err("history needs a command: rebuild".into())
        );
        assert_eq!(
            command("history trim --state s"),
            Err("history has no command 'trim'; it has rebuild".into())
        );
        assert_eq!(
            command("history rebuild --state s --profile mia"),
            Err("history rebuild has no option '--profile'".into())
        );
        assert_eq!(
            command("history rebuild s"),
            Err(
                "history rebuild names its folder with --state <folder>; 's' follows no option"
                    .into()
            )
        );
    }

    #[test]
    fn a_backup_and_a_restore_name_the_state_folder_and_their_files() {
        assert_eq!(
            command("backup --state s --to state.db --identity identity.json"),
            Ok(Command::Backup {
                state: "s".into(),
                to: Some("state.db".into()),
                identity: Some("identity.json".into()),
            })
        );
        assert_eq!(
            command("backup --identity i.json --state s"),
            Ok(Command::Backup {
                state: "s".into(),
                to: None,
                identity: Some("i.json".into()),
            })
        );
        assert_eq!(
            command("restore --state s --from state.db"),
            Ok(Command::Restore {
                state: "s".into(),
                from: Some("state.db".into()),
                identity: None,
            })
        );
        assert_eq!(
            command("backup --to state.db"),
            Err("backup needs --state: the node's state folder".into())
        );
        assert_eq!(
            command("restore --state s"),
            Err("restore needs --from <file>, --identity <file> or both".into())
        );
        assert_eq!(
            command("restore --state s --to state.db"),
            Err("restore has no option '--to'".into())
        );
        assert_eq!(
            command("backup --state s --from state.db"),
            Err("backup has no option '--from'".into())
        );
        assert_eq!(
            command("backup --state s --to"),
            Err("--to needs a value".into())
        );
        assert_eq!(
            command("backup s --to state.db"),
            Err(
                "backup names its folder and files with options, as --state <folder>; 's' follows none"
                    .into()
            )
        );
    }

    #[test]
    fn the_time_and_the_level_of_the_log_are_set_anywhere_on_the_line() {
        let words = |line: &str| {
            line.split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>()
        };
        let mut arguments = words("run home.yaml --log-time off --port 7");
        assert_eq!(logging(&mut arguments), Ok((log::Times::Off, false)));
        assert_eq!(arguments, words("run home.yaml --port 7"));
        let mut arguments = words("--log-time on --detailed-log demo");
        assert_eq!(logging(&mut arguments), Ok((log::Times::On, true)));
        assert_eq!(arguments, words("demo"));
        let mut arguments = words("demo --detailed-log");
        assert_eq!(logging(&mut arguments), Ok((log::Times::Auto, true)));
        assert_eq!(arguments, words("demo"));
        let mut arguments = words("demo");
        assert_eq!(logging(&mut arguments), Ok((log::Times::Auto, false)));
        assert!(logging(&mut words("demo --log-time")).is_err());
        assert!(logging(&mut words("demo --log-time sometimes")).is_err());
    }

    /// A problem of a command run by hand shows an address in it as the log does, without its secrets.
    #[test]
    fn a_problem_told_to_the_terminal_shows_no_secret_of_an_address() {
        let problem = "could not reach http://name:password@node.example:7878/api?key=k3y: refused";
        assert_eq!(
            shown(&problem),
            "could not reach http://…@node.example:7878/api?…: refused"
        );
    }
}
