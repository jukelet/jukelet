//! The output `spotify-connect` against a made-up Web API player: made-up accounts, devices and answers, no
//! network (row D3 of the plan of 0.4).

use jukelet_plugin_api::output::{Device, Output, PlayRequest, Transport};
use jukelet_plugin_api::types::{Encoding, Error, HttpStream, PlayableForm, ServiceUri};
use jukelet_plugin_spotify::client::{Client, Failure};
use jukelet_plugin_spotify::connect::{Connect, DEVICES_EVERY, TAIL_GRACE};
use jukelet_plugin_spotify::http::Method;
use jukelet_plugin_spotify::limits::{Budget, Limits, Urgency, highest};
use jukelet_plugin_spotify::made_up::{LENGTH_MS, MadeUp, MadeUpDevice, device};
use jukelet_sdk::output::{self, Harness};
use jukelet_sdk::{Recorder, Reported};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// The ceilings the counts of these tests are written for. The plugin's own are larger, and the count works the same
/// under any.
const TESTED: Budget = Budget {
    all: 30,
    exploration: 20,
};

/// A household's accounts at the made-up service, with the output that plays on their devices.
struct Home {
    made_up: MadeUp,
    plugin: Connect,
    host: Recorder,
    now: Instant,
    seconds: Arc<AtomicU64>,
    limits: Limits,
}

impl Home {
    fn new(accounts: &[(&str, Vec<MadeUpDevice>)]) -> Self {
        Self::with(accounts, Limits::with(TESTED))
    }

    fn with(accounts: &[(&str, Vec<MadeUpDevice>)], limits: Limits) -> Self {
        let made_up = MadeUp::default();
        let seconds = Arc::new(AtomicU64::new(1_800_000_000));
        let clock = {
            let seconds = seconds.clone();
            Arc::new(move || seconds.load(Ordering::SeqCst))
        };
        let mut clients = Vec::new();
        let limits_of_home = limits.clone();
        for (account, devices) in accounts {
            made_up.account(account, devices.clone());
            clients.push((
                (*account).to_owned(),
                made_up.client(account, limits.clone(), clock.clone()),
            ));
        }
        let host = Recorder::new();
        let mut plugin = Connect::inline(Box::new(host.clone()));
        plugin.accounts(clients);
        let mut home = Self {
            made_up,
            plugin,
            host,
            now: Instant::now(),
            seconds,
            limits: limits_of_home,
        };
        home.plugin.poll_at(home.now);
        home
    }

    /// Lets time pass at the service and polls the output after it.
    fn pass(&mut self, by: Duration) {
        self.now += by;
        self.seconds.fetch_add(by.as_secs(), Ordering::SeqCst);
        self.made_up.advance(u64::try_from(by.as_millis()).unwrap());
        self.plugin.poll_at(self.now);
    }

    /// Lets this many seconds pass, one at a time.
    fn seconds(&mut self, seconds: u64) {
        for _ in 0..seconds {
            self.pass(Duration::from_secs(1));
        }
    }

    fn play(
        &mut self,
        device: &str,
        play: u64,
        item: &str,
        account: Option<&str>,
    ) -> Result<(), Error> {
        self.plugin
            .play(device.into(), request(play, item, account))
    }

    fn reads(&self, of: &str) -> usize {
        let read = format!("{of} GET /me/player");
        (self.made_up.asked().iter())
            .filter(|asked| **asked == read)
            .count()
    }

    fn states(&mut self, device: &str, play: u64) -> Vec<Transport> {
        (self.host.take().into_iter())
            .filter_map(|report| match report {
                Reported::TransportChanged {
                    device: of,
                    play: number,
                    state,
                } if of == device && number == play => Some(state),
                _ => None,
            })
            .collect()
    }

    fn log(&mut self) -> String {
        self.plugin.take_log().join("\n")
    }

    /// Another client of the account, with the same app and clock, as the source's screens ask with.
    fn client(&self, account: &str) -> Client {
        let seconds = self.seconds.clone();
        let clock = Arc::new(move || seconds.load(Ordering::SeqCst));
        self.made_up.client(account, self.limits.clone(), clock)
    }
}

fn track(id: &str) -> PlayableForm {
    PlayableForm::ServiceUri(ServiceUri {
        service: "spotify".into(),
        uri: format!("spotify:track:{id}"),
    })
}

fn request(play: u64, item: &str, account: Option<&str>) -> PlayRequest {
    PlayRequest {
        play,
        form: track(item),
        title: format!("Made-up {item}"),
        start_ms: 0,
        account: account.map(str::to_owned),
    }
}

/// The household of most tests: `family` sees the living room and the kitchen, `kids` the living room too, under
/// another identifier, as two accounts see one machine.
fn home() -> Home {
    Home::new(&[
        (
            "family",
            vec![
                device("madeUpLivingFamily", "Living Room"),
                device("madeUpKitchen", "Kitchen"),
            ],
        ),
        ("kids", vec![device("madeUpLivingKids", "Living Room")]),
    ])
}

impl Harness for Home {
    fn output(&mut self) -> &mut dyn Output {
        &mut self.plugin
    }

    fn reported(&mut self) -> Vec<Reported> {
        self.host.take()
    }

    fn settle(&mut self) {
        self.seconds(3);
    }

    fn playable(&mut self, _: &Device) -> PlayableForm {
        track("madeUpSuiteTrack")
    }

    fn unacceptable(&mut self, _: &Device) -> Option<PlayableForm> {
        Some(PlayableForm::HttpStream(HttpStream {
            url: "https://stream.example/radio.mp3".into(),
            encoding: Encoding::default(),
            live: true,
        }))
    }

    /// The account's owner plays something else on the device from the service's app.
    fn take_over(&mut self, device: &Device) -> bool {
        let id = match device.id.as_str() {
            "living-room" => "madeUpLivingFamily",
            _ => "madeUpKitchen",
        };
        self.made_up.with("family", |player| {
            player.active = Some(id.into());
            player.item = Some("spotify:track:madeUpSomethingElse".into());
            player.progress_ms = 0;
            player.playing = true;
        });
        true
    }

    fn account(&mut self, _: &Device) -> Option<String> {
        Some("family".into())
    }
}

#[test]
fn the_plugin_passes_the_output_suite() {
    output::check(&mut home());
}

/// A device is named by its name as a word; a name that two accounts see is one device that either plays on, a
/// name one account sees twice is numbered, and a device without an identifier, or without a name that makes a
/// word, is none (D209): the service's identifier is no name for the household. A restricted device is listed with
/// nothing it accepts, and the log says why once (D215).
#[test]
fn devices_are_named_by_their_names_and_a_name_two_accounts_see_is_one() {
    let restricted = MadeUpDevice {
        restricted: true,
        ..device("madeUpBedroom", "Bedroom")
    };
    let without_id = MadeUpDevice {
        id: None,
        ..device("", "Hallway")
    };
    let mut home = Home::new(&[
        (
            "family",
            vec![
                device("madeUpLivingFamily", "Living Room"),
                device("madeUpKitchen", "Kitchen"),
                device("madeUpKitchenTwo", "Kitchen"),
                restricted,
                without_id,
                device("madeUpUnnamed", ""),
                device("madeUpSigns", "?!"),
            ],
        ),
        ("kids", vec![device("madeUpLivingKids", "Living Room")]),
    ]);
    let devices = home.plugin.devices().unwrap();
    let names: Vec<(&str, &str, bool)> = (devices.iter())
        .map(|device| {
            let accepts = !device.accepts.services.is_empty();
            (device.id.as_str(), device.name.as_str(), accepts)
        })
        .collect();
    assert_eq!(
        names,
        [
            ("living-room", "Living Room", true),
            ("kitchen", "Kitchen", true),
            ("kitchen-2", "Kitchen", true),
            ("bedroom", "Bedroom", false),
        ]
    );
    // A device plays with the account a request names, never with one of its own (contract 0.15).
    assert!(
        devices
            .iter()
            .all(|device| device.accepts.own_accounts.is_empty())
    );
    assert!(devices.iter().all(|device| !device.announce.native_overlay
        && !device.announce.duck
        && !device.announce.pause_resume
        && !device.announce.when_silent));
    let log = home.log();
    assert!(log.contains("'kitchen-2'"), "{log}");
    assert!(log.contains("'bedroom' takes no command"), "{log}");
    assert!(matches!(
        home.play("bedroom", 1, "madeUpTrack", Some("family")),
        Err(Error::NotPlayable(_))
    ));

    // The lists are read again a minute later, and the log does not say the same again.
    home.pass(DEVICES_EVERY);
    assert_eq!(home.plugin.devices().unwrap(), devices);
    assert_eq!(home.log(), "");
    let lists = |home: &Home| {
        (home.made_up.asked().iter())
            .filter(|asked| asked.ends_with("GET /me/player/devices"))
            .count()
    };
    assert_eq!(lists(&home), 4, "each account's list twice");
}

/// A request plays with the account it names, on that account's identifier of the device (D210); one for an
/// account that does not see the device is refused.
#[test]
fn a_request_plays_with_the_account_it_names() {
    let mut home = home();
    home.play("living-room", 1, "madeUpLullaby", Some("kids"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    assert_eq!(
        home.states("living-room", 1),
        [Transport::Transitioning, Transport::Playing]
    );
    let kids = home.made_up.with("kids", |player| player.clone());
    assert_eq!(kids.active.as_deref(), Some("madeUpLivingKids"));
    assert_eq!(kids.item.as_deref(), Some("spotify:track:madeUpLullaby"));
    assert!(kids.playing);
    assert_eq!(
        home.made_up.with("family", |player| player.item.clone()),
        None
    );
    assert!(
        home.made_up
            .asked()
            .contains(&"kids PUT /me/player/play?device_id=madeUpLivingKids".to_owned())
    );

    assert_eq!(
        home.play("kitchen", 2, "madeUpNews", Some("kids")),
        Err(Error::NotPlayable(
            "the account 'kids' does not see 'kitchen'".into()
        ))
    );
    assert_eq!(
        home.play("cellar", 4, "madeUpNews", Some("family")),
        Err(Error::DeviceGone)
    );
}

/// A request that names no account plays with the source's default account, and only with it: where the default
/// account does not see the device, or sees it restricted, it is refused and the log says why, though another
/// account sees the device, since playing would take that account's stream from wherever its owner listens.
#[test]
fn a_request_that_names_no_account_plays_with_the_default_account_only() {
    let restricted = MadeUpDevice {
        restricted: true,
        ..device("madeUpBedroomKids", "Bedroom")
    };
    let mut home = Home::new(&[
        (
            "dad",
            vec![
                device("madeUpLivingDad", "Living Room"),
                device("madeUpBedroomDad", "Bedroom"),
            ],
        ),
        (
            "kids",
            vec![device("madeUpLivingKids", "Living Room"), restricted],
        ),
        ("mum", vec![device("madeUpKitchenMum", "Kitchen")]),
    ]);
    assert_eq!(
        home.play("living-room", 1, "madeUpLullaby", None),
        Err(Error::NotPlayable(
            "the source has no default account".into()
        ))
    );
    home.plugin.default_account(Some("kids".into()));
    home.play("living-room", 2, "madeUpLullaby", None).unwrap();
    home.pass(Duration::from_millis(10));
    let kids = home.made_up.with("kids", |player| player.clone());
    assert_eq!(kids.active.as_deref(), Some("madeUpLivingKids"));
    assert!(kids.playing);

    assert_eq!(
        home.play("kitchen", 3, "madeUpNews", None),
        Err(Error::NotPlayable(
            "the source's default account 'kids' does not see 'kitchen'".into()
        ))
    );
    assert_eq!(
        home.play("bedroom", 4, "madeUpNews", None),
        Err(Error::NotPlayable(
            "'bedroom' is restricted for the source's default account 'kids'".into()
        ))
    );
    home.pass(Duration::from_millis(10));
    for other in ["dad", "mum"] {
        let player = home.made_up.with(other, |player| player.clone());
        assert_eq!((player.active, player.item), (None, None), "{other}");
    }
    let asked = home.made_up.asked();
    assert!(
        asked.iter().all(|asked| !asked.contains(" PUT ")
            || asked.starts_with("kids PUT /me/player/play?device_id=madeUpLivingKids")),
        "{asked:?}"
    );
    let log = home.log();
    assert!(
        log.contains("names no account does not play on the Spotify Connect device 'kitchen'"),
        "{log}"
    );
}

/// Repeat and shuffle that a read shows on are switched off, and not asked about otherwise (D211).
#[test]
fn repeat_and_shuffle_are_switched_off_only_when_they_are_on() {
    let mut home = home();
    home.play("kitchen", 1, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    let switched = |home: &Home| {
        (home.made_up.asked().into_iter())
            .filter(|asked| asked.contains("/repeat") || asked.contains("/shuffle"))
            .collect::<Vec<_>>()
    };
    assert_eq!(switched(&home), Vec::<String>::new());

    home.made_up.with("family", |player| {
        player.repeat = "context".into();
        player.shuffle = true;
    });
    home.play("kitchen", 2, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    assert_eq!(
        switched(&home),
        [
            "family PUT /me/player/repeat?state=off&device_id=madeUpKitchen",
            "family PUT /me/player/shuffle?state=false&device_id=madeUpKitchen",
        ]
    );
    let player = home.made_up.with("family", |player| player.clone());
    assert_eq!((player.repeat.as_str(), player.shuffle), ("off", false));
}

/// The player is read every 5 s while a request plays, once a second after the item's expected end, every 30 s
/// while it is paused, and never while nothing of the host's is there (D213); between reads the position is
/// counted on.
#[test]
fn the_player_is_read_as_often_as_the_request_needs() {
    let mut home = home();
    home.seconds(120);
    assert_eq!(
        home.reads("family") + home.reads("kids"),
        0,
        "nothing plays"
    );

    home.play("kitchen", 1, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    assert_eq!(
        home.reads("family"),
        1,
        "the read that confirms the request"
    );
    home.host.take();
    home.seconds(30);
    assert_eq!(home.reads("family"), 1 + 6, "every 5 s while it plays");
    let positions: Vec<u64> = (home.host.take().into_iter())
        .filter_map(|report| match report {
            Reported::PositionChanged { position, .. } => Some(position.elapsed_ms),
            _ => None,
        })
        .collect();
    assert_eq!(positions.len(), 30, "once a second: {positions:?}");
    assert!(
        positions.windows(2).all(|two| two[0] < two[1]),
        "{positions:?}"
    );

    home.plugin.pause("kitchen".into()).unwrap();
    home.pass(Duration::from_millis(10));
    let before = home.reads("family");
    home.seconds(60);
    assert_eq!(
        home.reads("family"),
        before + 2,
        "every 30 s while it is paused"
    );
    assert_eq!(home.reads("kids"), 0, "the other account is not read");

    home.plugin.resume("kitchen".into()).unwrap();
    home.pass(Duration::from_millis(10));
    home.plugin.stop("kitchen".into()).unwrap();
    home.pass(Duration::from_millis(10));
    let before = home.reads("family");
    home.seconds(90);
    assert_eq!(home.reads("family"), before, "nothing of the host's plays");
}

/// An item that ends by itself ends its request a second after its end, as the read after the expected end shows,
/// between two reads of every 5 s (D213).
#[test]
fn an_item_that_ends_by_itself_ends_its_request() {
    let mut home = home();
    let request = PlayRequest {
        start_ms: 2_000,
        ..request(1, "madeUpTune", Some("family"))
    };
    home.plugin.play("kitchen".into(), request).unwrap();
    home.pass(Duration::from_millis(10));
    home.states("kitchen", 1);
    // The reads every 5 s come at 5, 10, ... 175 and 180 s; the item ends at 178 s, and the read at 179 s sees it.
    let left = LENGTH_MS / 1000 - 2;
    home.seconds(left);
    assert_eq!(home.states("kitchen", 1), []);
    home.seconds(1);
    assert_eq!(home.states("kitchen", 1), [Transport::Stopped]);
    home.seconds(60);
    assert_eq!(home.host.take(), [], "nothing more of it");
}

/// What the service plays by itself after the item is the tail of the request: the request ends, what plays is not
/// someone else's, and it is paused unless the host hands the device the next request in time (D214).
#[test]
fn what_the_service_plays_on_by_itself_is_paused_unless_the_host_plays_next() {
    let autoplay = |home: &mut Home| {
        home.made_up.with("family", |player| {
            player.autoplay = Some(("spotify:track:madeUpRadioOfTheService".into(), 500));
        });
    };
    let mut home = home();
    autoplay(&mut home);
    home.play("kitchen", 1, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    home.seconds(LENGTH_MS / 1000 + 1);
    let reported = home.host.take();
    assert!(
        reported.contains(&Reported::TransportChanged {
            device: "kitchen".into(),
            play: 1,
            state: Transport::Stopped
        }),
        "{reported:?}"
    );
    assert!(
        !reported
            .iter()
            .any(|report| matches!(report, Reported::ForeignChanged { .. })),
        "{reported:?}"
    );
    assert!(home.made_up.with("family", |player| player.playing));
    home.pass(TAIL_GRACE);
    assert!(
        !home.made_up.with("family", |player| player.playing),
        "paused after the grace"
    );
    home.seconds(60);
    assert_eq!(home.host.take(), [], "nothing of it is reported");

    // The host hands the device the next request within the grace: nothing is paused.
    let mut home = self::home();
    autoplay(&mut home);
    home.play("kitchen", 1, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    home.seconds(LENGTH_MS / 1000 + 1);
    home.play("kitchen", 2, "madeUpNext", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    home.pass(TAIL_GRACE);
    let player = home.made_up.with("family", |player| player.clone());
    assert_eq!(player.item.as_deref(), Some("spotify:track:madeUpNext"));
    assert!(player.playing);
    let pauses = (home.made_up.asked().iter())
        .filter(|asked| asked.contains("/pause"))
        .count();
    assert_eq!(pauses, 0);
}

/// What someone else begins on the device a while before the item's end is theirs: the request ends, and what
/// they play is reported and watched every 30 s (contract 0.12, D213).
#[test]
fn what_someone_else_plays_is_reported_and_watched() {
    let mut home = home();
    home.play("living-room", 1, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    home.seconds(20);
    home.host.take();
    let living = home.plugin.devices().unwrap()[0].clone();
    home.take_over(&living);
    home.seconds(5);
    let reported = home.host.take();
    let stopped = Reported::TransportChanged {
        device: "living-room".into(),
        play: 1,
        state: Transport::Stopped,
    };
    let at = reported.iter().position(|report| *report == stopped);
    let foreign = (reported.iter()).position(|report| {
        matches!(report, Reported::ForeignChanged { playing: Some(playing), .. }
            if playing.state == Transport::Playing
                && playing.metadata.title.as_deref() == Some("Made-up madeUpSomethingElse"))
    });
    assert!(at.is_some() && foreign > at, "{reported:?}");
    let before = home.reads("family");
    home.seconds(60);
    assert_eq!(home.reads("family"), before + 2);

    // It ends on the service: that is said, and nothing is watched any more.
    home.made_up.with("family", |player| player.item = None);
    home.seconds(30);
    assert!(home.host.take().contains(&Reported::ForeignChanged {
        device: "living-room".into(),
        playing: None
    }));
    let before = home.reads("family");
    home.seconds(90);
    assert_eq!(home.reads("family"), before);
}

/// The service refuses a command: the request ends and the log says why, with the account; a device that is not
/// found has the account's list read again (D209).
#[test]
fn a_command_the_service_refuses_ends_the_request_and_the_log_says_why() {
    let mut home = home();
    home.made_up.with("family", |player| player.premium = false);
    home.play("kitchen", 1, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    assert_eq!(
        home.states("kitchen", 1),
        [Transport::Transitioning, Transport::Stopped]
    );
    let log = home.log();
    assert!(
        log.contains("for the account 'family'")
            && log.contains(
                "the account has no subscription that lets the service's player take commands"
            ),
        "{log}"
    );

    // The service says the device is restricted, which its list did not say yet.
    home.made_up.with("family", |player| {
        player.premium = true;
        for device in &mut player.devices {
            device.restricted = device.name == "Kitchen";
        }
    });
    home.play("kitchen", 3, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    let log = home.log();
    assert!(
        log.contains("the service says that the device is restricted and takes no command"),
        "{log}"
    );
    home.made_up.with("family", |player| {
        for device in &mut player.devices {
            device.restricted = false;
        }
    });

    // The kitchen is gone from the service, and is found so at a play.
    home.made_up.with("family", |player| {
        player.premium = true;
        player.devices.retain(|device| device.name != "Kitchen");
    });
    let lists = |home: &Home| {
        (home.made_up.asked().iter())
            .filter(|asked| *asked == "family GET /me/player/devices")
            .count()
    };
    let before = lists(&home);
    home.play("kitchen", 2, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    assert_eq!(
        home.states("kitchen", 2),
        [Transport::Transitioning, Transport::Stopped]
    );
    home.pass(Duration::from_millis(10));
    assert_eq!(lists(&home), before + 1, "the list is read again");
    let ids: Vec<String> = (home.plugin.devices().unwrap().into_iter())
        .map(|device| device.id)
        .collect();
    assert_eq!(ids, ["living-room"]);
}

/// A request that the device does not show at once is waited for a few reads, a second apart, and then given up.
#[test]
fn a_request_the_device_does_not_show_is_given_up_after_a_few_reads() {
    let mut home = home();
    home.made_up.with("family", |player| player.slow = 2);
    home.play("kitchen", 1, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    home.seconds(2);
    assert_eq!(
        home.states("kitchen", 1),
        [Transport::Transitioning, Transport::Playing]
    );

    home.made_up.with("family", |player| player.slow = 100);
    home.play("kitchen", 2, "madeUpOther", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    home.seconds(10);
    assert_eq!(
        home.states("kitchen", 2),
        [Transport::Transitioning, Transport::Stopped]
    );
    assert!(home.log().contains("did not start"));

    // Reads that fail count alike; reads the plugin's own count holds back do not, so the window is let pass.
    home.seconds(30);
    home.made_up.with("family", |player| {
        player.slow = 0;
        player.unwell = true;
    });
    home.play("kitchen", 3, "madeUpThird", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    home.seconds(10);
    assert_eq!(
        home.states("kitchen", 3),
        [Transport::Transitioning, Transport::Stopped]
    );
    let log = home.log();
    assert!(log.contains("could not read its player"), "{log}");
}

/// A command over the app's count of requests is refused at once, the log says when there is room, and nothing is
/// sent. A listener's command is accepted while commands have fewer than their own 4 in the window, or while the
/// window holds fewer than the ceiling of all, and refused at once otherwise; an accepted command is carried out
/// whole, its requests counted and never refused (`Urgency::Command`).
#[test]
fn a_command_over_the_count_is_refused_at_once() {
    // Ceilings of 6 requests in all, of which the first list takes one.
    let limits = Limits::with(Budget {
        all: 6,
        exploration: 0,
    });
    let mut home = Home::with(
        &[("family", vec![device("madeUpKitchen", "Kitchen")])],
        limits,
    );
    let plays = |home: &Home| {
        (home.made_up.asked().iter())
            .filter(|asked| asked.starts_with("family PUT /me/player/play"))
            .count()
    };
    // Each press takes its play and the read that shows it: the first two within the commands' own 4, the third
    // with 5 of the 6 in the window, and it passes the count; the fourth is refused.
    let mut accepted = 0;
    loop {
        match home.play("kitchen", 1 + accepted, "madeUpTune", Some("family")) {
            Ok(()) => {
                accepted += 1;
                home.pass(Duration::from_millis(10));
                assert_eq!(plays(&home), accepted as usize);
                assert_eq!(
                    home.states("kitchen", accepted),
                    [Transport::Transitioning, Transport::Playing]
                );
            }
            Err(refused) => {
                assert!(matches!(refused, Error::Timeout), "{refused:?}");
                break;
            }
        }
        assert!(accepted < 10);
    }
    assert_eq!(accepted, 3, "{:?}", home.made_up.asked());
    let sent = home.made_up.asked().len();
    assert_eq!(sent, 7);
    let log = home.log();
    assert!(
        log.contains("'kitchen' takes no command now: the plugin's count of the app's requests to the service has \
             room for one in 30 s"),
        "{log}"
    );
    home.pass(Duration::from_millis(10));
    assert_eq!(
        home.made_up.asked().len(),
        sent,
        "the refused press sent nothing"
    );
}

/// A press accepted on the last room of the window is carried out whole, as what an accepted command needs passes
/// the count; a second press in the same moment is refused, since the first was promised what it needs, so that
/// presses accepted together do not all pass.
#[test]
fn a_press_on_the_last_room_plays_and_the_next_waits() {
    let mut home = home();
    // The first lists of the two accounts and 27 commands: 29 of 30.
    let now = home.seconds.load(Ordering::SeqCst);
    for _ in 0..27 {
        home.limits.admit(now, Urgency::Command).unwrap();
    }
    assert_eq!(home.limits.room(now, Urgency::Command), Ok(()));
    home.play("kitchen", 1, "madeUpTune", Some("family"))
        .unwrap();
    assert!(matches!(
        home.play("living-room", 2, "madeUpLullaby", Some("kids")),
        Err(Error::Timeout)
    ));
    assert!(home.limits.total(now) <= highest(TESTED.all));
    home.pass(Duration::from_millis(10));
    assert_eq!(
        home.states("kitchen", 1),
        [Transport::Transitioning, Transport::Playing]
    );
    // The next is refused at once: the window is full.
    assert!(matches!(
        home.play("kitchen", 3, "madeUpTune", Some("family")),
        Err(Error::Timeout)
    ));
    // So is a pause, and a volume: they are a listener's commands too. A stop is taken.
    assert!(matches!(
        home.plugin.pause("kitchen".into()),
        Err(Error::Timeout)
    ));
    assert!(matches!(
        home.plugin.set_volume("kitchen".into(), 40),
        Err(Error::Timeout)
    ));
    assert_eq!(home.plugin.stop("kitchen".into()), Ok(()));
}

/// The volume is the one a list or a read says, and a change is sent with the account of what plays there.
#[test]
fn the_volume_is_told_and_set_with_the_account_that_plays() {
    let mut home = home();
    assert_eq!(home.plugin.volume("living-room".into()), Ok(30));
    home.play("living-room", 1, "madeUpTune", Some("kids"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    home.plugin.set_volume("living-room".into(), 45).unwrap();
    home.pass(Duration::from_millis(10));
    assert!(home.made_up.asked().contains(
        &"kids PUT /me/player/volume?volume_percent=45&device_id=madeUpLivingKids".to_owned()
    ));
    assert_eq!(home.plugin.volume("living-room".into()), Ok(45));
}

/// The output asks the service on a thread of its own, and hands the host what happened when it is polled.
#[test]
fn the_output_works_on_a_thread_of_its_own() {
    let made_up = MadeUp::default();
    made_up.account("family", vec![device("madeUpKitchen", "Kitchen")]);
    let clock = Arc::new(|| 1_800_000_000);
    let client = made_up.client("family", Limits::with(TESTED), clock);
    let host = Recorder::new();
    let mut plugin = Connect::new(Box::new(host.clone()));
    plugin.accounts(vec![("family".into(), client)]);
    let began = Instant::now();
    let wait_for = |what: &str, plugin: &mut Connect, done: &dyn Fn(&[Reported]) -> bool| {
        let mut reported = Vec::new();
        while !done(&reported) {
            assert!(
                began.elapsed() < Duration::from_secs(60),
                "waited a minute for {what}"
            );
            std::thread::sleep(Duration::from_millis(2));
            plugin.poll();
            reported.extend(host.take());
        }
    };
    wait_for("the devices", &mut plugin, &|reported| {
        reported.contains(&Reported::DevicesChanged)
    });
    plugin
        .play("kitchen".into(), request(1, "madeUpTune", Some("family")))
        .unwrap();
    wait_for("the request to play", &mut plugin, &|reported| {
        reported.contains(&Reported::TransportChanged {
            device: "kitchen".into(),
            play: 1,
            state: Transport::Playing,
        })
    });
    assert!(made_up.with("family", |player| player.playing));
}

/// Two accounts play at once while the household's screens ask as much as the plugin lets them: the reads of the
/// players take a ceiling of their own, 10 of every 30 s, read less often to fit (D213); a press is never refused
/// for the count; and exploration keeps 13 requests of every 30 s, its 20 less the 4 commands keep and the 3
/// playback keeps (D176).
#[test]
fn reads_of_players_take_neither_a_press_nor_the_share_of_exploration() {
    let mut home = Home::new(&[
        ("family", vec![device("madeUpKitchen", "Kitchen")]),
        ("kids", vec![device("madeUpLivingKids", "Living Room")]),
    ]);
    let mut browsing = home.client("family");
    let mut browse = |home: &mut Home, seconds: u64| {
        let mut admitted = 0;
        for _ in 0..seconds {
            for _ in 0..10 {
                let asked = browsing.get(Urgency::Exploration, "/me/top/artists");
                if !matches!(asked, Err(Failure::Held { .. })) {
                    admitted += 1;
                }
            }
            home.seconds(1);
        }
        admitted
    };
    home.play("kitchen", 1, "madeUpTune", Some("family"))
        .unwrap();
    home.play("living-room", 2, "madeUpLullaby", Some("kids"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    browse(&mut home, 30);
    let reads = home.reads("family") + home.reads("kids");
    assert_eq!(
        browse(&mut home, 90),
        39,
        "13 of every 30 s while anything is watched"
    );
    let read = home.reads("family") + home.reads("kids") - reads;
    assert!(
        (20..=30).contains(&read),
        "10 of every 30 s at most: {read}"
    );

    // A press every 5 s, on one device and the other, while the screens ask on.
    for press in 0..18_u64 {
        let (device, account) = match press % 2 {
            0 => ("kitchen", "family"),
            _ => ("living-room", "kids"),
        };
        home.play(device, 10 + press, "madeUpNext", Some(account))
            .unwrap_or_else(|refused| panic!("press {press} is refused: {refused:?}"));
        home.pass(Duration::from_millis(10));
        browse(&mut home, 5);
    }
    let log = home.log();
    assert!(!log.contains("did not take"), "{log}");
}

/// A read a moment after a play may show the item not going yet: it is read again a second later, as a request
/// that starts, and the request plays when the item goes, without waiting 30 s as for a paused one.
#[test]
fn a_first_read_that_shows_the_item_not_going_yet_is_read_again() {
    let mut home = home();
    home.made_up.with("family", |player| player.stale = 2);
    home.play("kitchen", 1, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    home.seconds(2);
    assert_eq!(
        home.states("kitchen", 1),
        [Transport::Transitioning, Transport::Playing]
    );
    assert_eq!(home.reads("family"), 3);

    // A device that shows the item paused at every read is taken for paused at the last of them.
    let mut home = self::home();
    home.made_up.with("family", |player| player.stale = 100);
    home.play("kitchen", 1, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    home.seconds(5);
    assert_eq!(
        home.states("kitchen", 1),
        [Transport::Transitioning, Transport::Paused]
    );
}

/// A player that says it goes on after the item's end while its position stands still there plays nothing more:
/// the request ends at the second read that shows the position unmoved after the end counted on.
#[test]
fn a_player_that_stands_at_the_end_while_it_says_it_plays_ends_the_request() {
    let mut home = home();
    home.made_up.with("family", |player| player.ghost = true);
    let request = PlayRequest {
        start_ms: LENGTH_MS - 6_000,
        ..request(1, "madeUpTune", Some("family"))
    };
    home.plugin.play("kitchen".into(), request).unwrap();
    home.pass(Duration::from_millis(10));
    // Reads at 5 s (at 179 s of the item), at 7 s, a second after the end (the end, playing), and at 8 s, a second
    // after the end counted on from that read (the same position): the request ends at the last.
    home.seconds(7);
    assert_eq!(
        home.states("kitchen", 1),
        [Transport::Transitioning, Transport::Playing]
    );
    home.seconds(1);
    assert_eq!(home.states("kitchen", 1), [Transport::Stopped]);
}

/// An item the service ends before the length it gave, as when it stops with the position at 0, ends the request
/// at the next read; it is not taken for a pause.
#[test]
fn an_item_the_service_ends_early_ends_its_request() {
    let mut home = home();
    home.play("kitchen", 1, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    home.seconds(7);
    home.states("kitchen", 1);
    home.made_up.with("family", |player| {
        player.playing = false;
        player.progress_ms = 0;
    });
    home.seconds(5);
    assert_eq!(home.states("kitchen", 1), [Transport::Stopped]);
}

/// The account moves the request's item to another of its devices: the request on the first ends, and what plays
/// on the other is the account's own and not watched as someone else's.
#[test]
fn an_item_moved_to_another_device_ends_the_request() {
    let mut home = home();
    home.play("kitchen", 1, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    home.seconds(3);
    home.host.take();
    home.made_up.with("family", |player| {
        player.active = Some("madeUpLivingFamily".into());
    });
    home.seconds(5);
    let reported = home.host.take();
    assert!(
        reported.contains(&Reported::TransportChanged {
            device: "kitchen".into(),
            play: 1,
            state: Transport::Stopped
        }),
        "{reported:?}"
    );
    assert!(
        !reported
            .iter()
            .any(|report| matches!(report, Reported::ForeignChanged { .. })),
        "{reported:?}"
    );
    let before = home.reads("family");
    home.seconds(60);
    assert_eq!(home.reads("family"), before, "nothing is watched");
}

/// What someone else plays and is watched on a device moves to another: it is no longer on the first, which says
/// so, and nothing is watched any more.
#[test]
fn what_someone_else_plays_moved_to_another_device_is_watched_no_more() {
    let mut home = home();
    home.play("kitchen", 1, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    let kitchen = (home.plugin.devices().unwrap().into_iter())
        .find(|device| device.id == "kitchen")
        .unwrap();
    home.take_over(&kitchen);
    home.seconds(5);
    home.host.take();
    home.made_up.with("family", |player| {
        player.active = Some("madeUpLivingFamily".into());
    });
    home.seconds(30);
    assert!(home.host.take().contains(&Reported::ForeignChanged {
        device: "kitchen".into(),
        playing: None
    }));
    let before = home.reads("family");
    home.seconds(90);
    assert_eq!(home.reads("family"), before);
}

/// The account no longer lists the device that another account still lists: its request there ended.
#[test]
fn a_device_the_account_no_longer_lists_ends_its_request() {
    let mut home = home();
    home.play("living-room", 1, "madeUpLullaby", Some("kids"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    home.states("living-room", 1);
    home.made_up.with("kids", |player| player.devices.clear());
    home.pass(DEVICES_EVERY);
    assert_eq!(home.states("living-room", 1), [Transport::Stopped]);
    let ids: Vec<String> = (home.plugin.devices().unwrap().into_iter())
        .map(|device| device.id)
        .collect();
    assert_eq!(ids, ["living-room", "kitchen"], "the family still sees it");
}

/// The service gives a device another identifier: a play with the old one is not found, the account's list is read
/// again at once, and the next play reaches the device by its new identifier (D209).
#[test]
fn a_device_whose_identifier_changed_is_found_again() {
    let mut home = home();
    home.made_up.with("family", |player| {
        for device in &mut player.devices {
            if device.name == "Kitchen" {
                device.id = Some("madeUpKitchenAgain".into());
            }
        }
    });
    home.play("kitchen", 1, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    assert_eq!(
        home.states("kitchen", 1),
        [Transport::Transitioning, Transport::Stopped]
    );
    home.pass(Duration::from_millis(10));
    home.play("kitchen", 2, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    assert_eq!(
        home.states("kitchen", 2),
        [Transport::Transitioning, Transport::Playing]
    );
    assert!(
        home.made_up
            .asked()
            .contains(&"family PUT /me/player/play?device_id=madeUpKitchenAgain".to_owned())
    );
}

/// Five accounts play at once: their players are read less often, in turn, so that all fit within watching's 10
/// requests of every 30 s, and none waits for the others; a press on any of them is reported playing at the read
/// that follows the play, at once, since the reads of a request that starts are part of its command (D213).
#[test]
fn every_press_plays_at_once_while_five_accounts_play() {
    let accounts = ["one", "two", "three", "four", "five"];
    let devices: Vec<(&str, Vec<MadeUpDevice>)> = (accounts.iter())
        .map(|account| (*account, vec![device(&format!("madeUp{account}"), account)]))
        .collect();
    let mut home = Home::new(&devices);
    // A moment apart, as presses come: plays accepted in the same moment are each counted with what they need.
    for (at, account) in accounts.iter().enumerate() {
        home.play(account, at as u64 + 1, "madeUpTune", Some(account))
            .unwrap();
        home.pass(Duration::from_millis(10));
    }
    home.host.take();
    let before: Vec<usize> = accounts.iter().map(|account| home.reads(account)).collect();
    home.seconds(120);
    let read: Vec<usize> = (accounts.iter().zip(&before))
        .map(|(account, before)| home.reads(account) - before)
        .collect();
    // Each is read every 30 s × 5 / 7 (the 10 of watching less 3 for the lists of devices), about 21 s: 5 or 6
    // times in 120 s, and never twice as often as another.
    assert!(read.iter().all(|read| (5..=6).contains(read)), "{read:?}");
    for (at, account) in accounts.iter().enumerate() {
        let play = 10 + at as u64;
        home.play(account, play, "madeUpOther", Some(account))
            .unwrap_or_else(|refused| panic!("{account} is refused: {refused:?}"));
        home.pass(Duration::from_millis(10));
        assert_eq!(
            home.states(account, play),
            [Transport::Transitioning, Transport::Playing],
            "{account}"
        );
        home.seconds(1);
    }
}

/// Marks of favourites, the question who signed in and the screens at full rate, while two accounts play, never
/// take the 4 requests of a window that are a listener's commands' (D176): a press every 15 s plays.
#[test]
fn marks_and_browsing_leave_a_press_its_room() {
    let mut home = home();
    home.play("kitchen", 1, "madeUpTune", Some("family"))
        .unwrap();
    home.play("living-room", 2, "madeUpLullaby", Some("kids"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    let mut browsing = home.client("family");
    let mut marking = home.client("kids");
    for press in 0..12_u64 {
        // Each 15 s: the screens as fast as they may, and two marks of each account, as many as the source lets
        // one account send in 30 s, less one.
        for second in 0..15 {
            for _ in 0..10 {
                let _ = browsing.get(Urgency::Exploration, "/me/top/artists");
            }
            if second < 2 {
                for mark in [&mut browsing, &mut marking] {
                    let path = "/me/library?uris=spotify:track:madeUpLiked";
                    let _ = mark.change(Urgency::Playback, Method::Put, path);
                }
            }
            if second == 0 {
                let _ = browsing.who(Urgency::Playback);
            }
            home.seconds(1);
        }
        let (device, account) = match press % 2 {
            0 => ("kitchen", "family"),
            _ => ("living-room", "kids"),
        };
        home.play(device, 10 + press, "madeUpNext", Some(account))
            .unwrap_or_else(|refused| panic!("press {press} is refused: {refused:?}"));
        home.pass(Duration::from_millis(10));
        assert_eq!(
            home.states(device, 10 + press),
            [Transport::Transitioning, Transport::Playing],
            "press {press}"
        );
    }
}

/// A stop pauses the device. While the service refuses for a while, the pause is asked again, and the device is
/// meanwhile watched as playback the host did not start; one the service will not pause stays watched, and the
/// log says so.
#[test]
fn a_stop_the_service_refuses_is_asked_again_or_watched() {
    let mut home = home();
    home.play("kitchen", 1, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    home.made_up.with("family", |player| player.busy = 2);
    home.host.take();
    home.plugin.stop("kitchen".into()).unwrap();
    home.pass(Duration::from_millis(10));
    let reported = home.host.take();
    assert!(reported.contains(&Reported::TransportChanged {
        device: "kitchen".into(),
        play: 1,
        state: Transport::Stopped
    }));
    assert!(
        (reported.iter()).any(|report| matches!(report, Reported::ForeignChanged { device, playing: Some(_) } if device == "kitchen")),
        "{reported:?}"
    );
    home.seconds(5);
    assert!(!home.made_up.with("family", |player| player.playing));
    assert!(
        (home.host.take().iter()).any(|report| matches!(report, Reported::ForeignChanged { device, playing: None } if device == "kitchen"))
    );
    let pauses = (home.made_up.asked().iter())
        .filter(|asked| asked.starts_with("family PUT /me/player/pause"))
        .count();
    assert_eq!(pauses, 3, "refused twice, taken at the third");

    // A refusal that does not pass: the device plays on, watched, and the log says it.
    home.play("kitchen", 2, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    home.made_up.with("family", |player| player.premium = false);
    home.plugin.stop("kitchen".into()).unwrap();
    home.seconds(10);
    assert!(home.made_up.with("family", |player| player.playing));
    assert!(
        home.log()
            .contains("plays on, watched as playback the host did not start")
    );
    let reported = home.host.take();
    assert!(
        !(reported.iter())
            .any(|report| matches!(report, Reported::ForeignChanged { playing: None, .. })),
        "{reported:?}"
    );
}

/// A position that stands still in the middle of an item, while the player says that it plays, does not end the
/// request, however long: only one that stands at or past the item's expected end does.
#[test]
fn a_long_stall_in_the_middle_of_an_item_does_not_end_its_request() {
    let mut home = home();
    home.play("kitchen", 1, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    home.seconds(30);
    home.made_up.with("family", |player| player.stalled = true);
    home.host.take();
    home.seconds(60);
    assert_eq!(home.states("kitchen", 1), []);
    home.made_up.with("family", |player| player.stalled = false);
    home.seconds(10);
    assert!(home.made_up.with("family", |player| player.playing));
    assert_eq!(home.states("kitchen", 1), []);
}

/// An account taken out of the configuration while it plays pauses what it played, with its client, and the
/// request ends.
#[test]
fn an_account_taken_out_while_it_plays_pauses_its_device() {
    let mut home = home();
    home.play("living-room", 1, "madeUpLullaby", Some("kids"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    home.host.take();
    let family = home.client("family");
    home.plugin.accounts(vec![("family".into(), family)]);
    home.pass(Duration::from_millis(10));
    assert!(
        home.made_up
            .asked()
            .contains(&"kids PUT /me/player/pause?device_id=madeUpLivingKids".to_owned())
    );
    assert!(!home.made_up.with("kids", |player| player.playing));
    assert_eq!(home.states("living-room", 1), [Transport::Stopped]);
}

/// What the service names a device is kept to 64 characters without control characters, in the device's name and
/// in the log.
#[test]
fn a_devices_name_is_bounded_and_without_control_characters() {
    let long = format!("Living\u{7}\u{1b}[31m Room {}", "x".repeat(200));
    let mut home = Home::new(&[(
        "family",
        vec![
            device("madeUpLiving", &long),
            device("madeUpLivingAgain", &long),
        ],
    )]);
    let devices = home.plugin.devices().unwrap();
    assert_eq!(devices.len(), 2);
    for device in &devices {
        assert!(device.name.chars().count() <= 64, "{}", device.name);
        assert!(
            !device.name.chars().any(char::is_control),
            "{:?}",
            device.name
        );
    }
    let log = home.log();
    assert!(log.contains("more than one device"), "{log}");
    assert!(
        !log.chars()
            .any(|character| character.is_control() && character != '\n'),
        "{log:?}"
    );
}

/// When the count holds back reads of several players at once, the one read longest ago is read first, so that the
/// accounts are read in turn and none waits for the others for ever (D213).
#[test]
fn players_held_back_by_the_count_are_read_in_turn() {
    // Watching's share is 2 of every 30 s here, less than three accounts playing and their lists ask for.
    let limits = Limits::with(Budget {
        all: 30,
        exploration: 28,
    });
    let accounts = ["one", "two", "three"];
    let devices: Vec<(&str, Vec<MadeUpDevice>)> = (accounts.iter())
        .map(|account| (*account, vec![device(&format!("madeUp{account}"), account)]))
        .collect();
    let mut home = Home::with(&devices, limits);
    for (at, account) in accounts.iter().enumerate() {
        home.play(account, at as u64 + 1, "madeUpTune", Some(account))
            .unwrap();
    }
    home.pass(Duration::from_millis(10));
    let before: Vec<usize> = accounts.iter().map(|account| home.reads(account)).collect();
    home.seconds(600);
    let read: Vec<usize> = (accounts.iter().zip(&before))
        .map(|(account, before)| home.reads(account) - before)
        .collect();
    let (least, most) = (read.iter().min().unwrap(), read.iter().max().unwrap());
    assert!(*least >= 2 && most - least <= 1, "{read:?}");
}

/// Everything at once, through one count (D176, the table of `limits`): the node has described its screens while
/// nothing played, background's 15 of the window; then two accounts play on Connect devices and are watched, the
/// node has a hundred placed items to be described by the source's worker, and for 50 s the household opens a list
/// every 5 s, marks a favourite every 15 s and hands a device a new item every 10 s. The source is the plugin's own,
/// with its worker on a thread of its own, over the same app and clock as the output; the made-up service answers
/// the source's questions with "not found", which is an answer and costs one request as any. Every press is served
/// within the bound stated here: a play is accepted at once and reported playing at the first read, which follows
/// the play at once; a list and a mark are answered within the 10 s the host waits for a list (`LISTING_WAIT`):
/// five lists of a window are exploration's own and a mark is playback's, and a sixth list waits for a request to
/// leave a window that the presses, the reads and the commands fill. The descriptions wait meanwhile, as the
/// presses take what they leave.
#[test]
fn every_press_is_served_while_everything_asks_at_once() {
    use jukelet_plugin_api::source::Source;
    use jukelet_plugin_api::types::Page;
    use jukelet_plugin_spotify::Spotify;

    let mut home = Home::new(&[
        ("family", vec![device("madeUpKitchen", "Kitchen")]),
        ("kids", vec![device("madeUpLivingKids", "Living Room")]),
    ]);
    let mut source = Spotify::new(home.client("family"));
    // Background took its share while nothing played: its 15 less the accounts' first lists.
    let now = home.seconds.load(Ordering::SeqCst);
    let mut background = 0;
    while home.limits.admit(now, Urgency::Background).is_ok() {
        background += 1;
    }
    assert_eq!(background, 13);
    home.play("kitchen", 1, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    home.play("living-room", 2, "madeUpLullaby", Some("kids"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    let placed: Vec<String> = (1..=100)
        .map(|number| format!("spotify:track:madeUpPlaced{number}"))
        .collect();
    let mut described = vec![false; placed.len()];
    // What was asked and not answered yet, with the second it was asked at.
    let mut lists: Vec<(u64, String)> = Vec::new();
    let mut marks: Vec<(u64, String)> = Vec::new();
    let mut plays: Vec<u64> = Vec::new();
    let mut longest_play = 0;
    let (mut lists_served, mut marks_served, mut plays_served) = (0, 0, 0);
    let mut longest = 0;
    let mut play = 2;
    for second in 0..60_u64 {
        // The node asks again for what it has not had described, as it does for every item it shows.
        for (id, done) in placed.iter().zip(described.iter_mut()) {
            if !*done && source.get(id.clone(), None) != Err(Error::Timeout) {
                *done = true;
            }
        }
        let pressed = second < 50;
        if pressed && second % 5 == 1 {
            lists.push((second, format!("spotify:artist:madeUpBrowsed{second}")));
        }
        if pressed && second % 15 == 7 {
            marks.push((second, format!("spotify:track:madeUpMarked{second}")));
        }
        if pressed && second % 10 == 3 {
            plays.push(second);
        }
        // A play that is refused is pressed again a second later, as a listener does; the log says when there is
        // room.
        if let Some(&asked) = plays.first() {
            let (device, account) = match (play + 1) % 2 {
                0 => ("living-room", "kids"),
                _ => ("kitchen", "family"),
            };
            match home.play(device, play + 1, "madeUpTune", Some(account)) {
                Err(refused) => {
                    assert_eq!(refused, Error::Timeout);
                    let log = home.log();
                    assert!(log.contains("takes no command now"), "{log}");
                    assert!(
                        second - asked < 10,
                        "the play asked at {asked} s waits at {second} s"
                    );
                }
                Ok(()) => {
                    plays.remove(0);
                    play += 1;
                    longest_play = longest_play.max(second - asked);
                    home.pass(Duration::from_millis(10));
                    let states: Vec<Transport> = (home.host.take().into_iter())
                        .filter_map(|report| match report {
                            Reported::TransportChanged {
                                play: number,
                                state,
                                ..
                            } if number == play => Some(state),
                            _ => None,
                        })
                        .collect();
                    assert_eq!(
                        states,
                        [Transport::Transitioning, Transport::Playing],
                        "the play asked at {asked} s"
                    );
                    plays_served += 1;
                }
            }
        }
        // The worker asks what it has room for, the most urgent first; a list or a mark is asked again by the
        // host until it is answered.
        std::thread::sleep(Duration::from_millis(300));
        lists.retain(|(asked, id)| {
            let answer = source.children(
                id.clone(),
                Page {
                    cursor: None,
                    limit: 50,
                },
                None,
            );
            if answer == Err(Error::Timeout) {
                assert!(
                    second - asked < 10,
                    "the list {id} asked at {asked} s waits at {second} s"
                );
                return true;
            }
            longest = longest.max(second - asked);
            lists_served += 1;
            false
        });
        marks.retain(|(asked, id)| {
            if source.set_favourite(id.clone(), true, None) == Err(Error::Timeout) {
                assert!(
                    second - asked < 10,
                    "the mark {id} asked at {asked} s waits at {second} s"
                );
                return true;
            }
            longest = longest.max(second - asked);
            marks_served += 1;
            false
        });
        home.seconds(1);
    }
    assert_eq!((lists_served, marks_served, plays_served), (10, 3, 5));
    assert!(lists.is_empty() && marks.is_empty() && plays.is_empty());
    let descriptions = described.iter().filter(|done| **done).count();
    // The players were watched meanwhile, each read about every 7 s.
    let reads = home.reads("family") + home.reads("kids");
    assert!(reads >= 15, "{reads}");
    eprintln!(
        "everything at once: lists {lists_served}, marks {marks_served}, plays {plays_served}, the longest wait \
         {longest} s, of a play {longest_play} s, {descriptions} items described, {reads} reads of the players, {} \
         requests",
        home.made_up.asked().len()
    );
}

/// How many requests the made-up service was sent, and how many the count holds, at the home's time.
fn sent_and_counted(home: &Home) -> (u32, u32) {
    let sent = u32::try_from(home.made_up.asked().len()).unwrap();
    (sent, home.limits.total(home.seconds.load(Ordering::SeqCst)))
}

/// What a play was promised in the count is given up when its request ends while it starts because its device is
/// gone: the count holds what was sent, and nothing more.
#[test]
fn a_play_whose_device_goes_while_it_starts_gives_up_its_promise() {
    let mut home = home();
    home.made_up.with("family", |player| player.stale = 100);
    // The lists are read again 2 s after the play.
    home.pass(DEVICES_EVERY - Duration::from_secs(2));
    let (sent, counted) = sent_and_counted(&home);
    home.play("kitchen", 1, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    let (now_sent, now_counted) = sent_and_counted(&home);
    assert!(now_counted - counted > now_sent - sent, "promised");
    home.made_up.with("family", |player| {
        player.devices.retain(|device| device.name != "Kitchen");
    });
    home.seconds(3);
    assert_eq!(
        home.states("kitchen", 1),
        [Transport::Transitioning, Transport::Stopped]
    );
    let (now_sent, now_counted) = sent_and_counted(&home);
    assert_eq!(now_counted - counted, now_sent - sent);
}

/// Likewise when the account of a request that starts is taken out of the configuration: its device is paused and
/// what the play was promised is given up.
#[test]
fn a_play_whose_account_goes_while_it_starts_gives_up_its_promise() {
    let mut home = home();
    home.made_up.with("family", |player| player.stale = 100);
    let (sent, counted) = sent_and_counted(&home);
    home.play("living-room", 1, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    let (now_sent, now_counted) = sent_and_counted(&home);
    assert!(now_counted - counted > now_sent - sent, "promised");
    let kids = home.client("kids");
    home.plugin.accounts(vec![("kids".into(), kids)]);
    home.pass(Duration::from_millis(10));
    assert_eq!(
        home.states("living-room", 1),
        [Transport::Transitioning, Transport::Stopped]
    );
    let (now_sent, now_counted) = sent_and_counted(&home);
    assert_eq!(now_counted - counted, now_sent - sent);
}

/// An output dropped while a play it accepted starts takes what the play was promised with it: the count is the
/// source's alone at once, as without the output, and holds what was sent.
#[test]
fn an_output_dropped_with_a_play_starting_leaves_the_count_as_without_it() {
    let mut home = home();
    home.made_up.with("family", |player| player.stale = 100);
    home.play("kitchen", 1, "madeUpTune", Some("family"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    let (sent, counted) = sent_and_counted(&home);
    assert!(counted > sent, "promised");
    let now = home.seconds.load(Ordering::SeqCst);
    let limits = home.limits.clone();
    drop(home);
    assert_eq!(limits.total(now), sent);
    // As without the output: exploration under 20 of everything, playback under 30.
    let mut explored = 0;
    while limits.admit(now, Urgency::Exploration).is_ok() {
        explored += 1;
    }
    assert_eq!(explored, 20 - sent);
    let mut played = 0;
    while limits.admit(now, Urgency::Playback).is_ok() {
        played += 1;
    }
    assert_eq!(played, 10);
}

/// The detailed level of the log has a line for each command sent to a device, with the device's word and the times
/// it was sent and answered, and a line for each change a read of a player shows; neither names the account or the
/// service's identifier of the device. The normal level has neither.
#[test]
fn the_detailed_log_says_each_command_and_each_change_a_player_shows() {
    let mut home = home();
    home.play("living-room", 1, "madeUpLullaby", Some("kids"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    let log = home.log();
    assert!(!log.contains("Spotify Connect"), "{log}");

    home.plugin.log_in_detail(true);
    home.play("living-room", 2, "madeUpNews", Some("kids"))
        .unwrap();
    home.pass(Duration::from_millis(10));
    home.seconds(2);
    let log = home.log();
    let lines: Vec<&str> = log.lines().collect();
    let command = (lines.iter())
        .find(|line| line.starts_with("Spotify Connect device 'living-room': PUT /me/player/play "))
        .unwrap_or_else(|| panic!("{log}"));
    assert!(command.contains("\"spotify:track:madeUpNews\""), "{log}");
    let times = |line: &str, after: &str| -> String {
        let at = line.find(after).unwrap_or_else(|| panic!("{line}")) + after.len();
        line[at..at + 12].to_owned()
    };
    let (sent, done) = (times(command, ": sent "), times(command, ", done "));
    for time in [&sent, &done] {
        let parts: Vec<&str> = time.split([':', '.']).collect();
        assert_eq!(parts.len(), 4, "{time}");
        assert!(
            parts.iter().all(|part| part.parse::<u32>().is_ok()),
            "{time}"
        );
    }
    assert!(sent <= done, "{log}");
    let read = "Spotify Connect: the player of the source's account 2 shows the device 'living-room': PLAYING \
                spotify:track:madeUpNews at ";
    let reads: Vec<&&str> = (lines.iter())
        .filter(|line| line.starts_with(read))
        .collect();
    assert_eq!(reads.len(), 1, "a change is said once: {log}");
    assert!(reads[0].contains(" (answered "), "{log}");
    for secret in ["kids", "family", "madeUpLiving", "device_id"] {
        assert!(!log.contains(secret), "{secret}: {log}");
    }
}
