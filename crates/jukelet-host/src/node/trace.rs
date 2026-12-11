//! The lines of the node's log that follow a press (NF-OBS-2), each one step of it: the gesture and what its key
//! stood for, what the core decided, what the output was handed and what it answered, and what the output said
//! afterwards. A request is named by its number, which the output's reports carry, so that the lines of one press can
//! be followed among those of others. Addresses are shown through [`jukelet_plugin_api::log::address`].

use jukelet_core::{Gesture, KeyAct, Taken};
use jukelet_domain::id::ItemId;
use jukelet_plugin_api::log::address;
use jukelet_plugin_api::output::Transport;
use jukelet_plugin_api::types::PlayableForm;
use std::collections::BTreeMap;

/// A key of a PIN's screen as the log names it: by its surface only, since its place on the pad tells its digit.
pub(super) fn pin_key(surface: &str) -> String {
    format!("a key of a PIN's screen of the surface '{surface}'")
}

/// A key as the log names it: its number on its surface, its row and column counted from 1, and the surface.
pub(super) fn key(surface: &str, key: usize, columns: Option<u8>) -> String {
    match columns.filter(|columns| *columns > 0).map(usize::from) {
        Some(columns) => format!(
            "key {key} (row {}, column {}) of the surface '{surface}'",
            key / columns + 1,
            key % columns + 1
        ),
        None => format!("key {key} of the surface '{surface}'"),
    }
}

/// The line of a gesture: what it was, what the key did for it, and what the key showed.
pub(super) fn act(act: &KeyAct, key: &str, titles: &BTreeMap<ItemId, String>) -> String {
    let gesture = gesture(act.gesture);
    let taken = match act.taken {
        Taken::As(taken) if taken == act.gesture => String::new(),
        Taken::As(taken) => format!(", taken as a {}", self::gesture(taken)),
        Taken::Menu => ", which opens the menu of its item".into(),
        Taken::Name => ", which says the key's name".into(),
        Taken::Nothing => ", which does nothing here".into(),
        Taken::Notice => ", which leaves the notice there".into(),
        Taken::Dropped => {
            return format!(
                "{gesture} on {key} did nothing: the surface showed something else by then than when the key went \
                 down"
            );
        }
    };
    if act.pin {
        return format!("{gesture} on {key}{taken}: a digit of a PIN or another key of its screen");
    }
    let label = act.label.as_deref().map(|label| label.replace('\n', " "));
    let item = act.item.map(|item| match titles.get(&item) {
        Some(title) if label.as_deref() != Some(title.as_str()) => format!("'{title}' ({item})"),
        _ => format!("({item})"),
    });
    let showed = match (label, item) {
        (Some(label), Some(item)) => format!("'{label}' {item}"),
        (Some(label), None) => format!("'{label}'"),
        (None, Some(item)) => item,
        (None, None) => "nothing".into(),
    };
    format!("{gesture} on {key}{taken}; it showed {showed}")
}

fn gesture(gesture: Gesture) -> &'static str {
    match gesture {
        Gesture::Press => "press",
        Gesture::LongPress => "long press",
        Gesture::DoublePress => "double press",
    }
}

/// A position in an item, as minutes, seconds and milliseconds: `1:23.456`.
pub(super) fn position(ms: u64) -> String {
    format!("{}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000)
}

/// Where a request starts: from the beginning, or from a position.
pub(super) fn from(start_ms: u64) -> String {
    match start_ms {
        0 => "from the beginning".into(),
        start_ms => format!("from {}", position(start_ms)),
    }
}

/// How far a position may be ahead of the last one and the time that passed since before the log says that it
/// jumped: a position is said in whole seconds by some outputs, and reported once in a while.
pub(super) const JUMP_MS: u64 = 2_000;

/// A state of a transport, as the core has it.
pub(super) fn state(state: jukelet_core::Transport) -> &'static str {
    match state {
        jukelet_core::Transport::Transitioning => "transitioning",
        jukelet_core::Transport::Playing => "playing",
        jukelet_core::Transport::Paused => "paused",
        jukelet_core::Transport::Stopped => "stopped",
    }
}

/// A state of an output's transport, as the contract names it.
pub(super) fn transport(state: Transport) -> &'static str {
    match state {
        Transport::Transitioning => "transitioning",
        Transport::Playing => "playing",
        Transport::Paused => "paused",
        Transport::Stopped => "stopped",
    }
}

/// What an output is handed: the address of a stream, without what grants access to it, or the kind of form.
pub(super) fn form(form: &PlayableForm) -> String {
    match form {
        PlayableForm::HttpStream(stream) => {
            let encoding = &stream.encoding;
            let said: Vec<&str> = [encoding.container.as_deref(), encoding.codec.as_deref()]
                .into_iter()
                .flatten()
                .chain(stream.live.then_some("live"))
                .collect();
            let said = match said.is_empty() {
                true => String::new(),
                false => format!(" ({})", said.join(", ")),
            };
            format!("the stream {}{said}", address(&stream.url))
        }
        PlayableForm::LocalFile(file) => format!("the local file {}", file.path),
        PlayableForm::ServiceUri(uri) => format!("the {} item {}", uri.service, address(&uri.uri)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jukelet_core::SurfaceId;

    fn act(taken: Taken, pin: bool) -> KeyAct {
        KeyAct {
            surface: SurfaceId(1),
            key: 4,
            gesture: Gesture::Press,
            taken,
            label: None,
            item: None,
            pin,
        }
    }

    #[test]
    fn a_dropped_press_and_a_key_of_a_pin_say_what_they_may() {
        let titles = BTreeMap::new();
        assert_eq!(
            super::act(
                &act(Taken::Dropped, false),
                &key("deck", 4, Some(3)),
                &titles
            ),
            "press on key 4 (row 2, column 2) of the surface 'deck' did nothing: the surface showed something \
             else by then than when the key went down"
        );
        assert_eq!(
            super::act(
                &act(Taken::As(Gesture::Press), true),
                &pin_key("deck"),
                &titles
            ),
            "press on a key of a PIN's screen of the surface 'deck': a digit of a PIN or another key of its screen"
        );
    }
}
