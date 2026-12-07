//! The node's own audio output on a speaker of the test's: what it is handed, how much of it is heard, and what
//! the host is told.

use jukelet_plugin_api::output::{
    Clip, Device, NowPlaying, Output, Overlay, PlayRequest, Position, Transport,
};
use jukelet_plugin_api::types::{Encoding, Error, HttpStream, LocalFile, PlayableForm};
use jukelet_plugin_local_output::decode::Chunk;
use jukelet_plugin_local_output::player::{DUCKED, Speaker, amplitude};
use jukelet_plugin_local_output::{DEVICE, LocalOutput};
use jukelet_sdk::{Recorder, Reported, output};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What the speaker of the test was given and how much of it the test lets be heard.
#[derive(Default)]
struct Heard {
    appended: Duration,
    heard: Duration,
    amplitude: f32,
    items: usize,
    /// Why the device fails, once the test makes it.
    broken: Option<String>,
    /// Whether the speaker holds what it was handed.
    held: bool,
    /// The same of the second channel, for a clip.
    clip_appended: Duration,
    clip_heard: Duration,
    clip_amplitude: f32,
    clips: usize,
}

#[derive(Clone, Default)]
struct Ear(Arc<Mutex<Heard>>);

impl Ear {
    /// Lets this much more of what was appended be heard.
    fn listen(&self, time: Duration) {
        let mut heard = self.0.lock().unwrap();
        heard.heard = (heard.heard + time).min(heard.appended);
    }

    /// Lets the whole of the clip appended be heard.
    fn listen_to_clip(&self) {
        let mut heard = self.0.lock().unwrap();
        heard.clip_heard = heard.clip_appended;
    }

    /// The amplitudes of what plays and of the clip.
    fn amplitudes(&self) -> (f32, f32) {
        let heard = self.0.lock().unwrap();
        (heard.amplitude, heard.clip_amplitude)
    }
}

impl Speaker for Ear {
    fn begin(&mut self) {
        let mut heard = self.0.lock().unwrap();
        heard.appended = Duration::ZERO;
        heard.heard = Duration::ZERO;
        heard.items += 1;
    }
    fn append(&mut self, chunk: Chunk) {
        self.0.lock().unwrap().appended += chunk.duration();
    }
    fn heard(&self) -> Duration {
        self.0.lock().unwrap().heard
    }
    fn set_amplitude(&mut self, amplitude: f32) {
        self.0.lock().unwrap().amplitude = amplitude;
    }
    fn silence(&mut self) {
        let mut heard = self.0.lock().unwrap();
        heard.appended = Duration::ZERO;
        heard.heard = Duration::ZERO;
    }
    fn hold(&mut self, held: bool) {
        self.0.lock().unwrap().held = held;
    }
    fn broken(&mut self) -> Option<String> {
        self.0.lock().unwrap().broken.take()
    }
    fn begin_clip(&mut self) {
        let mut heard = self.0.lock().unwrap();
        heard.clip_appended = Duration::ZERO;
        heard.clip_heard = Duration::ZERO;
        heard.clips += 1;
    }
    fn append_clip(&mut self, chunk: Chunk) {
        self.0.lock().unwrap().clip_appended += chunk.duration();
    }
    fn clip_heard(&self) -> Duration {
        self.0.lock().unwrap().clip_heard
    }
    fn set_clip_amplitude(&mut self, amplitude: f32) {
        self.0.lock().unwrap().clip_amplitude = amplitude;
    }
    fn silence_clip(&mut self) {
        let mut heard = self.0.lock().unwrap();
        heard.clip_appended = Duration::ZERO;
        heard.clip_heard = Duration::ZERO;
    }
}

/// A WAV file of silence, 16-bit mono at 8 kHz, this long.
fn wav(name: &str, seconds: f32) -> PathBuf {
    let samples = (8000.0 * seconds) as u32;
    let mut file = Vec::new();
    let data = samples * 2;
    file.extend(b"RIFF");
    file.extend((36 + data).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16u32.to_le_bytes());
    file.extend(1u16.to_le_bytes());
    file.extend(1u16.to_le_bytes());
    file.extend(8000u32.to_le_bytes());
    file.extend(16000u32.to_le_bytes());
    file.extend(2u16.to_le_bytes());
    file.extend(16u16.to_le_bytes());
    file.extend(b"data");
    file.extend(data.to_le_bytes());
    file.resize(file.len() + data as usize, 0);
    let folder = std::env::temp_dir().join(format!("jukelet-local-output-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, file).unwrap();
    path
}

fn file(path: &std::path::Path) -> PlayableForm {
    PlayableForm::LocalFile(LocalFile {
        path: path.to_str().unwrap().into(),
        encoding: Encoding {
            container: Some("wav".into()),
            codec: Some("pcm".into()),
        },
    })
}

fn request(play: u64, form: PlayableForm) -> PlayRequest {
    PlayRequest {
        play,
        form,
        title: "A story".into(),
        start_ms: 0,
        account: None,
    }
}

/// How soon a request is reported to begin or to end once the player has it. The report needs the player's tail after
/// the last sound, 300 ms, and the time a decoder takes to open or to fail a short file, a few milliseconds; the bound
/// is there to fail a report that never comes, and a test whose report comes does not wait for it. It is thirty times
/// what the reports need even when a busy machine runs the player's thread late, so that a runner of CI under load
/// does not fail a player that works.
const SOON: Duration = Duration::from_secs(10);

struct Machine {
    output: LocalOutput,
    host: Recorder,
    ear: Ear,
}

fn machine() -> Machine {
    let ear = Ear::default();
    let host = Recorder::new();
    let mut output = LocalOutput::on(Box::new(ear.clone()), 40, Box::new(host.clone()));
    output.poll();
    assert_eq!(host.take(), [Reported::DevicesChanged]);
    Machine { output, host, ear }
}

impl Machine {
    /// Polls until the decoder and the player have nothing more to say for a while.
    fn settle(&mut self) -> Vec<Reported> {
        let mut reported = Vec::new();
        let mut quiet = 0;
        let until = Instant::now() + Duration::from_secs(5);
        // Longer than the player waits after the last sound before it ends an item.
        while quiet < 40 && Instant::now() < until {
            self.output.poll();
            let now = self.host.take();
            if now.is_empty() {
                quiet += 1;
                std::thread::sleep(Duration::from_millis(10));
            } else {
                quiet = 0;
                reported.extend(now);
            }
        }
        reported
    }

    /// As [`settle`](Self::settle), after waiting until `play` is reported in `state`. A report that follows a stretch
    /// in which the player says nothing (a decoder that starts or fails, the tail the device is let play after the
    /// last sound) comes as late as the machine is slow, and the quiet window of `settle` alone may close before it;
    /// what comes after it is still seen. It must come within [`SOON`]: a slow machine meets that, and a player that
    /// waits seconds too long before it says an item ended or began does not.
    fn settle_until(&mut self, play: u64, state: Transport) -> Vec<Reported> {
        let mut reported = Vec::new();
        let start = Instant::now();
        while !transport(&reported).contains(&(play, state)) && start.elapsed() < SOON {
            self.output.poll();
            reported.extend(self.host.take());
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            transport(&reported).contains(&(play, state)),
            "request {play} was not reported {state:?} within {SOON:?}: {reported:?}"
        );
        reported.extend(self.settle());
        reported
    }
}

fn transport(reported: &[Reported]) -> Vec<(u64, Transport)> {
    (reported.iter())
        .filter_map(|report| match report {
            Reported::TransportChanged { play, state, .. } => Some((*play, *state)),
            _ => None,
        })
        .collect()
}

impl output::Harness for Machine {
    fn output(&mut self) -> &mut dyn Output {
        &mut self.output
    }

    fn reported(&mut self) -> Vec<Reported> {
        self.host.take()
    }

    fn settle(&mut self) {
        let reported = Machine::settle(self);
        // What the settling saw is handed back to the suite.
        for report in reported {
            match report {
                Reported::TransportChanged {
                    device,
                    play,
                    state,
                } => jukelet_plugin_api::host_events::HostEvents::transport_changed(
                    &mut self.host.clone(),
                    device,
                    play,
                    state,
                ),
                Reported::PositionChanged {
                    device,
                    play,
                    position,
                } => jukelet_plugin_api::host_events::HostEvents::position_changed(
                    &mut self.host.clone(),
                    device,
                    play,
                    position,
                ),
                Reported::VolumeChanged { device, percent } => {
                    jukelet_plugin_api::host_events::HostEvents::volume_changed(
                        &mut self.host.clone(),
                        device,
                        percent,
                    )
                }
                other => panic!("the output reported {other:?}"),
            }
        }
    }

    fn playable(&mut self, _: &Device) -> PlayableForm {
        file(&wav("suite.wav", 30.0))
    }

    fn unacceptable(&mut self, _: &Device) -> Option<PlayableForm> {
        Some(PlayableForm::HttpStream(HttpStream {
            url: "https://radio.example/live.mp3".into(),
            encoding: Encoding::default(),
            live: true,
        }))
    }

    /// Nobody but Jukelet plays on the node's own output.
    fn take_over(&mut self, _: &Device) -> bool {
        false
    }
}

#[test]
fn the_output_passes_the_output_suite() {
    output::check(&mut machine());
}

#[test]
fn a_file_plays_to_its_end_with_its_length() {
    let mut machine = machine();
    machine
        .output
        .play(DEVICE.into(), request(1, file(&wav("end.wav", 1.0))))
        .unwrap();
    let reported = machine.settle_until(1, Transport::Playing);
    assert_eq!(
        transport(&reported),
        [(1, Transport::Transitioning), (1, Transport::Playing)]
    );
    machine.ear.listen(Duration::from_millis(600));
    std::thread::sleep(Duration::from_millis(1050));
    let reported = machine.settle();
    let positions: Vec<Position> = (reported.iter())
        .filter_map(|report| match report {
            Reported::PositionChanged { position, .. } => Some(*position),
            _ => None,
        })
        .collect();
    assert_eq!(
        positions,
        [Position {
            elapsed_ms: 600,
            duration_ms: Some(1000)
        }],
        "the length is known from the file"
    );
    machine.ear.listen(Duration::from_secs(1));
    let reported = machine.settle_until(1, Transport::Stopped);
    assert_eq!(transport(&reported), [(1, Transport::Stopped)]);
}

/// A file asked to start later on begins there, and says so in its first position (contract 0.4, D25); what is
/// handed to the speaker is only the rest.
#[test]
fn a_file_starts_where_it_was_left() {
    let mut machine = machine();
    let mut later = request(1, file(&wav("later.wav", 3.0)));
    later.start_ms = 2000;
    machine.output.play(DEVICE.into(), later).unwrap();
    let reported = machine.settle_until(1, Transport::Playing);
    let first = (reported.iter()).find_map(|report| match report {
        Reported::PositionChanged { position, .. } => Some(*position),
        _ => None,
    });
    assert_eq!(
        first,
        Some(Position {
            elapsed_ms: 2000,
            duration_ms: Some(3000)
        })
    );
    let appended = machine.ear.0.lock().unwrap().appended;
    assert!(
        appended <= Duration::from_millis(1050),
        "only the last second was handed over: {appended:?}"
    );
}

#[test]
fn a_file_that_is_not_sound_does_not_start_and_the_log_says_why() {
    let mut machine = machine();
    let path = wav("not-sound.wav", 0.1);
    std::fs::write(&path, b"this is not a sound").unwrap();
    machine
        .output
        .play(DEVICE.into(), request(2, file(&path)))
        .unwrap();
    let reported = machine.settle_until(2, Transport::Stopped);
    assert_eq!(
        transport(&reported),
        [(2, Transport::Transitioning), (2, Transport::Stopped)]
    );
    let log = machine.output.take_log();
    assert!(
        log.iter()
            .any(|line| line.starts_with("the audio output could not start:")),
        "{log:?}"
    );
}

#[test]
fn a_radio_station_plays_and_says_what_it_plays() {
    let mut machine = machine();
    let sound = std::fs::read(wav("radio.wav", 2.0)).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut connection, _) = listener.accept().unwrap();
        let mut request = [0; 1024];
        let _ = connection.read(&mut request).unwrap();
        // A block of metadata after the first 1000 bytes of sound.
        let mut answer =
            b"ICY 200 OK\r\nicy-metaint: 1000\r\nContent-Type: audio/wav\r\n\r\n".to_vec();
        answer.extend(&sound[..1000]);
        let mut metadata = b"StreamTitle='Kult - Arahja';".to_vec();
        metadata.resize(32, 0);
        answer.push(2);
        answer.extend(metadata);
        answer.extend(&sound[1000..]);
        connection.write_all(&answer).unwrap();
    });
    let stream = PlayableForm::HttpStream(HttpStream {
        url: format!("http://{address}/live.wav"),
        encoding: Encoding::default(),
        live: true,
    });
    machine
        .output
        .play(DEVICE.into(), request(3, stream))
        .unwrap();
    let reported = machine.settle_until(3, Transport::Playing);
    server.join().unwrap();
    assert!(
        !reported
            .iter()
            .any(|report| matches!(report, Reported::MetadataChanged { .. })),
        "a title is said when its sound is heard, not when it is fetched"
    );
    machine.ear.listen(Duration::from_secs(1));
    let heard = machine.settle();
    assert_eq!(
        transport(&reported),
        [(3, Transport::Transitioning), (3, Transport::Playing)]
    );
    let metadata: Vec<NowPlaying> = (heard.iter())
        .filter_map(|report| match report {
            Reported::MetadataChanged { metadata, .. } => Some(metadata.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        metadata,
        [NowPlaying {
            title: Some("Arahja".into()),
            artist: Some("Kult".into()),
            album: None
        }]
    );
}

#[test]
fn only_what_it_decodes_is_taken() {
    let mut machine = machine();
    let opus = PlayableForm::LocalFile(LocalFile {
        path: "/media/a.opus".into(),
        encoding: Encoding {
            container: Some("ogg".into()),
            codec: Some("opus".into()),
        },
    });
    let secure = PlayableForm::HttpStream(HttpStream {
        url: "https://radio.example/live.mp3".into(),
        encoding: Encoding::default(),
        live: true,
    });
    for form in [opus, secure] {
        assert_eq!(
            machine.output.play(DEVICE.into(), request(1, form)),
            Err(Error::NotSupported)
        );
    }
    assert_eq!(
        machine
            .output
            .play("another".into(), request(1, file(&wav("x.wav", 0.1)))),
        Err(Error::DeviceGone)
    );
}

#[test]
fn the_volume_is_set_as_heard() {
    let mut machine = machine();
    assert_eq!(machine.output.volume(DEVICE.into()), Ok(40));
    machine.output.set_volume(DEVICE.into(), 50).unwrap();
    assert_eq!(
        machine.settle(),
        [Reported::VolumeChanged {
            device: DEVICE.into(),
            percent: 50
        }]
    );
    assert_eq!(machine.output.volume(DEVICE.into()), Ok(50));
    assert_eq!(machine.ear.0.lock().unwrap().amplitude, 0.25);
}

/// A sound device that fails, as a USB sound card that is unplugged does: what played on it is over, and the device is
/// gone.
#[test]
fn a_device_that_fails_ends_what_plays_and_leaves() {
    let mut machine = machine();
    machine
        .output
        .play(DEVICE.into(), request(4, file(&wav("unplugged.wav", 5.0))))
        .unwrap();
    machine.settle_until(4, Transport::Playing);
    machine.ear.0.lock().unwrap().broken = Some("the device was unplugged".into());
    let reported = machine.settle();
    assert_eq!(transport(&reported), [(4, Transport::Stopped)]);
    assert!(reported.contains(&Reported::DevicesChanged));
    assert_eq!(machine.output.devices(), Ok(vec![]));
    let log = machine.output.take_log();
    assert!(
        log.iter()
            .any(|line| line.contains("the device was unplugged")),
        "{log:?}"
    );
}

/// A station's stream that ends, as a server that closes it does, is opened again; one that ends three times within a
/// minute is given up, and the log says so.
#[test]
fn a_station_whose_stream_ends_is_opened_again_a_few_times() {
    let mut machine = machine();
    let sound = std::fs::read(wav("short-radio.wav", 0.2)).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let mut served = 0;
        while served < 3 {
            let (mut connection, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            let _ = connection.read(&mut request).unwrap();
            let mut answer = b"HTTP/1.0 200 OK\r\nContent-Type: audio/wav\r\n\r\n".to_vec();
            answer.extend(&sound);
            connection.write_all(&answer).unwrap();
            served += 1;
        }
        served
    });
    let stream = PlayableForm::HttpStream(HttpStream {
        url: format!("http://{address}/live"),
        encoding: Encoding::default(),
        live: true,
    });
    machine
        .output
        .play(DEVICE.into(), request(5, stream))
        .unwrap();
    machine.settle();
    assert_eq!(server.join().unwrap(), 3, "opened three times");
    machine.ear.listen(Duration::from_secs(1));
    let reported = machine.settle_until(5, Transport::Stopped);
    assert_eq!(transport(&reported), [(5, Transport::Stopped)]);
    let log = machine.output.take_log();
    assert!(
        log.iter()
            .any(|line| line.contains("the stream ended 3 times within a minute")),
        "{log:?}"
    );
}

/// What plays is paused, held by the speaker, and goes on from where it was; with nothing playing there is nothing to
/// pause (row C9).
#[test]
fn a_file_is_paused_and_goes_on() {
    let mut machine = machine();
    assert!(matches!(
        machine.output.pause(DEVICE.into()),
        Err(Error::NotPlayable(_))
    ));
    machine
        .output
        .play(DEVICE.into(), request(4, file(&wav("pause.wav", 2.0))))
        .unwrap();
    machine.settle_until(4, Transport::Playing);
    machine.ear.listen(Duration::from_millis(500));
    machine.output.pause(DEVICE.into()).unwrap();
    let reported = machine.settle();
    assert_eq!(transport(&reported), [(4, Transport::Paused)]);
    assert!(machine.ear.0.lock().unwrap().held);
    // Paused, it says no position, and a second pause has nothing to pause.
    std::thread::sleep(Duration::from_millis(1100));
    let reported = machine.settle();
    assert!(
        !reported
            .iter()
            .any(|report| matches!(report, Reported::PositionChanged { .. })),
        "{reported:?}"
    );
    assert!(matches!(
        machine.output.pause(DEVICE.into()),
        Err(Error::NotPlayable(_))
    ));
    machine.output.resume(DEVICE.into()).unwrap();
    let reported = machine.settle();
    assert_eq!(transport(&reported), [(4, Transport::Playing)]);
    assert!(!machine.ear.0.lock().unwrap().held);
}

/// A live stream is not held while paused: its connection is closed, and it is opened again when it goes on, so that
/// a server that drops a listener who does not read cannot end it, and nothing old is heard (found by the review of
/// C9).
#[test]
fn a_paused_station_is_opened_again_when_it_goes_on() {
    let mut machine = machine();
    let sound = std::fs::read(wav("long-radio.wav", 10.0)).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (opened, connections) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut connection, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            let _ = connection.read(&mut request);
            opened.send(()).unwrap();
            let mut answer = b"HTTP/1.0 200 OK\r\nContent-Type: audio/wav\r\n\r\n".to_vec();
            answer.extend(&sound);
            // The listener may close it while it is written.
            let _ = connection.write_all(&answer);
        }
    });
    let stream = PlayableForm::HttpStream(HttpStream {
        url: format!("http://{address}/live"),
        encoding: Encoding::default(),
        live: true,
    });
    machine
        .output
        .play(DEVICE.into(), request(6, stream))
        .unwrap();
    machine.settle();
    connections.recv_timeout(Duration::from_secs(5)).unwrap();
    // Two seconds of it are heard before the pause.
    machine.ear.listen(Duration::from_millis(2000));
    std::thread::sleep(Duration::from_millis(1050));
    machine.settle();
    machine.output.pause(DEVICE.into()).unwrap();
    assert_eq!(transport(&machine.settle()), [(6, Transport::Paused)]);
    assert!(
        connections
            .recv_timeout(Duration::from_millis(300))
            .is_err(),
        "not opened again while paused"
    );
    machine.output.resume(DEVICE.into()).unwrap();
    connections
        .recv_timeout(Duration::from_secs(5))
        .expect("opened again when it goes on");
    // It transitions while it opens, and plays once sound comes.
    let mut reported = machine.settle();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !transport(&reported).contains(&(6, Transport::Playing))
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(50));
        reported.extend(machine.settle());
    }
    assert_eq!(
        transport(&reported),
        [(6, Transport::Transitioning), (6, Transport::Playing)]
    );
    // It is read again from its beginning, and its position is told from there, not from the two seconds heard
    // before (found by the review of D2).
    machine.ear.listen(Duration::from_millis(500));
    std::thread::sleep(Duration::from_millis(1050));
    reported.extend(machine.settle());
    let positions: Vec<u64> = (reported.iter())
        .filter_map(|report| match report {
            Reported::PositionChanged { position, .. } => Some(position.elapsed_ms),
            _ => None,
        })
        .collect();
    assert!(!positions.is_empty(), "it says where it is");
    assert!(positions.iter().all(|at| *at < 2000), "{positions:?}");
}

/// A station whose server is busy at first, as one that takes two listeners from an address answers "403 Too many
/// clients connected", is asked once more a moment later; one that stays busy does not start, and the log says why in
/// the server's words. A refusal that is not busy fails at once.
#[test]
fn a_busy_station_is_asked_once_more_and_its_refusal_is_said() {
    let serve = |busy: usize| {
        let sound = std::fs::read(wav("busy-radio.wav", 2.0)).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for served in 0..2 {
                let Ok((mut connection, _)) = listener.accept() else {
                    return;
                };
                let mut request = [0; 1024];
                let _ = connection.read(&mut request);
                let answer = if served < busy {
                    b"HTTP/1.1 403 Too many clients connected\r\n\r\n".to_vec()
                } else {
                    let mut ok = b"HTTP/1.0 200 OK\r\nContent-Type: audio/wav\r\n\r\n".to_vec();
                    ok.extend(&sound);
                    ok
                };
                let _ = connection.write_all(&answer);
            }
        });
        PlayableForm::HttpStream(HttpStream {
            url: format!("http://{address}/live"),
            encoding: Encoding::default(),
            live: true,
        })
    };
    let wait_for = |machine: &mut Machine, state: Transport| {
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        let mut seen = Vec::new();
        while std::time::Instant::now() < deadline {
            seen.extend(transport(&machine.settle()));
            if seen.iter().any(|(_, reported)| *reported == state) {
                return seen;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("{state:?} never came: {seen:?}");
    };

    let mut machine = machine();
    machine
        .output
        .play(DEVICE.into(), request(7, serve(1)))
        .unwrap();
    wait_for(&mut machine, Transport::Playing);

    let mut machine = self::machine();
    machine
        .output
        .play(DEVICE.into(), request(8, serve(2)))
        .unwrap();
    wait_for(&mut machine, Transport::Stopped);
    let log = machine.output.take_log();
    assert!(
        log.iter()
            .any(|line| line
                .contains("answered 403 Too many clients connected, also when asked again")),
        "{log:?}"
    );
}

/// A station that is busy when it is opened again, after its stream ended, is asked once more too: its server may
/// still count the listener that just left. A refusal that is not busy fails at once.
#[test]
fn a_station_busy_when_opened_again_is_asked_once_more() {
    let sound = std::fs::read(wav("reopened-radio.wav", 0.3)).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (opened, connections) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // Served, then busy, then served for long.
        for served in 0..3 {
            let Ok((mut connection, _)) = listener.accept() else {
                return;
            };
            let mut request = [0; 1024];
            let _ = connection.read(&mut request);
            opened.send(served).unwrap();
            let answer = match served {
                1 => b"HTTP/1.1 403 Too many clients connected\r\n\r\n".to_vec(),
                _ => {
                    let mut ok = b"HTTP/1.0 200 OK\r\nContent-Type: audio/wav\r\n\r\n".to_vec();
                    ok.extend(&sound);
                    ok
                }
            };
            let _ = connection.write_all(&answer);
        }
    });
    let mut machine = machine();
    let stream = PlayableForm::HttpStream(HttpStream {
        url: format!("http://{address}/live"),
        encoding: Encoding::default(),
        live: true,
    });
    machine
        .output
        .play(DEVICE.into(), request(9, stream))
        .unwrap();
    machine.settle();
    machine.ear.listen(Duration::from_secs(1));
    for expected in 0..3 {
        assert_eq!(
            connections.recv_timeout(Duration::from_secs(8)),
            Ok(expected)
        );
        machine.ear.listen(Duration::from_secs(1));
        machine.settle();
    }

    // A station that forbids is not waited for.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        if let Ok((mut connection, _)) = listener.accept() {
            let mut request = [0; 1024];
            let _ = connection.read(&mut request);
            let _ = connection.write_all(b"HTTP/1.1 403 Forbidden\r\n\r\n");
        }
    });
    let mut machine = self::machine();
    let forbidden = PlayableForm::HttpStream(HttpStream {
        url: format!("http://{address}/live"),
        encoding: Encoding::default(),
        live: true,
    });
    let started = std::time::Instant::now();
    machine
        .output
        .play(DEVICE.into(), request(10, forbidden))
        .unwrap();
    let mut seen = Vec::new();
    while !seen.contains(&(10, Transport::Stopped)) && started.elapsed() < Duration::from_secs(5) {
        seen.extend(transport(&machine.settle()));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(seen.contains(&(10, Transport::Stopped)), "{seen:?}");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
}

fn clip(play: u64, form: PlayableForm) -> Clip {
    Clip {
        play,
        form,
        title: "Dinner is ready".into(),
    }
}

/// `duck` (ADR 0021): a clip sounds on the second channel at the volume, what plays is lowered to a third of it and goes
/// on under its own number, and it is raised again when the clip was heard.
#[test]
fn a_clip_is_heard_over_what_plays_which_is_lowered_and_raised_again() {
    let mut machine = machine();
    let devices = machine.output.devices().unwrap();
    assert!(devices[0].announce.duck && !devices[0].announce.native_overlay);
    machine
        .output
        .play(DEVICE.into(), request(4, file(&wav("under.wav", 30.0))))
        .unwrap();
    machine.settle_until(4, Transport::Playing);
    let full = amplitude(40);
    assert_eq!(machine.ear.amplitudes().0, full);

    let said = file(&wav("clip.wav", 1.0));
    machine
        .output
        .announce(DEVICE.into(), clip(9, said), Overlay::Duck)
        .unwrap();
    let reported = machine.settle_until(9, Transport::Playing);
    assert_eq!(
        transport(&reported),
        [(9, Transport::Transitioning), (9, Transport::Playing)]
    );
    let (main, over) = machine.ear.amplitudes();
    assert_eq!(main, full * DUCKED * DUCKED);
    assert_eq!(over, full, "the clip is no louder than what played");
    // A volume set while the clip sounds keeps what plays lowered.
    machine.output.set_volume(DEVICE.into(), 50).unwrap();
    machine.settle();
    let (main, over) = machine.ear.amplitudes();
    assert_eq!(main, amplitude(50) * DUCKED * DUCKED);
    assert_eq!(over, amplitude(50));

    machine.ear.listen_to_clip();
    let reported = machine.settle_until(9, Transport::Stopped);
    assert_eq!(transport(&reported), [(9, Transport::Stopped)]);
    assert_eq!(
        machine.ear.amplitudes().0,
        amplitude(50),
        "what plays is raised again"
    );
    // What played goes on: it can be paused.
    machine.ear.listen(Duration::from_millis(500));
    machine.output.pause(DEVICE.into()).unwrap();
    assert_eq!(transport(&machine.settle()), [(4, Transport::Paused)]);
}

/// A stop ends the clip with what plays; a second clip replaces the first; a strategy the device does not declare is
/// refused.
#[test]
fn a_stop_ends_the_clip_and_a_second_replaces_the_first() {
    let mut machine = machine();
    machine
        .output
        .play(
            DEVICE.into(),
            request(4, file(&wav("under-stop.wav", 30.0))),
        )
        .unwrap();
    machine.settle_until(4, Transport::Playing);
    let said = file(&wav("clip-stop.wav", 1.0));
    assert_eq!(
        machine
            .output
            .announce(DEVICE.into(), clip(8, said.clone()), Overlay::NativeOverlay),
        Err(Error::NotSupported)
    );
    machine
        .output
        .announce(DEVICE.into(), clip(9, said.clone()), Overlay::Duck)
        .unwrap();
    machine.settle_until(9, Transport::Playing);
    machine
        .output
        .announce(DEVICE.into(), clip(10, said), Overlay::Duck)
        .unwrap();
    assert_eq!(
        transport(&machine.settle_until(10, Transport::Playing)),
        [
            (9, Transport::Stopped),
            (10, Transport::Transitioning),
            (10, Transport::Playing)
        ]
    );
    assert_eq!(machine.ear.0.lock().unwrap().clips, 2);
    machine.output.stop(DEVICE.into()).unwrap();
    assert_eq!(
        transport(&machine.settle()),
        [(4, Transport::Stopped), (10, Transport::Stopped)]
    );
    assert_eq!(
        machine.ear.amplitudes().0,
        amplitude(40),
        "nothing stays lowered"
    );
}

/// A clip that cannot be decoded is reported stopped and leaves what plays as loud as before; a clip over silence plays
/// and ends; a live stream is refused as a clip, since it would not end.
#[test]
fn a_clip_that_fails_or_sounds_over_silence_ends_and_a_live_one_is_refused() {
    let mut machine = machine();
    let path = std::env::temp_dir().join(format!("jukelet-local-output-{}", std::process::id()));
    std::fs::create_dir_all(&path).unwrap();
    let noise = path.join("noise.wav");
    std::fs::write(&noise, b"this is not sound").unwrap();
    machine
        .output
        .announce(DEVICE.into(), clip(9, file(&noise)), Overlay::Duck)
        .unwrap();
    let reported = machine.settle_until(9, Transport::Stopped);
    assert_eq!(
        transport(&reported),
        [(9, Transport::Transitioning), (9, Transport::Stopped)]
    );
    assert_eq!(machine.ear.amplitudes().0, amplitude(40));
    assert!(
        (machine.output.take_log().iter())
            .any(|line| line.contains("could not play an announcement")),
    );

    let said = file(&wav("clip-alone.wav", 1.0));
    machine
        .output
        .announce(DEVICE.into(), clip(10, said), Overlay::Duck)
        .unwrap();
    machine.settle_until(10, Transport::Playing);
    machine.ear.listen_to_clip();
    let reported = machine.settle_until(10, Transport::Stopped);
    assert_eq!(transport(&reported), [(10, Transport::Stopped)]);
    assert_eq!(machine.ear.amplitudes().0, amplitude(40));

    let live = PlayableForm::HttpStream(HttpStream {
        url: "http://radio.example/live.mp3".into(),
        encoding: Encoding::default(),
        live: true,
    });
    assert_eq!(
        machine
            .output
            .announce(DEVICE.into(), clip(11, live), Overlay::Duck),
        Err(Error::NotSupported)
    );
}
