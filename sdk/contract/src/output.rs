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

    /// Makes the device join the group of `coordinator` outside the host, as a person does in a speaker's own app, or,
    /// with none, leave its group, if the harness can (contract 0.16): a simulator can; a harness of a real device
    /// without a person at hand returns `false`, as this default does.
    fn regroup_elsewhere(&mut self, _device: &Device, _coordinator: Option<&Device>) -> bool {
        false
    }

    /// Makes the coordinator leave its group outside the host while its member `to` takes the group over and plays
    /// on, as contract 0.16 allows for, if the harness can; `false` otherwise, as this default says.
    fn hand_over(&mut self, _coordinator: &Device, _to: &Device) -> bool {
        false
    }

    /// Takes the device away, as one that is unplugged, if the harness can (contract 0.16); `false` otherwise, as this
    /// default says. The suite asks it last, as the device is gone for the rest of the test.
    fn remove(&mut self, _device: &Device) -> bool {
        false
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
/// - Name as a device's coordinator only another of its devices, which names none itself; answer `not-supported` to
///   `join` and `leave` for a device that does not declare `grouping`, also to a join to itself; and, where a device
///   declares it, answer `device-gone` to them for a device it does not have. Keep a member's volume its own, and say
///   nothing of what its group plays. Report a group made outside the host, also of devices that do not declare
///   `grouping`, where the harness can make one ([`Harness::regroup_elsewhere`]) (contract 0.16). The suite groups
///   devices only there, plays on no member of a group, only on its coordinator, and leaves [`check_grouping`] to
///   take the groups through the contract.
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
        check_coordinator(&devices, device);
    }
    check_without_grouping(harness, &devices);
    harness.settle();
    harness.reported();
    for member in &devices {
        let coordinator = (member.coordinator.as_ref())
            .and_then(|coordinator| devices.iter().find(|device| device.id == *coordinator));
        if let Some(coordinator) = coordinator {
            check_member_volume(harness, coordinator, member);
        }
    }
    // A group made outside the host is reported, also by devices that cannot join and leave one themselves.
    let alone = alone(&devices);
    if let [a, b, ..] = &alone[..] {
        check_elsewhere(harness, a, b);
    }

    // A member of a group plays only as a part of it, through its coordinator, which the suite plays on.
    for device in devices.iter().filter(|device| device.coordinator.is_none()) {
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

/// The coordinator a device names is another device of the output, which names none (contract 0.16).
fn check_coordinator(devices: &[Device], device: &Device) {
    let id = &device.id;
    let Some(coordinator) = &device.coordinator else {
        return;
    };
    assert!(
        coordinator != id,
        "'{id}' names itself as its coordinator, where a coordinator names none"
    );
    let named = (devices.iter()).find(|other| other.id == *coordinator);
    let named = named.unwrap_or_else(|| {
        panic!(
            "'{id}' names '{coordinator}' as its coordinator, which is not a device of the output"
        )
    });
    assert_eq!(
        named.coordinator, None,
        "'{id}' names '{coordinator}' as its coordinator, which is itself a member of a group"
    );
}

/// `join` and `leave` for a device that does not declare `grouping` are refused, and change nothing; where a device
/// declares it, they are refused for a device the output does not have (contract 0.16).
fn check_without_grouping(harness: &mut dyn Harness, devices: &[Device]) {
    for device in devices.iter().filter(|device| !device.grouping) {
        let id = &device.id;
        assert_eq!(
            harness.output().join(id.clone(), id.clone()),
            Err(Error::NotSupported),
            "'{id}' declares no grouping, and joins no group"
        );
        assert_eq!(
            harness.output().leave(id.clone()),
            Err(Error::NotSupported),
            "'{id}' declares no grouping, and leaves no group"
        );
    }
    let gone = String::from(NO_SUCH_DEVICE);
    if let Some(device) = devices.iter().find(|device| device.grouping) {
        let id = &device.id;
        assert_eq!(
            harness.output().join(gone.clone(), id.clone()),
            Err(Error::DeviceGone),
            "a device the output does not have joins no group"
        );
        assert_eq!(
            harness.output().join(id.clone(), gone.clone()),
            Err(Error::DeviceGone),
            "'{id}' joins no device the output does not have"
        );
        assert_eq!(
            harness.output().leave(gone),
            Err(Error::DeviceGone),
            "a device the output does not have leaves no group"
        );
    }
    assert_eq!(
        harness.output().devices().as_ref(),
        Ok(&devices.to_vec()),
        "a refused join or leave changes no group"
    );
}

/// Takes an output's groups through the contract (contract 0.16, F-SES-7), for the tests of an output whose devices
/// group. It needs two devices that declare `grouping` and are in no group, and uses a third when there is one. It
/// plays on them and changes their groups, and leaves them in no group and stopped, unless the harness took one away
/// ([`Harness::remove`]). On real hardware it makes sound and regroups speakers, so it is for made-up devices, or for
/// real ones whose household agreed.
///
/// What an output whose devices group must do:
///
/// - Make a device a member of the group of another with `join`: report `devices-changed`, and after it the request
///   of the device that joined `stopped`, name the coordinator in `devices` from then on, and play on on the
///   coordinator.
/// - Take a pause, going on and a play made for a member for the group's: report them for the coordinator only, under
///   the request's number, and nothing of what the group plays for the member.
/// - Keep a member's volume its own.
/// - Take a join to the group a device is in, or to itself, as nothing to change.
/// - Take a member out of its group with `leave`: the coordinator plays on, and the member plays nothing.
/// - Split a group up when its coordinator leaves it: the coordinator plays on, alone.
/// - With a third device: take a member for its group, and bring a coordinator's members along when it joins another
///   group.
/// - Report `devices-changed` after every join and leave that changed a group, also of a change made outside the host,
///   where the harness can make one ([`Harness::regroup_elsewhere`]).
/// - Where the harness can have a member take its coordinator's group over outside the host ([`Harness::hand_over`]):
///   report `devices-changed`, then the request under its number from the new coordinator at once, and nothing more of
///   it from the old one, not even `stopped`.
/// - Where the harness can take a coordinator away ([`Harness::remove`]): report `devices-changed`, and leave no
///   member naming it.
/// - Answer `not-supported` to a join to a device that does not declare `grouping`.
pub fn check_grouping(harness: &mut dyn Harness) {
    let devices = harness.output().devices().expect("devices succeeds");
    let alone: Vec<&Device> = (alone(&devices).into_iter())
        .filter(|device| device.grouping)
        .collect();
    let [a, b, rest @ ..] = &alone[..] else {
        panic!(
            "the grouping suite needs two devices that declare grouping and are in no group, and has {}",
            alone.len()
        );
    };
    let (a, b, c) = (*a, *b, rest.first().copied());
    let (one, two) = (&a.id, &b.id);
    harness.settle();
    harness.reported();

    // Each plays a request of its own.
    play_and_hear(harness, a, 10, &[]);
    play_and_hear(harness, b, 11, &[]);

    // The second joins the first: its request is over, and the first plays on.
    assert_eq!(
        harness.output().join(two.clone(), one.clone()),
        Ok(()),
        "'{two}' joins '{one}'"
    );
    harness.settle();
    let reported = harness.reported();
    let changed = (reported.iter())
        .position(|report| *report == Reported::DevicesChanged)
        .unwrap_or_else(|| panic!("'{two}' reports devices-changed when it joins '{one}'"));
    let stopped = (reported.iter())
        .position(|report| {
            matches!(
                report,
                Reported::TransportChanged { device, play: 11, state: Transport::Stopped } if device == two
            )
        })
        .unwrap_or_else(|| panic!("'{two}' reports its request stopped when it joins '{one}'"));
    assert!(
        changed < stopped,
        "'{two}' reports devices-changed before its request stopped when it joins '{one}': {reported:?}"
    );
    let states = transport_of(&of_device(&reported, two), two, 11, &[]);
    assert_eq!(
        states,
        [Transport::Stopped],
        "'{two}' reports its request stopped once when it joins '{one}', and nothing else of it"
    );
    let states = transport_of(&of_device(&reported, one), one, 10, &[]);
    assert!(
        !states.contains(&Transport::Stopped),
        "'{one}' plays on when '{two}' joins it: {states:?}"
    );
    assert_eq!(
        coordinators(harness, &[one, two]),
        [None, Some(one.clone())],
        "'{two}' names '{one}' as its coordinator after joining it, and '{one}' names none"
    );

    // What is made for the member is made for the group, and the coordinator alone reports it.
    assert_eq!(
        harness.output().pause(two.clone()),
        Ok(()),
        "'{two}' pauses its group"
    );
    harness.settle();
    let reported = harness.reported();
    member_silent(&reported, two);
    let states = settled(transport_of(&reported, one, 10, &[]));
    assert_eq!(
        states,
        [Transport::Paused],
        "'{one}' reports that its group paused when '{two}' was paused"
    );
    assert_eq!(
        harness.output().resume(two.clone()),
        Ok(()),
        "'{two}' goes on with its group"
    );
    harness.settle();
    let reported = harness.reported();
    member_silent(&reported, two);
    let states = settled(transport_of(&reported, one, 10, &[]));
    assert_eq!(
        states,
        [Transport::Playing],
        "'{one}' reports that its group plays again when '{two}' went on"
    );
    let request = PlayRequest {
        play: 12,
        form: harness.playable(a),
        title: "Jukelet's contract suite".into(),
        start_ms: 0,
        account: harness.account(a),
    };
    assert_eq!(
        harness.output().play(two.clone(), request),
        Ok(()),
        "'{two}' takes a request for its group"
    );
    harness.settle();
    let reported = harness.reported();
    member_silent(&reported, two);
    let states = transport_of(&reported, one, 12, &[10]);
    assert_eq!(
        states.last(),
        Some(&Transport::Playing),
        "'{one}' plays the request made for its member '{two}': {states:?}"
    );

    // A member's volume is its own.
    check_member_volume(harness, a, b);

    // A join to the group a device is in, or to itself, changes nothing.
    let before = harness.output().devices();
    for (device, to) in [(two, one), (one, one), (two, two), (one, two)] {
        assert_eq!(
            harness.output().join(device.clone(), to.clone()),
            Ok(()),
            "'{device}' joins '{to}', in whose group it is"
        );
    }
    harness.settle();
    let reported = harness.reported();
    member_silent(&reported, two);
    let states = transport_of(&reported, one, 12, &[]);
    assert!(
        !states.contains(&Transport::Stopped),
        "'{one}' plays on when its group is joined again: {states:?}"
    );
    assert_eq!(
        harness.output().devices(),
        before,
        "a join to the group a device is in changes nothing"
    );

    // The member leaves: the coordinator plays on, and the member plays nothing.
    assert_eq!(
        harness.output().leave(two.clone()),
        Ok(()),
        "'{two}' leaves its group"
    );
    let reported = changed_groups(
        harness,
        format_args!("'{two}' reports devices-changed when it leaves its group"),
    );
    member_silent(&reported, two);
    plays_on(
        &reported,
        one,
        format_args!("when '{two}' leaves its group"),
    );
    assert_eq!(
        coordinators(harness, &[one, two]),
        [None, None],
        "'{two}' names no coordinator after it left its group"
    );
    assert!(
        matches!(
            harness.output().pause(two.clone()),
            Err(Error::NotPlayable(_))
        ),
        "'{two}' plays nothing after it left its group"
    );
    assert_eq!(
        harness.output().leave(two.clone()),
        Ok(()),
        "'{two}', in no group, leaves none"
    );

    // The coordinator leaves: its group splits up, and it plays on alone.
    join_and_hear(harness, two, one);
    assert_eq!(
        harness.output().leave(one.clone()),
        Ok(()),
        "'{one}' leaves the group it coordinates"
    );
    let reported = changed_groups(
        harness,
        format_args!("'{one}' reports devices-changed when its group splits up"),
    );
    member_silent(&reported, two);
    plays_on(
        &reported,
        one,
        format_args!("alone when it leaves the group it coordinates"),
    );
    assert_eq!(
        coordinators(harness, &[one, two]),
        [None, None],
        "'{one}' splits its group up when it leaves it"
    );

    if let Some(c) = c {
        check_third(harness, one, two, &c.id);
    }

    // A device that does not group is joined by none.
    if let Some(other) = devices.iter().find(|device| !device.grouping) {
        let id = &other.id;
        assert_eq!(
            harness.output().join(two.clone(), id.clone()),
            Err(Error::NotSupported),
            "'{two}' joins no group of '{id}', which declares no grouping"
        );
    }

    check_elsewhere(harness, a, b);
    let playing = check_hand_over(harness, a, b);

    assert_eq!(harness.output().stop(playing.id.clone()), Ok(()));
    harness.settle();
    let states = transport_of(&harness.reported(), &playing.id, 12, &[]);
    assert_eq!(
        states,
        [Transport::Stopped],
        "'{}' stops request 12",
        playing.id
    );

    check_removed(harness, a, b);
}

/// With a third device, while the first plays request 12 alone: a device that joins a member joins its group, and a
/// coordinator brings its members along when it joins another group. Every change is reported, and every device is in
/// no group at the end.
fn check_third(harness: &mut dyn Harness, one: &str, two: &str, three: &str) {
    join_and_hear(harness, two, one);
    assert_eq!(
        harness.output().join(three.into(), two.into()),
        Ok(()),
        "'{three}' joins '{two}'"
    );
    let reported = changed_groups(
        harness,
        format_args!(
            "'{three}' reports devices-changed when it joins '{two}', a member of '{one}'"
        ),
    );
    member_silent(&reported, three);
    let one_coordinates = Some(String::from(one));
    assert_eq!(
        coordinators(harness, &[one, two, three]),
        [None, one_coordinates.clone(), one_coordinates.clone()],
        "'{three}' joins the group of '{two}', which '{one}' coordinates"
    );
    assert_eq!(harness.output().leave(one.into()), Ok(()));
    changed_groups(
        harness,
        format_args!("'{one}' reports devices-changed when its group of three splits up"),
    );
    join_and_hear(harness, three, two);
    assert_eq!(
        harness.output().join(two.into(), one.into()),
        Ok(()),
        "'{two}' joins '{one}' with its member '{three}'"
    );
    let reported = changed_groups(
        harness,
        format_args!(
            "'{two}' reports devices-changed when it joins '{one}' with its member '{three}'"
        ),
    );
    member_silent(&reported, two);
    member_silent(&reported, three);
    assert_eq!(
        coordinators(harness, &[one, two, three]),
        [None, one_coordinates.clone(), one_coordinates],
        "'{two}' brings its member '{three}' along when it joins '{one}'"
    );
    assert_eq!(harness.output().leave(one.into()), Ok(()));
    let reported = changed_groups(
        harness,
        format_args!("'{one}' reports devices-changed when its group of three splits up"),
    );
    plays_on(&reported, one, format_args!("while its group changes"));
    assert_eq!(
        coordinators(harness, &[one, two, three]),
        [None, None, None],
        "'{one}' splits up its group of three when it leaves it"
    );
}

/// A group made and left outside the host, where the harness can, while the first plays alone, if it plays: each change
/// is reported, the devices name their coordinator meanwhile, and the first plays on.
fn check_elsewhere(harness: &mut dyn Harness, a: &Device, b: &Device) {
    let (one, two) = (&a.id, &b.id);
    if !harness.regroup_elsewhere(b, Some(a)) {
        return;
    }
    let reported = changed_groups(
        harness,
        format_args!("'{two}' reports devices-changed when it joins '{one}' outside the host"),
    );
    member_silent(&reported, two);
    plays_on(
        &reported,
        one,
        format_args!("when '{two}' joins it outside the host"),
    );
    assert_eq!(
        coordinators(harness, &[one, two]),
        [None, Some(one.clone())],
        "'{two}' names '{one}' as its coordinator after joining it outside the host"
    );
    assert!(
        harness.regroup_elsewhere(b, None),
        "the harness that grouped '{two}' outside the host takes it out again"
    );
    let reported = changed_groups(
        harness,
        format_args!("'{two}' reports devices-changed when it leaves its group outside the host"),
    );
    member_silent(&reported, two);
    assert_eq!(
        coordinators(harness, &[one, two]),
        [None, None],
        "'{two}' names no coordinator after it left its group outside the host"
    );
}

/// A member takes the group over outside the host, where the harness can, while the group plays request 12: the
/// request goes over to the new coordinator, which reports it at once, and the old one says nothing more of it.
/// Returns the device that plays request 12 at the end, the second if it took the group over.
fn check_hand_over<'a>(harness: &mut dyn Harness, a: &'a Device, b: &'a Device) -> &'a Device {
    let (one, two) = (&a.id, &b.id);
    join_and_hear(harness, two, one);
    if !harness.hand_over(a, b) {
        assert_eq!(harness.output().leave(one.clone()), Ok(()));
        changed_groups(
            harness,
            format_args!("'{one}' reports devices-changed when its group splits up"),
        );
        return a;
    }
    harness.settle();
    let reported = harness.reported();
    let changed = (reported.iter())
        .position(|report| *report == Reported::DevicesChanged)
        .unwrap_or_else(|| {
            panic!("'{two}' reports devices-changed when it takes the group of '{one}' over")
        });
    let named = |report: &Reported, of: &str| match report {
        Reported::TransportChanged { device, play, .. }
        | Reported::PositionChanged { device, play, .. }
        | Reported::MetadataChanged { device, play, .. } => device == of && *play == 12,
        _ => false,
    };
    let first = (reported.iter())
        .position(|report| named(report, two))
        .unwrap_or_else(|| {
            panic!("'{two}' reports request 12 at once when it takes the group of '{one}' over")
        });
    assert!(
        changed < first,
        "'{two}' reports devices-changed before request 12 when it takes the group of '{one}' over: {reported:?}"
    );
    assert!(
        !(reported.iter()).any(|report| named(report, one)),
        "'{one}' says nothing more of request 12 once '{two}' took its group over: {reported:?}"
    );
    let states = transport_of(&of_device(&reported, two), two, 12, &[]);
    assert!(
        !states.contains(&Transport::Stopped),
        "'{two}' plays request 12 on when it takes the group of '{one}' over: {states:?}"
    );
    assert_eq!(
        coordinators(harness, &[one, two]),
        [None, None],
        "'{one}' left its group and '{two}' coordinates what is left of it"
    );
    assert!(
        matches!(
            harness.output().pause(one.clone()),
            Err(Error::NotPlayable(_))
        ),
        "'{one}' plays nothing after '{two}' took its group over"
    );
    b
}

/// The coordinator is taken away, where the harness can: the change is reported, and no member names it.
fn check_removed(harness: &mut dyn Harness, a: &Device, b: &Device) {
    let (one, two) = (&a.id, &b.id);
    join_and_hear(harness, two, one);
    if !harness.remove(a) {
        assert_eq!(harness.output().leave(one.clone()), Ok(()));
        changed_groups(
            harness,
            format_args!("'{one}' reports devices-changed when its group splits up"),
        );
        return;
    }
    let reported = changed_groups(
        harness,
        format_args!("'{one}' reports devices-changed when it goes away"),
    );
    member_silent(&reported, two);
    let devices = harness.output().devices().expect("devices succeeds");
    assert!(
        !(devices.iter()).any(|device| device.id == *one),
        "'{one}' is not listed once it went away"
    );
    for device in &devices {
        check_coordinator(&devices, device);
    }
}

/// The devices in no group: they name no coordinator, and none names them.
fn alone(devices: &[Device]) -> Vec<&Device> {
    (devices.iter())
        .filter(|device| {
            device.coordinator.is_none()
                && !(devices.iter()).any(|other| other.coordinator.as_ref() == Some(&device.id))
        })
        .collect()
}

/// The second joins the first, which plays request 12 alone, and the change is reported.
fn join_and_hear(harness: &mut dyn Harness, device: &str, coordinator: &str) {
    assert_eq!(
        harness.output().join(device.into(), coordinator.into()),
        Ok(()),
        "'{device}' joins '{coordinator}'"
    );
    let reported = changed_groups(
        harness,
        format_args!("'{device}' reports devices-changed when it joins '{coordinator}'"),
    );
    member_silent(&reported, device);
}

/// What was reported once the output settled, which must say that the groups changed.
fn changed_groups(harness: &mut dyn Harness, what: std::fmt::Arguments<'_>) -> Vec<Reported> {
    harness.settle();
    let reported = harness.reported();
    assert!(reported.contains(&Reported::DevicesChanged), "{what}");
    reported
}

/// Fails if request 12 is reported stopped on the device, which plays on.
fn plays_on(reported: &[Reported], device: &str, when: std::fmt::Arguments<'_>) {
    let states = transport_of(&of_device(reported, device), device, 12, &[]);
    assert!(
        !states.contains(&Transport::Stopped),
        "'{device}' plays on {when}: {states:?}"
    );
}

/// A member's volume, set and put back, is its own: the coordinator's stays as it was, and the member reports nothing
/// of what its group plays meanwhile. A member that declares no volume refuses it.
fn check_member_volume(harness: &mut dyn Harness, coordinator: &Device, member: &Device) {
    let (theirs, id) = (&coordinator.id, &member.id);
    if !member.volume {
        assert_eq!(
            harness.output().volume(id.clone()),
            Err(Error::NotSupported),
            "'{id}' declares no volume, also in a group"
        );
        assert_eq!(
            harness.output().set_volume(id.clone(), 10),
            Err(Error::NotSupported),
            "'{id}' declares no volume, also in a group"
        );
        return;
    }
    let volume = |harness: &mut dyn Harness, id: &str| {
        (harness.output().volume(id.into()))
            .unwrap_or_else(|error| panic!("'{id}' tells its volume: {error:?}"))
    };
    let kept = coordinator.volume.then(|| volume(harness, theirs));
    let before = volume(harness, id);
    let other = if before >= 5 { before - 5 } else { before + 5 };
    for target in [other, before] {
        assert_eq!(
            harness.output().set_volume(id.clone(), target),
            Ok(()),
            "'{id}' takes a volume of {target} in a group"
        );
        harness.settle();
        let reported = harness.reported();
        member_silent(&reported, id);
        let took = (reported.iter())
            .rev()
            .find_map(|report| match report {
                Reported::VolumeChanged { device, percent } if device == id => Some(*percent),
                _ => None,
            })
            .unwrap_or_else(|| panic!("'{id}' reports the volume it took in a group"));
        assert_eq!(
            harness.output().volume(id.clone()),
            Ok(took),
            "'{id}' tells the volume it reported in a group"
        );
        if let Some(kept) = kept {
            assert_eq!(
                volume(harness, theirs),
                kept,
                "'{theirs}' keeps its volume when its member '{id}' is set to {target}"
            );
        }
    }
}

/// Plays request `play` on the device and expects it to play.
fn play_and_hear(harness: &mut dyn Harness, device: &Device, play: u64, replaced: &[u64]) {
    let id = &device.id;
    let request = PlayRequest {
        play,
        form: harness.playable(device),
        title: "Jukelet's contract suite".into(),
        start_ms: 0,
        account: harness.account(device),
    };
    assert_eq!(
        harness.output().play(id.clone(), request),
        Ok(()),
        "'{id}' takes request {play}"
    );
    harness.settle();
    let states = transport_of(&of_device(&harness.reported(), id), id, play, replaced);
    assert_eq!(
        states.last(),
        Some(&Transport::Playing),
        "'{id}' plays request {play}: {states:?}"
    );
}

/// The coordinators that these devices name, in their order.
fn coordinators(harness: &mut dyn Harness, ids: &[&str]) -> Vec<Option<String>> {
    let devices = harness.output().devices().expect("devices succeeds");
    (ids.iter())
        .map(|id| {
            let device = (devices.iter()).find(|device| device.id == *id);
            let device = device.unwrap_or_else(|| panic!("'{id}' is still a device of the output"));
            device.coordinator.clone()
        })
        .collect()
}

/// What was reported of the device: of its requests, of what someone else plays on it, and of its volume.
fn of_device(reported: &[Reported], id: &str) -> Vec<Reported> {
    (reported.iter())
        .filter(|report| match report {
            Reported::TransportChanged { device, .. }
            | Reported::PositionChanged { device, .. }
            | Reported::MetadataChanged { device, .. }
            | Reported::VolumeChanged { device, .. }
            | Reported::ForeignChanged { device, .. } => device == id,
            _ => false,
        })
        .cloned()
        .collect()
}

/// Fails if a member of a group reported anything of what the group plays, which the coordinator alone reports.
fn member_silent(reported: &[Reported], member: &str) {
    for report in reported {
        let (Reported::TransportChanged { device, .. }
        | Reported::PositionChanged { device, .. }
        | Reported::MetadataChanged { device, .. }
        | Reported::ForeignChanged { device, .. }) = report
        else {
            continue;
        };
        assert!(
            device != member,
            "'{member}' is a member of a group and reported {report:?}, which only its coordinator reports"
        );
    }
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
