//! Hardware check of row D1 of `plan-0.3.md` (R-06): an announcement on a real Sonos speaker, made by a real node.
//!
//! The node runs the core and the Sonos plugin of the workspace; its source is the simulated one, whose two entries
//! are a recording served by this program and a radio station, and its surface a virtual deck that the program
//! presses. The program plays one of them (or nothing), asks the node for an announcement whose clip it serves too,
//! and watches the speaker over UPnP on a thread of its own, apart from the plugin, to see when the clip was heard and
//! what came back: the URI, the transport state, the position and the volume.
//!
//! Usage:
//!
//! ```text
//! announce-check <speaker-address> <room> <this-machine's-address> <folder> <file|radio|silent> [volume] [radio-url]
//! ```
//!
//! `<folder>` holds `content.mp3`, the recording, and `clip.wav`, the announcement; both are served on port 8765.
//! `volume` (at most 30, 15 without it) is set before the run; at its end, or when it fails, the speaker is left
//! stopped at the volume it had before.

use jukelet_core::Event;
use jukelet_core::announce::{Clip, Request};
use jukelet_domain::id::Slug;
use jukelet_domain::playback::{Encoding as FormEncoding, Form, Scheme};
use jukelet_host::config::parse;
use jukelet_host::node::{Node, Plugins, Settings};
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::{Clip as OutputClip, Device, Output, Overlay, PlayRequest};
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::surface::{Device as Deck, Image, KeyGrid, Surface};
use jukelet_plugin_api::types::{Encoding, Error, HttpStream, PlayableForm};
use jukelet_plugin_simulators::{Node as Entry, SimulatedSource, VirtualSurface};
use jukelet_plugin_sonos::{Sonos, speaker};
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PORT: u16 = 8765;
const RADIO: &str = "http://stream.rcs.revma.com/an1ugyygzk8uv";
const LOUDEST: u8 = 30;

// ---------------------------------------------------------------------------------------------------------------
// A file server with byte ranges, so that the speaker can seek in the recording.

fn serve(folder: PathBuf, address: String) {
    let listener = TcpListener::bind((address.as_str(), PORT)).expect("the port is free");
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let folder = folder.clone();
            std::thread::spawn(move || {
                let _ = answer(stream, &folder);
            });
        }
    });
}

fn answer(mut stream: TcpStream, folder: &std::path::Path) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut first = String::new();
    reader.read_line(&mut first)?;
    let mut range = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((key, value)) = line.split_once(':')
            && key.trim().eq_ignore_ascii_case("range")
        {
            range = value.trim().strip_prefix("bytes=").map(String::from);
        }
    }
    let mut words = first.split_whitespace();
    let method = words.next().unwrap_or("");
    let name = words.next().unwrap_or("/").trim_start_matches('/');
    let path = folder.join(name);
    let Some(mut file) = std::fs::File::open(&path)
        .ok()
        .filter(|_| !name.contains(".."))
    else {
        stream.write_all(
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )?;
        return Ok(());
    };
    let length = file.metadata()?.len();
    let kind = match path.extension().and_then(|e| e.to_str()) {
        Some("wav") => "audio/wav",
        _ => "audio/mpeg",
    };
    // `a-b`, `a-` and the suffix `-n`; a range outside the file, or any of an empty one, is not satisfiable.
    let wanted = match range.as_deref().and_then(|r| r.split_once('-')) {
        Some(("", suffix)) => suffix
            .parse::<u64>()
            .ok()
            .filter(|n| *n > 0 && length > 0)
            .map(|n| (length.saturating_sub(n), length - 1, true)),
        Some((from, to)) => from.parse::<u64>().ok().and_then(|start| {
            let end = match to {
                "" => length.checked_sub(1)?,
                to => to.parse::<u64>().ok()?.min(length.checked_sub(1)?),
            };
            (start <= end).then_some((start, end, true))
        }),
        None if length > 0 => Some((0, length - 1, false)),
        None => {
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
            return Ok(());
        }
    };
    let Some((start, end, partial)) = wanted else {
        let refused = format!(
            "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{length}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(refused.as_bytes())?;
        return Ok(());
    };
    let status = if partial {
        "206 Partial Content"
    } else {
        "200 OK"
    };
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n",
        end + 1 - start
    );
    if partial {
        head += &format!("Content-Range: bytes {start}-{end}/{length}\r\n");
    }
    head += "\r\n";
    stream.write_all(head.as_bytes())?;
    if method == "GET" {
        file.seek(SeekFrom::Start(start))?;
        std::io::copy(&mut (&mut file).take(end + 1 - start), &mut stream)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------
// What the speaker does, seen from outside the node.

#[derive(Debug, Clone, PartialEq)]
struct Seen {
    state: String,
    uri: String,
    elapsed_ms: Option<u64>,
    volume: Option<u8>,
}

/// Every reading of the speaker, with the time since the start of the program.
type Watched = Arc<Mutex<Vec<(Duration, Seen)>>>;

fn watch(host: String, start: Instant, done: Arc<AtomicBool>) -> Watched {
    let watched: Watched = Arc::default();
    let into = watched.clone();
    std::thread::spawn(move || {
        while !done.load(Ordering::Relaxed) {
            let seen = Seen {
                state: speaker::transport_state(&host).unwrap_or_else(|e| format!("? {}", e.0)),
                uri: speaker::current_uri(&host).unwrap_or_default(),
                elapsed_ms: speaker::position_info(&host)
                    .ok()
                    .and_then(|p| p.elapsed_ms),
                volume: speaker::volume(&host).ok(),
            };
            into.lock().unwrap().push((start.elapsed(), seen));
            std::thread::sleep(Duration::from_millis(50));
        }
    });
    watched
}

// ---------------------------------------------------------------------------------------------------------------
// The plugins of this program: the simulated source, Sonos, and a virtual deck.

struct Linked {
    source: RefCell<Option<SimulatedSource>>,
    speakers: RefCell<Option<Rc<RefCell<Sonos>>>>,
    deck: RefCell<Option<Rc<RefCell<VirtualSurface>>>>,
}

impl Plugins for Linked {
    fn source(&self, _: &Slug, _: &Settings) -> Result<Box<dyn Source>, String> {
        let source = self.source.borrow_mut().take().ok_or("one source only")?;
        Ok(Box::new(source))
    }
    fn output(
        &self,
        _: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        let hosts = (settings.get("hosts").and_then(|h| h.as_array()))
            .map(|list| {
                list.iter()
                    .filter_map(|h| h.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let speakers = Rc::new(RefCell::new(Sonos::new(hosts, host)));
        *self.speakers.borrow_mut() = Some(speakers.clone());
        Ok(Box::new(Speakers(speakers)))
    }
    fn surface(
        &self,
        _: &Slug,
        _: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String> {
        let keys = KeyGrid {
            rows: 1,
            columns: 2,
            image_width: 72,
            image_height: 72,
        };
        let deck = Rc::new(RefCell::new(VirtualSurface::new(
            vec![Deck {
                id: "deck".into(),
                name: "Virtual deck".into(),
                keys,
            }],
            host,
        )));
        *self.deck.borrow_mut() = Some(deck.clone());
        Ok(Box::new(Keys(deck)))
    }
}

struct Speakers(Rc<RefCell<Sonos>>);

impl Output for Speakers {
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
    fn announce(
        &mut self,
        device: String,
        clip: OutputClip,
        strategy: Overlay,
    ) -> Result<(), Error> {
        self.0.borrow_mut().announce(device, clip, strategy)
    }
    fn volume(&mut self, device: String) -> Result<u8, Error> {
        self.0.borrow_mut().volume(device)
    }
    fn set_volume(&mut self, device: String, percent: u8) -> Result<(), Error> {
        self.0.borrow_mut().set_volume(device, percent)
    }
}

struct Keys(Rc<RefCell<VirtualSurface>>);

impl Surface for Keys {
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

// ---------------------------------------------------------------------------------------------------------------

struct Run {
    node: Node,
    speakers: Rc<RefCell<Sonos>>,
    deck: Rc<RefCell<VirtualSurface>>,
    start: Instant,
    last: Instant,
    events: Vec<(Duration, Event)>,
}

impl Run {
    /// Lets the node and the plugin run for a while, printing what they say.
    fn run_for(&mut self, time: Duration) {
        let until = Instant::now() + time;
        while Instant::now() < until {
            self.step();
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Runs until an event matches, at most `time`; says whether one did.
    fn run_until(&mut self, time: Duration, wanted: impl Fn(&Event) -> bool) -> Option<Duration> {
        let until = Instant::now() + time;
        let from = self.events.len();
        while Instant::now() < until {
            self.step();
            if let Some((at, _)) = self.events[from..].iter().find(|(_, event)| wanted(event)) {
                return Some(*at);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        None
    }

    fn step(&mut self) {
        let now = Instant::now();
        self.speakers.borrow_mut().poll();
        self.node.advance(now - self.last);
        self.last = now;
        self.node.pump();
        let at = self.start.elapsed();
        for line in self.speakers.borrow_mut().take_log() {
            println!("{:>8.3} plugin: {line}", at.as_secs_f64());
        }
        for line in self.node.take_log() {
            println!("{:>8.3} node: {line}", at.as_secs_f64());
        }
        for event in self.node.take_events() {
            if matches!(
                event,
                Event::Announcing { .. }
                    | Event::Announced { .. }
                    | Event::NotSpoken { .. }
                    | Event::SessionRestored { .. }
                    | Event::RestoreFailed { .. }
            ) {
                println!("{:>8.3} event: {event:?}", at.as_secs_f64());
            }
            self.events.push((at, event));
        }
    }

    fn press(&mut self, column: u8) {
        self.deck.borrow_mut().press("deck", 0, column).unwrap();
        self.step();
        self.deck.borrow_mut().release("deck", 0, column).unwrap();
        self.step();
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [host, room, local, folder, case, rest @ ..] = arguments.as_slice() else {
        eprintln!(
            "usage: announce-check <speaker> <room> <local-address> <folder> <file|radio|silent> [volume] [radio-url]"
        );
        std::process::exit(2);
    };
    let volume: u8 = rest
        .first()
        .map(|v| v.parse().expect("a volume"))
        .unwrap_or(15);
    assert!(volume <= LOUDEST, "at most {LOUDEST} per cent");
    let radio = rest.get(1).map(String::as_str).unwrap_or(RADIO);
    let column = match case.as_str() {
        "file" => Some(0),
        "radio" => Some(1),
        "silent" => None,
        other => {
            eprintln!("no case {other}: file, radio or silent");
            std::process::exit(2);
        }
    };

    let start = Instant::now();
    serve(folder.into(), local.clone());
    let content = format!("http://{local}:{PORT}/content.mp3");
    let clip = format!("http://{local}:{PORT}/clip.wav");

    let before_volume = speaker::volume(host).expect("the speaker answers");
    let before_state = speaker::transport_state(host).unwrap_or_default();
    println!("before: volume {before_volume}, state {before_state}");
    // From here on the speaker is put back however the run ends, a panic included.
    let _restore = Restore {
        host: host.clone(),
        volume: before_volume,
    };
    speaker::stop(host).ok();
    speaker::set_volume(host, volume).expect("the volume is set");

    let mp3 = Encoding {
        container: Some("mp3".into()),
        codec: Some("mp3".into()),
    };
    let catalogue = SimulatedSource::new(vec![
        Entry::track(
            "file",
            "Liczenie",
            PlayableForm::HttpStream(HttpStream {
                url: content.clone(),
                encoding: mp3.clone(),
                live: false,
            }),
        ),
        Entry::track(
            "radio",
            "Radio",
            PlayableForm::HttpStream(HttpStream {
                url: radio.into(),
                encoding: mp3,
                live: true,
            }),
        ),
    ]);
    let plugins = Linked {
        source: RefCell::new(Some(catalogue)),
        speakers: RefCell::default(),
        deck: RefCell::default(),
    };
    let document = format!(
        r#"
schema: 1
sources:
  check: {{ plugin: simulated-source }}
outputs:
  speakers: {{ plugin: sonos, settings: {{ hosts: ["{host}"] }} }}
stations:
  desk:
    surfaces:
      - {{ plugin: virtual-surface }}
    output: speakers/{room}
    default-profile: family
profiles:
  family: {{ name: Family, home: check }}
screens:
  check:
    name: Check
    placements:
      file: {{ order: 10, item: {{ source: check, path: file }}, label: "File" }}
      radio: {{ order: 20, item: {{ source: check, path: radio }}, label: "Radio" }}
"#
    );
    let config = parse(&document, "check.yaml").unwrap_or_else(|e| panic!("{e:?}"));
    let node = Node::start(&config, &plugins, None).unwrap_or_else(|e| panic!("{e:?}"));
    let speakers = plugins.speakers.borrow().clone().unwrap();
    let deck = plugins.deck.borrow().clone().unwrap();
    let mut run = Run {
        node,
        speakers,
        deck,
        start,
        last: Instant::now(),
        events: Vec::new(),
    };

    // The speaker is found by its address; the node sees it once the plugin has described it.
    run.run_for(Duration::from_secs(4));

    let done = Arc::new(AtomicBool::new(false));
    let watched = watch(host.clone(), start, done.clone());
    let original = column.map(|column| match column {
        0 => (0, content.clone()),
        _ => (1, radio.to_owned()),
    });
    if let Some((column, _)) = &original {
        run.press(*column);
        run.run_for(Duration::from_secs(20));
    } else {
        run.run_for(Duration::from_secs(2));
    }

    let asked = start.elapsed();
    let at_ask = watched.lock().unwrap().last().cloned();
    println!(
        "{:>8.3} asked: speaker was {:?}",
        asked.as_secs_f64(),
        at_ask.as_ref().map(|(_, s)| s)
    );
    run.node.announce(Request {
        output: format!("speakers/{room}").parse().unwrap(),
        clip: Clip {
            forms: vec![Form::HttpStream {
                scheme: Scheme::Http,
                url: clip.clone(),
                encoding: FormEncoding {
                    container: "wav".parse().ok(),
                    codec: "pcm".parse().ok(),
                },
                live: false,
            }],
            title: "Zapowiedź".into(),
        },
        kind: "check".into(),
        priority: 1,
        within_ms: 10_000,
        surface: None,
    });
    let over = run.run_until(Duration::from_secs(60), |e| {
        matches!(e, Event::Announced { .. } | Event::NotSpoken { .. })
    });
    let restored = if original.is_some() {
        run.run_until(Duration::from_secs(30), |e| {
            matches!(
                e,
                Event::SessionRestored { .. } | Event::RestoreFailed { .. }
            )
        })
    } else {
        None
    };
    run.run_for(Duration::from_secs(8));
    done.store(true, Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(300));

    // What the speaker did, read from the watcher's readings.
    let readings = watched.lock().unwrap().clone();
    let after_ask: Vec<_> = readings.iter().filter(|(at, _)| *at >= asked).collect();
    let is_clip = |s: &Seen| s.uri.contains("clip.wav");
    let clip_playing = after_ask
        .iter()
        .find(|(_, s)| is_clip(s) && s.state == "PLAYING")
        .map(|(at, _)| *at);
    let clip_left = clip_playing.and_then(|from| {
        after_ask
            .iter()
            // A failed reading (`? ...`) or a moment of TRANSITIONING is not the end of the clip.
            .find(|(at, s)| {
                *at > from
                    && (!is_clip(s) || matches!(s.state.as_str(), "STOPPED" | "PAUSED_PLAYBACK"))
            })
            .map(|(at, _)| *at)
    });
    let back = original.as_ref().and_then(|(_, uri)| {
        let tail = uri.trim_start_matches("http://");
        after_ask
            .iter()
            .find(|(at, s)| {
                clip_left.is_some_and(|l| *at >= l) && s.uri.contains(tail) && s.state == "PLAYING"
            })
            .map(|(at, s)| (*at, s.clone()))
    });
    let seconds = |d: Option<Duration>| d.map(|d| format!("{:.2} s", (d - asked).as_secs_f64()));
    println!("--- summary ({case}) ---");
    println!(
        "before the announcement: {:?}",
        at_ask.as_ref().map(|(_, s)| s)
    );
    println!("event Announced/NotSpoken after: {:?}", seconds(over));
    println!(
        "clip heard (speaker PLAYING the clip) after: {:?}",
        seconds(clip_playing)
    );
    println!(
        "clip over (speaker left it) after: {:?}",
        seconds(clip_left)
    );
    println!("event SessionRestored after: {:?}", seconds(restored));
    println!(
        "original PLAYING again after: {:?}, first reading {:?}",
        back.as_ref()
            .map(|(at, _)| format!("{:.2} s", (*at - asked).as_secs_f64())),
        back.as_ref().map(|(_, s)| s)
    );
    println!("at the end: {:?}", readings.last().map(|(_, s)| s));
    let mut changes = Vec::new();
    for (at, seen) in &readings {
        let key = (seen.state.clone(), seen.uri.clone(), seen.volume);
        if changes.last().map(|(_, k, _)| k) != Some(&key) {
            changes.push((*at, key, seen.elapsed_ms));
        }
    }
    println!("--- changes seen on the speaker ---");
    for (at, (state, uri, volume), elapsed) in changes {
        println!(
            "{:>8.3} {state} vol {volume:?} pos {elapsed:?} {uri}",
            at.as_secs_f64()
        );
    }

    // Every reading from the end of the clip on for six seconds: where the speaker really started again.
    if let Some(left) = clip_left {
        println!("--- readings after the clip ---");
        for (at, seen) in readings
            .iter()
            .filter(|(at, _)| *at >= left && *at <= left + Duration::from_secs(6))
        {
            println!(
                "{:>8.3} {} pos {:?} {}",
                at.as_secs_f64(),
                seen.state,
                seen.elapsed_ms,
                seen.uri
            );
        }
    }
}

/// Leaves the speaker stopped at the volume it had before the run, when the run ends however it ends.
struct Restore {
    host: String,
    volume: u8,
}

impl Drop for Restore {
    fn drop(&mut self) {
        speaker::stop(&self.host).ok();
        speaker::set_volume(&self.host, self.volume).ok();
        println!(
            "restored: volume {:?}, state {:?}",
            speaker::volume(&self.host).ok(),
            speaker::transport_state(&self.host).ok()
        );
    }
}
