//! The application API on a node (ADR 0007): what a client can ask and do, without a transport.

mod common;

use common::*;
use jukelet_api::error::ErrorKind;
use jukelet_api::playback::{Now, NowPlaying, Playing, State};
use jukelet_api::stream::Event;
use jukelet_api::surface::{Gesture, Live, Press, Screen, Shown};
use jukelet_domain::id::ConfigKey;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn press(number: u32) -> Press {
    Press {
        surface: key("deck"),
        key: number,
        gesture: Gesture::Press,
    }
}

fn screen(home: &Household) -> Shown {
    home.node
        .screen(&Screen {
            surface: key("deck"),
        })
        .expect("the deck shows a screen")
}

fn playing(home: &Household) -> Playing {
    home.node
        .now_playing(&NowPlaying {
            output: key("browser/tab"),
        })
        .expect("the output is attached")
}

fn now(external: &str, title: &str, state: State) -> Option<Now> {
    Some(Now {
        item: item(external),
        title: title.into(),
        state,
    })
}

/// The PNG file as size and pixels.
fn decode(file: &[u8]) -> (u32, u32, Vec<u8>) {
    let mut reader = png::Decoder::new(std::io::Cursor::new(file))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!(
        (info.color_type, info.bit_depth),
        (png::ColorType::Rgb, png::BitDepth::Eight)
    );
    pixels.truncate(info.buffer_size());
    (info.width, info.height, pixels)
}

#[test]
fn a_client_reads_the_screen_of_a_surface() {
    let home = household(HOUSEHOLD);
    let shown = screen(&home);
    assert_eq!(
        (shown.rows, shown.columns, shown.page, shown.pages),
        (2, 3, 0, 1)
    );
    assert_eq!(shown.keys.len(), 6);

    let labels: Vec<&str> = shown.keys.iter().map(|key| key.label.as_str()).collect();
    assert_eq!(
        labels,
        ["Wielki pożar", "Radio", "Kind of Blue", "Zaginiona", "", ""]
    );
    assert!(shown.keys.iter().all(|key| key.live == Live::Idle));
    assert_eq!(shown.keys[0].text, "Wielki pożar");
    assert_eq!(shown.keys[4].text, "", "an empty key has nothing to say");

    // Two keys that look the same share an image; keys that differ do not.
    assert_eq!(shown.keys[4].tile, shown.keys[5].tile);
    assert_ne!(shown.keys[0].tile, shown.keys[1].tile);
    assert!(
        shown
            .keys
            .iter()
            .all(|key| key.tile.len() == 32 && key.tile.chars().all(|c| c.is_ascii_hexdigit()))
    );
}

#[test]
fn a_tile_image_is_the_png_of_what_the_device_got() {
    let home = household(HOUSEHOLD);
    let shown = screen(&home);
    let file = home
        .node
        .tile(&shown.keys[0].tile)
        .expect("the image of a shown tile exists");
    assert_eq!(&file[..8], b"\x89PNG\r\n\x1a\n");
    let on_device = home.key(0, 0).unwrap();
    assert_eq!(
        decode(&file),
        (72, 72, on_device.rgb),
        "the browser shows the pixels the device shows"
    );

    assert_eq!(home.node.tile("00000000000000000000000000000000"), None);
    assert_eq!(
        home.node.tile("../../etc/passwd"),
        None,
        "a hash is looked up, never used as a path"
    );
}

#[test]
fn a_press_through_the_api_is_a_press_on_the_device() {
    let mut home = household(HOUSEHOLD);
    home.node.take_changes();
    assert_eq!(playing(&home).now, None);

    assert_eq!(home.node.press(&press(1)), Ok(()));
    assert_eq!(
        home.key(0, 1),
        drawn(None, "Radio", Live::Starting.into_domain()),
        "the device shows it too"
    );
    let shown = screen(&home);
    assert_eq!(
        (shown.keys[1].live, shown.keys[1].text.as_str()),
        (Live::Starting, "Radio, starting")
    );
    assert_eq!(playing(&home).now, now("trojka", "Trójka", State::Starting));

    // The stream is told both: the screen and the playback, each with its new state in full.
    let changes = home.node.take_changes();
    assert_eq!(
        changes,
        [
            Event::PlaybackChanged {
                playing: playing(&home)
            },
            Event::SurfaceChanged {
                surface: key("deck"),
                screen: shown
            },
        ]
    );

    home.tick();
    assert_eq!(
        home.node.take_changes(),
        [],
        "transitioning is still starting: nothing changed for a client"
    );
    home.tick();
    assert_eq!(playing(&home).now, now("trojka", "Trójka", State::Playing));
    assert_eq!(screen(&home).keys[1].text, "Radio, playing");
    assert_eq!(home.node.take_changes().len(), 2);

    home.output.borrow_mut().finish("tab").unwrap();
    home.node.pump();
    assert_eq!(playing(&home).now, None);
    let changes = home.node.take_changes();
    assert!(
        matches!(&changes[0], Event::PlaybackChanged { playing } if playing.now.is_none()),
        "the end of playback is a change: {changes:?}"
    );
}

#[test]
fn a_refusal_shows_on_the_screen_and_changes_no_playback() {
    let mut home = household(HOUSEHOLD);
    home.node.take_changes();
    assert_eq!(
        home.node.press(&press(2)),
        Ok(()),
        "the press was taken; the refusal is what it led to"
    );
    let shown = screen(&home);
    assert_eq!(
        (shown.keys[2].live, shown.keys[2].text.as_str()),
        (Live::Refused, "Kind of Blue, cannot be played")
    );
    assert_eq!(playing(&home).now, None);
    let changes = home.node.take_changes();
    assert!(
        matches!(&changes[..], [Event::SurfaceChanged { .. }]),
        "{changes:?}"
    );
}

#[test]
fn what_does_not_exist_is_an_error_with_a_kind() {
    let mut home = household(HOUSEHOLD);

    let error = home
        .node
        .press(&Press {
            surface: key("kitchen"),
            ..press(0)
        })
        .unwrap_err();
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Unavailable, Some("no-such-surface"))
    );
    assert_eq!(error.message, "there is no surface 'kitchen'");
    assert!(
        home.node
            .screen(&Screen {
                surface: key("kitchen")
            })
            .is_err()
    );

    let error = home.node.press(&press(6)).unwrap_err();
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Validation, Some("no-such-key"))
    );
    assert_eq!(
        error.message,
        "the surface 'deck' has 6 keys; there is no key 6"
    );

    let error = home
        .node
        .now_playing(&NowPlaying {
            output: key("browser/kitchen"),
        })
        .unwrap_err();
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Unavailable, Some("no-such-output"))
    );
}

#[test]
fn paging_shows_in_the_screen() {
    // Seven placements on a deck of six keys: two pages.
    let more = (5..=7)
        .map(|n| format!("      extra-{n}: {{ order: {n}0, label: \"Extra {n}\" }}\n"))
        .collect::<String>();
    let mut home = household(&format!("{HOUSEHOLD}{more}"));
    let first = screen(&home);
    assert_eq!((first.page, first.pages), (0, 2));
    assert_eq!(first.keys[5].text, "▶", "a paging key has no words yet");

    home.node.press(&press(5)).unwrap();
    let second = screen(&home);
    assert_eq!((second.page, second.pages), (1, 2));
    assert_eq!(second.keys[0].label, "Extra 5");
}
