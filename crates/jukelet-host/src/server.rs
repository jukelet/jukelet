//! The HTTP and WebSocket server of the application API (ADR 0007).
//!
//! - `POST /api/v1/commands/{name}` with the command as a JSON body.
//! - `GET /api/v1/queries/{name}` with the query's fields as parameters.
//! - `GET /api/v1/tiles/{hash}`: the image of a tile, which never changes.
//! - Every other path: the WebUI, static files that the node serves itself, so that the page works without the
//!   internet (NF-OFF-7).
//! - `GET /media/{name}`: a local file that the node handed to an output as a stream (the file server of
//!   ADR 0015), whole or in byte ranges, or an HTTPS stream it handed to one, fetched and passed on (the stream
//!   proxy, `proxy.rs`).
//! - `GET /api/v1/stream`: a WebSocket. The client sends a subscription, gets the current state of what it
//!   follows, and then every change.
//! - `POST /mcp`: the Model Context Protocol over Streamable HTTP, for an AI assistant with a token ([`mcp`]).
//!
//! The node runs on a thread of its own, because it is single-threaded by design, and takes requests through
//! a channel; the server is a thin layer in front of it. A request that the node does not answer in time is
//! an error for the client, so a plugin that hangs does not hang the server with it. A watchdog on a thread of its
//! own names a plugin call that holds the node ([`crate::watch`]), in the log and in that error.
//!
//! **Who may call** (ADR 0023, NF-SEC-8). The API serves this machine and its local network: it may listen on every
//! interface, and it refuses senders that are not on a network of one of them, requests a proxy passed on and
//! requests that a web page of another site makes a browser send (NF-SEC-3), as [`access`] says. A user signs in with
//! a name and a password and asks with the cookie of its session ([`sessions`]); a program of this machine that does
//! not sign in asks as [`Caller::local`], whoever uses this machine; anyone else asks as nobody, who may sign in and,
//! while the node has no user, set up its first. The node's operations decide from the caller what it may do
//! (`crate::permissions`); the server asks the same before it reads a request, so that what a caller may not call
//! tells it nothing. Pages and their files are anyone's; tiles, media and the stream need a caller.
//!
//! **Media on the local network**: a network speaker has no session, so the server can listen on a second address, on
//! the local network, that serves `GET /media/{name}` and nothing else, to senders on IPv4 loopback, private and
//! link-local addresses and IPv6 unique local and link-local ones; a global IPv6 address is not taken for the local
//! network. The names are unguessable: a hash of the file's path, or the stream's URL, with a secret the node draws
//! when it starts, so that only a file or a stream the node handed to an output can be fetched, and only by name. A
//! stream's name makes the node fetch from the internet, so the names are as much a secret as the files'.

mod access;
mod confirmations;
mod mcp;
mod sessions;

pub use access::{AccessClock, Local};

use crate::caller::Caller;
use crate::node::{Media, Node};
use crate::users::Users as KeptUsers;
use crate::watch::{self, Watch};
use access::{Access, Asked, Network};
use axum::Router;
use axum::extract::ws::{Message as Frame, WebSocket, WebSocketUpgrade};
use axum::extract::{Extension, Path, Query, Request, State};
use axum::http::header::{
    ACCEPT_RANGES, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_SECURITY_POLICY,
    CONTENT_TYPE, HOST, RANGE, REFERRER_POLICY,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{get, post};
use jukelet_api::account::{BeginSignIn, CompleteSignIn, FinishSignIn, Notices, SignOut};
use jukelet_api::behaviour::{ClearBehaviour, Explain, SetBehaviour};
use jukelet_api::config::{
    Change, Get as ConfigGet, History as ConfigHistory, HistoryDelete as ConfigHistoryDelete,
    Overrides, Restore as ConfigRestore, Revert as ConfigRevert, Schema as ConfigSchema,
    Undo as ConfigUndo,
};
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::favourite::{Favourites, SetFavourite};
use jukelet_api::node::{ClearStateReplaced, Compatibility, Devices, Overview, RestartPlugin};
use jukelet_api::playback::{
    Next as NextEntry, NowPlaying, Pause, Play, Previous, Resume, SetVolume, SkipAsked, Stop,
    VolumeSet,
};
use jukelet_api::screen::{
    CreateScreen, GetScreen, ListScreens, RemoveScreen, UpdateScreen, Users,
};
use jukelet_api::search::Search;
use jukelet_api::series::{Entries, Finish, Refresh, Restart, StepBack};
use jukelet_api::session::{SessionSignIn, SessionSignOut, SessionStatus};
use jukelet_api::setup::{FinishSetup, SetupStatus, ShowSetupCode};
use jukelet_api::station::{Blocked, Mode, Profile, StartMode, StopMode, SwitchProfile};
use jukelet_api::stream::{Event, Message, Subscribe, Topic};
use jukelet_api::surface::{Press, Screen};
use jukelet_api::tile::{
    AddTile, BindTile, HideTile, MoveTile, RemoveTile, ShowTile, UnbindTile, UpdateTile,
};
use jukelet_api::token::{ListTokens, MakeToken, RevokeToken};
use jukelet_api::tree::ListTree;
use jukelet_api::user::{CreateUser, ListUsers, RemoveUser, SetPassword, SetRole};
use jukelet_api::{Kind, Operation, VERSION, confirmation};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::io::SeekFrom;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::{broadcast, oneshot};
use tokio_util::io::ReaderStream;

/// How often the node looks at its plugins when no request arrives.
const TICK: Duration = Duration::from_millis(20);

/// How long a request waits for the node before the client is told that it is unavailable.
const PATIENCE: Duration = Duration::from_secs(5);

/// Something to do each time the node wakes up, before it handles what its plugins reported: demo mode lets
/// its simulated devices take a step here, and a program reads its devices and takes what the node logged.
pub type Tick = Box<dyn FnMut(&mut Node)>;

/// Where the pages of the WebUI come from.
#[derive(Debug, Clone)]
pub enum Pages {
    /// There are none: `/` is a page that says how to build them.
    None,
    /// The folder the WebUI's build writes, read on every request, so that a new build shows at once.
    Folder(PathBuf),
    /// Files compiled into the program, by their path below the build's folder: `index.html`,
    /// `assets/index-B9HDbf03.js`. An installed program carries its pages this way and needs no files beside
    /// it (ADR 0002, NF-OFF-7).
    Embedded(&'static [(&'static str, &'static [u8])]),
}

/// A request to the node, with the place for its answer.
enum Ask {
    /// An operation of the API, and who asks for it.
    By(Box<Caller>, Box<Call>),
    /// The local file or the stream served under a name; an output fetches it, and no caller asks.
    Media(String, oneshot::Sender<Option<Media>>),
    /// An incoming webhook was called with this token; the answer says whether it is a webhook's.
    Webhook(String, oneshot::Sender<bool>),
    /// A command, by its name, that the caller calls with a token: counted for the audit trail before it is checked.
    TokenUsed(Box<Caller>, String),
    /// An entry of the audit trail of what the caller did, or of what the node did where there is none; the answer says
    /// whether the trail took it.
    Audit(
        Option<Box<Caller>>,
        jukelet_api::audit::Audited,
        oneshot::Sender<bool>,
    ),
    /// A line for the node's log, from the server's side.
    Note(String),
    /// A line of the log's detailed level, which the node leaves out unless asked for it (NF-OBS-2).
    Detail(String),
    /// Whether the node waits for its first administrator; asking makes its setup code and says it, if it has none.
    SetupNeeded(oneshot::Sender<Result<bool, Error>>),
}

/// An operation of the API, with the place for its answer.
enum Call {
    Press(Press, oneshot::Sender<Result<(), Error>>),
    /// What a command, by its name and with its arguments, would do now, kept with a call that waits for a person.
    Target(
        String,
        serde_json::Value,
        oneshot::Sender<Result<Option<String>, Error>>,
    ),
    /// When a token `token.make` would make now ends, kept with a call that waits for a person.
    TokenEnds(MakeToken, oneshot::Sender<Result<Option<u64>, Error>>),
    Stop(Stop, oneshot::Sender<Result<(), Error>>),
    SetVolume(SetVolume, oneshot::Sender<Result<VolumeSet, Error>>),
    Play(Play, oneshot::Sender<Result<(), Error>>),
    Pause(Pause, oneshot::Sender<Result<(), Error>>),
    Resume(Resume, oneshot::Sender<Result<(), Error>>),
    Next(NextEntry, oneshot::Sender<Result<SkipAsked, Error>>),
    Previous(Previous, oneshot::Sender<Result<SkipAsked, Error>>),
    RunScene(
        jukelet_api::rules::RunScene,
        oneshot::Sender<Result<(), Error>>,
    ),
    Finish(Finish, oneshot::Sender<Result<(), Error>>),
    SetFavourite(SetFavourite, oneshot::Sender<Result<(), Error>>),
    ResetCounter(
        jukelet_api::rules::Reset,
        oneshot::Sender<Result<(), Error>>,
    ),
    RestartPlugin(RestartPlugin, oneshot::Sender<Result<(), Error>>),
    ClearStateReplaced(oneshot::Sender<Result<(), Error>>),
    Search(Search, oneshot::Sender<Result<serde_json::Value, Error>>),
    ListTree(ListTree, oneshot::Sender<Result<serde_json::Value, Error>>),
    Favourites(
        Favourites,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    StepBack(StepBack, oneshot::Sender<Result<(), Error>>),
    Restart(Restart, oneshot::Sender<Result<(), Error>>),
    Refresh(Refresh, oneshot::Sender<Result<(), Error>>),
    Entries(Entries, oneshot::Sender<Result<serde_json::Value, Error>>),
    SwitchProfile(SwitchProfile, oneshot::Sender<Result<(), Error>>),
    Profile(Profile, oneshot::Sender<Result<serde_json::Value, Error>>),
    Mode(Mode, oneshot::Sender<Result<serde_json::Value, Error>>),
    StartMode(StartMode, oneshot::Sender<Result<(), Error>>),
    StopMode(StopMode, oneshot::Sender<Result<(), Error>>),
    Blocked(Blocked, oneshot::Sender<Result<serde_json::Value, Error>>),
    Users(Users, oneshot::Sender<Result<serde_json::Value, Error>>),
    Overview(oneshot::Sender<Result<serde_json::Value, Error>>),
    Compatibility(oneshot::Sender<Result<serde_json::Value, Error>>),
    Devices(oneshot::Sender<Result<serde_json::Value, Error>>),
    /// The begin, and the origin of the page that asks, as the request's `Origin` says.
    BeginSignIn(
        BeginSignIn,
        Option<String>,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    FinishSignIn(
        FinishSignIn,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    CompleteSignIn(
        CompleteSignIn,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    SignOut(SignOut, oneshot::Sender<Result<serde_json::Value, Error>>),
    AccountNotices(oneshot::Sender<Result<serde_json::Value, Error>>),
    /// `config.change`, and whether it is asked for an assistant, as the steps below are.
    ConfigChange(Change, bool, oneshot::Sender<Result<(), Error>>),
    /// `config.get`, and whether it is asked for an assistant.
    ConfigGet(
        ConfigGet,
        bool,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    ConfigOverrides(oneshot::Sender<Result<serde_json::Value, Error>>),
    ConfigHistory(
        ConfigHistory,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    ConfigUndo(
        ConfigUndo,
        bool,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    ConfigRevert(
        ConfigRevert,
        bool,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    ConfigRestore(
        ConfigRestore,
        bool,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    ConfigHistoryDelete(
        ConfigHistoryDelete,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    ConfigSchema(
        ConfigSchema,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    Explain(Explain, oneshot::Sender<Result<serde_json::Value, Error>>),
    ExplainRules(
        jukelet_api::rules::Explain,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    RulesLog(
        jukelet_api::rules::Log,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    AuditLog(
        jukelet_api::audit::Log,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    HistoryList(
        jukelet_api::history::List,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    HistoryDelete(jukelet_api::history::Delete, Reply),
    HistoryStatus(
        jukelet_api::history::Status,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    StatisticsListening(
        jukelet_api::history::Listening,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    StatisticsTop(
        jukelet_api::history::Top,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    StatisticsBlocked(
        jukelet_api::history::Blocked,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    StatisticsLimits(
        jukelet_api::history::Limits,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    StatisticsUnused(
        jukelet_api::history::Unused,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    Screen(Screen, oneshot::Sender<Result<serde_json::Value, Error>>),
    NowPlaying(
        NowPlaying,
        oneshot::Sender<Result<serde_json::Value, Error>>,
    ),
    /// An operation the node performs by its name, with its input as JSON: the commands that change the configuration
    /// one thing at a time and the queries of screens they need ([`BY_NAME`]), and whether it is asked for an
    /// assistant over MCP ([`Node::operate_as`]).
    Operate(Kind, String, String, bool, Reply),
    /// An operation of the setup or of the users.
    User(UserCall),
    /// The image of a tile, by its hash.
    Tile(String, oneshot::Sender<Option<Vec<u8>>>),
    /// The current state of topics, and the position it is the state at.
    Snapshot(Vec<Topic>, oneshot::Sender<(u64, Vec<Event>)>),
}

/// An operation of the setup of a node without users or of its users, with the place for its answer.
enum UserCall {
    SetupStatus(Reply),
    ShowSetupCode(Reply),
    FinishSetup(FinishSetup, Reply),
    List(Reply),
    Create(CreateUser, Reply),
    Remove(RemoveUser, Reply),
    SetRole(SetRole, Reply),
    SetPassword(SetPassword, Reply),
    MakeToken(MakeToken, Reply),
    ListTokens(Reply),
    RevokeToken(RevokeToken, Reply),
}

/// The place for an answer in the API's JSON.
type Reply = oneshot::Sender<Result<serde_json::Value, Error>>;

#[derive(Clone)]
struct Api {
    node: mpsc::Sender<Ask>,
    changes: broadcast::Sender<Message>,
    /// The plugin call the node is in, to name one that holds it.
    watch: Watch,
    access: Arc<Access>,
    /// The calls made with a token that wait for a person (F-MCP-7).
    confirmations: Arc<confirmations::Confirmations>,
    /// The listens of MCP open over HTTP, by the token they were opened with.
    listens: mcp::Listens,
}

/// Where and how the server listens.
#[derive(Debug, Clone)]
pub struct Listen {
    /// The address of the API: a loopback address for this machine only, or an address of the local network.
    /// `[::]` is every interface of both families, and `0.0.0.0` every IPv4 one. Port 0 asks the system for a free
    /// port.
    pub address: SocketAddr,
    /// Where the pages of the WebUI come from.
    pub pages: Pages,
    /// An address on the local network at which local files the node hands to outputs are served too, as
    /// [`Server::start_with_media`] says.
    pub media: Option<SocketAddr>,
    /// An address on the local network at which incoming webhooks are taken, as [`Server::start_listening`] says.
    pub hooks: Option<SocketAddr>,
    /// How a program of this machine that does not sign in is taken.
    pub local: Local,
    /// The clock by which failed sign-ins are counted and sessions age: the system's, unless a test holds one.
    pub clock: AccessClock,
}

impl Listen {
    /// The API at `address`, without pages, media, webhooks, and with this machine trusted.
    pub fn at(address: SocketAddr) -> Self {
        Self {
            address,
            pages: Pages::None,
            media: None,
            hooks: None,
            local: Local::Trusted,
            clock: AccessClock::system(),
        }
    }
}

/// A running server with its node.
pub struct Server {
    address: SocketAddr,
    /// Where the media listener on the local network is named to outputs, if there is one.
    media: Option<SocketAddr>,
    /// Where the listener of incoming webhooks listens, if there is one.
    hooks: Option<SocketAddr>,
    stop: Option<oneshot::Sender<()>>,
    threads: Vec<JoinHandle<()>>,
}

impl Server {
    /// Starts a node on a thread of its own and serves its API at `address`, as [`Listen::address`] says. Port 0 asks
    /// the system for a free port; [`address`](Self::address) says which it gave.
    ///
    /// `start` runs on the node's thread and returns the node with what to do on every tick. It is a function
    /// because a node and its plugins live on one thread and cannot be handed to another. It is given the
    /// address under which this server serves local files, for [`Node::start`].
    pub fn start(
        address: SocketAddr,
        start: impl FnOnce(&str) -> Result<(Node, Tick), Vec<String>> + Send + 'static,
    ) -> Result<Self, Vec<String>> {
        Self::start_with_pages(address, Pages::None, start)
    }

    /// As [`start`](Self::start), and serves the WebUI from `pages`.
    pub fn start_with_pages(
        address: SocketAddr,
        pages: Pages,
        start: impl FnOnce(&str) -> Result<(Node, Tick), Vec<String>> + Send + 'static,
    ) -> Result<Self, Vec<String>> {
        Self::start_with_media(address, pages, None, start)
    }

    /// As [`start_with_pages`](Self::start_with_pages), and serves local files that the node hands to outputs at
    /// `media` too, an address on the local network: `GET /media/{name}` only. The node is then given that address
    /// for the files it hands over, so that a speaker on the network can fetch them. An address of every IPv4 interface
    /// (`0.0.0.0`) is named to outputs by the first private IPv4 address of an interface that is up and running, or by
    /// the address on the route to the network if that is local, found each time a file is handed out: the server
    /// starts on a machine whose network has not given it an address yet, and a file handed out after the address
    /// changed carries the new one. `[::]` is refused, as a listener of every IPv6 interface may not take IPv4.
    pub fn start_with_media(
        address: SocketAddr,
        pages: Pages,
        media: Option<SocketAddr>,
        start: impl FnOnce(&str) -> Result<(Node, Tick), Vec<String>> + Send + 'static,
    ) -> Result<Self, Vec<String>> {
        Self::start_listening(address, pages, media, None, start)
    }

    /// As [`start_with_media`](Self::start_with_media), and takes incoming webhooks at `hooks` too, an address on the
    /// local network: `POST /hooks/{token}` only, from senders on the local network, as D45 says (F-ACT-4). A token
    /// of the node's identity data sets off the rules of its webhook and is answered 204; any other is answered 404.
    pub fn start_listening(
        address: SocketAddr,
        pages: Pages,
        media: Option<SocketAddr>,
        hooks: Option<SocketAddr>,
        start: impl FnOnce(&str) -> Result<(Node, Tick), Vec<String>> + Send + 'static,
    ) -> Result<Self, Vec<String>> {
        let listen = Listen {
            address,
            pages,
            media,
            hooks,
            ..Listen::at(address)
        };
        Self::start_with(listen, start)
    }

    /// As [`start_listening`](Self::start_listening), as `listen` says.
    pub fn start_with(
        listen: Listen,
        start: impl FnOnce(&str) -> Result<(Node, Tick), Vec<String>> + Send + 'static,
    ) -> Result<Self, Vec<String>> {
        let Listen {
            address,
            pages,
            media,
            hooks,
            local,
            clock,
        } = listen;
        let listener = bind(address)
            .and_then(|listener| listener.set_nonblocking(true).map(|()| listener))
            .map_err(|error| vec![format!("cannot listen on {address}: {error}")])?;
        let address = listener
            .local_addr()
            .map_err(|error| vec![error.to_string()])?;
        let media = match media {
            None => None,
            Some(wanted) if wanted.ip().is_unspecified() && wanted.is_ipv6() => {
                return Err(vec![format!(
                    "cannot listen for media on {wanted}: name 0.0.0.0 for every interface, or an address of its own"
                )]);
            }
            Some(wanted) => {
                let listener = std::net::TcpListener::bind(wanted)
                    .and_then(|listener| listener.set_nonblocking(true).map(|()| listener))
                    .map_err(|error| {
                        vec![format!("cannot listen for media on {wanted}: {error}")]
                    })?;
                let bound = listener
                    .local_addr()
                    .map_err(|error| vec![error.to_string()])?;
                // A listener of every interface is named when the node hands a file out, by the address the machine
                // has then: a node started before the network gave it one starts all the same.
                Some((listener, bound))
            }
        };
        let hooks = match hooks {
            None => None,
            Some(wanted) => {
                let listener = std::net::TcpListener::bind(wanted)
                    .and_then(|listener| listener.set_nonblocking(true).map(|()| listener))
                    .map_err(|error| {
                        vec![format!("cannot listen for webhooks on {wanted}: {error}")]
                    })?;
                let bound = listener
                    .local_addr()
                    .map_err(|error| vec![error.to_string()])?;
                // Named as the media listener is, when it is asked for, so that what the program says is an address
                // a sender can call.
                Some((listener, bound))
            }
        };
        let hooks_address = hooks.as_ref().map(|(_, named)| *named);
        let media_address = media.as_ref().map(|(_, named)| *named);
        // Without a listener of their own, files are fetched from the API, at an address of this machine: only
        // outputs on this machine fetch them, as only they reach that address and the API asks the others to sign in.
        let media_base = match &media {
            Some((_, named)) => format!("http://{named}/media"),
            None if address.ip().is_unspecified() => {
                format!("http://127.0.0.1:{}/media", address.port())
            }
            None => format!("http://{address}/media"),
        };

        let (asks, inbox) = mpsc::channel::<Ask>();
        let (changes, _) = broadcast::channel::<Message>(256);
        let (started, starting) = mpsc::channel::<Result<KeptUsers, Vec<String>>>();
        let outbox = changes.clone();
        let watch = Watch::default();
        let ended = Arc::new(AtomicBool::new(false));
        let watchdog = watch::watchdog(watch.clone(), ended.clone());
        let watched = watch.clone();
        let told = clock.clone();
        let node = std::thread::spawn(move || {
            // The watchdog ends with the node, also with one that panicked.
            let _ending = Ending(ended);
            watched.watch_this_thread();
            match start(&media_base) {
                Ok((node, tick)) => {
                    let _ = started.send(Ok(node.users()));
                    run(node, tick, &inbox, &outbox, &told);
                }
                Err(problems) => drop(started.send(Err(problems))),
            };
        });
        let users = starting
            .recv()
            .unwrap_or_else(|_| Err(vec!["the node stopped while it was starting".into()]))?;

        let (stop, stopped) = oneshot::channel::<()>();
        let api = Api {
            node: asks,
            changes,
            watch,
            access: Arc::new(Access::new(
                users,
                address.port(),
                local,
                Network::system(),
                clock,
            )),
            confirmations: Arc::default(),
            listens: mcp::Listens::default(),
        };
        // Who may reach the API depends on the networks of the machine's interfaces: the owner sees them in the log.
        if !address.ip().is_loopback() {
            let networks = api.access.network.local();
            let _ = api.node.send(Ask::Note(match networks.is_empty() {
                true => "the API answers this machine and its links only: no other network is taken as local".into(),
                false => format!(
                    "the API answers this machine, its links and these networks, taken as local: {}",
                    networks.join(", ")
                ),
            }));
        }
        let server = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("a runtime can be built");
            runtime.block_on(async move {
                let listener =
                    tokio::net::TcpListener::from_std(listener).expect("the listener is ready");
                let (ending, ended) = tokio::sync::watch::channel(false);
                let until = |mut ended: tokio::sync::watch::Receiver<bool>| async move {
                    let _ = ended.wait_for(|ended| *ended).await;
                };
                let media_api = api.clone();
                let sweep_api = api.clone();
                let sweep_ended = ended.clone();
                let hooks_api = api.clone();
                let hooks_ended = ended.clone();
                let api_service =
                    router(api, pages).into_make_service_with_connect_info::<SocketAddr>();
                let api_serving =
                    axum::serve(listener, api_service).with_graceful_shutdown(until(ended.clone()));
                // The same for the API's own `/media` and its streams to clients: a moment, then cut.
                let grace = ended.clone();
                let api_server = async move {
                    tokio::select! {
                        _ = api_serving => {}
                        () = async {
                            until(grace).await;
                            tokio::time::sleep(MEDIA_GRACE).await;
                        } => {}
                    }
                };
                let media_server = async {
                    if let Some((listener, _)) = media {
                        let listener = tokio::net::TcpListener::from_std(listener)
                            .expect("the listener is ready");
                        let service = media_router(media_api)
                            .into_make_service_with_connect_info::<SocketAddr>();
                        let serving = axum::serve(listener, service)
                            .with_graceful_shutdown(until(ended.clone()));
                        // A speaker that holds a download open, paused, must not keep the node from ending: the
                        // listener stops taking new ones at once, and those open are cut a moment later.
                        tokio::select! {
                            _ = serving => {}
                            () = async {
                                until(ended).await;
                                tokio::time::sleep(MEDIA_GRACE).await;
                            } => {}
                        }
                    }
                };
                let hooks_server = async move {
                    if let Some((listener, _)) = hooks {
                        let listener = tokio::net::TcpListener::from_std(listener)
                            .expect("the listener is ready");
                        let service = hooks_router(hooks_api)
                            .into_make_service_with_connect_info::<SocketAddr>();
                        let _ = axum::serve(listener, service)
                            .with_graceful_shutdown(until(hooks_ended))
                            .await;
                    }
                };
                let stop_api = sweep_api.clone();
                let stop = async {
                    let _ = stopped.await;
                    confirmations::stopping(&stop_api);
                    let _ = ending.send(true);
                };
                // What waits for a person ends when its time is up, also while nobody asks.
                let sweeper = async move {
                    tokio::select! {
                        () = until(sweep_ended) => {}
                        () = confirmations::sweep(sweep_api) => {}
                    }
                };
                let _ = tokio::join!(api_server, media_server, hooks_server, stop, sweeper);
            });
        });
        Ok(Self {
            address,
            media: media_address,
            hooks: hooks_address,
            stop: Some(stop),
            threads: vec![server, node, watchdog],
        })
    }

    /// Where the server listens.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Where a program of this machine reaches the API: a loopback address for a server of every interface.
    pub fn local_address(&self) -> SocketAddr {
        match self.address.ip().is_unspecified() {
            true => SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, self.address.port())),
            false => self.address,
        }
    }

    /// Where others of the local network reach the API, if they do: the address it listens at, or for an address of
    /// every interface this machine's address on its local network as it is now, as for media; nothing for a loopback
    /// address.
    pub fn network_address(&self) -> Option<SocketAddr> {
        (!self.address.ip().is_loopback()).then(|| named_now(self.address))
    }

    /// Where outputs on the local network fetch the files the node hands them, if the server listens there too: the
    /// address it listens at, or for an address of every interface this machine's address on its local network as it
    /// is now, which the node finds again for each file it hands out; the unspecified address while there is none.
    pub fn media_address(&self) -> Option<SocketAddr> {
        self.media.map(named_now)
    }

    /// Where the listener of incoming webhooks is called, if the server has one: the address it listens at, or for an
    /// address of every interface this machine's address on its local network as it is now, as for media.
    pub fn hooks_address(&self) -> Option<SocketAddr> {
        self.hooks.map(named_now)
    }

    /// Stops the server and the node and waits for both.
    pub fn stop(mut self) {
        self.shut_down();
    }

    fn shut_down(&mut self) {
        // Stopping the server drops the last sender of requests, which ends the node's loop.
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shut_down();
    }
}

/// Says, as it is dropped, that the node's thread ended.
struct Ending(Arc<AtomicBool>);

impl Drop for Ending {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// The node's loop: answer what is asked, let time pass, and publish what changed.
fn run(
    mut node: Node,
    mut tick: Tick,
    inbox: &mpsc::Receiver<Ask>,
    outbox: &broadcast::Sender<Message>,
    clock: &AccessClock,
) {
    // The changes of the start are the state a first subscription gets as its snapshot.
    node.take_changes();
    let mut position = 0;
    let mut before = Instant::now();
    loop {
        match inbox.recv_timeout(TICK) {
            Ok(Ask::By(caller, call)) => perform(&mut node, &caller, *call, position),
            Ok(Ask::Media(name, answer)) => drop(answer.send(node.media(&name).cloned())),
            Ok(Ask::Webhook(token, answer)) => drop(answer.send(node.call_webhook(&token))),
            Ok(Ask::TokenUsed(caller, operation)) => node.token_used(&caller, &operation),
            Ok(Ask::Audit(caller, what, answer)) => {
                let written = match caller {
                    Some(caller) => node.audit(&caller, what),
                    None => node.audit_by(jukelet_api::audit::Who::Local, what, true),
                };
                let _ = answer.send(written.is_some());
            }
            Ok(Ask::Note(line)) => node.note(line),
            Ok(Ask::Detail(line)) => node.note_detail(line),
            Ok(Ask::SetupNeeded(answer)) => drop(answer.send(node.needs_setup())),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            // The server stopped: where every session is in its item is kept before the node ends (ADR 0012). The
            // tick runs once more, so that what the stop logged is printed as every other line of the node is.
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                node.shut_down();
                tick(&mut node);
                return;
            }
        }
        // The node's time is this loop's: what the node does after a while, it does when it is told here.
        let now = Instant::now();
        node.advance(now - before);
        before = now;
        // Tokens are judged by the node's time, which the guard does not read from the node's thread.
        clock.tell(node.token_time());
        tick(&mut node);
        node.pump();
        // The core's events are for the tests and, later, the journal; nothing reads them here, and a list
        // that only grows would be a leak in a program that runs for months.
        node.take_events();
        for event in node.take_changes() {
            position += 1;
            // Nobody listening is not an error.
            let _ = outbox.send(Message { position, event });
        }
    }
}

/// Answers an operation of the API as `caller` asked for it. `position` is that of the last change published.
fn perform(node: &mut Node, caller: &Caller, call: Call, position: u64) {
    match call {
        Call::Press(press, answer) => drop(answer.send(node.press(caller, &press))),
        Call::Target(operation, arguments, answer) => {
            drop(answer.send(Ok(node.target(caller, &operation, &arguments))))
        }
        Call::TokenEnds(make, answer) => drop(answer.send(Ok(node.token_ends(caller, &make)))),
        Call::Stop(stop, answer) => drop(answer.send(node.stop(caller, &stop))),
        Call::SetVolume(set, answer) => drop(answer.send(node.set_output_volume(caller, &set))),
        Call::Play(play, answer) => drop(answer.send(node.play_item(caller, &play))),
        Call::Pause(pause, answer) => drop(answer.send(node.pause_playback(caller, &pause))),
        Call::Resume(resume, answer) => drop(answer.send(node.resume_playback(caller, &resume))),
        Call::Next(next, answer) => drop(answer.send(node.next_entry(caller, &next))),
        Call::Previous(previous, answer) => {
            drop(answer.send(node.previous_entry(caller, &previous)))
        }
        Call::RunScene(run, answer) => drop(answer.send(node.run_scene(caller, &run))),
        Call::Finish(finish, answer) => drop(answer.send(node.finish_progress(caller, &finish))),
        Call::SetFavourite(set, answer) => drop(answer.send(node.set_favourite(caller, &set))),
        Call::ResetCounter(reset, answer) => drop(answer.send(node.reset_counter(caller, &reset))),
        Call::RestartPlugin(restart, answer) => {
            drop(answer.send(node.restart_plugin(caller, &restart)))
        }
        Call::ClearStateReplaced(answer) => drop(answer.send(node.clear_state_replaced(caller))),
        Call::Favourites(query, answer) => {
            drop(answer.send(node.favourites(caller, &query).map(json)))
        }
        Call::Search(query, answer) => drop(answer.send(node.search(caller, &query).map(json))),
        Call::ListTree(query, answer) => {
            drop(answer.send(node.list_tree(caller, &query).map(json)))
        }
        Call::StepBack(step, answer) => drop(answer.send(node.step_back_series(caller, &step))),
        Call::Restart(restart, answer) => drop(answer.send(node.restart_series(caller, &restart))),
        Call::Refresh(refresh, answer) => drop(answer.send(node.refresh_series(caller, &refresh))),
        Call::Entries(query, answer) => {
            drop(answer.send(node.series_entries(caller, &query).map(json)))
        }
        Call::SwitchProfile(switch, answer) => {
            drop(answer.send(node.switch_profile(caller, &switch)))
        }
        Call::Profile(query, answer) => {
            drop(answer.send(node.station_profile(caller, &query).map(json)))
        }
        Call::Mode(query, answer) => drop(answer.send(node.station_mode(caller, &query).map(json))),
        Call::StartMode(start, answer) => drop(answer.send(node.start_mode(caller, &start))),
        Call::StopMode(stop, answer) => drop(answer.send(node.stop_mode(caller, &stop))),
        Call::Blocked(query, answer) => {
            drop(answer.send(node.station_blocked(caller, &query).map(json)))
        }
        Call::Users(query, answer) => {
            drop(answer.send(node.screen_users(caller, &query).map(json)))
        }
        Call::Overview(answer) => drop(answer.send(node.overview(caller).map(json))),
        Call::Compatibility(answer) => drop(answer.send(node.compatibility(caller).map(json))),
        Call::Devices(answer) => drop(answer.send(node.devices(caller).map(json))),
        Call::BeginSignIn(begin, page, answer) => drop(
            answer.send(
                node.begin_sign_in_from(caller, &begin, page.as_deref())
                    .map(json),
            ),
        ),
        Call::SignOut(out, answer) => drop(answer.send(node.sign_out(caller, &out).map(json))),
        Call::FinishSignIn(finish, answer) => {
            drop(answer.send(node.finish_sign_in(caller, &finish).map(json)))
        }
        Call::CompleteSignIn(complete, answer) => {
            drop(answer.send(node.complete_sign_in(caller, &complete).map(json)))
        }
        Call::AccountNotices(answer) => drop(answer.send(node.account_notices(caller).map(json))),
        Call::ConfigChange(change, assistant, answer) => {
            drop(answer.send(
                node.as_assistant(assistant, |node| node.change_configuration(caller, &change)),
            ))
        }
        Call::ConfigGet(query, assistant, answer) => {
            drop(answer.send(node.config_get_as(caller, &query, assistant).map(json)))
        }
        Call::ConfigOverrides(answer) => drop(answer.send(node.overrides(caller).map(json))),
        Call::ConfigHistory(query, answer) => {
            drop(answer.send(node.config_history(caller, &query).map(json)))
        }
        Call::ConfigUndo(undo, assistant, answer) => drop(
            answer.send(
                node.as_assistant(assistant, |node| node.config_undo(caller, &undo))
                    .map(json),
            ),
        ),
        Call::ConfigRevert(revert, assistant, answer) => drop(
            answer.send(
                node.as_assistant(assistant, |node| node.config_revert(caller, &revert))
                    .map(json),
            ),
        ),
        Call::ConfigRestore(restore, assistant, answer) => drop(
            answer.send(
                node.as_assistant(assistant, |node| node.config_restore(caller, &restore))
                    .map(json),
            ),
        ),
        Call::ConfigHistoryDelete(delete, answer) => {
            drop(answer.send(node.config_history_delete(caller, &delete).map(json)))
        }
        Call::ConfigSchema(query, answer) => drop(answer.send(node.config_schema(caller, &query))),
        Call::Explain(query, answer) => drop(answer.send(node.explain(caller, &query).map(json))),
        Call::ExplainRules(query, answer) => {
            drop(answer.send(node.explain_rules(caller, &query).map(json)))
        }
        Call::RulesLog(query, answer) => {
            drop(answer.send(node.rules_log(caller, &query).map(json)))
        }
        Call::AuditLog(query, answer) => {
            drop(answer.send(node.audit_log(caller, &query).map(json)))
        }
        Call::HistoryList(query, answer) => {
            drop(answer.send(node.history_list(caller, &query).map(json)))
        }
        Call::HistoryDelete(delete, answer) => {
            drop(answer.send(node.history_delete(caller, &delete).map(json)))
        }
        Call::HistoryStatus(query, answer) => {
            drop(answer.send(node.history_status(caller, &query).map(json)))
        }
        Call::StatisticsListening(query, answer) => {
            drop(answer.send(node.statistics_listening(caller, &query).map(json)))
        }
        Call::StatisticsTop(query, answer) => {
            drop(answer.send(node.statistics_top(caller, &query).map(json)))
        }
        Call::StatisticsBlocked(query, answer) => {
            drop(answer.send(node.statistics_blocked(caller, &query).map(json)))
        }
        Call::StatisticsLimits(query, answer) => {
            drop(answer.send(node.statistics_limits(caller, &query).map(json)))
        }
        Call::StatisticsUnused(query, answer) => {
            drop(answer.send(node.statistics_unused(caller, &query).map(json)))
        }
        Call::Screen(query, answer) => drop(answer.send(node.screen(caller, &query).map(json))),
        Call::Operate(kind, name, input, assistant, answer) => {
            drop(answer.send(node.operate_as(caller, kind, &name, &input, assistant)))
        }
        Call::NowPlaying(query, answer) => {
            drop(answer.send(node.now_playing(caller, &query).map(json)))
        }
        Call::User(call) => perform_user(node, caller, call),
        Call::Tile(hash, answer) => drop(answer.send(node.tile(caller, &hash))),
        Call::Snapshot(topics, answer) => {
            let state = topics.iter().filter_map(|topic| match topic {
                Topic::Surface { surface } => {
                    let screen = node
                        .screen(
                            caller,
                            &Screen {
                                surface: surface.clone(),
                            },
                        )
                        .ok()?;
                    Some(Event::SurfaceChanged {
                        surface: surface.clone(),
                        screen,
                    })
                }
                Topic::Playback { output } => {
                    let playing = node
                        .now_playing(
                            caller,
                            &NowPlaying {
                                output: output.clone(),
                            },
                        )
                        .ok()?;
                    Some(Event::PlaybackChanged { playing })
                }
                Topic::Station { station } => {
                    let profiles = node
                        .station_profile(
                            caller,
                            &Profile {
                                station: station.clone(),
                            },
                        )
                        .ok()?;
                    Some(Event::ProfileChanged { profiles })
                }
                Topic::Mode { station } => {
                    let modes = node
                        .station_mode(
                            caller,
                            &Mode {
                                station: station.clone(),
                            },
                        )
                        .ok()?;
                    Some(Event::ModeChanged { modes })
                }
            });
            drop(answer.send((position, state.collect())));
        }
    }
}

/// Answers an operation of the setup or of the users as `caller` asked for it.
fn perform_user(node: &mut Node, caller: &Caller, call: UserCall) {
    let (answer, answered) = match call {
        UserCall::SetupStatus(answer) => (answer, node.setup_status(caller).map(json)),
        UserCall::ShowSetupCode(answer) => (answer, node.show_setup_code(caller).map(json)),
        UserCall::FinishSetup(finish, answer) => {
            (answer, node.finish_setup(caller, &finish).map(json))
        }
        UserCall::List(answer) => (answer, node.list_users(caller).map(json)),
        UserCall::Create(create, answer) => (answer, node.create_user(caller, &create).map(json)),
        UserCall::Remove(remove, answer) => (answer, node.remove_user(caller, &remove).map(json)),
        UserCall::SetRole(set, answer) => (answer, node.set_user_role(caller, &set).map(json)),
        UserCall::SetPassword(set, answer) => {
            (answer, node.set_user_password(caller, &set).map(json))
        }
        UserCall::MakeToken(make, answer) => (answer, node.make_token(caller, &make).map(json)),
        UserCall::ListTokens(answer) => (answer, node.list_tokens(caller).map(json)),
        UserCall::RevokeToken(revoke, answer) => {
            (answer, node.revoke_token(caller, &revoke).map(json))
        }
    };
    drop(answer.send(answered));
}

fn json(value: impl Serialize) -> serde_json::Value {
    serde_json::to_value(value).expect("the types of the API are plain data")
}

/// Opens the listener of the API at `address`. `[::]` takes both families where the system can, and every IPv4
/// interface where it has no IPv6; any other failure, as a port in use, is answered as it is.
fn bind(address: SocketAddr) -> std::io::Result<std::net::TcpListener> {
    use socket2::{Domain, Protocol, Socket, Type};
    if !(address.is_ipv6() && address.ip().is_unspecified()) {
        return std::net::TcpListener::bind(address);
    }
    let both = (|| {
        let socket = Socket::new(Domain::IPV6, Type::STREAM, Some(Protocol::TCP))?;
        socket.set_only_v6(false)?;
        // As the standard library does on Unix: a node started again at once takes its port again.
        #[cfg(unix)]
        socket.set_reuse_address(true)?;
        socket.bind(&address.into())?;
        socket.listen(1024)?;
        Ok::<_, std::io::Error>(std::net::TcpListener::from(socket))
    })();
    both.or_else(|error| match no_ipv6(&error) {
        true => std::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, address.port())),
        false => Err(error),
    })
}

/// Whether `error`, of opening a socket of IPv6, says that the system has no IPv6: no such family
/// (`EAFNOSUPPORT`), or no such address (`EADDRNOTAVAIL`, as where IPv6 is turned off).
fn no_ipv6(error: &std::io::Error) -> bool {
    #[cfg(unix)]
    let no_family = error.raw_os_error() == Some(nix::errno::Errno::EAFNOSUPPORT as i32);
    #[cfg(not(unix))]
    let no_family = false;
    no_family || error.kind() == std::io::ErrorKind::AddrNotAvailable
}

fn router(api: Api, pages: Pages) -> Router {
    let base = format!("/api/v{VERSION}");
    Router::new()
        .route(&format!("{base}/commands/{{name}}"), post(command))
        .route(&format!("{base}/queries/{{name}}"), get(query))
        .route(&format!("{base}/tiles/{{hash}}"), get(tile))
        .route(&format!("{base}/stream"), get(stream))
        .route("/media/{name}", get(api_media))
        .route(
            mcp::PATH,
            post(mcp::post)
                .get(mcp::not_allowed)
                .delete(mcp::not_allowed),
        )
        .fallback(move |uri: Uri, headers: HeaderMap| page(pages.clone(), uri, headers))
        .layer(middleware::from_fn_with_state(api.clone(), access::guard))
        .with_state(api)
}

/// The refusal of what only a caller gets, to nobody.
fn needs_a_caller(caller: &Caller, what: &str) -> Option<Response> {
    caller
        .is_anonymous()
        .then(|| respond(&crate::permissions::not_signed_in(what)))
}

/// Whether `caller` may call the operation `name` of the kind `kind`, as far as its permission says before the call is
/// read; nothing for a name the API does not have, which is answered as it is.
async fn permitted(api: &Api, caller: &Caller, name: &str, kind: Kind) -> Option<Response> {
    (refusal(api, caller, name, kind).await).map(|error| respond(&error))
}

/// Why `caller` may not call the operation `name` of the kind `kind`, as [`permitted`] answers it.
async fn refusal(api: &Api, caller: &Caller, name: &str, kind: Kind) -> Option<Error> {
    let (_, permission) = crate::permissions::of(name).filter(|(found, _)| *found == kind)?;
    // The setup of a node is open to anyone while it waits for its first administrator, which the node is asked; any
    // other caller may call it whether or not it waits.
    let setup_needed = match permission == jukelet_api::Permission::Setup && caller.is_anonymous() {
        true => match sessions::setup_needed(api).await {
            Ok(needed) => Some(needed),
            Err(error) => return Some(error),
        },
        false => None,
    };
    crate::permissions::permit(caller, name, permission, setup_needed).err()
}

/// How long open downloads of media may go on when the server stops.
const MEDIA_GRACE: Duration = Duration::from_secs(2);

/// The router of the listener on the local network: local files and streams the node handed to outputs, and nothing
/// else, to clients of the local network only (threat model 4.10).
fn media_router(api: Api) -> Router {
    Router::new()
        .route("/media/{name}", get(media))
        .layer(middleware::from_fn(local_only))
        .with_state(api)
}

/// The router of the listener of incoming webhooks on the local network: `POST /hooks/{token}` and nothing else, to
/// senders on the local network only (D45).
fn hooks_router(api: Api) -> Router {
    Router::new()
        .route("/hooks/{token}", axum::routing::post(webhook))
        .layer(middleware::from_fn(local_only))
        .with_state(api)
}

/// A webhook called: 204 for the token of a webhook, whose rules fire; 404 for any other, as for a path not served.
/// The body of the request is not read.
async fn webhook(State(api): State<Api>, Path(token): Path<String>) -> Response {
    match ask(&api, |reply| Ask::Webhook(token, reply)).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        // As a path the listener does not serve: nothing tells a wrong token from a wrong path.
        Ok(false) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => respond(&error),
    }
}

/// Refuses a request whose sender is not on this machine or on a local network: a loopback, private or link-local
/// address. A sender from the internet is refused as long as its address reaches the node; a router that rewrites the
/// address of a forwarded port, or a proxy on this machine, makes it look local (threat model 4.10).
async fn local_only(
    axum::extract::ConnectInfo(from): axum::extract::ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    if is_local(from.ip()) {
        return next.run(request).await;
    }
    failure(
        ErrorKind::Permission,
        "not-local",
        "this listener serves the local network only",
    )
}

/// Whether an address is of this machine or of a local network.
fn is_local(address: std::net::IpAddr) -> bool {
    match address {
        std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        std::net::IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_local(std::net::IpAddr::V4(v4)),
            None => {
                let first = v6.segments()[0];
                // Loopback, unique local (fc00::/7) and link-local (fe80::/10).
                v6.is_loopback() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80
            }
        },
    }
}

/// A listener's address as a sender calls it: for an address of every interface, this machine's address on its local
/// network as it is now, or the unspecified address while there is none.
fn named_now(listening: SocketAddr) -> SocketAddr {
    match listening.ip().is_unspecified() {
        false => listening,
        true => address_on_the_network().map_or(listening, |address| {
            SocketAddr::new(address, listening.port())
        }),
    }
}

/// This machine's address on its local network: a private IPv4 address of an interface that is up, the first by the
/// system's order; or else its address on its route to the network, if that is a local one. A route through a VPN
/// gives an address the speakers cannot reach, which is why the interfaces are asked first. No packet is sent.
pub(crate) fn address_on_the_network() -> Option<std::net::IpAddr> {
    #[cfg(unix)]
    {
        use nix::net::if_::InterfaceFlags;
        if let Ok(interfaces) = nix::ifaddrs::getifaddrs() {
            for interface in interfaces {
                // Up and running: an interface without a carrier, as an unplugged cable or a bridge without members,
                // names an address nobody reaches.
                let up = interface.flags.contains(InterfaceFlags::IFF_UP)
                    && interface.flags.contains(InterfaceFlags::IFF_RUNNING)
                    && !interface.flags.contains(InterfaceFlags::IFF_LOOPBACK);
                let address = (interface.address.as_ref())
                    .and_then(|address| address.as_sockaddr_in())
                    .map(|address| address.ip());
                if let Some(address) = address.filter(|address| up && address.is_private()) {
                    return Some(std::net::IpAddr::V4(address));
                }
            }
        }
    }
    let socket = std::net::UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    // An address of the documentation range: it is routed as any other far address, and never reached.
    socket.connect(("203.0.113.1", 9)).ok()?;
    let address = socket.local_addr().ok()?.ip();
    (is_local(address) && !address.is_loopback()).then_some(address)
}

/// The most bytes the body of a command has.
const BODY_MOST: usize = 2 * 1024 * 1024;

/// The most bytes the body of a command of signing in, of the setup, on users or on tokens has: a name and a password or
/// two, or a token's name, scopes and profiles.
const SMALL_BODY_MOST: usize = 4 * 1024;

/// The most bytes the body of the command `name` has.
fn body_most(name: &str) -> usize {
    match name.split_once('.') {
        Some(("session" | "setup" | "user" | "token", _)) => SMALL_BODY_MOST,
        _ => BODY_MOST,
    }
}

async fn command(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Extension(asked): Extension<Asked>,
    Path(name): Path<String>,
    body: axum::body::Body,
) -> Response {
    // A command called with a token is counted for the audit trail before it is checked and read, whatever then becomes
    // of it, so that the trail shows what a token tried as well as what it did. The node has the count before the
    // command, which goes the same way.
    let known = crate::permissions::of(&name).is_some_and(|(kind, _)| kind == Kind::Command);
    if caller.token().is_some() && known {
        let _ = (api.node).send(Ask::TokenUsed(Box::new(caller.clone()), name.clone()));
    }
    run_command(&api, &caller, &asked, &name, body).await
}

/// Answers the command `name` as `caller` asked for it with `body`, as its route does but for the count of a token's
/// use: for the route itself, and for a call a person approved, which was counted when the token sent it.
///
/// A command called with a token that a person confirms first, as the command says or as the node finds once it has
/// read it, is not made: it is kept for a person to approve (`confirmations::hold`), and the token is answered that it
/// waits. What the node finds is a refusal it makes before any of the command runs, so that a command kept did nothing.
async fn run_command(
    api: &Api,
    caller: &Caller,
    asked: &Asked,
    name: &str,
    body: axum::body::Body,
) -> Response {
    let holds = caller.token().is_some() && !caller.confirmed();
    let most = body_most(name);
    if let Some(refused) = refusal(api, caller, name, Kind::Command).await {
        if !(holds && confirmations::waits(&refused)) {
            return respond(&refused);
        }
        // The body of a call kept for a person is read only so far as such a call is kept.
        let Ok(body) = axum::body::to_bytes(body, most.min(confirmation::BODY_MOST)).await else {
            return confirmations::too_large();
        };
        // A dry run of a command of the configuration changes nothing, so it is answered and waits for no one; the
        // node checks it as it checks the command, short of a person's confirmation.
        if BY_NAME.contains(&name) && dry_run(&body) {
            return perform_command(api, caller, asked, name, &body).await;
        }
        return confirmations::hold(api, caller, asked, name, &body).await;
    }
    // The body is read once the caller may call the command, and no further than it may be long.
    let Ok(body) = axum::body::to_bytes(body, most).await else {
        return failure(
            ErrorKind::Validation,
            "too-large",
            &format!(
                "the body of `{name}` is read up to {most} bytes, and this one was not read whole"
            ),
        );
    };
    let response = perform_command(api, caller, asked, name, &body).await;
    if !holds || response.status() != StatusCode::FORBIDDEN {
        return response;
    }
    // A refusal is an error of the API, small and whole in memory.
    let (parts, answer) = response.into_parts();
    let answer = axum::body::to_bytes(answer, usize::MAX)
        .await
        .unwrap_or_default();
    match serde_json::from_slice::<Error>(&answer) {
        Ok(refused) if confirmations::waits(&refused) => {
            if body.len() > confirmation::BODY_MOST {
                return confirmations::too_large();
            }
            confirmations::hold(api, caller, asked, name, &body).await
        }
        _ => Response::from_parts(parts, axum::body::Body::from(answer)),
    }
}

/// Makes the command `name` with its whole body, as `caller` asked for it, once the caller may call it.
async fn perform_command(
    api: &Api,
    caller: &Caller,
    asked: &Asked,
    name: &str,
    body: &axum::body::Bytes,
) -> Response {
    let caller = caller.clone();
    match name {
        confirmation::Approve::NAME => {
            match serde_json::from_slice::<confirmation::Approve>(body) {
                Ok(approve) => confirmations::approve(api, &caller, asked, &approve.id).await,
                Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
            }
        }
        confirmation::Deny::NAME => match serde_json::from_slice::<confirmation::Deny>(body) {
            Ok(deny) => confirmations::deny(api, &caller, &deny.id).await,
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        SessionSignIn::NAME => sessions::sign_in(api, asked, body).await,
        SessionSignOut::NAME => match serde_json::from_slice::<SessionSignOut>(body) {
            Ok(SessionSignOut {}) => sessions::sign_out(api, asked).await,
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        Press::NAME => match serde_json::from_slice::<Press>(body) {
            Ok(press) => answer(api, caller, |reply| Call::Press(press, reply))
                .await
                .map(json)
                .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        Change::NAME => match serde_json::from_slice::<Change>(body) {
            Ok(change) => answer(api, caller, |reply| {
                Call::ConfigChange(change, asked.assistant, reply)
            })
            .await
            .map(json)
            .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        ConfigUndo::NAME => match serde_json::from_slice::<ConfigUndo>(body) {
            Ok(command) => answer(api, caller, |reply| {
                Call::ConfigUndo(command, asked.assistant, reply)
            })
            .await
            .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        ConfigRevert::NAME => match serde_json::from_slice::<ConfigRevert>(body) {
            Ok(command) => answer(api, caller, |reply| {
                Call::ConfigRevert(command, asked.assistant, reply)
            })
            .await
            .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        ConfigRestore::NAME => match serde_json::from_slice::<ConfigRestore>(body) {
            Ok(command) => answer(api, caller, |reply| {
                Call::ConfigRestore(command, asked.assistant, reply)
            })
            .await
            .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        ConfigHistoryDelete::NAME => match serde_json::from_slice::<ConfigHistoryDelete>(body) {
            Ok(command) => answer(api, caller, |reply| {
                Call::ConfigHistoryDelete(command, reply)
            })
            .await
            .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        Stop::NAME => match serde_json::from_slice::<Stop>(body) {
            Ok(stop) => answer(api, caller, |reply| Call::Stop(stop, reply))
                .await
                .map(json)
                .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        Play::NAME => match serde_json::from_slice::<Play>(body) {
            Ok(play) => answer(api, caller, |reply| Call::Play(play, reply))
                .await
                .map(json)
                .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        Pause::NAME => match serde_json::from_slice::<Pause>(body) {
            Ok(pause) => answer(api, caller, |reply| Call::Pause(pause, reply))
                .await
                .map(json)
                .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        Resume::NAME => match serde_json::from_slice::<Resume>(body) {
            Ok(resume) => answer(api, caller, |reply| Call::Resume(resume, reply))
                .await
                .map(json)
                .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        NextEntry::NAME => match serde_json::from_slice::<NextEntry>(body) {
            Ok(next) => answer(api, caller, |reply| Call::Next(next, reply))
                .await
                .map(json)
                .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        Previous::NAME => match serde_json::from_slice::<Previous>(body) {
            Ok(previous) => answer(api, caller, |reply| Call::Previous(previous, reply))
                .await
                .map(json)
                .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        SetVolume::NAME => match serde_json::from_slice::<SetVolume>(body) {
            Ok(set) => answer(api, caller, |reply| Call::SetVolume(set, reply))
                .await
                .map(json)
                .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        jukelet_api::rules::RunScene::NAME => {
            match serde_json::from_slice::<jukelet_api::rules::RunScene>(body) {
                Ok(run) => answer(api, caller, |reply| Call::RunScene(run, reply))
                    .await
                    .map(json)
                    .into_response_or_error(),
                Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
            }
        }
        jukelet_api::rules::Reset::NAME => {
            match serde_json::from_slice::<jukelet_api::rules::Reset>(body) {
                Ok(reset) => answer(api, caller, |reply| Call::ResetCounter(reset, reply))
                    .await
                    .map(json)
                    .into_response_or_error(),
                Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
            }
        }
        RestartPlugin::NAME => match serde_json::from_slice::<RestartPlugin>(body) {
            Ok(restart) => answer(api, caller, |reply| Call::RestartPlugin(restart, reply))
                .await
                .map(json)
                .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        ClearStateReplaced::NAME => match serde_json::from_slice::<ClearStateReplaced>(body) {
            Ok(ClearStateReplaced {}) => answer(api, caller, Call::ClearStateReplaced)
                .await
                .map(json)
                .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        SetFavourite::NAME => match serde_json::from_slice::<SetFavourite>(body) {
            Ok(set) => answer(api, caller, |reply| Call::SetFavourite(set, reply))
                .await
                .map(json)
                .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        Finish::NAME => match serde_json::from_slice::<Finish>(body) {
            Ok(finish) => answer(api, caller, |reply| Call::Finish(finish, reply))
                .await
                .map(json)
                .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        StepBack::NAME => match serde_json::from_slice::<StepBack>(body) {
            Ok(step) => answer(api, caller, |reply| Call::StepBack(step, reply))
                .await
                .map(json)
                .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        jukelet_api::history::Delete::NAME => {
            match serde_json::from_slice::<jukelet_api::history::Delete>(body) {
                Ok(delete) => answer(api, caller, |reply| Call::HistoryDelete(delete, reply))
                    .await
                    .into_response_or_error(),
                Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
            }
        }
        Restart::NAME => match serde_json::from_slice::<Restart>(body) {
            Ok(restart) => answer(api, caller, |reply| Call::Restart(restart, reply))
                .await
                .map(json)
                .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        Refresh::NAME => match serde_json::from_slice::<Refresh>(body) {
            Ok(refresh) => answer(api, caller, |reply| Call::Refresh(refresh, reply))
                .await
                .map(json)
                .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        SwitchProfile::NAME => match serde_json::from_slice::<SwitchProfile>(body) {
            Ok(switch) => answer(api, caller, |reply| Call::SwitchProfile(switch, reply))
                .await
                .map(json)
                .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        StartMode::NAME => match serde_json::from_slice::<StartMode>(body) {
            Ok(start) => answer(api, caller, |reply| Call::StartMode(start, reply))
                .await
                .map(json)
                .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        StopMode::NAME => match serde_json::from_slice::<StopMode>(body) {
            Ok(stop) => answer(api, caller, |reply| Call::StopMode(stop, reply))
                .await
                .map(json)
                .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        BeginSignIn::NAME => match serde_json::from_slice::<BeginSignIn>(body) {
            Ok(begin) => answer(api, caller, |reply| {
                Call::BeginSignIn(begin, asked.origin.clone(), reply)
            })
            .await
            .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        SignOut::NAME => match serde_json::from_slice::<SignOut>(body) {
            Ok(out) => answer(api, caller, |reply| Call::SignOut(out, reply))
                .await
                .into_response_or_error(),
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        ShowSetupCode::NAME => match serde_json::from_slice::<ShowSetupCode>(body) {
            Ok(ShowSetupCode {}) => {
                let call = |reply| Call::User(UserCall::ShowSetupCode(reply));
                answer(api, caller, call).await.into_response_or_error()
            }
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        RemoveUser::NAME => match serde_json::from_slice::<RemoveUser>(body) {
            Ok(remove) => {
                let call = |reply| Call::User(UserCall::Remove(remove, reply));
                answer(api, caller, call).await.into_response_or_error()
            }
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        SetRole::NAME => match serde_json::from_slice::<SetRole>(body) {
            Ok(set) => {
                let call = |reply| Call::User(UserCall::SetRole(set, reply));
                answer(api, caller, call).await.into_response_or_error()
            }
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        // What a body with a password or a code that cannot be read says is not passed on: it may hold them.
        FinishSetup::NAME => match serde_json::from_slice::<FinishSetup>(body) {
            Ok(finish) => sessions::finish_setup(api, caller, asked, finish).await,
            Err(_) => failure(
                ErrorKind::Validation,
                "malformed",
                "the command takes `code`, `name` and `password`, each a text",
            ),
        },
        CreateUser::NAME => match serde_json::from_slice::<CreateUser>(body) {
            Ok(create) => {
                let call = |reply| Call::User(UserCall::Create(create, reply));
                answer(api, caller, call).await.into_response_or_error()
            }
            Err(_) => failure(
                ErrorKind::Validation,
                "malformed",
                "the command takes `name` and `password`, each a text, and `role`: `administrator`, `member` or \
                 `guest`",
            ),
        },
        MakeToken::NAME => match serde_json::from_slice::<MakeToken>(body) {
            Ok(make) => {
                let call = |reply| Call::User(UserCall::MakeToken(make, reply));
                answer(api, caller, call).await.into_response_or_error()
            }
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        RevokeToken::NAME => match serde_json::from_slice::<RevokeToken>(body) {
            Ok(revoke) => {
                let call = |reply| Call::User(UserCall::RevokeToken(revoke, reply));
                answer(api, caller, call).await.into_response_or_error()
            }
            Err(error) => failure(ErrorKind::Validation, "malformed", &error.to_string()),
        },
        SetPassword::NAME => match serde_json::from_slice::<SetPassword>(body) {
            Ok(set) => sessions::set_password(api, caller, asked, set).await,
            Err(_) => failure(
                ErrorKind::Validation,
                "malformed",
                "the command takes `name` and `password`, each a text, and `current-password` for one's own",
            ),
        },
        // What a body that cannot be read says is not passed on: it may hold what a person brought back.
        FinishSignIn::NAME => match serde_json::from_slice::<FinishSignIn>(body) {
            Ok(finish) => answer(api, caller, |reply| Call::FinishSignIn(finish, reply))
                .await
                .into_response_or_error(),
            Err(_) => failure(
                ErrorKind::Validation,
                "malformed",
                "the command takes `source`, `account` and `answer`, each a text",
            ),
        },
        CompleteSignIn::NAME => match serde_json::from_slice::<CompleteSignIn>(body) {
            Ok(complete) => answer(api, caller, |reply| Call::CompleteSignIn(complete, reply))
                .await
                .into_response_or_error(),
            Err(_) => failure(
                ErrorKind::Validation,
                "malformed",
                "the command takes `state`, and `code` or `error`, each a text",
            ),
        },
        name if BY_NAME.contains(&name) => match std::str::from_utf8(body) {
            Ok(input) => {
                let input = input.to_owned();
                let name = name.to_owned();
                let assistant = asked.assistant;
                answer(api, caller, |reply| {
                    Call::Operate(Kind::Command, name, input, assistant, reply)
                })
                .await
                .into_response_or_error()
            }
            Err(_) => failure(
                ErrorKind::Validation,
                "malformed",
                "the body of a command is JSON, in UTF-8",
            ),
        },
        _ => failure(
            ErrorKind::Validation,
            "no-such-operation",
            &format!("there is no command '{name}'"),
        ),
    }
}

/// The commands the node reads by their names, with their bodies as JSON: those that change the configuration one
/// thing at a time.
const BY_NAME: [&str; 28] = [
    CreateScreen::NAME,
    UpdateScreen::NAME,
    RemoveScreen::NAME,
    AddTile::NAME,
    UpdateTile::NAME,
    MoveTile::NAME,
    RemoveTile::NAME,
    BindTile::NAME,
    UnbindTile::NAME,
    HideTile::NAME,
    ShowTile::NAME,
    SetBehaviour::NAME,
    ClearBehaviour::NAME,
    jukelet_api::profile::CreateProfile::NAME,
    jukelet_api::profile::UpdateProfile::NAME,
    jukelet_api::profile::RemoveProfile::NAME,
    jukelet_api::profile::AttachScreen::NAME,
    jukelet_api::profile::DetachScreen::NAME,
    jukelet_api::profile::SetHome::NAME,
    jukelet_api::item::UpdateItem::NAME,
    jukelet_api::collection::CreateCollection::NAME,
    jukelet_api::collection::AddToCollection::NAME,
    jukelet_api::collection::RemoveFromCollection::NAME,
    jukelet_api::collection::MoveInCollection::NAME,
    jukelet_api::collection::RemoveCollection::NAME,
    jukelet_api::rule::AddRule::NAME,
    jukelet_api::rule::UpdateRule::NAME,
    jukelet_api::rule::RemoveRule::NAME,
];

/// Whether the body of a command asks for a dry run (`"dry-run": true`).
fn dry_run(body: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(body)
        .is_ok_and(|body| body.get("dry-run") == Some(&serde_json::Value::Bool(true)))
}

/// A query read from its parameters, asked of the node by its name with its input as JSON.
async fn by_name<T: serde::Serialize>(
    api: &Api,
    caller: Caller,
    name: &str,
    query: Result<T, Error>,
) -> Result<serde_json::Value, Error> {
    let input = serde_json::to_string(&query?).map_err(|error| Error {
        kind: ErrorKind::Validation,
        message: error.to_string(),
        reason: Some("malformed".into()),
    })?;
    let name = name.to_owned();
    answer(api, caller, |reply| {
        Call::Operate(Kind::Query, name, input, false, reply)
    })
    .await
}

async fn query(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Extension(asked): Extension<Asked>,
    Path(name): Path<String>,
    uri: Uri,
) -> Response {
    if let Some(refused) = permitted(&api, &caller, &name, Kind::Query).await {
        return refused;
    }
    fn read<T: DeserializeOwned>(uri: &Uri) -> Result<T, Error> {
        Query::<T>::try_from_uri(uri)
            .map(|Query(query)| query)
            .map_err(|rejection| Error {
                kind: ErrorKind::Validation,
                message: rejection.body_text(),
                reason: Some("malformed".into()),
            })
    }
    let answer = match name.as_str() {
        confirmation::List::NAME => match read::<confirmation::List>(&uri) {
            Ok(query) => Ok(json(confirmations::list(&api, &caller, &asked, &query))),
            Err(error) => Err(error),
        },
        SessionStatus::NAME => {
            return match read::<SessionStatus>(&uri) {
                Ok(SessionStatus {}) => sessions::status(&api, &caller, &asked).await,
                Err(error) => respond(&error),
            };
        }
        Screen::NAME => match read::<Screen>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::Screen(query, reply)).await,
            Err(error) => Err(error),
        },
        NowPlaying::NAME => match read::<NowPlaying>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::NowPlaying(query, reply)).await,
            Err(error) => Err(error),
        },
        Profile::NAME => match read::<Profile>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::Profile(query, reply)).await,
            Err(error) => Err(error),
        },
        Mode::NAME => match read::<Mode>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::Mode(query, reply)).await,
            Err(error) => Err(error),
        },
        Blocked::NAME => match read::<Blocked>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::Blocked(query, reply)).await,
            Err(error) => Err(error),
        },
        Favourites::NAME => match read::<Favourites>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::Favourites(query, reply)).await,
            Err(error) => Err(error),
        },
        Search::NAME => match read::<Search>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::Search(query, reply)).await,
            Err(error) => Err(error),
        },
        ListTree::NAME => match read::<ListTree>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::ListTree(query, reply)).await,
            Err(error) => Err(error),
        },
        Entries::NAME => match read::<Entries>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::Entries(query, reply)).await,
            Err(error) => Err(error),
        },
        ListScreens::NAME => by_name(&api, caller, &name, read::<ListScreens>(&uri)).await,
        GetScreen::NAME => by_name(&api, caller, &name, read::<GetScreen>(&uri)).await,
        Users::NAME => match read::<Users>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::Users(query, reply)).await,
            Err(error) => Err(error),
        },
        ConfigGet::NAME => match read::<ConfigGet>(&uri) {
            Ok(query) => {
                let assistant = asked.assistant;
                answer(&api, caller, |reply| {
                    Call::ConfigGet(query, assistant, reply)
                })
                .await
            }
            Err(error) => Err(error),
        },
        Overrides::NAME => match read::<Overrides>(&uri) {
            Ok(Overrides {}) => answer(&api, caller, Call::ConfigOverrides).await,
            Err(error) => Err(error),
        },
        ConfigHistory::NAME => match read::<ConfigHistory>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::ConfigHistory(query, reply)).await,
            Err(error) => Err(error),
        },
        ConfigSchema::NAME => match read::<ConfigSchema>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::ConfigSchema(query, reply)).await,
            Err(error) => Err(error),
        },
        Explain::NAME => match read::<Explain>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::Explain(query, reply)).await,
            Err(error) => Err(error),
        },
        jukelet_api::rules::Explain::NAME => match read::<jukelet_api::rules::Explain>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::ExplainRules(query, reply)).await,
            Err(error) => Err(error),
        },
        jukelet_api::rules::Log::NAME => match read::<jukelet_api::rules::Log>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::RulesLog(query, reply)).await,
            Err(error) => Err(error),
        },
        jukelet_api::audit::Log::NAME => match read::<jukelet_api::audit::Log>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::AuditLog(query, reply)).await,
            Err(error) => Err(error),
        },
        jukelet_api::history::List::NAME => match read::<jukelet_api::history::List>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::HistoryList(query, reply)).await,
            Err(error) => Err(error),
        },
        jukelet_api::history::Status::NAME => match read::<jukelet_api::history::Status>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::HistoryStatus(query, reply)).await,
            Err(error) => Err(error),
        },
        jukelet_api::history::Listening::NAME => {
            match read::<jukelet_api::history::Listening>(&uri) {
                Ok(query) => {
                    answer(&api, caller, |reply| {
                        Call::StatisticsListening(query, reply)
                    })
                    .await
                }
                Err(error) => Err(error),
            }
        }
        jukelet_api::history::Top::NAME => match read::<jukelet_api::history::Top>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::StatisticsTop(query, reply)).await,
            Err(error) => Err(error),
        },
        jukelet_api::history::Blocked::NAME => match read::<jukelet_api::history::Blocked>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::StatisticsBlocked(query, reply)).await,
            Err(error) => Err(error),
        },
        jukelet_api::history::Limits::NAME => match read::<jukelet_api::history::Limits>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::StatisticsLimits(query, reply)).await,
            Err(error) => Err(error),
        },
        jukelet_api::history::Unused::NAME => match read::<jukelet_api::history::Unused>(&uri) {
            Ok(query) => answer(&api, caller, |reply| Call::StatisticsUnused(query, reply)).await,
            Err(error) => Err(error),
        },
        Compatibility::NAME => match read::<Compatibility>(&uri) {
            Ok(Compatibility {}) => answer(&api, caller, Call::Compatibility).await,
            Err(error) => Err(error),
        },
        Devices::NAME => match read::<Devices>(&uri) {
            Ok(Devices {}) => answer(&api, caller, Call::Devices).await,
            Err(error) => Err(error),
        },
        Overview::NAME => match read::<Overview>(&uri) {
            Ok(Overview {}) => answer(&api, caller, Call::Overview).await,
            Err(error) => Err(error),
        },
        Notices::NAME => match read::<Notices>(&uri) {
            Ok(Notices {}) => answer(&api, caller, Call::AccountNotices).await,
            Err(error) => Err(error),
        },
        SetupStatus::NAME => match read::<SetupStatus>(&uri) {
            Ok(SetupStatus {}) => {
                let call = |reply| Call::User(UserCall::SetupStatus(reply));
                answer(&api, caller, call).await
            }
            Err(error) => Err(error),
        },
        ListTokens::NAME => match read::<ListTokens>(&uri) {
            Ok(ListTokens {}) => {
                answer(&api, caller, |reply| {
                    Call::User(UserCall::ListTokens(reply))
                })
                .await
            }
            Err(error) => Err(error),
        },
        ListUsers::NAME => match read::<ListUsers>(&uri) {
            Ok(ListUsers {}) => {
                answer(&api, caller, |reply| Call::User(UserCall::List(reply))).await
            }
            Err(error) => Err(error),
        },
        _ => Err(Error {
            kind: ErrorKind::Validation,
            message: format!("there is no query '{name}'"),
            reason: Some("no-such-operation".into()),
        }),
    };
    answer.into_response_or_error()
}

async fn tile(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Path(hash): Path<String>,
) -> Response {
    if let Some(refused) = needs_a_caller(&caller, "a tile") {
        return refused;
    }
    match ask(&api, |reply| {
        Ask::By(Box::new(caller), Box::new(Call::Tile(hash, reply)))
    })
    .await
    {
        Ok(Some(png)) => {
            // The hash names the pixels, so the image at this address never changes. Only a caller sees it, so only
            // the browser keeps it, and no cache it passes through.
            let headers = [
                (CONTENT_TYPE, "image/png"),
                (CACHE_CONTROL, "private, max-age=31536000, immutable"),
            ];
            (headers, png).into_response()
        }
        Ok(None) => failure(
            ErrorKind::Validation,
            "no-such-tile",
            "there is no tile with this hash",
        ),
        Err(error) => respond(&error),
    }
}

/// What the server says at `/` when it was not given the WebUI's files.
const NO_PAGES: &str = "<!doctype html>
<html lang=\"en\">
<meta charset=\"utf-8\">
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">
<title>Jukelet</title>
<body style=\"font-family: system-ui, sans-serif; max-width: 40rem; margin: 2rem auto; padding: 0 1.25rem\">
<h1>Jukelet</h1>
<p>This node is running, and its API answers at <code>/api/v1</code>.</p>
<p>The pages of the WebUI are not here. In a clone of the repository, build them with
<code>npm ci &amp;&amp; npm run build</code> in the folder <code>webui</code> and start the node again.</p>
";

/// The path of the WebUI's page that finishes a sign-in, without its first `/`.
const FINISH_SIGN_IN: &str = "accounts/finish";

/// Serves a file of the WebUI. Only files below the folder are served, and none whose name starts with a dot.
async fn page(pages: Pages, uri: Uri, headers: HeaderMap) -> Response {
    let nothing = || {
        let error = Error {
            kind: ErrorKind::Validation,
            message: "there is nothing at this path".into(),
            reason: Some("no-such-path".into()),
        };
        (StatusCode::NOT_FOUND, Json(error)).into_response()
    };
    let path = uri.path().strip_prefix('/').unwrap_or(uri.path());
    // The page the project's relay page sends a browser back to after a sign-in at a service, with the service's
    // answer in its query: the WebUI's one page, which reads the answer, completes the sign-in and takes the answer
    // out of the address. It is the only address of the WebUI besides its root.
    let finishing = path == FINISH_SIGN_IN;
    if matches!(pages, Pages::None) {
        return match path {
            "" | "index.html" | FINISH_SIGN_IN => {
                // This page is one file with its style inside; it loads and does nothing else.
                let policy =
                    "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'";
                let headers = [
                    (CONTENT_TYPE, "text/html; charset=utf-8"),
                    (CONTENT_SECURITY_POLICY, policy),
                ];
                (headers, NO_PAGES).into_response()
            }
            _ => nothing(),
        };
    }
    let path = if path.is_empty() || finishing {
        "index.html"
    } else {
        path
    };
    // The address is used as it was sent: a part that is `..`, empty, hidden or encoded names no file here.
    let plain = path.split('/').all(|part| {
        !part.is_empty()
            && !part.starts_with('.')
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    });
    if !plain {
        return nothing();
    }
    let file = match &pages {
        Pages::Folder(folder) => tokio::fs::read(folder.join(path)).await.ok(),
        Pages::Embedded(files) => files
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, bytes)| bytes.to_vec()),
        Pages::None => None,
    };
    let Some(file) = file else {
        return nothing();
    };
    let extension = path.rsplit_once('.').map_or("", |(_, extension)| extension);
    let kind = match extension {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    };
    // The build names the files in `assets` after their content, so they never change; a page is always asked
    // for again, so that a new build is seen at once.
    let cache = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let mut response = ([(CONTENT_TYPE, kind), (CACHE_CONTROL, cache)], file).into_response();
    if extension == "html" {
        // The guard has checked that this is the server's own name.
        let host = headers
            .get(HOST)
            .and_then(|host| host.to_str().ok())
            .unwrap_or_default();
        if let Ok(policy) = content_security_policy(host).parse() {
            response
                .headers_mut()
                .insert(CONTENT_SECURITY_POLICY, policy);
        }
        // The address of the page that finishes a sign-in has the service's code in it, which no request of the page
        // names to anyone, as a stream it might play would.
        if finishing {
            (response.headers_mut())
                .insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
        }
    }
    response
}

/// What a page of the WebUI may do, enforced by the browser: load its own scripts, styles and images, talk to
/// this node, and play sound from this node or from the address of a stream. Nothing else: no script or style
/// written into the page, no other site's code, no frame around it. If a page is ever made to show text that
/// someone else wrote as markup, the damage stops here.
fn content_security_policy(host: &str) -> String {
    [
        "default-src 'self'",
        "script-src 'self'",
        "style-src 'self'",
        // The page's icon is an empty `data:` address.
        "img-src 'self' data:",
        // A radio station's stream is at the station's own address.
        "media-src 'self' http: https:",
        // The event stream is a WebSocket to this node; browsers differ on whether 'self' covers it.
        &format!("connect-src 'self' ws://{host}"),
        "base-uri 'none'",
        "form-action 'none'",
        "frame-ancestors 'none'",
    ]
    .join("; ")
}

/// Whether a node of this program asked for the detailed level of its log (NF-OBS-2): until one does, the media
/// server writes no line of it and counts no bytes. A node that did not ask leaves the lines out all the same.
pub(crate) static DETAILED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Serves media at the API's own address, to a caller: an output on this machine, a signed-in user's browser.
async fn api_media(
    state: State<Api>,
    Extension(caller): Extension<Caller>,
    name: Path<String>,
    extensions: axum::http::Extensions,
    headers: HeaderMap,
) -> Response {
    if let Some(refused) = needs_a_caller(&caller, "media") {
        return refused;
    }
    media(state, name, extensions, headers).await
}

/// Serves a local file that the node handed to an output, whole or the byte range asked for, so that a player
/// can seek in it; or a stream it handed to one, through the proxy.
async fn media(
    State(api): State<Api>,
    Path(name): Path<String>,
    extensions: axum::http::Extensions,
    headers: HeaderMap,
) -> Response {
    if !DETAILED.load(std::sync::atomic::Ordering::Relaxed) {
        return served(&api, name, &headers).await;
    }
    // Each request is said in the detailed level of the log as it comes, and again with what it was sent as it ends,
    // so that a player that fetches a stream again shows (NF-OBS-2).
    let from = (extensions.get::<axum::extract::ConnectInfo<SocketAddr>>())
        .map_or("a client".to_owned(), |from| from.0.ip().to_string());
    let range = headers.get(RANGE).and_then(|range| range.to_str().ok());
    let asked = format!(
        "the media server: {from} asks for {}{}",
        jukelet_plugin_api::log::address(&format!("/media/{name}")),
        range.map_or(String::new(), |range| format!(", {range}"))
    );
    let _ = api.node.send(Ask::Detail(asked.clone()));
    let response = served(&api, name, &headers).await;
    let status = response.status();
    if !status.is_success() {
        let _ = (api.node).send(Ask::Detail(format!("{asked}: answered {status}")));
        return response;
    }
    let (parts, body) = response.into_parts();
    let what = match (parts.headers.get(CONTENT_RANGE)).and_then(|range| range.to_str().ok()) {
        Some(range) => format!("{status}, {range}"),
        None => status.to_string(),
    };
    let length = (parts.headers.get(CONTENT_LENGTH))
        .and_then(|length| length.to_str().ok())
        .and_then(|length| length.parse().ok());
    let counted = Counted {
        inner: Box::pin(body.into_data_stream()),
        sent: 0,
        length,
        done: false,
        failed: None,
        began: Instant::now(),
        asked: format!("{asked}: answered {what}"),
        node: api.node.clone(),
    };
    Response::from_parts(parts, axum::body::Body::from_stream(counted))
}

/// The body of a response of the media server, counted: when it ends, the detailed level of the log says how much was
/// sent and how it ended, whole, closed by the client or failed.
struct Counted<S> {
    inner: std::pin::Pin<Box<S>>,
    sent: u64,
    /// What the response says it holds, if it says: a client that was sent that much has all of it, also when the
    /// connection does not ask the body for its end.
    length: Option<u64>,
    done: bool,
    failed: Option<String>,
    began: Instant,
    asked: String,
    node: mpsc::Sender<Ask>,
}

impl<S, B, E> futures_core::Stream for Counted<S>
where
    S: futures_core::Stream<Item = Result<B, E>>,
    B: AsRef<[u8]>,
    E: std::fmt::Display,
{
    type Item = Result<B, E>;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        use std::task::Poll;
        let polled = self.inner.as_mut().poll_next(context);
        match &polled {
            Poll::Ready(Some(Ok(bytes))) => {
                self.sent += u64::try_from(bytes.as_ref().len()).unwrap_or(u64::MAX);
            }
            Poll::Ready(Some(Err(error))) => self.failed = Some(error.to_string()),
            Poll::Ready(None) => self.done = true,
            Poll::Pending => {}
        }
        polled
    }
}

impl<S> Drop for Counted<S> {
    fn drop(&mut self) {
        let whole = self.done || self.length.is_some_and(|length| self.sent >= length);
        let how = match (&self.failed, whole) {
            (Some(error), _) => format!("then failed: {error}"),
            (None, true) => "all of it".to_owned(),
            (None, false) => "then the client closed it".to_owned(),
        };
        let _ = self.node.send(Ask::Detail(format!(
            "{}; {} bytes sent in {:.3} s, {how}",
            self.asked,
            self.sent,
            self.began.elapsed().as_secs_f64()
        )));
    }
}

/// What the media server answers a request of a file or a stream the node handed out.
async fn served(api: &Api, name: String, headers: &HeaderMap) -> Response {
    let missing = || {
        failure(
            ErrorKind::Validation,
            "no-such-media",
            "there is no media with this name",
        )
    };
    let path = match ask(api, |reply| Ask::Media(name, reply)).await {
        Ok(Some(Media::File(path))) => path,
        // The proxy fetching from this node, as a redirect to its own address would make it, would take every place
        // of the proxy in turn.
        Ok(Some(Media::Stream(_))) if from_the_proxy(headers) => {
            return failure(
                ErrorKind::Validation,
                "proxy-loop",
                "the proxy does not fetch from its own node",
            );
        }
        Ok(Some(Media::Stream(url))) => return proxied(api, url, headers).await,
        Ok(None) => return missing(),
        Err(error) => return respond(&error),
    };
    // The file may have been deleted since it was played.
    let Ok(mut file) = tokio::fs::File::open(&path).await else {
        return missing();
    };
    let Ok(length) = file.metadata().await.map(|metadata| metadata.len()) else {
        return missing();
    };

    let range = headers.get(RANGE).and_then(|range| range.to_str().ok());
    let (status, first, last) = match range.map(|range| byte_range(range, length)) {
        None => (StatusCode::OK, 0, length.saturating_sub(1)),
        Some(Some((first, last))) => (StatusCode::PARTIAL_CONTENT, first, last),
        Some(None) => {
            let whole = [(CONTENT_RANGE, format!("bytes */{length}"))];
            return (StatusCode::RANGE_NOT_SATISFIABLE, whole).into_response();
        }
    };
    let count = if length == 0 { 0 } else { last - first + 1 };
    if file.seek(SeekFrom::Start(first)).await.is_err() {
        return missing();
    }
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default();
    let mut response = Response::builder()
        .status(status)
        .header(CONTENT_TYPE, media_type(&extension.to_lowercase()))
        .header(ACCEPT_RANGES, "bytes")
        .header(CONTENT_LENGTH, count);
    if status == StatusCode::PARTIAL_CONTENT {
        response = response.header(CONTENT_RANGE, format!("bytes {first}-{last}/{length}"));
    }
    response
        .body(axum::body::Body::from_stream(ReaderStream::new(
            file.take(count),
        )))
        .expect("the headers are valid")
}

/// Whether a request comes from a stream proxy of Jukelet, by the name its client sends.
fn from_the_proxy(headers: &HeaderMap) -> bool {
    (headers.get(axum::http::header::USER_AGENT))
        .and_then(|agent| agent.to_str().ok())
        .is_some_and(|agent| agent.starts_with("Jukelet/"))
}

/// A stream the node handed out, served through the stream proxy: what the server answered, passed on.
async fn proxied(api: &Api, url: String, headers: &HeaderMap) -> Response {
    let asked = (headers.iter())
        .filter_map(|(name, value)| Some((name.to_string(), value.to_str().ok()?.to_owned())))
        .collect();
    let opened = crate::proxy::open(url.clone(), asked).await;
    // What is wrong with the system's certificates is said once; why a stream failed, each time.
    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if let Some(problem) = crate::http::store_problem()
        && !SAID.swap(true, std::sync::atomic::Ordering::AcqRel)
    {
        let _ = api.node.send(Ask::Note(problem.to_owned()));
    }
    match &opened {
        Err(crate::proxy::Refusal::Unreachable(reason)) => {
            let _ = (api.node).send(Ask::Note(format!(
                "the stream {} could not be opened: {reason}",
                jukelet_plugin_api::log::address(&url)
            )));
        }
        Err(crate::proxy::Refusal::Busy) => {
            let _ = (api.node).send(Ask::Note(format!(
                "the stream {} was not opened: the proxy serves {} streams already",
                jukelet_plugin_api::log::address(&url),
                crate::proxy::STREAMS
            )));
        }
        Ok(answer) if answer.status >= 400 => {
            let _ = (api.node).send(Ask::Note(format!(
                "the stream {} was refused by its server: HTTP {}",
                jukelet_plugin_api::log::address(&url),
                answer.status
            )));
        }
        Ok(_) => {}
    }
    match opened {
        Ok(answer) => {
            let mut response = Response::builder()
                .status(StatusCode::from_u16(answer.status).unwrap_or(StatusCode::BAD_GATEWAY));
            for (name, value) in &answer.headers {
                response = response.header(name.as_str(), value.as_slice());
            }
            response
                .body(axum::body::Body::from_stream(answer.body))
                .unwrap_or_else(|_| {
                    failure(
                        ErrorKind::Unavailable,
                        "stream-unreadable",
                        "the stream's server answered with headers that cannot be passed on",
                    )
                })
        }
        Err(crate::proxy::Refusal::Busy) => failure(
            ErrorKind::Unavailable,
            "proxy-busy",
            "the node serves as many streams as it can",
        ),
        Err(crate::proxy::Refusal::Unreachable(reason)) => failure(
            ErrorKind::Unavailable,
            "stream-unreachable",
            &format!("the stream could not be opened: {reason}"),
        ),
    }
}

/// The first and last byte a `Range` header asks for in a file of `length` bytes; nothing if it asks for what
/// the file does not have. Only one range is understood, which is what players send.
fn byte_range(header: &str, length: u64) -> Option<(u64, u64)> {
    let (first, last) = header.strip_prefix("bytes=")?.split_once('-')?;
    let last_byte = length.checked_sub(1)?;
    match (first.trim(), last.trim()) {
        // The last so-many bytes.
        ("", count) => {
            let count: u64 = count.parse().ok().filter(|count| *count > 0)?;
            Some((length.saturating_sub(count), last_byte))
        }
        (first, "") => {
            let first: u64 = first.parse().ok().filter(|first| *first <= last_byte)?;
            Some((first, last_byte))
        }
        (first, last) => {
            let first: u64 = first.parse().ok().filter(|first| *first <= last_byte)?;
            let last: u64 = last.parse().ok().filter(|last| *last >= first)?;
            Some((first, last.min(last_byte)))
        }
    }
}

fn media_type(extension: &str) -> &'static str {
    match extension {
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        "m4a" | "m4b" => "audio/mp4",
        "mp3" => "audio/mpeg",
        "ogg" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    }
}

async fn stream(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Extension(asked): Extension<Asked>,
    upgrade: WebSocketUpgrade,
) -> Response {
    if let Some(refused) = needs_a_caller(&caller, "the stream") {
        return refused;
    }
    // Taken before the stream is answered, so that no move of a held clock after the answer is missed.
    let looked_at = LookedAt {
        session: asked.token,
        bearer: asked.bearer.as_deref().map(crate::users::Hashed::of),
        moves: api.access.clock.moves(),
    };
    upgrade.on_upgrade(move |socket| follow(api, caller, looked_at, socket))
}

/// How often the stream of a session or a token asks whether it may go on.
const SESSION_LOOKED_AT: Duration = Duration::from_secs(60);

/// What a stream asks about now and then: the session it was opened in, and the token it was opened with, by the hash
/// of its secret: a stream may be open for days, and keeps no secret of a program for so long.
struct LookedAt {
    session: Option<String>,
    bearer: Option<crate::users::Hashed>,
    /// Each move of a held clock, at which it looks at once; none for the system's.
    moves: Option<tokio::sync::watch::Receiver<u64>>,
}

/// One client of the stream, asking as `caller`: its subscription decides which changes it is sent. The stream of a
/// session is closed once the session ends. The stream of a token is closed once the token ends, is revoked or its user
/// is taken away, and once the caller the token makes is another than the one it was opened as, as when its user's role
/// or acting profile changed: what it was sent, and the state it is sent after it falls behind, are what its caller may
/// see, which a client that opens it again is given anew.
async fn follow(api: Api, caller: Caller, mut looked_at: LookedAt, mut socket: WebSocket) {
    let mut changes = api.changes.subscribe();
    let mut topics: Vec<Topic> = Vec::new();
    // Changes up to this position are already in the snapshot the client got.
    let mut seen = 0;
    let mut look = tokio::time::interval(SESSION_LOOKED_AT);
    look.tick().await;
    let mut moves = looked_at.moves.take();
    let looks = looked_at.session.is_some() || looked_at.bearer.is_some();
    loop {
        tokio::select! {
            _ = look.tick(), if looks => {
                if !may_go_on(&api, &caller, &looked_at).await {
                    let _ = socket.send(Frame::Close(None)).await;
                    return;
                }
            },
            () = moved(&mut moves), if looks => {
                if !may_go_on(&api, &caller, &looked_at).await {
                    let _ = socket.send(Frame::Close(None)).await;
                    return;
                }
            },
            frame = socket.recv() => match frame {
                Some(Ok(Frame::Text(text))) => match serde_json::from_str::<Subscribe>(&text) {
                    Ok(subscribe) => {
                        topics = subscribe.topics;
                        if snapshot(&api, &caller, &topics, &mut seen, &mut socket).await.is_err() {
                            return;
                        }
                    }
                    Err(error) => {
                        let refusal = Error {
                            kind: ErrorKind::Validation,
                            message: error.to_string(),
                            reason: Some("malformed".into()),
                        };
                        if send(&mut socket, &refusal).await.is_err() {
                            return;
                        }
                    }
                },
                Some(Ok(Frame::Close(_))) | Some(Err(_)) | None => return,
                Some(Ok(_)) => {}
            },
            change = changes.recv() => match change {
                Ok(message) => {
                    if message.position > seen && wanted(&topics, &message.event) && send(&mut socket, &message).await.is_err() {
                        return;
                    }
                }
                // The client fell behind and changes were dropped: it gets the current state instead.
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    if snapshot(&api, &caller, &topics, &mut seen, &mut socket).await.is_err() {
                        return;
                    }
                }
                Err(broadcast::error::RecvError::Closed) => return,
            },
        }
    }
}

/// Waits for the next move of a held clock; for ever for the system's.
async fn moved(moves: &mut Option<tokio::sync::watch::Receiver<u64>>) {
    let still = match moves {
        Some(moves) => moves.changed().await.is_ok(),
        None => false,
    };
    if !still {
        std::future::pending::<()>().await;
    }
}

/// Whether the stream of `caller` may go on: the session it was opened in has not ended, and the token it was opened
/// with has not ended nor been revoked, its user is one still, and it makes the same caller now.
async fn may_go_on(api: &Api, caller: &Caller, looked_at: &LookedAt) -> bool {
    let users = api.access.users.clone();
    let (now, token_now) = (api.access.clock.unix(), api.access.clock.token_now());
    let (session, bearer, caller) = (
        looked_at.session.clone(),
        looked_at.bearer.clone(),
        caller.clone(),
    );
    let looked = tokio::task::spawn_blocking(move || {
        let session_on =
            session.is_none_or(|token| matches!(users.session(&token, now), Ok(Some(_))));
        let token_on = bearer.is_none_or(|hashed| match users.token_hashed(&hashed, token_now) {
            Ok(Some(carried)) => (carried.user.caller())
                .and_then(|made| made.with_token(&carried.name, &carried.limit))
                .is_ok_and(|made| made == caller),
            _ => false,
        });
        session_on && token_on
    });
    looked.await.unwrap_or(false)
}

/// Sends the current state of the topics as `caller` may see it, as messages at the position the state was read at.
async fn snapshot(
    api: &Api,
    caller: &Caller,
    topics: &[Topic],
    seen: &mut u64,
    socket: &mut WebSocket,
) -> Result<(), ()> {
    let (position, events) = ask(api, |reply| {
        Ask::By(
            Box::new(caller.clone()),
            Box::new(Call::Snapshot(topics.to_vec(), reply)),
        )
    })
    .await
    .map_err(drop)?;
    *seen = position;
    for event in events {
        send(socket, &Message { position, event }).await?;
    }
    Ok(())
}

async fn send(socket: &mut WebSocket, message: &impl Serialize) -> Result<(), ()> {
    let text = serde_json::to_string(message).expect("the types of the API are plain data");
    socket.send(Frame::Text(text.into())).await.map_err(drop)
}

fn wanted(topics: &[Topic], event: &Event) -> bool {
    topics.iter().any(|topic| match (topic, event) {
        (
            Topic::Surface { surface },
            Event::SurfaceChanged {
                surface: changed, ..
            },
        ) => surface == changed,
        (Topic::Playback { output }, Event::PlaybackChanged { playing }) => {
            *output == playing.output
        }
        (Topic::Station { station }, Event::ProfileChanged { profiles }) => {
            *station == profiles.station
        }
        (Topic::Mode { station }, Event::ModeChanged { modes }) => *station == modes.station,
        _ => false,
    })
}

/// Asks the node and waits for its answer, but not for ever.
async fn ask<T>(api: &Api, request: impl FnOnce(oneshot::Sender<T>) -> Ask) -> Result<T, Error> {
    let unavailable = |message: &str| Error {
        kind: ErrorKind::Unavailable,
        message: message.into(),
        reason: Some("node-unavailable".into()),
    };
    let (reply, answer) = oneshot::channel();
    api.node
        .send(request(reply))
        .map_err(|_| unavailable("the node has stopped"))?;
    match tokio::time::timeout(PATIENCE, answer).await {
        Ok(Ok(answer)) => Ok(answer),
        Ok(Err(_)) => Err(unavailable("the node has stopped")),
        // A plugin call that holds the node is named, so that whoever asked knows which plugin to look at.
        Err(_) => Err(unavailable(&match api.watch.under_way() {
            Some(under_way) => format!(
                "the node did not answer in time: {}",
                watch::holding(&under_way, under_way.since.elapsed())
            ),
            None => "the node did not answer in time".into(),
        })),
    }
}

/// Asks the node, as `caller`, for an operation that can itself fail.
async fn answer<T>(
    api: &Api,
    caller: Caller,
    request: impl FnOnce(oneshot::Sender<Result<T, Error>>) -> Call,
) -> Result<T, Error> {
    ask(api, |reply| {
        Ask::By(Box::new(caller), Box::new(request(reply)))
    })
    .await?
}

trait IntoResponseOrError {
    fn into_response_or_error(self) -> Response;
}

impl IntoResponseOrError for Result<serde_json::Value, Error> {
    fn into_response_or_error(self) -> Response {
        match self {
            Ok(value) => Json(value).into_response(),
            Err(error) => respond(&error),
        }
    }
}

fn failure(kind: ErrorKind, reason: &str, message: &str) -> Response {
    respond(&Error {
        kind,
        message: message.into(),
        reason: Some(reason.into()),
    })
}

/// An error of the API as an HTTP response: the kind decides the status, the body is the error.
fn respond(error: &Error) -> Response {
    let status =
        StatusCode::from_u16(error.kind.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (status, Json(error)).into_response()
}

#[cfg(test)]
mod local {
    use super::{Message, is_local, media_router};
    use axum::extract::ConnectInfo;
    use axum::http::Request;
    use std::net::SocketAddr;
    use tower::ServiceExt;

    /// A sender from far away is refused by the router itself, before any name is looked at.
    #[test]
    fn the_media_router_refuses_a_sender_from_far_away() {
        let (node, _) = std::sync::mpsc::channel();
        let (changes, _) = tokio::sync::broadcast::channel::<Message>(1);
        let router = media_router(super::callers::api(node, changes, super::Local::Trusted));
        let from: SocketAddr = "198.51.100.4:4000".parse().unwrap();
        let mut request = Request::get("/media/anything.mp3")
            .body(axum::body::Body::empty())
            .unwrap();
        request.extensions_mut().insert(ConnectInfo(from));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let response = runtime.block_on(router.oneshot(request)).unwrap();
        assert_eq!(response.status(), 403);
    }

    #[test]
    fn only_this_machine_and_local_networks_are_local() {
        let local = [
            "127.0.0.1",
            "192.168.0.38",
            "10.1.2.3",
            "172.16.0.9",
            "169.254.1.1",
            "::1",
            "fd00::1",
        ];
        for address in local.into_iter().chain(["fe80::1", "::ffff:192.168.1.1"]) {
            assert!(is_local(address.parse().unwrap()), "{address}");
        }
        for far in ["8.8.8.8", "203.0.113.1", "2001:db8::1", "172.32.0.1"] {
            assert!(!is_local(far.parse().unwrap()), "{far}");
        }
    }
}

#[cfg(test)]
mod callers {
    use super::access::{Access, AccessClock, Local, Network, Subnet};
    use super::{Api, Ask, Call, Message, Pages, bind, no_ipv6, router};
    use crate::caller::Caller;
    use crate::users::{Role, Users};
    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use axum::http::Request;
    use std::net::SocketAddr;
    use std::sync::{Arc, mpsc};
    use std::time::Duration;
    use tower::ServiceExt;

    /// The server's state for a test: users in memory, the API at port 4000, and one network of its own,
    /// 192.0.2.0/24, where it has the address 192.0.2.10.
    pub(super) fn api(
        node: mpsc::Sender<Ask>,
        changes: tokio::sync::broadcast::Sender<Message>,
        local: Local,
    ) -> Api {
        api_with(node, changes, local, Users::in_memory())
    }

    /// The time the API's clock stands at in these tests, in seconds since 1970: a day of December 2026.
    const NOW: u64 = 1_797_000_000;

    /// The API's clock in these tests, which stands at [`NOW`].
    fn held() -> AccessClock {
        AccessClock::held(Some(NOW))
    }

    fn api_with(
        node: mpsc::Sender<Ask>,
        changes: tokio::sync::broadcast::Sender<Message>,
        local: Local,
        users: Users,
    ) -> Api {
        let network = Network::Fixed(vec![Subnet {
            address: "192.0.2.10".parse().unwrap(),
            prefix: 24,
        }]);
        Api {
            node,
            changes,
            watch: crate::watch::Watch::default(),
            access: Arc::new(Access::new(users, 4000, local, network, held())),
            confirmations: Arc::default(),
            listens: super::mcp::Listens::default(),
        }
    }

    /// Sends a request through the API's router to a node that takes what it is asked and answers nothing, and says
    /// as whom the request reached the node; none if it did not reach it.
    fn asked_as(request: Request<Body>) -> Option<Caller> {
        answered(request).1
    }

    /// The status of the answer to a request sent as [`asked_as`] sends it, and as whom it reached the node.
    fn answered(request: Request<Body>) -> (u16, Option<Caller>) {
        answered_by(Local::Trusted, Users::in_memory(), request)
    }

    fn answered_by(local: Local, users: Users, request: Request<Body>) -> (u16, Option<Caller>) {
        let (status, caller, _) = answered_with_headers(local, users, request);
        (status, caller)
    }

    /// As [`answered`], with the users and the answer's headers.
    fn answered_with_headers(
        local: Local,
        users: Users,
        request: Request<Body>,
    ) -> (u16, Option<Caller>, axum::http::HeaderMap) {
        let (node, inbox) = std::sync::mpsc::channel();
        let (changes, _) = tokio::sync::broadcast::channel::<Message>(1);
        let router = router(api_with(node, changes, local, users), Pages::None);
        // Dropping what was asked drops the place for its answer, so the request fails at once.
        let taker = std::thread::spawn(move || match inbox.recv() {
            Ok(Ask::By(caller, _)) => Some(*caller),
            _ => None,
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let response = runtime.block_on(router.oneshot(request)).unwrap();
        (
            response.status().as_u16(),
            taker.join().unwrap(),
            response.headers().clone(),
        )
    }

    /// A request to the server at 127.0.0.1:4000, from a program of this machine.
    fn request(method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Request<Body> {
        sent_from("127.0.0.1:50000", method, path, headers, body)
    }

    /// A request to the server at 127.0.0.1:4000, from a sender at `from`.
    fn sent_from(
        from: &str,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> Request<Body> {
        let mut request = Request::builder().method(method).uri(path);
        if !headers.iter().any(|(name, _)| *name == "host") {
            request = request.header("host", "127.0.0.1:4000");
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let mut request = request.body(Body::from(body.to_owned())).unwrap();
        let from: SocketAddr = from.parse().unwrap();
        request.extensions_mut().insert(ConnectInfo(from));
        request
    }

    const PRESS: &str = r#"{"surface": "deck", "key": 1}"#;

    #[test]
    fn commands_queries_and_tiles_from_this_machine_are_asked_as_its_local_caller() {
        let press = request("POST", "/api/v1/commands/surface.press", &[], PRESS);
        assert_eq!(asked_as(press), Some(Caller::local()));
        let screen = request(
            "GET",
            "/api/v1/queries/surface.screen?surface=deck",
            &[],
            "",
        );
        assert_eq!(asked_as(screen), Some(Caller::local()));
        let overview = request("GET", "/api/v1/queries/node.overview", &[], "");
        assert_eq!(asked_as(overview), Some(Caller::local()));
        let tile = request("GET", "/api/v1/tiles/0123abcd", &[], "");
        assert_eq!(asked_as(tile), Some(Caller::local()));

        // What another site makes a browser send reaches the node as nobody.
        let foreign = request(
            "POST",
            "/api/v1/commands/surface.press",
            &[("origin", "http://evil.example")],
            PRESS,
        );
        assert_eq!(asked_as(foreign), None);
    }

    #[test]
    fn a_sender_of_the_local_network_is_nobody_until_it_signs_in_and_one_from_far_away_is_refused()
    {
        let press = |from, headers: &[(&str, &str)]| {
            answered(sent_from(
                from,
                "POST",
                "/api/v1/commands/surface.press",
                headers,
                PRESS,
            ))
        };
        // On the node's network, addressed by the node's address: nobody, who must sign in first (401).
        let lan = [("host", "192.0.2.10:4000")];
        assert_eq!(press("192.0.2.20:50000", &lan), (401, None));
        assert_eq!(press("[::ffff:192.0.2.20]:50000", &lan), (401, None));
        // On a link: the same.
        assert_eq!(press("169.254.3.3:50000", &lan), (401, None));
        // On no network of the node's, private or not: refused (403).
        assert_eq!(press("10.9.9.9:50000", &lan), (403, None));
        assert_eq!(press("198.51.100.9:50000", &lan), (403, None));
        assert_eq!(press("[2001:db8::20]:50000", &lan), (403, None));
        // A loopback address of either family is this machine. This node answers nothing, hence 503.
        assert_eq!(press("[::1]:50000", &[]), (503, Some(Caller::local())));
        assert_eq!(press("127.0.0.1:50000", &[]), (503, Some(Caller::local())));
        // A proxy on this machine connects from a loopback address and says whom it passes the request on for.
        for header in [
            ("x-forwarded-for", "192.0.2.20"),
            ("forwarded", "for=192.0.2.20"),
            ("x-forwarded-host", "jukelet.example"),
            ("x-real-ip", "192.0.2.20"),
            ("via", "1.1 proxy"),
            ("fastly-client-ip", "192.0.2.20"),
        ] {
            assert_eq!(
                press("127.0.0.1:50000", &[header]),
                (403, None),
                "{header:?}"
            );
        }
        // A request whose sender is not known is not this machine's either.
        let mut unknown = request("GET", "/api/v1/queries/node.overview", &[], "");
        unknown.extensions_mut().remove::<ConnectInfo<SocketAddr>>();
        assert_eq!(answered(unknown), (403, None));
        // A program of this machine that must sign in is nobody too.
        let local = request("POST", "/api/v1/commands/surface.press", &[], PRESS);
        assert_eq!(
            answered_by(Local::SignsIn, Users::in_memory(), local),
            (401, None)
        );
        // Nobody may still ask who it is and sign in, and read the pages.
        let status = sent_from(
            "192.0.2.20:50000",
            "GET",
            "/api/v1/queries/session.status",
            &lan,
            "",
        );
        assert_eq!(
            answered(status).0,
            503,
            "asks the node whether it waits for its setup"
        );
        let page = sent_from("192.0.2.20:50000", "GET", "/", &lan, "");
        assert_eq!(answered(page).0, 200);
        let tile = sent_from(
            "192.0.2.20:50000",
            "GET",
            "/api/v1/tiles/0123abcd",
            &lan,
            "",
        );
        assert_eq!(answered(tile), (401, None));
        let media = sent_from("192.0.2.20:50000", "GET", "/media/anything.mp3", &lan, "");
        assert_eq!(answered(media), (401, None));
    }

    #[test]
    fn every_interface_falls_back_to_ipv4_only_where_the_system_has_no_ipv6() {
        use std::io::{Error, ErrorKind};
        #[cfg(unix)]
        assert!(no_ipv6(&Error::from_raw_os_error(
            nix::errno::Errno::EAFNOSUPPORT as i32
        )));
        assert!(no_ipv6(&Error::from(ErrorKind::AddrNotAvailable)));
        assert!(!no_ipv6(&Error::from(ErrorKind::AddrInUse)));
        assert!(!no_ipv6(&Error::from(ErrorKind::PermissionDenied)));
        // A port in use is said, not taken on IPv4 alone.
        let first = bind("[::]:0".parse().unwrap()).unwrap();
        let port = first.local_addr().unwrap().port();
        let again = bind(SocketAddr::new(
            std::net::Ipv6Addr::UNSPECIFIED.into(),
            port,
        ));
        assert_eq!(again.unwrap_err().kind(), ErrorKind::AddrInUse);
    }

    #[test]
    fn a_session_opened_over_https_is_renewed_for_https_only() {
        let users = Users::in_memory();
        users.create_first("ada", "made-up password").unwrap();
        let two_days_ago = NOW - 2 * 24 * 60 * 60;
        for secure in [true, false] {
            let token = (users
                .open_session("ada", two_days_ago, None, secure)
                .unwrap())
            .token;
            let cookie = format!("jukelet-session={token}");
            // A page's own GET sends no `Origin`: the session says how the page was loaded.
            let request = sent_from(
                "192.0.2.20:50000",
                "GET",
                "/api/v1/queries/node.overview",
                &[("host", "jukebox.lan:4000"), ("cookie", &cookie)],
                "",
            );
            let (_, _, headers) = answered_with_headers(Local::Trusted, users.clone(), request);
            let renewed = headers
                .get(axum::http::header::SET_COOKIE)
                .and_then(|value| value.to_str().ok())
                .expect("the renewed session's cookie");
            assert!(renewed.starts_with(&cookie), "{renewed}");
            assert_eq!(renewed.ends_with("; Secure"), secure, "{renewed}");
        }
    }

    #[test]
    fn a_signed_in_user_asks_as_itself_and_its_commands_carry_the_anti_forgery_token() {
        let users = Users::in_memory();
        users.create_first("ada", "made-up password").unwrap();
        users
            .create("bob", Role::Guest, "made-up password")
            .unwrap();
        let token = (users.open_session("bob", NOW, None, false).unwrap()).token;
        let hash = crate::users::session_hash(&token);
        // Kept for the whole test, as the headers of every request name them.
        let cookie: &'static str = Box::leak(format!("jukelet-session={token}").into_boxed_str());
        let anti_forgery: &'static str =
            Box::leak(crate::users::anti_forgery(&token).into_boxed_str());
        let bob = users
            .get("bob")
            .unwrap()
            .unwrap()
            .caller()
            .unwrap()
            .in_session(hash);
        let lan = |extra: &[(&'static str, &'static str)]| {
            let mut headers = vec![("host", "jukebox.lan:4000"), ("cookie", cookie)];
            headers.extend_from_slice(extra);
            headers
        };
        let send = |method, path, headers: &[(&str, &str)], body| {
            answered_by(
                Local::Trusted,
                users.clone(),
                sent_from("192.0.2.20:50000", method, path, headers, body),
            )
        };
        // A query needs the cookie only.
        let overview = send("GET", "/api/v1/queries/node.overview", &lan(&[]), "");
        assert_eq!(overview, (503, Some(bob.clone())));
        // A command needs the node's page as its origin and the session's token too: a guest may not press, which
        // the node is not asked.
        let origin = ("origin", "http://jukebox.lan:4000");
        let with = [origin, ("jukelet-anti-forgery", anti_forgery)];
        assert_eq!(
            send("POST", "/api/v1/commands/surface.press", &lan(&with), PRESS),
            (403, None)
        );
        assert_eq!(
            send(
                "POST",
                "/api/v1/commands/playback.stop",
                &lan(&with),
                r#"{"output": "tab"}"#
            ),
            (403, None)
        );
        let favourite = r#"{"profile": "family", "item": "radio:1", "favourite": true}"#;
        let refused = [
            lan(&[origin]),
            lan(&[("jukelet-anti-forgery", anti_forgery)]),
            lan(&[origin, ("jukelet-anti-forgery", "0000")]),
        ];
        for headers in refused {
            assert_eq!(
                send(
                    "POST",
                    "/api/v1/commands/favourite.set",
                    &headers,
                    favourite
                ),
                (403, None),
                "{headers:?}"
            );
        }
        // Signing out is a command of the session too, and ends it.
        let (status, caller) = send(
            "POST",
            "/api/v1/commands/session.sign-out",
            &lan(&with),
            "{}",
        );
        assert_eq!(
            (status, caller),
            (503, None),
            "asks the node whether it waits for its setup"
        );
        assert_eq!(users.session(&token, NOW), Ok(None));
        // A cookie of a session that ended is no one's, and is taken away.
        let (status, caller, headers) = answered_with_headers(
            Local::Trusted,
            users.clone(),
            sent_from(
                "192.0.2.20:50000",
                "GET",
                "/api/v1/queries/node.overview",
                &lan(&[]),
                "",
            ),
        );
        assert_eq!((status, caller), (401, None));
        assert_eq!(
            headers.get("set-cookie").unwrap(),
            "jukelet-session=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0"
        );
    }

    #[test]
    fn a_subscriber_of_the_stream_is_asked_as_the_local_caller() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let (node, inbox) = std::sync::mpsc::channel();
        let (changes, _) = tokio::sync::broadcast::channel::<Message>(1);
        let mut state = api(node, changes, Local::Trusted);
        state.access = Arc::new(Access::new(
            Users::in_memory(),
            address.port(),
            Local::Trusted,
            Network::Fixed(Vec::new()),
            held(),
        ));
        let router = router(state, Pages::None).into_make_service_with_connect_info::<SocketAddr>();
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let server = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                let serving = std::future::IntoFuture::into_future(axum::serve(listener, router));
                // Ending the runtime ends the open stream with it.
                tokio::select! {
                    _ = serving => {}
                    _ = stopped => {}
                }
            });
        });

        let stream = std::net::TcpStream::connect(address).unwrap();
        let (mut socket, _) =
            tungstenite::client(format!("ws://{address}/api/v1/stream"), stream).unwrap();
        socket
            .send(tungstenite::Message::Text(r#"{"topics": []}"#.into()))
            .unwrap();
        let Ok(Ask::By(caller, call)) = inbox.recv_timeout(Duration::from_secs(5)) else {
            panic!("the subscription asked the node for nothing");
        };
        let Call::Snapshot(_, answer) = *call else {
            panic!("the subscription did not ask for the state of its topics");
        };
        let _ = answer.send((0, Vec::new()));
        assert_eq!(*caller, Caller::local());

        drop(socket);
        let _ = stop.send(());
        server.join().unwrap();
    }
}
