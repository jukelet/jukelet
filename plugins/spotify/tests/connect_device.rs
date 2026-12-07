//! The output `spotify-connect` on a real Spotify Connect device, with an account a node signed in. It makes sound
//! for about half a minute, asks the real service, and runs only by hand, with `--nocapture` so that what it saw is
//! printed for section 4 of the plan:
//!
//! ```text
//! JUKELET_STATE=<the node's state folder> JUKELET_SPOTIFY_SOURCE=<the source's key> \
//! JUKELET_SPOTIFY_ACCOUNT=<the account's key> JUKELET_SPOTIFY_CLIENT_ID=<the app's client ID> \
//! JUKELET_SPOTIFY_DEVICE=<the device, as the output names it> JUKELET_SPOTIFY_TRACK=spotify:track:<id> \
//!     cargo test -p jukelet-plugin-spotify --test connect_device -- --ignored --nocapture --test-threads 1
//! ```
//!
//! The account's tokens are read from the identity data of the state folder, where the node keeps them; renewed
//! tokens are written back there. The suite plays the track on the device, pauses it, sets the volume and puts it
//! back, and stops, which pauses the device: it is left paused, at the volume it had. Nobody else plays on the
//! device meanwhile, so the takeover is not tried.
//!
//! `a_real_connect_device_shows_what_the_first_run_must_check` prints, with the time of each:
//!
//! - what the output reports after a play, which says whether the first read of the player after it already shows
//!   the item (`playing` at once) or a later one (D213);
//! - what is reported as the track ends: played from 8 s before its end, the request ends, and what the service
//!   plays on by itself is paused if it begins within 3 s of the end (D214);
//! - with `JUKELET_SPOTIFY_WATCH=<seconds>`, what is reported while a person plays something on the device with
//!   another account in those seconds, which this account cannot see (D196).

use jukelet_host::identity::SignIns;
use jukelet_plugin_api::output::{Device, Output, PlayRequest, Transport};
use jukelet_plugin_api::types::{Encoding, Error, HttpStream, PlayableForm, ServiceUri};
use jukelet_plugin_spotify::client::Client;
use jukelet_plugin_spotify::connect::Connect;
use jukelet_plugin_spotify::http::{Exchange, Method, Request, Response};
use jukelet_plugin_spotify::limits::Limits;
use jukelet_plugin_spotify::sign_in::{App, Hosts, REDIRECT};
use jukelet_plugin_spotify::tokens::TokenStore;
use jukelet_sdk::output::{self, Harness};
use jukelet_sdk::{Recorder, Reported};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn setting(name: &str) -> String {
    std::env::var(name)
        .unwrap_or_else(|_| panic!("{name} is not set: see the module's documentation"))
}

/// The tokens of the source's accounts in the identity data of a node's state folder.
struct Kept {
    sign_ins: SignIns,
    source: String,
}

impl TokenStore for Kept {
    fn load(&self, account: &str) -> Result<Option<String>, String> {
        self.sign_ins.load(&self.source, account)
    }

    fn save(&mut self, account: &str, text: &str) -> Result<(), String> {
        self.sign_ins.save(&self.source, account, text)
    }

    fn clear(&mut self, account: &str) -> Result<(), String> {
        self.sign_ins.clear(&self.source, account)
    }
}

/// The node's own HTTPS client (ADR 0031).
fn exchange() -> Exchange {
    Arc::new(|request: &Request| {
        use jukelet_core::request::Method as Sent;
        let answer = jukelet_host::http::exchange(&jukelet_host::http::Outgoing {
            method: match request.method {
                Method::Get => Sent::Get,
                Method::Post => Sent::Post,
                Method::Put => Sent::Put,
                Method::Delete => Sent::Delete,
            },
            url: request.url.clone(),
            headers: request.headers.clone(),
            body: request.body.clone(),
        })
        .map_err(|failed| failed.kind)?;
        Ok(Response {
            status: answer.status,
            headers: answer.headers,
            body: answer.body,
        })
    })
}

/// The output on the real service with the account named, its devices read.
struct Real {
    plugin: Connect,
    host: Recorder,
    device: String,
    account: String,
    track: String,
    began: Instant,
}

impl Real {
    fn new() -> Self {
        let source = setting("JUKELET_SPOTIFY_SOURCE");
        let account = setting("JUKELET_SPOTIFY_ACCOUNT");
        let app = App {
            client_id: setting("JUKELET_SPOTIFY_CLIENT_ID"),
            redirect: REDIRECT.into(),
        };
        let store = Kept {
            sign_ins: SignIns::in_folder(std::path::Path::new(&setting("JUKELET_STATE"))),
            source,
        };
        let clock = Arc::new(|| {
            (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH))
                .map_or(0, |since| since.as_secs())
        });
        let client = Client::new(
            app,
            Hosts::default(),
            &account,
            exchange(),
            clock,
            Box::new(store),
            Limits::default(),
        );
        let host = Recorder::new();
        let mut plugin = Connect::new(Box::new(host.clone()));
        plugin.accounts(vec![(account.clone(), client)]);
        let mut real = Self {
            plugin,
            host,
            device: setting("JUKELET_SPOTIFY_DEVICE"),
            account,
            track: setting("JUKELET_SPOTIFY_TRACK"),
            began: Instant::now(),
        };
        real.wait(Duration::from_secs(3));
        let found = real.plugin.devices().unwrap();
        assert!(
            found.iter().any(|device| device.id == real.device),
            "the device is found among {found:?}; the log says {:?}",
            real.plugin.take_log()
        );
        real.host.take();
        real
    }

    /// Lets the output work for a while, polling it, and prints its log.
    fn wait(&mut self, how_long: Duration) {
        let until = Instant::now() + how_long;
        while Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
            self.plugin.poll();
            for line in self.plugin.take_log() {
                println!("{:>7.2} s  log: {line}", self.began.elapsed().as_secs_f64());
            }
        }
    }

    /// Lets the output work for a while and prints what it reported, with the time.
    fn watch(&mut self, how_long: Duration) -> Vec<Reported> {
        let until = Instant::now() + how_long;
        let mut seen = Vec::new();
        while Instant::now() < until {
            self.wait(Duration::from_millis(100));
            for report in self.host.take() {
                if !matches!(report, Reported::PositionChanged { .. }) {
                    println!("{:>7.2} s  {report:?}", self.began.elapsed().as_secs_f64());
                }
                seen.push(report);
            }
        }
        seen
    }

    fn request(&self, play: u64, start_ms: u64) -> PlayRequest {
        PlayRequest {
            play,
            form: track(&self.track),
            title: "Jukelet's test on a real device".into(),
            start_ms,
            account: Some(self.account.clone()),
        }
    }
}

fn track(uri: &str) -> PlayableForm {
    PlayableForm::ServiceUri(ServiceUri {
        service: "spotify".into(),
        uri: uri.into(),
    })
}

/// The output as the suite sees it: the device named, and no other of the account's.
struct OneDevice(Real);

impl Output for OneDevice {
    fn devices(&mut self) -> Result<Vec<Device>, Error> {
        let device = self.0.device.clone();
        let all = self.0.plugin.devices()?;
        Ok(all.into_iter().filter(|found| found.id == device).collect())
    }
    fn play(&mut self, device: String, request: PlayRequest) -> Result<(), Error> {
        self.0.plugin.play(device, request)
    }
    fn stop(&mut self, device: String) -> Result<(), Error> {
        self.0.plugin.stop(device)
    }
    fn pause(&mut self, device: String) -> Result<(), Error> {
        self.0.plugin.pause(device)
    }
    fn resume(&mut self, device: String) -> Result<(), Error> {
        self.0.plugin.resume(device)
    }
    fn volume(&mut self, device: String) -> Result<u8, Error> {
        self.0.plugin.volume(device)
    }
    fn set_volume(&mut self, device: String, percent: u8) -> Result<(), Error> {
        self.0.plugin.set_volume(device, percent)
    }
}

impl Harness for OneDevice {
    fn output(&mut self) -> &mut dyn Output {
        self
    }

    fn reported(&mut self) -> Vec<Reported> {
        self.0.host.take()
    }

    fn settle(&mut self) {
        self.0.wait(Duration::from_secs(3));
    }

    fn playable(&mut self, _: &Device) -> PlayableForm {
        track(&self.0.track)
    }

    fn unacceptable(&mut self, _: &Device) -> Option<PlayableForm> {
        Some(PlayableForm::HttpStream(HttpStream {
            url: "https://stream.example/radio.mp3".into(),
            encoding: Encoding::default(),
            live: true,
        }))
    }

    fn take_over(&mut self, _: &Device) -> bool {
        false
    }

    fn account(&mut self, _: &Device) -> Option<String> {
        Some(self.0.account.clone())
    }
}

#[test]
#[ignore = "makes sound on a real device and asks the real service; run by hand as the module says"]
fn a_real_connect_device_passes_the_output_suite() {
    output::check(&mut OneDevice(Real::new()));
}

#[test]
#[ignore = "makes sound on a real device and asks the real service; run by hand as the module says"]
fn a_real_connect_device_shows_what_the_first_run_must_check() {
    let mut real = Real::new();
    let device = real.device.clone();

    println!("-- a play, and the reads after it");
    let asked = real.began.elapsed();
    real.plugin
        .play(device.clone(), real.request(1, 0))
        .unwrap();
    let seen = real.watch(Duration::from_secs(6));
    let playing = seen.iter().any(|report| {
        matches!(
            report,
            Reported::TransportChanged {
                play: 1,
                state: Transport::Playing,
                ..
            }
        )
    });
    println!(
        "asked at {:.2} s; playing said: {playing}",
        asked.as_secs_f64()
    );
    let duration = (seen.iter())
        .find_map(|report| match report {
            Reported::PositionChanged { position, .. } => position.duration_ms,
            _ => None,
        })
        .expect("the track's length is said");

    println!("-- the track from 8 s before its end, and what follows it");
    real.plugin
        .play(
            device.clone(),
            real.request(2, duration.saturating_sub(8_000)),
        )
        .unwrap();
    real.watch(Duration::from_secs(20));

    if let Ok(seconds) = std::env::var("JUKELET_SPOTIFY_WATCH") {
        let seconds: u64 = seconds
            .parse()
            .expect("JUKELET_SPOTIFY_WATCH is a number of seconds");
        println!("-- request 3; another account may now play on the device for {seconds} s");
        real.plugin
            .play(device.clone(), real.request(3, 0))
            .unwrap();
        real.watch(Duration::from_secs(seconds));
    }
    let _ = real.plugin.stop(device);
    real.watch(Duration::from_secs(2));
}
