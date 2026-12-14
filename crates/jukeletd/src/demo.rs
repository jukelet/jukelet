//! Demo mode (NF-DEV-1): a node anyone can start after cloning the repository. It has a virtual control
//! surface, a simulated output, and a local-files source over tunes the program writes itself; it needs no
//! account, no device and no network.

use crate::plugins::Linked;
use crate::sound::{notes, wav};
use jukelet_host::config::parse;
use jukelet_host::node::Node;
use jukelet_host::server::{Listen, Local, Pages, Server};
use jukelet_host::users::Users;
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

/// The tunes of the demo: file name below the media folder, seconds per beat, and the notes.
const TUNES: [(&str, f32, &str); 4] = [
    (
        "Lullabies/Twinkle, Twinkle.wav",
        0.45,
        "c c g g a a g2 f f e e d d c2 g g f f e e d2 g g f f e e d2 c c g g a a g2 f f e e d d c2",
    ),
    (
        "Lullabies/Brother John.wav",
        0.4,
        "c d e c c d e c e f g2 e f g2 g0.5 a0.5 g0.5 f0.5 e c g0.5 a0.5 g0.5 f0.5 e c c g c2 c g c2",
    ),
    (
        "Classics/Ode to Joy.wav",
        0.4,
        "e e f g g f e d c c d e e1.5 d0.5 d2 e e f g g f e d c c d e d1.5 c0.5 c2",
    ),
    (
        "Practice/Scale.wav",
        0.35,
        "c d e f g a b C C b a g f e d c2",
    ),
];

/// The configuration of the demo; `{media}` is replaced by the folder of the tunes.
const CONFIGURATION: &str = include_str!("demo.yaml");

/// The pages compiled into this program, if it was built with them (see `build.rs`).
static EMBEDDED: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/pages.rs"));

/// The folder of the WebUI in the clone this program was built from.
fn webui() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../webui")
}

/// Where the demo's pages come from: from inside the program if it was built with them, otherwise from where
/// the WebUI's build writes them in the clone, if they have been built.
pub fn pages() -> Pages {
    let built = webui().join("dist");
    if cfg!(embedded_pages) {
        Pages::Embedded(EMBEDDED)
    } else if built.join("index.html").is_file() {
        Pages::Folder(built)
    } else {
        Pages::None
    }
}

/// Starts the demo and serves it until the program is stopped. With `require_sign_in`, a caller of this machine signs
/// in too; with `made_up_service`, the demo has a Spotify source at a made-up service.
pub fn run(
    port: u16,
    folder: Option<PathBuf>,
    require_sign_in: bool,
    made_up_service: bool,
) -> Result<(), Vec<String>> {
    let folder = folder.unwrap_or_else(|| std::env::temp_dir().join("jukelet-demo"));
    let pages = pages();
    let ending = crate::listen_for_the_end();
    let local = match require_sign_in {
        true => Local::SignsIn,
        false => Local::Trusted,
    };
    let (server, console) = start(port, &folder, pages.clone(), local, made_up_service)?;
    ending.serving();
    let address = server.address();
    let media = folder.join("media");
    let page = match pages {
        Pages::Embedded(_) | Pages::Folder(_) => {
            "Open it in a browser on this machine and press a tile.".to_owned()
        }
        Pages::None => format!(
            "Its page is not built. Run `npm ci && npm run build` in {} and start the demo again.",
            webui().display()
        ),
    };
    let api = match local {
        Local::Trusted => format!(
            "  The API answers, for example:

    curl 'http://{address}/api/v1/queries/surface.screen?surface=deck'
    curl -X POST http://{address}/api/v1/commands/surface.press -d '{{\"surface\":\"deck\",\"key\":0}}'
    curl 'http://{address}/api/v1/queries/playback.now-playing?output=demo/browser'
"
        ),
        Local::SignsIn => "  Every caller signs in, as on the local network of a node that runs: set up its first user \
                           in its page\n  with the setup code below, then sign in as that user.\n"
            .to_owned(),
    };
    let banner = format!(
        "Jukelet demo is running at http://{address}

  {page}
  Its tunes are in {}
{api}
  Stop it with Ctrl-C.
",
        media.display()
    );
    // Whoever started the demo may have stopped reading, as `jukeletd demo | head -1` does. The node is what
    // matters; it keeps running whether or not the banner could be written.
    // The setup code of a node without users comes with it, in one write, as one text.
    let banner = banner + &crate::console_text(console);
    let _ = std::io::stdout().write_all(banner.as_bytes());
    let _ = std::io::stdout().flush();
    // The server and the node run on their own threads; this one waits for the end.
    ending.wait();
    server.stop();
    Ok(())
}

/// A fresh folder keeps the network demo from loading plugins from an earlier run.
pub fn network(port: u16, folder: PathBuf) -> Result<(), Vec<String>> {
    std::fs::create_dir(&folder)
        .map_err(|e| vec![format!("cannot create {}: {e}", folder.display())])?;
    let folder = folder.canonicalize().map_err(|e| vec![e.to_string()])?;
    let files = folder.join("demo.yaml");
    std::fs::write(&files, prepare(&folder)?).map_err(|e| vec![e.to_string()])?;
    crate::run::run(
        &files,
        Some(&folder.join("state")),
        None,
        (port, false),
        (None, None),
        false,
    )
}

fn prepare(folder: &Path) -> Result<String, Vec<String>> {
    let media = folder.join("media");
    for (name, beat, tune) in TUNES {
        let file = media.join(name);
        let written = std::fs::create_dir_all(file.parent().expect("a tune is in a folder"))
            .and_then(|()| std::fs::write(&file, wav(&notes(tune), beat)));
        written.map_err(|error| vec![format!("cannot write {}: {error}", file.display())])?;
    }
    let media = media.to_str().ok_or_else(|| {
        vec![format!(
            "the folder {} has a name that is not Unicode",
            media.display()
        )]
    })?;
    // The folder goes into a YAML string in double quotes.
    let configuration =
        CONFIGURATION.replace("{media}", &media.replace('\\', "\\\\").replace('"', "\\\""));
    Ok(configuration)
}

/// Writes the tunes, reads the configuration and starts a server with the node on this machine only, taking a caller of
/// this machine as `local` says. The node keeps its users in memory, so that it starts without one each time and its
/// setup can be tried; what it had to say on the console, its setup code, comes with the server. With
/// `made_up_service`, the configuration has a Spotify source whose service is made up ([`crate::made_up`]).
pub fn start(
    port: u16,
    folder: &Path,
    pages: Pages,
    local: Local,
    made_up_service: bool,
) -> Result<(Server, Vec<String>), Vec<String>> {
    let mut configuration = prepare(folder)?;
    if made_up_service {
        configuration = with_made_up_service(&configuration)?;
    }
    let config = parse(&configuration, "the demo configuration")
        .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;

    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let console = Arc::new(Mutex::new(Vec::new()));
    let told = console.clone();
    jukelet_host::watch::say_with(crate::say);
    let listen = Listen {
        pages,
        local,
        ..Listen::at(address)
    };
    let server = Server::start_with(listen, move |media| {
        let plugins = Linked::default().with_made_up_service(made_up_service);
        let mut node = Node::start(&config, &plugins, Some(media))?;
        node.log_in_detail(crate::log::detailed());
        node.use_clock(Box::new(jukelet_host::clock::SystemClock::new()));
        node.use_users(Users::in_memory());
        *told.lock().unwrap_or_else(PoisonError::into_inner) = node.take_console();
        // What went wrong at the start is worth a line; a demo that plays nothing should say why.
        for line in node.take_lines() {
            crate::say(&line);
        }
        // The demo's configuration is inside the program: there is no file to watch.
        Ok((
            node,
            std::rc::Rc::new(plugins).ticker(None, Default::default(), None),
        ))
    })?;
    let console = std::mem::take(&mut *console.lock().unwrap_or_else(PoisonError::into_inner));
    Ok((server, console))
}

/// The demo's configuration with a Spotify source at the made-up service: the source `music`, with the account
/// `family`, which nothing signed in yet.
fn with_made_up_service(configuration: &str) -> Result<String, Vec<String>> {
    #[cfg(feature = "spotify")]
    {
        let source = format!(
            "sources:\n  music:\n    plugin: spotify\n    settings: {{ client-id: {} }}\n    accounts:\n      \
             family: {{ label: \"The family's account\" }}\n    default-account: family\n",
            crate::made_up::CLIENT_ID
        );
        Ok(configuration.replacen("sources:\n", &source, 1))
    }
    #[cfg(not(feature = "spotify"))]
    {
        let _ = configuration;
        Err(vec![
            "the made-up service is one of the Spotify plugin, which this program was built without".into(),
        ])
    }
}
