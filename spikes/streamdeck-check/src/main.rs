//! Hardware check 2 of ADR 0002.
//!
//! Uploads full screens of key images to a real Stream Deck, measures the time
//! against the 300 ms screen-transition budget, then prints key presses.
//!
//! Usage: streamdeck-check [screens] [listen-seconds]

use std::time::{Duration, Instant};

use elgato_streamdeck::{StreamDeck, StreamDeckInput};
use image::{DynamicImage, Rgb, RgbImage};

const BUDGET: Duration = Duration::from_millis(300);

/// A key image that differs per key and per screen, with enough detail that
/// the JPEG is not trivially small: a gradient, a diagonal pattern and the
/// key index drawn as a row of blocks.
fn key_image(size: u32, key: u8, screen: u32) -> DynamicImage {
    let hue = (u32::from(key) * 37 + screen * 61) % 256;
    let image = RgbImage::from_fn(size, size, |x, y| {
        let stripe = if (x + y + screen * 7) % 16 < 8 { 40 } else { 0 };
        let block = x / (size / 8).max(1);
        let lit = y > size * 3 / 4 && block < u32::from(key % 8) + 1;
        if lit {
            Rgb([255, 255, 255])
        } else {
            Rgb([
                ((hue + x * 2) % 256) as u8,
                ((255 - hue + y * 2) % 256) as u8,
                ((hue / 2 + stripe) % 256) as u8,
            ])
        }
    });
    DynamicImage::ImageRgb8(image)
}

fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let screens: u32 = args.next().map_or(Ok(20), |a| a.parse())?;
    let listen = Duration::from_secs(args.next().map_or(Ok(20), |a| a.parse())?);

    let hid = elgato_streamdeck::new_hidapi()?;
    let devices = elgato_streamdeck::list_devices(&hid);
    let Some((kind, serial)) = devices.first() else {
        return Err("no Stream Deck found".into());
    };
    let deck = StreamDeck::connect(&hid, *kind, serial)?;
    let keys = kind.key_count();
    let (width, height) = kind.key_image_format().size;
    println!("device: {kind:?}, serial {serial}, firmware {}", deck.firmware_version()?);
    println!("keys: {keys}, key image: {width}x{height}, format {:?}", kind.key_image_format().mode);

    let mut totals = Vec::new();
    for screen in 0..screens {
        let images: Vec<DynamicImage> = (0..keys).map(|key| key_image(width as u32, key, screen)).collect();

        let started = Instant::now();
        for (key, image) in images.into_iter().enumerate() {
            // Converts to the device format (JPEG, rotation and flip per model) and queues it.
            deck.set_button_image(key as u8, image)?;
        }
        let encoded = started.elapsed();
        deck.flush()?;
        let total = started.elapsed();
        println!(
            "screen {screen:>2}: encode {:>6.1} ms, write {:>6.1} ms, total {:>6.1} ms",
            millis(encoded),
            millis(total - encoded),
            millis(total)
        );
        totals.push(total);
    }

    totals.sort();
    if let (Some(min), Some(max)) = (totals.first(), totals.last()) {
        let median = totals[totals.len() / 2];
        println!(
            "full screen of {keys} keys over {} runs: min {:.1} ms, median {:.1} ms, max {:.1} ms; budget {} ms: {}",
            totals.len(),
            millis(*min),
            millis(median),
            millis(*max),
            BUDGET.as_millis(),
            if *max <= BUDGET { "within" } else if median <= BUDGET { "median within, maximum over" } else { "over" }
        );
    }

    println!("listening for key presses for {} s", listen.as_secs());
    let started = Instant::now();
    let mut previous: Vec<bool> = Vec::new();
    let mut events = 0;
    while started.elapsed() < listen {
        if let StreamDeckInput::ButtonStateChange(state) = deck.read_input(Some(Duration::from_millis(100)))? {
            for (key, pressed) in state.iter().enumerate() {
                let was = previous.get(key).copied().unwrap_or(false);
                if *pressed != was {
                    events += 1;
                    println!(
                        "key {key} {} at {:.2} s",
                        if *pressed { "pressed" } else { "released" },
                        started.elapsed().as_secs_f64()
                    );
                }
            }
            previous = state;
        }
    }
    println!("key events received: {events}");

    deck.clear_all_button_images()?;
    deck.flush()?;
    Ok(())
}
