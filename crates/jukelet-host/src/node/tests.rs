//! What the node does when the renderer refuses a tile. No tile the configuration can describe is refused by
//! the renderer, so these tests put a renderer that refuses one in its place.

use super::*;
use crate::caller::Caller;
use crate::config::parse;
use jukelet_api::Kind;
use jukelet_api::audit::{Audited, Log as AuditLog};
use jukelet_api::error::ErrorKind;
use jukelet_api::node::{FailedInstance, InstanceKind, RestartPlugin};
use jukelet_api::surface::Screen;
use jukelet_domain::tile::Live;
use jukelet_plugin_api::output::Device as Speaker;
use jukelet_plugin_api::surface::Device as Deck;
use jukelet_plugin_simulators::{
    Fault, Faults, Faulty, SimulatedIntegration, SimulatedOutput, VirtualSurface,
};
use jukelet_render::RenderError;
use std::cell::RefCell;
use std::rc::Rc;

const HOUSEHOLD: &str = "
schema: 1
outputs: { room: { plugin: simulated-output } }
stations:
  home:
    surfaces: [{ plugin: virtual-surface }]
    output: room/speaker
    default-profile: everyone
profiles: { everyone: { name: Everyone, home: music } }
screens:
  music:
    name: Music
    placements:
      a: { order: 1, label: Radio }
      b: { order: 2, label: Kind of Blue }
      c: { order: 3, label: Bajki }
      d: { order: 4, label: Jazz }
";

/// A simulated output, a virtual deck of 2 × 3 keys and a simulated integration, which the test keeps a hand on, the
/// integration with the settings it was made with and the faults it is made to have.
#[derive(Default)]
struct Simulated {
    deck: RefCell<Option<Rc<RefCell<VirtualSurface>>>>,
    bridge: RefCell<Option<Made>>,
    /// How many turns the eager integration was given.
    turns: Rc<std::cell::Cell<u32>>,
    /// What the simulated integration panics with as it is made, if it does.
    breaking: RefCell<Option<String>>,
}

/// An integration that asks the node to switch the profile at every turn.
struct Eager {
    host: Box<dyn HostApi>,
    turns: Rc<std::cell::Cell<u32>>,
}

impl Integration for Eager {
    fn changed(&mut self, _: String) {}
    fn answered(&mut self, _: u64, _: Result<String, String>) {}
    fn poll(&mut self) {
        self.turns.set(self.turns.get() + 1);
        let input = r#"{"station":"home","profile":"everyone"}"#;
        self.host
            .command("station.switch-profile".into(), input.into());
    }
}

/// The integration the node was handed, the settings it was made with and the faults it is made to have.
type Made = (Rc<RefCell<SimulatedIntegration>>, Settings, Faults);

/// The integration, lent to the node.
struct Bridge(Rc<RefCell<SimulatedIntegration>>);

impl Integration for Bridge {
    fn changed(&mut self, event: String) {
        self.0.borrow_mut().changed(event)
    }
    fn answered(&mut self, request: u64, answer: Result<String, String>) {
        self.0.borrow_mut().answered(request, answer)
    }
    fn poll(&mut self) {
        self.0.borrow_mut().poll()
    }
}

/// The deck, lent to the node.
struct Lent(Rc<RefCell<VirtualSurface>>);

impl Surface for Lent {
    fn devices(&mut self) -> Result<Vec<Deck>, PluginError> {
        self.0.borrow_mut().devices()
    }
    fn set_key_image(
        &mut self,
        device: String,
        row: u8,
        column: u8,
        image: Image,
    ) -> Result<(), PluginError> {
        self.0
            .borrow_mut()
            .set_key_image(device, row, column, image)
    }
    fn clear(&mut self, device: String) -> Result<(), PluginError> {
        self.0.borrow_mut().clear(device)
    }
    fn set_brightness(&mut self, device: String, percent: u8) -> Result<(), PluginError> {
        self.0.borrow_mut().set_brightness(device, percent)
    }
}

impl Plugins for Simulated {
    fn source(&self, plugin: &Slug, _: &Settings) -> Result<Box<dyn Source>, String> {
        Err(format!("no source '{plugin}' here"))
    }

    fn output(
        &self,
        _: &Slug,
        _: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        let speaker = Speaker {
            id: "speaker".into(),
            name: "Speaker".into(),
            accepts: Default::default(),
            volume: false,
            announce: Default::default(),
            grouping: false,
            coordinator: None,
        };
        Ok(Box::new(SimulatedOutput::new(vec![speaker], host)))
    }

    fn surface(
        &self,
        _: &Slug,
        _: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String> {
        let keys = KeyGrid {
            rows: 2,
            columns: 3,
            image_width: 72,
            image_height: 72,
        };
        let deck = Deck {
            id: "deck".into(),
            name: "Deck".into(),
            keys,
        };
        let deck = Rc::new(RefCell::new(VirtualSurface::new(vec![deck], host)));
        *self.deck.borrow_mut() = Some(deck.clone());
        Ok(Box::new(Lent(deck)))
    }

    fn integration(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostApi>,
    ) -> Result<Box<dyn Integration>, String> {
        if plugin.as_str() == "eager-integration" {
            let turns = self.turns.clone();
            return Ok(Box::new(Eager { host, turns }));
        }
        // One that refuses its settings and quotes them, as a plugin may quote a setting it cannot read.
        if plugin.as_str() == "quoting-integration" {
            return Err(format!(
                "these settings will not do: {}",
                serde_json::Value::Object(settings.clone())
            ));
        }
        if plugin.as_str() != "simulated-integration" {
            return Err(format!("no integration '{plugin}' here"));
        }
        if let Some(said) = self.breaking.borrow().as_deref() {
            panic!("{said}");
        }
        let bridge = Rc::new(RefCell::new(SimulatedIntegration::new(host)));
        let faults = Faults::new();
        *self.bridge.borrow_mut() = Some((bridge.clone(), settings.clone(), faults.clone()));
        Ok(Box::new(Faulty::new(Box::new(Bridge(bridge)), faults)))
    }

    /// `telling-integration` on a thread of its own, with the setting `password`; the others as `integration`
    /// makes them.
    fn fused_integration(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostApi>,
        fuse: &Fuse,
    ) -> Result<Box<dyn Integration>, String> {
        if plugin.as_str() != "telling-integration" {
            return self.integration(plugin, settings, host);
        }
        let password = (settings.get("password"))
            .and_then(|password| password.as_str())
            .unwrap_or_default()
            .to_owned();
        let telling = Apart::make(fuse, move || {
            Ok(Box::new(Telling(password)) as Box<dyn Integration>)
        })?;
        Ok(Box::new(telling))
    }
}

/// An integration that panics at its first turn and again as it is dropped, each time saying the password it was
/// handed, as a plugin may say what it could not use.
struct Telling(String);

impl Integration for Telling {
    fn changed(&mut self, _: String) {}
    fn answered(&mut self, _: u64, _: Result<String, String>) {}
    fn poll(&mut self) {
        panic!("refused {}", self.0);
    }
}

impl Drop for Telling {
    fn drop(&mut self) {
        panic!("still refused {}", self.0);
    }
}

impl Simulated {
    /// The integration the node was handed last.
    fn bridge(&self) -> Rc<RefCell<SimulatedIntegration>> {
        let bridge = self.bridge.borrow();
        bridge
            .as_ref()
            .expect("the node made the integration")
            .0
            .clone()
    }
}

/// The renderer, except that it refuses every tile labelled "Kind of Blue", as it would a text it cannot shape.
fn refusing(
    tile: &Tile,
    picture: Option<&Picture>,
    profile: &Profile,
    theme: &Theme,
    fonts: &FontSet,
) -> Result<jukelet_render::Image, RenderError> {
    if tile.label == "Kind of Blue" {
        return Err(RenderError::Shaping(harfrust::ShapeError::DirectionUnset));
    }
    render(tile, picture, profile, theme, fonts)
}

fn drawn(tile: &Tile) -> Image {
    image_of(
        &render(
            tile,
            None,
            &Profile::new(72),
            &Theme::default(),
            &FontSet::bundled(),
        )
        .unwrap(),
    )
}

/// A tile that cannot be rendered keeps its key: the keys after it stay where they are in what the API says, the
/// deck is sent an empty key with the tile's frame in its place, and the log says why, once (found by the review
/// of A3: the key was left out, and a client that presses by position pressed the next one).
#[test]
fn a_tile_that_cannot_be_rendered_keeps_its_key_in_what_the_api_says() {
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let deck = plugins.deck.borrow().clone().unwrap();
    node.renderer = refusing;
    node.rendered.clear();
    node.take_log();

    let tiles: Vec<Tile> = ["Radio", "Kind of Blue", "Bajki", "Jazz", "", ""]
        .into_iter()
        .map(|label| Tile {
            label: label.into(),
            live: if label == "Kind of Blue" {
                Live::Playing
            } else {
                Live::Idle
            },
            ..Tile::default()
        })
        .collect();
    let music: ScreenId = "music".parse().unwrap();
    let surface = SurfaceId(1);
    node.show(surface, &music, 0, 1, tiles.clone());

    let deck_key = "deck".parse().unwrap();
    let shown = node
        .screen(&Caller::local(), &Screen { surface: deck_key })
        .unwrap();
    let labels: Vec<&str> = shown.keys.iter().map(|key| key.label.as_str()).collect();
    assert_eq!(labels, ["Radio", "Kind of Blue", "Bajki", "Jazz", "", ""]);
    assert_eq!(shown.keys[1].text, "Kind of Blue, playing");
    let empty_but_playing = Tile {
        live: Live::Playing,
        ..Tile::default()
    };
    assert_eq!(
        deck.borrow().image("deck", 0, 1),
        Some(&drawn(&empty_but_playing))
    );
    assert_eq!(shown.keys[1].tile, api::hash(&drawn(&empty_but_playing)));
    assert_eq!(
        deck.borrow().image("deck", 0, 2),
        Some(&drawn(&tiles[2])),
        "the key after it shows its own tile"
    );
    let log = node.take_log();
    assert_eq!(log.len(), 1, "{log:?}");
    assert!(
        log[0].contains("Kind of Blue") && log[0].contains("empty key"),
        "{log:?}"
    );

    // What cannot be rendered is kept like what can: it is not tried, and said, again.
    node.show(surface, &music, 0, 1, tiles.clone());
    assert_eq!(node.take_log(), Vec::<String>::new());
    assert_eq!(node.screens[&surface], shown);
}

/// A PNG file of 8 × 8 pixels in a colour of `shade`.
fn png_file(shade: u8) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, 8, 8);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&[shade, 100, 50, 255].repeat(64))
        .unwrap();
    writer.finish().unwrap();
    file
}

/// A household whose one screen shows the picture files `files`.
fn with_pictures(files: &[String]) -> String {
    let mut document = HOUSEHOLD.split("screens:").next().unwrap().to_owned();
    document.push_str("screens:\n  music:\n    name: Music\n    placements:\n");
    for (index, file) in files.iter().enumerate() {
        document.push_str(&format!(
            "      p{index}: {{ order: {index}, label: L{index}, icon: {{ file: {file} }} }}\n"
        ));
    }
    document
}

/// A fresh folder for a test of this module.
/// A folder of a test, removed when the test ends.
struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(name: &str) -> Scratch {
    let folder =
        std::env::temp_dir().join(format!("jukelet-node-tests-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    Scratch(folder)
}

const PATIENCE: Duration = Duration::from_secs(20);

/// The images served to clients and the tiles kept drawn stay bounded by what is in use while a picture file
/// changes again and again, and while configurations come and go each with another picture (found by the review
/// of B4: both grew by one or two entries for each).
#[test]
fn the_kept_images_and_tiles_are_bounded_by_what_is_in_use() {
    let scratch = scratch("bounded");
    let folder = &scratch.0;
    std::fs::write(folder.join("a.png"), png_file(0)).unwrap();
    let plugins = Simulated::default();
    let config = parse(&with_pictures(&["a.png".into()]), "home.yaml").unwrap();
    let mut node = Node::start_in(folder, &config, &plugins, None).unwrap();
    assert!(node.wait_for_pictures(PATIENCE));
    let (images, rendered) = (node.images.len(), node.rendered.len());

    for shade in 1..=20 {
        std::fs::write(folder.join("a.png"), png_file(shade)).unwrap();
        node.advance(crate::pictures::LOOK);
        assert!(node.wait_for_pictures(PATIENCE));
    }
    assert!(
        node.images.len() <= images + 1,
        "{} images",
        node.images.len()
    );
    assert!(
        node.rendered.len() <= rendered + 1,
        "{} tiles",
        node.rendered.len()
    );

    for index in 0..20 {
        let file = format!("p{index}.png");
        std::fs::write(folder.join(&file), png_file(index)).unwrap();
        let config = parse(&with_pictures(&[file]), "home.yaml").unwrap();
        assert_eq!(node.apply(&config, &plugins), Ok(true));
        assert!(node.wait_for_pictures(PATIENCE));
    }
    assert!(
        node.images.len() <= images + 2,
        "{} images",
        node.images.len()
    );
    assert!(
        node.rendered.len() <= rendered + 2,
        "{} tiles",
        node.rendered.len()
    );
    // What is shown is still served.
    let shown = node.screens.values().next().unwrap();
    assert!(
        shown
            .keys
            .iter()
            .all(|key| node.tile(&Caller::local(), &key.tile).is_some())
    );
}

/// A deck that is unplugged and plugged in again is a new surface; what the old one showed is forgotten (found by
/// the review of B4: one entry stayed for every replug).
#[test]
fn an_unplugged_surface_leaves_nothing_behind() {
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let deck = plugins.deck.borrow().clone().unwrap();
    for _ in 0..5 {
        deck.borrow_mut().unplug("deck");
        node.pump();
        assert!(node.screens.is_empty() && node.sent.is_empty());
        deck.borrow_mut().plug("deck");
        node.pump();
        assert_eq!((node.screens.len(), node.sent.len()), (1, 1));
    }
}

/// A surface whose grid the test changes while it stays attached, as a device that comes back with other keys.
#[derive(Default)]
struct Regridding {
    grid: Rc<std::cell::Cell<(u8, u8)>>,
    sent: Rc<RefCell<Vec<(u8, u8)>>>,
    host: Rc<RefCell<Option<Box<dyn HostEvents>>>>,
}

struct Regridded {
    grid: Rc<std::cell::Cell<(u8, u8)>>,
    sent: Rc<RefCell<Vec<(u8, u8)>>>,
}

impl Surface for Regridded {
    fn devices(&mut self) -> Result<Vec<Deck>, PluginError> {
        let (rows, columns) = self.grid.get();
        let keys = KeyGrid {
            rows,
            columns,
            image_width: 72,
            image_height: 72,
        };
        Ok(vec![Deck {
            id: "deck".into(),
            name: "Deck".into(),
            keys,
        }])
    }
    fn set_key_image(
        &mut self,
        _: String,
        row: u8,
        column: u8,
        _: Image,
    ) -> Result<(), PluginError> {
        self.sent.borrow_mut().push((row, column));
        Ok(())
    }
    fn clear(&mut self, _: String) -> Result<(), PluginError> {
        Ok(())
    }
    fn set_brightness(&mut self, _: String, _: u8) -> Result<(), PluginError> {
        Err(PluginError::NotSupported)
    }
}

impl Plugins for Regridding {
    fn source(&self, plugin: &Slug, settings: &Settings) -> Result<Box<dyn Source>, String> {
        Simulated::default().source(plugin, settings)
    }
    fn output(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        Simulated::default().output(plugin, settings, host)
    }
    fn surface(
        &self,
        _: &Slug,
        _: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String> {
        *self.host.borrow_mut() = Some(host);
        Ok(Box::new(Regridded {
            grid: self.grid.clone(),
            sent: self.sent.clone(),
        }))
    }
}

/// A key is sent an image only when its image changes, so what a key took is forgotten when the surface's grid
/// changes: the same tiles in the same order are at other places of another grid, and every key is sent again.
#[test]
fn a_surface_with_another_grid_is_sent_every_key_again() {
    let plugins = Regridding::default();
    plugins.grid.set((2, 3));
    let mut node = Node::start(&parse(HOUSEHOLD, "home.yaml").unwrap(), &plugins, None).unwrap();
    assert_eq!(plugins.sent.borrow().len(), 6);
    plugins.sent.borrow_mut().clear();

    plugins.grid.set((3, 2));
    plugins
        .host
        .borrow_mut()
        .as_mut()
        .unwrap()
        .devices_changed();
    node.pump();
    let mut sent = plugins.sent.borrow().clone();
    sent.sort();
    assert_eq!(sent, [(0, 0), (0, 1), (1, 0), (1, 1), (2, 0), (2, 1)]);
}

/// A shift changed again and again draws nothing and keeps nothing more: it moves only what the deck is sent, so the
/// tiles kept drawn, the images served and what each key took stay as many as there are keys (D14).
#[test]
fn many_shifts_keep_nothing_more() {
    let with_shift = |right: i16, down: i16| {
        let document = HOUSEHOLD.replacen(
            "    default-profile: everyone\n",
            &format!(
                "    default-profile: everyone\n    shift: {{ right: {right}, down: {down} }}\n"
            ),
            1,
        );
        parse(&document, "home.yaml").unwrap()
    };
    let plugins = Simulated::default();
    let mut node = Node::start(&with_shift(0, 0), &plugins, None).unwrap();
    let (images, rendered) = (node.images.len(), node.rendered.len());
    let deck = plugins.deck.borrow().clone().unwrap();
    for right in -8..=8 {
        for down in [-8, 0, 8] {
            node.apply(&with_shift(right, down), &plugins).unwrap();
        }
    }
    assert_eq!(node.images.len(), images, "images served");
    assert_eq!(node.rendered.len(), rendered, "tiles kept drawn");
    let taken: Vec<usize> = node.taken.values().map(Vec::len).collect();
    assert_eq!(taken, [6], "one entry for each key of the deck");
    // The last shift is what the deck has.
    let shown = node.screens.values().next().unwrap();
    let served = node.images[&shown.keys[0].tile].clone();
    assert_eq!(
        deck.borrow().image("deck", 0, 0),
        Some(&for_device(
            served,
            Shift { right: 8, down: 8 },
            node.theme.background
        ))
    );
}

/// A container or a codec that an output declares and that is no name is passed over and named, so that the log can
/// say why items in that encoding are not played (found by the review of C1).
#[test]
fn words_an_output_declares_that_are_no_names_are_told_apart() {
    let declared = ["aac".to_owned(), "AAC".to_owned(), "mp3".to_owned()];
    let (known, unknown) = words(&declared);
    let known: Vec<String> = known.iter().map(ToString::to_string).collect();
    assert_eq!(known, ["aac", "mp3"]);
    assert_eq!(unknown, ["AAC"]);
}

/// A store whose medium has failed: it reads and keeps nothing.
struct Broken;

impl Store for Broken {
    fn get(&self, _: &str, _: &str) -> Result<Option<Vec<u8>>, StoreError> {
        Err(StoreError::Failed("the card is gone".into()))
    }
    fn scan(&self, _: &str, _: &str, _: usize) -> Result<Vec<Record>, StoreError> {
        Err(StoreError::Failed("the card is gone".into()))
    }
    fn read(
        &self,
        _: &str,
        _: u64,
        _: usize,
    ) -> Result<Vec<jukelet_core::storage::Entry>, StoreError> {
        Err(StoreError::Failed("the card is gone".into()))
    }
    fn last(&self, _: &str) -> Result<u64, StoreError> {
        Err(StoreError::Failed("the card is gone".into()))
    }
    fn purge(&mut self) -> Result<jukelet_core::storage::Purge, StoreError> {
        Err(StoreError::Failed("the card is gone".into()))
    }
    fn apply(&mut self, _: Vec<jukelet_core::storage::Write>) -> Result<Vec<u64>, StoreError> {
        Err(StoreError::Failed("the card is gone".into()))
    }
}

#[test]
fn a_collection_is_read_whole_however_many_records_it_has() {
    let mut store = MemoryStore::default();
    let keys: Vec<String> = (0..SCAN * 2 + 3)
        .map(|number| format!("{number:04}"))
        .collect();
    let batch = (keys.iter())
        .map(|key| jukelet_core::storage::Write::Put {
            collection: "progress".into(),
            key: key.clone(),
            value: vec![1],
        })
        .collect();
    store.apply(batch).unwrap();

    let records = read_whole(&store, "progress").unwrap();

    let read: Vec<&String> = records.iter().map(|record| &record.key).collect();
    assert_eq!(read, keys.iter().collect::<Vec<_>>());
    assert_eq!(read_whole(&store, "nothing").unwrap(), []);
}

#[test]
fn a_store_that_fails_is_said_and_the_core_is_told() {
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulated::default();
    let folder = std::env::temp_dir();
    let mut node = Node::start_keeping(&folder, Box::new(Broken), &config, &plugins, None).unwrap();
    node.take_log();
    node.take_events();

    // What the node does with an `Effect::Store` the core gives, and with a collection it cannot read at the start.
    let batch = vec![jukelet_core::storage::Write::Append {
        journal: "audit".into(),
        entry: vec![1],
    }];
    // The core is given back the writes it lost, so that it writes again only what was not kept.
    let mut failed = Vec::new();
    node.keep(batch.clone(), &mut failed);
    assert_eq!(
        failed,
        [(
            "the store failed: the card is gone".to_owned(),
            batch.clone()
        )]
    );
    node.take_log();
    node.carry_out(vec![CoreOutput::Effect(Effect::Store { batch })], true);
    node.restore(&["progress"]);

    let log = node.take_log();
    assert!(
        log.iter().any(|line| line
            .contains("the node's state was not kept: the store failed: the card is gone")),
        "{log:?}"
    );
    assert!(
        log.iter()
            .any(|line| line.contains("the node's state 'progress' could not be read")),
        "{log:?}"
    );
    // The core was told, by the node itself.
    assert!(node.take_events().contains(&Event::StateNotKept {
        reason: "the store failed: the card is gone".into()
    }));

    // A batch that fails while the core answers a failure is said and not told again.
    let batch = vec![jukelet_core::storage::Write::Append {
        journal: "audit".into(),
        entry: vec![2],
    }];
    node.carry_out(vec![CoreOutput::Effect(Effect::Store { batch })], false);
    assert!(node.take_events().is_empty());
    assert_eq!(node.take_log().len(), 1);
}

/// The journal of blocked interactions keeps every entry of the last 90 days, and older ones only while it has no more
/// than a thousand (D83 of the plan of 0.2); a query gives a hundred at a time.
#[test]
fn the_journal_of_blocked_interactions_keeps_ninety_days_or_a_thousand() {
    const DAY: u64 = 24 * 60 * 60 * 1000;
    let now = 1_800_000_000_000;
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulated::default();
    let first = |node: &mut Node| {
        let station = config.stations[0].key.clone();
        (node.station_blocked(
            &Caller::local(),
            &jukelet_api::station::Blocked {
                station,
                after: None,
            },
        ))
        .unwrap()
        .blocked
    };

    // A thousand old entries, then two now: past a thousand, the oldest go.
    let mut node = Node::start(&config, &plugins, None).unwrap();
    for seconds in 1..=1002 {
        let at = match seconds {
            1..=1000 => now - 200 * DAY + u64::from(seconds),
            _ => now,
        };
        node.journal_blocked_at(
            config.stations[0].key.clone(),
            Blocking::Locked { seconds },
            at,
            &mut Vec::new(),
        );
    }
    let blocked = first(&mut node);
    assert_eq!(blocked.len(), 100);
    assert_eq!(blocked[0].position, 3);
    assert_eq!(blocked[0].what, Blocking::Locked { seconds: 3 });

    // Entries of the last 90 days all stay, however many.
    let mut node = Node::start(&config, &plugins, None).unwrap();
    for seconds in 1..=1002 {
        let at = now - 10 * DAY + u64::from(seconds);
        node.journal_blocked_at(
            config.stations[0].key.clone(),
            Blocking::Locked { seconds },
            at,
            &mut Vec::new(),
        );
    }
    assert_eq!(first(&mut node)[0].position, 1);

    // Old ones go only as far as the thousand, and not past the first of the last 90 days.
    let mut node = Node::start(&config, &plugins, None).unwrap();
    for seconds in 1..=5 {
        let at = now - 100 * DAY + u64::from(seconds);
        node.journal_blocked_at(
            config.stations[0].key.clone(),
            Blocking::Locked { seconds },
            at,
            &mut Vec::new(),
        );
    }
    for seconds in 6..=1003 {
        let at = now - DAY + u64::from(seconds);
        node.journal_blocked_at(
            config.stations[0].key.clone(),
            Blocking::Locked { seconds },
            at,
            &mut Vec::new(),
        );
    }
    // 1003 entries: the three oldest go, and the other two old ones stay within the thousand.
    assert_eq!(first(&mut node)[0].position, 4);
    for seconds in 1004..=1010 {
        node.journal_blocked_at(
            config.stations[0].key.clone(),
            Blocking::Locked { seconds },
            now,
            &mut Vec::new(),
        );
    }
    // Past them, the recent ones are not dropped.
    assert_eq!(first(&mut node)[0].position, 6);
    let log = node.take_log();
    assert!(log.is_empty(), "{log:?}");

    // An entry from a clock that was ahead does not keep every entry behind it: it counts as old.
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.journal_blocked_at(
        config.stations[0].key.clone(),
        Blocking::Locked { seconds: 1 },
        now + 3650 * DAY,
        &mut Vec::new(),
    );
    for seconds in 2..=1001 {
        let at = now - 200 * DAY + u64::from(seconds);
        node.journal_blocked_at(
            config.stations[0].key.clone(),
            Blocking::Locked { seconds },
            at,
            &mut Vec::new(),
        );
    }
    node.journal_blocked_at(
        config.stations[0].key.clone(),
        Blocking::Locked { seconds: 1002 },
        now,
        &mut Vec::new(),
    );
    assert_eq!(first(&mut node)[0].position, 3);

    // A clock that has not been set keeps the thousand alone.
    let mut node = Node::start(&config, &plugins, None).unwrap();
    for seconds in 1..=1002 {
        node.journal_blocked_at(
            config.stations[0].key.clone(),
            Blocking::Locked { seconds },
            u64::from(seconds),
            &mut Vec::new(),
        );
    }
    assert_eq!(first(&mut node)[0].position, 3);
    assert!(node.take_log().is_empty());
}

/// A blocked interaction the store does not take is said, and the core is told, as every state not kept is.
#[test]
fn a_blocked_interaction_not_journaled_is_said_and_told() {
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulated::default();
    let folder = std::env::temp_dir();
    let mut node = Node::start_keeping(&folder, Box::new(Broken), &config, &plugins, None).unwrap();
    node.take_log();
    let mut failed = Vec::new();
    node.journal_blocked(
        config.stations[0].key.clone(),
        Blocking::Locked { seconds: 60 },
        &mut failed,
    );
    // A journal of the node's own: the core is told that none of its writes was lost.
    assert_eq!(
        failed,
        [("the store failed: the card is gone".to_owned(), Vec::new())]
    );
    let log = node.take_log();
    assert!(
        log.iter()
            .any(|line| line.contains("a blocked interaction was not journaled")),
        "{log:?}"
    );
}

/// The audit trail keeps every entry of the last 90 days, and older ones only while it has no more than a thousand,
/// as the journal of blocked interactions does; `audit.log` reads it a hundred at a time.
#[test]
fn the_audit_trail_is_kept_as_the_journal_of_blocked_interactions_and_read_in_pages() {
    use jukelet_api::audit::{Audited, Log, Who};
    const DAY: u64 = 24 * 60 * 60 * 1000;
    let now = 1_800_000_000_000;
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulated::default();
    let signed_in = |number: u64| Audited::SignedIn {
        source: "streaming".parse().unwrap(),
        account: format!("account-{number}"),
    };
    let read = |node: &mut Node, after: Option<u64>| {
        node.audit_log(&Caller::local(), &Log { after }).unwrap()
    };

    // A thousand old entries, then two now: past a thousand, the oldest go.
    let mut node = Node::start(&config, &plugins, None).unwrap();
    for number in 1..=1002 {
        let at = match number {
            1..=1000 => now - 200 * DAY + number,
            _ => now,
        };
        node.audit_at(&Caller::local(), signed_in(number), at);
    }
    let first = read(&mut node, None);
    assert_eq!(first.entries.len(), 100);
    assert_eq!(first.entries[0].position, 3);
    assert_eq!(first.entries[0].who, Who::Local);
    assert_eq!(first.entries[0].what, signed_in(3));
    assert_eq!(first.entries[0].at, "2026-06-29T08:00:00Z");
    assert_eq!(first.entries[0].confidence, None);
    assert_eq!(first.more_after, Some(102));
    // Page after page to the end: the last full page may have more after it, and the next says there is none.
    let mut positions: Vec<u64> = first.entries.iter().map(|entry| entry.position).collect();
    let mut after = first.more_after;
    while let Some(from) = after {
        let page = read(&mut node, Some(from));
        positions.extend(page.entries.iter().map(|entry| entry.position));
        after = page.more_after;
    }
    assert_eq!(positions, (3..=1002).collect::<Vec<_>>());
    assert!(read(&mut node, Some(1002)).entries.is_empty());

    // Entries of the last 90 days all stay, however many.
    let mut node = Node::start(&config, &plugins, None).unwrap();
    for number in 1..=1002 {
        node.audit_at(&Caller::local(), signed_in(number), now - 10 * DAY + number);
    }
    assert_eq!(read(&mut node, None).entries[0].position, 1);
    let log = node.take_log();
    assert!(log.is_empty(), "{log:?}");
}

/// An entry of the audit trail that cannot be read is passed over and said; the others are given.
#[test]
fn an_entry_of_the_audit_trail_that_cannot_be_read_is_passed_over() {
    use jukelet_api::audit::{Audited, Log};
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let signed_out = Audited::SignedOut {
        source: "streaming".parse().unwrap(),
        account: "family".into(),
    };
    assert_eq!(node.audit(&Caller::local(), signed_out.clone()), Some(1));
    node.store
        .apply(vec![jukelet_core::storage::Write::Append {
            journal: crate::audit::JOURNAL.into(),
            entry: b"{\"at\":1}".to_vec(),
        }])
        .unwrap();
    assert_eq!(node.audit(&Caller::local(), signed_out.clone()), Some(3));
    node.take_log();
    let trail = node.audit_log(&Caller::local(), &Log::default()).unwrap();
    let read: Vec<(u64, &Audited)> = (trail.entries.iter())
        .map(|entry| (entry.position, &entry.what))
        .collect();
    assert_eq!(read, [(1, &signed_out), (3, &signed_out)]);
    assert_eq!(trail.more_after, None);
    let log = node.take_log();
    assert_eq!(log.len(), 1, "{log:?}");
    assert!(
        log[0].starts_with("the entry 2 of the audit trail cannot be read"),
        "{log:?}"
    );
}

/// An entry of the audit trail the store does not take is said, and the core is told, as every state not kept is; the
/// node's call says it was not written, for whoever made the change to answer so.
#[test]
fn an_entry_of_the_audit_trail_not_written_is_said_and_told() {
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulated::default();
    let folder = std::env::temp_dir();
    let mut node = Node::start_keeping(&folder, Box::new(Broken), &config, &plugins, None).unwrap();
    node.take_log();
    node.take_events();
    let written = node.audit(
        &Caller::local(),
        jukelet_api::audit::Audited::SignedOut {
            source: "streaming".parse().unwrap(),
            account: "family".into(),
        },
    );
    assert_eq!(written, None);
    let log = node.take_log();
    assert!(
        log.iter().any(|line| line
            == "an entry of the audit trail was not written: the store failed: the card is gone"),
        "{log:?}"
    );
    assert!(node.take_events().contains(&Event::StateNotKept {
        reason: "the store failed: the card is gone".into()
    }));
}

/// The node runs every station of its configuration: the overview names them, and the queries of each answer for it
/// (row A5 of the plan of 0.2).
#[test]
fn the_overview_names_every_station_and_each_answers_for_itself() {
    let mut config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let mut kitchen = config.stations[0].clone();
    kitchen.key = "kitchen".parse().unwrap();
    // A station of its own: no surface of the other's, and another device of the output (D84).
    kitchen.surfaces.clear();
    kitchen.device = "kitchen".into();
    config.stations.push(kitchen);
    let plugins = Simulated::default();
    let node = Node::start(&config, &plugins, None).unwrap();
    let names: Vec<String> = node
        .overview(&Caller::local())
        .unwrap()
        .stations
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(names, ["home", "kitchen"]);
    let asked = |station: &str| {
        node.station_profile(
            &Caller::local(),
            &jukelet_api::station::Profile {
                station: station.parse().unwrap(),
            },
        )
    };
    assert_eq!(asked("home").unwrap().station.to_string(), "home");
    assert_eq!(asked("kitchen").unwrap().station.to_string(), "kitchen");
    assert_eq!(
        asked("garage").unwrap_err().reason.as_deref(),
        Some("no-such-station")
    );
}

/// A surface that the configuration moves to another station, or to another place among a station's surfaces, takes
/// the place it has there now, so that two surfaces of a station never share a name (found by the review of A5).
#[test]
fn a_moved_surface_takes_its_new_place() {
    let two = "
schema: 1
outputs: { room: { plugin: simulated-output } }
stations:
  home:
    surfaces: [{ plugin: virtual-surface, settings: { n: 1 } }]
    output: room/speaker
    default-profile: everyone
  kitchen:
    surfaces: [{ plugin: virtual-surface, settings: { n: 2 } }]
    output: room/kitchen
    default-profile: everyone
profiles: { everyone: { name: Everyone, home: music } }
screens: { music: { name: Music } }
";
    let one = two
        .replacen(
            "surfaces: [{ plugin: virtual-surface, settings: { n: 1 } }]",
            "surfaces: [{ plugin: virtual-surface, settings: { n: 1 } }, { plugin: virtual-surface, settings: { n: 2 } }]",
            1,
        )
        .replacen(
            "  kitchen:\n    surfaces: [{ plugin: virtual-surface, settings: { n: 2 } }]\n    output: room/kitchen\n    \
             default-profile: everyone\n",
            "",
            1,
        );
    let plugins = Simulated::default();
    let mut node = Node::start(&parse(two, "home.yaml").unwrap(), &plugins, None).unwrap();

    assert_eq!(
        node.apply(&parse(&one, "home.yaml").unwrap(), &plugins),
        Ok(true)
    );

    let mut places: Vec<(String, String)> = (node.surfaces.values())
        .map(|surface| (surface.station.to_string(), surface.place.clone()))
        .collect();
    places.sort();
    assert_eq!(
        places,
        [
            ("home".to_owned(), "virtual-surface/0".to_owned()),
            ("home".to_owned(), "virtual-surface/1".to_owned()),
        ]
    );
}

/// The answer of `station.blocked` passes over the entries of other stations and reads on until it is full or the
/// journal ends, so that a page that is not full has all there is (found by the review of A5).
#[test]
fn the_blocked_interactions_of_a_station_are_found_past_those_of_others() {
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let (home, other) = (config.stations[0].key.clone(), "other".parse().unwrap());
    let now = 1_800_000_000_000;
    let mut failed = Vec::new();
    node.journal_blocked_at(
        home.clone(),
        Blocking::Locked { seconds: 1 },
        now,
        &mut failed,
    );
    for seconds in 0..250 {
        let what = Blocking::Locked { seconds };
        node.journal_blocked_at(Clone::clone(&other), what, now, &mut failed);
    }
    node.journal_blocked_at(
        home.clone(),
        Blocking::Locked { seconds: 2 },
        now,
        &mut failed,
    );
    assert!(failed.is_empty());

    let first = node
        .station_blocked(
            &Caller::local(),
            &jukelet_api::station::Blocked {
                station: home.clone(),
                after: None,
            },
        )
        .unwrap()
        .blocked;
    let seconds: Vec<u32> = (first.iter())
        .map(|entry| match entry.what {
            Blocking::Locked { seconds } => seconds,
            _ => unreachable!("only locks were journaled"),
        })
        .collect();
    assert_eq!(seconds, [1, 2]);
    let after = node.station_blocked(
        &Caller::local(),
        &jukelet_api::station::Blocked {
            station: home,
            after: Some(first[1].position),
        },
    );
    assert!(after.unwrap().blocked.is_empty());
}

#[test]
fn a_span_is_said_in_its_largest_unit_and_the_next() {
    assert_eq!(super::span(400), "400 ms");
    assert_eq!(super::span(40_000), "40 s");
    assert_eq!(super::span(125_000), "2 min 5 s");
    assert_eq!(super::span(7_500_000), "2 h 5 min");
    assert_eq!(super::span(90_000_000), "1 day 1 h");
    assert_eq!(super::span(730 * 86_400_000), "730 days 0 h");
}

/// A synchronised clock that stands at a time.
struct StandingClock(u64);

impl crate::clock::Clock for StandingClock {
    fn read(&self) -> crate::clock::WallClock {
        crate::clock::WallClock {
            unix_ms: self.0,
            synchronised: true,
        }
    }
}

/// A blocked interaction is stamped with the time service's time and its confidence (D104), and before the node has
/// read a clock with the system's time and none.
#[test]
fn a_blocked_interaction_is_stamped_with_the_time_service() {
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let station = config.stations[0].key.clone();
    node.journal_blocked(
        station.clone(),
        Blocking::Locked { seconds: 1 },
        &mut Vec::new(),
    );
    node.use_clock(Box::new(StandingClock(1_800_000_000_000)));
    node.advance(READ_CLOCK_EVERY);
    node.journal_blocked(
        station.clone(),
        Blocking::Locked { seconds: 2 },
        &mut Vec::new(),
    );
    let blocked = (node.station_blocked(
        &Caller::local(),
        &jukelet_api::station::Blocked {
            station,
            after: None,
        },
    ))
    .unwrap()
    .blocked;
    assert_eq!(blocked[0].confidence, None);
    assert_eq!(blocked[1].at, "2027-01-15T08:00:00Z");
    assert_eq!(
        blocked[1].confidence,
        Some(jukelet_api::rules::Confidence::Trusted)
    );
}

/// The rule log is kept as the journal of blocked interactions is (D104): ninety days, or a thousand entries; a query
/// gives a hundred at a time, of the station and the rule asked for.
#[test]
fn the_rule_log_is_kept_and_read_as_the_journal_of_blocked_interactions() {
    use jukelet_api::rules::{Log, RuleDid};
    use jukelet_core::rule_log::{Entry, JOURNAL, What};
    const DAY: u64 = 24 * 60 * 60 * 1000;
    let now = 1_800_000_000_000;
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.use_clock(Box::new(StandingClock(now)));
    node.advance(READ_CLOCK_EVERY);
    let fired = |rule: &str, station: &str| What::Fired {
        rule: rule.parse().unwrap(),
        station: station.parse().unwrap(),
    };
    let append = |at: u64, what: What| jukelet_core::storage::Write::Append {
        journal: JOURNAL.into(),
        entry: serde_json::to_vec(&Entry {
            at: Some(at),
            confidence: Some(jukelet_core::time::Confidence::Trusted),
            what,
        })
        .unwrap(),
    };
    // A thousand old entries, then two now, in two steps: past a thousand, the oldest go.
    let old: Vec<_> = (0..1000)
        .map(|n| append(now - 200 * DAY + n, fired("evening", "home")))
        .collect();
    node.carry_out(vec![CoreOutput::Effect(Effect::Store { batch: old })], true);
    let batch = vec![
        append(now, fired("morning", "home")),
        append(now, fired("evening", "other")),
    ];
    node.carry_out(vec![CoreOutput::Effect(Effect::Store { batch })], true);
    let all = node
        .rules_log(&Caller::local(), &Log::default())
        .unwrap()
        .entries;
    assert_eq!(all.len(), 100);
    assert_eq!(all[0].position, 3);
    // Of one rule, and of one station.
    let morning = node
        .rules_log(
            &Caller::local(),
            &Log {
                rule: Some("morning".parse().unwrap()),
                ..Log::default()
            },
        )
        .unwrap()
        .entries;
    assert_eq!(morning.len(), 1);
    assert_eq!(morning[0].position, 1001);
    assert!(
        matches!(&morning[0].what, RuleDid::Fired { rule, .. } if rule.to_string() == "morning")
    );
    let after = node
        .rules_log(
            &Caller::local(),
            &Log {
                after: Some(1001),
                ..Log::default()
            },
        )
        .unwrap()
        .entries;
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].position, 1002);
    // One answer reads a thousand entries at most, and says where to read on.
    let rare = |after: Option<u64>| Log {
        after,
        rule: Some("rare".parse().unwrap()),
        ..Log::default()
    };
    let first = node.rules_log(&Caller::local(), &rare(None)).unwrap();
    assert_eq!((first.entries.len(), first.more_after), (0, Some(1002)));
    let next = node
        .rules_log(&Caller::local(), &rare(first.more_after))
        .unwrap();
    assert_eq!((next.entries.len(), next.more_after), (0, None));
    // A full answer says where the next begins.
    assert_eq!(
        node.rules_log(&Caller::local(), &Log::default())
            .unwrap()
            .more_after,
        Some(102)
    );
    // A station the configuration does not have is a filter as any other: its entries stay in the log.
    let other = node
        .rules_log(
            &Caller::local(),
            &Log {
                station: Some("other".parse().unwrap()),
                ..Log::default()
            },
        )
        .unwrap()
        .entries;
    assert_eq!(other.len(), 1);
    assert_eq!(other[0].position, 1002);
}

/// A rule asked for in `rules.log` gives also the actions of other rules that it held or refused, and the scenes one
/// of whose steps it held or refused.
#[test]
fn the_rule_log_of_a_rule_has_what_it_held_for_other_rules() {
    use jukelet_api::rules::Log;
    use jukelet_core::rule_log::{Entry, JOURNAL, Outcome, Reason, Step, What};
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let acted = |outcome| What::Acted {
        rule: "evening".parse().unwrap(),
        station: "home".parse().unwrap(),
        action: "volume.set".into(),
        outcome,
        scene: None,
        steps: Vec::new(),
    };
    let batch = [
        acted(Outcome::Done),
        acted(Outcome::Held {
            to: 25,
            rule: Some("quiet".parse().unwrap()),
        }),
        What::Acted {
            rule: "evening".parse().unwrap(),
            station: "home".parse().unwrap(),
            action: "scene.run".into(),
            outcome: Outcome::Done,
            scene: Some("good-night".parse().unwrap()),
            steps: vec![Step {
                action: "play".into(),
                outcome: Outcome::Refused {
                    reason: Reason::Restricted,
                    rule: Some("no-songs".parse().unwrap()),
                },
            }],
        },
    ]
    .into_iter()
    .map(|what| jukelet_core::storage::Write::Append {
        journal: JOURNAL.into(),
        entry: serde_json::to_vec(&Entry {
            at: None,
            confidence: None,
            what,
        })
        .unwrap(),
    })
    .collect();
    node.carry_out(vec![CoreOutput::Effect(Effect::Store { batch })], true);
    let mut of = |rule: &str| {
        let query = Log {
            rule: Some(rule.parse().unwrap()),
            ..Log::default()
        };
        let entries = node.rules_log(&Caller::local(), &query).unwrap().entries;
        entries
            .iter()
            .map(|entry| entry.position)
            .collect::<Vec<_>>()
    };
    assert_eq!(of("evening"), [1, 2, 3]);
    assert_eq!(of("quiet"), [2]);
    assert_eq!(of("no-songs"), [3]);
}

/// What a plugin or a library said of a failure may hold the address it was asked for: the log shows every address in
/// a line without what grants access to it (NF-OBS-2, F-CFG-6).
#[test]
fn every_address_in_a_line_of_the_log_is_shown_without_its_secrets() {
    let mut log = Log::default();
    log.push("the stream could not be opened: Bad URI http://listener:pa55@radio.example/live?token=s3cr3t".into());
    log.trace(
        "the output took https://cdn.example/a/9b2e7c4e-1f0a-4c8e-9d3b-2a6f5e4d3c2b/play".into(),
    );
    log.extend(["a plugin said: ftp://u:p/w@files.example/x.mp3 failed".to_owned()]);
    let lines: Vec<String> = log.lines.into_iter().map(|(_, line)| line).collect();
    assert_eq!(
        lines,
        [
            "the stream could not be opened: Bad URI http://…@radio.example/live?…",
            "the output took https://cdn.example/a/9b2e7c4e…/play",
            "a plugin said: ftp://…@files.example/x.mp3 failed",
        ]
    );
}

/// A program that takes only what went wrong keeps the last lines that follow presses, not all of them.
#[test]
fn the_lines_that_follow_presses_are_kept_to_a_number_until_taken() {
    let mut log = Log::default();
    log.push("something went wrong".into());
    for line in 0..Log::TRACED + 3 {
        log.trace(format!("press {line}"));
    }
    let lines = log.take();
    assert_eq!(lines.len(), 1 + 1 + Log::TRACED);
    assert_eq!(
        lines[0],
        (
            true,
            "3 lines that follow presses were not taken in time and are left out".to_owned()
        )
    );
    assert_eq!(lines[1], (false, "something went wrong".to_owned()));
    assert_eq!(lines[2], (true, "press 3".to_owned()));
    assert_eq!(log.take(), []);
}

/// A queue that ends at an entry whose account streams on another output says so once, as the queue's end, and not
/// again as a refused press of the key that began the queue; a press refused for it is said as one.
#[test]
fn a_queue_that_ends_at_a_busy_account_says_so_once() {
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.take_log();
    let item = ItemId::derive(&"simulated-source".parse().unwrap(), "songs/2");
    node.titles.insert(item, "Second song".into());
    let busy = jukelet_core::Refusal::AccountBusy {
        source: "streaming".parse().unwrap(),
        account: "family".parse().unwrap(),
        output: "downstairs/tab".parse().unwrap(),
    };
    let refused = |surface| {
        CoreOutput::Event(Event::PlayRefused {
            surface,
            item,
            reason: busy.clone(),
        })
    };

    let ended = CoreOutput::Event(Event::QueueEnded {
        output: "room/speaker".parse().unwrap(),
        item,
        reason: busy.clone(),
    });
    node.carry_out(vec![refused(Some(jukelet_core::SurfaceId(0))), ended], true);
    assert_eq!(
        node.take_log(),
        [
            "the queue on 'room/speaker' ended before 'Second song': the account 'family' of the source 'streaming' \
             streams on 'downstairs/tab'"
        ]
    );

    node.carry_out(vec![refused(Some(jukelet_core::SurfaceId(0)))], true);
    node.carry_out(vec![refused(None)], true);
    assert_eq!(
        node.take_log(),
        [
            "'Second song' would stream with the account 'family' of the source 'streaming', which streams on \
             'downstairs/tab'; the key was refused",
            "'Second song' would stream with the account 'family' of the source 'streaming', which streams on \
             'downstairs/tab'; a rule's action did not play it",
        ]
    );
}

#[test]
fn a_node_identifier_is_drawn_at_random_and_never_zero() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    let given = |value: u64| {
        move |bytes: &mut [u8]| {
            bytes.copy_from_slice(&value.to_le_bytes());
            Ok(())
        }
    };
    let (node, said) = drawn_identifier(given(0x0123_4567_89ab_cdef), now);
    assert_eq!((node, said), (NodeId::new(0x0123_4567_89ab_cdef), None));
    assert_eq!(drawn_identifier(given(0), now).0, NodeId::new(1));
}

#[test]
fn without_random_bytes_the_clock_makes_the_node_identifier() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_nanos(1_800_000_000_123_456_789);
    let (node, said) = drawn_identifier(|_| Err(getrandom::Error::UNSUPPORTED), now);
    assert_eq!(node, NodeId::new(1_800_000_000_123_456_789));
    let said = said.expect("the log says so");
    assert!(said.contains("no random bytes"), "{said}");
}

/// The household with an integration.
fn bridged(settings: &str) -> String {
    format!("{HOUSEHOLD}integrations:\n  bridge: {{ plugin: simulated-integration{settings} }}\n")
}

/// The kind of each event handed, with the key of what it is of.
fn kinds(events: &[String]) -> Vec<String> {
    (events.iter())
        .map(|event| {
            let event: serde_json::Value = serde_json::from_str(event).unwrap();
            let of = ["surface", "playing", "profiles"]
                .iter()
                .find_map(|field| event.get(*field))
                .map(|of| match of {
                    serde_json::Value::String(surface) => surface.clone(),
                    of => (of.get("output").or(of.get("station")))
                        .and_then(|key| key.as_str())
                        .unwrap_or_default()
                        .to_owned(),
                })
                .unwrap_or_default();
            format!("{} {of}", event["event"].as_str().unwrap())
        })
        .collect()
}

/// An integration is handed the state the node reported first, one event of each surface, output and station, then
/// what changes; what it asks is performed at the next step as the integration's caller and answered, and what it may
/// not ask, does not name or names wrongly is refused as the API refuses it (contract 0.17).
#[test]
fn an_integration_follows_the_node_and_is_answered() {
    let config = parse(&bridged(""), "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    // As the server does: the changes of the start are the state of the first subscription.
    let start: Vec<String> = (node.take_changes().iter())
        .map(|event| serde_json::to_string(event).unwrap())
        .collect();
    node.pump();
    let bridge = plugins.bridge();
    let handed = bridge.borrow_mut().take_changes();
    let mut expected: Vec<String> = Vec::new();
    for (event, kind) in start.iter().zip(kinds(&start)) {
        match kinds(&expected).iter().position(|known| *known == kind) {
            Some(at) => expected[at] = event.clone(),
            None => expected.push(event.clone()),
        }
    }
    assert!(
        !expected.is_empty(),
        "the node reported its state at the start"
    );
    assert_eq!(handed, expected, "the state, one event of each");

    // A change of the configuration that keeps the integration as it was keeps its instance, which is handed what
    // changed.
    let renamed = bridged("").replace("name: Music", "name: Songs");
    node.apply(&parse(&renamed, "home.yaml").unwrap(), &plugins)
        .unwrap();
    node.pump();
    assert!(Rc::ptr_eq(&bridge, &plugins.bridge()), "the same instance");
    let handed = bridge.borrow_mut().take_changes();
    assert!(
        (handed.iter()).any(|event| event.contains("surface-changed") && event.contains("Songs")),
        "{handed:?}"
    );

    let asks = [
        (Kind::Query, "station.profile", r#"{"station":"home"}"#),
        (
            Kind::Command,
            "station.switch-profile",
            r#"{"station":"home","profile":"everyone"}"#,
        ),
        (Kind::Command, "config.change", r#"{"set":[]}"#),
        (Kind::Query, "account.notices", "{}"),
        (Kind::Command, "playback.volume", "{}"),
        (Kind::Command, "station.profile", r#"{"station":"home"}"#),
        (Kind::Query, "station.profile", "[]"),
    ];
    for (kind, name, input) in asks {
        bridge.borrow_mut().send(kind, name, input);
    }
    node.pump();
    let answers = bridge.borrow_mut().take_answers();
    let said: Vec<(u64, &str, String)> = (answers.iter())
        .map(|(request, name, answer)| {
            let said = match answer {
                Ok(output) => {
                    let output: serde_json::Value = serde_json::from_str(output).unwrap();
                    match output.get("station") {
                        Some(station) => format!("ok {station}"),
                        None => format!("ok {output}"),
                    }
                }
                Err(error) => {
                    let error: jukelet_api::error::Error = serde_json::from_str(error).unwrap();
                    format!("{:?} {}", error.kind, error.reason.unwrap_or_default())
                }
            };
            (*request, name.as_str(), said)
        })
        .collect();
    assert_eq!(
        said,
        [
            (1, "station.profile", "ok \"home\"".into()),
            (2, "station.switch-profile", "ok null".into()),
            (3, "config.change", "Permission not-for-integrations".into()),
            (
                4,
                "account.notices",
                "Permission not-for-integrations".into()
            ),
            (
                5,
                "playback.volume",
                "Permission not-for-integrations".into()
            ),
            (
                6,
                "station.profile",
                "Permission not-for-integrations".into()
            ),
            (7, "station.profile", "Validation malformed".into()),
        ]
    );
    assert_eq!(bridge.borrow().waiting(), 0);

    // An integration the configuration no longer has is dropped.
    let without = HOUSEHOLD.replace("name: Music", "name: Songs");
    node.apply(&parse(&without, "home.yaml").unwrap(), &plugins)
        .unwrap();
    assert_eq!(Rc::strong_count(&bridge), 2, "the node let its instance go");
}

/// Every operation the API documents is performed by its name, and none of another kind. An integration may ask only
/// the operations it is allowed, and is refused every other name with `permission`, also one the API adds later.
#[test]
fn every_operation_of_the_api_is_performed_by_its_name() {
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let bridge: ConfigKey = "bridge".parse().unwrap();
    let reason = |answer: Result<serde_json::Value, jukelet_api::error::Error>| {
        answer.err().and_then(|error| error.reason)
    };
    let mut allowed = Vec::new();
    for (name, kind) in jukelet_api::document::names() {
        let other = match kind {
            Kind::Command => Kind::Query,
            Kind::Query => Kind::Command,
        };
        let asked = reason(node.operate_for_integration(&bridge, kind, name, r#""a text""#));
        match asked.as_deref() {
            Some("malformed") => allowed.push(name),
            Some("not-for-integrations") => {}
            _ => panic!("'{name}' is either read for an integration or refused to it: {asked:?}"),
        }
        let asked = reason(node.operate_for_integration(&bridge, other, name, "{}"));
        assert_eq!(asked.as_deref(), Some("not-for-integrations"), "'{name}'");
        // The operations of users and their tokens, of sessions, of the setup and of confirmations are the server's.
        if ["user.", "token.", "session.", "setup.", "confirmation."]
            .iter()
            .any(|prefix| name.starts_with(prefix))
        {
            continue;
        }
        let answer = node.operate(&Caller::local(), kind, name, r#""a text""#);
        assert_eq!(
            reason(answer).as_deref(),
            Some("malformed"),
            "'{name}' reads its input"
        );
        let answer = node.operate(&Caller::local(), other, name, "{}");
        assert_eq!(
            reason(answer).as_deref(),
            Some("no-such-operation"),
            "'{name}' is no operation of the other kind"
        );
    }
    allowed.sort_unstable();
    assert_eq!(
        allowed,
        [
            "node.overview",
            "playback.next",
            "playback.now-playing",
            "playback.pause",
            "playback.play",
            "playback.previous",
            "playback.resume",
            "playback.set-volume",
            "playback.stop",
            "scene.run",
            "station.mode",
            "station.profile",
            "station.switch-profile",
            "surface.press",
        ]
    );
}

/// The household with a profile that asks for its PIN, a private profile that no user owns and a public one that a
/// user owns, on a node whose users are kept in `folder`. Its screen has a key that switches to the profile with the
/// PIN, and one that opens the station's profiles.
fn with_private_profiles(folder: &std::path::Path) -> (Node, Simulated) {
    let household = HOUSEHOLD
        .replace(
            "      d: { order: 4, label: Jazz }\n",
            "      d: { order: 4, label: Kids, action: profile.switch, with: { profile: kids } }\n      e: { order: \
             5, label: Who, action: profile.switcher }\n",
        )
        .replace(
            "    default-profile: everyone\n",
            "    default-profile: everyone\n    selectable-profiles: [everyone, kids, mum]\n",
        )
        .replace(
            "profiles: { everyone: { name: Everyone, home: music } }",
            "profiles:\n  everyone: { name: Everyone, home: music }\n  kids: { name: Kids, home: music, switch: \
             { pin: required } }\n  mum: { name: Mum, home: music }\n  secret: { name: Secret, home: music, \
             visibility: private }",
        );
    let config = parse(&household, "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let users = crate::users::Users::in_folder(folder);
    (users.create_first("ada", "a password of ada's")).unwrap();
    // Ada owns the public profile mum: owning a profile does not make it private.
    let file = folder.join(crate::identity::IDENTITY);
    let mut kept: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    kept["users"]["ada"]["own_profiles"] = serde_json::json!(["mum"]);
    std::fs::write(&file, kept.to_string()).unwrap();
    node.use_users(crate::users::Users::in_folder(folder));
    (node, plugins)
}

/// An integration may not switch to a profile that asks for a PIN, nor ask what is not playback control or a station's
/// state, and nothing it may ask shows a private profile (NF-PRIV-1): a switch to one is refused as one to a profile
/// the household does not have, and a station in one, or out of one, is answered the same fixed way, which names
/// nothing. A profile is private as the configuration says, not because a user owns it.
#[test]
fn an_integration_is_refused_what_a_household_keeps_to_itself() {
    let folder = scratch("integration-refused");
    let (mut node, _plugins) = with_private_profiles(&folder.0);
    let bridge: ConfigKey = "bridge".parse().unwrap();
    let mut ask = |kind: Kind, name: &str, input: &str| {
        node.operate_for_integration(&bridge, kind, name, input)
            .map_err(|error| (error.kind, error.reason.unwrap_or_default(), error.message))
    };
    let refused = |answer: Result<serde_json::Value, (ErrorKind, String, String)>| match answer {
        Err((ErrorKind::Permission, reason, message)) if reason == "not-for-integrations" => {
            message
        }
        other => panic!("refused with permission: {other:?}"),
    };
    let switch = |profile: &str| format!(r#"{{"station":"home","profile":"{profile}"}}"#);
    let said = refused(ask(
        Kind::Command,
        "station.switch-profile",
        &switch("kids"),
    ));
    assert!(said.contains("asks for its PIN"), "{said}");
    // A private profile's key is answered as a key the household does not have.
    let private = ask(Kind::Command, "station.switch-profile", &switch("secret"));
    let unknown = ask(Kind::Command, "station.switch-profile", &switch("nobody"));
    assert_eq!(
        private.map_err(|(kind, reason, message)| (
            kind,
            reason,
            message.replace("secret", "nobody")
        )),
        unknown
    );
    assert_eq!(
        unknown.unwrap_err().1,
        "not-selectable",
        "refused as the station refuses a profile it does not offer"
    );
    for (kind, name, input) in [
        (Kind::Command, "counters.reset", r#"{"counter":"a"}"#),
        (
            Kind::Command,
            "station.start-mode",
            r#"{"station":"home","mode":"a"}"#,
        ),
        (Kind::Command, "station.stop-mode", r#"{"station":"home"}"#),
        (Kind::Query, "rules.log", "{}"),
        (Kind::Query, "station.blocked", r#"{"station":"home"}"#),
        (Kind::Query, "profile.favourites", r#"{"profile":"mum"}"#),
    ] {
        refused(ask(kind, name, input));
    }
    // The profile that a user owns is public: an integration sees it and may switch to it.
    let profiles = ask(Kind::Query, "station.profile", r#"{"station":"home"}"#).unwrap();
    let selectable: Vec<&str> = (profiles["selectable"].as_array().unwrap().iter())
        .map(|profile| profile["key"].as_str().unwrap())
        .collect();
    assert_eq!(selectable, ["everyone", "kids", "mum"]);
    assert_eq!(
        ask(Kind::Command, "station.switch-profile", &switch("mum")),
        Ok(serde_json::Value::Null)
    );
    let profiles = ask(Kind::Query, "station.profile", r#"{"station":"home"}"#).unwrap();
    assert_eq!(profiles["active"]["key"], "mum");
    assert!(
        ask(
            Kind::Query,
            "playback.now-playing",
            r#"{"output":"room/speaker"}"#
        )
        .is_ok()
    );
    let volume = r#"{"output":"room/speaker","percent":20}"#;
    let scene = r#"{"station":"home","scene":"anything"}"#;
    assert_eq!(
        ask(Kind::Command, "playback.set-volume", volume),
        Ok(serde_json::json!({ "percent": 20 }))
    );
    assert_eq!(
        ask(Kind::Command, "scene.run", scene).map_err(|(_, reason, _)| reason),
        Err("no-such-scene".to_string())
    );
    // The keys of playback act on a public profile's station: with nothing playing, a pause has nothing to pause.
    let on_output = r#"{"output":"room/speaker"}"#;
    assert_eq!(
        ask(Kind::Command, "playback.pause", on_output).map_err(|(_, reason, _)| reason),
        Err("nothing-to-pause".to_string())
    );
    // While the private profile is active, which no user owns, the station's profile and what its output plays are
    // not shown, the station is not switched out of it, and each is answered alike.
    let secret = jukelet_api::station::SwitchProfile {
        station: "home".parse().unwrap(),
        profile: "secret".parse().unwrap(),
    };
    node.switch_profile(&Caller::local(), &secret).unwrap();
    let mut ask = |kind: Kind, name: &str, input: &str| {
        node.operate_for_integration(&bridge, kind, name, input)
            .map_err(|error| (error.kind, error.reason.unwrap_or_default(), error.message))
    };
    let not_shown = Err((
        ErrorKind::Permission,
        "not-shown".to_string(),
        "not shown to an integration now".to_string(),
    ));
    assert_eq!(
        ask(Kind::Query, "station.profile", r#"{"station":"home"}"#),
        not_shown
    );
    assert_eq!(
        ask(
            Kind::Query,
            "playback.now-playing",
            r#"{"output":"room/speaker"}"#
        ),
        not_shown
    );
    for profile in ["everyone", "mum", "nobody"] {
        assert_eq!(
            ask(Kind::Command, "station.switch-profile", &switch(profile)),
            not_shown
        );
    }
    // Its volume, which a private profile's ceiling would bound, and a scene, which would act for it, alike.
    assert_eq!(ask(Kind::Command, "playback.set-volume", volume), not_shown);
    assert_eq!(ask(Kind::Command, "scene.run", scene), not_shown);
    // So are the keys of playback, which would act for it, and the item it would play.
    for name in [
        "playback.pause",
        "playback.resume",
        "playback.next",
        "playback.previous",
    ] {
        assert_eq!(ask(Kind::Command, name, on_output), not_shown, "{name}");
    }
    let item = r#"{"output":"room/speaker","item":"itm_00000000000000000000000001"}"#;
    assert_eq!(ask(Kind::Command, "playback.play", item), not_shown);
    assert!(ask(Kind::Query, "station.mode", r#"{"station":"home"}"#).is_ok());
    let query = jukelet_api::station::Profile {
        station: "home".parse().unwrap(),
    };
    let active = node
        .station_profile(&Caller::local(), &query)
        .unwrap()
        .active;
    assert_eq!(active.key.to_string(), "secret");
}

/// A surface that asks for the PIN of a private profile is not shown to an integration, which the PIN pad would tell
/// which profile is about to listen; one that asks for a public profile's is. Nothing is said of a surface that is not
/// attached. No key of the configuration switches to a private profile, so no test of the node as a whole reaches it.
#[test]
fn an_integration_is_not_shown_the_pin_pad_of_a_private_profile() {
    let folder = scratch("integration-pin");
    let (node, _plugins) = with_private_profiles(&folder.0);
    let deck: ConfigKey = "deck".parse().unwrap();
    let shown = node
        .screen(
            &Caller::local(),
            &Screen {
                surface: deck.clone(),
            },
        )
        .unwrap();
    assert_eq!(node.surface_shown(&deck, &shown), Some(true));
    let pin = |profile: &str| Shown {
        screen: ScreenId::Pin(profile.parse().unwrap()),
        ..shown.clone()
    };
    assert_eq!(node.surface_shown(&deck, &pin("kids")), Some(true));
    assert_eq!(node.surface_shown(&deck, &pin("secret")), Some(false));
    let gone: ConfigKey = "gone".parse().unwrap();
    assert_eq!(node.surface_shown(&gone, &shown), None);
}

/// The audit trail names an integration by its key, apart from whoever uses the node's own machine.
#[test]
fn the_audit_trail_names_an_integration() {
    let bridge: ConfigKey = "bridge".parse().unwrap();
    assert_eq!(
        crate::audit::who(&Caller::integration(bridge.clone())),
        jukelet_api::audit::Who::Integration { key: bridge }
    );
    assert_eq!(
        crate::audit::who(&Caller::local()),
        jukelet_api::audit::Who::Local
    );
}

/// An integration that asks much has some of its requests performed at each step, and those asked while too many wait
/// are refused, so that it holds the node no longer than one that asks a little.
#[test]
fn an_integration_that_asks_too_much_is_refused_the_rest() {
    let config = parse(&bridged(""), "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.pump();
    let bridge = plugins.bridge();
    let asked = integrations::WAITING_AT_MOST + 36;
    for _ in 0..asked {
        (bridge.borrow_mut()).send(Kind::Query, "station.mode", r#"{"station":"home"}"#);
    }
    node.pump();
    let answers = bridge.borrow_mut().take_answers();
    let too_many = |answer: &Result<String, String>| {
        answer
            .as_ref()
            .is_err_and(|error| error.contains("too-many-requests"))
    };
    let refused = answers
        .iter()
        .filter(|(_, _, answer)| too_many(answer))
        .count();
    let performed = answers
        .iter()
        .filter(|(_, _, answer)| answer.is_ok())
        .count();
    assert_eq!((performed, refused), (integrations::PERFORMED_A_STEP, 36));
    let mut performed = performed;
    while bridge.borrow().waiting() > 0 {
        node.pump();
        let answers = bridge.borrow_mut().take_answers();
        assert!(answers.len() <= integrations::PERFORMED_A_STEP);
        performed += answers
            .iter()
            .filter(|(_, _, answer)| answer.is_ok())
            .count();
    }
    assert_eq!(performed, integrations::WAITING_AT_MOST);
}

/// The settings of an integration have the secrets they name filled in from the identity data: the integration waits
/// for the identity data, and one whose secret is not set is not made, which the log says (contract 0.17).
#[test]
fn an_integration_is_made_with_its_secrets() {
    let named = ", settings: { broker: mqtt://broker.example, login: { user: jukelet, password: { secret: broker-password } } }";
    let config = parse(&bridged(named), "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let lines = node.take_lines();
    assert!(
        !lines.iter().any(|line| line.contains("integration")),
        "{lines:?}"
    );
    assert!(
        plugins.bridge.borrow().is_none(),
        "it waits for the identity data"
    );
    node.integrate(&plugins);
    let lines = node.take_lines();
    assert!(
        (lines.iter()).any(|line| line.contains(
            "integration 'bridge' is not made: the secret 'broker-password' cannot be read"
        )),
        "{lines:?}"
    );

    let folder = scratch("integration-secrets");
    node.use_identity(crate::identity::Identity::open(&folder.0).unwrap());
    node.integrate(&plugins);
    assert!(plugins.bridge.borrow().is_none());
    let lines = node.take_lines();
    assert!(
        (lines.iter()).any(|line| line
            .contains("integration 'bridge' is not made: the secret 'broker-password' is not set")),
        "{lines:?}"
    );

    let mut identity = crate::identity::Identity::open(&folder.0).unwrap();
    identity
        .set_secret("broker-password", "made-up-password")
        .unwrap();
    node.use_identity(identity);
    node.integrate(&plugins);
    let made = plugins.bridge.borrow();
    let (_, settings, _) = made.as_ref().expect("it is made once the secret is set");
    assert_eq!(
        serde_json::Value::Object(settings.clone()),
        serde_json::json!({
            "broker": "mqtt://broker.example",
            "login": { "user": "jukelet", "password": "made-up-password" }
        })
    );
}

/// An integration that panics is said in the log and asked nothing more; what it asked is not performed.
#[test]
fn an_integration_that_panics_is_let_go() {
    let config = parse(&bridged(""), "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.pump();
    node.take_lines();
    let bridge = plugins.bridge();
    let faults = plugins.bridge.borrow().as_ref().unwrap().2.clone();
    bridge.borrow_mut().send(
        Kind::Command,
        "station.switch-profile",
        r#"{"station":"home","profile":"everyone"}"#,
    );
    faults.arm("integration.answered", Fault::Panic);
    node.pump();
    node.pump();
    let lines = node.take_lines();
    assert!(
        (lines.iter()).any(|line| line.starts_with(
            "integration 'bridge' (plugin 'simulated-integration') panicked in integration.answered"
        )),
        "{lines:?}"
    );
    assert!(faults.dropped(), "the node let it go");
    let calls = faults.calls();
    node.pump();
    assert_eq!(faults.calls(), calls, "it is asked nothing more");
}

/// Lets `time` pass, and has the node make anew what failed and is due, as the program that runs it does.
fn wait_and_make_anew(node: &mut Node, plugins: &Simulated, time: Duration) {
    node.advance(time);
    node.make_anew(plugins);
    node.pump();
}

/// The hand on the faults of the integration the node was handed last.
fn bridge_faults(plugins: &Simulated) -> Faults {
    plugins.bridge.borrow().as_ref().unwrap().2.clone()
}

/// An integration that the configuration takes away and gives back is handed the node's state as it is then, also what
/// changed while there was none.
#[test]
fn an_integration_given_back_starts_from_the_state_as_it_is() {
    let config = parse(&bridged(""), "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.pump();
    let first = plugins.bridge();
    assert!((first.borrow_mut().take_changes().iter()).any(|event| event.contains("Music")));

    node.apply(&parse(HOUSEHOLD, "home.yaml").unwrap(), &plugins)
        .unwrap();
    node.pump();
    let renamed = HOUSEHOLD.replace("name: Music", "name: Songs");
    node.apply(&parse(&renamed, "home.yaml").unwrap(), &plugins)
        .unwrap();
    node.pump();
    let given_back = bridged("").replace("name: Music", "name: Songs");
    node.apply(&parse(&given_back, "home.yaml").unwrap(), &plugins)
        .unwrap();
    node.pump();

    let again = plugins.bridge();
    assert!(!Rc::ptr_eq(&first, &again), "a new instance");
    let handed = again.borrow_mut().take_changes();
    let surfaces: Vec<&String> = (handed.iter())
        .filter(|event| event.contains("surface-changed"))
        .collect();
    assert!(!surfaces.is_empty(), "{handed:?}");
    assert!(
        (surfaces.iter()).all(|event| event.contains("Songs") && !event.contains("Music")),
        "{surfaces:?}"
    );
}

/// An integration that panics is made anew after a wait, as a source, an output or a surface is, and `node.overview`
/// lists it meanwhile. The instance made anew is handed the state the node last reported, as a new one is.
#[test]
fn an_integration_that_panics_is_made_anew_after_a_wait() {
    let config = parse(&bridged(""), "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.pump();
    node.take_lines();
    let first = plugins.bridge();
    bridge_faults(&plugins).arm("integration.poll", Fault::Panic);
    // It panics in its turn at a step, and the node says so at the next.
    node.pump();
    node.pump();
    assert_eq!(
        node.take_lines(),
        [
            "integration 'bridge' (plugin 'simulated-integration') panicked in integration.poll: made to panic in \
             integration.poll. It is made anew in 1 s, and it is told nothing meanwhile"
        ]
    );
    assert_eq!(
        node.overview(&Caller::local()).unwrap().failed,
        [FailedInstance {
            kind: InstanceKind::Integration,
            name: "bridge".into(),
            station: None,
            plugin: "simulated-integration".into(),
            failure: "panicked in integration.poll: made to panic in integration.poll".into(),
            failures: 1,
            again_in_s: Some(1),
        }]
    );

    // Not before its wait is over.
    wait_and_make_anew(&mut node, &plugins, Duration::from_millis(999));
    assert!(Rc::ptr_eq(&plugins.bridge(), &first));
    assert_eq!(node.take_lines(), Vec::<String>::new());

    wait_and_make_anew(&mut node, &plugins, Duration::from_millis(1));
    assert_eq!(
        node.take_lines(),
        ["integration 'bridge' (plugin 'simulated-integration') was made anew"]
    );
    let second = plugins.bridge();
    assert!(!Rc::ptr_eq(&second, &first), "a new instance");
    let handed = second.borrow_mut().take_changes();
    assert!(
        (handed.iter()).any(|event| event.contains("surface-changed")),
        "{handed:?}"
    );
    assert_eq!(node.overview(&Caller::local()).unwrap().failed, []);
    // It acts for the household again.
    second.borrow_mut().send(
        Kind::Command,
        "station.switch-profile",
        r#"{"station":"home","profile":"everyone"}"#,
    );
    node.pump();
    let answers = second.borrow_mut().take_answers();
    assert!(matches!(answers.as_slice(), [(_, _, Ok(_))]), "{answers:?}");
}

/// An integration that keeps failing, also as it is made, waits longer each time and is given up at its fifth failure
/// within ten minutes, until the configuration changes it.
#[test]
fn an_integration_that_keeps_failing_is_given_up() {
    let config = parse(&bridged(""), "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.pump();
    bridge_faults(&plugins).arm("integration.poll", Fault::Panic);
    node.pump();
    node.pump();
    node.take_lines();
    *plugins.breaking.borrow_mut() = Some("the bridge is broken".into());
    for (waited, next) in [(1, 2), (2, 4), (4, 8)] {
        wait_and_make_anew(&mut node, &plugins, Duration::from_secs(waited));
        assert_eq!(
            node.take_lines(),
            [format!(
                "integration 'bridge' (plugin 'simulated-integration') panicked while it was made: the bridge is \
                 broken. It is made anew in {next} s, and it is told nothing meanwhile"
            )],
            "after {waited} s"
        );
    }
    wait_and_make_anew(&mut node, &plugins, Duration::from_secs(8));
    let lines = node.take_lines();
    assert!(
        matches!(lines.as_slice(), [line] if line.contains("It failed 5 times within 10 minutes and is not made anew")),
        "{lines:?}"
    );
    let failed = node.overview(&Caller::local()).unwrap().failed;
    assert!(
        matches!(
            failed.as_slice(),
            [FailedInstance {
                kind: InstanceKind::Integration,
                failures: 5,
                again_in_s: None,
                ..
            }]
        ),
        "{failed:?}"
    );

    // Given up, it is not made anew as time goes by, also once it could be.
    *plugins.breaking.borrow_mut() = None;
    let before = plugins.bridge();
    wait_and_make_anew(&mut node, &plugins, Duration::from_secs(15 * 60));
    assert!(Rc::ptr_eq(&plugins.bridge(), &before));

    // A change elsewhere in the configuration leaves it given up.
    let elsewhere = bridged("") + "  other: { plugin: eager-integration }\n";
    let elsewhere = parse(&elsewhere, "home.yaml").unwrap();
    assert_eq!(node.apply(&elsewhere, &plugins), Ok(true));
    assert!(Rc::ptr_eq(&plugins.bridge(), &before));
    assert_eq!(node.overview(&Caller::local()).unwrap().failed, failed);

    // A change of its settings makes it anew, and its failures count from none.
    let changed = parse(&bridged(", settings: { again: true }"), "home.yaml").unwrap();
    assert_eq!(node.apply(&changed, &plugins), Ok(true));
    assert!(!Rc::ptr_eq(&plugins.bridge(), &before));
    assert_eq!(node.overview(&Caller::local()).unwrap().failed, []);
}

/// An integration given up is made anew when someone asks with `plugin.restart`, named as `node.overview` names it,
/// and its failures count from none; the audit trail says who asked.
#[test]
fn an_integration_given_up_is_made_anew_when_asked() {
    let config = parse(&bridged(""), "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.pump();
    bridge_faults(&plugins).arm("integration.poll", Fault::Panic);
    node.pump();
    node.pump();
    *plugins.breaking.borrow_mut() = Some("the bridge is broken".into());
    for waited in [1, 2, 4, 8] {
        wait_and_make_anew(&mut node, &plugins, Duration::from_secs(waited));
    }
    let failed = node.overview(&Caller::local()).unwrap().failed;
    assert!(
        matches!(
            failed.as_slice(),
            [FailedInstance {
                kind: InstanceKind::Integration,
                again_in_s: None,
                ..
            }]
        ),
        "given up: {failed:?}"
    );
    *plugins.breaking.borrow_mut() = None;
    node.take_lines();

    let before = plugins.bridge();
    let restart = RestartPlugin {
        kind: InstanceKind::Integration,
        name: "bridge".into(),
        station: None,
    };
    assert_eq!(node.restart_plugin(&Caller::local(), &restart), Ok(()));
    assert_eq!(
        node.take_lines(),
        ["integration 'bridge' is made anew, as asked through the API"]
    );
    wait_and_make_anew(&mut node, &plugins, Duration::ZERO);
    assert_eq!(
        node.take_lines(),
        ["integration 'bridge' (plugin 'simulated-integration') was made anew"]
    );
    assert!(!Rc::ptr_eq(&plugins.bridge(), &before), "a new instance");
    assert_eq!(node.overview(&Caller::local()).unwrap().failed, []);
    let trail = node
        .audit_log(&Caller::local(), &AuditLog::default())
        .unwrap();
    let written: Vec<Audited> = (trail.entries.into_iter())
        .map(|entry| entry.what)
        .collect();
    assert_eq!(
        written,
        [Audited::PluginRestarted {
            instance: InstanceKind::Integration,
            name: "bridge".into(),
            station: None,
        }]
    );

    // Asked again, now that it runs, it is refused and nothing more is written.
    let refused = node.restart_plugin(&Caller::local(), &restart).unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("not-failed"));
    let trail = node
        .audit_log(&Caller::local(), &AuditLog::default())
        .unwrap();
    assert_eq!(trail.entries.len(), 1);
}

/// The commands that bring a plugin back and clear what the node said of a replaced state database are for whoever
/// looks after the node: an integration is refused both, and neither is done.
#[test]
fn an_integration_may_not_restart_a_plugin_nor_clear_a_replacement() {
    let config = parse(&bridged(""), "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let cleared = Rc::new(std::cell::Cell::new(0));
    let clearing = cleared.clone();
    node.say_state_replaced(
        jukelet_api::node::StateReplaced {
            damage: "made-up damage".into(),
            kept_as: "state-damaged-000001-2026-12-04T03-00-00Z.db".into(),
            snapshot: None,
            undone: None,
        },
        Box::new(move || {
            clearing.set(clearing.get() + 1);
            Ok(())
        }),
    );
    let bridge: ConfigKey = "bridge".parse().unwrap();
    for (name, input) in [
        (
            "plugin.restart",
            r#"{"kind":"integration","name":"bridge"}"#,
        ),
        ("node.clear-state-replaced", "{}"),
    ] {
        let refused = node
            .operate_for_integration(&bridge, Kind::Command, name, input)
            .unwrap_err();
        assert_eq!(
            (refused.kind, refused.reason.as_deref()),
            (ErrorKind::Permission, Some("not-for-integrations")),
            "'{name}'"
        );
    }
    assert_eq!(cleared.get(), 0);
    assert!(
        node.overview(&Caller::local())
            .unwrap()
            .state_replaced
            .is_some()
    );
    let trail = node
        .audit_log(&Caller::local(), &AuditLog::default())
        .unwrap();
    assert_eq!(trail.entries, []);
}

/// A node whose integration 'bridge', with the secret 'broker-password' in its settings, panicked in its turn and
/// then, as it was made anew, with `said`; with the scratch folder of its identity data.
fn bridge_that_said(said: &str) -> (Node, Simulated, Scratch) {
    let named = ", settings: { login: { user: jukelet, password: { secret: broker-password } } }";
    let config = parse(&bridged(named), "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let folder = scratch(&format!("integration-said-{}", said.len()));
    let mut identity = crate::identity::Identity::open(&folder.0).unwrap();
    identity
        .set_secret("broker-password", "made-up-password")
        .unwrap();
    node.use_identity(identity);
    node.integrate(&plugins);
    node.pump();
    bridge_faults(&plugins).arm("integration.poll", Fault::Panic);
    node.pump();
    node.pump();
    node.take_lines();
    *plugins.breaking.borrow_mut() = Some(said.into());
    wait_and_make_anew(&mut node, &plugins, Duration::from_secs(1));
    (node, plugins, folder)
}

/// What an integration said when it failed is said in the log and in `node.overview` without a secret it was handed
/// and without what grants access to an address, as the log says every line.
#[test]
fn what_a_failed_integration_said_is_shown_without_secrets() {
    let said = "lost mqtt://jukelet:made-up-password@broker.example:1883/?token=made-up-token: refused \
                made-up-password";
    let (node, _plugins, _folder) = bridge_that_said(said);
    let mut node = node;
    let lines = node.take_lines();
    let shown = "lost mqtt://…@broker.example:1883/?…: refused [secret]";
    assert!(
        matches!(lines.as_slice(), [line] if line.contains(shown)),
        "{lines:?}"
    );
    let failed = node.overview(&Caller::local()).unwrap().failed;
    assert_eq!(
        (failed.iter())
            .map(|failed| failed.failure.as_str())
            .collect::<Vec<_>>(),
        [format!("panicked while it was made: {shown}")]
    );
}

/// What an integration on a thread of its own says as it is let go there after it failed is said in the log after its
/// failure, and without a secret it was handed, as what it said as it failed is.
#[test]
fn what_an_integration_says_as_it_is_let_go_after_it_failed_is_said_without_secrets() {
    let named = "  bridge: { plugin: telling-integration, settings: { password: { secret: broker-password } } }";
    let config = parse(&format!("{HOUSEHOLD}integrations:\n{named}\n"), "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let folder = scratch("integration-telling");
    let mut identity = crate::identity::Identity::open(&folder.0).unwrap();
    identity
        .set_secret("broker-password", "made-up-password")
        .unwrap();
    node.use_identity(identity);
    node.integrate(&plugins);
    node.pump();
    node.pump();
    let lines = node.take_lines();
    assert!(
        (lines.iter()).all(|line| !line.contains("made-up-password")),
        "{lines:?}"
    );
    let failed = "integration 'bridge' (plugin 'telling-integration') panicked in integration.poll: refused [secret]";
    let dropped = "integration 'bridge' (plugin 'telling-integration') panicked as it was let go after it failed: \
                   still refused [secret]";
    let at = |said: &str| lines.iter().position(|line| line.starts_with(said));
    assert!(
        at(failed).is_some() && at(failed) < at(dropped),
        "{lines:?}"
    );
    assert_eq!(
        (lines.iter())
            .filter(|line| line.starts_with(dropped))
            .count(),
        1
    );
}

/// Why an integration cannot be made, as its plugin says it, is said in the log without a secret it was handed.
#[test]
fn why_an_integration_cannot_be_made_is_said_without_secrets() {
    let named = "  bridge: { plugin: quoting-integration, settings: { password: { secret: broker-password } } }";
    let config = parse(&format!("{HOUSEHOLD}integrations:\n{named}\n"), "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let folder = scratch("integration-quoting");
    let mut identity = crate::identity::Identity::open(&folder.0).unwrap();
    identity
        .set_secret("broker-password", "made-up-password")
        .unwrap();
    node.use_identity(identity);
    node.take_lines();
    node.integrate(&plugins);
    let lines = node.take_lines();
    assert!(
        matches!(lines.as_slice(), [line] if line.contains(r#"{"password":"[secret]"}"#)
            && !line.contains("made-up-password")),
        "{lines:?}"
    );
}

/// What a plugin said when it failed is cut to 500 characters in `node.overview`, however long it is; the log says
/// all of it.
#[test]
fn what_a_failed_plugin_said_is_bounded_in_the_overview() {
    let said = "x".repeat(10_000);
    let (mut node, _plugins, _folder) = bridge_that_said(&said);
    let lines = node.take_lines();
    assert!(
        matches!(lines.as_slice(), [line] if line.contains(&said)),
        "{lines:?}"
    );
    let failed = node.overview(&Caller::local()).unwrap().failed;
    let [failed] = failed.as_slice() else {
        panic!("{failed:?}");
    };
    let shown = format!("panicked while it was made: {}", "x".repeat(10_000));
    let shown: String = shown.chars().take(500).collect();
    assert_eq!(failed.failure, format!("{shown}…"));
}

/// An integration is not told what a plugin said when it failed, whatever it said: it is told which instance failed,
/// and `not shown to an integration` in place of what happened.
#[test]
fn an_integration_is_not_told_what_a_failed_plugin_said() {
    let said = "the profile 'made-up-private-profile' was not expected";
    let (mut node, _plugins, _folder) = bridge_that_said(said);
    let bridge: ConfigKey = "bridge".parse().unwrap();
    let failed = node
        .overview(&Caller::integration(bridge.clone()))
        .unwrap()
        .failed;
    assert!(
        matches!(failed.as_slice(), [FailedInstance { kind: InstanceKind::Integration, name, failure, .. }]
            if name == "bridge" && failure == "not shown to an integration"),
        "{failed:?}"
    );
    // As an integration asks it, through the plugin contract.
    let other: ConfigKey = "other".parse().unwrap();
    let asked = node
        .operate_for_integration(&other, Kind::Query, "node.overview", "{}")
        .unwrap();
    let asked = asked.to_string();
    assert!(
        asked.contains("not shown to an integration") && !asked.contains("made-up-private-profile"),
        "{asked}"
    );
    // A person who may see the node is told it.
    let failed = node.overview(&Caller::local()).unwrap().failed;
    assert!(
        failed[0].failure.contains("made-up-private-profile"),
        "{failed:?}"
    );
}

/// An integration that asks at every turn is given one turn at each step, though what it asks steps the node too.
#[test]
fn an_integration_that_asks_at_every_turn_has_one_turn_a_step() {
    let household = bridged("").replace("simulated-integration", "eager-integration");
    let config = parse(&household, "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    for _ in 0..3 {
        node.pump();
    }
    assert_eq!(plugins.turns.get(), 3);
}

/// An integration cannot make a profile with a PIN or a private profile active through presses: a press on a surface
/// that asks for a PIN is refused (ADR 0023), and no other key leads to either (F-PRF-3).
#[test]
fn an_integration_cannot_press_its_way_to_a_profile() {
    let folder = scratch("integration-presses");
    let (mut node, _plugins) = with_private_profiles(&folder.0);
    let bridge: ConfigKey = "bridge".parse().unwrap();
    let deck: ConfigKey = "deck".parse().unwrap();
    let key_of = |node: &Node, label: &str| {
        let shown = node.screen(
            &Caller::local(),
            &Screen {
                surface: deck.clone(),
            },
        );
        (shown.unwrap().keys.iter())
            .position(|key| key.label == label)
            .unwrap()
    };
    let press = |key: usize| format!(r#"{{"surface":"deck","key":{key}}}"#);
    let shows = |node: &Node| {
        (node.screen(
            &Caller::local(),
            &Screen {
                surface: deck.clone(),
            },
        ))
        .unwrap()
        .screen
        .to_string()
    };
    let active = |node: &Node| {
        let query = jukelet_api::station::Profile {
            station: "home".parse().unwrap(),
        };
        node.station_profile(&Caller::local(), &query)
            .unwrap()
            .active
            .key
            .to_string()
    };
    let refused = |answer: Result<serde_json::Value, jukelet_api::error::Error>| match answer {
        Err(error) if error.reason.as_deref() == Some("not-for-integrations") => error.message,
        other => panic!("refused with permission: {other:?}"),
    };

    // The key of the profile with the PIN opens its digits, which an integration may not press.
    let kids = key_of(&node, "Kids");
    let pressed =
        node.operate_for_integration(&bridge, Kind::Command, "surface.press", &press(kids));
    assert_eq!(pressed.unwrap(), serde_json::Value::Null);
    assert_eq!(shows(&node), "@pin/kids");
    for key in 0..6 {
        let said = refused(node.operate_for_integration(
            &bridge,
            Kind::Command,
            "surface.press",
            &press(key),
        ));
        assert!(said.contains("asks for a PIN"), "{said}");
    }
    assert_eq!(active(&node), "everyone");

    // Whatever key of the station's profiles it presses, the profile it makes active is neither private nor behind a
    // PIN: the private profile is not offered there, and the one with the PIN asks for it.
    let (mut asked_for_pin, mut made_active) = (false, BTreeSet::new());
    for key in 0..6 {
        let folder = scratch(&format!("integration-presses-switcher-{key}"));
        let (mut node, _plugins) = with_private_profiles(&folder.0);
        let who = key_of(&node, "Who");
        let pressed =
            node.operate_for_integration(&bridge, Kind::Command, "surface.press", &press(who));
        assert_eq!(pressed.unwrap(), serde_json::Value::Null);
        assert_eq!(shows(&node), "@profiles");
        assert!(
            node.screen(
                &Caller::local(),
                &Screen {
                    surface: deck.clone()
                }
            )
            .unwrap()
            .keys
            .iter()
            .all(|shown| shown.label != "Secret")
        );
        let pressed =
            node.operate_for_integration(&bridge, Kind::Command, "surface.press", &press(key));
        if shows(&node).starts_with("@pin/") {
            asked_for_pin = true;
            for digit in 0..6 {
                let said = refused(node.operate_for_integration(
                    &bridge,
                    Kind::Command,
                    "surface.press",
                    &press(digit),
                ));
                assert!(said.contains("asks for a PIN"), "{said}");
            }
        }
        let now: ConfigKey = active(&node).parse().unwrap();
        let profile = node.core.profile(&now).unwrap();
        assert!(
            !profile.private && !profile.pin,
            "key {key}: {pressed:?} made {now} active"
        );
        made_active.insert(now.to_string());
    }
    // The keys of the station's profiles were pressed for what they do: one asked for the PIN, one switched.
    assert!(asked_for_pin);
    assert!(made_active.contains("mum"), "{made_active:?}");

    // Where the node cannot say what a surface shows, it presses nothing there and says why.
    let unknown = r#"{"surface":"attic","key":0}"#;
    let pressed = node.operate_for_integration(&bridge, Kind::Command, "surface.press", unknown);
    assert_eq!(pressed.unwrap_err().kind, ErrorKind::Unavailable);
}

/// Every field of `node.overview`, as its OpenAPI schema has it, and whether an integration is told it as it is or is
/// told `not shown to an integration` in place of a text of the host's.
const OVERVIEW: [(&str, Told); 35] = [
    ("default-output", Told::AsItIs),
    ("failed[].again-in-s", Told::AsItIs),
    ("failed[].failure", Told::NotShown),
    ("failed[].failures", Told::AsItIs),
    ("failed[].kind", Told::AsItIs),
    ("failed[].name", Told::AsItIs),
    ("failed[].plugin", Told::AsItIs),
    ("failed[].station", Told::AsItIs),
    ("keeps-changes", Told::AsItIs),
    ("outputs[]", Told::AsItIs),
    ("purge-owed.waiting", Told::NotShown),
    ("requests[].requests", Told::AsItIs),
    ("requests[].source", Told::AsItIs),
    ("requests[].wait-s", Told::AsItIs),
    ("snapshots-failed[].kind", Told::AsItIs),
    ("snapshots-failed[].reason", Told::NotShown),
    ("snapshots-failed[].since", Told::AsItIs),
    ("sources[].accounts[].account", Told::AsItIs),
    ("sources[].accounts[].default", Told::AsItIs),
    ("sources[].accounts[].known", Told::AsItIs),
    ("sources[].accounts[].label", Told::AsItIs),
    ("sources[].accounts[].signed-in", Told::AsItIs),
    ("sources[].plugin", Told::AsItIs),
    ("sources[].redirect", Told::AsItIs),
    ("sources[].refuses", Told::AsItIs),
    ("sources[].source", Told::AsItIs),
    ("state-replaced.damage", Told::NotShown),
    ("state-replaced.kept-as", Told::NotShown),
    ("state-replaced.snapshot", Told::NotShown),
    ("state-replaced.undone", Told::NotShown),
    ("station-details[].output", Told::AsItIs),
    ("station-details[].station", Told::AsItIs),
    ("station-details[].surfaces[]", Told::AsItIs),
    ("stations[]", Told::AsItIs),
    ("surfaces[]", Told::AsItIs),
];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Told {
    AsItIs,
    NotShown,
}

/// The path of every value a document of this schema can have, arrays as `[]`, following the references of `schemas`.
fn fields(
    schema: &serde_json::Value,
    schemas: &serde_json::Value,
    path: &str,
    found: &mut Vec<String>,
) {
    if let Some(reference) = schema["$ref"].as_str() {
        let name = reference.rsplit('/').next().unwrap();
        return fields(&schemas[name], schemas, path, found);
    }
    for any in ["anyOf", "oneOf", "allOf"] {
        if let Some(each) = schema[any].as_array() {
            for schema in each {
                fields(schema, schemas, path, found);
            }
            return;
        }
    }
    let kind = match &schema["type"] {
        serde_json::Value::Array(kinds) => kinds.iter().find(|kind| *kind != "null").cloned(),
        kind => Some(kind.clone()),
    };
    match kind.as_ref().and_then(serde_json::Value::as_str) {
        // The alternative `null` of an optional field holds nothing.
        Some("null") => {}
        Some("object") if schema["properties"].is_object() => {
            for (name, schema) in schema["properties"].as_object().unwrap() {
                let path = match path {
                    "" => name.clone(),
                    path => format!("{path}.{name}"),
                };
                fields(schema, schemas, &path, found);
            }
        }
        Some("array") => fields(&schema["items"], schemas, &format!("{path}[]"), found),
        // A value of any form, as a field of no type or an object of no fields, is one value that needs a rule.
        _ => found.push(path.to_owned()),
    }
}

/// Each value of a document with its path, arrays as `[]`; a field that has a rule of its own is one value, whatever
/// its form.
fn values<'a>(
    value: &'a serde_json::Value,
    path: &str,
    found: &mut Vec<(String, &'a serde_json::Value)>,
) {
    if OVERVIEW.iter().any(|(field, _)| *field == path) {
        found.push((path.to_owned(), value));
        return;
    }
    match value {
        serde_json::Value::Object(fields) => {
            for (name, value) in fields {
                let path = match path {
                    "" => name.clone(),
                    path => format!("{path}.{name}"),
                };
                values(value, &path, found);
            }
        }
        serde_json::Value::Array(each) => {
            for value in each {
                values(value, &format!("{path}[]"), found);
            }
        }
        value => found.push((path.to_owned(), value)),
    }
}

/// `node.overview` tells an integration no text of the host's: of an instance that failed, not what happened to it; of a
/// damaged state database it replaced, that it did, whether from a snapshot and whether that undid something; of a
/// snapshot it could not take, its kind and since when; of a purge of deleted history that is owed, that it is. Every field of the overview has its rule here, so that one the API adds fails this test until
/// it has one.
#[test]
fn an_integration_is_told_no_text_of_the_host() {
    let document = jukelet_api::document::openapi();
    let schemas = &document["components"]["schemas"];
    let mut schema = Vec::new();
    fields(&schemas["Described"], schemas, "", &mut schema);
    schema.sort();
    schema.dedup();
    let ruled: Vec<&str> = OVERVIEW.iter().map(|(path, _)| *path).collect();
    assert_eq!(schema, ruled, "every field of the overview has a rule");

    let config = parse(&bridged(""), "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.pump();
    bridge_faults(&plugins).arm("integration.poll", Fault::Panic);
    node.pump();
    node.pump();
    node.say_state_replaced(
        jukelet_api::node::StateReplaced {
            damage: "*** in database main ***\nPage 7: btreeInitPage() returns error code 11"
                .into(),
            kept_as: "state.sqlite.damaged-2026-12-12".into(),
            snapshot: Some("state-2026-12-11.sqlite".into()),
            undone: Some(
                "What was done after 2026-12-11T03:00:00Z, when it was taken, is undone".into(),
            ),
        },
        Box::new(|| Ok(())),
    );
    let failed = jukelet_api::node::SnapshotFailed {
        kind: jukelet_api::node::SnapshotKind::Daily,
        reason: "backups/state-2026-12-12.sqlite: no space left on device".into(),
        since: "2026-12-12T03:00:00Z".into(),
    };
    node.watch_snapshots(std::sync::Arc::new(std::sync::Mutex::new(vec![failed])));
    node.keeping.owed = Some(crate::history::trim::Owed {
        not_before: node.running + std::time::Duration::from_secs(3_600),
        delayed: Some("an hour, as it failed: disk I/O error".into()),
        large: None,
        held_said: false,
        failed_said: true,
    });
    let local = serde_json::to_value(node.overview(&Caller::local()).unwrap()).unwrap();
    let integration = Caller::integration("bridge".parse().unwrap());
    let told = serde_json::to_value(node.overview(&integration).unwrap()).unwrap();

    let (mut local_values, mut told_values) = (Vec::new(), Vec::new());
    values(&local, "", &mut local_values);
    values(&told, "", &mut told_values);
    assert_eq!(local_values.len(), told_values.len());
    let mut withheld = Vec::new();
    for ((path, local), (told_path, told)) in local_values.iter().zip(&told_values) {
        assert_eq!(path, told_path);
        let rule = OVERVIEW
            .iter()
            .find(|(field, _)| field == path)
            .map(|(_, rule)| *rule);
        match rule.unwrap_or_else(|| panic!("'{path}' has no rule")) {
            Told::AsItIs => assert_eq!(local, told, "{path}"),
            Told::NotShown => {
                assert_ne!(local, told, "{path}");
                assert_eq!(
                    **told,
                    serde_json::Value::from("not shown to an integration"),
                    "{path}"
                );
                withheld.push(path.as_str());
            }
        }
    }
    withheld.sort();
    assert_eq!(
        withheld,
        [
            "failed[].failure",
            "purge-owed.waiting",
            "snapshots-failed[].reason",
            "state-replaced.damage",
            "state-replaced.kept-as",
            "state-replaced.snapshot",
            "state-replaced.undone"
        ]
    );
}

/// A dry run of a caller's edits judges what is withheld from the caller as the change does: edits that take away a
/// value the caller is shown as `private`, here a rule for a private profile, are refused `withheld` by the preview
/// with the words the change is refused with, and previewed as any other while the node makes a step of its own.
#[test]
fn a_preview_withholds_as_the_change_does() {
    use crate::caller::Role;
    use crate::config::editor::Editor;
    use jukelet_api::config::{Change, Edit};
    use std::collections::BTreeSet;

    let scratch = scratch("preview-withheld");
    let folder = &scratch.0;
    let household = HOUSEHOLD.replace(
        "profiles: { everyone: { name: Everyone, home: music } }\n",
        "profiles:\n  everyone: { name: Everyone, home: music }\n  ola: { name: Ola, home: music, visibility: private }\n\
         rules:\n  quiet:\n    scope: { profile: ola }\n    when: { time: \"07:00\" }\n    then: [{ do: volume.set, with: { percent: 20 } }]\n",
    );
    std::fs::write(folder.join("home.yaml"), &household).unwrap();
    let plugins = Simulated::default();
    let config = crate::config::Layers::read(folder)
        .unwrap()
        .config()
        .unwrap();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let mut editor = Editor::new(folder);
    editor.start(config.configuration_history).unwrap();
    let member = Caller::user("bob", Role::Member, None, BTreeSet::new(), BTreeSet::new()).unwrap();
    let edits = vec![Edit::Drop {
        path: vec!["rules".into(), "quiet".into()],
    }];
    let change = Change {
        edits: edits.clone(),
        session: None,
        description: None,
    };

    // The node's own step is previewed; the member's is refused, as its change is.
    editor.preview(&node, &edits).unwrap();
    node.tracing = Some(audit::Tracing {
        caller: member,
        what: audit::changed(&change),
        written: None,
        refused: None,
    });
    let previewed = editor.preview(&node, &edits).unwrap_err();
    assert_eq!(
        previewed.reason.as_deref(),
        Some("withheld"),
        "{previewed:?}"
    );
    let refused = editor
        .change_stepped(
            &mut node,
            &plugins,
            &change,
            Author {
                who: None,
                how: jukelet_api::config::StepKind::Change,
                session: None,
                description: None,
                references: Vec::new(),
            },
        )
        .unwrap_err();
    assert_eq!(previewed, refused);
    assert_eq!(
        std::fs::read_to_string(folder.join("home.yaml")).unwrap(),
        household
    );
}
