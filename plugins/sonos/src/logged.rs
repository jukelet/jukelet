//! What the worker tells the speakers and what it learns by asking them, for the detailed level of the node's log
//! (NF-OBS-2): each command with its address shown without what grants access to it, its answer and how long it took;
//! and each change in what asking a speaker returns, not every answer: its transport's state, the URI it was handed
//! (`CurrentURI`), the URI of the track it plays (`TrackURI`), and a position (`RelTime`) that went back, as when the
//! speaker starts a stream again from its beginning.
//!
//! A line names the speaker by the word of its device, as the node's lines name the output's device, and by its
//! address. The worker hands its lines over only between its rounds, and a speaker that does not answer holds a round
//! for seconds, so a line is written later than what it says happened: it says the local time of day when a command
//! was sent and when its answer came, or when the answer that showed a change came.
//!
//! Until the level is switched on, the network is passed through and nothing is written or kept.

use crate::events::{Granted, Service};
use crate::http::Failed;
use crate::speaker::{Description, PositionInfo};
use crate::topology::Member;
use crate::worker::{Found, Network};
use jukelet_plugin_api::log::{address, text};
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

/// The worker's network, with what it was told and what it answered written down while the level is on.
pub struct Logged {
    inner: Arc<dyn Network>,
    /// Whether the detailed level is on, as the plugin was told.
    on: Arc<AtomicBool>,
    lines: Mutex<Vec<String>>,
    seen: Mutex<BTreeMap<String, Seen>>,
    /// The words of the devices whose transport, or whose own volume, is at each address.
    names: Mutex<BTreeMap<String, String>>,
}

/// What asking a speaker last returned.
#[derive(Default)]
struct Seen {
    state: Option<Result<String, String>>,
    uri: Option<Result<String, String>>,
    track: Option<Result<Option<String>, String>>,
    elapsed: Option<u64>,
}

/// The local time of day to the millisecond when what a line tells of happened. The line's stamp, written at that time
/// or later, has the date: that time's, or the day after for what happened just before midnight.
fn now() -> String {
    let time = jiff::ZonedDateTime::now().time();
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        time.hour(),
        time.minute(),
        time.second(),
        time.millisecond()
    )
}

impl Logged {
    pub fn new(inner: Arc<dyn Network>, on: Arc<AtomicBool>) -> Self {
        Self {
            inner,
            on,
            lines: Mutex::default(),
            seen: Mutex::default(),
            names: Mutex::default(),
        }
    }

    fn on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    /// Learns which devices are at which address: the coordinator of a group has the transport of each of its
    /// speakers, and every speaker its own volume.
    pub fn name(&self, speakers: &BTreeMap<String, Found>) {
        let mut words: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
        for (device, found) in speakers {
            for host in [&found.coordinator, &found.host] {
                words.entry(host.clone()).or_default().insert(device);
            }
        }
        *self.names.lock().unwrap_or_else(PoisonError::into_inner) = (words.into_iter())
            .map(|(host, devices)| {
                let devices: Vec<String> =
                    devices.iter().map(|device| format!("'{device}'")).collect();
                (host, devices.join(", "))
            })
            .collect();
    }

    /// The lines written since the last call, in their order.
    pub fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.lines.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Writes a line about the speaker at `host`.
    fn say(&self, host: &str, line: String) {
        let names = self.names.lock().unwrap_or_else(PoisonError::into_inner);
        let speaker = match names.get(host) {
            Some(devices) => format!("Sonos {devices} at {host}"),
            None => format!("Sonos at {host}"),
        };
        drop(names);
        (self.lines.lock().unwrap_or_else(PoisonError::into_inner))
            .push(format!("{speaker}: {line}"));
    }

    /// Sends a command and says what came of it.
    fn told<T>(
        &self,
        host: &str,
        what: impl FnOnce() -> String,
        send: impl FnOnce() -> Result<T, Failed>,
    ) -> Result<T, Failed> {
        if !self.on() {
            return send();
        }
        let (sent, began) = (now(), Instant::now());
        let answer = send();
        let ms = began.elapsed().as_millis();
        let line = match &answer {
            Ok(_) => format!("{}: sent {sent}, done {} ({ms} ms)", what(), now()),
            Err(failed) => format!(
                "{}: sent {sent}, failed {} ({ms} ms): {}",
                what(),
                now(),
                text(&failed.reason)
            ),
        };
        self.say(host, line);
        answer
    }

    /// Says what a speaker answered when it differs from what it answered before.
    fn changed<T: PartialEq>(
        &self,
        host: &str,
        field: impl FnOnce(&mut Seen) -> &mut Option<Result<T, String>>,
        now: Result<T, String>,
        said: impl FnOnce(&Result<T, String>) -> String,
    ) {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let before = field(seen.entry(host.to_owned()).or_default());
        if before.as_ref() != Some(&now) {
            let line = format!("{} (answered {})", said(&now), self::now());
            *before = Some(now);
            drop(seen);
            self.say(host, line);
        }
    }
}

/// A position as the speaker says it, to the second.
fn position(ms: u64) -> String {
    let seconds = ms / 1000;
    format!(
        "{}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

impl Network for Logged {
    fn search(&self) -> Result<BTreeSet<String>, String> {
        self.inner.search()
    }
    fn describe(&self, host: &str) -> Result<Description, Failed> {
        self.inner.describe(host)
    }
    fn play_uri(&self, host: &str, uri: &str, metadata: &str) -> Result<(), Failed> {
        let what = || format!("SetAVTransportURI {}, then Play", address(uri));
        self.told(host, what, || self.inner.play_uri(host, uri, metadata))
    }
    fn empty_queue(&self, host: &str) -> Result<(), Failed> {
        let what = || "RemoveAllTracksFromQueue".to_owned();
        self.told(host, what, || self.inner.empty_queue(host))
    }
    fn enqueue(&self, host: &str, uri: &str, metadata: &str) -> Result<(), Failed> {
        let what = || format!("AddURIToQueue {}", address(uri));
        self.told(host, what, || self.inner.enqueue(host, uri, metadata))
    }
    fn point_at_queue(&self, host: &str, udn: &str) -> Result<(), Failed> {
        let what = || format!("SetAVTransportURI to the queue of {udn}");
        self.told(host, what, || self.inner.point_at_queue(host, udn))
    }
    fn set_play_mode(&self, host: &str, mode: &str) -> Result<(), Failed> {
        let what = || format!("SetPlayMode {mode}");
        self.told(host, what, || self.inner.set_play_mode(host, mode))
    }
    fn spotify_type(&self, host: &str) -> Result<Option<u32>, Failed> {
        self.inner.spotify_type(host)
    }
    fn stop(&self, host: &str) -> Result<(), Failed> {
        self.told(host, || "Stop".to_owned(), || self.inner.stop(host))
    }
    fn pause(&self, host: &str) -> Result<(), Failed> {
        self.told(host, || "Pause".to_owned(), || self.inner.pause(host))
    }
    fn resume(&self, host: &str) -> Result<(), Failed> {
        self.told(host, || "Play".to_owned(), || self.inner.resume(host))
    }
    fn seek(&self, host: &str, ms: u64) -> Result<(), Failed> {
        let what = || format!("Seek to {}", position(ms));
        self.told(host, what, || self.inner.seek(host, ms))
    }
    fn transport_state(&self, host: &str) -> Result<String, Failed> {
        let answer = self.inner.transport_state(host);
        if self.on() {
            let now = answer.clone().map_err(|failed| failed.reason);
            self.changed(
                host,
                |seen| &mut seen.state,
                now,
                |now| match now {
                    Ok(state) => format!("GetTransportInfo says {state}"),
                    Err(reason) => format!("GetTransportInfo failed: {}", text(reason)),
                },
            );
        }
        answer
    }
    fn current_uri(&self, host: &str) -> Result<String, Failed> {
        let answer = self.inner.current_uri(host);
        if self.on() {
            let now = answer.clone().map_err(|failed| failed.reason);
            self.changed(
                host,
                |seen| &mut seen.uri,
                now,
                |now| match now {
                    Ok(uri) if uri.is_empty() => "GetMediaInfo says no CurrentURI".to_owned(),
                    Ok(uri) => format!("GetMediaInfo says CurrentURI {}", address(uri)),
                    Err(reason) => format!("GetMediaInfo failed: {}", text(reason)),
                },
            );
        }
        answer
    }
    fn position_info(&self, host: &str) -> Result<PositionInfo, Failed> {
        let answer = self.inner.position_info(host);
        if !self.on() {
            return answer;
        }
        let track = (answer.as_ref())
            .map(|info| info.track_uri.clone())
            .map_err(|failed| failed.reason.clone());
        self.changed(
            host,
            |seen| &mut seen.track,
            track,
            |now| match now {
                Ok(Some(track)) => format!("GetPositionInfo says TrackURI {}", address(track)),
                Ok(None) => "GetPositionInfo says no TrackURI".to_owned(),
                Err(reason) => format!("GetPositionInfo failed: {}", text(reason)),
            },
        );
        if let Some(elapsed) = answer.as_ref().ok().and_then(|info| info.elapsed_ms) {
            let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
            let before = seen
                .entry(host.to_owned())
                .or_default()
                .elapsed
                .replace(elapsed);
            drop(seen);
            let at = now();
            match before {
                None => self.say(
                    host,
                    format!(
                        "GetPositionInfo says RelTime {} (answered {at})",
                        position(elapsed)
                    ),
                ),
                Some(before) if elapsed < before => self.say(
                    host,
                    format!(
                        "GetPositionInfo says RelTime {}, back from {} (answered {at})",
                        position(elapsed),
                        position(before)
                    ),
                ),
                Some(_) => {}
            }
        }
        answer
    }
    fn topology(&self, host: &str) -> Result<Vec<Member>, Failed> {
        self.inner.topology(host)
    }
    fn volume(&self, host: &str) -> Result<u8, Failed> {
        self.inner.volume(host)
    }
    fn set_volume(&self, host: &str, percent: u8) -> Result<(), Failed> {
        let what = || format!("SetVolume {percent}");
        self.told(host, what, || self.inner.set_volume(host, percent))
    }
    fn subscribe(
        &self,
        host: &str,
        service: Service,
        callback: &str,
        sid: Option<&str>,
    ) -> Result<Granted, Failed> {
        self.inner.subscribe(host, service, callback, sid)
    }
    fn unsubscribe(&self, host: &str, service: Service, sid: &str) {
        self.inner.unsubscribe(host, service, sid);
    }
    fn own_address(&self, host: &str) -> Option<IpAddr> {
        self.inner.own_address(host)
    }
}

#[cfg(test)]
mod tests {
    use super::position;

    #[test]
    fn a_position_is_said_as_the_speaker_says_it() {
        assert_eq!(position(0), "0:00:00");
        assert_eq!(position(83_456), "0:01:23");
        assert_eq!(position(3_723_000), "1:02:03");
    }
}
