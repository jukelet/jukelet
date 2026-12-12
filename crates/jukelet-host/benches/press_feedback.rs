//! The press-feedback benchmark (NF-PERF-1, `docs/architecture/performance-budgets.md`).
//!
//! It runs flow 1 on the real node (configuration, core, renderer) with simulated devices that answer at once,
//! and measures, inside the node, the two things a listener feels:
//!
//! - **press feedback**: from the key event leaving the surface driver to the image of the pressed key, with
//!   its "starting" frame, being handed to the surface driver;
//! - **command accept**: from the same key event to the play request being handed to the output.
//!
//! Each is measured *warm*, when the tile has been drawn before, and *cold*, on a node that has never drawn it.
//! *Warm, steps* is warm on keys whose press runs a list of two steps, the volume and then the item (F-ACT-15), which
//! the core first runs on a copy of itself.
//! The pressed key is the last one of a full screen. The node sends a surface only the keys whose image changed,
//! in key order, but it composes and compares every tile of the page first.
//!
//! It measures the **screen transition**: from the key event of a placement that opens another screen, or of
//! "back", to the last tile of the new screen being handed to the surface driver, on two screens that each fill
//! the grid. Warm is a screen the node has drawn before, cold one it has not.
//!
//! It measures the **transition to a node of a source's tree** (F-EXP-9): a press on a placement that explores the
//! node that is a folder of as many stories as a node lists, to the last tile of its screen; the source's tree lists
//! its first page on the node's thread before the screen is drawn. Warm is into the node and back, cold the first
//! opening on a new node.
//!
//! It measures the **busy key of an awaited list** (ADR 0038): the same press when the tree does not answer at once,
//! as a source that asks its service on a thread of its own does, to the pressed key's busy image being handed to
//! the surface, within the budget of press feedback; the node's screen then comes when the tree answers. A list that
//! is there at once, as in the transition above, opens without the busy image.
//!
//! It measures the screen transition once more to a screen whose tiles show **pictures** from files (F-TILE-1):
//! cold is a screen never drawn whose pictures the image service has read, which is the most work a transition
//! does on the node's thread with pictures; until a picture is read its tile shows what stands in for it, which
//! costs what an emoji does. Apart from the budgets it reports how long the service takes from a node's start until
//! the pictures of every screen are read and drawn, on its own thread.
//!
//! It measures **the now-playing widget** (F-ACT-6) on a screen whose template holds it on the last key: press
//! feedback to the widget's image, which a press changes with the pressed key and sends after it, so that the busy
//! indicator is on both; and **a tick**, `Node::advance` by a tenth of a second while a start is under way, which is
//! when the core is handed time and composes every tile again, and which sends nothing because nothing changed. A
//! tick costs that much every tenth of a second only while something starts, or while a surface may dim.
//!
//! It also measures **configuration apply** for one placement: from the node being handed a configuration in
//! which the last placement of the screen has another label to the screen's tiles being handed to the surface
//! driver, which is all of [`Node::apply`]. Reading and validating the documents is not in it. Warm is a label
//! the node has drawn before, cold one it has not.
//!
//! The surface and the output live on threads of their own, as the program makes them (ADR 0042): every call the node
//! makes of them goes to their thread and back, and the key event leaves the surface on the surface's thread. The
//! source is called in place, on the node's thread, as its tree is held back through a handle of that thread.
//!
//! The run fails if the 95th percentile of a metric exceeds its budget for the Full variant. The budgets are
//! for a Raspberry Pi 4, and this runs wherever it is started, so on a build machine the check only catches a
//! regression of one or two orders of magnitude; the table is the result worth reading.
//!
//! ```sh
//! cargo bench -p jukelet-host --bench press_feedback
//! ```

use jukelet_domain::id::Slug;
use jukelet_host::config::parse;
use jukelet_host::node::{Apart, Fuse, Hand, Node, Plugins, Settings};
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::{AcceptedForms, Device as Speaker, Output, PlayRequest};
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::surface::{Device as Deck, Image, KeyGrid, Surface};
use jukelet_plugin_api::types::{Error, HttpStream, PlayableForm};
use jukelet_plugin_simulators::{
    Node as Entry, SimulatedOutput, SimulatedSource, Throttle, VirtualSurface,
};
use std::cell::RefCell;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Budgets of the Full variant, 95th percentile.
const PRESS_FEEDBACK: Duration = Duration::from_millis(100);
const SCREEN_TRANSITION: Duration = Duration::from_millis(300);
const COMMAND_ACCEPT: Duration = Duration::from_millis(50);
const CONFIGURATION_APPLY: Duration = Duration::from_millis(500);

const WARM_SAMPLES: usize = 400;
const COLD_SAMPLES: usize = 40;
/// Ticks of a tenth of a second while a start is under way: fewer than make it time out.
const TICKS: usize = 140;
const _: () = assert!((TICKS as u128) * 100 < jukelet_core::STARTING_TIMEOUT.as_millis());

/// The key grids of the devices in the budgets: rows, columns, pixels of a key.
const GRIDS: [(u8, u8, u16); 3] = [(2, 3, 72), (3, 5, 72), (4, 8, 96)];

/// When the things the benchmark waits for happened, noted on the threads of the surface and the output.
#[derive(Default)]
struct Clock {
    /// The key whose image is the feedback: row and column.
    watched: Noted<(u8, u8)>,
    feedback: Noted<Option<Instant>>,
    accepted: Noted<Option<Instant>>,
}

/// A value that one thread notes and another reads.
#[derive(Default)]
struct Noted<T>(Mutex<T>);

impl<T: Copy> Noted<T> {
    fn get(&self) -> T {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, value: T) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = value;
    }
}

/// A virtual surface that notes when the watched key was handed an image.
struct TimedSurface {
    inner: VirtualSurface,
    clock: Arc<Clock>,
}

impl Surface for TimedSurface {
    fn devices(&mut self) -> Result<Vec<Deck>, Error> {
        self.inner.devices()
    }

    fn set_key_image(
        &mut self,
        device: String,
        row: u8,
        column: u8,
        image: Image,
    ) -> Result<(), Error> {
        let result = self.inner.set_key_image(device, row, column, image);
        if (row, column) == self.clock.watched.get() && self.clock.feedback.get().is_none() {
            self.clock.feedback.set(Some(Instant::now()));
        }
        result
    }

    fn clear(&mut self, device: String) -> Result<(), Error> {
        self.inner.clear(device)
    }
    fn set_brightness(&mut self, device: String, percent: u8) -> Result<(), Error> {
        self.inner.set_brightness(device, percent)
    }
}

/// A simulated output that notes when it was handed a play request.
struct TimedOutput {
    inner: SimulatedOutput,
    clock: Arc<Clock>,
}

impl Output for TimedOutput {
    fn devices(&mut self) -> Result<Vec<Speaker>, Error> {
        self.inner.devices()
    }

    fn play(&mut self, device: String, request: PlayRequest) -> Result<(), Error> {
        self.clock.accepted.set(Some(Instant::now()));
        self.inner.play(device, request)
    }

    fn stop(&mut self, device: String) -> Result<(), Error> {
        self.inner.stop(device)
    }

    fn pause(&mut self, device: String) -> Result<(), Error> {
        self.inner.pause(device)
    }

    fn resume(&mut self, device: String) -> Result<(), Error> {
        self.inner.resume(device)
    }

    fn volume(&mut self, device: String) -> Result<u8, Error> {
        self.inner.volume(device)
    }

    fn set_volume(&mut self, device: String, percent: u8) -> Result<(), Error> {
        self.inner.set_volume(device, percent)
    }
}

/// The plugins of the benchmark, and the hands it keeps on the devices.
struct Bench {
    keys: usize,
    grid: (u8, u8, u16),
    clock: Arc<Clock>,
    surface: RefCell<Option<Hand<TimedSurface>>>,
    output: RefCell<Option<Hand<TimedOutput>>>,
    /// Holds the source's tree back, so that a list is awaited.
    throttle: Throttle,
}

impl Plugins for Bench {
    fn source(&self, _: &Slug, _: &Settings) -> Result<Box<dyn Source>, String> {
        let tracks = (0..self.keys).map(|index| {
            let stream = PlayableForm::HttpStream(HttpStream {
                url: format!("http://stream.example/{index}.mp3"),
                encoding: Default::default(),
                live: false,
            });
            Entry::track(
                &format!("track-{index}"),
                &format!("Story number {index}"),
                stream,
            )
        });
        // Beside them a folder of as many stories as a node lists, which the tree of the source has as a node.
        let stories = (0..EXPLORED).map(|index| {
            let stream = PlayableForm::HttpStream(HttpStream {
                url: format!("http://stream.example/explored-{index}.mp3"),
                encoding: Default::default(),
                live: false,
            });
            Entry::track(
                &format!("explored/{index}"),
                &format!("Explored story {index}"),
                stream,
            )
        });
        let folder = Entry::folder("explored", "Explored", stories.collect());
        Ok(Box::new(
            SimulatedSource::new(tracks.chain([folder]).collect())
                .with_throttle(self.throttle.clone()),
        ))
    }

    fn output(
        &self,
        _: &Slug,
        _: &Settings,
        _: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        unreachable!("the node makes an output with `fused_output`")
    }

    fn surface(
        &self,
        _: &Slug,
        _: &Settings,
        _: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String> {
        unreachable!("the node makes a surface with `fused_surface`")
    }

    fn fused_output(
        &self,
        _: &Slug,
        _: &Settings,
        host: Box<dyn HostEvents>,
        fuse: &Fuse,
    ) -> Result<Box<dyn Output>, String> {
        let accepts = AcceptedForms {
            http_schemes: vec!["http".into()],
            ..AcceptedForms::default()
        };
        let device = Speaker {
            id: "speaker".into(),
            name: "Speaker".into(),
            accepts,
            volume: false,
            announce: Default::default(),
            grouping: false,
            coordinator: None,
        };
        let clock = self.clock.clone();
        let output = Apart::make(fuse, move || {
            let inner = SimulatedOutput::new(vec![device], host);
            Ok(Box::new(TimedOutput { inner, clock }))
        })?;
        *self.output.borrow_mut() = Some(output.hand());
        Ok(Box::new(output))
    }

    fn fused_surface(
        &self,
        _: &Slug,
        _: &Settings,
        host: Box<dyn HostEvents>,
        fuse: &Fuse,
    ) -> Result<Box<dyn Surface>, String> {
        let (rows, columns, size) = self.grid;
        let keys = KeyGrid {
            rows,
            columns,
            image_width: size,
            image_height: size,
        };
        let device = Deck {
            id: "deck".into(),
            name: "Deck".into(),
            keys,
        };
        let clock = self.clock.clone();
        let surface = Apart::make(fuse, move || {
            let inner = VirtualSurface::new(vec![device], host);
            Ok(Box::new(TimedSurface { inner, clock }))
        })?;
        *self.surface.borrow_mut() = Some(surface.hand());
        Ok(Box::new(surface))
    }
}

/// A household whose one screen fills the grid: a placement with an icon on every key, named after its item.
/// With a `label`, the last placement is called that instead.
fn household(keys: usize, label: Option<&str>) -> String {
    let mut document = String::from(
        "schema: 1
sources: { library: { plugin: simulated-source } }
outputs: { room: { plugin: simulated-output } }
stations:
  bench:
    surfaces: [{ plugin: virtual-surface }]
    output: room/speaker
    default-profile: everyone
profiles: { everyone: { name: Everyone, home: stories } }
screens:
  stories:
    name: Stories
    placements:
",
    );
    for index in 0..keys {
        let label = match label {
            Some(label) if index + 1 == keys => format!(", label: \"{label}\""),
            _ => String::new(),
        };
        let _ = writeln!(
            document,
            "      story-{index}: {{ order: {index}, item: {{ source: library, path: track-{index} }}, icon: {{ emoji: \"📖\" }}{label} }}"
        );
    }
    document
}

/// A household as [`household`] whose every key runs two steps: the volume to 30, then its item (F-ACT-15).
fn with_steps(keys: usize) -> String {
    household(keys, None).replace(
        "icon: { emoji: \"📖\" }",
        "icon: { emoji: \"📖\" }, gestures: { press: [{ do: volume.set, with: { percent: 30 } }, { do: tile.default }] }",
    )
}

/// A household as [`household`] with one placement fewer, and a template whose slot at the bottom right holds the
/// now-playing widget, so that the screen fills the grid.
fn with_widget(keys: usize) -> String {
    household(keys - 1, None)
        + "household: { layout-template: player }
templates:
  player:
    slots:
      now: { anchor: bottom-right, widget: now-playing }
"
}

/// A household of two screens that each fill the grid: on `stories` the last key opens `more`, and on `more`
/// it goes back. The placements of `more` have labels of their own, so that none of its tiles is one of
/// `stories`.
fn two_screens(keys: usize) -> String {
    let mut document = household(keys - 1, None);
    let _ = writeln!(
        document,
        "      to-more: {{ order: {keys}, screen: more, icon: {{ emoji: \"📂\" }} }}\n  more:\n    name: More\n    \
         placements:"
    );
    for index in 0..keys - 1 {
        let _ = writeln!(
            document,
            "      more-{index}: {{ order: {index}, item: {{ source: library, path: track-{index} }}, label: \"More {index}\" }}"
        );
    }
    let _ = writeln!(
        document,
        "      back: {{ order: {keys}, action: nav.back }}"
    );
    document
}

/// How many entries the folder that the exploration transition opens has: as many as a node lists.
const EXPLORED: usize = jukelet_host::node::ENTRIES;

/// A household as [`household`] whose last key opens the node of the source's tree that is the folder of
/// [`EXPLORED`] stories.
fn exploring(keys: usize) -> String {
    // The samples open the node hundreds of times without time going by: the source's budget (D118) is set as high
    // as it goes, so that what is measured is the transition and not the wait for a request.
    let mut document = household(keys - 1, None).replace(
        "library: { plugin: simulated-source }",
        "library: { plugin: simulated-source, requests-per-second: 65535 }",
    );
    let _ = writeln!(
        document,
        "      explore: {{ order: {keys}, explore: library/explored, icon: {{ emoji: \"🔎\" }} }}"
    );
    document
}

/// A household of two screens as [`two_screens`], whose second screen shows a picture file on every placement, and
/// the folder with the pictures: photographs of 640 × 480 pixels as a household might put there, one a key.
fn with_pictures(keys: usize) -> (String, PathBuf) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("press-feedback-pictures");
    std::fs::create_dir_all(folder.join("tiles")).expect("the folder can be made");
    for index in 0..keys {
        let file = folder.join(format!("tiles/{index}.png"));
        if !file.exists() {
            std::fs::write(&file, photograph(index)).expect("the picture can be written");
        }
    }
    let mut document = two_screens(keys);
    for index in 0..keys - 1 {
        document = document.replacen(
            &format!("label: \"More {index}\" }}"),
            &format!("label: \"More {index}\", icon: {{ file: tiles/{index}.png }} }}"),
            1,
        );
    }
    (document, folder)
}

/// A PNG of 640 × 480 pixels with colours that differ from picture to picture.
fn photograph(seed: usize) -> Vec<u8> {
    let (width, height) = (640u32, 480u32);
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let value = (x * 7 + y * 13 + seed as u32 * 31) as u8;
            rgba.extend_from_slice(&[value, (x / 3) as u8, (y / 2) as u8, 255]);
        }
    }
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("PNG");
    writer.write_image_data(&rgba).expect("PNG");
    writer.finish().expect("PNG");
    file
}

/// How long a node may wait for its pictures.
const PATIENCE: Duration = Duration::from_secs(60);

/// A started node on a grid, with the hands the benchmark needs.
struct Running {
    node: Node,
    plugins: Bench,
    keys: usize,
    clock: Arc<Clock>,
    surface: Hand<TimedSurface>,
    output: Hand<TimedOutput>,
}

fn start(grid: (u8, u8, u16)) -> Running {
    let keys = usize::from(grid.0) * usize::from(grid.1);
    start_with(grid, &household(keys, None))
}

fn start_with(grid: (u8, u8, u16), document: &str) -> Running {
    start_in(grid, document, None)
}

fn start_in(grid: (u8, u8, u16), document: &str, folder: Option<&Path>) -> Running {
    let keys = usize::from(grid.0) * usize::from(grid.1);
    let config = parse(document, "the benchmark's household").expect("the household is valid");
    let plugins = Bench {
        keys,
        grid,
        clock: Arc::default(),
        surface: RefCell::default(),
        output: RefCell::default(),
        throttle: Throttle::default(),
    };
    let mut node = match folder {
        Some(folder) => Node::start_in(folder, &config, &plugins, None),
        None => Node::start(&config, &plugins, None),
    }
    .expect("the node starts");
    assert_eq!(
        node.take_log(),
        Vec::<String>::new(),
        "the node starts without complaints"
    );
    let surface = plugins
        .surface
        .borrow()
        .clone()
        .expect("the surface was created");
    let output = plugins
        .output
        .borrow()
        .clone()
        .expect("the output was created");
    Running {
        node,
        clock: plugins.clock.clone(),
        plugins,
        keys,
        surface,
        output,
    }
}

impl Running {
    /// Presses a key on the surface's thread and returns when the key event left the surface.
    fn press_key(&self, row: u8, column: u8) -> Instant {
        let pressed = self.surface.call("press", move |surface| {
            let pressed = Instant::now();
            surface.inner.press("deck", row, column).map(|()| pressed)
        });
        pressed
            .expect("the surface answers")
            .expect("the key exists")
    }

    /// How many images the surface was handed so far.
    fn received(&self) -> usize {
        (self
            .surface
            .call("received", |surface| surface.inner.received("deck")))
        .expect("the surface answers")
    }

    /// Presses a key and returns how long the feedback and the play request took.
    fn press(&mut self, row: u8, column: u8) -> (Duration, Duration) {
        self.clock.watched.set((row, column));
        self.clock.feedback.set(None);
        self.clock.accepted.set(None);
        let pressed = self.press_key(row, column);
        self.node.pump();
        let feedback = self
            .clock
            .feedback
            .get()
            .expect("the pressed key was handed an image");
        let accepted = self
            .clock
            .accepted
            .get()
            .expect("the output was handed a request");
        (feedback - pressed, accepted - pressed)
    }

    /// Presses a key that leads to another screen and returns how long it took until the last key, which is
    /// handed its image after all the others, was handed the image of the new screen.
    fn navigate(&mut self, row: u8, column: u8) -> Duration {
        let last = self.received();
        self.clock.watched.set((row, column));
        self.clock.feedback.set(None);
        let pressed = self.press_key(row, column);
        self.node.pump();
        let shown = self
            .clock
            .feedback
            .get()
            .expect("the last key was handed an image");
        assert_eq!(
            self.received() - last,
            self.keys,
            "the whole new screen was handed to the surface"
        );
        shown - pressed
    }

    /// Applies the household with its last placement called `label`, and returns how long the node took from
    /// being handed the configuration to having handed the screen to the surface.
    fn rename(&mut self, label: &str) -> Duration {
        let config = parse(
            &household(self.keys, Some(label)),
            "the benchmark's household",
        )
        .expect("the household is valid");
        let sent = self.received();
        let handed = Instant::now();
        let applied = self.node.apply(&config, &self.plugins);
        let took = handed.elapsed();
        assert_eq!(applied, Ok(true), "the change is applied");
        assert!(
            self.received() > sent,
            "the screen was handed to the surface"
        );
        took
    }

    /// Presses a key and returns how long it took until the watched key, `watch`, was handed an image.
    fn press_watching(&mut self, row: u8, column: u8, watch: (u8, u8)) -> Duration {
        self.clock.watched.set(watch);
        self.clock.feedback.set(None);
        let pressed = self.press_key(row, column);
        self.node.pump();
        let shown = self
            .clock
            .feedback
            .get()
            .expect("the watched key was handed an image");
        shown - pressed
    }

    /// Hands the node a tenth of a second, as the program's loop does, and returns how long that took.
    fn tick(&mut self) -> Duration {
        let begun = Instant::now();
        self.node.advance(Duration::from_millis(100));
        self.node.pump();
        begun.elapsed()
    }

    /// Lets the simulated output start what it was asked for; not part of what is measured.
    fn settle(&mut self) {
        while (self.output.call("tick", |output| output.inner.tick())).expect("the output answers")
        {
            self.node.pump();
        }
        self.node.pump();
    }
}

struct Sample {
    grid: (u8, u8, u16),
    cache: &'static str,
    feedback: Vec<Duration>,
    accept: Vec<Duration>,
}

/// The value below which 95 of 100 samples are.
fn percentile(samples: &mut [Duration], percent: usize) -> Duration {
    samples.sort();
    samples[(samples.len() * percent).div_ceil(100).saturating_sub(1)]
}

fn milliseconds(duration: Duration) -> String {
    format!("{:.3}", duration.as_secs_f64() * 1000.0)
}

fn main() -> ExitCode {
    let mut samples = Vec::new();
    let mut applies = Vec::new();
    let mut transitions = Vec::new();
    let mut explored = Vec::new();
    let mut awaited = Vec::new();
    let mut pictured = Vec::new();
    let mut read = Vec::new();
    let mut widgets = Vec::new();
    let mut ticks = Vec::new();
    for grid in GRIDS {
        // Screen transition. Warm: back and forth between two screens drawn before. Cold: the first opening of
        // a screen on a node that has drawn only the first one.
        let keys = usize::from(grid.0) * usize::from(grid.1);
        let last = (grid.0 - 1, grid.1 - 1);
        let mut running = start_with(grid, &two_screens(keys));
        running.navigate(last.0, last.1);
        running.navigate(last.0, last.1);
        let warm = (0..WARM_SAMPLES)
            .map(|_| running.navigate(last.0, last.1))
            .collect::<Vec<_>>();
        let cold = (0..COLD_SAMPLES)
            .map(|_| start_with(grid, &two_screens(keys)).navigate(last.0, last.1))
            .collect::<Vec<_>>();
        transitions.push((grid, "warm", warm));
        transitions.push((grid, "cold", cold));

        // The transition to a node of a source's tree (F-EXP-9, row E3 of milestone 0.3): the source lists the node
        // on the node's thread before the screen is drawn, a page of it. Warm: into the node and back, its tiles
        // drawn before. Cold: the first opening of the node.
        let mut running = start_with(grid, &exploring(keys));
        running.navigate(last.0, last.1);
        running.navigate(0, 0);
        let warm = (0..WARM_SAMPLES)
            .map(|_| {
                let took = running.navigate(last.0, last.1);
                running.navigate(0, 0);
                took
            })
            .collect::<Vec<_>>();
        let cold = (0..COLD_SAMPLES)
            .map(|_| start_with(grid, &exploring(keys)).navigate(last.0, last.1))
            .collect::<Vec<_>>();
        explored.push((grid, "warm", warm));
        explored.push((grid, "cold", cold));

        // The same press while the tree holds its answer back: the pressed key's busy image, and then, once the tree
        // answers, the node's screen. Each sample on a new node, as the node's screen is drawn once.
        let busy = (0..COLD_SAMPLES)
            .map(|_| {
                let mut running = start_with(grid, &exploring(keys));
                running.plugins.throttle.wait_to_explore(1);
                let handed = running.received();
                let took = running.press_watching(last.0, last.1, last);
                assert_eq!(
                    running.received() - handed,
                    1,
                    "only the pressed key's busy image is handed while the list is awaited"
                );
                running.plugins.throttle.wait_to_explore(0);
                let handed = running.received();
                let mut ticks = 0;
                while running.received() - handed < keys {
                    assert!(ticks < 200, "the node's screen comes when the tree answers");
                    running.tick();
                    ticks += 1;
                }
                took
            })
            .collect::<Vec<_>>();
        awaited.push((grid, busy));

        // The same with pictures on the second screen. Cold: the pictures were read, the tiles never drawn.
        let (document, folder) = with_pictures(keys);
        let started = |document: &str| {
            let mut running = start_in(grid, document, Some(&folder));
            assert!(
                running.node.wait_for_pictures(PATIENCE),
                "the pictures are read"
            );
            assert_eq!(
                running.node.take_log(),
                Vec::<String>::new(),
                "every picture can be shown"
            );
            running
        };
        let mut running = started(&document);
        running.navigate(last.0, last.1);
        running.navigate(last.0, last.1);
        let warm = (0..WARM_SAMPLES)
            .map(|_| running.navigate(last.0, last.1))
            .collect::<Vec<_>>();
        let cold = (0..COLD_SAMPLES)
            .map(|_| started(&document).navigate(last.0, last.1))
            .collect::<Vec<_>>();
        pictured.push((grid, "warm", warm));
        pictured.push((grid, "cold", cold));
        // Reading: from the start of a node to the pictures of every screen read, on the service's thread.
        let times = (0..COLD_SAMPLES / 4)
            .map(|_| {
                let begun = Instant::now();
                let mut running = start_in(grid, &document, Some(&folder));
                assert!(running.node.wait_for_pictures(PATIENCE));
                begun.elapsed()
            })
            .collect::<Vec<_>>();
        read.push((grid, times));

        // The widget. Feedback: the first two keys in turn, each started and played, until the widget's image of
        // each start has been drawn; then the time from a press to the widget's image. Tick: a press that is left
        // starting, and a tenth of a second at a time, for less than the timeout.
        let mut running = start_with(grid, &with_widget(keys));
        let widget = last;
        for key in [(0, 0), (0, 1), (0, 0), (0, 1)] {
            running.press_watching(key.0, key.1, widget);
            running.settle();
        }
        let feedback = (0..WARM_SAMPLES)
            .map(|index| {
                let key = if index % 2 == 0 { (0, 0) } else { (0, 1) };
                let took = running.press_watching(key.0, key.1, widget);
                running.settle();
                took
            })
            .collect::<Vec<_>>();
        widgets.push((grid, feedback));
        running.press_watching(0, 0, widget);
        let sent = running.received();
        let tick = (0..TICKS).map(|_| running.tick()).collect::<Vec<_>>();
        assert_eq!(
            running.received(),
            sent,
            "a tick in which nothing changes sends nothing"
        );
        ticks.push((grid, tick));

        // Configuration apply. Warm: two labels in turn, both drawn before. Cold: a label never drawn.
        let mut running = start(grid);
        running.rename("One name");
        running.rename("Another name");
        let warm = (0..WARM_SAMPLES / 2)
            .map(|index| running.rename(["One name", "Another name"][index % 2]))
            .collect::<Vec<_>>();
        let cold = (0..COLD_SAMPLES)
            .map(|index| running.rename(&format!("Name {index}")))
            .collect::<Vec<_>>();
        applies.push((grid, "warm", warm));
        applies.push((grid, "cold", cold));

        // Warm: the same two keys in turn, so every tile state has been drawn before. Then the same where every key
        // runs a list of steps, which the core first runs on a copy of itself (F-ACT-15).
        for (cache, document) in [
            ("warm", household(keys, None)),
            ("warm, steps", with_steps(keys)),
        ] {
            let mut running = start_with(grid, &document);
            for key in [last, (0, 0), last, (0, 0)] {
                running.press(key.0, key.1);
                running.settle();
            }
            let mut warm = Sample {
                grid,
                cache,
                feedback: Vec::new(),
                accept: Vec::new(),
            };
            for index in 0..WARM_SAMPLES {
                let key = if index % 2 == 0 { last } else { (0, 0) };
                let (feedback, accept) = running.press(key.0, key.1);
                // Only presses on the last key count: it is handed its image after all the others.
                if key == last {
                    warm.feedback.push(feedback);
                    warm.accept.push(accept);
                }
                running.settle();
            }
            samples.push(warm);
        }

        // Cold: a node that has drawn the screen once and never a "starting" tile.
        let mut cold = Sample {
            grid,
            cache: "cold",
            feedback: Vec::new(),
            accept: Vec::new(),
        };
        for _ in 0..COLD_SAMPLES {
            let mut running = start(grid);
            let (feedback, accept) = running.press(last.0, last.1);
            cold.feedback.push(feedback);
            cold.accept.push(accept);
        }
        samples.push(cold);
    }

    println!("### Press feedback and command accept\n");
    println!(
        "Flow 1 on the real node with simulated devices; times in milliseconds, measured inside the node.\n"
    );
    println!(
        "| Keys | Tile | Cache | Samples | Feedback p50 | Feedback p95 | Feedback max | Accept p50 | Accept p95 |"
    );
    println!("|---|---|---|---|---|---|---|---|---|");
    let mut within = true;
    for sample in &mut samples {
        let (rows, columns, size) = sample.grid;
        let feedback_95 = percentile(&mut sample.feedback, 95);
        let accept_95 = percentile(&mut sample.accept, 95);
        within &= feedback_95 <= PRESS_FEEDBACK && accept_95 <= COMMAND_ACCEPT;
        println!(
            "| {} | {size} px | {} | {} | {} | {} | {} | {} | {} |",
            u32::from(rows) * u32::from(columns),
            sample.cache,
            sample.feedback.len(),
            milliseconds(percentile(&mut sample.feedback, 50)),
            milliseconds(feedback_95),
            milliseconds(*sample.feedback.last().expect("there are samples")),
            milliseconds(percentile(&mut sample.accept, 50)),
            milliseconds(accept_95),
        );
    }
    println!("\n### Screen transition\n");
    println!(
        "A press that opens another screen of a full grid, or goes back, to the last tile of that screen being \
         handed to the surface; times in milliseconds.\n"
    );
    println!(
        "| Keys | Tile | Cache | Samples | Transition p50 | Transition p95 | Transition max |"
    );
    println!("|---|---|---|---|---|---|---|");
    for (grid, cache, times) in &mut transitions {
        let (rows, columns, size) = *grid;
        let transition_95 = percentile(times, 95);
        within &= transition_95 <= SCREEN_TRANSITION;
        println!(
            "| {} | {size} px | {cache} | {} | {} | {} | {} |",
            u32::from(rows) * u32::from(columns),
            times.len(),
            milliseconds(percentile(times, 50)),
            milliseconds(transition_95),
            milliseconds(*times.last().expect("there are samples")),
        );
    }
    println!("\n### Screen transition to a node of a tree\n");
    println!(
        "A press that opens the node of a source's tree that is a folder of {EXPLORED} stories, to the last tile of its \
         screen being handed to the surface: the source's first page is listed on the node's thread; times in \
         milliseconds.\n"
    );
    println!(
        "| Keys | Tile | Cache | Samples | Transition p50 | Transition p95 | Transition max |"
    );
    println!("|---|---|---|---|---|---|---|");
    for (grid, cache, times) in &mut explored {
        let (rows, columns, size) = *grid;
        let transition_95 = percentile(times, 95);
        within &= transition_95 <= SCREEN_TRANSITION;
        println!(
            "| {} | {size} px | {cache} | {} | {} | {} | {} |",
            u32::from(rows) * u32::from(columns),
            times.len(),
            milliseconds(percentile(times, 50)),
            milliseconds(transition_95),
            milliseconds(*times.last().expect("there are samples")),
        );
    }
    println!("\n### Busy key of an awaited list\n");
    println!(
        "The same press while the source's tree does not answer at once, to the pressed key's busy image being \
         handed to the surface; the node's screen comes when the tree answers. Cold, each sample on a new node; times \
         in milliseconds.\n"
    );
    println!("| Keys | Tile | Samples | Feedback p50 | Feedback p95 | Feedback max |");
    println!("|---|---|---|---|---|---|");
    for (grid, times) in &mut awaited {
        let (rows, columns, size) = *grid;
        let feedback_95 = percentile(times, 95);
        within &= feedback_95 <= PRESS_FEEDBACK;
        println!(
            "| {} | {size} px | {} | {} | {} | {} |",
            u32::from(rows) * u32::from(columns),
            times.len(),
            milliseconds(percentile(times, 50)),
            milliseconds(feedback_95),
            milliseconds(*times.last().expect("there are samples")),
        );
    }
    println!("\n### Screen transition to pictures\n");
    println!(
        "As above, to a screen whose tiles show pictures from PNG files of 640 × 480 pixels; cold is a screen never \
         drawn whose pictures were read. Reading: from a node's start until the pictures of every screen are read \
         on the image service's thread, which no budget covers; times in milliseconds.\n"
    );
    println!(
        "| Keys | Tile | Cache | Samples | Transition p50 | Transition p95 | Transition max |"
    );
    println!("|---|---|---|---|---|---|---|");
    for (grid, cache, times) in &mut pictured {
        let (rows, columns, size) = *grid;
        let transition_95 = percentile(times, 95);
        within &= transition_95 <= SCREEN_TRANSITION;
        println!(
            "| {} | {size} px | {cache} | {} | {} | {} | {} |",
            u32::from(rows) * u32::from(columns),
            times.len(),
            milliseconds(percentile(times, 50)),
            milliseconds(transition_95),
            milliseconds(*times.last().expect("there are samples")),
        );
    }
    println!();
    println!("| Keys | Pictures | Samples | Reading p50 | Reading max |");
    println!("|---|---|---|---|---|");
    for (grid, times) in &mut read {
        let (rows, columns, _) = *grid;
        let keys = u32::from(rows) * u32::from(columns);
        println!(
            "| {keys} | {} | {} | {} | {} |",
            keys - 1,
            times.len(),
            milliseconds(percentile(times, 50)),
            milliseconds(*times.last().expect("there are samples")),
        );
    }
    println!("\n### The now-playing widget\n");
    println!(
        "A screen whose template holds the widget on its last key. Feedback: from a press on a key that plays to \
         the widget's image, with the busy indicator, being handed to the surface, warm. Tick: `Node::advance` by \
         0.1 s while a start is under way, which sends nothing; times in milliseconds.\n"
    );
    println!(
        "| Keys | Tile | Samples | Feedback p50 | Feedback p95 | Feedback max | Tick samples | Tick p50 | Tick p95 | \
         Tick max |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|");
    for ((grid, feedback), (_, tick)) in widgets.iter_mut().zip(&mut ticks) {
        let (rows, columns, size) = *grid;
        let feedback_95 = percentile(feedback, 95);
        within &= feedback_95 <= PRESS_FEEDBACK;
        println!(
            "| {} | {size} px | {} | {} | {} | {} | {} | {} | {} | {} |",
            u32::from(rows) * u32::from(columns),
            feedback.len(),
            milliseconds(percentile(feedback, 50)),
            milliseconds(feedback_95),
            milliseconds(*feedback.last().expect("there are samples")),
            tick.len(),
            milliseconds(percentile(tick, 50)),
            milliseconds(percentile(tick, 95)),
            milliseconds(*tick.last().expect("there are samples")),
        );
    }
    println!("\n### Configuration apply (one placement)\n");
    println!(
        "A configuration with one changed label, from the node being handed it to the screen being handed to \
         the surface; times in milliseconds.\n"
    );
    println!("| Keys | Tile | Cache | Samples | Apply p50 | Apply p95 | Apply max |");
    println!("|---|---|---|---|---|---|---|");
    for (grid, cache, times) in &mut applies {
        let (rows, columns, size) = *grid;
        let apply_95 = percentile(times, 95);
        within &= apply_95 <= CONFIGURATION_APPLY;
        println!(
            "| {} | {size} px | {cache} | {} | {} | {} | {} |",
            u32::from(rows) * u32::from(columns),
            times.len(),
            milliseconds(percentile(times, 50)),
            milliseconds(apply_95),
            milliseconds(*times.last().expect("there are samples")),
        );
    }
    println!(
        "\nBudgets of the Full variant on a Raspberry Pi 4, 95th percentile: press feedback {} ms, command accept \
         {} ms, screen transition {} ms, configuration apply {} ms.",
        PRESS_FEEDBACK.as_millis(),
        COMMAND_ACCEPT.as_millis(),
        SCREEN_TRANSITION.as_millis(),
        CONFIGURATION_APPLY.as_millis()
    );
    if within {
        println!("Every 95th percentile above is within them on this machine.");
        ExitCode::SUCCESS
    } else {
        println!("**A 95th percentile above exceeds its budget on this machine.**");
        ExitCode::FAILURE
    }
}
