//! The Sonos plugin on a network of the test's: speakers that answer as Sonos speakers do, as far as the plugin
//! asks them.

use jukelet_plugin_api::output::{Device, Output, PlayRequest, Position, Transport};
use jukelet_plugin_api::types::{Encoding, Error, HttpStream, LocalFile, PlayableForm};
use jukelet_plugin_sonos::Sonos;
use jukelet_plugin_sonos::http::Failed;
use jukelet_plugin_sonos::speaker::{Description, PositionInfo};
use jukelet_plugin_sonos::topology::Member;
use jukelet_plugin_sonos::worker::{ASK, Network};
use jukelet_sdk::{Recorder, Reported, output};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// A speaker as the test makes it behave.
#[derive(Clone)]
struct Speaker {
    description: Description,
    /// Whether it answers a search; one named in the settings is found without.
    searchable: bool,
    answers: bool,
    refuses: bool,
    /// Whether it can open the streams it is handed.
    opens: bool,
    state: String,
    uri: String,
    metadata: String,
    elapsed_ms: u64,
    /// Whether it reports `TRANSITIONING` once more before it plays.
    starting: bool,
    /// The address of the coordinator of its group, if it is in another's group.
    coordinator: Option<String>,
    /// Whether it plays only as a part of another, as the second of a stereo pair.
    invisible: bool,
    /// How often it was told to stop.
    stops: usize,
}

/// The speakers, and how often each was asked how it plays.
#[derive(Default)]
struct Speakers(
    Mutex<BTreeMap<String, Speaker>>,
    Mutex<BTreeMap<String, usize>>,
);

impl Speakers {
    fn add(&self, host: &str, room: &str) {
        let description = Description {
            udn: format!("RINCON_{}", host.replace('.', "")),
            room: room.into(),
            model: "SYMFONISK Bookshelf".into(),
        };
        let speaker = Speaker {
            description,
            searchable: true,
            answers: true,
            refuses: false,
            opens: true,
            state: "STOPPED".into(),
            uri: String::new(),
            metadata: String::new(),
            elapsed_ms: 0,
            starting: false,
            coordinator: None,
            invisible: false,
            stops: 0,
        };
        self.0.lock().unwrap().insert(host.into(), speaker);
    }

    fn with<T>(&self, host: &str, change: impl FnOnce(&mut Speaker) -> T) -> T {
        change(
            self.0
                .lock()
                .unwrap()
                .get_mut(host)
                .expect("the test made the speaker"),
        )
    }

    fn asked(&self, host: &str) -> usize {
        self.1.lock().unwrap().get(host).copied().unwrap_or(0)
    }

    fn answering(&self, host: &str) -> Result<Speaker, Failed> {
        let speakers = self.0.lock().unwrap();
        match speakers.get(host) {
            Some(speaker) if speaker.answers => Ok(speaker.clone()),
            _ => Err(Failed(format!("{host}:1400: connection refused"))),
        }
    }
}

impl Network for Speakers {
    fn search(&self) -> Result<BTreeSet<String>, String> {
        let speakers = self.0.lock().unwrap();
        let answering = speakers
            .iter()
            .filter(|(_, speaker)| speaker.answers && speaker.searchable);
        Ok(answering.map(|(host, _)| host.clone()).collect())
    }

    fn describe(&self, host: &str) -> Result<Description, Failed> {
        Ok(self.answering(host)?.description)
    }

    fn play_uri(&self, host: &str, uri: &str, metadata: &str) -> Result<(), Failed> {
        let speaker = self.answering(host)?;
        if speaker.refuses {
            return Err(Failed(format!(
                "{host}: SetAVTransportURI failed with UPnP error 714"
            )));
        }
        self.with(host, |speaker| {
            speaker.uri = uri.into();
            speaker.metadata = metadata.into();
            speaker.state = if speaker.opens {
                "TRANSITIONING"
            } else {
                "STOPPED"
            }
            .into();
            speaker.elapsed_ms = 0;
        });
        Ok(())
    }

    fn stop(&self, host: &str) -> Result<(), Failed> {
        self.answering(host)?;
        self.with(host, |speaker| {
            speaker.state = "STOPPED".into();
            speaker.stops += 1;
        });
        Ok(())
    }

    fn transport_state(&self, host: &str) -> Result<String, Failed> {
        *self.1.lock().unwrap().entry(host.into()).or_default() += 1;
        self.answering(host)?;
        Ok(self.with(host, |speaker| {
            let state = speaker.state.clone();
            if state == "TRANSITIONING" && !std::mem::take(&mut speaker.starting) {
                speaker.state = "PLAYING".into();
            }
            if state == "PLAYING" {
                speaker.elapsed_ms += 1000;
            }
            state
        }))
    }

    fn current_uri(&self, host: &str) -> Result<String, Failed> {
        Ok(self.answering(host)?.uri)
    }

    fn topology(&self, host: &str) -> Result<Vec<Member>, Failed> {
        self.answering(host)?;
        let speakers = self.0.lock().unwrap();
        let udn_of = |host: &str| speakers[host].description.udn.clone();
        Ok((speakers.iter())
            .map(|(host, speaker)| Member {
                udn: speaker.description.udn.clone(),
                coordinator: udn_of(speaker.coordinator.as_deref().unwrap_or(host)),
                host: Some(host.clone()),
                room: speaker.description.room.clone(),
                invisible: speaker.invisible,
            })
            .collect())
    }

    fn position_info(&self, host: &str) -> Result<PositionInfo, Failed> {
        let speaker = self.answering(host)?;
        Ok(PositionInfo {
            elapsed_ms: Some(speaker.elapsed_ms),
            duration_ms: None,
        })
    }
}

struct Room {
    speakers: Arc<Speakers>,
    plugin: Sonos,
    host: Recorder,
    now: Instant,
}

fn room(hosts: &[&str]) -> Room {
    let speakers = Arc::new(Speakers::default());
    speakers.add("192.168.1.38", "Salon");
    speakers.add("192.168.1.40", "Pokój Mii");
    let host = Recorder::new();
    let hosts = hosts.iter().map(|host| String::from(*host)).collect();
    let mut room = Room {
        plugin: Sonos::on(speakers.clone(), hosts, Box::new(host.clone())),
        speakers,
        host,
        now: Instant::now(),
    };
    room.tick();
    room
}

impl Room {
    /// One second goes by and the plugin is polled.
    fn tick(&mut self) {
        self.now += ASK;
        self.plugin.poll_at(self.now);
    }
}

fn stream(url: &str, live: bool) -> PlayableForm {
    PlayableForm::HttpStream(HttpStream {
        url: url.into(),
        encoding: Encoding {
            container: Some("mp3".into()),
            codec: Some("mp3".into()),
        },
        live,
    })
}

fn request(play: u64, form: PlayableForm) -> PlayRequest {
    PlayRequest {
        play,
        form,
        title: "Trójka & co".into(),
    }
}

impl output::Harness for Room {
    fn output(&mut self) -> &mut dyn Output {
        &mut self.plugin
    }

    fn reported(&mut self) -> Vec<Reported> {
        self.host.take()
    }

    fn settle(&mut self) {
        for _ in 0..4 {
            self.tick();
        }
    }

    fn playable(&mut self, _: &Device) -> PlayableForm {
        stream("http://stream.example/trojka.mp3", true)
    }

    fn unacceptable(&mut self, _: &Device) -> Option<PlayableForm> {
        Some(stream("https://stream.example/trojka.mp3", true))
    }
}

#[test]
fn the_plugin_passes_the_output_suite() {
    output::check(&mut room(&[]));
}

#[test]
fn speakers_are_found_and_named_by_their_rooms() {
    let mut room = room(&[]);
    assert_eq!(room.host.take(), [Reported::DevicesChanged]);
    let devices = room.plugin.devices().unwrap();
    let names: Vec<(&str, &str)> = devices
        .iter()
        .map(|device| (device.id.as_str(), device.name.as_str()))
        .collect();
    assert_eq!(names, [("salon", "Salon"), ("pokoj-mii", "Pokój Mii")]);
    assert!(
        devices
            .iter()
            .all(|device| device.accepts.http_schemes == ["http"] && !device.volume)
    );
    let mut log = room.plugin.take_log();
    log.sort();
    assert_eq!(
        log,
        [
            "found the Sonos speaker 'pokoj-mii'",
            "found the Sonos speaker 'salon'"
        ]
    );
}

#[test]
fn a_speaker_named_in_the_settings_is_found_without_a_search() {
    let speakers = Arc::new(Speakers::default());
    speakers.add("192.168.1.38", "Salon");
    speakers.with("192.168.1.38", |speaker| speaker.searchable = false);
    let host = Recorder::new();
    let mut plugin = Sonos::on(
        speakers,
        vec!["192.168.1.38".into(), "192.168.1.99".into()],
        Box::new(host),
    );
    plugin.poll_at(Instant::now());
    assert_eq!(plugin.devices().unwrap().len(), 1);
    assert!(
        plugin
            .take_log()
            .iter()
            .any(|line| line.starts_with("no Sonos speaker answers at 192.168.1.99")),
        "an address in the settings that does not answer is said"
    );
}

#[test]
fn a_live_stream_plays_as_radio_with_the_title() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "salon".into(),
            request(1, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    room.speakers.with("192.168.1.38", |speaker| {
        assert_eq!(speaker.uri, "x-rincon-mp3radio://stream.example/trojka.mp3");
        assert!(
            speaker
                .metadata
                .contains("<dc:title>Trójka &amp; co</dc:title>")
        );
        assert!(speaker.metadata.contains("audioBroadcast"));
    });
    room.plugin
        .play(
            "salon".into(),
            request(2, stream("http://node.lan/media/ab.mp3", false)),
        )
        .unwrap();
    room.speakers.with("192.168.1.38", |speaker| {
        assert_eq!(speaker.uri, "http://node.lan/media/ab.mp3");
        assert!(speaker.metadata.contains("musicTrack"));
    });
}

#[test]
fn the_transport_and_the_position_are_reported_for_the_request() {
    let mut room = room(&[]);
    room.host.take();
    room.speakers
        .with("192.168.1.38", |speaker| speaker.starting = true);
    room.plugin
        .play(
            "salon".into(),
            request(7, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    // Twice transitioning, then playing for two seconds.
    for _ in 0..4 {
        room.tick();
    }
    let changed = |state| Reported::TransportChanged {
        device: "salon".into(),
        play: 7,
        state,
    };
    let at = |elapsed_ms| Reported::PositionChanged {
        device: "salon".into(),
        play: 7,
        position: Position {
            elapsed_ms,
            duration_ms: None,
        },
    };
    assert_eq!(
        room.host.take(),
        [
            changed(Transport::Transitioning),
            changed(Transport::Playing),
            at(1000),
            at(2000)
        ]
    );
}

#[test]
fn a_speaker_that_someone_else_gives_another_stream_ends_jukelet_s_request() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "salon".into(),
            request(1, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    room.tick();
    room.tick();
    room.host.take();
    // Someone plays something from the Sonos app.
    room.speakers.with("192.168.1.38", |speaker| {
        speaker.uri = "x-sonos-spotify:track".into()
    });
    room.tick();
    assert_eq!(
        room.host.take(),
        [Reported::TransportChanged {
            device: "salon".into(),
            play: 1,
            state: Transport::Stopped
        }]
    );
    room.tick();
    assert_eq!(room.host.take(), [], "and nothing more is said of it");
}

#[test]
fn a_request_the_speaker_refuses_stops_and_the_log_says_why() {
    let mut room = room(&[]);
    room.host.take();
    room.plugin.take_log();
    room.speakers
        .with("192.168.1.38", |speaker| speaker.refuses = true);
    room.plugin
        .play(
            "salon".into(),
            request(3, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    room.tick();
    assert_eq!(
        room.host.take(),
        [Reported::TransportChanged {
            device: "salon".into(),
            play: 3,
            state: Transport::Stopped
        }]
    );
    assert_eq!(
        room.plugin.take_log(),
        [
            "the speaker 'salon' did not take the request: 192.168.1.38: SetAVTransportURI failed with UPnP error 714"
        ]
    );
}

#[test]
fn a_speaker_that_goes_away_ends_its_request_and_leaves() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "salon".into(),
            request(1, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    room.tick();
    room.host.take();
    room.plugin.take_log();
    room.speakers
        .with("192.168.1.38", |speaker| speaker.answers = false);
    room.tick();
    assert_eq!(
        room.host.take(),
        [],
        "a speaker that does not answer once is not gone yet"
    );
    assert_eq!(
        room.plugin.take_log(),
        ["the speaker 'salon' does not say how it plays: 192.168.1.38:1400: connection refused"]
    );
    // It is gone when three searches in a row miss it, a minute apart.
    for _ in 0..120 {
        room.tick();
    }
    assert_eq!(
        room.host.take(),
        [],
        "two searches that miss it are not enough"
    );
    for _ in 0..60 {
        room.tick();
    }
    assert_eq!(
        room.host.take(),
        [
            Reported::TransportChanged {
                device: "salon".into(),
                play: 1,
                state: Transport::Stopped
            },
            Reported::DevicesChanged
        ]
    );
    assert_eq!(
        room.plugin.take_log(),
        ["the Sonos speaker 'salon' is gone"]
    );
    assert_eq!(
        room.plugin.play(
            "salon".into(),
            request(2, stream("http://stream.example/x.mp3", true))
        ),
        Err(Error::DeviceGone)
    );
}

#[test]
fn only_plain_http_streams_in_an_encoding_a_speaker_plays_are_taken() {
    let mut room = room(&[]);
    let file = PlayableForm::LocalFile(LocalFile {
        path: "/media/a.mp3".into(),
        encoding: Encoding::default(),
    });
    let opus = PlayableForm::HttpStream(HttpStream {
        url: "http://stream.example/radio.opus".into(),
        encoding: Encoding {
            container: Some("ogg".into()),
            codec: Some("opus".into()),
        },
        live: true,
    });
    for form in [file, opus, stream("https://stream.example/a.mp3", true)] {
        assert_eq!(
            room.plugin.play("salon".into(), request(1, form)),
            Err(Error::NotSupported)
        );
    }
    assert_eq!(room.plugin.volume("salon".into()), Err(Error::NotSupported));
}

/// A speaker that says it stopped before it began may only be slow to begin; one that has not begun after
/// `OPENING` cannot play the stream, and the request ends well before the core's own timeout.
#[test]
fn a_stream_the_speaker_cannot_open_ends_after_a_while() {
    let mut room = room(&[]);
    room.host.take();
    room.speakers
        .with("192.168.1.38", |speaker| speaker.opens = false);
    room.plugin
        .play(
            "salon".into(),
            request(4, stream("http://stream.example/gone.mp3", true)),
        )
        .unwrap();
    for _ in 0..6 {
        room.tick();
    }
    assert_eq!(
        room.host.take(),
        [
            Reported::TransportChanged {
                device: "salon".into(),
                play: 4,
                state: Transport::Transitioning
            },
            Reported::TransportChanged {
                device: "salon".into(),
                play: 4,
                state: Transport::Stopped
            }
        ]
    );
}

#[test]
fn a_room_with_a_stereo_pair_is_one_speaker() {
    let speakers = Arc::new(Speakers::default());
    speakers.add("192.168.1.38", "Salon");
    speakers.add("192.168.1.37", "Salon");
    speakers.with("192.168.1.37", |speaker| {
        speaker.invisible = true;
        speaker.coordinator = Some("192.168.1.38".into());
    });
    let mut plugin = Sonos::on(speakers.clone(), vec![], Box::new(Recorder::new()));
    plugin.poll_at(Instant::now());
    let devices = plugin.devices().unwrap();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].id, "salon");
    // The part of the pair sorts first by its UDN, and is still not the one played on.
    plugin
        .play(
            "salon".into(),
            request(1, stream("http://stream.example/a.mp3", true)),
        )
        .unwrap();
    speakers.with("192.168.1.38", |speaker| {
        assert_eq!(speaker.uri, "x-rincon-mp3radio://stream.example/a.mp3");
    });
    speakers.with("192.168.1.37", |speaker| assert_eq!(speaker.uri, ""));
}

#[test]
fn a_speaker_in_a_group_plays_through_its_coordinator() {
    let mut room = room(&[]);
    room.speakers.with("192.168.1.40", |speaker| {
        speaker.coordinator = Some("192.168.1.38".into())
    });
    // The groups are read at the next search.
    for _ in 0..60 {
        room.tick();
    }
    room.plugin
        .play(
            "pokoj-mii".into(),
            request(1, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    room.speakers.with("192.168.1.38", |speaker| {
        assert_eq!(speaker.uri, "x-rincon-mp3radio://stream.example/trojka.mp3");
    });
    room.speakers
        .with("192.168.1.40", |speaker| assert_eq!(speaker.uri, ""));
}

#[test]
fn a_speaker_is_told_to_stop_also_without_a_request_of_jukelet_s() {
    let mut room = room(&[]);
    room.plugin.stop("salon".into()).unwrap();
    room.tick();
    assert_eq!(
        room.speakers.with("192.168.1.38", |speaker| speaker.stops),
        1
    );
    assert_eq!(
        room.host.take(),
        [Reported::DevicesChanged],
        "and nothing is said of a request"
    );
}

#[test]
fn a_speaker_that_does_not_answer_is_asked_more_rarely() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "salon".into(),
            request(1, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    room.tick();
    room.speakers
        .with("192.168.1.38", |speaker| speaker.answers = false);
    room.plugin.take_log();
    let before = room.speakers.asked("192.168.1.38");
    // Thirty seconds: once a second would be thirty questions; doubling the wait from two seconds is four.
    for _ in 0..30 {
        room.tick();
    }
    assert_eq!(room.speakers.asked("192.168.1.38") - before, 4);
    assert_eq!(
        room.plugin.take_log(),
        ["the speaker 'salon' does not say how it plays: 192.168.1.38:1400: connection refused"],
        "said once"
    );
}

#[test]
fn two_rooms_of_one_name_are_said_and_one_is_used() {
    let speakers = Arc::new(Speakers::default());
    speakers.add("192.168.1.38", "Pokój");
    speakers.add("192.168.1.39", "Pokoj");
    let mut plugin = Sonos::on(speakers, vec![], Box::new(Recorder::new()));
    plugin.poll_at(Instant::now());
    assert_eq!(plugin.devices().unwrap().len(), 1);
    assert!(
        plugin
            .take_log()
            .contains(&"the Sonos rooms 'Pokój' and 'Pokoj' have the same name, 'pokoj'; only 'Pokój' is used".into())
    );
}

#[test]
fn an_address_that_does_not_answer_is_said_once() {
    let mut room = room(&["192.168.1.99"]);
    let said = |room: &mut Room| {
        (room.plugin.take_log().iter())
            .filter(|line| line.starts_with("no Sonos speaker answers at 192.168.1.99"))
            .count()
    };
    assert_eq!(said(&mut room), 1);
    for _ in 0..180 {
        room.tick();
    }
    assert_eq!(said(&mut room), 0, "not again at each search");
}
