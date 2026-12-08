//! The output suite on a real Sonos speaker. It makes sound for about twenty seconds, so it runs only by hand:
//!
//! ```text
//! JUKELET_SONOS_ROOM=speaker-a JUKELET_SONOS_STREAM=http://radio.example/stream.mp3 \
//!     cargo test -p jukelet-plugin-sonos --test speaker -- --ignored --nocapture
//! ```
//!
//! `JUKELET_SONOS_HOST` names the speaker's address for a network where a search does not find it. The suite plays
//! the stream twice on the room's speaker and stops it; the speaker is left stopped.
//!
//! With `JUKELET_SONOS_HOST` and `JUKELET_SONOS_OTHER_STREAM`, another plain HTTP stream, the suite also has someone
//! else play on the room: the test finds the coordinator of the room's group in the household that speaker belongs
//! to, hands it that stream as a second UPnP control point, as the Sonos app or another program does, and stops it at
//! the end. Without them the takeover is not tried.

use jukelet_plugin_api::output::{Device, Output, Transport};
use jukelet_plugin_api::types::{Encoding, HttpStream, PlayableForm};
use jukelet_plugin_sonos::Sonos;
use jukelet_plugin_sonos::http::Failed;
use jukelet_plugin_sonos::speaker;
use jukelet_sdk::{Recorder, Reported, output};
use std::time::{Duration, Instant};

struct Real {
    plugin: Sonos,
    host: Recorder,
    room: String,
    stream: String,
    /// The address of the coordinator of the room's group and a stream someone else plays on it, for the takeover.
    other: Option<(String, String)>,
    /// Whether someone else was made to play, so that the test stops it at the end.
    taken_over: bool,
}

impl Real {
    /// Polls the plugin for a while, as the program's ticker does.
    fn wait(&mut self, time: Duration) {
        let until = Instant::now() + time;
        while Instant::now() < until {
            self.plugin.poll();
            for line in self.plugin.take_log() {
                println!("log: {line}");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Only the room under test: the suite plays on every device it is shown.
struct OneRoom(Real);

impl Output for OneRoom {
    fn devices(&mut self) -> Result<Vec<Device>, jukelet_plugin_api::types::Error> {
        let room = self.0.room.clone();
        Ok(self
            .0
            .plugin
            .devices()?
            .into_iter()
            .filter(|device| device.id == room)
            .collect())
    }
    fn play(
        &mut self,
        device: String,
        request: jukelet_plugin_api::output::PlayRequest,
    ) -> Result<(), jukelet_plugin_api::types::Error> {
        self.0.plugin.play(device, request)
    }
    fn stop(&mut self, device: String) -> Result<(), jukelet_plugin_api::types::Error> {
        self.0.plugin.stop(device)
    }
    fn pause(&mut self, device: String) -> Result<(), jukelet_plugin_api::types::Error> {
        self.0.plugin.pause(device)
    }
    fn resume(&mut self, device: String) -> Result<(), jukelet_plugin_api::types::Error> {
        self.0.plugin.resume(device)
    }
    fn volume(&mut self, device: String) -> Result<u8, jukelet_plugin_api::types::Error> {
        self.0.plugin.volume(device)
    }
    fn set_volume(
        &mut self,
        device: String,
        percent: u8,
    ) -> Result<(), jukelet_plugin_api::types::Error> {
        self.0.plugin.set_volume(device, percent)
    }
}

impl output::Harness for OneRoom {
    fn output(&mut self) -> &mut dyn Output {
        self
    }

    fn reported(&mut self) -> Vec<Reported> {
        let reported = self.0.host.take();
        for report in &reported {
            println!("reported: {report:?}");
        }
        reported
    }

    fn settle(&mut self) {
        self.0.wait(Duration::from_secs(6));
    }

    fn playable(&mut self, _: &Device) -> PlayableForm {
        PlayableForm::HttpStream(HttpStream {
            url: self.0.stream.clone(),
            encoding: Encoding::default(),
            live: true,
        })
    }

    fn unacceptable(&mut self, _: &Device) -> Option<PlayableForm> {
        Some(PlayableForm::HttpStream(HttpStream {
            url: self.0.stream.replacen("http:", "https:", 1),
            encoding: Encoding::default(),
            live: true,
        }))
    }

    /// Hands the speaker another stream past the plugin, as another control point does; without the speaker's
    /// address and another stream the takeover is not tried.
    fn take_over(&mut self, _: &Device) -> bool {
        let Some((address, stream)) = self.0.other.clone() else {
            return false;
        };
        let uri = speaker::uri_for(&stream, true);
        speaker::play_uri(&address, &uri, &speaker::didl("Someone else", true)).unwrap_or_else(
            |Failed { reason, .. }| panic!("someone else cannot play on the speaker: {reason}"),
        );
        println!("someone else plays {uri}");
        self.0.taken_over = true;
        true
    }
}

#[test]
#[ignore = "makes sound on a real speaker; run by hand as the module says"]
fn a_real_speaker_passes_the_output_suite() {
    let room = std::env::var("JUKELET_SONOS_ROOM").expect("JUKELET_SONOS_ROOM names the room");
    let stream =
        std::env::var("JUKELET_SONOS_STREAM").expect("JUKELET_SONOS_STREAM is a plain HTTP stream");
    let address = std::env::var("JUKELET_SONOS_HOST").ok();
    let other = (address.as_deref())
        .zip(std::env::var("JUKELET_SONOS_OTHER_STREAM").ok())
        .map(|(address, stream)| (coordinator(address, &room), stream));
    let host = Recorder::new();
    let mut real = Real {
        plugin: Sonos::new(address.into_iter().collect(), Box::new(host.clone())),
        host,
        room,
        stream,
        other,
        taken_over: false,
    };
    // The first search takes a moment.
    real.wait(Duration::from_secs(4));
    let found = real.plugin.devices().unwrap();
    assert!(
        found.iter().any(|device| device.id == real.room),
        "the room is found among {found:?}"
    );
    let mut room = OneRoom(real);
    let checked =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| output::check(&mut room)));
    // What someone else plays is stopped, also when the suite failed, so that the speaker is left silent. A speaker
    // that does not stop is told, and does not hide why the suite failed.
    let stopped = match (room.0.taken_over, &room.0.other) {
        (true, Some((address, _))) => speaker::stop(address),
        _ => Ok(()),
    };
    if let Err(failure) = checked {
        if let Err(Failed { reason, .. }) = stopped {
            eprintln!("the speaker does not stop: {reason}");
        }
        std::panic::resume_unwind(failure);
    }
    if let Err(Failed { reason, .. }) = stopped {
        panic!("the speaker does not stop: {reason}");
    }
}

/// The address of the coordinator of the room's group, read from the household of the speaker at `address`.
fn coordinator(address: &str, room: &str) -> String {
    let members = jukelet_plugin_sonos::topology::read(address).unwrap_or_else(
        |Failed { reason, .. }| panic!("the household's groups cannot be read: {reason}"),
    );
    let id = |member: &jukelet_plugin_sonos::topology::Member| {
        jukelet_plugin_sonos::device_id(&speaker::Description {
            udn: member.udn.clone(),
            room: member.room.clone(),
            model: String::new(),
        })
    };
    let member = (members.iter())
        .find(|member| !member.invisible && id(member) == room)
        .unwrap_or_else(|| panic!("the room '{room}' is not in the household"));
    (members.iter())
        .find(|other| other.udn == member.coordinator)
        .and_then(|coordinator| coordinator.host.clone())
        .unwrap_or_else(|| panic!("the coordinator of the room '{room}' has no address"))
}

/// The groups of a real household are read: the room's speaker is among them. Silent.
#[test]
#[ignore = "needs a real speaker; run by hand with JUKELET_SONOS_HOST and JUKELET_SONOS_ROOM"]
fn a_real_household_tells_its_groups() {
    let host =
        std::env::var("JUKELET_SONOS_HOST").expect("JUKELET_SONOS_HOST is the speaker's address");
    let room = std::env::var("JUKELET_SONOS_ROOM").expect("JUKELET_SONOS_ROOM names the room");
    let members = jukelet_plugin_sonos::topology::read(&host).unwrap();
    println!("{members:#?}");
    assert!(
        members.iter().any(|member| {
            let description = jukelet_plugin_sonos::speaker::Description {
                udn: member.udn.clone(),
                room: member.room.clone(),
                model: String::new(),
            };
            jukelet_plugin_sonos::device_id(&description) == room
                && member.host.as_deref() == Some(host.as_str())
        }),
        "the room's speaker is a member at its address"
    );
}

/// A real speaker's events reach the listener: a speaker sends a first event as soon as it grants a subscription.
/// Silent.
#[test]
#[ignore = "needs a real speaker; run by hand with JUKELET_SONOS_HOST"]
fn a_real_speaker_sends_its_events_to_the_listener() {
    use jukelet_plugin_sonos::events::{self, Service};
    let host =
        std::env::var("JUKELET_SONOS_HOST").expect("JUKELET_SONOS_HOST is the speaker's address");
    let listener = events::listen().unwrap();
    let port = listener.local_addr().unwrap().port();
    let address =
        events::own_address_towards(&host).expect("this machine has a way to the speaker");
    let callback = format!("http://{address}:{port}/sonos");
    let granted = events::subscribe(&host, Service::Rendering, &callback, None).unwrap();
    println!("granted {} for {:?}", granted.sid, granted.lease);
    listener.set_nonblocking(true).unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    let notified = loop {
        if let Ok((stream, from)) = listener.accept() {
            stream.set_nonblocking(false).unwrap();
            if let Some(notified) = events::receive(stream, from) {
                break Some(notified);
            }
        }
        if Instant::now() > until {
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    events::unsubscribe(&host, Service::Rendering, &granted.sid);
    let notified = notified.expect("the speaker's first event came within five seconds");
    assert_eq!(notified.sid, granted.sid);
    println!(
        "volume in the event: {:?}",
        events::change_of(&notified.body).volume
    );
    assert!(events::change_of(&notified.body).volume.is_some());
}

/// A recording asked from later on starts there on a real speaker (contract 0.4, D25), at a low volume, as the owner
/// allows: the speaker is moved once it plays, and no position before the start is reported. It makes sound for
/// about fifteen seconds, so it runs only by hand:
///
/// ```text
/// JUKELET_SONOS_HOST=192.0.2.38 JUKELET_SONOS_ROOM=speaker-a JUKELET_SONOS_FILE=http://192.0.2.10:8765/story.mp3 \
///     cargo test -p jukelet-plugin-sonos --test speaker a_real_speaker_starts -- --ignored --nocapture
/// ```
///
/// `JUKELET_SONOS_FILE` is a plain HTTP recording, not a stream, of at least a minute, from a server that answers
/// requests for ranges. The volume is set to 3 % for the test and put back afterwards, and the speaker is left stopped.
#[test]
#[ignore = "makes sound on a real speaker; run by hand as its comment says"]
fn a_real_speaker_starts_a_request_later_on() {
    let address =
        std::env::var("JUKELET_SONOS_HOST").expect("JUKELET_SONOS_HOST is the speaker's address");
    let room = std::env::var("JUKELET_SONOS_ROOM").expect("JUKELET_SONOS_ROOM names the room");
    let file = std::env::var("JUKELET_SONOS_FILE").expect("JUKELET_SONOS_FILE is a recording");
    let before = speaker::volume(&address).expect("the speaker says its volume");
    speaker::set_volume(&address, 3).expect("the speaker takes a volume");
    let host = Recorder::new();
    let mut real = Real {
        plugin: Sonos::new(vec![address.clone()], Box::new(host.clone())),
        host,
        room: room.clone(),
        stream: file.clone(),
        other: None,
        taken_over: false,
    };
    real.wait(Duration::from_secs(4));
    let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let request = jukelet_plugin_api::output::PlayRequest {
            play: 7,
            form: PlayableForm::HttpStream(HttpStream {
                url: file.clone(),
                encoding: Encoding::default(),
                live: false,
            }),
            title: "A story from later on".into(),
            start_ms: 40_000,
            account: None,
        };
        real.plugin.play(room.clone(), request).unwrap();
        real.wait(Duration::from_secs(12));
        let positions: Vec<u64> = (real.host.take().into_iter())
            .inspect(|report| println!("reported: {report:?}"))
            .filter_map(|report| match report {
                Reported::PositionChanged { position, .. } => Some(position.elapsed_ms),
                _ => None,
            })
            .collect();
        assert!(!positions.is_empty(), "the speaker reports where it is");
        assert!(
            positions.iter().all(|at| *at >= 40_000),
            "no position before the start is reported: {positions:?}"
        );
        let info = speaker::position_info(&address).unwrap();
        println!("the speaker says: {info:?}");
        real.plugin.stop(room.clone()).unwrap();
        real.wait(Duration::from_secs(2));
    }));
    let stopped = speaker::stop(&address);
    let restored = speaker::set_volume(&address, before);
    if let Err(failure) = checked {
        std::panic::resume_unwind(failure);
    }
    stopped
        .or_else(|failed| match failed.reason.contains("701") {
            // A speaker that stopped already answers that the transition is not available.
            true => Ok(()),
            false => Err(failed),
        })
        .unwrap();
    restored.expect("the volume is put back");
}

/// How long a real speaker is silent between two recordings that Jukelet plays one after another (row D3, D24: the
/// core's queue hands the output one item at a time, and the next only when the output says the last one ended). It
/// plays two short recordings three times, at 3 % volume, and prints for each time how long after the end of the
/// first the plugin said it stopped, and how long after that the second was said to play. It makes sound for about
/// a minute, so it runs only by hand:
///
/// ```text
/// JUKELET_SONOS_HOST=192.0.2.38 JUKELET_SONOS_ROOM=speaker-a JUKELET_SONOS_FILE=http://192.0.2.10:8765/one.mp3 \
///     JUKELET_SONOS_NEXT_FILE=http://192.0.2.10:8765/two.mp3 \
///     cargo test -p jukelet-plugin-sonos --test speaker a_real_speaker_plays -- --ignored --nocapture
/// ```
///
/// Both are plain HTTP recordings of a few seconds. The volume is put back afterwards, and the speaker is left stopped.
#[test]
#[ignore = "makes sound on a real speaker; run by hand as its comment says"]
fn a_real_speaker_plays_one_recording_after_another() {
    let address =
        std::env::var("JUKELET_SONOS_HOST").expect("JUKELET_SONOS_HOST is the speaker's address");
    let room = std::env::var("JUKELET_SONOS_ROOM").expect("JUKELET_SONOS_ROOM names the room");
    let first = std::env::var("JUKELET_SONOS_FILE").expect("JUKELET_SONOS_FILE is a recording");
    let second =
        std::env::var("JUKELET_SONOS_NEXT_FILE").expect("JUKELET_SONOS_NEXT_FILE is a recording");
    let before = speaker::volume(&address).expect("the speaker says its volume");
    speaker::set_volume(&address, 3).expect("the speaker takes a volume");
    let host = Recorder::new();
    let mut plugin = Sonos::new(vec![address.clone()], Box::new(host.clone()));
    let request = |play: u64, url: &str| jukelet_plugin_api::output::PlayRequest {
        play,
        form: PlayableForm::HttpStream(HttpStream {
            url: url.into(),
            encoding: Encoding::default(),
            live: false,
        }),
        title: format!("Recording {play}"),
        start_ms: 0,
        account: None,
    };
    // Polls until a report says `state` for `play`, and returns when it came, with the item's length if it was said.
    let until = |plugin: &mut Sonos, play: u64, state: Transport| -> (Instant, Option<u64>) {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut length = None;
        while Instant::now() < deadline {
            plugin.poll();
            for report in host.take() {
                match report {
                    Reported::PositionChanged {
                        play: of, position, ..
                    } if of == play => length = position.duration_ms.or(length),
                    Reported::TransportChanged {
                        play: of,
                        state: now,
                        ..
                    } if of == play && now == state => return (Instant::now(), length),
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("the speaker did not say {state:?} for {play}");
    };
    let started = Instant::now();
    while Instant::now() < started + Duration::from_secs(4) {
        plugin.poll();
        std::thread::sleep(Duration::from_millis(50));
    }
    host.take();
    let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        for round in 0..3 {
            let play = 10 + 2 * round;
            plugin.play(room.clone(), request(play, &first)).unwrap();
            let (playing, _) = until(&mut plugin, play, Transport::Playing);
            let (ended, length) = until(&mut plugin, play, Transport::Stopped);
            plugin
                .play(room.clone(), request(play + 1, &second))
                .unwrap();
            let (next, _) = until(&mut plugin, play + 1, Transport::Playing);
            let length = Duration::from_millis(length.expect("the speaker said how long it is"));
            let heard = ended.duration_since(playing);
            println!(
                "round {round}: the first said playing for {:?} of {length:?}; its end was said {:?} after its \
                 length; the second was said to play {:?} after that, {:?} from the first's end in all",
                heard,
                heard.saturating_sub(length),
                next.duration_since(ended),
                next.duration_since(playing).saturating_sub(length),
            );
            until(&mut plugin, play + 1, Transport::Stopped);
        }
    }));
    let stopped = speaker::stop(&address);
    let restored = speaker::set_volume(&address, before);
    if let Err(failure) = checked {
        std::panic::resume_unwind(failure);
    }
    stopped
        .or_else(|failed| match failed.reason.contains("701") {
            true => Ok(()),
            false => Err(failed),
        })
        .unwrap();
    restored.expect("the volume is put back");
}

/// An item of the Spotify service on a real speaker, through the speaker's own client of the service (row D2 of
/// 0.4): it is started at a position, paused, gone on with and stopped, at 3 % volume, and the times are printed.
/// It makes sound for about ten seconds and replaces the speaker's queue, so it runs only by hand.
///
/// ```text
/// JUKELET_SONOS_HOST=192.0.2.38 JUKELET_SONOS_ROOM=speaker-a JUKELET_SONOS_SPOTIFY_ITEM=spotify:track:… \
///     cargo test -p jukelet-plugin-sonos --test speaker a_real_speaker_plays_an_item -- --ignored --nocapture
/// ```
///
/// `JUKELET_SONOS_SPOTIFY_START_S` is where to start, 30 seconds in unless said. The speaker's household must have
/// added the service.
///
/// It runs only on a speaker that is stopped and alone in its group. One that plays is never taken. One that is
/// paused or is opening something belongs to whoever paused or started it, and is taken only when
/// `JUKELET_SONOS_TAKE_PAUSED=1` says so.
///
/// Afterwards the volume and the play mode are put back and the speaker is stopped. What it does not put back: the
/// queue, which is left empty whatever it held, and what the transport pointed at, which is left at the speaker's
/// own queue; a paused item cannot be gone on with.
#[test]
#[ignore = "makes sound on a real speaker and replaces its queue; run by hand as its comment says"]
fn a_real_speaker_plays_an_item_of_the_spotify_service() {
    let address =
        std::env::var("JUKELET_SONOS_HOST").expect("JUKELET_SONOS_HOST is the speaker's address");
    let room = std::env::var("JUKELET_SONOS_ROOM").expect("JUKELET_SONOS_ROOM names the room");
    let item = std::env::var("JUKELET_SONOS_SPOTIFY_ITEM")
        .expect("JUKELET_SONOS_SPOTIFY_ITEM is a URI of the service");
    let start_ms = std::env::var("JUKELET_SONOS_SPOTIFY_START_S")
        .map_or(30, |seconds| seconds.parse::<u64>().expect("seconds"))
        * 1000;
    let state = speaker::transport_state(&address).expect("the speaker says its state");
    let take_paused = std::env::var("JUKELET_SONOS_TAKE_PAUSED").is_ok_and(|said| said == "1");
    match state.as_str() {
        "STOPPED" | "NO_MEDIA_PRESENT" => {}
        "PAUSED_PLAYBACK" | "TRANSITIONING" if take_paused => {}
        _ => panic!("the speaker is {state}: it is left alone"),
    }
    let udn = speaker::describe(&address)
        .expect("the speaker describes itself")
        .udn;
    let members =
        jukelet_plugin_sonos::topology::read(&address).expect("the speaker says its groups");
    let own = (members.iter())
        .find(|member| member.udn == udn)
        .expect("the speaker is in its household");
    let others = (members.iter())
        .filter(|member| member.coordinator == own.coordinator && !member.invisible)
        .count();
    assert!(
        own.coordinator == udn && others == 1,
        "the speaker is in a group with others: it is left alone"
    );
    let mode = speaker::play_mode(&address).expect("the speaker says its play mode");
    let before = speaker::volume(&address).expect("the speaker says its volume");
    println!("before: {state}, volume {before}, play mode {mode}");
    speaker::set_volume(&address, 3).expect("the speaker takes a volume");
    let host = Recorder::new();
    let mut plugin = Sonos::new(vec![address.clone()], Box::new(host.clone()));
    // Polls until a report says `state`, and returns the positions said meanwhile.
    let until = |plugin: &mut Sonos, state: Transport| -> Vec<u64> {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut positions = Vec::new();
        while Instant::now() < deadline {
            plugin.poll();
            for line in plugin.take_log() {
                println!("log: {line}");
            }
            for report in host.take() {
                match report {
                    Reported::PositionChanged { position, .. } => {
                        positions.push(position.elapsed_ms)
                    }
                    Reported::TransportChanged { state: now, .. } if now == state => {
                        return positions;
                    }
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("the speaker did not say {state:?}");
    };
    let found = Instant::now();
    while Instant::now() < found + Duration::from_secs(4) {
        plugin.poll();
        std::thread::sleep(Duration::from_millis(50));
    }
    host.take();
    let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let request = jukelet_plugin_api::output::PlayRequest {
            play: 1,
            form: PlayableForm::ServiceUri(jukelet_plugin_api::types::ServiceUri {
                service: "spotify".into(),
                uri: item.clone(),
            }),
            title: "An item of the service".into(),
            start_ms,
            account: None,
        };
        let asked = Instant::now();
        plugin.play(room.clone(), request).unwrap();
        until(&mut plugin, Transport::Playing);
        println!("said to play {:?} after the request", asked.elapsed());
        let listened = Instant::now();
        let mut positions = Vec::new();
        while Instant::now() < listened + Duration::from_secs(5) {
            plugin.poll();
            for report in host.take() {
                if let Reported::PositionChanged { position, .. } = report {
                    positions.push(position.elapsed_ms);
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        println!("positions said over 5 s, starting at {start_ms} ms: {positions:?}");
        assert!(
            positions.first().is_some_and(|first| *first >= start_ms),
            "the first position said is where the item was to start"
        );
        let asked = Instant::now();
        plugin.pause(room.clone()).unwrap();
        until(&mut plugin, Transport::Paused);
        println!("said paused {:?} after the request", asked.elapsed());
        std::thread::sleep(Duration::from_secs(2));
        plugin.poll();
        host.take();
        let asked = Instant::now();
        plugin.resume(room.clone()).unwrap();
        until(&mut plugin, Transport::Playing);
        println!("said to play again {:?} after the request", asked.elapsed());
        std::thread::sleep(Duration::from_secs(2));
        plugin.stop(room.clone()).unwrap();
        until(&mut plugin, Transport::Stopped);
    }));
    let stopped = speaker::stop(&address);
    let emptied = speaker::empty_queue(&address);
    println!(
        "play mode while it played: {:?}",
        speaker::play_mode(&address)
    );
    let mode_restored = speaker::set_play_mode(&address, &mode);
    let restored = speaker::set_volume(&address, before);
    if let Err(failure) = checked {
        std::panic::resume_unwind(failure);
    }
    stopped.expect("the speaker stops");
    emptied.expect("the queue is emptied");
    mode_restored.expect("the play mode is put back");
    restored.expect("the volume is put back");
}
