//! The output `spotify-connect` in a node, with the simulated source of a service with two accounts, a virtual deck
//! and a made-up Web API player (row D3 of the plan of 0.4): a press plays on the Connect device with the account
//! the profile hears the item with (D210), and the matrix shows what the device declares (F-OUT-5). The test lives
//! with the plugin, since the host's own code names no output.

use jukelet_api::node::OutputAccepts;
use jukelet_core::Event;
use jukelet_domain::id::{ItemId, Slug};
use jukelet_host::caller::Caller;
use jukelet_host::config::parse;
use jukelet_host::node::{Node, Plugins, Settings};
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::{Device, Output, PlayRequest};
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::surface::{Device as Deck, Image, KeyGrid, Surface};
use jukelet_plugin_api::types::{Error, PlayableForm, ServiceUri};
use jukelet_plugin_simulators::{Accounts, Node as Entry, SimulatedSource, VirtualSurface};
use jukelet_plugin_spotify::connect::Connect;
use jukelet_plugin_spotify::limits::Limits;
use jukelet_plugin_spotify::made_up::{MadeUp, device};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

const HOME: &str = r#"
schema: 1
sources:
  streaming:
    plugin: simulated-source
    accounts: { family: {}, kids: {} }
    default-account: family
outputs:
  connect: { plugin: spotify-connect }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface }
    output: connect/living-room
    default-profile: family
profiles:
  family: { name: Rodzina, home: music }
screens:
  music:
    name: Music
    placements:
      rhyme: { order: 10, item: { source: streaming, path: rhyme }, label: "Rhyme" }
      tune: { order: 20, item: { source: streaming, path: tune } }
"#;

fn track(id: &str, title: &str) -> Entry {
    Entry::track(
        id,
        title,
        PlayableForm::ServiceUri(ServiceUri {
            service: "spotify".into(),
            uri: format!("spotify:track:{id}"),
        }),
    )
}

/// The plugins of the test: the simulated source, the output over the made-up service, and a virtual deck, each
/// kept in hand after the node has taken it.
#[derive(Default)]
struct Linked {
    accounts: Accounts,
    connect: RefCell<Option<Rc<RefCell<Connect>>>>,
    deck: RefCell<Option<Rc<RefCell<VirtualSurface>>>>,
}

struct Shared<T>(Rc<RefCell<T>>);

impl Output for Shared<Connect> {
    fn devices(&mut self) -> Result<Vec<Device>, Error> {
        self.0.borrow_mut().devices()
    }
    fn play(&mut self, device: String, request: PlayRequest) -> Result<(), Error> {
        self.0.borrow_mut().play(device, request)
    }
    fn stop(&mut self, device: String) -> Result<(), Error> {
        self.0.borrow_mut().stop(device)
    }
    fn pause(&mut self, device: String) -> Result<(), Error> {
        self.0.borrow_mut().pause(device)
    }
    fn resume(&mut self, device: String) -> Result<(), Error> {
        self.0.borrow_mut().resume(device)
    }
    fn volume(&mut self, device: String) -> Result<u8, Error> {
        self.0.borrow_mut().volume(device)
    }
    fn set_volume(&mut self, device: String, percent: u8) -> Result<(), Error> {
        self.0.borrow_mut().set_volume(device, percent)
    }
}

impl Surface for Shared<VirtualSurface> {
    fn devices(&mut self) -> Result<Vec<Deck>, Error> {
        self.0.borrow_mut().devices()
    }
    fn set_key_image(
        &mut self,
        device: String,
        row: u8,
        column: u8,
        image: Image,
    ) -> Result<(), Error> {
        self.0
            .borrow_mut()
            .set_key_image(device, row, column, image)
    }
    fn clear(&mut self, device: String) -> Result<(), Error> {
        self.0.borrow_mut().clear(device)
    }
    fn set_brightness(&mut self, device: String, percent: u8) -> Result<(), Error> {
        self.0.borrow_mut().set_brightness(device, percent)
    }
}

impl Plugins for Linked {
    fn source(&self, plugin: &Slug, _: &Settings) -> Result<Box<dyn Source>, String> {
        if plugin.as_str() != "simulated-source" {
            return Err("this program has no such source plugin".into());
        }
        let entries = vec![
            track("rhyme", "Rhyme").only_for("kids"),
            track("tune", "Tune"),
        ];
        Ok(Box::new(
            SimulatedSource::new(entries).with_accounts(self.accounts.clone()),
        ))
    }

    fn output(
        &self,
        plugin: &Slug,
        _: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        if plugin.as_str() != "spotify-connect" {
            return Err("this program has no such output plugin".into());
        }
        let connect = Rc::new(RefCell::new(Connect::inline(host)));
        *self.connect.borrow_mut() = Some(connect.clone());
        Ok(Box::new(Shared(connect)))
    }

    fn surface(
        &self,
        plugin: &Slug,
        _: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String> {
        if plugin.as_str() != "virtual-surface" {
            return Err("this program has no such surface plugin".into());
        }
        let deck = Deck {
            id: "deck".into(),
            name: "Virtual deck".into(),
            keys: KeyGrid {
                rows: 2,
                columns: 3,
                image_width: 72,
                image_height: 72,
            },
        };
        let deck = Rc::new(RefCell::new(VirtualSurface::new(vec![deck], host)));
        *self.deck.borrow_mut() = Some(deck.clone());
        Ok(Box::new(Shared(deck)))
    }
}

#[test]
fn a_press_plays_on_the_connect_device_with_the_account_of_the_item() {
    let plugins = Linked::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.sign_in("kids");
    let made_up = MadeUp::default();
    made_up.account("family", vec![device("madeUpLivingFamily", "Living Room")]);
    made_up.account("kids", vec![device("madeUpLivingKids", "Living Room")]);
    let rhyme = ItemId::derive(&"simulated-source".parse().unwrap(), "rhyme");
    let document = format!("{HOME}items:\n  {rhyme}: {{ core.account.streaming: kids }}\n");
    let config = parse(&document, "home.yaml").expect("the document is valid");
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let connect = (plugins.connect.borrow().clone()).expect("the output was made");
    let deck = (plugins.deck.borrow().clone()).expect("the deck was made");
    let clock = Arc::new(|| 1_800_000_000);
    let limits = Limits::default();
    let clients = ["family", "kids"].map(|account| {
        let client = made_up.client(account, limits.clone(), clock.clone());
        (account.to_owned(), client)
    });
    connect.borrow_mut().accounts(clients.to_vec());
    let mut now = Instant::now();
    let mut work = |node: &mut Node| {
        now += Duration::from_millis(10);
        connect.borrow_mut().poll_at(now);
        node.pump();
        node.advance(Duration::from_millis(1));
    };
    work(&mut node);

    // The matrix shows the device with what it declares.
    let outputs = node.compatibility(&Caller::local()).unwrap().outputs;
    let accepts = (outputs.iter())
        .find(|output| output.output.to_string() == "connect/living-room")
        .expect("the device is attached");
    assert_eq!(
        accepts,
        &OutputAccepts {
            output: "connect/living-room".parse().unwrap(),
            services: vec!["spotify".into()],
            schemes: Vec::new(),
            local_files: false,
            containers: Vec::new(),
            codecs: Vec::new(),
        }
    );

    // The family's item plays with the family's account, the item that only `kids` has with theirs.
    let press = |node: &mut Node, column: u8| {
        deck.borrow_mut().press("deck", 0, column).unwrap();
        node.pump();
        let pressed = node.take_events();
        assert!(
            (pressed.iter()).any(|event| matches!(event, Event::PlayRequested { .. })),
            "{pressed:?}"
        );
    };
    press(&mut node, 1);
    work(&mut node);
    let family = made_up.with("family", |player| player.clone());
    assert_eq!(family.active.as_deref(), Some("madeUpLivingFamily"));
    assert_eq!(family.item.as_deref(), Some("spotify:track:tune"));
    assert!(family.playing);

    press(&mut node, 0);
    work(&mut node);
    let kids = made_up.with("kids", |player| player.clone());
    assert_eq!(kids.active.as_deref(), Some("madeUpLivingKids"));
    assert_eq!(kids.item.as_deref(), Some("spotify:track:rhyme"));
    assert!(kids.playing);
}
