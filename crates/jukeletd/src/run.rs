//! `jukeletd run`: a node with a household's own configuration and the devices attached to this machine.

use crate::demo::pages;
use crate::plugins::{Changes, Linked};
use jukelet_api::node::StateReplaced;
use jukelet_host::cache::{self, Cache};
use jukelet_host::clock::SystemClock;
use jukelet_host::config::editor::Editor;
use jukelet_host::config::watch::Watcher;
use jukelet_host::config::{Layers, LeftOut, folder_of};
use jukelet_host::identity::Identity;
use jukelet_host::node::{Node, SnapshotsFailed};
use jukelet_host::server::Server;
use jukelet_host::storage::{MemoryStore, SqliteStore, Store};
use jukelet_host::users::Users;
use std::io::Write;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

/// How often the files of the configuration are looked at. A change is applied after two looks that read the
/// same, so within about a second of the last write.
const LOOK: Duration = Duration::from_millis(500);

/// Reads the configuration, starts the node and serves it until the program is stopped.
pub fn run(
    files: &Path,
    state: Option<&Path>,
    managed: Option<&Path>,
    (port, loopback): (u16, bool),
    (media, hooks): (Option<SocketAddr>, Option<SocketAddr>),
    untrusted_clock: bool,
) -> Result<(), Vec<String>> {
    // No other node and no restore uses the state folder while this node runs, which ends when this function does.
    let _held =
        (state.map(crate::backup::hold_for_a_node).transpose()).map_err(|reason| vec![reason])?;
    // SQLite's temporary files, among them the copy that a purge of deleted history builds, go on the disk of the
    // state, which a purge asks room of, rather than into memory or a system folder that may be in memory. Set before
    // any other thread uses SQLite. Where it cannot be, the store makes no purge, and `purge-owed` says why.
    if let Some(state) = state
        && let Err(error) = jukelet_host::storage::keep_temporary_files_in(state)
    {
        crate::say(&format!(
            "SQLite keeps its temporary files in the system's folder for them, not in '{}': {error}. The node does not \
             wipe deleted history, whose copy would go there",
            state.display()
        ));
    }
    // A damaged state database is replaced before the node opens it, and the node says so until someone deletes what
    // says it.
    let replaced_now = (state.map(|state| crate::snapshots::at_start(state, SystemTime::now())))
        .transpose()
        .map_err(|reason| vec![reason])?
        .flatten();
    let replaced = state.and_then(crate::snapshots::replaced);
    // What the thread of the snapshots says of those it could not take, and the node says to whoever asks.
    let failed = SnapshotsFailed::default();
    let ending = crate::listen_for_the_end();
    let (server, console) = start(
        files,
        state,
        managed,
        (port, loopback),
        (media, hooks),
        untrusted_clock,
        (replaced, state.map(|_| failed.clone())),
    )?;
    // Stopped when this function ends, after the node and before the lock is let go.
    let _snapshots = state.map(|state| {
        crate::snapshots::Keeper::start(state, replaced_now.is_some(), failed.clone())
    });
    ending.serving();
    let media = server.media_address().map(|media| media.to_string());
    let hooks = server.hooks_address().map(|hooks| hooks.to_string());
    let network = server
        .network_address()
        .map(|network| match network.ip().is_unspecified() {
            true => format!("{EVERY_INTERFACE}{}", network.port()),
            false => network.to_string(),
        });
    let banner = banner(
        (&server.local_address().to_string(), network.as_deref()),
        files,
        (media.as_deref(), hooks.as_deref()),
    );
    // Whoever started the program may have stopped reading; the node is what matters.
    // The setup code of a node without users comes with it, in one write, as one text.
    let banner = banner + &crate::console_text(console);
    let _ = std::io::stdout().write_all(banner.as_bytes());
    let _ = std::io::stdout().flush();
    // The server and the node run on their own threads; this one waits for the end.
    ending.wait();
    server.stop();
    Ok(())
}

/// How a listener of every interface is named while the machine has no address on a local network to name it by.
const EVERY_INTERFACE: &str = "0.0.0.0:";

/// What the program says when it runs: where this machine reaches it, and the local network, if it does, and where
/// the history of its configuration is kept.
fn banner(
    (address, network): (&str, Option<&str>),
    files: &Path,
    (media, hooks): (Option<&str>, Option<&str>),
) -> String {
    let history = Editor::new(files).journal_folder();
    let changes = format!(
        "  Changes made through it are written into its documents, their history into {}\n",
        history.display()
    );
    let speakers = media.map_or(String::new(), |media| match media.strip_prefix(EVERY_INTERFACE) {
        Some(port) => format!(
            "  Speakers on the network fetch its files from port {port} of this machine's address on the local \
             network, which it has none of yet\n"
        ),
        None => format!("  Speakers on the network fetch its files from http://{media}/media\n"),
    });
    let hooks = hooks.map_or(String::new(), |hooks| match hooks.strip_prefix(EVERY_INTERFACE) {
        Some(port) => format!(
            "  It takes webhooks at port {port} of this machine's address on the local network, which it has none \
             of yet\n"
        ),
        None => format!("  It takes webhooks at http://{hooks}/hooks/<token>\n"),
    });
    let network = match network {
        None => "  Only this machine reaches it: it was started with --loopback\n".to_owned(),
        Some(network) => match network.strip_prefix(EVERY_INTERFACE) {
            Some(port) => format!(
                "  The local network reaches it at port {port} of this machine's address there, which it has none \
                 of yet\n"
            ),
            None => format!("  The local network reaches it at http://{network}\n"),
        },
    };
    format!(
        "Jukelet is running at http://{address}\n{network}\n  Its configuration is {}\n{changes}{speakers}{hooks}  Stop it with Ctrl-C.\n",
        files.display()
    )
}

/// Reads the configuration and starts a server with the node on this machine. The configuration is the
/// layers of ADR 0005: `files` is a file or the documents of a folder, which the API changes in place, with their
/// history beside them (ADR 0044). `managed` is the file in which an earlier version kept what was changed through the
/// API: what it says is written into the documents at the start, and the file is removed.
/// With `state`, the node keeps its state in the database `state.db` in that folder (ADR 0006, ADR 0028), which is
/// created with the folder when there is none; without it, the node keeps its state in memory. The node reads the
/// machine's clock, and never trusts it with `untrusted_clock` (ADR 0018). Its users are kept with the identity data of
/// `state`, or in memory. The packs the household imported are read from the folder `packs` in `state`, each in its
/// folder, as the layer of packs. What the node had to say on the console when it started comes with the server, for whoever
/// started the program: the setup code of a node without users. `replaced` says how the state database was last
/// replaced, when it was found damaged, and `snapshots` what the program says of the automatic snapshots of the state
/// it could not take, both for `node.overview`.
pub fn start(
    files: &Path,
    state: Option<&Path>,
    managed: Option<&Path>,
    (port, loopback): (u16, bool),
    (media, hooks): (Option<SocketAddr>, Option<SocketAddr>),
    untrusted_clock: bool,
    (replaced, snapshots): (Option<StateReplaced>, Option<SnapshotsFailed>),
) -> Result<(Server, Vec<String>), Vec<String>> {
    let said = |problems: Vec<_>| problems.iter().map(ToString::to_string).collect::<Vec<_>>();
    // A replacement is said with the state folder whose record of it the node clears when asked.
    let replaced = replaced.zip(state.map(Path::to_path_buf));
    let packs = state.map(|folder| folder.join(PACKS_FOLDER));
    let mut editor = Editor::new(files);
    if let Some(packs) = &packs {
        editor = editor.with_packs(packs);
    }
    // A step of the configuration's history that a power cut cut off is finished or undone first, and what a person
    // changed while the node was stopped is recorded, before anything reads the documents to run them.
    let keep = (Layers::read_with_packs(files, packs.as_deref()).ok())
        .and_then(|layers| layers.running().ok())
        .is_none_or(|running| running.config.configuration_history);
    // A folder the node may not write is no reason not to run what it says: the node runs it, and says why a change
    // through the API is refused until the folder can be written.
    match editor.start(keep) {
        Ok(said) => said.iter().for_each(|line| crate::say(line)),
        Err(error) => crate::say(&format!(
            "the history of the configuration cannot be kept: {}; a change through the API is refused until it can",
            error.message
        )),
    }
    // The file an earlier version kept is removed only once what it says is in the documents; until then it stays,
    // and is brought in at a later start.
    if let Some(old) = managed {
        match editor.fold_in(old, |_| Ok(())) {
            Ok(Some(line)) => crate::say(&line),
            Ok(None) => {}
            Err(error) => crate::say(&format!(
                "{} of an earlier version is not brought into the configuration, and what it says is not applied: \
                 {}; it stays, and is brought in when the node starts once that can be done",
                old.display(),
                error.message
            )),
        }
    }
    let layers = Layers::read_with_packs(files, packs.as_deref()).map_err(said)?;
    for line in layers.passed_over() {
        crate::say(line);
    }
    // A pack that fails its checks is left out, and the rest runs.
    let running = layers.running().map_err(said)?;
    for line in running.left_out.iter().flat_map(LeftOut::lines) {
        crate::say(&line);
    }
    for line in &running.notes {
        crate::say(line);
    }
    let noted = running.notes;
    let config = running.config;
    // From now on the files are watched: a change is applied without a restart, or not at all (S-25).
    let watcher = Watcher::start_with_packs(files.into(), packs.clone(), LOOK, layers);

    // Picture files are named relative to the folder of the configuration.
    let folder = folder_of(files);

    let database = state.map(|folder| folder.join(STATE_DATABASE));
    // What the sources said of their items, for when they cannot say it (NF-OFF-3, D43). A cache that cannot be made
    // is said, and the node runs without one: nothing a listener did is in it.
    let cache = state.map(|folder| Cache::open(&folder.join(cache::FOLDER)));
    // The PINs of the profiles, read once at the start (D26); a file that cannot be read keeps the node from
    // starting, as one that would let a device past a PIN, or never, must not run unseen.
    let identity = state
        .map(Identity::open)
        .transpose()
        .map_err(|reason| vec![reason])?;
    // The sounds of what the node says, made once and kept, so that they are said again without their engine (F-ACT-11).
    let speech = state.map(|folder| folder.join(SPEECH_FOLDER));
    // Every interface of both families, so that the household reaches the WebUI from its phones (NF-SEC-8); or this
    // machine only.
    let address = match loopback {
        true => SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        false => SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)),
    };
    // The sign-ins of the sources' accounts are kept with the identity data (F-CFG-10).
    let sign_ins = state.map(Path::to_owned);
    let users = state.map_or_else(Users::in_memory, Users::in_folder);
    let console = Arc::new(Mutex::new(Vec::new()));
    let told = console.clone();
    // A plugin call that holds the node is said in the program's log, as the node's own lines are.
    jukelet_host::watch::say_with(crate::say);
    let server = Server::start_listening(address, pages(), media, hooks, move |media| {
        let plugins =
            Rc::new(Linked::keeping(sign_ins.as_deref()).with_untrusted_clock(untrusted_clock));
        let store: Box<dyn Store> = match &database {
            Some(path) => Box::new(open_state(path)?),
            None => Box::new(MemoryStore::default()),
        };
        // Said before the node starts, so that it is not lost when the node does not.
        let cache = match cache {
            Some(Ok(cache)) => Some(cache),
            Some(Err(reason)) => {
                crate::say(&format!("{reason}; the node runs without its cache"));
                None
            }
            None => None,
        };
        let mut node = match cache {
            Some(cache) => {
                Node::start_cached(&folder, store, cache, &config, &*plugins, Some(media))?
            }
            None => Node::start_keeping(&folder, store, &config, &*plugins, Some(media))?,
        };
        node.log_in_detail(crate::log::detailed());
        if let Some(identity) = identity {
            node.use_identity(identity);
        }
        // The clock first, so that what the node writes as it takes its users, as a setup code, has its time.
        node.use_clock(Box::new(match untrusted_clock {
            true => SystemClock::untrusted(),
            false => SystemClock::new(),
        }));
        // An integration whose settings name a secret is made now that the node has them, or said not to be.
        node.integrate(&*plugins);
        node.use_users(users);
        if let Some((replaced, state)) = replaced {
            node.say_state_replaced(
                replaced,
                Box::new(move || crate::snapshots::clear_replaced(&state)),
            );
        }
        if let Some(failed) = snapshots {
            node.watch_snapshots(failed);
        }
        *told.lock().unwrap_or_else(PoisonError::into_inner) = node.take_console();
        if let Some(folder) = speech {
            node.use_speech_folder(folder);
        }
        // Sign-ins that nothing uses any more are listed and removed by the node itself (D181).
        node.use_kept_sign_ins(Box::new(crate::plugins::SignInsKept(plugins.clone())));
        // The connectivity service looks at the system's network on a thread of its own (ADR 0018).
        node.use_probe(Box::new(jukelet_host::connectivity::SystemProbe::new()));
        // What went wrong at the start is worth a line: a device that is not there, a file that is missing.
        for line in node.take_lines() {
            crate::say(&line);
        }
        let watcher = Rc::new(watcher);
        let noted: crate::plugins::Noted = Rc::new(std::cell::RefCell::new(noted));
        let editor = Rc::new(std::cell::RefCell::new(editor));
        node.set_configuration(Box::new(Changes {
            editor: editor.clone(),
            plugins: plugins.clone(),
            watcher: watcher.clone(),
            noted: noted.clone(),
            listed: None,
        }));
        Ok((node, plugins.ticker(Some(watcher), noted, Some(editor))))
    })?;
    let console = std::mem::take(&mut *console.lock().unwrap_or_else(PoisonError::into_inner));
    Ok((server, console))
}

/// The name of the folder of the sounds of speech in the node's state folder.
pub const SPEECH_FOLDER: &str = "speech";

/// The name of the folder of the packs the household imported in the node's state folder, one folder for each, named
/// after its namespace.
pub const PACKS_FOLDER: &str = "packs";

/// The name of the state database in the node's state folder.
pub const STATE_DATABASE: &str = "state.db";

/// Opens the state database at `path`, creating its folder and the file when there are none.
pub(crate) fn open_state(path: &Path) -> Result<SqliteStore, Vec<String>> {
    let cannot = |reason: String| {
        vec![format!(
            "the state database '{}' cannot be opened: {reason}",
            path.display()
        )]
    };
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|error| cannot(error.to_string()))?;
    }
    SqliteStore::open(path).map_err(|error| cannot(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::banner;
    use std::path::Path;

    #[test]
    fn the_banner_says_where_the_node_is_reached_and_where_its_history_is() {
        let said = banner(
            ("127.0.0.1:7878", Some("192.0.2.10:7878")),
            Path::new("home.d"),
            (None, None),
        );
        assert!(said.starts_with(
            "Jukelet is running at http://127.0.0.1:7878\n  The local network reaches it at http://192.0.2.10:7878\n"
        ));
        let said = banner(("127.0.0.1:7878", None), Path::new("home.d"), (None, None));
        assert!(said.contains("Only this machine reaches it"), "{said}");
        let said = banner(
            ("127.0.0.1:7878", Some("0.0.0.0:7878")),
            Path::new("home.d"),
            (None, None),
        );
        assert!(
            said.contains("at port 7878 of this machine's address there, which it has none of yet"),
            "{said}"
        );
        let said = banner(("127.0.0.1:7878", None), Path::new("home.d"), (None, None));
        assert!(
            said.contains("Its configuration is home.d\n")
                && said.contains("their history into .jukelet\n"),
            "{said}"
        );
        let said = banner(
            ("a", None),
            Path::new("home.d"),
            (Some("192.0.2.10:7879"), Some("192.0.2.10:7880")),
        );
        assert!(
            said.ends_with(
                "from http://192.0.2.10:7879/media\n  It takes webhooks at \
                 http://192.0.2.10:7880/hooks/<token>\n  Stop it with Ctrl-C.\n"
            ),
            "{said}"
        );
        let said = banner(
            ("a", None),
            Path::new("home.d"),
            (Some("0.0.0.0:7879"), Some("0.0.0.0:7880")),
        );
        let unnamed = "of this machine's address on the local network, which it has none of yet\n";
        assert!(
            said.contains(&format!("its files from port 7879 {unnamed}"))
                && said.contains(&format!("webhooks at port 7880 {unnamed}")),
            "{said}"
        );
    }
}
