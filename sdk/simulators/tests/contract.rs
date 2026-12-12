//! The simulators pass the contract suites of their kinds, as every plugin must (NF-TEST-1).

use jukelet_plugin_api::api::Kind;
use jukelet_plugin_api::integration::Integration;
use jukelet_plugin_api::output::{
    AcceptedForms, Device as OutputDevice, Foreign, NowPlaying, Output, PlayRequest, Position,
    Transport,
};
use jukelet_plugin_api::surface::{Device as SurfaceDevice, Image, KeyGrid, Surface};
use jukelet_plugin_api::types::{
    Encoding, Error, HttpStream, ItemKind, LocalFile, Picture, PlayableForm, ServiceUri,
};
use jukelet_plugin_simulators::SimulatedIntegration;
use jukelet_plugin_simulators::{
    Accounts, Favourites, Node, START_VOLUME, SimulatedOutput, SimulatedSource, VirtualSurface,
};
use jukelet_sdk::integration::{self, Asked, Asking};
use jukelet_sdk::{Recorder, Reported, output, source, surface, tree};
use std::collections::BTreeSet;

fn file(path: &str) -> PlayableForm {
    PlayableForm::LocalFile(LocalFile {
        path: path.into(),
        encoding: Encoding::default(),
    })
}

fn stream(url: &str) -> PlayableForm {
    PlayableForm::HttpStream(HttpStream {
        url: url.into(),
        encoding: Encoding::default(),
        live: false,
    })
}

/// A FLAC stream, which no simulated speaker plays.
fn flac(url: &str) -> PlayableForm {
    PlayableForm::HttpStream(HttpStream {
        url: url.into(),
        encoding: Encoding {
            container: Some("flac".into()),
            codec: Some("flac".into()),
        },
        live: false,
    })
}

fn track(service: &str) -> PlayableForm {
    PlayableForm::ServiceUri(ServiceUri {
        service: service.into(),
        uri: format!("{service}:track:1"),
    })
}

// --- Source -----------------------------------------------------------------------------------------------

fn catalogue() -> Vec<Node> {
    let episodes = (1..=7)
        .map(|n| {
            Node::track(
                &format!("sam/{n}"),
                &format!("Episode {n}"),
                file(&format!("sam/{n}.mp3")),
            )
        })
        .collect();
    vec![
        Node::folder(
            "stories",
            "Stories",
            vec![
                Node::folder("sam", "Strażak Sam", episodes),
                Node::track("bookworm", "Mól książkowy", file("bookworm.mp3")),
                Node::folder("empty", "Pusta półka", vec![]),
                // An artist and an album of a service's library: entries of the node that can only be opened.
                Node::folder(
                    "monk",
                    "Thelonious Monk",
                    vec![
                        Node::folder(
                            "monk/corners",
                            "Brilliant Corners",
                            vec![Node::track("monk/corners/1", "Pannonica", track("spotify"))],
                        )
                        .with_kind(Some(ItemKind::Album))
                        .listed(),
                    ],
                )
                .with_kind(Some(ItemKind::Artist))
                .listed(),
            ],
        ),
        Node::track(
            "trojka",
            "Trójka",
            stream("https://stream.example/trojka.aac"),
        ),
        // An album that can be played as a whole and opened.
        Node {
            cache_for: None,
            id: "album".into(),
            title: "Kind of Blue".into(),
            forms: vec![
                track("spotify"),
                stream("http://example.org/kind-of-blue.m3u"),
            ],
            children: vec![Node::track("album/1", "So What", track("spotify"))],
            picture: None,
            picture_at: None,
            kind: Some(ItemKind::Album),
            policy: Default::default(),
            only: None,
            listed: false,
            kept_in: None,
        }
        .with_picture(Picture {
            media_type: "image/jpeg".into(),
            bytes: vec![0xff, 0xd8, 0xff],
        }),
    ]
}

#[test]
fn the_simulated_source_passes_the_source_suite() {
    source::check(&mut SimulatedSource::new(catalogue()), "no-such-item");
}

/// An entry that holds others is a node of the tree, unless it is listed as an entry, as a service's library lists
/// an artist: then the tree lists it among the entries of its node, and it holds what the source's children are.
#[test]
fn a_listed_entry_that_holds_others_is_an_entry_of_its_node() {
    use jukelet_plugin_api::source::Source;
    use jukelet_plugin_api::tree_provider::TreeProvider;
    use jukelet_plugin_api::types::Page;

    let mut source = SimulatedSource::new(catalogue());
    let page = || Page {
        cursor: None,
        limit: 50,
    };
    let nodes = TreeProvider::child_nodes(&mut source, "stories".into(), page(), None).unwrap();
    let keys: Vec<&str> = nodes.nodes.iter().map(|node| node.key.as_str()).collect();
    assert_eq!(keys, ["sam"], "the artist holds an album and is no node");
    let entries = TreeProvider::entries(&mut source, "stories".into(), page(), None).unwrap();
    let monk = (entries.items.iter())
        .find(|item| item.external == "monk")
        .expect("the artist is an entry");
    assert!(monk.has_children && !monk.playable);
    assert_eq!(monk.kind, Some(ItemKind::Artist));
    let albums = Source::children(&mut source, "monk".into(), page(), None).unwrap();
    let album = &albums.items[0];
    assert_eq!(
        (album.external.as_str(), album.has_children),
        ("monk/corners", true)
    );
    // Not a node of the tree, it cannot be explored as one.
    assert_eq!(
        TreeProvider::entries(&mut source, "monk".into(), page(), None),
        Err(Error::NotFound)
    );
}

#[test]
fn an_empty_source_passes_too() {
    source::check(&mut SimulatedSource::new(Vec::new()), "anything");
}

/// A source with accounts passes the suite while one of them is signed in, and says which are. With none signed
/// in it answers every question about its catalogue with `authorisation-needed`, and still says its accounts; signed
/// in again, it answers as before.
#[test]
fn a_simulated_source_with_accounts_needs_one_of_them_signed_in() {
    use jukelet_plugin_api::source::{AccountState, Source};
    use jukelet_plugin_api::tree_provider::TreeProvider;
    use jukelet_plugin_api::types::{Error, Page};

    let state = |account: &str, authorised| AccountState {
        account: account.into(),
        authorised,
        expires_at: None,
        not_kept: None,
        expires_unknown: None,
    };
    let accounts = Accounts::signed_in(&["family", "kids"]);
    let mut source = SimulatedSource::new(catalogue()).with_accounts(accounts.clone());
    source::check(&mut source, "no-such-item");
    assert_eq!(
        source.accounts(),
        Ok(vec![state("family", true), state("kids", true)])
    );

    accounts.run_out("kids");
    source::check(&mut source, "no-such-item");
    assert_eq!(
        source.accounts(),
        Ok(vec![state("family", true), state("kids", false)])
    );

    accounts.run_out("family");
    let page = || Page {
        cursor: None,
        limit: 10,
    };
    let root = catalogue()[0].id.clone();
    assert_eq!(
        Source::roots(&mut source, None),
        Err(Error::AuthorisationNeeded)
    );
    assert_eq!(
        source.get(root.clone(), None),
        Err(Error::AuthorisationNeeded)
    );
    assert_eq!(
        source.children(root.clone(), page(), None),
        Err(Error::AuthorisationNeeded)
    );
    assert_eq!(
        source.forms(root.clone(), None),
        Err(Error::AuthorisationNeeded)
    );
    assert_eq!(
        source.artwork(root.clone(), None),
        Err(Error::AuthorisationNeeded)
    );
    assert_eq!(
        TreeProvider::roots(&mut source, None),
        Err(Error::AuthorisationNeeded)
    );
    assert_eq!(
        source.entries(root.clone(), page(), None),
        Err(Error::AuthorisationNeeded)
    );
    assert_eq!(
        source.accounts(),
        Ok(vec![state("family", false), state("kids", false)])
    );

    accounts.sign_in("kids");
    assert!(source.get(root, None).is_ok());
    source::check(&mut source, "no-such-item");
    // An account that signs in for the first time is one the source has from then on.
    accounts.sign_in("guests");
    assert_eq!(source.accounts().unwrap().len(), 3);
}

/// An entry that only one account can read is refused for itself while that account is not signed in: the rest of the
/// catalogue answers, as another account is signed in.
#[test]
fn the_simulated_source_searches_its_catalogue_by_the_start_of_words() {
    use jukelet_plugin_api::source::Source;
    use jukelet_plugin_api::types::Page;

    let mut source = SimulatedSource::new(catalogue());
    let mut found = |query: &str, kinds: Vec<ItemKind>| -> Vec<String> {
        let page = Page {
            cursor: None,
            limit: 50,
        };
        let found = source.search(query.into(), kinds, page, None).unwrap();
        found.items.into_iter().map(|item| item.external).collect()
    };
    assert_eq!(found("monk", vec![]), ["monk"]);
    assert_eq!(found("THEL mon", vec![]), ["monk"]);
    assert_eq!(found("sam", vec![]), ["sam"]);
    assert_eq!(found("episode 1", vec![]), ["sam/1"]);
    assert_eq!(found("episode", vec![]).len(), 7);
    assert_eq!(
        found("pannonica", vec![ItemKind::Album]),
        Vec::<String>::new()
    );
    assert_eq!(found("brilliant", vec![ItemKind::Album]), ["monk/corners"]);
    assert_eq!(found("onk", vec![]), Vec::<String>::new());
    assert_eq!(found("", vec![]), Vec::<String>::new());
    // What a search finds is described as `get` describes it, inside what it is in.
    let page = Page {
        cursor: None,
        limit: 1,
    };
    let first = source
        .search("pannonica".into(), vec![], page, None)
        .unwrap();
    assert_eq!(
        first.items[0].ancestors,
        ["monk/corners", "monk", "stories"]
    );
    source::check_search(&mut source, "episode");
}

#[test]
fn the_simulated_service_keeps_the_favourites_of_each_account() {
    use jukelet_plugin_api::source::Source;
    use jukelet_plugin_api::types::Error;

    let favourites = Favourites::default();
    let accounts = Accounts::signed_in(&["family", "kids"]);
    let mut source = SimulatedSource::new(catalogue())
        .with_accounts(accounts.clone())
        .with_favourites(favourites.clone());
    source::check_favourite(&mut source, "bookworm", "no-such-item", Some("kids"));
    assert_eq!(favourites.of(Some("kids")), Vec::<String>::new());
    source
        .set_favourite("bookworm".into(), true, Some("kids".into()))
        .unwrap();
    source
        .set_favourite("trojka".into(), true, Some("family".into()))
        .unwrap();
    assert_eq!(favourites.of(Some("kids")), ["bookworm"]);
    assert_eq!(favourites.of(Some("family")), ["trojka"]);
    accounts.run_out("kids");
    assert_eq!(
        source.set_favourite("bookworm".into(), false, Some("kids".into())),
        Err(Error::AuthorisationNeeded)
    );
    assert_eq!(favourites.of(Some("kids")), ["bookworm"]);
    // A service that takes a while is asked the same again, as the host does.
    favourites.answer_after(2);
    for _ in 0..2 {
        assert_eq!(
            source.set_favourite("album".into(), true, Some("family".into())),
            Err(Error::Timeout)
        );
    }
    source
        .set_favourite("album".into(), true, Some("family".into()))
        .unwrap();
    assert_eq!(favourites.of(Some("family")), ["album", "trojka"]);
    assert_eq!(
        favourites.asked(),
        9,
        "what the source refuses itself does not reach the service"
    );
}

#[test]
fn an_entry_of_one_account_is_refused_for_itself() {
    use jukelet_plugin_api::source::Source;
    use jukelet_plugin_api::types::Error;

    let accounts = Accounts::signed_in(&["family"]);
    accounts.run_out("kids");
    let mut catalogue = catalogue();
    catalogue.push(
        Node::track("rhyme", "Rhyme", stream("https://stream.example/rhyme")).only_for("kids"),
    );
    let mut source = SimulatedSource::new(catalogue).with_accounts(accounts.clone());
    assert_eq!(
        source.get("rhyme".into(), None),
        Err(Error::AuthorisationNeeded)
    );
    assert_eq!(
        source.forms("rhyme".into(), None),
        Err(Error::AuthorisationNeeded)
    );
    assert!(source.get("trojka".into(), None).is_ok());
    assert!(
        (Source::roots(&mut source, None).unwrap().iter()).any(|item| item.external == "rhyme"),
        "a list names it all the same"
    );
    accounts.sign_in("kids");
    assert_eq!(source.get("rhyme".into(), None).unwrap().title, "Rhyme");
}

#[test]
fn the_simulated_tree_passes_the_tree_suite() {
    tree::check(&mut SimulatedSource::new(catalogue()), "no-such-node");
    tree::check(&mut SimulatedSource::new(Vec::new()), "anything");
}

#[test]
fn the_simulated_tree_has_the_folders_as_nodes_and_searches() {
    use jukelet_plugin_api::source::Source;
    use jukelet_plugin_api::types::Page;
    let mut source = SimulatedSource::new(catalogue());
    let tree = source.tree().expect("the simulated source offers a tree");
    let roots: Vec<String> = tree
        .roots(None)
        .unwrap()
        .into_iter()
        .map(|node| node.key)
        .collect();
    // The album can be played, so it is an entry rather than a node.
    assert_eq!(roots, ["stories"]);
    let page = || Page {
        cursor: None,
        limit: 10,
    };
    let below: Vec<String> = (tree
        .child_nodes("stories".into(), page(), None)
        .unwrap()
        .nodes)
        .into_iter()
        .map(|node| node.key)
        .collect();
    assert_eq!(below, ["sam"], "an empty folder is no node");
    let found = tree
        .entries_by_prefix("stories".into(), "KS".into(), page(), None)
        .unwrap();
    assert_eq!(found.items.len(), 1, "a word inside the title counts");
}

// --- Output -----------------------------------------------------------------------------------------------

struct Speakers {
    output: SimulatedOutput,
    host: Recorder,
}

/// The network speakers, which join and leave groups.
const ROOMS: [&str; 3] = ["living-room", "kitchen", "bedroom"];

fn speakers() -> Speakers {
    let device = |id: &str, accepts| OutputDevice {
        id: id.into(),
        name: id.to_uppercase(),
        accepts,
        volume: id != "browser",
        announce: Default::default(),
        grouping: ROOMS.contains(&id),
        coordinator: None,
    };
    let host = Recorder::new();
    // A network speaker: plain HTTP and its own client for one service, which plays with the account the speaker
    // holds.
    let room = || AcceptedForms {
        services: vec!["spotify".into()],
        http_schemes: vec!["http".into()],
        local_files: false,
        containers: vec!["mp3".into(), "mp4".into()],
        codecs: vec!["aac".into(), "mp3".into()],
        own_accounts: vec!["spotify".into()],
    };
    let devices = vec![
        device("living-room", room()),
        // The node's own audio output.
        device(
            "jack",
            AcceptedForms {
                services: vec![],
                http_schemes: vec!["http".into(), "https".into()],
                local_files: true,
                containers: vec!["mp3".into(), "ogg".into()],
                codecs: vec!["mp3".into(), "opus".into(), "vorbis".into()],
                own_accounts: vec![],
            },
        ),
        // The browser of demo mode: anything over HTTP, and no other form is left to refuse but one it cannot
        // decode. It has no volume of its own.
        device(
            "browser",
            AcceptedForms {
                services: vec!["spotify".into()],
                http_schemes: vec!["http".into(), "https".into()],
                local_files: true,
                containers: vec!["mp3".into()],
                codecs: vec!["mp3".into()],
                own_accounts: vec![],
            },
        ),
        device("kitchen", room()),
        device("bedroom", room()),
    ];
    Speakers {
        output: SimulatedOutput::new(devices, Box::new(host.clone())),
        host,
    }
}

impl output::Harness for Speakers {
    fn output(&mut self) -> &mut dyn Output {
        &mut self.output
    }

    fn reported(&mut self) -> Vec<Reported> {
        self.host.take()
    }

    fn settle(&mut self) {
        while self.output.tick() {}
    }

    fn playable(&mut self, _: &OutputDevice) -> PlayableForm {
        stream("http://stream.example/radio.mp3")
    }

    fn unacceptable(&mut self, device: &OutputDevice) -> Option<PlayableForm> {
        let candidates = [
            file("a.mp3"),
            stream("https://stream.example/radio.mp3"),
            track("spotify"),
            track("tidal"),
            flac("http://stream.example/radio.flac"),
        ];
        let accepts = &device.accepts;
        candidates.into_iter().find(|form| match form {
            PlayableForm::LocalFile(_) => !accepts.local_files,
            PlayableForm::HttpStream(stream) => {
                let unlisted = |known: Option<&String>, list: &[String]| {
                    known.is_some_and(|known| !list.contains(known))
                };
                let https = stream.url.starts_with("https:");
                (https && !accepts.http_schemes.contains(&"https".into()))
                    || unlisted(stream.encoding.container.as_ref(), &accepts.containers)
                    || unlisted(stream.encoding.codec.as_ref(), &accepts.codecs)
            }
            PlayableForm::ServiceUri(uri) => !accepts.services.contains(&uri.service),
        })
    }

    fn take_over(&mut self, device: &OutputDevice) -> bool {
        self.output.take_over(&device.id).unwrap();
        true
    }

    fn regroup_elsewhere(
        &mut self,
        device: &OutputDevice,
        coordinator: Option<&OutputDevice>,
    ) -> bool {
        match coordinator {
            Some(coordinator) => (self.output).join_elsewhere(&device.id, &coordinator.id),
            None => self.output.leave_elsewhere(&device.id),
        }
        .unwrap();
        true
    }

    fn hand_over(&mut self, coordinator: &OutputDevice, to: &OutputDevice) -> bool {
        self.output.hand_over(&coordinator.id, &to.id).unwrap();
        true
    }

    fn remove(&mut self, device: &OutputDevice) -> bool {
        self.output.remove(&device.id).unwrap();
        true
    }
}

#[test]
fn the_simulated_output_passes_the_output_suite() {
    output::check(&mut speakers());
}

#[test]
fn the_simulated_output_passes_the_grouping_suite() {
    output::check_grouping(&mut speakers());
}

/// The output suite takes a member of a group made outside the host as a part of its group: it plays on the
/// coordinator only, and sets the member's own volume.
#[test]
fn the_simulated_output_passes_the_output_suite_with_a_group() {
    let mut grouped = speakers();
    grouped
        .output
        .join_elsewhere("kitchen", "living-room")
        .unwrap();
    grouped
        .output
        .join_elsewhere("bedroom", "living-room")
        .unwrap();
    grouped.host.take();
    output::check(&mut grouped);
}

/// A member that takes a group over outside the host plays on what the group played, under the request's number,
/// and says so at once; the old coordinator says nothing more of it, and what someone else played on the group goes
/// over too (contract 0.16).
#[test]
fn a_simulated_group_taken_over_by_a_member_plays_on() {
    let Speakers { mut output, host } = speakers();
    output.play("living-room".into(), radio(1)).unwrap();
    while output.tick() {}
    output.join("kitchen".into(), "living-room".into()).unwrap();
    output.join("bedroom".into(), "living-room".into()).unwrap();
    host.take();
    output.hand_over("living-room", "kitchen").unwrap();
    assert_eq!(
        host.take(),
        [
            Reported::DevicesChanged,
            Reported::TransportChanged {
                device: "kitchen".into(),
                play: 1,
                state: Transport::Playing
            },
        ]
    );
    let coordinators: Vec<_> = (output.devices().unwrap().into_iter())
        .filter(|device| ROOMS.contains(&device.id.as_str()))
        .map(|device| device.coordinator)
        .collect();
    assert_eq!(coordinators, [None, None, Some("kitchen".into())]);
    assert_eq!(output.current("kitchen"), Some((1, true)));
    assert_eq!(output.current("living-room"), None);
    assert_eq!(
        output.hand_over("living-room", "bedroom"),
        Err(Error::NotSupported),
        "only a member of the coordinator's group takes it over"
    );

    // What someone else plays goes over likewise.
    output.take_over("kitchen").unwrap();
    host.take();
    output.hand_over("kitchen", "bedroom").unwrap();
    let reported = host.take();
    assert_eq!(reported[0], Reported::DevicesChanged);
    assert_eq!(
        reported[1],
        Reported::ForeignChanged {
            device: "kitchen".into(),
            playing: None
        }
    );
    assert!(
        matches!(&reported[2], Reported::ForeignChanged { device, playing: Some(_) } if device == "bedroom"),
        "{reported:?}"
    );

    // A coordinator that goes away leaves its members in no group.
    output.join("kitchen".into(), "bedroom".into()).unwrap();
    host.take();
    output.remove("bedroom").unwrap();
    assert_eq!(host.take(), [Reported::DevicesChanged]);
    let devices = output.devices().unwrap();
    assert!(devices.iter().all(|device| device.id != "bedroom"));
    assert!(devices.iter().all(|device| device.coordinator.is_none()));
}

/// A request for a simulated output, with this number, of a stream the network speakers play.
fn radio(play: u64) -> PlayRequest {
    PlayRequest {
        play,
        form: stream("http://stream.example/radio.mp3"),
        title: "Radio".into(),
        start_ms: 0,
        account: None,
    }
}

/// A member of a group stands for its group in what a test does on a simulated output, as in what the host does
/// (contract 0.16): someone else who plays on it plays on the group, and what it says it plays is said by the
/// coordinator. Its volume is its own.
#[test]
fn a_member_of_a_simulated_group_stands_for_its_group() {
    let Speakers { mut output, host } = speakers();
    output.play("living-room".into(), radio(1)).unwrap();
    while output.tick() {}
    output.join("kitchen".into(), "living-room".into()).unwrap();
    host.take();
    output.report_position("kitchen", 4000, None);
    output.take_over("kitchen").unwrap();
    output.set_volume("kitchen".into(), 40).unwrap();
    let foreign = Foreign {
        state: Transport::Playing,
        metadata: NowPlaying {
            title: Some("Something else".into()),
            ..NowPlaying::default()
        },
        position: None,
    };
    let room = || String::from("living-room");
    assert_eq!(
        host.take(),
        [
            Reported::PositionChanged {
                device: room(),
                play: 1,
                position: Position {
                    elapsed_ms: 4000,
                    duration_ms: None
                }
            },
            Reported::TransportChanged {
                device: room(),
                play: 1,
                state: Transport::Stopped
            },
            Reported::ForeignChanged {
                device: room(),
                playing: Some(foreign)
            },
            Reported::VolumeChanged {
                device: "kitchen".into(),
                percent: 40
            },
        ]
    );
    assert_eq!(output.volume("living-room".into()), Ok(START_VOLUME));
    assert_eq!(output.current("kitchen"), None, "a member has no request");
}

/// A device that joins a group gives up what someone else played on it, and the clip over its request, as well as
/// its request: after the change of the groups is reported, each is reported over (contract 0.16).
#[test]
fn a_simulated_device_that_joins_a_group_gives_up_what_it_played() {
    let Speakers { mut output, host } = speakers();
    output.play("kitchen".into(), radio(1)).unwrap();
    while output.tick() {}
    output.take_over("bedroom").unwrap();
    output.play("living-room".into(), radio(2)).unwrap();
    while output.tick() {}
    host.take();

    output.join("bedroom".into(), "kitchen".into()).unwrap();
    assert_eq!(
        host.take(),
        [
            Reported::DevicesChanged,
            Reported::ForeignChanged {
                device: "bedroom".into(),
                playing: None
            },
        ]
    );
    // The living room brings nothing along, and its request is over.
    output.join("living-room".into(), "bedroom".into()).unwrap();
    assert_eq!(
        host.take(),
        [
            Reported::DevicesChanged,
            Reported::TransportChanged {
                device: "living-room".into(),
                play: 2,
                state: Transport::Stopped
            },
        ]
    );
    let coordinators: Vec<_> = (output.devices().unwrap().into_iter())
        .map(|device| (device.id, device.coordinator))
        .filter(|(_, coordinator)| coordinator.is_some())
        .collect();
    assert_eq!(
        coordinators,
        [
            ("living-room".into(), Some("kitchen".into())),
            ("bedroom".into(), Some("kitchen".into())),
        ],
        "a device that joins a member joins its group"
    );
    assert_eq!(
        output.current("kitchen"),
        Some((1, true)),
        "the coordinator plays on"
    );

    // A group made before the output was, as outside the host: the member plays through its coordinator.
    let host = Recorder::new();
    let speaker = |id: &str, coordinator: Option<&str>| OutputDevice {
        id: id.into(),
        name: id.into(),
        accepts: AcceptedForms {
            http_schemes: vec!["http".into()],
            ..AcceptedForms::default()
        },
        volume: true,
        announce: Default::default(),
        grouping: false,
        coordinator: coordinator.map(String::from),
    };
    let devices = vec![speaker("hall", None), speaker("porch", Some("hall"))];
    let mut output = SimulatedOutput::new(devices, Box::new(host.clone()));
    output.play("porch".into(), radio(3)).unwrap();
    while output.tick() {}
    assert_eq!(output.current("hall"), Some((3, true)));
    assert_eq!(
        output.leave("porch".into()),
        Err(Error::NotSupported),
        "a device that declares no grouping leaves no group, also one made outside the host"
    );
}

/// The speakers, telling the position of what plays just before each request, as a real device that reports once
/// a second may: a report of the request that is replaced, sent while it was current (found by the review of C1).
/// The second field holds the devices whose request still plays; one that stopped is not told of.
struct Chatty(Speakers, BTreeSet<String>);

impl Output for Chatty {
    fn devices(&mut self) -> Result<Vec<OutputDevice>, Error> {
        self.0.output.devices()
    }
    fn play(&mut self, device: String, request: PlayRequest) -> Result<(), Error> {
        let current = (self.1.contains(&device))
            .then(|| self.0.output.taken(&device).map(|taken| taken.play))
            .flatten();
        if let Some(current) = current {
            let mut host = self.0.host.clone();
            let position = Position {
                elapsed_ms: 1000,
                duration_ms: None,
            };
            jukelet_plugin_api::host_events::HostEvents::position_changed(
                &mut host,
                device.clone(),
                current,
                position,
            );
        }
        let answer = self.0.output.play(device.clone(), request);
        if answer.is_ok() {
            self.1.insert(device);
        }
        answer
    }
    fn stop(&mut self, device: String) -> Result<(), Error> {
        self.1.remove(&device);
        self.0.output.stop(device)
    }
    fn pause(&mut self, device: String) -> Result<(), Error> {
        self.0.output.pause(device)
    }
    fn resume(&mut self, device: String) -> Result<(), Error> {
        self.0.output.resume(device)
    }
    fn volume(&mut self, device: String) -> Result<u8, Error> {
        self.0.output.volume(device)
    }
    fn set_volume(&mut self, device: String, percent: u8) -> Result<(), Error> {
        self.0.output.set_volume(device, percent)
    }
    fn join(&mut self, device: String, coordinator: String) -> Result<(), Error> {
        self.0.output.join(device, coordinator)
    }
    fn leave(&mut self, device: String) -> Result<(), Error> {
        self.0.output.leave(device)
    }
}

impl output::Harness for Chatty {
    fn output(&mut self) -> &mut dyn Output {
        self
    }
    fn reported(&mut self) -> Vec<Reported> {
        self.0.reported()
    }
    fn settle(&mut self) {
        self.0.settle();
    }
    fn playable(&mut self, device: &OutputDevice) -> PlayableForm {
        self.0.playable(device)
    }
    fn unacceptable(&mut self, device: &OutputDevice) -> Option<PlayableForm> {
        self.0.unacceptable(device)
    }
    fn take_over(&mut self, device: &OutputDevice) -> bool {
        self.1.remove(&device.id);
        self.0.take_over(device)
    }
    fn regroup_elsewhere(
        &mut self,
        device: &OutputDevice,
        coordinator: Option<&OutputDevice>,
    ) -> bool {
        self.0.regroup_elsewhere(device, coordinator)
    }
    fn hand_over(&mut self, coordinator: &OutputDevice, to: &OutputDevice) -> bool {
        self.0.hand_over(coordinator, to)
    }
    fn remove(&mut self, device: &OutputDevice) -> bool {
        self.0.remove(device)
    }
}

#[test]
fn an_output_may_report_the_position_of_a_request_just_before_it_is_replaced() {
    output::check(&mut Chatty(speakers(), BTreeSet::new()));
}

#[test]
fn the_simulated_transport_moves_one_step_per_tick() {
    let Speakers { mut output, host } = speakers();
    let jack = || String::from("jack");
    output
        .play(
            jack(),
            PlayRequest {
                play: 1,
                form: file("a.mp3"),
                title: "A story".into(),
                start_ms: 0,
                account: None,
            },
        )
        .unwrap();
    assert_eq!(host.take(), [], "nothing happens until time passes");

    let changed = |play, state| Reported::TransportChanged {
        device: jack(),
        play,
        state,
    };
    assert!(output.tick());
    assert_eq!(host.take(), [changed(1, Transport::Transitioning)]);
    assert!(output.tick());
    let start = Reported::PositionChanged {
        device: jack(),
        play: 1,
        position: Position {
            elapsed_ms: 0,
            duration_ms: None,
        },
    };
    assert_eq!(host.take(), [changed(1, Transport::Playing), start]);
    assert!(
        !output.tick(),
        "a playing device has nothing more to report"
    );

    // A file comes to its end.
    output.finish("jack").unwrap();
    assert_eq!(host.take(), [changed(1, Transport::Stopped)]);

    // A request that is replaced before it started still ends.
    output
        .play(
            jack(),
            PlayRequest {
                play: 2,
                form: file("a.mp3"),
                title: "A story".into(),
                start_ms: 0,
                account: None,
            },
        )
        .unwrap();
    output.tick();
    output
        .play(
            jack(),
            PlayRequest {
                play: 3,
                form: file("b.mp3"),
                title: "A story".into(),
                start_ms: 0,
                account: None,
            },
        )
        .unwrap();
    while output.tick() {}
    let reported = host.take();
    let transport: Vec<_> = (reported.iter())
        .filter(|report| matches!(report, Reported::TransportChanged { .. }))
        .cloned()
        .collect();
    assert_eq!(
        transport,
        [
            changed(2, Transport::Transitioning),
            changed(2, Transport::Stopped),
            changed(3, Transport::Transitioning),
            changed(3, Transport::Playing),
        ]
    );
}

#[test]
fn a_simulated_device_keeps_its_volume_and_reports_it() {
    let Speakers { mut output, host } = speakers();
    let jack = || String::from("jack");
    assert_eq!(output.volume(jack()), Ok(START_VOLUME));
    output.set_volume(jack(), 45).unwrap();
    assert_eq!(output.volume(jack()), Ok(45));
    // A host sends no more than 100; if one does, all of it is all there is.
    output.set_volume(jack(), 250).unwrap();
    assert_eq!(
        host.take(),
        [
            Reported::VolumeChanged {
                device: jack(),
                percent: 45
            },
            Reported::VolumeChanged {
                device: jack(),
                percent: 100
            },
        ]
    );
    assert_eq!(
        output.volume("browser".into()),
        Err(jukelet_plugin_api::types::Error::NotSupported),
        "the browser declares no volume"
    );
}

#[test]
fn a_form_in_an_encoding_the_device_does_not_list_is_refused() {
    let Speakers { mut output, .. } = speakers();
    let request = |form| PlayRequest {
        play: 1,
        form,
        title: "Radio".into(),
        start_ms: 0,
        account: None,
    };
    assert_eq!(
        output.play(
            "jack".into(),
            request(flac("http://stream.example/radio.flac"))
        ),
        Err(jukelet_plugin_api::types::Error::NotSupported)
    );
    // One that does not say how it is stored is taken, and may fail when it plays.
    assert_eq!(
        output.play(
            "jack".into(),
            request(stream("http://stream.example/radio"))
        ),
        Ok(())
    );
}

/// Where a request began is said when it first plays, and not again when it goes on after a pause, which would move
/// the listener back there (asked by the review of D2).
#[test]
fn where_a_request_began_is_said_once() {
    let Speakers { mut output, host } = speakers();
    let request = PlayRequest {
        play: 3,
        form: stream("http://files.example/story.mp3"),
        title: "Story".into(),
        start_ms: 52_000,
        account: None,
    };
    output.play("jack".into(), request).unwrap();
    while output.tick() {}
    let began = |reported: Vec<Reported>| -> Vec<u64> {
        (reported.into_iter())
            .filter_map(|report| match report {
                Reported::PositionChanged { position, .. } => Some(position.elapsed_ms),
                _ => None,
            })
            .collect()
    };
    assert_eq!(began(host.take()), [52_000]);
    output.pause("jack".into()).unwrap();
    output.resume("jack".into()).unwrap();
    while output.tick() {}
    assert_eq!(began(host.take()), Vec::<u64>::new());
}

// --- Surface ----------------------------------------------------------------------------------------------

struct Decks {
    surface: VirtualSurface,
    host: Recorder,
}

fn decks() -> Decks {
    let device = |id: &str, rows, columns, size| SurfaceDevice {
        id: id.into(),
        name: id.to_uppercase(),
        keys: KeyGrid {
            rows,
            columns,
            image_width: size,
            image_height: size,
        },
    };
    let host = Recorder::new();
    let devices = vec![
        device("mini", 2, 3, 72),
        device("xl", 4, 8, 96),
        device("button", 1, 1, 1),
    ];
    Decks {
        surface: VirtualSurface::new(devices, Box::new(host.clone())),
        host,
    }
}

impl surface::Harness for Decks {
    fn surface(&mut self) -> &mut dyn Surface {
        &mut self.surface
    }

    fn reported(&mut self) -> Vec<Reported> {
        self.host.take()
    }

    fn press(&mut self, device: &SurfaceDevice, row: u8, column: u8) -> bool {
        self.surface
            .press(&device.id, row, column)
            .expect("the suite presses a key that exists");
        true
    }
}

#[test]
fn the_virtual_surface_passes_the_surface_suite() {
    surface::check(&mut decks());
}

#[test]
fn the_virtual_surface_remembers_its_brightness() {
    let mut decks = decks();
    assert_eq!(decks.surface.brightness("xl"), Some(100), "until told");
    decks.surface.set_brightness("xl".into(), 15).unwrap();
    assert_eq!(decks.surface.brightness("xl"), Some(15));
    assert_eq!(decks.surface.brightness("mini"), Some(100), "each its own");
    // A host sends no more than 100; if one does, all of it is all there is.
    decks.surface.set_brightness("xl".into(), 250).unwrap();
    assert_eq!(decks.surface.brightness("xl"), Some(100));
    assert_eq!(decks.surface.brightness("nobody"), None);
}

#[test]
fn the_virtual_surface_remembers_what_it_shows() {
    let Decks { mut surface, .. } = decks();
    let image = |shade| Image {
        width: 72,
        height: 72,
        rgb: vec![shade; 72 * 72 * 3],
    };
    assert_eq!(surface.image("mini", 1, 2), None, "a new surface is dark");

    surface
        .set_key_image("mini".into(), 1, 2, image(10))
        .unwrap();
    surface
        .set_key_image("mini".into(), 1, 2, image(20))
        .unwrap();
    assert_eq!(
        surface.image("mini", 1, 2),
        Some(&image(20)),
        "the last image is the one shown"
    );
    assert_eq!(surface.image("mini", 0, 0), None);
    assert_eq!(
        surface.image("mini", 2, 0),
        None,
        "a key the grid does not have"
    );
    assert_eq!((surface.received("mini"), surface.received("xl")), (2, 0));

    surface.clear("mini".into()).unwrap();
    assert_eq!(surface.image("mini", 1, 2), None);
    assert!(
        surface.press("mini", 5, 5).is_err(),
        "there is no such key to press"
    );
}

#[test]
fn a_simulated_device_says_which_request_it_has_and_whether_it_plays() {
    let mut speakers = speakers();
    let output = &mut speakers.output;
    assert_eq!(output.current("jack"), None, "nothing was asked");
    let request = PlayRequest {
        play: 7,
        form: file("/media/story.mp3"),
        title: "Story".into(),
        start_ms: 0,
        account: None,
    };
    output.play("jack".into(), request).unwrap();
    assert_eq!(output.current("jack"), Some((7, false)), "still starting");
    while output.tick() {}
    assert_eq!(output.current("jack"), Some((7, true)));
    output.pause("jack".into()).unwrap();
    assert_eq!(output.current("jack"), Some((7, false)), "paused");
    output.resume("jack".into()).unwrap();
    assert_eq!(output.current("jack"), Some((7, true)));
    output.stop("jack".into()).unwrap();
    assert_eq!(output.current("jack"), None, "stopped");
    assert_eq!(output.current("attic"), None, "no such device");
}

/// An account of a simulated source is signed in through the source, as a person does at a service.
#[test]
fn a_simulated_account_is_signed_in_with_what_its_service_sends_back() {
    use jukelet_plugin_api::source::{AccountState, AuthError, BringBack, Source};
    use jukelet_plugin_api::types::Error;

    let accounts = Accounts::signed_in(&["family", "kids"]);
    let mut source = SimulatedSource::new(catalogue()).with_accounts(accounts.clone());
    accounts.run_out("kids");
    accounts.runs_out_at("family", Some(1_800_000_000));
    accounts.not_kept("family", Some("made up"));
    let family = AccountState {
        account: "family".into(),
        authorised: true,
        expires_at: Some(1_800_000_000),
        not_kept: Some("made up".into()),
        expires_unknown: None,
    };
    let kids_are = |authorised| AccountState {
        account: "kids".into(),
        authorised,
        expires_at: None,
        not_kept: None,
        expires_unknown: None,
    };
    assert_eq!(source.accounts(), Ok(vec![family.clone(), kids_are(false)]));
    // A source that cannot say the day says why in place of the day.
    accounts.runs_out_unknown("family", Some("made up too"));
    let unknown = AccountState {
        expires_at: None,
        expires_unknown: Some("made up too".into()),
        ..family.clone()
    };
    assert_eq!(source.accounts(), Ok(vec![unknown, kids_are(false)]));
    accounts.runs_out_unknown("family", None);
    accounts.runs_out_at("family", Some(1_800_000_000));

    let kids = || "kids".to_owned();
    let state = |number: u32| format!("made-up-state-{number}");
    let before = "https://sign-in.example/authorize?account=kids&state=made-up-state-0";
    assert_eq!(
        source.continue_auth(kids(), Accounts::answer(before)),
        Err(AuthError::NotBegun)
    );
    let begun = source.begin_auth(kids(), state(1)).unwrap();
    assert!(begun.open.starts_with("https://"));
    assert!(begun.open.contains("state=made-up-state-1"));
    assert_eq!(begun.bring_back, BringBack::RedirectedAddress);
    // The answer of another account's sign-in is not this one's, nor one with another state or with no state, nor a
    // code alone; and the sign-in still waits.
    let family_begun = begun.open.replace("account=kids", "account=family");
    for brought in [
        Accounts::answer(&family_begun),
        Accounts::answer(before),
        Accounts::answer(&begun.open).replace("&state=made-up-state-1", ""),
        Accounts::code("kids"),
    ] {
        assert!(
            matches!(
                source.continue_auth(kids(), brought.clone()),
                Err(AuthError::NotTheAnswer(_))
            ),
            "{brought}"
        );
    }
    let signed_in = source
        .continue_auth(kids(), Accounts::answer(&begun.open))
        .unwrap();
    assert_eq!(signed_in.who.as_deref(), Some("simulated kids"));
    assert_eq!(source.accounts(), Ok(vec![family, kids_are(true)]));
    // That the account is signed in stays the answer, whatever is brought, until a sign-in is begun again.
    for brought in [Accounts::answer(&begun.open), "something else".to_owned()] {
        let again = source.continue_auth(kids(), brought).unwrap();
        assert_eq!(again.who.as_deref(), Some("simulated kids"));
    }
    // Not after the account's sign-in ran out: then nothing was begun.
    accounts.run_out("kids");
    assert_eq!(
        source.continue_auth(kids(), Accounts::answer(&begun.open)),
        Err(AuthError::NotBegun)
    );
    accounts.sign_in("kids");
    assert_eq!(
        source.continue_auth(kids(), Accounts::answer(&begun.open)),
        Err(AuthError::NotBegun)
    );
    // The fields of the answer alone, as a page that it was handed on to gives them, with the state.
    source.begin_auth(kids(), state(2)).unwrap();
    let fields = format!("?code={}&state=made-up-state-2", Accounts::code("kids"));
    assert!(source.continue_auth(kids(), fields).is_ok());
    // A refusal ends the sign-in.
    let begun = source.begin_auth(kids(), state(3)).unwrap();
    assert!(matches!(
        source.continue_auth(kids(), Accounts::refusal(&begun.open)),
        Err(AuthError::Refused(_))
    ));
    assert_eq!(
        source.continue_auth(kids(), Accounts::answer(&begun.open)),
        Err(AuthError::NotBegun)
    );
    assert_eq!(
        source.begin_auth("nobody".into(), state(4)),
        Err(Error::NotFound)
    );
    // A source without accounts has no sign-in.
    let mut plain = SimulatedSource::new(catalogue());
    assert_eq!(plain.begin_auth(kids(), state(5)), Err(Error::NotSupported));
    source::check(&mut source, "no-such-item");

    // A source that asks its service says `timeout` meanwhile, and answers when the same is brought again; the
    // suite brings it again.
    accounts.answer_after(2);
    let begun = source.begin_auth(kids(), state(6)).unwrap();
    for _ in 0..2 {
        assert_eq!(
            source.continue_auth(kids(), Accounts::answer(&begun.open)),
            Err(AuthError::Failed(Error::Timeout))
        );
    }
    assert!(
        source
            .continue_auth(kids(), Accounts::answer(&begun.open))
            .is_ok()
    );
    source::check(&mut source, "no-such-item");
}

/// Each account of a simulated source has a library (contract 0.11): what is one account's is listed for it and is
/// not there for another, what is nobody's is everyone's, and an account that is not signed in, or that the source
/// does not have, is told that it needs a sign-in, whatever the others are. The suites hold for such a source.
#[test]
fn a_simulated_source_has_a_library_for_each_account() {
    use jukelet_plugin_api::source::Source;
    use jukelet_plugin_api::tree_provider::TreeProvider;
    use jukelet_plugin_api::types::{Error, Page};

    let library = || {
        vec![
            Node::folder(
                "mixes",
                "Mixes",
                vec![
                    Node::track("mixes/anthem", "Anthem", file("anthem.mp3")),
                    Node::track("mixes/lullaby", "Lullaby", file("lullaby.mp3")).only_for("kids"),
                ],
            ),
            Node::folder(
                "news",
                "News",
                vec![Node::track("news/today", "Today", file("today.mp3"))],
            )
            .only_for("family"),
        ]
    };
    let accounts = Accounts::signed_in(&["family", "kids"]);
    let mut source = SimulatedSource::new(library()).with_accounts(accounts.clone());
    source::check(&mut source, "no-such-item");
    source::check_account_of_a_call(&mut source);
    tree::check(&mut source, "no-such-node");
    tree::check_account_of_a_call(&mut source);

    let page = || Page {
        cursor: None,
        limit: 10,
    };
    let titles = |source: &mut SimulatedSource, id: &str, account: &str| {
        (source.children(id.into(), page(), Some(account.into())))
            .map(|listed| (listed.items.into_iter().map(|item| item.title)).collect::<Vec<_>>())
    };
    let roots = |source: &mut SimulatedSource, account: &str| {
        Source::roots(source, Some(account.into()))
            .map(|roots| (roots.into_iter().map(|item| item.title)).collect::<Vec<_>>())
    };
    assert_eq!(
        roots(&mut source, "family"),
        Ok(vec!["Mixes".into(), "News".into()])
    );
    assert_eq!(roots(&mut source, "kids"), Ok(vec!["Mixes".into()]));
    assert_eq!(
        titles(&mut source, "mixes", "family"),
        Ok(vec!["Anthem".into()])
    );
    assert_eq!(
        titles(&mut source, "mixes", "kids"),
        Ok(vec!["Anthem".into(), "Lullaby".into()])
    );
    // What is another account's is not there, with what is inside it; the tree is the account's too.
    let kids = || Some("kids".to_owned());
    assert_eq!(source.get("news".into(), kids()), Err(Error::NotFound));
    assert_eq!(
        source.get("news/today".into(), kids()),
        Err(Error::NotFound)
    );
    assert_eq!(
        source.forms("news/today".into(), kids()),
        Err(Error::NotFound)
    );
    assert_eq!(
        TreeProvider::roots(&mut source, kids()).map(|roots| roots.len()),
        Ok(1)
    );
    assert_eq!(
        source.entries("news".into(), page(), kids()),
        Err(Error::NotFound)
    );
    assert_eq!(
        source
            .get("news/today".into(), Some("family".into()))
            .map(|item| item.title),
        Ok("Today".into())
    );

    // One account's sign-in runs out: the other's library is as it was.
    accounts.run_out("kids");
    assert_eq!(roots(&mut source, "kids"), Err(Error::AuthorisationNeeded));
    assert_eq!(
        source.get("mixes/anthem".into(), kids()),
        Err(Error::AuthorisationNeeded)
    );
    assert_eq!(
        roots(&mut source, "guests"),
        Err(Error::AuthorisationNeeded)
    );
    source::check_account_of_a_call(&mut source);
    tree::check_account_of_a_call(&mut source);
    assert_eq!(
        roots(&mut source, "family"),
        Ok(vec!["Mixes".into(), "News".into()])
    );
}

/// What a service's terms ask of an item is said with the item wherever it is described (contract 0.11): how it is
/// played and shown, and for how long a host may keep it.
#[test]
fn a_simulated_source_says_what_the_terms_of_its_service_ask() {
    use jukelet_plugin_api::source::Source as _;
    let terms = jukelet_plugin_api::types::ContentPolicy {
        no_overlap: true,
        no_alarm: true,
        metadata_required: true,
        artwork_as_given: true,
    };
    let mut source = SimulatedSource::new(vec![Node::folder(
        "album",
        "An album",
        vec![
            Node::track("album/1", "First", stream("http://files/1.mp3"))
                .with_policy(terms)
                .kept_for(24 * 3600),
            Node::track("album/2", "Second", stream("http://files/2.mp3")).kept_for(0),
        ],
    )]);
    source::check(&mut source, "no-such-item");
    let first = source.get("album/1".into(), None).unwrap();
    assert_eq!((first.policy, first.cache_for), (terms, Some(24 * 3600)));
    let second = source.get("album/2".into(), None).unwrap();
    assert_eq!(second.policy, Default::default());
    assert_eq!(second.cache_for, Some(0));
    // An item that says nothing asks for nothing, and is kept by the host's own rule.
    let album = source.get("album".into(), None).unwrap();
    assert_eq!((album.policy, album.cache_for), (Default::default(), None));
}

// --- The integration ------------------------------------------------------------------------------------------

/// The simulated integration with the host's side that remembers what it asked.
struct Bridge {
    integration: SimulatedIntegration,
    host: Asking,
}

fn bridge() -> Bridge {
    let host = Asking::new();
    Bridge {
        integration: SimulatedIntegration::new(Box::new(host.clone())),
        host,
    }
}

impl integration::Harness for Bridge {
    fn integration(&mut self) -> &mut dyn Integration {
        &mut self.integration
    }

    fn asked(&mut self) -> Vec<Asked> {
        self.host.take()
    }

    fn settle(&mut self) {
        self.integration.poll();
    }

    /// Its service asks what an output plays.
    fn provoke(&mut self) -> bool {
        (self.integration).send(
            Kind::Query,
            "playback.now-playing",
            r#"{"output":"made-up-speaker"}"#,
        );
        true
    }
}

#[test]
fn the_simulated_integration_passes_the_integration_suite() {
    integration::check(&mut bridge());
}

/// What its service asks for is asked of the node at its next turn, and each answer is kept with its request; an
/// answer to a number it did not ask is passed over, as is one it was answered already.
#[test]
fn the_simulated_integration_asks_at_its_turn_and_keeps_the_answers() {
    let Bridge {
        mut integration,
        host,
    } = bridge();
    integration.send(
        Kind::Command,
        "playback.stop",
        r#"{"output":"made-up-speaker"}"#,
    );
    integration.send(
        Kind::Query,
        "station.profile",
        r#"{"station":"made-up-room"}"#,
    );
    assert_eq!(host.take(), [], "nothing is asked before its turn");
    integration.poll();
    let asked = host.take();
    let named: Vec<(u64, Kind, &str)> = (asked.iter())
        .map(|asked| (asked.request, asked.kind, asked.name.as_str()))
        .collect();
    assert_eq!(
        named,
        [
            (1, Kind::Command, "playback.stop"),
            (2, Kind::Query, "station.profile")
        ]
    );
    assert_eq!(integration.waiting(), 2);
    integration.answered(2, Err("refused".into()));
    integration.answered(7, Ok("null".into()));
    integration.answered(1, Ok("null".into()));
    integration.answered(1, Ok("again".into()));
    assert_eq!(
        integration.take_answers(),
        [
            (2, "station.profile".into(), Err("refused".into())),
            (1, "playback.stop".into(), Ok("null".into())),
        ]
    );
    assert_eq!(integration.waiting(), 0);
    integration.changed(integration::EVENTS[1].into());
    assert_eq!(integration.take_changes(), [integration::EVENTS[1]]);
}
