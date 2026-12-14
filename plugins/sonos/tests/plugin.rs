//! The Sonos plugin on a network of the test's: speakers that answer as Sonos speakers do, as far as the plugin
//! asks them.

use jukelet_plugin_api::output::{Device, NowPlaying, Output, PlayRequest, Position, Transport};
use jukelet_plugin_api::types::{Encoding, Error, HttpStream, LocalFile, PlayableForm, ServiceUri};
use jukelet_plugin_sonos::Sonos;
use jukelet_plugin_sonos::events::{Granted, Notified, Service};
use jukelet_plugin_sonos::http::Failed;
use jukelet_plugin_sonos::speaker::{self, Description, PositionInfo};
use jukelet_plugin_sonos::topology::Member;
use jukelet_plugin_sonos::worker::{ASK, Network};
use jukelet_sdk::{Recorder, Reported, output};
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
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
    /// The points it was moved to, in milliseconds.
    seeks: Vec<u64>,
    /// How many more seeks it refuses while it plays, as one that fills its buffer.
    refuses_seeks: u8,
    volume: u8,
    /// Whether it grants subscriptions to its events.
    subscribes: bool,
    /// Whether it still says its old state once after a pause or going on, as a speaker asked at that moment does.
    lags: bool,
    /// The state it moves to after its next answer, when it lags.
    pending: Option<String>,
    /// Its queue: the URI and the metadata of each entry.
    queue: Vec<(String, String)>,
    /// How often its queue was emptied.
    emptied: usize,
    /// The URI of the track it plays, as it says it; none while it plays a stream.
    track_uri: Option<String>,
    /// What it says the track it plays is.
    track: NowPlaying,
    /// The identifier it lists the Spotify service with, if it offers the service.
    spotify: Option<u32>,
    /// Whether it says which services it offers.
    lists_services: bool,
    /// Whether it answers the question which services it offers at all.
    answers_services: bool,
    /// How many items of a service it still refuses to take into its queue.
    refuses_items: u8,
    /// How many starts of its queue it still takes and stays stopped after.
    stays_stopped: u8,
    /// How many items it still takes into its queue without its answer coming.
    answers_late: u8,
    /// How it goes through its queue.
    play_mode: String,
    /// How often it was asked which services it offers.
    asked_services: u32,
    /// The address its household names it by, when the test knows it by a name.
    address: Option<String>,
    /// How long it takes to answer anything.
    answers_after: Duration,
}

impl Speaker {
    /// Moves to a state at once, or after its next answer when it lags.
    fn change(&mut self, state: &str) {
        match self.lags {
            true => self.pending = Some(state.into()),
            false => self.state = state.into(),
        }
    }
}

/// The speakers, how often each was asked how it plays, and the subscriptions they granted.
#[derive(Default)]
struct Speakers(
    Mutex<BTreeMap<String, Speaker>>,
    Mutex<BTreeMap<String, usize>>,
    Mutex<Vec<Subscribed>>,
);

/// A subscription a speaker granted, or a renewal of one.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Subscribed {
    host: String,
    service: Service,
    callback: String,
    sid: String,
    renewal: bool,
}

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
            seeks: Vec::new(),
            refuses_seeks: 0,
            volume: 30,
            subscribes: true,
            lags: false,
            pending: None,
            queue: Vec::new(),
            emptied: 0,
            track_uri: None,
            track: NowPlaying::default(),
            spotify: Some(9),
            lists_services: true,
            answers_services: true,
            refuses_items: 0,
            stays_stopped: 0,
            answers_late: 0,
            play_mode: "NORMAL".into(),
            asked_services: 0,
            address: None,
            answers_after: Duration::ZERO,
        };
        self.0.lock().unwrap().insert(host.into(), speaker);
    }

    /// The speaker at a host: by the name the test gave it, or by the address its household names it by.
    fn key(&self, host: &str) -> Option<String> {
        let speakers = self.0.lock().unwrap();
        if speakers.contains_key(host) {
            return Some(host.to_owned());
        }
        (speakers.iter())
            .find(|(_, speaker)| speaker.address.as_deref() == Some(host))
            .map(|(key, _)| key.clone())
    }

    fn with<T>(&self, host: &str, change: impl FnOnce(&mut Speaker) -> T) -> T {
        let key = self.key(host).expect("the test made the speaker");
        change(
            self.0
                .lock()
                .unwrap()
                .get_mut(&key)
                .expect("the test made the speaker"),
        )
    }

    fn subscribed(&self) -> Vec<Subscribed> {
        self.2.lock().unwrap().clone()
    }

    /// The identifier of the subscription to a service of a speaker, as last granted.
    fn sid(&self, host: &str, service: Service) -> String {
        (self.subscribed().into_iter().rev())
            .find(|subscribed| subscribed.host == host && subscribed.service == service)
            .expect("the plugin subscribed")
            .sid
    }

    fn asked(&self, host: &str) -> usize {
        self.1.lock().unwrap().get(host).copied().unwrap_or(0)
    }

    fn answering(&self, host: &str) -> Result<Speaker, Failed> {
        let key = self.key(host).unwrap_or_default();
        let slow = (self.0.lock().unwrap().get(&key))
            .map_or(Duration::ZERO, |speaker| speaker.answers_after);
        std::thread::sleep(slow);
        let speakers = self.0.lock().unwrap();
        match speakers.get(&key) {
            Some(speaker) if speaker.answers => Ok(speaker.clone()),
            _ => Err(Failed::new(format!("{host}:1400: connection refused"))),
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
            return Err(Failed::refusal(format!(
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
            speaker.track_uri = None;
        });
        Ok(())
    }

    /// A speaker that plays its queue stops when the queue is emptied.
    fn empty_queue(&self, host: &str) -> Result<(), Failed> {
        self.answering(host)?;
        self.with(host, |speaker| {
            speaker.queue.clear();
            speaker.emptied += 1;
            if speaker.uri.starts_with("x-rincon-queue:") {
                speaker.state = "STOPPED".into();
                speaker.track_uri = None;
            }
        });
        Ok(())
    }

    fn enqueue(&self, host: &str, uri: &str, metadata: &str) -> Result<(), Failed> {
        self.answering(host)?;
        self.with(host, |speaker| {
            if speaker.refuses_items > 0 {
                speaker.refuses_items -= 1;
                return Err(Failed::refusal(format!(
                    "{host}: AddURIToQueue failed with UPnP error 800"
                )));
            }
            speaker.queue.push((uri.into(), metadata.into()));
            // One that takes the item and whose answer does not come.
            if speaker.answers_late > 0 {
                speaker.answers_late -= 1;
                return Err(Failed::new(format!("{host}: timed out")));
            }
            Ok(())
        })
    }

    fn point_at_queue(&self, host: &str, udn: &str) -> Result<(), Failed> {
        self.answering(host)?;
        self.with(host, |speaker| {
            assert_eq!(
                udn, speaker.description.udn,
                "the queue is the speaker's own"
            );
            speaker.uri = speaker::queue_uri(udn);
            speaker.metadata = String::new();
            speaker.elapsed_ms = 0;
            speaker.state = "STOPPED".into();
        });
        Ok(())
    }

    fn set_play_mode(&self, host: &str, mode: &str) -> Result<(), Failed> {
        self.answering(host)?;
        self.with(host, |speaker| speaker.play_mode = mode.into());
        Ok(())
    }

    fn spotify_type(&self, host: &str) -> Result<Option<u32>, Failed> {
        let speaker = self.answering(host)?;
        self.with(host, |speaker| speaker.asked_services += 1);
        if !speaker.answers_services {
            return Err(Failed::new(format!("{host}:1400: timed out")));
        }
        match speaker.lists_services {
            true => Ok(speaker.spotify.map(|id| id * 256 + 7)),
            false => Err(Failed::refusal(format!(
                "{host}: ListAvailableServices failed with status 500"
            ))),
        }
    }

    fn stop(&self, host: &str) -> Result<(), Failed> {
        self.answering(host)?;
        self.with(host, |speaker| {
            speaker.state = "STOPPED".into();
            speaker.stops += 1;
        });
        Ok(())
    }

    /// A track pauses; a radio station stops, keeping its URI, as a speaker does.
    fn pause(&self, host: &str) -> Result<(), Failed> {
        self.answering(host)?;
        self.with(host, |speaker| {
            let state = match speaker.uri.starts_with(speaker::RADIO) {
                true => "STOPPED",
                false => "PAUSED_PLAYBACK",
            };
            speaker.change(state);
        });
        Ok(())
    }

    /// A track moves to the point, while it plays or is paused; one that opens refuses, as a speaker does.
    fn seek(&self, host: &str, ms: u64) -> Result<(), Failed> {
        self.answering(host)?;
        self.with(host, |speaker| match speaker.state.as_str() {
            "PLAYING" | "PAUSED_PLAYBACK" if speaker.refuses_seeks > 0 => {
                speaker.refuses_seeks -= 1;
                Err(Failed::refusal(format!(
                    "{host}: Seek failed with UPnP error 701"
                )))
            }
            "PLAYING" | "PAUSED_PLAYBACK" => {
                speaker.elapsed_ms = ms;
                speaker.seeks.push(ms);
                Ok(())
            }
            _ => Err(Failed::refusal(format!(
                "{host}: Seek failed with UPnP error 701"
            ))),
        })
    }

    /// A paused track plays on; a radio station opens its stream again; a queue that is stopped starts at its first
    /// entry, whose track the speaker names itself when the entry is a container.
    fn resume(&self, host: &str) -> Result<(), Failed> {
        self.answering(host)?;
        self.with(host, |speaker| {
            if speaker.uri.starts_with("x-rincon-queue:") && speaker.state == "STOPPED" {
                if speaker.stays_stopped > 0 {
                    speaker.stays_stopped -= 1;
                    return;
                }
                let Some((uri, _)) = speaker.queue.first() else {
                    return;
                };
                speaker.track_uri = Some(match uri.strip_prefix("x-rincon-cpcontainer:") {
                    Some(_) => {
                        "x-sonos-spotify:spotify%3atrack%3amadeUpFirstOfMany?sid=9&flags=8232&sn=1"
                            .into()
                    }
                    None => format!("x-sonos-spotify:{uri}?sid=9&flags=8232&sn=1"),
                });
                speaker.state = "TRANSITIONING".into();
                return;
            }
            let state = match speaker.state.as_str() {
                "STOPPED" => "TRANSITIONING",
                _ => "PLAYING",
            };
            speaker.change(state);
        });
        Ok(())
    }

    fn transport_state(&self, host: &str) -> Result<String, Failed> {
        *self.1.lock().unwrap().entry(host.into()).or_default() += 1;
        self.answering(host)?;
        Ok(self.with(host, |speaker| {
            let state = speaker.state.clone();
            if let Some(pending) = speaker.pending.take() {
                speaker.state = pending;
                return state;
            }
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
                host: Some(speaker.address.clone().unwrap_or_else(|| host.clone())),
                room: speaker.description.room.clone(),
                invisible: speaker.invisible,
            })
            .collect())
    }

    fn volume(&self, host: &str) -> Result<u8, Failed> {
        *self
            .1
            .lock()
            .unwrap()
            .entry(format!("volume of {host}"))
            .or_default() += 1;
        Ok(self.answering(host)?.volume)
    }

    fn set_volume(&self, host: &str, percent: u8) -> Result<(), Failed> {
        self.answering(host)?;
        // A speaker that takes volume in steps of two.
        self.with(host, |speaker| speaker.volume = percent / 2 * 2);
        Ok(())
    }

    fn subscribe(
        &self,
        host: &str,
        service: Service,
        callback: &str,
        sid: Option<&str>,
    ) -> Result<Granted, Failed> {
        let speaker = self.answering(host)?;
        if !speaker.subscribes {
            return Err(Failed::new(format!("{host}: SUBSCRIBE answered 503")));
        }
        let mut subscribed = self.2.lock().unwrap();
        let sid = sid.map_or_else(
            || format!("uuid:{host}-{service:?}-{}", subscribed.len()),
            String::from,
        );
        subscribed.push(Subscribed {
            host: host.into(),
            service,
            callback: callback.into(),
            sid: sid.clone(),
            renewal: callback.is_empty(),
        });
        Ok(Granted {
            sid,
            lease: Duration::from_secs(1800),
        })
    }

    fn unsubscribe(&self, _: &str, _: Service, _: &str) {}

    fn own_address(&self, _: &str) -> Option<IpAddr> {
        Some("192.0.2.10".parse().unwrap())
    }

    fn position_info(&self, host: &str) -> Result<PositionInfo, Failed> {
        let speaker = self.answering(host)?;
        Ok(PositionInfo {
            elapsed_ms: Some(speaker.elapsed_ms),
            duration_ms: None,
            track_uri: speaker.track_uri,
            track: speaker.track,
        })
    }
}

struct Room {
    speakers: Arc<Speakers>,
    plugin: Sonos,
    host: Recorder,
    now: Instant,
}

/// The two speakers, both outputs of the host's, which asks their volumes as it attaches them.
fn room(hosts: &[&str]) -> Room {
    let mut room = unnamed_room(hosts);
    for device in ["speaker-a", "pokoj-mii"] {
        let _ = room.plugin.volume(device.into());
    }
    room
}

/// The two speakers, before the host called for either.
fn unnamed_room(hosts: &[&str]) -> Room {
    let speakers = Arc::new(Speakers::default());
    speakers.add("192.0.2.38", "Speaker A");
    speakers.add("192.0.2.40", "Pokój Mii");
    let host = Recorder::new();
    let hosts = hosts.iter().map(|host| String::from(*host)).collect();
    let mut room = Room {
        plugin: Sonos::on(speakers.clone(), hosts, Some(41234), Box::new(host.clone())),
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
        start_ms: 0,
        account: None,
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

    /// Someone plays from the Sonos app on the speaker of the room.
    fn take_over(&mut self, device: &Device) -> bool {
        let speakers = self.speakers.0.lock().unwrap();
        let (host, _) = (speakers.iter())
            .find(|(_, speaker)| speaker.description.room == device.name)
            .expect("the device is a room of the test's");
        let host = host.clone();
        drop(speakers);
        self.speakers.with(&host, |speaker| {
            speaker.uri = "x-sonos-spotify:track".into();
            speaker.state = "PLAYING".into();
            speaker.track = NowPlaying {
                title: Some("Something else".into()),
                ..NowPlaying::default()
            };
        });
        true
    }
}

#[test]
fn the_plugin_passes_the_output_suite() {
    output::check(&mut room(&[]));
}

#[test]
fn speakers_are_found_and_named_by_their_rooms() {
    let mut room = room(&[]);
    let volume = |device: &str| Reported::VolumeChanged {
        device: device.into(),
        percent: 30,
    };
    assert_eq!(
        room.host.take(),
        [
            Reported::DevicesChanged,
            volume("pokoj-mii"),
            volume("speaker-a")
        ],
        "each speaker says its volume when it is found"
    );
    let devices = room.plugin.devices().unwrap();
    let names: Vec<(&str, &str)> = devices
        .iter()
        .map(|device| (device.id.as_str(), device.name.as_str()))
        .collect();
    assert_eq!(
        names,
        [("speaker-a", "Speaker A"), ("pokoj-mii", "Pokój Mii")]
    );
    assert!(
        devices
            .iter()
            .all(|device| device.accepts.http_schemes == ["http"] && device.volume)
    );
    let mut log = room.plugin.take_log();
    log.sort();
    assert_eq!(
        log,
        [
            "found the Sonos speaker 'pokoj-mii'",
            "found the Sonos speaker 'speaker-a'"
        ]
    );
}

#[test]
fn a_look_finds_the_speakers_and_asks_nothing_of_what_they_play() {
    let speakers = Speakers::default();
    speakers.add("192.0.2.38", "Speaker A");
    speakers.add("192.0.2.39", "Pokój Mii");
    speakers.with("192.0.2.39", |speaker| speaker.state = "PLAYING".into());

    let found = jukelet_plugin_sonos::look(&speakers).expect("the search works");

    let found: Vec<(&str, &str, &str)> = (found.iter())
        .map(|(id, description)| {
            (
                id.as_str(),
                description.room.as_str(),
                description.model.as_str(),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            ("speaker-a", "Speaker A", "SYMFONISK Bookshelf"),
            ("pokoj-mii", "Pokój Mii", "SYMFONISK Bookshelf")
        ]
    );
    assert!(
        speakers.subscribed().is_empty(),
        "no speaker is subscribed to"
    );
    for host in ["192.0.2.38", "192.0.2.39"] {
        assert_eq!(speakers.asked(host), 0, "no speaker is asked how it plays");
        speakers.with(host, |speaker| {
            assert_eq!(
                (speaker.stops, speaker.emptied, speaker.uri.as_str()),
                (0, 0, "")
            );
        });
    }
    assert_eq!(
        speakers.with("192.0.2.39", |speaker| speaker.state.clone()),
        "PLAYING"
    );
}

#[test]
fn a_speaker_named_in_the_settings_is_found_without_a_search() {
    let speakers = Arc::new(Speakers::default());
    speakers.add("192.0.2.38", "Speaker A");
    speakers.with("192.0.2.38", |speaker| speaker.searchable = false);
    let host = Recorder::new();
    let mut plugin = Sonos::on(
        speakers,
        vec!["192.0.2.38".into(), "192.0.2.99".into()],
        None,
        Box::new(host),
    );
    plugin.poll_at(Instant::now());
    assert_eq!(plugin.devices().unwrap().len(), 1);
    assert!(
        plugin
            .take_log()
            .iter()
            .any(|line| line.starts_with("no Sonos speaker answers at 192.0.2.99")),
        "an address in the settings that does not answer is said"
    );
}

#[test]
fn a_live_stream_plays_as_radio_with_the_title() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "speaker-a".into(),
            request(1, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    room.speakers.with("192.0.2.38", |speaker| {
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
            "speaker-a".into(),
            request(2, stream("http://node.lan/media/ab.mp3", false)),
        )
        .unwrap();
    room.speakers.with("192.0.2.38", |speaker| {
        assert_eq!(speaker.uri, "http://node.lan/media/ab.mp3");
        assert!(speaker.metadata.contains("musicTrack"));
    });
}

#[test]
fn the_transport_and_the_position_are_reported_for_the_request() {
    let mut room = room(&[]);
    room.host.take();
    room.speakers
        .with("192.0.2.38", |speaker| speaker.starting = true);
    room.plugin
        .play(
            "speaker-a".into(),
            request(7, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    // Twice transitioning, then playing for two seconds.
    for _ in 0..4 {
        room.tick();
    }
    let changed = |state| Reported::TransportChanged {
        device: "speaker-a".into(),
        play: 7,
        state,
    };
    let at = |elapsed_ms| Reported::PositionChanged {
        device: "speaker-a".into(),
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

/// A request that starts later on is moved there once the speaker plays (contract 0.4, D25): the speaker refuses a
/// seek while it opens the stream. Its first position afterwards says where it began; a live stream is not moved.
#[test]
fn a_request_starts_where_it_was_left() {
    let mut room = room(&[]);
    room.host.take();
    room.speakers
        .with("192.0.2.38", |speaker| speaker.starting = true);
    let mut later = request(7, stream("http://node.lan/media/story.mp3", false));
    later.start_ms = 754_000;
    room.plugin.play("speaker-a".into(), later).unwrap();
    for _ in 0..4 {
        room.tick();
    }
    room.speakers.with("192.0.2.38", |speaker| {
        assert_eq!(speaker.seeks, [754_000]);
    });
    let at = |elapsed_ms| Reported::PositionChanged {
        device: "speaker-a".into(),
        play: 7,
        position: Position {
            elapsed_ms,
            duration_ms: None,
        },
    };
    let reported = room.host.take();
    // Nothing from before the seek: the first position is where it began, a second later.
    assert_eq!(reported.last(), Some(&at(755_000)), "{reported:?}");
    assert!(!reported.contains(&at(1000)), "{reported:?}");

    let mut live = request(8, stream("http://stream.example/trojka.mp3", true));
    live.start_ms = 754_000;
    room.plugin.play("speaker-a".into(), live).unwrap();
    for _ in 0..4 {
        room.tick();
    }
    room.speakers.with("192.0.2.38", |speaker| {
        assert_eq!(speaker.seeks, [754_000]);
    });
}

/// A speaker that refuses to move while it fills its buffer is asked again, and its position is not reported until it
/// moved; one that keeps refusing plays from the beginning, and the log says so (found by the review of D2).
#[test]
fn a_seek_that_is_refused_is_asked_again_a_few_times() {
    let mut room = room(&[]);
    room.host.take();
    room.speakers
        .with("192.0.2.38", |speaker| speaker.refuses_seeks = 2);
    let mut later = request(7, stream("http://node.lan/media/story.mp3", false));
    later.start_ms = 52_000;
    room.plugin.play("speaker-a".into(), later).unwrap();
    for _ in 0..5 {
        room.tick();
    }
    room.speakers.with("192.0.2.38", |speaker| {
        assert_eq!(speaker.seeks, [52_000]);
    });
    let positions: Vec<u64> = (room.host.take().into_iter())
        .filter_map(|report| match report {
            Reported::PositionChanged { position, .. } => Some(position.elapsed_ms),
            _ => None,
        })
        .collect();
    assert!(positions.iter().all(|at| *at >= 52_000), "{positions:?}");

    let mut stubborn = crate::room(&[]);
    stubborn.host.take();
    stubborn
        .speakers
        .with("192.0.2.38", |speaker| speaker.refuses_seeks = 9);
    let mut later = request(8, stream("http://node.lan/media/story.mp3", false));
    later.start_ms = 52_000;
    stubborn.plugin.play("speaker-a".into(), later).unwrap();
    for _ in 0..6 {
        stubborn.tick();
    }
    let log = stubborn.plugin.take_log();
    assert!(
        log.iter()
            .any(|line| line.contains("plays from the beginning")),
        "{log:?}"
    );
}

/// A request of Jukelet's is paused and goes on; the plugin says so at once, and nothing is paused that Jukelet did
/// not start (row C9).
#[test]
fn a_request_is_paused_and_goes_on() {
    let mut room = room(&[]);
    assert!(matches!(
        room.plugin.pause("speaker-a".into()),
        Err(jukelet_plugin_api::types::Error::NotPlayable(_))
    ));
    room.plugin
        .play(
            "speaker-a".into(),
            request(7, stream("http://stream.example/story.mp3", false)),
        )
        .unwrap();
    // Until it plays: a request that still starts has no sound to hold. A track pauses; a radio station, which the
    // speaker stops, is the next test's.
    for _ in 0..3 {
        room.tick();
    }
    room.host.take();
    let changed = |state| Reported::TransportChanged {
        device: "speaker-a".into(),
        play: 7,
        state,
    };
    room.plugin.pause("speaker-a".into()).unwrap();
    room.tick();
    assert!(room.host.take().contains(&changed(Transport::Paused)));
    assert!(
        room.speakers
            .with("192.0.2.38", |speaker| speaker.state == "PAUSED_PLAYBACK")
    );
    assert!(matches!(
        room.plugin.pause("speaker-a".into()),
        Err(jukelet_plugin_api::types::Error::NotPlayable(_))
    ));
    room.plugin.resume("speaker-a".into()).unwrap();
    room.tick();
    assert!(room.host.take().contains(&changed(Transport::Playing)));
    assert!(
        room.speakers
            .with("192.0.2.38", |speaker| speaker.state == "PLAYING")
    );
}

/// What the host is told of what someone else plays on speaker A.
fn elsewhere(reported: Vec<Reported>) -> Vec<Option<(Transport, Option<String>)>> {
    (reported.into_iter())
        .map(|reported| match reported {
            Reported::ForeignChanged { device, playing } if device == "speaker-a" => {
                playing.map(|foreign| (foreign.state, foreign.metadata.title))
            }
            other => panic!("only what someone else plays is reported, not {other:?}"),
        })
        .collect()
}

/// Someone plays on speaker A from the Sonos app, as from a track of a service.
fn someone_plays(room: &Room, state: &str) {
    room.speakers.with("192.0.2.38", |speaker| {
        speaker.uri = "x-sonos-spotify:track".into();
        speaker.state = state.into();
        speaker.track = NowPlaying {
            title: Some("Blue in Green".into()),
            artist: Some("Miles Davis".into()),
            album: None,
        };
    });
}

/// A speaker that someone else gives another stream ends Jukelet's request, and what it plays then is reported as
/// someone else's, after the request's end, until it is over (contract 0.12).
#[test]
fn a_speaker_that_someone_else_gives_another_stream_ends_jukelet_s_request() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "speaker-a".into(),
            request(1, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    room.tick();
    room.tick();
    room.host.take();
    someone_plays(&room, "PLAYING");
    room.tick();
    let mut reported = room.host.take();
    assert_eq!(
        reported.remove(0),
        Reported::TransportChanged {
            device: "speaker-a".into(),
            play: 1,
            state: Transport::Stopped
        }
    );
    let playing = Some((Transport::Playing, Some("Blue in Green".into())));
    assert_eq!(elsewhere(reported), std::slice::from_ref(&playing));
    // Where it is is said at each question while it plays, and nothing else changes.
    room.tick();
    assert_eq!(elsewhere(room.host.take()), [playing]);
    // It is over when the speaker stops.
    room.speakers
        .with("192.0.2.38", |speaker| speaker.state = "STOPPED".into());
    room.tick();
    assert_eq!(elsewhere(room.host.take()), [None]);
    room.tick();
    assert_eq!(room.host.take(), [], "and nothing more is said of it");
}

/// A speaker that someone else gives another stream before its first answer about Jukelet's request ends the request
/// at its second answer, and is not stopped (found by the third reading of row D4).
#[test]
fn a_request_someone_else_takes_before_its_first_answer_ends_at_the_second() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "speaker-a".into(),
            request(1, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    someone_plays(&room, "PLAYING");
    room.tick();
    room.host.take();
    room.tick();
    let reported = room.host.take();
    assert_eq!(
        reported.first(),
        Some(&Reported::TransportChanged {
            device: "speaker-a".into(),
            play: 1,
            state: Transport::Stopped
        }),
        "{reported:?}"
    );
    assert_eq!(room.speakers.with("192.0.2.38", |speaker| speaker.stops), 0);
}

/// A stop of a request whose speaker last said it plays someone else's ends the request and leaves the speaker
/// playing (found by the third reading of row D4).
#[test]
fn a_stop_after_an_answer_of_someone_else_s_leaves_the_speaker_alone() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "speaker-a".into(),
            request(1, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    someone_plays(&room, "PLAYING");
    room.tick();
    room.host.take();
    room.plugin.stop("speaker-a".into()).unwrap();
    room.tick();
    let reported = room.host.take();
    assert_eq!(
        reported.first(),
        Some(&Reported::TransportChanged {
            device: "speaker-a".into(),
            play: 1,
            state: Transport::Stopped
        }),
        "{reported:?}"
    );
    assert_eq!(room.speakers.with("192.0.2.38", |speaker| speaker.stops), 0);
    assert_eq!(
        room.speakers
            .with("192.0.2.38", |speaker| speaker.state.clone()),
        "PLAYING"
    );
}

/// What someone else plays is paused and goes on as a request of Jukelet's (D196), and a stop, which is Jukelet's of
/// its own requests, leaves it alone.
#[test]
fn what_someone_else_plays_is_paused_and_goes_on_and_is_not_stopped() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "speaker-a".into(),
            request(1, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    room.tick();
    room.tick();
    someone_plays(&room, "PLAYING");
    room.tick();
    room.host.take();
    let stops = room.speakers.with("192.0.2.38", |speaker| speaker.stops);
    room.plugin.stop("speaker-a".into()).unwrap();
    room.tick();
    assert_eq!(
        room.speakers.with("192.0.2.38", |speaker| (
            speaker.stops,
            speaker.state.clone()
        )),
        (stops, "PLAYING".into())
    );
    room.host.take();

    room.plugin.pause("speaker-a".into()).unwrap();
    room.plugin.poll_at(room.now);
    let paused = Some((Transport::Paused, Some("Blue in Green".into())));
    assert_eq!(
        elsewhere(room.host.take()),
        std::slice::from_ref(&paused),
        "said at once"
    );
    assert!(
        room.speakers
            .with("192.0.2.38", |speaker| speaker.state == "PAUSED_PLAYBACK")
    );
    assert!(matches!(
        room.plugin.pause("speaker-a".into()),
        Err(jukelet_plugin_api::types::Error::NotPlayable(_))
    ));
    room.tick();
    assert_eq!(
        elsewhere(room.host.take()),
        [],
        "and not again while it stays paused"
    );
    room.plugin.resume("speaker-a".into()).unwrap();
    room.plugin.poll_at(room.now);
    let reported = elsewhere(room.host.take());
    assert_eq!(
        reported[0],
        Some((Transport::Playing, Some("Blue in Green".into())))
    );
    assert!(
        room.speakers
            .with("192.0.2.38", |speaker| speaker.state == "PLAYING")
    );
}

/// A speaker told to pause a radio station that someone else plays stops it, keeping its URI: that is a pause until
/// it plays again, and among the first answers after going on, a stop is from before.
#[test]
fn a_station_someone_else_plays_stays_paused_while_the_speaker_says_it_stopped() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "speaker-a".into(),
            request(1, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    room.tick();
    room.tick();
    room.speakers.with("192.0.2.38", |speaker| {
        speaker.uri = "x-rincon-mp3radio://radio.example/other.mp3".into();
        speaker.track = NowPlaying::default();
    });
    room.tick();
    room.host.take();
    room.plugin.pause("speaker-a".into()).unwrap();
    for _ in 0..5 {
        room.tick();
    }
    let states: Vec<Option<Transport>> = (elsewhere(room.host.take()).into_iter())
        .map(|reported| reported.map(|(state, _)| state))
        .collect();
    assert_eq!(states, [Some(Transport::Paused)]);
    assert!(
        room.speakers
            .with("192.0.2.38", |speaker| speaker.state == "STOPPED")
    );
    room.plugin.resume("speaker-a".into()).unwrap();
    for _ in 0..3 {
        room.tick();
    }
    let states: Vec<Option<Transport>> = (elsewhere(room.host.take()).into_iter())
        .map(|reported| reported.map(|(state, _)| state))
        .collect();
    assert_eq!(
        states.first(),
        Some(&Some(Transport::Playing)),
        "{states:?}"
    );
    assert!(!states.contains(&None), "{states:?}");
    assert_eq!(states.last(), Some(&Some(Transport::Playing)), "{states:?}");
}

/// A speaker that does not pause what someone else plays is said to play on, so that the host learns that the press
/// changed nothing.
#[test]
fn a_pause_of_what_someone_else_plays_that_the_speaker_refuses_says_it_plays_on() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "speaker-a".into(),
            request(1, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    room.tick();
    room.tick();
    someone_plays(&room, "PLAYING");
    room.tick();
    room.host.take();
    room.plugin.take_log();
    room.speakers
        .with("192.0.2.38", |speaker| speaker.answers = false);
    room.plugin.pause("speaker-a".into()).unwrap();
    room.plugin.poll_at(room.now);
    assert_eq!(
        elsewhere(room.host.take()),
        [Some((Transport::Playing, Some("Blue in Green".into())))]
    );
    assert!((room.plugin.take_log().iter()).any(|line| {
        line.starts_with("the speaker 'speaker-a' did not pause what someone else plays")
    }),);
}

/// A speaker that plays no request of Jukelet's and begins to play, as its event says, is watched: what it plays is
/// reported until it is over, and a request of Jukelet's takes the speaker without another word of it.
#[test]
fn what_someone_else_begins_on_an_idle_speaker_is_reported_from_its_event() {
    let mut room = room(&[]);
    room.host.take();
    someone_plays(&room, "PLAYING");
    // Without an event the plugin does not ask a speaker that plays nothing of Jukelet's.
    room.tick();
    assert_eq!(room.host.take(), []);
    let sid = room.speakers.sid("192.0.2.38", Service::Transport);
    let playing =
        r#"<Event><InstanceID val="0"><TransportState val="PLAYING"/></InstanceID></Event>"#;
    room.plugin
        .deliver(event("192.0.2.38", sid.clone(), playing));
    room.tick();
    assert_eq!(
        elsewhere(room.host.take()),
        [Some((Transport::Playing, Some("Blue in Green".into())))]
    );
    room.plugin
        .play(
            "speaker-a".into(),
            request(2, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    room.tick();
    room.tick();
    let reported = room.host.take();
    assert!(
        !(reported.iter()).any(|reported| matches!(reported, Reported::ForeignChanged { .. })),
        "{reported:?}"
    );
    // An event that came late, of the request's own playing, is no one else's.
    room.plugin.stop("speaker-a".into()).unwrap();
    room.tick();
    room.host.take();
    room.plugin.deliver(event("192.0.2.38", sid, playing));
    room.tick();
    room.tick();
    assert_eq!(room.host.take(), []);
}

/// What someone else plays on a speaker before the host calls for it, which the speaker's event said when it was no
/// output, is reported once the host calls for it: a speaker that plays on sends no other event until it changes.
#[test]
fn what_someone_else_plays_before_the_host_calls_for_the_speaker_is_reported() {
    let mut room = unnamed_room(&[]);
    room.host.take();
    someone_plays_and_says_so(&mut room, "PLAYING");
    room.tick();
    assert_eq!(foreign(room.host.take()), []);
    let _ = room.plugin.volume("speaker-a".into());
    room.tick();
    assert_eq!(
        foreign(room.host.take()),
        [Some((Transport::Playing, Some("Blue in Green".into())))]
    );
}

/// What the host was told of what someone else plays on speaker A, in its order: the state and the title, or its end.
type Foreigns = Vec<Option<(Transport, Option<String>)>>;

/// What the host is told of what someone else plays on speaker A, among what else it is told.
fn foreign(reported: Vec<Reported>) -> Foreigns {
    elsewhere(
        (reported.into_iter())
            .filter(|reported| matches!(reported, Reported::ForeignChanged { .. }))
            .collect(),
    )
}

/// A speaker that joined a group that plays, before the host called for it, is watched once the host does: what the
/// group plays is what its coordinator's last event said, and a coordinator that plays on sends no other.
#[test]
fn a_speaker_that_joined_a_group_that_plays_is_watched_once_the_host_calls_for_it() {
    let mut room = unnamed_room(&[]);
    room.host.take();
    room.speakers.with("192.0.2.40", |speaker| {
        speaker.uri = "x-sonos-spotify:track".into();
        speaker.state = "PLAYING".into();
        speaker.track = NowPlaying {
            title: Some("Blue in Green".into()),
            artist: None,
            album: None,
        };
    });
    let sid = room.speakers.sid("192.0.2.40", Service::Transport);
    let playing =
        r#"<Event><InstanceID val="0"><TransportState val="PLAYING"/></InstanceID></Event>"#;
    room.plugin.deliver(event("192.0.2.40", sid, playing));
    room.tick();
    // Speaker A joins the group of the other, which plays on.
    room.speakers.with("192.0.2.38", |speaker| {
        speaker.coordinator = Some("192.0.2.40".into())
    });
    for _ in 0..60 {
        room.tick();
    }
    room.host.take();
    let _ = room.plugin.volume("speaker-a".into());
    room.tick();
    assert_eq!(
        foreign(room.host.take()),
        [Some((Transport::Playing, Some("Blue in Green".into())))]
    );
}

/// How often speaker A is asked over the eleven seconds after the host calls for it, with these events of its own
/// before, and what the host is told of what someone else plays meanwhile.
fn asked_once_named(events: &[&str]) -> (usize, Foreigns) {
    let mut room = unnamed_room(&[]);
    room.host.take();
    for state in events {
        someone_plays_and_says_so(&mut room, state);
    }
    room.tick();
    room.host.take();
    let before = room.speakers.asked("192.0.2.38");
    let _ = room.plugin.volume("speaker-a".into());
    for _ in 0..11 {
        room.tick();
    }
    (
        room.speakers.asked("192.0.2.38") - before,
        foreign(room.host.take()),
    )
}

/// A speaker whose last event before the host called for it said that it stopped is not watched: it is asked as
/// often as one that never said anything, and nothing is reported. One whose last event said that it plays is.
#[test]
fn a_speaker_that_stopped_before_the_host_calls_for_it_is_not_watched() {
    let (idle, reported) = asked_once_named(&[]);
    assert_eq!(reported, []);
    let (stopped, reported) = asked_once_named(&["PLAYING", "STOPPED"]);
    assert_eq!(stopped, idle, "asked as a speaker that said nothing");
    assert_eq!(reported, []);
    let (playing, mut reported) = asked_once_named(&["PLAYING"]);
    assert!(playing > idle, "asked {playing} times, {idle} when idle");
    // Said again each second, with where it is.
    reported.dedup();
    assert_eq!(
        reported,
        [Some((Transport::Playing, Some("Blue in Green".into())))]
    );
}

/// What a coordinator said is forgotten when it is gone: one that comes back says nothing until its next event, and a
/// speaker that joins its group then is not watched on what it said before it went.
#[test]
fn what_a_coordinator_that_went_said_is_forgotten() {
    let mut room = unnamed_room(&[]);
    room.host.take();
    room.speakers
        .with("192.0.2.40", |speaker| speaker.state = "PLAYING".into());
    let sid = room.speakers.sid("192.0.2.40", Service::Transport);
    let playing =
        r#"<Event><InstanceID val="0"><TransportState val="PLAYING"/></InstanceID></Event>"#;
    room.plugin.deliver(event("192.0.2.40", sid, playing));
    room.tick();
    room.plugin.take_log();
    // It goes: three searches in a row miss it, a minute apart.
    room.speakers
        .with("192.0.2.40", |speaker| speaker.answers = false);
    for _ in 0..181 {
        room.tick();
    }
    assert!(
        (room.plugin.take_log().iter()).any(|line| line == "the Sonos speaker 'pokoj-mii' is gone")
    );
    // It comes back stopped, which no event says, and speaker A joins its group.
    room.speakers.with("192.0.2.40", |speaker| {
        speaker.answers = true;
        speaker.state = "STOPPED".into();
    });
    room.speakers.with("192.0.2.38", |speaker| {
        speaker.coordinator = Some("192.0.2.40".into())
    });
    for _ in 0..61 {
        room.tick();
    }
    room.host.take();
    let before = room.speakers.asked("192.0.2.40");
    let _ = room.plugin.volume("speaker-a".into());
    for _ in 0..11 {
        room.tick();
    }
    assert_eq!(
        room.speakers.asked("192.0.2.40") - before,
        0,
        "the coordinator is not asked what it plays"
    );
    assert_eq!(foreign(room.host.take()), []);
}

/// Someone plays on speaker A, and its coordinator's event says so.
fn someone_plays_and_says_so(room: &mut Room, state: &str) {
    room.speakers.with("192.0.2.38", |speaker| {
        speaker.uri = "x-sonos-spotify:track".into();
        speaker.state = state.into();
        speaker.track = NowPlaying {
            title: Some("Blue in Green".into()),
            artist: None,
            album: None,
        };
    });
    let sid = room.speakers.sid("192.0.2.38", Service::Transport);
    let change = format!(
        r#"<Event><InstanceID val="0"><TransportState val="{state}"/></InstanceID></Event>"#
    );
    room.plugin.deliver(event("192.0.2.38", sid, &change));
}

/// How often the speaker is asked over ten seconds, and what the host was told meanwhile.
fn asked_over_ten_seconds(room: &mut Room, host: &str) -> (usize, Vec<Reported>) {
    let before = room.speakers.asked(host);
    for _ in 0..10 {
        room.tick();
    }
    (room.speakers.asked(host) - before, room.host.take())
}

/// What someone else plays is asked about each second while it plays, for where it is; once paused, the speaker's
/// events say when it changes, and it is not asked (the review of row D4 found it asked each second without end).
/// Over ten seconds a speaker may be asked its volume once besides.
#[test]
fn what_someone_else_plays_is_asked_about_only_while_it_plays() {
    let mut room = room(&[]);
    room.host.take();
    someone_plays_and_says_so(&mut room, "PLAYING");
    room.tick();
    assert_eq!(
        elsewhere(room.host.take()),
        [Some((Transport::Playing, Some("Blue in Green".into())))]
    );
    let (asked, _) = asked_over_ten_seconds(&mut room, "192.0.2.38");
    assert!(asked >= 10, "asked {asked} times while it plays");

    someone_plays_and_says_so(&mut room, "PAUSED_PLAYBACK");
    room.tick();
    assert_eq!(
        elsewhere(room.host.take()),
        [Some((Transport::Paused, Some("Blue in Green".into())))]
    );
    let (asked, reported) = asked_over_ten_seconds(&mut room, "192.0.2.38");
    assert!(asked <= 1, "asked {asked} times while it is paused");
    assert_eq!(reported, []);

    // Paused by Jukelet, it is asked a few times while the speaker may still say its old state, then no more.
    someone_plays_and_says_so(&mut room, "PLAYING");
    room.tick();
    room.host.take();
    room.plugin.pause("speaker-a".into()).unwrap();
    room.tick();
    room.host.take();
    let (asked, reported) = asked_over_ten_seconds(&mut room, "192.0.2.38");
    assert!(asked <= 4, "asked {asked} times after Jukelet paused it");
    assert_eq!(reported, []);
    // Someone goes on with it, which its event says, and later stops it: it is over.
    someone_plays_and_says_so(&mut room, "PLAYING");
    room.tick();
    assert_eq!(
        elsewhere(room.host.take()),
        [Some((Transport::Playing, Some("Blue in Green".into())))]
    );
    someone_plays_and_says_so(&mut room, "STOPPED");
    room.tick();
    assert_eq!(elsewhere(room.host.take()), [None]);
}

/// A paused group whose coordinator's subscription lapsed and is not granted again sends no events: it is asked
/// once a minute, so that its end or its going on is still learnt (found by the second reading of row D4).
#[test]
fn a_paused_group_whose_events_lapsed_is_asked_once_a_minute() {
    let mut room = room(&[]);
    room.host.take();
    someone_plays_and_says_so(&mut room, "PLAYING");
    room.tick();
    someone_plays_and_says_so(&mut room, "PAUSED_PLAYBACK");
    room.tick();
    assert_eq!(
        elsewhere(room.host.take()),
        [
            Some((Transport::Playing, Some("Blue in Green".into()))),
            Some((Transport::Paused, Some("Blue in Green".into())))
        ]
    );
    // The subscription runs out after half its lease of half an hour and is refused from then on.
    room.speakers
        .with("192.0.2.38", |speaker| speaker.subscribes = false);
    let (asked, _) = asked_over_ten_seconds(&mut room, "192.0.2.38");
    assert!(
        asked <= 1,
        "asked {asked} times while its events still come"
    );
    for _ in 0..900 {
        room.tick();
    }
    room.host.take();
    let before = room.speakers.asked("192.0.2.38");
    for _ in 0..180 {
        room.tick();
    }
    let asked = room.speakers.asked("192.0.2.38") - before;
    assert!(
        (3..=4).contains(&asked),
        "asked {asked} times in three minutes"
    );
    // Someone stops it, which no event says: it is learnt within a minute.
    room.speakers
        .with("192.0.2.38", |speaker| speaker.state = "STOPPED".into());
    for _ in 0..61 {
        room.tick();
    }
    assert_eq!(elsewhere(room.host.take()), [None]);
}

/// A station Jukelet paused for someone else, which the speaker stops, stays paused when another speaker of the group
/// becomes its coordinator (found by the second reading of row D4, which saw it reported as over).
#[test]
fn a_station_paused_for_someone_else_stays_paused_when_the_coordinator_changes() {
    let mut room = room(&[]);
    room.host.take();
    let station = "x-rincon-mp3radio://radio.example/other.mp3";
    someone_plays_from(&mut room, station, None);
    room.plugin.pause("speaker-a".into()).unwrap();
    for _ in 0..5 {
        room.tick();
    }
    assert!(
        room.speakers
            .with("192.0.2.38", |speaker| speaker.state == "STOPPED")
    );
    room.host.take();
    // The other speaker joins and takes over the group, with the stream as it was.
    room.speakers.with("192.0.2.40", |speaker| {
        speaker.uri = station.into();
        speaker.state = "STOPPED".into();
    });
    room.speakers.with("192.0.2.38", |speaker| {
        speaker.coordinator = Some("192.0.2.40".into())
    });
    for _ in 0..60 {
        room.tick();
    }
    let reported = room.host.take();
    assert!(
        !(reported.iter())
            .any(|reported| matches!(reported, Reported::ForeignChanged { playing: None, .. })),
        "{reported:?}"
    );
}

/// A speaker the host never called for is no output of its: what someone else plays there is not watched, and the
/// speaker is not asked about it.
#[test]
fn what_someone_else_plays_on_a_speaker_that_is_no_output_is_not_watched() {
    let mut room = unnamed_room(&[]);
    room.host.take();
    someone_plays_and_says_so(&mut room, "PLAYING");
    let (asked, reported) = asked_over_ten_seconds(&mut room, "192.0.2.38");
    assert!(asked <= 1, "asked {asked} times");
    assert!(
        !(reported.iter()).any(|reported| matches!(reported, Reported::ForeignChanged { .. })),
        "{reported:?}"
    );
}

/// The speakers of a group are watched once, at the coordinator that plays for all of them: it is asked once a
/// second, not once for each speaker, each speaker is told what it plays, and a pause on one is the group's.
#[test]
fn the_speakers_of_a_group_are_watched_once_at_its_coordinator() {
    let mut room = room(&[]);
    room.speakers.with("192.0.2.40", |speaker| {
        speaker.coordinator = Some("192.0.2.38".into())
    });
    // The groups are read at the next search.
    for _ in 0..60 {
        room.tick();
    }
    room.host.take();
    someone_plays_and_says_so(&mut room, "PLAYING");
    room.tick();
    let told = |reported: Vec<Reported>| -> Vec<(String, Option<Transport>)> {
        (reported.into_iter())
            .filter_map(|reported| match reported {
                Reported::ForeignChanged { device, playing } => {
                    Some((device, playing.map(|foreign| foreign.state)))
                }
                _ => None,
            })
            .collect()
    };
    assert_eq!(
        told(room.host.take()),
        [
            ("pokoj-mii".into(), Some(Transport::Playing)),
            ("speaker-a".into(), Some(Transport::Playing))
        ]
    );
    let (asked, _) = asked_over_ten_seconds(&mut room, "192.0.2.38");
    assert!((10..=12).contains(&asked), "asked {asked} times");
    assert!(room.speakers.asked("192.0.2.40") <= 2);

    room.plugin.pause("pokoj-mii".into()).unwrap();
    room.plugin.poll_at(room.now);
    assert_eq!(
        told(room.host.take()),
        [
            ("pokoj-mii".into(), Some(Transport::Paused)),
            ("speaker-a".into(), Some(Transport::Paused))
        ]
    );
    assert!(
        room.speakers
            .with("192.0.2.38", |speaker| speaker.state == "PAUSED_PLAYBACK")
    );
}

/// A request the speaker refuses before it changed anything there leaves what someone else plays as it was: the
/// host, which took that for over when it asked for the request, is told of it again after the request's end, and
/// it can be paused (the review of row D4 found it lost). One the speaker took takes the speaker over.
#[test]
fn what_someone_else_plays_is_said_again_after_a_request_the_speaker_refused() {
    let mut room = room(&[]);
    room.host.take();
    someone_plays_and_says_so(&mut room, "PLAYING");
    room.tick();
    room.host.take();
    room.speakers
        .with("192.0.2.38", |speaker| speaker.refuses = true);
    room.plugin
        .play(
            "speaker-a".into(),
            request(1, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    room.plugin.poll_at(room.now);
    let reported = room.host.take();
    assert_eq!(
        reported.first(),
        Some(&Reported::TransportChanged {
            device: "speaker-a".into(),
            play: 1,
            state: Transport::Stopped
        }),
        "{reported:?}"
    );
    assert_eq!(
        elsewhere(reported[1..].to_vec()),
        [Some((Transport::Playing, Some("Blue in Green".into())))]
    );
    room.plugin.pause("speaker-a".into()).unwrap();
    room.tick();
    assert!(
        room.speakers
            .with("192.0.2.38", |speaker| speaker.state == "PAUSED_PLAYBACK")
    );

    room.speakers
        .with("192.0.2.38", |speaker| speaker.refuses = false);
    room.host.take();
    room.plugin
        .play(
            "speaker-a".into(),
            request(2, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    for _ in 0..3 {
        room.tick();
    }
    let reported = room.host.take();
    assert!(
        !(reported.iter()).any(|reported| matches!(reported, Reported::ForeignChanged { .. })),
        "{reported:?}"
    );
}

#[test]
fn a_request_the_speaker_refuses_stops_and_the_log_says_why() {
    let mut room = room(&[]);
    room.host.take();
    room.plugin.take_log();
    room.speakers
        .with("192.0.2.38", |speaker| speaker.refuses = true);
    room.plugin
        .play(
            "speaker-a".into(),
            request(3, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    room.tick();
    assert_eq!(
        room.host.take(),
        [Reported::TransportChanged {
            device: "speaker-a".into(),
            play: 3,
            state: Transport::Stopped
        }]
    );
    assert_eq!(
        room.plugin.take_log(),
        [
            "the speaker 'speaker-a' did not take the request: 192.0.2.38: SetAVTransportURI failed with UPnP error 714"
        ]
    );
}

#[test]
fn a_speaker_that_goes_away_ends_its_request_and_leaves() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "speaker-a".into(),
            request(1, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    room.tick();
    room.host.take();
    room.plugin.take_log();
    room.speakers
        .with("192.0.2.38", |speaker| speaker.answers = false);
    room.tick();
    assert_eq!(
        room.host.take(),
        [],
        "a speaker that does not answer once is not gone yet"
    );
    assert_eq!(
        room.plugin.take_log(),
        ["the speaker 'speaker-a' does not say how it plays: 192.0.2.38:1400: connection refused"]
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
                device: "speaker-a".into(),
                play: 1,
                state: Transport::Stopped
            },
            Reported::DevicesChanged
        ]
    );
    assert_eq!(
        room.plugin.take_log(),
        ["the Sonos speaker 'speaker-a' is gone"]
    );
    assert_eq!(
        room.plugin.play(
            "speaker-a".into(),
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
            room.plugin.play("speaker-a".into(), request(1, form)),
            Err(Error::NotSupported)
        );
    }
    assert_eq!(room.plugin.volume("speaker-a".into()), Ok(30));
}

/// A speaker that says it stopped before it began may only be slow to begin; one that has not begun after
/// `OPENING` cannot play the stream, and the request ends well before the core's own timeout.
#[test]
fn a_stream_the_speaker_cannot_open_ends_after_a_while() {
    let mut room = room(&[]);
    room.host.take();
    room.speakers
        .with("192.0.2.38", |speaker| speaker.opens = false);
    room.plugin
        .play(
            "speaker-a".into(),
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
                device: "speaker-a".into(),
                play: 4,
                state: Transport::Transitioning
            },
            Reported::TransportChanged {
                device: "speaker-a".into(),
                play: 4,
                state: Transport::Stopped
            }
        ]
    );
}

/// A request that ended before the speaker began it, given up by the plugin or stopped by the host, and that the
/// speaker begins later on is Jukelet's, not someone else's: it is stopped, as the host takes it to be, and nothing
/// of it is reported (the review of row D4 found it reported as someone else's, and a stop of it ignored).
#[test]
fn a_request_given_up_on_that_begins_late_is_stopped_and_not_reported() {
    let mut room = room(&[]);
    room.speakers
        .with("192.0.2.38", |speaker| speaker.opens = false);
    room.plugin
        .play(
            "speaker-a".into(),
            request(4, stream("http://stream.example/slow.mp3", true)),
        )
        .unwrap();
    for _ in 0..6 {
        room.tick();
    }
    let begins_late = |room: &mut Room| {
        room.speakers
            .with("192.0.2.38", |speaker| speaker.state = "PLAYING".into());
        let sid = room.speakers.sid("192.0.2.38", Service::Transport);
        let playing =
            r#"<Event><InstanceID val="0"><TransportState val="PLAYING"/></InstanceID></Event>"#;
        room.plugin.deliver(event("192.0.2.38", sid, playing));
        room.tick();
        room.tick();
    };
    room.host.take();
    room.plugin.take_log();
    begins_late(&mut room);
    let reported = room.host.take();
    assert!(
        !(reported.iter()).any(|reported| matches!(reported, Reported::ForeignChanged { .. })),
        "{reported:?}"
    );
    assert_eq!(
        room.speakers.with("192.0.2.38", |speaker| (
            speaker.stops,
            speaker.state.clone()
        )),
        (1, "STOPPED".into())
    );
    assert!(
        (room.plugin.take_log().iter())
            .any(|line| line.contains("began a request of Jukelet's after it had ended")),
    );

    // Stopped by the host while it starts, as after the core's time for a start ran out.
    room.plugin
        .play(
            "speaker-a".into(),
            request(5, stream("http://stream.example/slow.mp3", true)),
        )
        .unwrap();
    room.tick();
    room.plugin.stop("speaker-a".into()).unwrap();
    room.tick();
    room.host.take();
    begins_late(&mut room);
    let reported = room.host.take();
    assert!(
        !(reported.iter()).any(|reported| matches!(reported, Reported::ForeignChanged { .. })),
        "{reported:?}"
    );
    assert_eq!(
        room.speakers.with("192.0.2.38", |speaker| (
            speaker.stops,
            speaker.state.clone()
        )),
        (3, "STOPPED".into())
    );

    // Someone else's stream afterwards is someone else's.
    room.speakers.with("192.0.2.38", |speaker| {
        speaker.uri = "x-rincon-mp3radio://radio.example/other.mp3".into()
    });
    begins_late(&mut room);
    assert!((room.host.take().iter()).any(|reported| matches!(
        reported,
        Reported::ForeignChanged {
            playing: Some(_),
            ..
        }
    )));
}

/// Someone plays on speaker A, with the URI and the track given, and its coordinator's event says so.
fn someone_plays_from(room: &mut Room, uri: &str, track_uri: Option<&str>) {
    room.speakers.with("192.0.2.38", |speaker| {
        speaker.uri = uri.into();
        speaker.track_uri = track_uri.map(String::from);
        speaker.state = "PLAYING".into();
        speaker.track = NowPlaying {
            title: Some("Blue in Green".into()),
            ..NowPlaying::default()
        };
    });
    let sid = room.speakers.sid("192.0.2.38", Service::Transport);
    let playing =
        r#"<Event><InstanceID val="0"><TransportState val="PLAYING"/></InstanceID></Event>"#;
    room.plugin.deliver(event("192.0.2.38", sid, playing));
    room.tick();
    room.tick();
}

/// Whether someone else's playback on speaker A was reported, and how often the speaker was told to stop.
fn reported_and_stopped(room: &mut Room) -> (bool, usize) {
    let reported = (room.host.take().iter()).any(|reported| {
        matches!(
            reported,
            Reported::ForeignChanged {
                playing: Some(_),
                ..
            }
        )
    });
    (
        reported,
        room.speakers.with("192.0.2.38", |speaker| speaker.stops),
    )
}

/// What the household's app plays through the speaker's queue, whose URI is the same for every item, is its own,
/// also right after a request of the service that ended before it played: only that request's track is Jukelet's.
/// And it is its own a while later whatever it is (the second reading of row D4 found the speaker stopped).
#[test]
fn another_track_of_the_queue_after_a_request_given_up_on_is_someone_else_s() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "speaker-a".into(),
            request(6, spotify("spotify:track:madeUpTrack")),
        )
        .unwrap();
    room.plugin.stop("speaker-a".into()).unwrap();
    room.tick();
    let queue = room
        .speakers
        .with("192.0.2.38", |speaker| speaker.uri.clone());
    assert!(queue.starts_with("x-rincon-queue:"), "{queue}");
    room.host.take();
    let stops = reported_and_stopped(&mut room).1;
    someone_plays_from(
        &mut room,
        &queue,
        Some("x-sonos-spotify:spotify%3atrack%3amadeUpOther?sid=9&flags=8232&sn=1"),
    );
    assert_eq!(reported_and_stopped(&mut room), (true, stops));

    // The same track, long after, is someone else's too.
    room.plugin
        .play(
            "speaker-a".into(),
            request(7, spotify("spotify:track:madeUpTrack")),
        )
        .unwrap();
    room.plugin.stop("speaker-a".into()).unwrap();
    for _ in 0..600 {
        room.tick();
    }
    room.host.take();
    let stops = reported_and_stopped(&mut room).1;
    someone_plays_from(
        &mut room,
        &queue,
        Some("x-sonos-spotify:spotify%3atrack%3amadeUpTrack?sid=9&flags=8232&sn=1"),
    );
    assert_eq!(reported_and_stopped(&mut room), (true, stops));
}

/// A request of the service that someone takes from the app before it began is theirs from then on: the speaker is
/// not stopped, and what they play is reported (the second reading of row D4 found it stopped at once).
#[test]
fn a_request_of_the_service_taken_before_it_began_is_not_stopped() {
    let mut room = room(&[]);
    room.speakers
        .with("192.0.2.38", |speaker| speaker.stays_stopped = 1);
    room.plugin
        .play(
            "speaker-a".into(),
            request(8, spotify("spotify:track:madeUpTrack")),
        )
        .unwrap();
    room.tick();
    let queue = room
        .speakers
        .with("192.0.2.38", |speaker| speaker.uri.clone());
    room.host.take();
    someone_plays_from(
        &mut room,
        &queue,
        Some("x-sonos-spotify:spotify%3atrack%3amadeUpOther?sid=9&flags=8232&sn=1"),
    );
    for _ in 0..3 {
        room.tick();
    }
    assert_eq!(reported_and_stopped(&mut room), (true, 0));
}

/// A station that someone starts from the app on the stream of a request that ended before it played is theirs once
/// the time a stream takes to open has passed (the second reading of row D4 found it stopped).
#[test]
fn the_same_station_started_by_someone_a_while_after_a_request_ended_is_theirs() {
    let mut room = room(&[]);
    room.speakers
        .with("192.0.2.38", |speaker| speaker.opens = false);
    room.plugin
        .play(
            "speaker-a".into(),
            request(9, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    for _ in 0..6 {
        room.tick();
    }
    let station = room
        .speakers
        .with("192.0.2.38", |speaker| speaker.uri.clone());
    for _ in 0..10 {
        room.tick();
    }
    room.host.take();
    let stops = reported_and_stopped(&mut room).1;
    someone_plays_from(&mut room, &station, None);
    assert_eq!(reported_and_stopped(&mut room), (true, stops));
}

/// A pause or going on that reaches the worker after what someone else played there ended, of which the host may not
/// have heard yet, is answered that nothing plays there (found by the second reading of row D4).
#[test]
fn a_pause_after_someone_else_s_playback_ended_is_answered_with_its_end() {
    use jukelet_plugin_sonos::worker::{Command, Found, Handed, Report, Worker};
    let speakers = Arc::new(Speakers::default());
    speakers.add("192.0.2.38", "Speaker A");
    let mut worker = Worker::new(speakers.clone(), None);
    let description = speakers.with("192.0.2.38", |speaker| speaker.description.clone());
    worker.found(vec![Found {
        host: "192.0.2.38".into(),
        coordinator: "192.0.2.38".into(),
        coordinator_udn: description.udn.clone(),
        description,
    }]);
    let mut now = Instant::now();
    let named = Command::Name {
        device: "speaker-a".into(),
    };
    worker.handle(named, now);
    let command = Command::Play {
        device: "speaker-a".into(),
        play: 1,
        handed: Handed::Stream {
            uri: "x-rincon-mp3radio://stream.example/trojka.mp3".into(),
            metadata: String::new(),
        },
        title: "Trójka".into(),
        start_ms: 0,
    };
    worker.handle(command, now);
    for _ in 0..3 {
        now += ASK;
        worker.ask(now);
    }
    // Someone takes the speaker, and later stops it.
    speakers.with("192.0.2.38", |speaker| {
        speaker.uri = "x-sonos-spotify:track".into();
        speaker.state = "PLAYING".into();
    });
    now += ASK;
    worker.ask(now);
    speakers.with("192.0.2.38", |speaker| speaker.state = "STOPPED".into());
    now += ASK;
    worker.ask(now);
    worker.take_reports();
    worker.handle(
        Command::Pause {
            device: "speaker-a".into(),
        },
        now,
    );
    let reports = worker.take_reports();
    assert!(
        reports.contains(&Report::Foreign {
            device: "speaker-a".into(),
            playing: None
        }),
        "{reports:?}"
    );
}

#[test]
fn a_room_with_a_stereo_pair_is_one_speaker() {
    let speakers = Arc::new(Speakers::default());
    speakers.add("192.0.2.38", "Speaker A");
    speakers.add("192.0.2.37", "Speaker A");
    speakers.with("192.0.2.37", |speaker| {
        speaker.invisible = true;
        speaker.coordinator = Some("192.0.2.38".into());
    });
    let mut plugin = Sonos::on(speakers.clone(), vec![], None, Box::new(Recorder::new()));
    plugin.poll_at(Instant::now());
    let devices = plugin.devices().unwrap();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].id, "speaker-a");
    // The part of the pair sorts first by its UDN, and is still not the one played on.
    plugin
        .play(
            "speaker-a".into(),
            request(1, stream("http://stream.example/a.mp3", true)),
        )
        .unwrap();
    speakers.with("192.0.2.38", |speaker| {
        assert_eq!(speaker.uri, "x-rincon-mp3radio://stream.example/a.mp3");
    });
    speakers.with("192.0.2.37", |speaker| assert_eq!(speaker.uri, ""));
}

#[test]
fn a_speaker_in_a_group_plays_through_its_coordinator() {
    let mut room = room(&[]);
    room.speakers.with("192.0.2.40", |speaker| {
        speaker.coordinator = Some("192.0.2.38".into())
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
    room.speakers.with("192.0.2.38", |speaker| {
        assert_eq!(speaker.uri, "x-rincon-mp3radio://stream.example/trojka.mp3");
    });
    room.speakers
        .with("192.0.2.40", |speaker| assert_eq!(speaker.uri, ""));
}

#[test]
fn a_speaker_is_told_to_stop_also_without_a_request_of_jukelet_s() {
    let mut room = room(&[]);
    room.host.take();
    room.plugin.stop("speaker-a".into()).unwrap();
    room.tick();
    assert_eq!(room.speakers.with("192.0.2.38", |speaker| speaker.stops), 1);
    assert_eq!(room.host.take(), [], "and nothing is said of a request");
}

#[test]
fn a_speaker_that_does_not_answer_is_asked_more_rarely() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "speaker-a".into(),
            request(1, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    room.tick();
    room.speakers
        .with("192.0.2.38", |speaker| speaker.answers = false);
    room.plugin.take_log();
    let before = room.speakers.asked("192.0.2.38");
    // Thirty seconds: once a second would be thirty questions; doubling the wait from two seconds is four.
    for _ in 0..30 {
        room.tick();
    }
    assert_eq!(room.speakers.asked("192.0.2.38") - before, 4);
    assert_eq!(
        room.plugin.take_log(),
        ["the speaker 'speaker-a' does not say how it plays: 192.0.2.38:1400: connection refused"],
        "said once"
    );
}

#[test]
fn two_rooms_of_one_name_are_said_and_one_is_used() {
    let speakers = Arc::new(Speakers::default());
    speakers.add("192.0.2.38", "Pokój");
    speakers.add("192.0.2.39", "Pokoj");
    let mut plugin = Sonos::on(speakers, vec![], None, Box::new(Recorder::new()));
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
    let mut room = room(&["192.0.2.99"]);
    let said = |room: &mut Room| {
        (room.plugin.take_log().iter())
            .filter(|line| line.starts_with("no Sonos speaker answers at 192.0.2.99"))
            .count()
    };
    assert_eq!(said(&mut room), 1);
    for _ in 0..180 {
        room.tick();
    }
    assert_eq!(said(&mut room), 0, "not again at each search");
}

/// An event of a speaker, as its listener hands it over.
fn event(from: &str, sid: String, last_change: &str) -> Notified {
    let escaped = last_change
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;");
    Notified {
        from: from.parse().unwrap(),
        sid,
        body: format!(
            "<e:propertyset xmlns:e=\"urn:schemas-upnp-org:event-1-0\"><e:property><LastChange>{escaped}</LastChange>\
             </e:property></e:propertyset>"
        ),
    }
}

#[test]
fn each_speaker_is_subscribed_to_at_the_listener() {
    let room = room(&[]);
    let mut subscribed: Vec<(String, Service, String)> = (room.speakers.subscribed().into_iter())
        .map(|subscribed| (subscribed.host, subscribed.service, subscribed.callback))
        .collect();
    subscribed.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
    let callback = || String::from("http://192.0.2.10:41234/sonos");
    assert_eq!(
        subscribed,
        [
            ("192.0.2.38".into(), Service::Transport, callback()),
            ("192.0.2.38".into(), Service::Rendering, callback()),
            ("192.0.2.38".into(), Service::Topology, callback()),
            ("192.0.2.40".into(), Service::Transport, callback()),
            ("192.0.2.40".into(), Service::Rendering, callback()),
            ("192.0.2.40".into(), Service::Topology, callback()),
        ]
    );
}

#[test]
fn a_volume_changed_on_the_speaker_is_reported_from_its_event() {
    let mut room = room(&[]);
    room.host.take();
    let sid = room.speakers.sid("192.0.2.38", Service::Rendering);
    let volume =
        r#"<Event><InstanceID val="0"><Volume channel="Master" val="44"/></InstanceID></Event>"#;
    // From another address, or for a subscription the plugin does not hold, it is passed over.
    room.plugin
        .deliver(event("192.0.2.66", sid.clone(), volume));
    room.plugin
        .deliver(event("192.0.2.38", "uuid:other".into(), volume));
    room.tick();
    assert_eq!(room.host.take(), []);
    room.plugin
        .deliver(event("192.0.2.38", sid.clone(), volume));
    room.tick();
    assert_eq!(
        room.host.take(),
        [Reported::VolumeChanged {
            device: "speaker-a".into(),
            percent: 44
        }]
    );
    assert_eq!(room.plugin.volume("speaker-a".into()), Ok(44));
    room.plugin.deliver(event("192.0.2.38", sid, volume));
    room.tick();
    assert_eq!(room.host.take(), [], "the same volume again is no change");
}

#[test]
fn a_volume_is_set_and_said_as_the_speaker_took_it() {
    let mut room = room(&[]);
    room.host.take();
    room.plugin.set_volume("speaker-a".into(), 25).unwrap();
    room.tick();
    assert_eq!(
        room.host.take(),
        [Reported::VolumeChanged {
            device: "speaker-a".into(),
            percent: 24
        }],
        "a speaker of steps of two takes 24"
    );
    // Set to what it has, it says so all the same.
    room.plugin.set_volume("speaker-a".into(), 24).unwrap();
    room.tick();
    assert_eq!(room.host.take().len(), 1);
}

#[test]
fn a_volume_changed_without_an_event_is_found_by_asking() {
    let mut room = room(&[]);
    room.host.take();
    room.speakers
        .with("192.0.2.40", |speaker| speaker.volume = 12);
    for _ in 0..29 {
        room.tick();
    }
    assert_eq!(room.host.take(), [], "not yet");
    room.tick();
    assert_eq!(
        room.host.take(),
        [Reported::VolumeChanged {
            device: "pokoj-mii".into(),
            percent: 12
        }]
    );
}

#[test]
fn what_a_radio_station_says_it_plays_is_reported_for_the_request() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "speaker-a".into(),
            request(5, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    room.tick();
    room.tick();
    room.host.take();
    let sid = room.speakers.sid("192.0.2.38", Service::Transport);
    let uri = "x-rincon-mp3radio://stream.example/trojka.mp3";
    let said = |content: &str| {
        format!(
            r#"<Event><InstanceID val="0"><TransportState val="PLAYING"/><AVTransportURI val="{uri}"/><CurrentTrackMetaData val="{}"/></InstanceID></Event>"#,
            format!(
                "<DIDL-Lite><item><r:streamContent>{content}</r:streamContent></item></DIDL-Lite>"
            )
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
        )
    };
    let own_title = format!(
        r#"<Event><InstanceID val="0"><AVTransportURI val="{uri}"/><CurrentTrackMetaData val="{}"/></InstanceID></Event>"#,
        "&lt;DIDL-Lite&gt;&lt;item&gt;&lt;dc:title&gt;Trójka &amp;amp; co&lt;/dc:title&gt;&lt;/item&gt;&lt;/DIDL-Lite&gt;"
    );
    room.plugin
        .deliver(event("192.0.2.38", sid.clone(), &own_title));
    // The speaker's own words of state, and the track's title it makes of the station's address, are not news.
    room.plugin
        .deliver(event("192.0.2.38", sid.clone(), &said("ZPSTR_BUFFERING")));
    let address_title = format!(
        r#"<Event><InstanceID val="0"><CurrentTrackMetaData val="{}"/></InstanceID></Event>"#,
        "&lt;DIDL-Lite&gt;&lt;item&gt;&lt;dc:title&gt;trojka.mp3&lt;/dc:title&gt;&lt;/item&gt;&lt;/DIDL-Lite&gt;"
    );
    room.plugin
        .deliver(event("192.0.2.38", sid.clone(), &address_title));
    room.plugin
        .deliver(event("192.0.2.38", sid.clone(), &said("Kult - Arahja")));
    room.plugin
        .deliver(event("192.0.2.38", sid.clone(), &said("Kult - Arahja")));
    room.plugin
        .deliver(event("192.0.2.38", sid, &said("Wiadomości")));
    room.plugin.poll_at(room.now);
    let metadata: Vec<NowPlaying> = (room.host.take().into_iter())
        .filter_map(|report| match report {
            Reported::MetadataChanged {
                play: 5, metadata, ..
            } => Some(metadata),
            _ => None,
        })
        .collect();
    assert_eq!(
        metadata,
        [
            NowPlaying {
                title: Some("Arahja".into()),
                artist: Some("Kult".into()),
                album: None
            },
            NowPlaying {
                title: Some("Wiadomości".into()),
                artist: None,
                album: None
            }
        ],
        "its own title said back is not news, and nothing is said twice"
    );
}

#[test]
fn a_change_of_the_groups_is_seen_without_waiting_for_the_search() {
    let mut room = room(&[]);
    room.tick();
    room.speakers.with("192.0.2.40", |speaker| {
        speaker.coordinator = Some("192.0.2.38".into())
    });
    let sid = room.speakers.sid("192.0.2.40", Service::Topology);
    room.plugin
        .deliver(event("192.0.2.40", sid, "<ZoneGroupState/>"));
    room.tick();
    room.plugin
        .play(
            "pokoj-mii".into(),
            request(1, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    room.speakers.with("192.0.2.38", |speaker| {
        assert_eq!(speaker.uri, "x-rincon-mp3radio://stream.example/trojka.mp3");
    });
}

#[test]
fn subscriptions_are_renewed_and_a_refused_one_is_asked_for_again() {
    let mut room = room(&[]);
    let renewals = |room: &Room| {
        (room.speakers.subscribed().iter())
            .filter(|subscribed| subscribed.renewal)
            .count()
    };
    for _ in 0..899 {
        room.tick();
    }
    assert_eq!(renewals(&room), 0);
    room.tick();
    assert_eq!(renewals(&room), 6, "at half of their lease");

    let speakers = Arc::new(Speakers::default());
    speakers.add("192.0.2.38", "Speaker A");
    speakers.with("192.0.2.38", |speaker| speaker.subscribes = false);
    let mut plugin = Sonos::on(
        speakers.clone(),
        vec![],
        Some(41234),
        Box::new(Recorder::new()),
    );
    let start = Instant::now();
    plugin.poll_at(start);
    let refused: Vec<String> = (plugin.take_log().into_iter())
        .filter(|line| line.contains("sends no events"))
        .collect();
    assert_eq!(refused.len(), 1, "once for the speaker: {refused:?}");
    speakers.with("192.0.2.38", |speaker| speaker.subscribes = true);
    plugin.poll_at(start + Duration::from_secs(30));
    assert_eq!(speakers.subscribed().len(), 0, "not at once");
    plugin.poll_at(start + Duration::from_secs(61));
    assert_eq!(speakers.subscribed().len(), 3);
    assert!(
        plugin.take_log().is_empty(),
        "the refusal is not said again"
    );
}

#[test]
fn what_a_track_says_it_is_is_reported_unless_it_is_the_item_s_title() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "speaker-a".into(),
            request(6, stream("http://node.lan/media/ab.mp3", false)),
        )
        .unwrap();
    room.tick();
    room.host.take();
    let sid = room.speakers.sid("192.0.2.38", Service::Transport);
    let track = |title: &str, creator: &str| {
        let didl =
            format!("<DIDL-Lite><item><dc:title>{title}</dc:title>{creator}</item></DIDL-Lite>");
        format!(
            r#"<Event><InstanceID val="0"><CurrentTrackMetaData val="{}"/></InstanceID></Event>"#,
            didl.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        )
    };
    room.plugin.deliver(event(
        "192.0.2.38",
        sid.clone(),
        &track("Trójka &amp; co", ""),
    ));
    room.plugin.deliver(event(
        "192.0.2.38",
        sid,
        &track("Wielki pożar", "<dc:creator>Strażak Sam</dc:creator>"),
    ));
    room.plugin.poll_at(room.now);
    let metadata: Vec<NowPlaying> = (room.host.take().into_iter())
        .filter_map(|report| match report {
            Reported::MetadataChanged { metadata, .. } => Some(metadata),
            _ => None,
        })
        .collect();
    assert_eq!(
        metadata,
        [NowPlaying {
            title: Some("Wielki pożar".into()),
            artist: Some("Strażak Sam".into()),
            album: None
        }]
    );
}

/// A radio station on the speaker of a room in a group plays on the group's coordinator, which says what it plays.
#[test]
fn what_the_coordinator_says_is_news_of_the_speaker_in_its_group() {
    let mut room = room(&[]);
    room.speakers.with("192.0.2.40", |speaker| {
        speaker.coordinator = Some("192.0.2.38".into())
    });
    for _ in 0..60 {
        room.tick();
    }
    room.plugin
        .play(
            "pokoj-mii".into(),
            request(2, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    room.tick();
    room.tick();
    room.host.take();
    let content = "&lt;DIDL-Lite&gt;&lt;item&gt;&lt;r:streamContent&gt;Kult - Arahja&lt;/r:streamContent&gt;&lt;/item&gt;&lt;/DIDL-Lite&gt;";
    let said = format!(
        r#"<Event><InstanceID val="0"><CurrentTrackMetaData val="{content}"/></InstanceID></Event>"#
    );
    let sid = room.speakers.sid("192.0.2.38", Service::Transport);
    room.plugin.deliver(event("192.0.2.38", sid, &said));
    room.plugin.poll_at(room.now);
    assert_eq!(
        room.host.take(),
        [Reported::MetadataChanged {
            device: "pokoj-mii".into(),
            play: 2,
            metadata: NowPlaying {
                title: Some("Arahja".into()),
                artist: Some("Kult".into()),
                album: None
            }
        }]
    );
}

#[test]
fn a_transport_event_of_another_uri_ends_the_request_and_one_of_a_state_is_asked_about_at_once() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "speaker-a".into(),
            request(3, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    room.tick();
    room.tick();
    room.host.take();
    let sid = room.speakers.sid("192.0.2.38", Service::Transport);
    // A state: the speaker is asked before the next second.
    let before = room.speakers.asked("192.0.2.38");
    room.plugin.deliver(event(
        "192.0.2.38",
        sid.clone(),
        r#"<Event><InstanceID val="0"><TransportState val="PAUSED_PLAYBACK"/></InstanceID></Event>"#,
    ));
    room.plugin.poll_at(room.now);
    assert_eq!(room.speakers.asked("192.0.2.38"), before + 1);
    // An event of another URI that came late, while the speaker plays Jukelet's: the speaker is asked, and the request
    // goes on.
    let stale = r#"<Event><InstanceID val="0"><AVTransportURI val="x-sonos-spotify:track"/></InstanceID></Event>"#;
    room.plugin.deliver(event("192.0.2.38", sid.clone(), stale));
    room.plugin.poll_at(room.now);
    let ended = |reported: Vec<Reported>| {
        (reported.into_iter())
            .filter(|report| matches!(report, Reported::TransportChanged { .. }))
            .collect::<Vec<_>>()
    };
    assert_eq!(ended(room.host.take()), [], "a late event ends nothing");
    // Another URI: someone else gave the speaker something to play, as it says when it is asked.
    room.speakers.with("192.0.2.38", |speaker| {
        speaker.uri = "x-sonos-spotify:track".into()
    });
    room.plugin.deliver(event(
        "192.0.2.38",
        sid,
        r#"<Event><InstanceID val="0"><AVTransportURI val="x-sonos-spotify:track"/></InstanceID></Event>"#,
    ));
    room.plugin.poll_at(room.now);
    let transport: Vec<Reported> = (room.host.take().into_iter())
        .filter(|report| matches!(report, Reported::TransportChanged { .. }))
        .collect();
    assert_eq!(
        transport,
        [Reported::TransportChanged {
            device: "speaker-a".into(),
            play: 3,
            state: Transport::Stopped
        }]
    );
}

#[test]
fn a_speaker_whose_volume_is_not_told_is_asked_more_rarely() {
    let mut room = room(&[]);
    room.speakers
        .with("192.0.2.38", |speaker| speaker.answers = false);
    let before = room.speakers.asked("volume of 192.0.2.38");
    // Two seconds, then four, eight, sixteen and thirty-two: five questions in a minute, not sixty.
    for _ in 0..62 {
        room.tick();
    }
    assert_eq!(room.speakers.asked("volume of 192.0.2.38") - before, 5);
    assert_eq!(
        room.plugin.volume("speaker-a".into()),
        Ok(30),
        "the last volume it said is kept"
    );
}

#[test]
fn a_radio_station_a_speaker_stops_when_paused_is_paused_and_goes_on() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "speaker-a".into(),
            request(1, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    for _ in 0..3 {
        room.tick();
    }
    room.host.take();
    let transport = |room: &mut Room| -> Vec<Transport> {
        (room.host.take().into_iter())
            .filter_map(|report| match report {
                Reported::TransportChanged { play: 1, state, .. } => Some(state),
                _ => None,
            })
            .collect()
    };
    room.plugin.pause("speaker-a".into()).unwrap();
    for _ in 0..3 {
        room.tick();
    }
    assert_eq!(
        room.speakers
            .with("192.0.2.38", |speaker| speaker.state.clone()),
        "STOPPED",
        "the speaker stops a station it is told to pause"
    );
    assert_eq!(
        transport(&mut room),
        [Transport::Paused],
        "and it is paused for Jukelet"
    );
    room.plugin.resume("speaker-a".into()).unwrap();
    for _ in 0..3 {
        room.tick();
    }
    let states = transport(&mut room);
    assert_eq!(states.last(), Some(&Transport::Playing), "{states:?}");
    assert!(!states.contains(&Transport::Stopped), "{states:?}");
}

/// The states reported for a request since the last call.
fn states_of(room: &mut Room, play: u64) -> Vec<Transport> {
    (room.host.take().into_iter())
        .filter_map(|report| match report {
            Reported::TransportChanged {
                play: number,
                state,
                ..
            } if number == play => Some(state),
            _ => None,
        })
        .collect()
}

#[test]
fn a_station_stays_paused_and_goes_on_also_when_the_speaker_answers_late() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "speaker-a".into(),
            request(2, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    for _ in 0..3 {
        room.tick();
    }
    room.host.take();
    room.speakers
        .with("192.0.2.38", |speaker| speaker.lags = true);
    room.plugin.pause("speaker-a".into()).unwrap();
    for _ in 0..5 {
        room.tick();
    }
    assert_eq!(
        states_of(&mut room, 2),
        [Transport::Paused],
        "a `PLAYING` said before the pause took is no news"
    );
    room.plugin.resume("speaker-a".into()).unwrap();
    for _ in 0..5 {
        room.tick();
    }
    let states = states_of(&mut room, 2);
    assert!(!states.contains(&Transport::Stopped), "{states:?}");
    assert_eq!(states.last(), Some(&Transport::Playing), "{states:?}");
}

#[test]
fn a_paused_track_that_someone_else_stops_has_ended() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "speaker-a".into(),
            request(3, stream("http://stream.example/story.mp3", false)),
        )
        .unwrap();
    for _ in 0..3 {
        room.tick();
    }
    room.plugin.pause("speaker-a".into()).unwrap();
    room.tick();
    room.host.take();
    // Someone presses stop in the Sonos app; the speaker keeps the track's URI.
    room.speakers
        .with("192.0.2.38", |speaker| speaker.state = "STOPPED".into());
    room.tick();
    assert_eq!(states_of(&mut room, 3), [Transport::Stopped]);
}

#[test]
fn a_station_that_does_not_open_again_after_going_on_has_ended() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "speaker-a".into(),
            request(5, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    for _ in 0..3 {
        room.tick();
    }
    room.plugin.pause("speaker-a".into()).unwrap();
    room.tick();
    room.plugin.resume("speaker-a".into()).unwrap();
    room.host.take();
    // The station's server is gone: the speaker stays stopped.
    room.speakers.with("192.0.2.38", |speaker| {
        speaker.opens = false;
        speaker.state = "STOPPED".into()
    });
    for _ in 0..5 {
        room.tick();
    }
    assert_eq!(states_of(&mut room, 5).last(), Some(&Transport::Stopped));
}

fn spotify(uri: &str) -> PlayableForm {
    PlayableForm::ServiceUri(ServiceUri {
        service: "spotify".into(),
        uri: uri.into(),
    })
}

fn transports(reported: &[Reported]) -> Vec<Transport> {
    (reported.iter())
        .filter_map(|report| match report {
            Reported::TransportChanged { state, .. } => Some(*state),
            _ => None,
        })
        .collect()
}

/// Every speaker says that it plays the Spotify service's items (row D2 of 0.4, D88): an item is put into the
/// speaker's queue in the speaker's form, which names the service by the speaker's type of it and no account, and
/// the queue is played.
#[test]
fn an_item_of_the_spotify_service_is_put_into_the_speakers_queue_and_played() {
    let mut room = room(&[]);
    for device in room.plugin.devices().unwrap() {
        assert_eq!(device.accepts.services, ["spotify"], "{}", device.id);
    }
    room.host.take();
    room.plugin
        .play(
            "speaker-a".into(),
            request(7, spotify("spotify:track:madeUpTrack1")),
        )
        .unwrap();
    for _ in 0..3 {
        room.tick();
    }
    room.speakers.with("192.0.2.38", |speaker| {
        assert_eq!(speaker.uri, "x-rincon-queue:RINCON_1920238#0");
        let [(uri, metadata)] = &speaker.queue[..] else {
            panic!("one entry: {:?}", speaker.queue);
        };
        assert_eq!(uri, "spotify%3atrack%3amadeUpTrack1");
        assert!(
            metadata.contains("<dc:title>Trójka &amp; co</dc:title>"),
            "{metadata}"
        );
        assert!(
            metadata.contains(">SA_RINCON2311_X_#Svc2311-0-Token<"),
            "{metadata}"
        );
        assert_eq!(speaker.emptied, 1);
    });
    let reported = room.host.take();
    assert_eq!(
        transports(&reported),
        [Transport::Transitioning, Transport::Playing]
    );
    assert!(
        reported.contains(&Reported::PositionChanged {
            device: "speaker-a".into(),
            play: 7,
            position: Position {
                elapsed_ms: 1000,
                duration_ms: None
            },
        }),
        "{reported:?}"
    );

    // An episode is an item as a track is; an album, a playlist and a show are containers the speaker fills its
    // queue from. The speaker's type of the service is the one it lists.
    room.speakers
        .with("192.0.2.40", |speaker| speaker.spotify = Some(12));
    let forms = [
        (
            "spotify:episode:madeUpEpisode1",
            "spotify%3aepisode%3amadeUpEpisode1",
        ),
        (
            "spotify:album:madeUpAlbum1",
            "x-rincon-cpcontainer:1004206cspotify%3aalbum%3amadeUpAlbum1",
        ),
        (
            "spotify:playlist:madeUpList1",
            "x-rincon-cpcontainer:1006206cspotify%3aplaylist%3amadeUpList1",
        ),
        (
            "spotify:show:madeUpShow1",
            "x-rincon-cpcontainer:1006206cspotify%3ashow%3amadeUpShow1",
        ),
    ];
    for (number, (item, queued)) in forms.into_iter().enumerate() {
        let play = 10 + number as u64;
        room.plugin
            .play("pokoj-mii".into(), request(play, spotify(item)))
            .unwrap();
        for _ in 0..3 {
            room.tick();
        }
        room.speakers.with("192.0.2.40", |speaker| {
            assert_eq!(speaker.queue.len(), 1, "{item}");
            assert_eq!(speaker.queue[0].0, queued);
            assert!(
                speaker.queue[0]
                    .1
                    .contains(">SA_RINCON3079_X_#Svc3079-0-Token<")
            );
        });
        let reported = room.host.take();
        assert!(
            reported.contains(&Reported::TransportChanged {
                device: "pokoj-mii".into(),
                play,
                state: Transport::Playing
            }),
            "{item}: {reported:?}"
        );
    }

    // What the speaker has no form for is not taken, nor an item of another service.
    for form in [
        spotify("spotify:artist:madeUpArtist1"),
        spotify("spotify:track:"),
        spotify("https://open.spotify.example/track/madeUpTrack1"),
        PlayableForm::ServiceUri(ServiceUri {
            service: "tidal".into(),
            uri: "spotify:track:madeUpTrack1".into(),
        }),
    ] {
        assert_eq!(
            room.plugin
                .play("speaker-a".into(), request(1, form.clone())),
            Err(Error::NotSupported),
            "{form:?}"
        );
    }
}

/// An item of the service starts at a position as a stream does: it is played, and moved once it plays (a speaker
/// that is moved before it is told to play does not start). It is paused and gone on with as the speaker does it.
#[test]
fn an_item_of_the_service_starts_where_it_was_left_and_is_paused_and_gone_on_with() {
    let mut room = room(&[]);
    room.host.take();
    let mut later = request(7, spotify("spotify:episode:madeUpEpisode1"));
    later.start_ms = 600_000;
    room.plugin.play("speaker-a".into(), later).unwrap();
    room.speakers.with("192.0.2.38", |speaker| {
        assert_eq!(speaker.seeks, [] as [u64; 0], "not before it plays");
    });
    for _ in 0..4 {
        room.tick();
    }
    room.speakers.with("192.0.2.38", |speaker| {
        assert_eq!(speaker.seeks, [600_000]);
    });
    let positions: Vec<u64> = (room.host.take().into_iter())
        .filter_map(|report| match report {
            Reported::PositionChanged { position, .. } => Some(position.elapsed_ms),
            _ => None,
        })
        .collect();
    assert!(
        !positions.is_empty() && positions.iter().all(|at| *at >= 600_000),
        "{positions:?}"
    );

    room.plugin.pause("speaker-a".into()).unwrap();
    room.tick();
    room.tick();
    assert_eq!(transports(&room.host.take()), [Transport::Paused]);
    room.speakers.with("192.0.2.38", |speaker| {
        assert_eq!(speaker.state, "PAUSED_PLAYBACK");
        assert_eq!(speaker.emptied, 1, "the queue is left as it is");
    });
    room.plugin.resume("speaker-a".into()).unwrap();
    room.tick();
    room.tick();
    let reported = room.host.take();
    assert_eq!(transports(&reported)[0], Transport::Playing, "{reported:?}");
    room.speakers.with("192.0.2.38", |speaker| {
        assert_eq!(
            speaker.seeks,
            [600_000],
            "it goes on where the speaker paused"
        );
        assert_eq!(speaker.emptied, 1);
    });
}

/// A speaker may say that it transitions and then stop, as one handed an item while what it played before came to its
/// end. An item of the service that stopped so, without the speaker having played it, is handed over once more at
/// once; if it stops so again, the request ends.
#[test]
fn a_start_of_an_item_of_the_service_that_stops_before_it_plays_is_tried_once_more() {
    let mut room = room(&[]);
    room.host.take();
    room.plugin.take_log();
    room.plugin
        .play(
            "speaker-a".into(),
            request(7, spotify("spotify:track:madeUpTrack1")),
        )
        .unwrap();
    room.speakers.with("192.0.2.38", |speaker| {
        assert_eq!(speaker.state, "TRANSITIONING");
        speaker.pending = Some("STOPPED".into());
    });
    for _ in 0..4 {
        room.tick();
    }
    room.speakers
        .with("192.0.2.38", |speaker| assert_eq!(speaker.emptied, 2));
    let reported = room.host.take();
    assert_eq!(
        transports(&reported),
        [Transport::Transitioning, Transport::Playing],
        "{reported:?}"
    );
    assert_eq!(
        room.plugin.take_log(),
        ["the speaker 'speaker-a' stopped before it began and was handed the request once more"]
    );

    // One that stops later than a stream takes to open may have played unheard: it has ended, and is not started
    // again.
    let mut late = crate::room(&[]);
    late.host.take();
    late.plugin
        .play(
            "speaker-a".into(),
            request(9, spotify("spotify:track:madeUpTrack1")),
        )
        .unwrap();
    for _ in 0..6 {
        late.speakers.with("192.0.2.38", |speaker| {
            speaker.pending = Some("TRANSITIONING".into());
        });
        late.tick();
    }
    late.speakers.with("192.0.2.38", |speaker| {
        speaker.pending = Some("STOPPED".into());
    });
    for _ in 0..3 {
        late.tick();
    }
    late.speakers
        .with("192.0.2.38", |speaker| assert_eq!(speaker.emptied, 1));
    let reported = late.host.take();
    assert_eq!(
        transports(&reported),
        [Transport::Transitioning, Transport::Stopped],
        "{reported:?}"
    );

    // One that stops before it plays after the second start too has ended, and is not handed over a third time.
    let mut stubborn = crate::room(&[]);
    stubborn.host.take();
    stubborn
        .plugin
        .play(
            "speaker-a".into(),
            request(8, spotify("spotify:track:madeUpTrack1")),
        )
        .unwrap();
    for _ in 0..6 {
        stubborn.speakers.with("192.0.2.38", |speaker| {
            if speaker.state == "TRANSITIONING" {
                speaker.pending = Some("STOPPED".into());
            }
        });
        stubborn.tick();
    }
    let reported = stubborn.host.take();
    assert_eq!(
        transports(&reported),
        [Transport::Transitioning, Transport::Stopped],
        "{reported:?}"
    );
    stubborn
        .speakers
        .with("192.0.2.38", |speaker| assert_eq!(speaker.emptied, 2));
}

/// A speaker may take the commands of a start and stay stopped. An item of the service that has not begun after
/// `OPENING` is handed over once more; if it does not begin then either, the request ends.
#[test]
fn a_start_of_an_item_of_the_service_that_does_not_begin_is_tried_once_more() {
    let mut room = room(&[]);
    room.host.take();
    room.plugin.take_log();
    room.speakers
        .with("192.0.2.38", |speaker| speaker.stays_stopped = 1);
    room.plugin
        .play(
            "speaker-a".into(),
            request(7, spotify("spotify:track:madeUpTrack1")),
        )
        .unwrap();
    for _ in 0..4 {
        room.tick();
    }
    assert_eq!(transports(&room.host.take()), [Transport::Transitioning]);
    room.speakers
        .with("192.0.2.38", |speaker| assert_eq!(speaker.emptied, 1));
    for _ in 0..4 {
        room.tick();
    }
    room.speakers
        .with("192.0.2.38", |speaker| assert_eq!(speaker.emptied, 2));
    let reported = room.host.take();
    assert_eq!(transports(&reported), [Transport::Playing], "{reported:?}");
    let log = room.plugin.take_log();
    assert_eq!(
        log,
        ["the speaker 'speaker-a' did not begin within 5 s and was handed the request once more"]
    );

    // One that stays stopped after the second start too has ended, and is not handed over a third time.
    let mut stubborn = crate::room(&[]);
    stubborn.host.take();
    stubborn
        .speakers
        .with("192.0.2.38", |speaker| speaker.stays_stopped = 9);
    stubborn
        .plugin
        .play(
            "speaker-a".into(),
            request(8, spotify("spotify:track:madeUpTrack1")),
        )
        .unwrap();
    for _ in 0..14 {
        stubborn.tick();
    }
    let reported = stubborn.host.take();
    assert_eq!(
        transports(&reported),
        [Transport::Transitioning, Transport::Stopped],
        "{reported:?}"
    );
    stubborn
        .speakers
        .with("192.0.2.38", |speaker| assert_eq!(speaker.emptied, 2));
}

/// A request handed over once more because the speaker did not begin it, whose second hand-over the speaker
/// refuses, ends: the speaker, which holds the queue of the first, is told to stop.
#[test]
fn a_second_start_that_fails_ends_the_request_and_stops_the_speaker() {
    let mut room = room(&[]);
    room.host.take();
    room.speakers
        .with("192.0.2.38", |speaker| speaker.stays_stopped = 1);
    room.plugin
        .play(
            "speaker-a".into(),
            request(7, spotify("spotify:track:madeUpTrack1")),
        )
        .unwrap();
    room.tick();
    room.plugin.take_log();
    // The speaker refuses the item at its second hand-over.
    room.speakers
        .with("192.0.2.38", |speaker| speaker.refuses_items = 1);
    for _ in 0..7 {
        room.tick();
    }
    let reported = room.host.take();
    assert_eq!(
        transports(&reported),
        [Transport::Transitioning, Transport::Stopped],
        "{reported:?}"
    );
    assert_eq!(
        room.plugin.take_log(),
        [
            "the speaker 'speaker-a' did not begin within 5 s and was handed the request once more",
            "the speaker 'speaker-a' did not take the request: 192.0.2.38: AddURIToQueue failed with UPnP error 800",
        ]
    );
    room.speakers.with("192.0.2.38", |speaker| {
        assert_eq!(speaker.emptied, 2);
        assert_eq!(speaker.stops, 1);
    });
}

/// An item the speaker refused and then took was handed over twice already: if the speaker stays stopped after
/// that, the request ends, and it is not handed over a third time.
#[test]
fn an_item_refused_then_taken_that_does_not_begin_is_not_handed_over_a_third_time() {
    let mut room = room(&[]);
    room.host.take();
    room.speakers.with("192.0.2.38", |speaker| {
        speaker.refuses_items = 1;
        speaker.stays_stopped = 9;
    });
    room.plugin
        .play(
            "speaker-a".into(),
            request(7, spotify("spotify:track:madeUpTrack1")),
        )
        .unwrap();
    for _ in 0..14 {
        room.tick();
    }
    let reported = room.host.take();
    assert_eq!(
        transports(&reported),
        [Transport::Transitioning, Transport::Stopped],
        "{reported:?}"
    );
    room.speakers.with("192.0.2.38", |speaker| {
        assert_eq!(speaker.emptied, 2, "handed over twice, the first refused");
        assert_eq!(speaker.queue.len(), 1);
    });
    assert!(
        !(room.plugin.take_log().iter()).any(|line| line.contains("handed the request once more")),
        "not a third time"
    );
}

/// A speaker that refuses the item is handed it once more at once; one that refuses it again does not play the
/// service, as one whose household has not added it, and the log says why. A speaker that offers no such service
/// is not handed anything, and is not asked again for a minute, after which a service added meanwhile is found; one
/// that does not say what it offers is handed the item with the type of the service's usual identifier, the log
/// says so once, and it is asked again at the next item.
#[test]
fn an_item_the_speaker_refuses_is_handed_over_once_more_and_then_ends() {
    let mut room = room(&[]);
    room.host.take();
    room.plugin.take_log();
    room.speakers
        .with("192.0.2.38", |speaker| speaker.refuses_items = 1);
    room.plugin
        .play(
            "speaker-a".into(),
            request(7, spotify("spotify:track:madeUpTrack1")),
        )
        .unwrap();
    for _ in 0..3 {
        room.tick();
    }
    assert_eq!(
        transports(&room.host.take()),
        [Transport::Transitioning, Transport::Playing]
    );

    room.speakers
        .with("192.0.2.38", |speaker| speaker.refuses_items = 2);
    room.plugin
        .play(
            "speaker-a".into(),
            request(8, spotify("spotify:track:madeUpTrack2")),
        )
        .unwrap();
    room.tick();
    let reported = room.host.take();
    // The request before is over, and so is this one.
    assert_eq!(
        transports(&reported),
        [Transport::Stopped, Transport::Stopped],
        "{reported:?}"
    );
    assert_eq!(
        room.plugin.take_log(),
        [
            "the speaker 'speaker-a' did not take the request: 192.0.2.38: AddURIToQueue failed with UPnP error 800"
        ]
    );

    room.speakers
        .with("192.0.2.40", |speaker| speaker.lists_services = false);
    for play in [9, 10] {
        room.plugin
            .play(
                "pokoj-mii".into(),
                request(play, spotify("spotify:track:madeUpTrack1")),
            )
            .unwrap();
        room.tick();
    }
    room.speakers.with("192.0.2.40", |speaker| {
        assert!(
            speaker.queue[0]
                .1
                .contains(">SA_RINCON2311_X_#Svc2311-0-Token<")
        );
        assert_eq!(speaker.asked_services, 2, "it is asked again");
    });
    let said: Vec<String> = (room.plugin.take_log().into_iter())
        .filter(|line| line.contains("which services it offers"))
        .collect();
    assert_eq!(
        said,
        [
            "the speaker 'pokoj-mii' refuses to say which services it offers, and is handed the item with the \
             service's type 2311: 192.0.2.40: ListAvailableServices failed with status 500"
        ]
    );
    // One whose answer does not come is said to have given none.
    let mut silent = crate::room(&[]);
    silent
        .speakers
        .with("192.0.2.38", |speaker| speaker.answers_services = false);
    silent.plugin.take_log();
    silent
        .plugin
        .play(
            "speaker-a".into(),
            request(1, spotify("spotify:track:madeUpTrack1")),
        )
        .unwrap();
    silent.tick();
    let said: Vec<String> = (silent.plugin.take_log().into_iter())
        .filter(|line| line.contains("which services it offers"))
        .collect();
    assert_eq!(
        said,
        [
            "the speaker 'speaker-a' gave no answer that says which services it offers, and is handed the item with \
             the service's type 2311: 192.0.2.38:1400: timed out"
        ]
    );

    room.speakers.with("192.0.2.40", |speaker| {
        speaker.lists_services = true;
        speaker.spotify = None;
    });
    room.host.take();
    let (emptied, stops) = room
        .speakers
        .with("192.0.2.40", |speaker| (speaker.emptied, speaker.stops));
    for play in [11, 12] {
        room.plugin
            .play(
                "pokoj-mii".into(),
                request(play, spotify("spotify:track:madeUpTrack1")),
            )
            .unwrap();
        room.tick();
        assert_eq!(
            room.plugin.take_log(),
            [
                "the speaker 'pokoj-mii' did not take the request: 192.0.2.40: the speaker offers no Spotify \
                 service"
            ]
        );
    }
    room.speakers.with("192.0.2.40", |speaker| {
        assert_eq!(speaker.emptied, emptied, "its queue is left alone");
        assert_eq!(speaker.asked_services, 3, "what it said is kept");
        // The request of play 10 that play 11 replaced is stopped; play 12 replaced nothing and touched nothing.
        assert_eq!(speaker.stops, stops + 1);
    });

    // The household adds the service: a minute after the speaker said it had none, it is asked again and plays.
    room.speakers
        .with("192.0.2.40", |speaker| speaker.spotify = Some(9));
    for _ in 0..57 {
        room.tick();
    }
    room.plugin
        .play(
            "pokoj-mii".into(),
            request(13, spotify("spotify:track:madeUpTrack1")),
        )
        .unwrap();
    room.tick();
    assert_eq!(
        room.plugin.take_log(),
        [
            "the speaker 'pokoj-mii' did not take the request: 192.0.2.40: the speaker offers no Spotify \
             service"
        ],
        "not within the minute"
    );
    room.tick();
    room.host.take();
    room.plugin
        .play(
            "pokoj-mii".into(),
            request(14, spotify("spotify:track:madeUpTrack1")),
        )
        .unwrap();
    for _ in 0..3 {
        room.tick();
    }
    assert!(
        transports(&room.host.take()).contains(&Transport::Playing),
        "{:?}",
        room.plugin.take_log()
    );
    room.speakers.with("192.0.2.40", |speaker| {
        assert_eq!(speaker.asked_services, 4)
    });
}

/// A start that fails before the speaker's queue is emptied has changed nothing on the speaker: what it plays,
/// which someone else started, goes on, and the speaker is not told to stop.
#[test]
fn a_start_that_fails_before_it_touches_the_speaker_leaves_what_it_plays() {
    let mut room = room(&[]);
    room.speakers.with("192.0.2.40", |speaker| {
        speaker.spotify = None;
        speaker.uri = "x-rincon-mp3radio://radio.example/someone-elses".into();
        speaker.state = "PLAYING".into();
    });
    room.host.take();
    room.plugin
        .play(
            "pokoj-mii".into(),
            request(1, spotify("spotify:track:madeUpTrack1")),
        )
        .unwrap();
    room.tick();
    assert_eq!(transports(&room.host.take()), [Transport::Stopped]);
    room.speakers.with("192.0.2.40", |speaker| {
        assert_eq!(speaker.stops, 0);
        assert_eq!(speaker.emptied, 0);
        assert_eq!(speaker.state, "PLAYING");
        assert_eq!(
            speaker.uri,
            "x-rincon-mp3radio://radio.example/someone-elses"
        );
    });
}

/// A household whose speakers have no Spotify service says so in the settings: then no speaker says that it plays
/// the service's items, so the host knows before a press, and none is handed one.
#[test]
fn the_speakers_of_a_household_without_the_service_do_not_say_they_play_it() {
    let speakers = Arc::new(Speakers::default());
    speakers.add("192.0.2.38", "Speaker A");
    let mut with = Sonos::on(
        speakers.clone(),
        vec![],
        Some(41234),
        Box::new(Recorder::new()),
    );
    with.poll_at(Instant::now());
    let accepts = &with.devices().unwrap()[0].accepts;
    assert_eq!(accepts.services, ["spotify"]);
    assert_eq!(
        accepts.own_accounts,
        ["spotify"],
        "a speaker plays the service with the account its household added, whatever a request names"
    );

    let mut without = Sonos::on(
        speakers.clone(),
        vec![],
        Some(41234),
        Box::new(Recorder::new()),
    )
    .without_spotify();
    without.poll_at(Instant::now());
    let devices = without.devices().unwrap();
    assert!(devices[0].accepts.services.is_empty());
    assert!(devices[0].accepts.own_accounts.is_empty());
    assert_eq!(
        devices[0].accepts.http_schemes,
        ["http"],
        "the rest it plays as before"
    );
    assert_eq!(
        without.play(
            "speaker-a".into(),
            request(1, spotify("spotify:track:madeUpTrack1"))
        ),
        Err(Error::NotSupported)
    );
    speakers.with("192.0.2.38", |speaker| {
        assert_eq!((speaker.emptied, speaker.asked_services), (0, 0));
    });
}

/// The queue is that of the speaker the commands go to. A speaker the settings name by a host name is known to its
/// household by an address, and one in a group plays through its coordinator: in both the queue is found.
#[test]
fn an_item_of_the_service_plays_on_a_speaker_named_by_a_host_name_and_on_one_in_a_group() {
    let speakers = Arc::new(Speakers::default());
    speakers.add("speaker-a.example", "Speaker A");
    speakers.with("speaker-a.example", |speaker| {
        speaker.searchable = false;
        speaker.address = Some("192.0.2.38".into());
    });
    let host = Recorder::new();
    let mut plugin = Sonos::on(
        speakers.clone(),
        vec!["speaker-a.example".into()],
        None,
        Box::new(host.clone()),
    );
    let mut now = Instant::now();
    plugin.poll_at(now);
    plugin
        .play(
            "speaker-a".into(),
            request(1, spotify("spotify:track:madeUpTrack1")),
        )
        .unwrap();
    for _ in 0..3 {
        now += ASK;
        plugin.poll_at(now);
    }
    assert_eq!(
        transports(&host.take()),
        [Transport::Transitioning, Transport::Playing],
        "{:?}",
        plugin.take_log()
    );
    speakers.with("speaker-a.example", |speaker| {
        assert_eq!(speaker.queue.len(), 1);
        assert_eq!(speaker.uri, "x-rincon-queue:RINCON_speaker-aexample#0");
    });

    let mut room = room(&[]);
    room.speakers.with("192.0.2.40", |speaker| {
        speaker.coordinator = Some("192.0.2.38".into())
    });
    // The groups are read at the next search.
    for _ in 0..60 {
        room.tick();
    }
    room.host.take();
    room.plugin
        .play(
            "pokoj-mii".into(),
            request(2, spotify("spotify:track:madeUpTrack1")),
        )
        .unwrap();
    for _ in 0..3 {
        room.tick();
    }
    let reported = room.host.take();
    assert!(
        transports(&reported).contains(&Transport::Playing),
        "{reported:?} {:?}",
        room.plugin.take_log()
    );
    room.speakers.with("192.0.2.38", |speaker| {
        assert_eq!(speaker.queue.len(), 1);
        assert_eq!(speaker.uri, "x-rincon-queue:RINCON_1920238#0");
    });
    room.speakers
        .with("192.0.2.40", |speaker| assert!(speaker.queue.is_empty()));
}

/// A queue is played once and in its order, whatever mode the household left the speaker in: in a mode that
/// repeats, a queue of one entry would never end.
#[test]
fn the_queue_of_an_item_of_the_service_is_played_once_in_its_order() {
    let mut room = room(&[]);
    room.speakers.with("192.0.2.38", |speaker| {
        speaker.play_mode = "SHUFFLE_REPEAT_ONE".into()
    });
    room.plugin
        .play(
            "speaker-a".into(),
            request(1, spotify("spotify:track:madeUpTrack1")),
        )
        .unwrap();
    room.tick();
    room.speakers.with("192.0.2.38", |speaker| {
        assert_eq!(speaker.play_mode, "NORMAL");
        assert_ne!(speaker.state, "STOPPED", "and then it was started");
    });
}

/// The host is told that what played before is over when another request comes. When the speaker does not take the
/// new item, it must not go on with the old one: it is told to stop.
#[test]
fn a_speaker_that_does_not_take_an_item_of_the_service_does_not_go_on_with_what_it_played() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "speaker-a".into(),
            request(1, stream("http://stream.example/trojka.mp3", true)),
        )
        .unwrap();
    for _ in 0..3 {
        room.tick();
    }
    room.speakers
        .with("192.0.2.38", |speaker| assert_eq!(speaker.state, "PLAYING"));
    room.host.take();
    room.speakers
        .with("192.0.2.38", |speaker| speaker.refuses_items = 2);
    room.plugin
        .play(
            "speaker-a".into(),
            request(2, spotify("spotify:track:madeUpTrack1")),
        )
        .unwrap();
    room.tick();
    assert_eq!(
        transports(&room.host.take()),
        [Transport::Stopped, Transport::Stopped],
        "the request before is over, and so is this one"
    );
    room.speakers
        .with("192.0.2.38", |speaker| assert_eq!(speaker.state, "STOPPED"));
    for _ in 0..3 {
        room.tick();
    }
    assert_eq!(room.host.take(), [], "and nothing more is said of either");
}

/// A speaker whose answer about the item does not come may have taken it. It is not handed the item again beside
/// the first: the request ends, and the speaker is told to stop.
#[test]
fn an_item_the_speaker_does_not_answer_about_is_not_handed_over_again() {
    let mut room = room(&[]);
    room.host.take();
    room.plugin.take_log();
    room.speakers
        .with("192.0.2.38", |speaker| speaker.answers_late = 1);
    room.plugin
        .play(
            "speaker-a".into(),
            request(1, spotify("spotify:track:madeUpTrack1")),
        )
        .unwrap();
    room.tick();
    assert_eq!(transports(&room.host.take()), [Transport::Stopped]);
    assert_eq!(
        room.plugin.take_log(),
        ["the speaker 'speaker-a' did not take the request: 192.0.2.38: timed out"]
    );
    room.speakers.with("192.0.2.38", |speaker| {
        assert_eq!(speaker.emptied, 1, "handed over once");
        assert_eq!(speaker.queue.len(), 1);
        assert_eq!(speaker.stops, 1);
    });
}

/// Someone who fills the speaker's queue with something else has taken the speaker, though its transport still
/// plays the queue: Jukelet's request is over. So it is when the speaker is handed another URI.
#[test]
fn another_track_in_the_queue_or_another_uri_ends_the_request_of_an_item_of_the_service() {
    let mut room = room(&[]);
    room.plugin
        .play(
            "speaker-a".into(),
            request(7, spotify("spotify:track:madeUpTrack1")),
        )
        .unwrap();
    for _ in 0..3 {
        room.tick();
    }
    room.host.take();
    room.speakers.with("192.0.2.38", |speaker| {
        speaker.track_uri =
            Some("x-sonos-spotify:spotify%3atrack%3amadeUpElse?sid=9&flags=8232&sn=1".into());
    });
    room.tick();
    assert_eq!(transports(&room.host.take()), [Transport::Stopped]);

    // The tracks of a container are the speaker's to name: whichever plays, the request goes on.
    room.plugin
        .play(
            "speaker-a".into(),
            request(8, spotify("spotify:album:madeUpAlbum1")),
        )
        .unwrap();
    for _ in 0..3 {
        room.tick();
    }
    room.host.take();
    room.speakers.with("192.0.2.38", |speaker| {
        speaker.track_uri = Some(
            "x-sonos-spotify:spotify%3atrack%3amadeUpSecondOfMany?sid=9&flags=8232&sn=1".into(),
        );
    });
    room.tick();
    assert_eq!(transports(&room.host.take()), [] as [Transport; 0]);
    room.speakers.with("192.0.2.38", |speaker| {
        speaker.uri = "x-sonos-vli:RINCON_1920238:2,spotify:madeupsession".into();
    });
    room.tick();
    assert_eq!(transports(&room.host.take()), [Transport::Stopped]);
}

/// The lines in the order the needles are given, each the first after the one before that holds its needle.
fn in_order(lines: &[String], needles: &[&str]) {
    let mut from = 0;
    for needle in needles {
        let Some(at) = (lines[from..].iter()).position(|line| line.contains(needle)) else {
            panic!("no line with {needle:?} after line {from} of {lines:#?}");
        };
        from += at + 1;
    }
}

/// A time of day as a Sonos line gives when what it tells of happened, `14:03:07.412`, in milliseconds since midnight.
fn of_day(time: &str) -> u64 {
    let (seconds, ms) = time.split_once('.').expect("milliseconds");
    let parts: Vec<u64> = (seconds.split(':'))
        .map(|part| part.parse().unwrap())
        .collect();
    ((parts[0] * 60 + parts[1]) * 60 + parts[2]) * 1000 + ms.parse::<u64>().unwrap()
}

/// The detailed level of the log (NF-OBS-2) says each command sent to a speaker with its answer, and each change in
/// what asking the speaker returns, with the stream's address shown without what grants access to it. Each line names
/// the speaker's device and says when what it tells of happened, since the worker hands its lines over only after a
/// round in which a slow speaker may have held it.
#[test]
fn the_detailed_log_says_each_command_and_each_change_a_speaker_shows() {
    let speakers = Arc::new(Speakers::default());
    speakers.add("192.0.2.21", "Pracownia");
    let host = Recorder::new();
    let mut room = Room {
        plugin: Sonos::on(
            speakers.clone(),
            Vec::new(),
            Some(41234),
            Box::new(host.clone()),
        ),
        speakers,
        host,
        now: Instant::now(),
    };
    room.tick();
    let _ = room.plugin.volume("pracownia".into());
    room.plugin.take_log();
    room.plugin.log_in_detail(true);
    room.speakers.with("192.0.2.21", |speaker| {
        speaker.starting = true;
        speaker.answers_after = Duration::from_millis(300);
    });
    let address = "http://192.0.2.1:7879/media/3f2a9c1e5b7d40a1c2e3f4a5b6c7d8e9.mp3?token=s3cr3t";
    let mut story = request(7, stream(address, false));
    story.start_ms = 754_000;
    let time = jiff::ZonedDateTime::now().time();
    let before = of_day(&format!(
        "{:02}:{:02}:{:02}.{:03}",
        time.hour(),
        time.minute(),
        time.second(),
        time.millisecond()
    ));
    room.plugin.play("pracownia".into(), story).unwrap();
    for _ in 0..4 {
        room.tick();
    }
    room.speakers.with("192.0.2.21", |speaker| {
        speaker.answers_after = Duration::ZERO;
        // It starts the stream again from its beginning, as one that fetched it anew.
        speaker.elapsed_ms = 0;
    });
    room.tick();
    let lines = room.plugin.take_log();
    let shown = "http://192.0.2.1:7879/media/3f2a9c1e….mp3?…";
    in_order(
        &lines,
        &[
            &format!(
                "Sonos 'pracownia' at 192.0.2.21: SetAVTransportURI {shown}, then Play: sent "
            ),
            "Sonos 'pracownia' at 192.0.2.21: GetTransportInfo says TRANSITIONING (answered ",
            "Sonos 'pracownia' at 192.0.2.21: GetTransportInfo says PLAYING (answered ",
            "Sonos 'pracownia' at 192.0.2.21: Seek to 0:12:34: sent ",
            "Sonos 'pracownia' at 192.0.2.21: GetPositionInfo says RelTime 0:00:01, back from 0:12:3",
        ],
    );
    assert!(
        (lines.iter()).any(|line| line.starts_with(&format!(
            "Sonos 'pracownia' at 192.0.2.21: GetMediaInfo says CurrentURI {shown} (answered "
        ))),
        "{lines:#?}"
    );
    // The command was sent after the test asked for it, and its answer came when the slow speaker gave it.
    let played = (lines.iter())
        .find(|line| line.contains("SetAVTransportURI"))
        .unwrap();
    let (_, times) = played.split_once(": sent ").unwrap();
    let (sent, rest) = times.split_once(", done ").unwrap();
    let (done, _) = rest.split_once(' ').unwrap();
    assert!(of_day(sent) >= before, "{played}");
    assert!(of_day(done) >= of_day(sent) + 300, "{played}");
    for line in &lines {
        assert!(
            !line.contains("s3cr3t") && !line.contains("5b7d40a1"),
            "{line}"
        );
    }
    // Each answer is said once while it stays the same.
    let playing = (lines.iter()).filter(|line| line.contains("GetTransportInfo says PLAYING"));
    assert_eq!(playing.count(), 1, "{lines:#?}");

    // Without the detailed level, none of it.
    room.plugin.log_in_detail(false);
    room.plugin.stop("pracownia".into()).unwrap();
    for _ in 0..2 {
        room.tick();
    }
    let lines = room.plugin.take_log();
    assert!(
        lines.iter().all(|line| !line.starts_with("Sonos ")),
        "{lines:#?}"
    );
}
