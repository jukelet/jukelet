//! The output suite on a real Sonos speaker. It makes sound for about twenty seconds, so it runs only by hand:
//!
//! ```text
//! JUKELET_SONOS_ROOM=salon JUKELET_SONOS_STREAM=http://radio.example/stream.mp3 \
//!     cargo test -p jukelet-plugin-sonos --test speaker -- --ignored --nocapture
//! ```
//!
//! `JUKELET_SONOS_HOST` names the speaker's address for a network where a search does not find it. The suite plays
//! the stream twice on the room's speaker and stops it; the speaker is left stopped.

use jukelet_plugin_api::output::{Device, Output};
use jukelet_plugin_api::types::{Encoding, HttpStream, PlayableForm};
use jukelet_plugin_sonos::Sonos;
use jukelet_sdk::{Recorder, Reported, output};
use std::time::{Duration, Instant};

struct Real {
    plugin: Sonos,
    host: Recorder,
    room: String,
    stream: String,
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

    /// Taking the speaker over needs a person with the Sonos app; the plugin's tests take over a speaker of their own.
    fn take_over(&mut self, _: &Device) -> bool {
        false
    }
}

#[test]
#[ignore = "makes sound on a real speaker; run by hand as the module says"]
fn a_real_speaker_passes_the_output_suite() {
    let room = std::env::var("JUKELET_SONOS_ROOM").expect("JUKELET_SONOS_ROOM names the room");
    let stream =
        std::env::var("JUKELET_SONOS_STREAM").expect("JUKELET_SONOS_STREAM is a plain HTTP stream");
    let hosts = std::env::var("JUKELET_SONOS_HOST").into_iter().collect();
    let host = Recorder::new();
    let mut real = Real {
        plugin: Sonos::new(hosts, Box::new(host.clone())),
        host,
        room,
        stream,
    };
    // The first search takes a moment.
    real.wait(Duration::from_secs(4));
    let found = real.plugin.devices().unwrap();
    assert!(
        found.iter().any(|device| device.id == real.room),
        "the room is found among {found:?}"
    );
    output::check(&mut OneRoom(real));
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
