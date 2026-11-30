//! `jukeletd run`: a node with a household's own configuration and the devices attached to this machine.

use crate::demo::pages;
use crate::plugins::Linked;
use jukelet_host::config::Layers;
use jukelet_host::node::Node;
use jukelet_host::server::Server;
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;

/// Reads the configuration, starts the node and serves it until the program is stopped.
pub fn run(files: &Path, managed: Option<&Path>, port: u16) -> Result<(), Vec<String>> {
    let server = start(files, managed, port)?;
    let banner = format!(
        "Jukelet is running at http://{}\n\n  Its configuration is {}\n  Stop it with Ctrl-C.\n",
        server.address(),
        files.display()
    );
    // Whoever started the program may have stopped reading; the node is what matters.
    let _ = std::io::stdout().write_all(banner.as_bytes());
    let _ = std::io::stdout().flush();
    // The server and the node run on their own threads; this one waits for the end.
    crate::until_asked_to_end();
    server.stop();
    Ok(())
}

/// Reads the configuration and starts a server with the node on this machine. The configuration is the
/// layers of ADR 0005: `files` is a file or the documents of a folder, `managed` a file that need not exist.
pub fn start(files: &Path, managed: Option<&Path>, port: u16) -> Result<Server, Vec<String>> {
    let config = Layers::read(files, managed)
        .and_then(|layers| layers.config())
        .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;

    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    Server::start_with_pages(address, pages(), move |media| {
        let plugins = Linked::default();
        let mut node = Node::start(&config, &plugins, Some(media))?;
        // What went wrong at the start is worth a line: a device that is not there, a file that is missing.
        for line in node.take_log() {
            eprintln!("jukeletd: {line}");
        }
        Ok((node, plugins.ticker()))
    })
}
