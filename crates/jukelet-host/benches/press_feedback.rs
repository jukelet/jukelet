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
//! The pressed key is the last one of a full screen, the worst place: the node still sends a whole page when
//! one tile changes, in key order.
//!
//! It measures the **screen transition**: from the key event of a placement that opens another screen, or of
//! "back", to the last tile of the new screen being handed to the surface driver, on two screens that each fill
//! the grid. Warm is a screen the node has drawn before, cold one it has not.
//!
//! It also measures **configuration apply** for one placement: from the node being handed a configuration in
//! which the last placement of the screen has another label to the screen's tiles being handed to the surface
//! driver, which is all of [`Node::apply`]. Reading and validating the documents is not in it. Warm is a label
//! the node has drawn before, cold one it has not.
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
use jukelet_host::node::{Node, Plugins, Settings};
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::{AcceptedForms, Device as Speaker, Output, PlayRequest};
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::surface::{Device as Deck, Image, KeyGrid, Surface};
use jukelet_plugin_api::types::{Error, HttpStream, PlayableForm};
use jukelet_plugin_simulators::{Node as Entry, SimulatedOutput, SimulatedSource, VirtualSurface};
use std::cell::{Cell, RefCell};
use std::fmt::Write as _;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Budgets of the Full variant, 95th percentile.
const PRESS_FEEDBACK: Duration = Duration::from_millis(100);
const SCREEN_TRANSITION: Duration = Duration::from_millis(300);
const COMMAND_ACCEPT: Duration = Duration::from_millis(50);
const CONFIGURATION_APPLY: Duration = Duration::from_millis(500);

const WARM_SAMPLES: usize = 400;
const COLD_SAMPLES: usize = 40;

/// The key grids of the devices in the budgets: rows, columns, pixels of a key.
const GRIDS: [(u8, u8, u16); 3] = [(2, 3, 72), (3, 5, 72), (4, 8, 96)];

/// When the things the benchmark waits for happened.
#[derive(Default)]
struct Clock {
    /// The key whose image is the feedback: row and column.
    watched: Cell<(u8, u8)>,
    feedback: Cell<Option<Instant>>,
    accepted: Cell<Option<Instant>>,
}

/// A virtual surface that notes when the watched key was handed an image.
struct TimedSurface {
    inner: Rc<RefCell<VirtualSurface>>,
    clock: Rc<Clock>,
}

impl Surface for TimedSurface {
    fn devices(&mut self) -> Result<Vec<Deck>, Error> {
        self.inner.borrow_mut().devices()
    }

    fn set_key_image(
        &mut self,
        device: String,
        row: u8,
        column: u8,
        image: Image,
    ) -> Result<(), Error> {
        let result = self
            .inner
            .borrow_mut()
            .set_key_image(device, row, column, image);
        if (row, column) == self.clock.watched.get() && self.clock.feedback.get().is_none() {
            self.clock.feedback.set(Some(Instant::now()));
        }
        result
    }

    fn clear(&mut self, device: String) -> Result<(), Error> {
        self.inner.borrow_mut().clear(device)
    }
    fn set_brightness(&mut self, device: String, percent: u8) -> Result<(), Error> {
        self.inner.borrow_mut().set_brightness(device, percent)
    }
}

/// A simulated output that notes when it was handed a play request.
struct TimedOutput {
    inner: Rc<RefCell<SimulatedOutput>>,
    clock: Rc<Clock>,
}

impl Output for TimedOutput {
    fn devices(&mut self) -> Result<Vec<Speaker>, Error> {
        self.inner.borrow_mut().devices()
    }

    fn play(&mut self, device: String, request: PlayRequest) -> Result<(), Error> {
        self.clock.accepted.set(Some(Instant::now()));
        self.inner.borrow_mut().play(device, request)
    }

    fn stop(&mut self, device: String) -> Result<(), Error> {
        self.inner.borrow_mut().stop(device)
    }
}

/// The plugins of the benchmark, and the hands it keeps on the devices.
struct Bench {
    keys: usize,
    grid: (u8, u8, u16),
    clock: Rc<Clock>,
    surface: RefCell<Option<Rc<RefCell<VirtualSurface>>>>,
    output: RefCell<Option<Rc<RefCell<SimulatedOutput>>>>,
}

impl Plugins for Bench {
    fn source(&self, _: &Slug, _: &Settings) -> Result<Box<dyn Source>, String> {
        let tracks = (0..self.keys).map(|index| {
            let stream = PlayableForm::HttpStream(HttpStream {
                url: format!("http://stream.example/{index}.mp3"),
            });
            Entry::track(
                &format!("track-{index}"),
                &format!("Story number {index}"),
                stream,
            )
        });
        Ok(Box::new(SimulatedSource::new(tracks.collect())))
    }

    fn output(
        &self,
        _: &Slug,
        _: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        let accepts = AcceptedForms {
            http_schemes: vec!["http".into()],
            ..AcceptedForms::default()
        };
        let device = Speaker {
            id: "speaker".into(),
            name: "Speaker".into(),
            accepts,
        };
        let inner = Rc::new(RefCell::new(SimulatedOutput::new(vec![device], host)));
        *self.output.borrow_mut() = Some(inner.clone());
        Ok(Box::new(TimedOutput {
            inner,
            clock: self.clock.clone(),
        }))
    }

    fn surface(
        &self,
        _: &Slug,
        _: &Settings,
        host: Box<dyn HostEvents>,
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
        let inner = Rc::new(RefCell::new(VirtualSurface::new(vec![device], host)));
        *self.surface.borrow_mut() = Some(inner.clone());
        Ok(Box::new(TimedSurface {
            inner,
            clock: self.clock.clone(),
        }))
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

/// A started node on a grid, with the hands the benchmark needs.
struct Running {
    node: Node,
    plugins: Bench,
    keys: usize,
    clock: Rc<Clock>,
    surface: Rc<RefCell<VirtualSurface>>,
    output: Rc<RefCell<SimulatedOutput>>,
}

fn start(grid: (u8, u8, u16)) -> Running {
    let keys = usize::from(grid.0) * usize::from(grid.1);
    start_with(grid, &household(keys, None))
}

fn start_with(grid: (u8, u8, u16), document: &str) -> Running {
    let keys = usize::from(grid.0) * usize::from(grid.1);
    let config = parse(document, "the benchmark's household").expect("the household is valid");
    let plugins = Bench {
        keys,
        grid,
        clock: Rc::default(),
        surface: RefCell::default(),
        output: RefCell::default(),
    };
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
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
    /// Presses a key and returns how long the feedback and the play request took.
    fn press(&mut self, row: u8, column: u8) -> (Duration, Duration) {
        self.clock.watched.set((row, column));
        self.clock.feedback.set(None);
        self.clock.accepted.set(None);
        let pressed = Instant::now();
        self.surface
            .borrow_mut()
            .press("deck", row, column)
            .expect("the key exists");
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
        let last = self.surface.borrow().received("deck");
        self.clock.watched.set((row, column));
        self.clock.feedback.set(None);
        let pressed = Instant::now();
        self.surface
            .borrow_mut()
            .press("deck", row, column)
            .expect("the key exists");
        self.node.pump();
        let shown = self
            .clock
            .feedback
            .get()
            .expect("the last key was handed an image");
        assert_eq!(
            self.surface.borrow().received("deck") - last,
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
        let sent = self.surface.borrow().received("deck");
        let handed = Instant::now();
        let applied = self.node.apply(&config, &self.plugins);
        let took = handed.elapsed();
        assert_eq!(applied, Ok(true), "the change is applied");
        assert!(
            self.surface.borrow().received("deck") > sent,
            "the screen was handed to the surface"
        );
        took
    }

    /// Lets the simulated output start what it was asked for; not part of what is measured.
    fn settle(&mut self) {
        while self.output.borrow_mut().tick() {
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

        // Warm: the same two keys in turn, so every tile state has been drawn before.
        let mut running = start(grid);
        for key in [last, (0, 0), last, (0, 0)] {
            running.press(key.0, key.1);
            running.settle();
        }
        let mut warm = Sample {
            grid,
            cache: "warm",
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
