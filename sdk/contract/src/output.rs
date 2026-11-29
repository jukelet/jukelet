//! The contract suite for outputs.

use crate::{NO_SUCH_DEVICE, Reported};
use jukelet_plugin_api::output::{Device, Output, PlayRequest, Transport};
use jukelet_plugin_api::types::{Error, PlayableForm};
use std::collections::BTreeSet;

/// An output under test, with what a suite needs around it.
pub trait Harness {
    fn output(&mut self) -> &mut dyn Output;

    /// What the output reported to the host since the last call.
    fn reported(&mut self) -> Vec<Reported>;

    /// Lets the device work until it has nothing more to report: a simulator steps its transport, a test with
    /// a real speaker waits.
    fn settle(&mut self);

    /// A form the device accepts and can really play for longer than the suite takes.
    fn playable(&mut self, device: &Device) -> PlayableForm;

    /// A form the device does not accept, if there is one.
    fn unacceptable(&mut self, device: &Device) -> Option<PlayableForm>;
}

/// Takes an output through its contract. The suite plays on every device, so on real hardware it makes sound.
///
/// What an output must do:
///
/// - List devices with distinct identifiers, the same way twice.
/// - Take a play request and report its transport with the request's number, ending in `playing`.
/// - Replace what plays when asked to play again; of the replaced request it may then only report `stopped`.
/// - Stop on request and report `stopped`; stopping a silent device succeeds and reports nothing.
/// - Refuse a form it does not accept with `not-supported`, changing nothing.
/// - Answer `device-gone` for a device it does not have.
pub fn check(harness: &mut dyn Harness) {
    let devices = harness.output().devices().expect("devices succeeds");
    assert_eq!(
        harness.output().devices().as_ref(),
        Ok(&devices),
        "devices is stable"
    );
    let identifiers: BTreeSet<&str> = devices.iter().map(|device| device.id.as_str()).collect();
    assert_eq!(
        identifiers.len(),
        devices.len(),
        "two devices have the same identifier"
    );
    harness.settle();
    harness.reported();

    for device in &devices {
        let id = &device.id;
        let request = |play, form| PlayRequest { play, form };

        // Play, and hear about that request only.
        let form = harness.playable(device);
        assert_eq!(
            harness.output().play(id.clone(), request(1, form.clone())),
            Ok(()),
            "'{id}' takes a request"
        );
        harness.settle();
        let states = transport_of(&harness.reported(), id, 1, &[]);
        assert_eq!(
            states.last(),
            Some(&Transport::Playing),
            "'{id}' ends up playing: {states:?}"
        );
        assert!(
            !states.contains(&Transport::Stopped),
            "'{id}' stopped on the way: {states:?}"
        );

        // Play again: the first request may only be reported as stopped.
        assert_eq!(
            harness.output().play(id.clone(), request(2, form.clone())),
            Ok(())
        );
        harness.settle();
        let states = transport_of(&harness.reported(), id, 2, &[1]);
        assert_eq!(
            states.last(),
            Some(&Transport::Playing),
            "'{id}' plays the replacement: {states:?}"
        );

        // A form the device does not accept changes nothing.
        if let Some(form) = harness.unacceptable(device) {
            assert_eq!(
                harness.output().play(id.clone(), request(3, form)),
                Err(Error::NotSupported),
                "'{id}' refuses a form it does not accept"
            );
            harness.settle();
            assert_eq!(
                harness.reported(),
                [],
                "'{id}' reports nothing after a refused request"
            );
        }

        // Stop.
        assert_eq!(harness.output().stop(id.clone()), Ok(()));
        harness.settle();
        let states = transport_of(&harness.reported(), id, 2, &[]);
        assert_eq!(
            states,
            [Transport::Stopped],
            "'{id}' reports that the request stopped"
        );
        assert_eq!(
            harness.output().stop(id.clone()),
            Ok(()),
            "stopping a silent device succeeds"
        );
        harness.settle();
        assert_eq!(
            harness.reported(),
            [],
            "'{id}' reports nothing when there was nothing to stop"
        );
    }

    let gone = String::from(NO_SUCH_DEVICE);
    if let Some(device) = devices.first() {
        let request = PlayRequest {
            play: 9,
            form: harness.playable(device),
        };
        assert_eq!(
            harness.output().play(gone.clone(), request),
            Err(Error::DeviceGone)
        );
    }
    assert_eq!(harness.output().stop(gone), Err(Error::DeviceGone));
}

/// The transport states reported for request `play` on `device`. Reports about the requests in `replaced` may
/// only say `stopped`; any other report is a failure.
fn transport_of(
    reported: &[Reported],
    device: &str,
    play: u64,
    replaced: &[u64],
) -> Vec<Transport> {
    let mut states = Vec::new();
    for report in reported {
        match report {
            Reported::TransportChanged {
                device: of,
                play: number,
                state,
            } if of == device => {
                if *number == play {
                    assert!(
                        states.last() != Some(&Transport::Stopped),
                        "a report after `stopped`: {reported:?}"
                    );
                    states.push(*state);
                } else {
                    assert!(
                        replaced.contains(number) && *state == Transport::Stopped,
                        "'{device}' reported {state:?} for request {number} while request {play} was current"
                    );
                }
            }
            Reported::DevicesChanged => {}
            other => panic!("'{device}' was being tested and the output reported {other:?}"),
        }
    }
    states
}
