//! The contract suite for outputs.

use crate::{NO_SUCH_DEVICE, Reported};
use jukelet_plugin_api::output::{Clip, Device, Foreign, Output, Overlay, PlayRequest, Transport};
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

    /// Makes someone other than Jukelet play something else on the device, as another app does on a network
    /// speaker, and leaves it playing, if the harness can: a simulator can; a harness of a device that nobody else
    /// plays on, such as the node's own output, or of a real device without a person at hand, returns `false`.
    fn take_over(&mut self, device: &Device) -> bool;

    /// The account a request for the device names (contract 0.14): for an output that plays with the account of
    /// whoever listens, one that sees the device. None for an output that plays with a sign-in of its own, or with
    /// none, as this default says.
    fn account(&mut self, _device: &Device) -> Option<String> {
        None
    }
}

/// Takes an output through its contract. The suite plays on every device, so on real hardware it makes sound.
///
/// What an output must do:
///
/// - List devices with distinct identifiers, the same way twice, naming the containers and codecs they play in
///   words (`crate::is_word`).
/// - Take a play request and report its transport with the request's number, ending in `playing`; a request names
///   the account [`Harness::account`] gives, which an output that plays with a sign-in of its own ignores
///   (contract 0.14).
/// - Replace what plays when asked to play again; of the replaced request it may then only report `stopped`.
/// - Stop on request and report `stopped`; stopping a silent device succeeds and reports nothing.
/// - Refuse a form it does not accept with `not-supported`, changing nothing.
/// - Report position and metadata only for the request that is current.
/// - Tell and set the volume of a device that declares one, reporting the volume it took, which it then tells;
///   answer `not-supported` for a device that declares none. The suite puts the volume back as it found it.
/// - Pause what plays and report `paused`, and go on and report `playing`, for the request; answer `not-playable`
///   to a pause with nothing playing and to going on with nothing paused (contract 0.3).
/// - Name a request's number only in reports about that request: when someone else plays on the device, report the
///   request as `stopped`, once, and nothing more of it (contract 0.3).
/// - Report what someone else plays, if it can tell, only with `foreign-changed`, only after Jukelet's request is
///   over, and never as stopped; pause it and go on with it, reporting each with `foreign-changed`; set the volume
///   meanwhile; and give the device up to a new request, after which nothing more of the other is reported
///   (contract 0.12). An output that cannot tell says nothing of it.
/// - Answer `not-supported` to an announcement in a way the device does not declare, changing nothing (contract 0.7).
/// - Answer `device-gone` for a device it does not have.
/// - List among the services it plays with an account of its own only services it plays (contract 0.15).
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
    for device in &devices {
        let accepts = &device.accepts;
        for word in accepts.containers.iter().chain(&accepts.codecs) {
            assert!(
                crate::is_word(word),
                "'{}' names what it plays in words, not '{word}'",
                device.id
            );
        }
        // A service played with an account of the device's own is a service the device plays (contract 0.15).
        for service in &accepts.own_accounts {
            assert!(
                accepts.services.contains(service),
                "'{}' plays '{service}' with an account of its own, but does not list it among its services",
                device.id
            );
        }
    }
    harness.settle();
    harness.reported();

    for device in &devices {
        let id = &device.id;
        let account = harness.account(device);
        let request = |play, form| PlayRequest {
            play,
            form,
            title: "Jukelet's contract suite".into(),
            start_ms: 0,
            account: account.clone(),
        };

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
            // Request 2 plays on, and may report its position, metadata and the volume meanwhile.
            let states = transport_of(&harness.reported(), id, 2, &[]);
            assert_eq!(
                states,
                [],
                "'{id}' reports no transport after a refused request"
            );
        }

        check_volume(harness, device);
        check_pause(harness, device);
        check_undeclared_announcements(harness, device);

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
        // A volume may still change, as the device's own buttons can change it.
        let reported: Vec<Reported> = (harness.reported().into_iter())
            .filter(|report| {
                !matches!(
                    report,
                    Reported::VolumeChanged { .. } | Reported::DevicesChanged
                )
            })
            .collect();
        assert_eq!(
            reported,
            [],
            "'{id}' reports nothing of a request when there was nothing to stop"
        );

        check_taken_over(harness, device);
    }

    let gone = String::from(NO_SUCH_DEVICE);
    if let Some(device) = devices.first() {
        let request = PlayRequest {
            play: 9,
            form: harness.playable(device),
            title: "Jukelet's contract suite".into(),
            start_ms: 0,
            account: harness.account(device),
        };
        assert_eq!(
            harness.output().play(gone.clone(), request),
            Err(Error::DeviceGone)
        );
    }
    assert_eq!(harness.output().stop(gone.clone()), Err(Error::DeviceGone));
    assert_eq!(harness.output().pause(gone.clone()), Err(Error::DeviceGone));
    assert_eq!(
        harness.output().resume(gone.clone()),
        Err(Error::DeviceGone)
    );
    assert_eq!(
        harness.output().volume(gone.clone()),
        Err(Error::DeviceGone)
    );
    assert_eq!(
        harness.output().set_volume(gone, 10),
        Err(Error::DeviceGone)
    );
}

/// Someone else plays on the device while request 4 plays. A report names a request's number only for the request
/// it was handed: what the other plays is not Jukelet's, and taking it for request 4 would make the core stop it. An
/// output that can tell reports it with `foreign-changed`, after request 4 is over (contract 0.12).
fn check_taken_over(harness: &mut dyn Harness, device: &Device) {
    let id = &device.id;
    let request = PlayRequest {
        play: 4,
        form: harness.playable(device),
        title: "Jukelet's contract suite".into(),
        start_ms: 0,
        account: harness.account(device),
    };
    assert_eq!(harness.output().play(id.clone(), request), Ok(()));
    harness.settle();
    let states = transport_of(&harness.reported(), id, 4, &[]);
    assert_eq!(
        states.last(),
        Some(&Transport::Playing),
        "'{id}' plays request 4: {states:?}"
    );
    if !harness.take_over(device) {
        assert_eq!(harness.output().stop(id.clone()), Ok(()));
        harness.settle();
        harness.reported();
        return;
    }
    harness.settle();
    let mut reported = harness.reported();
    harness.settle();
    reported.extend(harness.reported());
    let (foreign, rest): (Vec<_>, Vec<_>) = (reported.iter())
        .enumerate()
        .filter(|(_, report)| {
            !matches!(
                report,
                Reported::VolumeChanged { .. } | Reported::DevicesChanged
            )
        })
        .partition(
            |(_, report)| matches!(report, Reported::ForeignChanged { device: of, .. } if of == id),
        );
    let rest: Vec<Reported> = rest.into_iter().map(|(_, report)| report.clone()).collect();
    let states = transport_of(&rest, id, 4, &[]);
    assert_eq!(
        states,
        [Transport::Stopped],
        "'{id}' reports that someone else ended request 4, and nothing else of it"
    );
    let stopped = (reported.iter())
        .position(|report| matches!(report, Reported::TransportChanged { play: 4, .. }))
        .expect("request 4 was reported");
    assert!(
        foreign.iter().all(|(at, _)| *at > stopped),
        "'{id}' reported what someone else plays before request 4 was over: {reported:?}"
    );
    let last = foreign.last().map(|(_, report)| match report {
        Reported::ForeignChanged { playing, .. } => playing.clone(),
        _ => unreachable!("only reports of what someone else plays"),
    });
    match last {
        // The output cannot tell what someone else plays.
        None => {
            assert_eq!(harness.output().stop(id.clone()), Ok(()));
            harness.settle();
            harness.reported();
        }
        Some(None) => {
            panic!("'{id}' reports that what someone else plays ended, though it plays on")
        }
        Some(Some(Foreign { state, .. })) => {
            assert!(
                matches!(state, Transport::Transitioning | Transport::Playing),
                "'{id}' reports what someone else plays as {state:?}, where it plays"
            );
            check_foreign(harness, device);
        }
    }
}

/// What someone else plays on the device, which the output reported: paused and gone on with, its volume set, and
/// then taken from it by request 5, after which nothing more of it is reported (contract 0.12).
fn check_foreign(harness: &mut dyn Harness, device: &Device) {
    let id = &device.id;
    assert_eq!(
        harness.output().pause(id.clone()),
        Ok(()),
        "'{id}' pauses what someone else plays"
    );
    harness.settle();
    let states = settled(foreign_of(&harness.reported(), id));
    assert_eq!(
        states,
        [Transport::Paused],
        "'{id}' reports that what someone else plays paused"
    );
    assert_eq!(
        harness.output().resume(id.clone()),
        Ok(()),
        "'{id}' goes on with what someone else plays"
    );
    harness.settle();
    let states = settled(foreign_of(&harness.reported(), id));
    assert_eq!(
        states,
        [Transport::Playing],
        "'{id}' reports that what someone else plays plays again"
    );
    if device.volume {
        let before = harness
            .output()
            .volume(id.clone())
            .unwrap_or_else(|error| panic!("'{id}' tells its volume: {error:?}"));
        for target in [if before >= 5 { before - 5 } else { before + 5 }, before] {
            assert_eq!(
                harness.output().set_volume(id.clone(), target),
                Ok(()),
                "'{id}' takes a volume of {target} while someone else plays"
            );
            harness.settle();
            let reported = harness.reported();
            foreign_of(&reported, id);
            assert!(
                (reported.iter()).any(|report| matches!(
                    report,
                    Reported::VolumeChanged { device: of, .. } if of == id
                )),
                "'{id}' reports the volume it took while someone else plays"
            );
        }
    }

    // A stop is the host's of its own requests: what someone else plays is left alone.
    assert_eq!(
        harness.output().stop(id.clone()),
        Ok(()),
        "'{id}' takes a stop while someone else plays"
    );
    harness.settle();
    let states = foreign_of(&harness.reported(), id);
    assert!(
        !states.contains(&Transport::Stopped),
        "'{id}' leaves what someone else plays alone on a stop: {states:?}"
    );

    let request = PlayRequest {
        play: 5,
        form: harness.playable(device),
        title: "Jukelet's contract suite".into(),
        start_ms: 0,
        account: harness.account(device),
    };
    assert_eq!(harness.output().play(id.clone(), request), Ok(()));
    harness.settle();
    let reported = harness.reported();
    let mut own = Vec::new();
    for report in &reported {
        match report {
            Reported::ForeignChanged {
                device: of,
                playing: Some(_),
            } if of == id => {
                panic!(
                    "'{id}' reports what someone else plays after request 5 took the device: {reported:?}"
                )
            }
            Reported::ForeignChanged { device: of, .. } if of == id => {}
            other => own.push(other.clone()),
        }
    }
    let states = transport_of(&own, id, 5, &[]);
    assert_eq!(
        states.last(),
        Some(&Transport::Playing),
        "'{id}' plays request 5 in the place of what someone else played: {states:?}"
    );
    assert_eq!(harness.output().stop(id.clone()), Ok(()));
    harness.settle();
    let states = transport_of(&harness.reported(), id, 5, &[]);
    assert_eq!(states, [Transport::Stopped], "'{id}' stops request 5");
}

/// The states reported of what someone else plays on `device`, none when it ended. A report that names a request is
/// a failure: nothing of Jukelet's plays. A volume may change at any time.
fn foreign_of(reported: &[Reported], device: &str) -> Vec<Transport> {
    let mut states = Vec::new();
    for report in reported {
        match report {
            Reported::ForeignChanged {
                device: of,
                playing,
            } if of == device => {
                if let Some(foreign) = playing {
                    assert!(
                        foreign.state != Transport::Stopped,
                        "'{device}' reports what someone else plays as stopped, not as none: {report:?}"
                    );
                }
                states.push(
                    playing
                        .as_ref()
                        .map_or(Transport::Stopped, |foreign| foreign.state),
                );
            }
            Reported::DevicesChanged | Reported::VolumeChanged { .. } => {}
            other => panic!("'{device}' plays what someone else started, and reported {other:?}"),
        }
    }
    states
}

/// Pause and going on, while request 2 plays; it plays again at the end.
fn check_pause(harness: &mut dyn Harness, device: &Device) {
    let id = &device.id;
    assert!(
        matches!(
            harness.output().resume(id.clone()),
            Err(Error::NotPlayable(_))
        ),
        "'{id}' has nothing paused to go on with"
    );
    assert_eq!(harness.output().pause(id.clone()), Ok(()), "'{id}' pauses");
    harness.settle();
    // A device may transition on the way, as a speaker that buffers does.
    let states = settled(transport_of(&harness.reported(), id, 2, &[]));
    assert_eq!(states, [Transport::Paused], "'{id}' reports that it paused");
    assert!(
        matches!(
            harness.output().pause(id.clone()),
            Err(Error::NotPlayable(_))
        ),
        "'{id}' has nothing playing to pause"
    );
    assert_eq!(
        harness.output().resume(id.clone()),
        Ok(()),
        "'{id}' goes on"
    );
    harness.settle();
    let states = settled(transport_of(&harness.reported(), id, 2, &[]));
    assert_eq!(
        states,
        [Transport::Playing],
        "'{id}' reports that it plays again"
    );
}

/// An announcement over request 2 in a way the device does not declare is refused, and request 2 plays on. One in a way
/// it declares is not tried: its clip would sound as long as the suite's form, and only the device knows when that is
/// over.
fn check_undeclared_announcements(harness: &mut dyn Harness, device: &Device) {
    let id = &device.id;
    let declared = [
        (Overlay::NativeOverlay, device.announce.native_overlay),
        (Overlay::Duck, device.announce.duck),
    ];
    for (strategy, _) in declared.into_iter().filter(|(_, declared)| !declared) {
        let clip = Clip {
            play: 7,
            form: harness.playable(device),
            title: "Jukelet's contract suite".into(),
        };
        assert_eq!(
            harness.output().announce(id.clone(), clip, strategy),
            Err(Error::NotSupported),
            "'{id}' refuses {strategy:?}, which it does not declare"
        );
    }
    harness.settle();
    let states = transport_of(&harness.reported(), id, 2, &[]);
    assert!(
        !states.contains(&Transport::Stopped),
        "'{id}' plays on after a refused announcement: {states:?}"
    );
}

/// The states other than transitioning, each once in a row.
fn settled(states: Vec<Transport>) -> Vec<Transport> {
    let mut kept: Vec<Transport> = Vec::new();
    for state in states
        .into_iter()
        .filter(|state| *state != Transport::Transitioning)
    {
        if kept.last() != Some(&state) {
            kept.push(state);
        }
    }
    kept
}

/// The device's volume, while request 2 plays: told, set to another value and back, each change reported.
fn check_volume(harness: &mut dyn Harness, device: &Device) {
    let id = &device.id;
    if !device.volume {
        assert_eq!(
            harness.output().volume(id.clone()),
            Err(Error::NotSupported),
            "'{id}' declares no volume"
        );
        assert_eq!(
            harness.output().set_volume(id.clone(), 10),
            Err(Error::NotSupported),
            "'{id}' declares no volume"
        );
        return;
    }
    let before = harness
        .output()
        .volume(id.clone())
        .unwrap_or_else(|error| panic!("'{id}' tells its volume: {error:?}"));
    assert!(before <= 100, "'{id}' has a volume of {before} per cent");
    // Close to where it was, so that a suite on a real speaker is not loud; and back to it, also when the check
    // fails half way, as a test on a real speaker must leave it as it was.
    let other = if before >= 5 { before - 5 } else { before + 5 };
    let changed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        set_and_hear(harness, id, other);
    }));
    if let Err(failure) = changed {
        // Back as it was, as far as the device lets, before the failure is told.
        let _ = harness.output().set_volume(id.clone(), before);
        harness.settle();
        harness.reported();
        std::panic::resume_unwind(failure);
    }
    let back = set_and_hear(harness, id, before);
    assert_eq!(back, before, "'{id}' has its volume back as it was");
}

/// Sets the volume and returns what the device reports it took.
fn set_and_hear(harness: &mut dyn Harness, id: &str, target: u8) -> u8 {
    assert_eq!(
        harness.output().set_volume(id.into(), target),
        Ok(()),
        "'{id}' takes a volume of {target}"
    );
    harness.settle();
    let reported = harness.reported();
    // What else the device reports meanwhile names the request that plays.
    transport_of(&reported, id, 2, &[]);
    let took = reported
        .iter()
        .rev()
        .find_map(|report| match report {
            Reported::VolumeChanged { device, percent } if device == id => Some(*percent),
            _ => None,
        })
        .unwrap_or_else(|| panic!("'{id}' reports the volume it took when set to {target}"));
    assert!(took <= 100, "'{id}' took a volume of {took} per cent");
    assert_eq!(
        harness.output().volume(id.into()),
        Ok(took),
        "'{id}' tells the volume it reported"
    );
    took
}

/// The transport states reported for request `play` on `device`. Reports about the requests in `replaced` may
/// only say `stopped`; any other report is a failure. Position and metadata may be reported for `play`, and for a
/// request in `replaced` until it is reported stopped, as it may have been sent while that request was current;
/// none after `stopped`. A volume may change at any time.
fn transport_of(
    reported: &[Reported],
    device: &str,
    play: u64,
    replaced: &[u64],
) -> Vec<Transport> {
    let mut states = Vec::new();
    let mut ended = Vec::new();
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
                    ended.push(*number);
                }
            }
            Reported::PositionChanged {
                device: of,
                play: number,
                ..
            }
            | Reported::MetadataChanged {
                device: of,
                play: number,
                ..
            } if of == device => {
                let current = *number == play && states.last() != Some(&Transport::Stopped);
                let still_replaced = replaced.contains(number) && !ended.contains(number);
                assert!(
                    current || still_replaced,
                    "'{device}' reported on request {number} while request {play} was current: {report:?}"
                );
            }
            Reported::ForeignChanged { device: of, .. } if of == device => panic!(
                "'{device}' reported what someone else plays while request {play} was Jukelet's: {report:?}"
            ),
            Reported::DevicesChanged | Reported::VolumeChanged { .. } => {}
            other => panic!("'{device}' was being tested and the output reported {other:?}"),
        }
    }
    states
}
