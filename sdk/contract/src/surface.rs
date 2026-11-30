//! The contract suite for control surfaces.

use crate::{NO_SUCH_DEVICE, Reported};
use jukelet_plugin_api::surface::{Device, Image, Surface};
use jukelet_plugin_api::types::Error;
use std::collections::BTreeSet;

/// A surface under test, with what a suite needs around it.
pub trait Harness {
    fn surface(&mut self) -> &mut dyn Surface;

    /// What the surface reported to the host since the last call.
    fn reported(&mut self) -> Vec<Reported>;

    /// Presses and releases a key, if the harness can: a simulator can, a test with a real device needs a
    /// person or a robot and returns `false`.
    fn press(&mut self, device: &Device, row: u8, column: u8) -> bool;
}

/// Takes a surface through its contract. The suite draws on every key of every device and changes its
/// brightness, which it leaves at 100; a harness with a real device puts back what the device showed.
///
/// What a surface must do:
///
/// - List devices with distinct identifiers, the same way twice, each with at least one key and a key image
///   of at least one pixel.
/// - Take an image of the declared size for every key.
/// - Refuse an image of another size, and a key outside the grid, with `not-supported`.
/// - Clear on request.
/// - Take every brightness from 0 to 100, or answer `not-supported` to each of them.
/// - Report a press as `key-down` and then `key-up` for that key.
/// - Answer `device-gone` for a device it does not have.
pub fn check(harness: &mut dyn Harness) {
    let devices = harness.surface().devices().expect("devices succeeds");
    assert_eq!(
        harness.surface().devices().as_ref(),
        Ok(&devices),
        "devices is stable"
    );
    let identifiers: BTreeSet<&str> = devices.iter().map(|device| device.id.as_str()).collect();
    assert_eq!(
        identifiers.len(),
        devices.len(),
        "two devices have the same identifier"
    );
    harness.reported();

    for device in &devices {
        let (id, keys) = (&device.id, device.keys);
        assert!(keys.rows > 0 && keys.columns > 0, "'{id}' has no keys");
        assert!(
            keys.image_width > 0 && keys.image_height > 0,
            "'{id}' has keys without pixels"
        );

        let image = |width: u16, height: u16| Image {
            width,
            height,
            rgb: vec![0x40; usize::from(width) * usize::from(height) * 3],
        };
        let fitting = image(keys.image_width, keys.image_height);
        for row in 0..keys.rows {
            for column in 0..keys.columns {
                assert_eq!(
                    harness
                        .surface()
                        .set_key_image(id.clone(), row, column, fitting.clone()),
                    Ok(()),
                    "'{id}' takes an image for key {row}, {column}"
                );
            }
        }
        let unsupported = Err(Error::NotSupported);
        assert_eq!(
            harness
                .surface()
                .set_key_image(id.clone(), keys.rows, 0, fitting.clone()),
            unsupported,
            "'{id}' has no row {}",
            keys.rows
        );
        assert_eq!(
            harness
                .surface()
                .set_key_image(id.clone(), 0, keys.columns, fitting.clone()),
            unsupported,
            "'{id}' has no column {}",
            keys.columns
        );
        let wider = image(keys.image_width + 1, keys.image_height);
        assert_eq!(
            harness.surface().set_key_image(id.clone(), 0, 0, wider),
            unsupported,
            "'{id}' takes images of its own size only"
        );
        let short = Image {
            rgb: vec![0; 3],
            ..fitting.clone()
        };
        if fitting.rgb.len() != 3 {
            assert_eq!(
                harness.surface().set_key_image(id.clone(), 0, 0, short),
                unsupported,
                "'{id}' refuses an image with too few bytes"
            );
        }
        assert_eq!(harness.surface().clear(id.clone()), Ok(()), "'{id}' clears");
        let dimmed =
            [0, 40, 100].map(|percent| harness.surface().set_brightness(id.clone(), percent));
        assert!(
            dimmed.iter().all(|answer| *answer == Ok(()))
                || dimmed
                    .iter()
                    .all(|answer| *answer == Err(Error::NotSupported)),
            "'{id}' takes every brightness or none: {dimmed:?}"
        );
        assert_eq!(
            harness.reported(),
            [],
            "'{id}' reports nothing when it is drawn on"
        );

        let (row, column) = (keys.rows - 1, keys.columns - 1);
        if harness.press(device, row, column) {
            assert_eq!(
                harness.reported(),
                [
                    Reported::KeyDown {
                        device: id.clone(),
                        row,
                        column
                    },
                    Reported::KeyUp {
                        device: id.clone(),
                        row,
                        column
                    },
                ],
                "'{id}' reports a press of its last key"
            );
        }
    }

    let gone = String::from(NO_SUCH_DEVICE);
    let pixel = Image {
        width: 1,
        height: 1,
        rgb: vec![0; 3],
    };
    assert_eq!(
        harness.surface().set_key_image(gone.clone(), 0, 0, pixel),
        Err(Error::DeviceGone)
    );
    assert_eq!(
        harness.surface().clear(gone.clone()),
        Err(Error::DeviceGone)
    );
    assert_eq!(
        harness.surface().set_brightness(gone, 50),
        Err(Error::DeviceGone)
    );
}
