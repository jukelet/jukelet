//! The application API on a node (ADR 0007): the operations of `jukelet-api`, without a transport.
//!
//! The HTTP and WebSocket server in front of these is a thin layer; everything a client can ask or do is here
//! and is tested here.

use super::Node;
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::playback::{Now, NowPlaying, Playing, State};
use jukelet_api::stream;
use jukelet_api::surface::{Key, Live, Press, Screen, Shown};
use jukelet_core::{Event, Input, SurfaceId, Transport};
use jukelet_domain::id::ConfigKey;
use jukelet_domain::tile::{Icon, Live as TileLive, Tile};
use jukelet_plugin_api::surface::{Image, KeyGrid};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

impl Node {
    /// `surface.press`: a key of a surface was pressed, as if on the device. What it leads to shows on the
    /// surface and in [`take_changes`](Self::take_changes).
    pub fn press(&mut self, press: &Press) -> Result<(), Error> {
        let (surface, keys) = self.surface(&press.surface)?;
        let count = u32::from(keys.rows) * u32::from(keys.columns);
        if press.key >= count {
            return Err(Error {
                kind: ErrorKind::Validation,
                message: format!(
                    "the surface '{}' has {count} keys; there is no key {}",
                    press.surface, press.key
                ),
                reason: Some("no-such-key".into()),
            });
        }
        self.step(Input::KeyPressed {
            surface,
            key: press.key as usize,
        });
        self.pump();
        Ok(())
    }

    /// `surface.screen`: what a surface shows now.
    pub fn screen(&self, query: &Screen) -> Result<Shown, Error> {
        let (surface, _) = self.surface(&query.surface)?;
        self.screens.get(&surface).cloned().ok_or_else(|| Error {
            kind: ErrorKind::Unavailable,
            message: format!("the surface '{}' shows nothing yet", query.surface),
            reason: None,
        })
    }

    /// `playback.now-playing`: what Jukelet plays on an output.
    pub fn now_playing(&self, query: &NowPlaying) -> Result<Playing, Error> {
        match self.playing.get(&query.output) {
            Some(now) => Ok(Playing {
                output: query.output.clone(),
                now: now.clone(),
            }),
            None => Err(Error {
                kind: ErrorKind::Unavailable,
                message: format!("there is no output '{}'", query.output),
                reason: Some("no-such-output".into()),
            }),
        }
    }

    /// The image of a tile as a PNG file, by the hash a screen names it with. An image never changes, so a
    /// client may keep it for ever.
    pub fn tile(&self, hash: &str) -> Option<Vec<u8>> {
        let image = self.images.get(hash)?;
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, image.width.into(), image.height.into());
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&image.rgb).ok()?;
        writer.finish().ok()?;
        Some(file)
    }

    /// The local file that is served under a name, if the node handed that name to an output.
    pub fn media(&self, name: &str) -> Option<&Path> {
        self.media.get(name).map(PathBuf::as_path)
    }

    /// What changed since the last call, for the event stream: each change carries the new state in full.
    pub fn take_changes(&mut self) -> Vec<stream::Event> {
        std::mem::take(&mut self.changes)
    }

    /// The surface a client names. A surface is named by the identifier its plugin reports.
    fn surface(&self, name: &ConfigKey) -> Result<(SurfaceId, KeyGrid), Error> {
        let name = name.to_string();
        self.surfaces
            .iter()
            .find_map(|instance| instance.devices.get(&name).copied())
            .ok_or_else(|| Error {
                kind: ErrorKind::Unavailable,
                message: format!("there is no surface '{name}'"),
                reason: Some("no-such-surface".into()),
            })
    }

    /// Keeps what the API says about playback in step with the core's events.
    pub(super) fn follow(&mut self, event: &Event) {
        let (output, now) = match event {
            Event::OutputAttached { output } => (output, Some(None)),
            Event::OutputDetached { output } => (output, None),
            Event::PlayRequested { output, item, .. } => {
                (output, Some(self.now(*item, State::Starting)))
            }
            Event::PlaybackChanged {
                output,
                item,
                state,
            } => {
                let now = match state {
                    Transport::Transitioning => self.now(*item, State::Starting),
                    Transport::Playing => self.now(*item, State::Playing),
                    Transport::Paused => self.now(*item, State::Paused),
                    Transport::Stopped => None,
                };
                (output, Some(now))
            }
            _ => return,
        };
        let before = self.playing.get(output).cloned();
        match &now {
            Some(now) => drop(self.playing.insert(output.clone(), now.clone())),
            None => drop(self.playing.remove(output)),
        }
        // An output that is gone plays nothing; clients that follow it are told so once.
        let now = now.flatten();
        if before != Some(now.clone()) && (before.is_some() || now.is_some()) {
            self.changes.push(stream::Event::PlaybackChanged {
                playing: Playing {
                    output: output.clone(),
                    now,
                },
            });
        }
    }

    fn now(&self, item: jukelet_domain::id::ItemId, state: State) -> Option<Now> {
        let title = self.titles.get(&item).cloned().unwrap_or_default();
        Some(Now { item, title, state })
    }
}

/// The name a local file is served under: a hash of its path, so that the address says nothing about the
/// node's folders and cannot be guessed, with the file's extension, which some players go by.
pub(super) fn media_name(path: &str) -> String {
    let hash: String = Sha256::digest(path.as_bytes())[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let extension = Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str());
    match extension {
        Some(extension) if extension.chars().all(|c| c.is_ascii_alphanumeric()) => {
            format!("{hash}.{}", extension.to_lowercase())
        }
        _ => hash,
    }
}

/// The name of an image: the first half of the SHA-256 of its size and pixels, in hexadecimal.
pub(super) fn hash(image: &Image) -> String {
    let mut hash = Sha256::new();
    hash.update(image.width.to_be_bytes());
    hash.update(image.height.to_be_bytes());
    hash.update(&image.rgb);
    hash.finalize()[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A key of a screen as the API describes it.
pub(super) fn key(tile: &Tile, hash: String) -> Key {
    let live = Live::from(tile.live);
    // The tile in words. A tile with an icon only has no words yet; the emoji stands in until tiles carry a
    // name for assistive technology.
    let name = match (&tile.label, &tile.icon) {
        (label, _) if !label.is_empty() => label.clone(),
        (_, Some(Icon::Emoji(emoji))) => emoji.clone(),
        _ => String::new(),
    };
    let state = match tile.live {
        TileLive::Idle => "",
        TileLive::Starting => "starting",
        TileLive::Playing => "playing",
        TileLive::Paused => "paused",
        TileLive::Refused => "cannot be played",
    };
    let text = match (name.is_empty(), state.is_empty()) {
        (_, true) => name,
        (true, false) => state.into(),
        (false, false) => format!("{name}, {state}"),
    };
    Key {
        tile: hash,
        label: tile.label.clone(),
        live,
        text,
    }
}
