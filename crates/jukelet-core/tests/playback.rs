//! Core scenarios for playback: flow 1, from a key press to the output playing (`docs/architecture/flows.md`).

use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, Refusal, Setup, StationSetup, SurfaceId, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::Item;
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, NotPlayable, Plan, Scheme, Transformer};
use jukelet_domain::screen::{Placement, Screen, Target};
use jukelet_domain::tile::Live;
use jukelet_domain::tile::{Badge, BadgeKind, Corner};
use std::collections::BTreeMap;

const DECK: SurfaceId = SurfaceId(1);

fn living_room() -> ConfigKey {
    "living-room".parse().unwrap()
}

fn item(kind: &str, external: &str, title: &str, forms: Vec<Form>) -> Item {
    Item {
        id: ItemId::derive(&kind.parse().unwrap(), external),
        title: title.into(),
        forms,
        item_type: None,
        has_children: false,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

fn bookworm() -> Item {
    let path = "stories/bookworm.mp3";
    item(
        "local-files",
        path,
        "Mól książkowy",
        vec![Form::LocalFile {
            path: path.into(),
            encoding: Encoding::default(),
        }],
    )
}

fn radio() -> Item {
    let url = "//stream.example/trojka.aac";
    item(
        "radio",
        "trojka",
        "Trójka",
        vec![Form::HttpStream {
            scheme: Scheme::Http,
            url: url.into(),
            encoding: Encoding::default(),
            live: true,
        }],
    )
}

fn album() -> Item {
    let uri = "spotify:album:0000000000000000000L01";
    let form = Form::ServiceUri {
        service: "spotify".parse().unwrap(),
        uri: uri.into(),
    };
    item("spotify", uri, "An Album", vec![form])
}

/// An item that a placement shows but the node does not know.
fn missing() -> ItemId {
    ItemId::derive(&"local-files".parse().unwrap(), "deleted.mp3")
}

/// A node with four tiles in a row: a file, a radio station, an album and a deleted file.
fn node() -> Core {
    node_of(vec![bookworm(), radio(), album()])
}

/// The same node, knowing `items`.
fn node_of(items: Vec<Item>) -> Core {
    let placements = [bookworm().id, radio().id, album().id, missing()]
        .into_iter()
        .enumerate()
        .map(|(index, id)| Placement {
            key: format!("tile-{index}").parse().unwrap(),
            order: index as i32,
            label: String::new(),
            icon: None,
            target: Some(Target::Item(id)),
            gestures: Default::default(),
        });
    Core::new(Setup {
        rules: Default::default(),
        stations: vec![StationSetup {
            key: "home".parse().unwrap(),
            profiles: Profiles::one(Profile::new(
                "family".parse().unwrap(),
                "Family",
                "home".parse().unwrap(),
            )),
            output: living_room(),
            light: None,
        }],
        screens: BTreeMap::from([(
            "home".parse().unwrap(),
            Screen::new("home".parse().unwrap(), "Start", placements).unwrap(),
        )]),
        items,
        transformers: vec![Transformer::FileServer, Transformer::StreamProxy],
        behaviours: Default::default(),
        household_slots: Vec::new(),
        finished_rule: Default::default(),
        gestures: Default::default(),
        series: Vec::new(),
        collections: Vec::new(),
        trees: Vec::new(),
        modes: Vec::new(),
        output_accounts: Default::default(),
    })
}

/// A speaker on the network: it fetches plain HTTP and nothing else.
fn speaker() -> Accepts {
    Accepts {
        schemes: vec![Scheme::Http],
        ..Accepts::default()
    }
}

fn with_deck_and_speaker() -> Core {
    attached(node())
}

/// `core` with the deck and the speaker attached.
fn attached(mut core: Core) -> Core {
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 3).unwrap(),
        name: format!("{:?}", DECK),
        station: "home".parse().unwrap(),
    });
    core.step(Input::OutputAttached {
        output: living_room(),
        accepts: speaker(),
    });
    core
}

fn press(key: usize) -> Input {
    Input::KeyPressed { surface: DECK, key }
}

fn report(play: u64, state: Transport) -> Input {
    Input::TransportChanged {
        output: living_room(),
        play: PlayId(play),
        state,
    }
}

fn changed(item: &Item, state: Transport) -> Vec<Event> {
    vec![Event::PlaybackChanged {
        output: living_room(),
        item: item.id,
        state,
    }]
}

fn refused(item: ItemId, reason: Refusal) -> Vec<Event> {
    vec![Event::PlayRefused {
        surface: Some(DECK),
        item,
        reason,
    }]
}

fn events(outputs: &[Output]) -> Vec<Event> {
    outputs
        .iter()
        .filter_map(|output| match output {
            Output::Event(event) => Some(event.clone()),
            _ => None,
        })
        .collect()
}

/// The live states of the four tiles, if these outputs send tiles to the deck.
fn lives(outputs: &[Output]) -> Option<[Live; 4]> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles {
            surface: DECK,
            tiles,
            ..
        }) => Some([tiles[0].live, tiles[1].live, tiles[2].live, tiles[3].live]),
        _ => None,
    })
}

const IDLE: [Live; 4] = [Live::Idle; 4];

/// The badges of each tile the deck was shown.
fn badges(outputs: &[Output]) -> Option<Vec<Vec<Badge>>> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles {
            surface: DECK,
            tiles,
            ..
        }) => Some(tiles.iter().map(|tile| tile.badges.clone()).collect()),
        _ => None,
    })
}

fn only(key: usize, live: Live) -> Option<[Live; 4]> {
    let mut lives = IDLE;
    lives[key] = live;
    Some(lives)
}

#[test]
fn a_press_on_a_tile_plays_its_item_and_the_tile_follows_the_output() {
    let mut core = with_deck_and_speaker();

    // The press is answered with the event, the feedback on the tile, and the request to the output, in this
    // order. The speaker fetches plain HTTP, so the stream is handed over as it is.
    let outputs = core.step(press(1));
    assert_eq!(
        events(&outputs),
        [Event::PlayRequested {
            surface: Some(DECK),
            output: living_room(),
            item: radio().id
        }]
    );
    assert!(matches!(
        outputs[1],
        Output::Effect(Effect::ShowTiles { .. })
    ));
    assert_eq!(lives(&outputs), only(1, Live::Starting));
    assert_eq!(
        outputs[2],
        Output::Effect(Effect::Play {
            output: living_room(),
            play: PlayId(1),
            item: radio().id,
            plan: Plan {
                form: radio().forms[0].clone(),
                via: None
            },
            start_ms: 0,
            account: None,
        })
    );
    assert_eq!(outputs.len(), 3);

    // The output reports as the stream starts, and later that it ended.
    let transitioning = core.step(report(1, Transport::Transitioning));
    assert_eq!(
        events(&transitioning),
        changed(&radio(), Transport::Transitioning)
    );
    assert_eq!(
        lives(&transitioning),
        None,
        "the tile already shows that it is starting"
    );

    let playing = core.step(report(1, Transport::Playing));
    assert_eq!(events(&playing), changed(&radio(), Transport::Playing));
    assert_eq!(lives(&playing), only(1, Live::Playing));

    let paused = core.step(report(1, Transport::Paused));
    assert_eq!(lives(&paused), only(1, Live::Paused));

    let stopped = core.step(report(1, Transport::Stopped));
    assert_eq!(events(&stopped), changed(&radio(), Transport::Stopped));
    assert_eq!(lives(&stopped), Some(IDLE));

    assert_eq!(
        core.step(report(1, Transport::Playing)),
        [],
        "the request has ended"
    );
}

#[test]
fn a_local_file_goes_to_a_network_speaker_through_the_file_server() {
    let mut core = with_deck_and_speaker();
    let outputs = core.step(press(0));
    let Some(Output::Effect(Effect::Play { plan, .. })) = outputs.last() else {
        panic!("the press plays: {outputs:?}")
    };
    assert_eq!(plan.via, Some(Transformer::FileServer));
    assert_eq!(plan.form, bookworm().forms[0]);
}

#[test]
fn what_cannot_be_played_is_refused_with_the_reason_and_marked_on_the_tile() {
    let mut core = with_deck_and_speaker();
    // The speaker has no client of the album's service: the tile says before a press that the album is unavailable
    // here (F-OUT-5), as the tile of an item that its source does not have does. A speaker that declares the service
    // takes the mark away, and one that no longer does brings it back.
    let unavailable = |outputs: &[Output]| {
        let badges = badges(outputs).expect("the tiles are shown again");
        let marked = |key: usize| {
            badges[key]
                .iter()
                .any(|badge| badge.kind == BadgeKind::Unavailable)
        };
        (marked(1), marked(2))
    };
    let with_service = Accepts {
        services: vec!["spotify".parse().unwrap()],
        ..speaker()
    };
    let declared = core.step(Input::OutputDeclared {
        output: living_room(),
        accepts: with_service,
    });
    assert_eq!(unavailable(&declared), (false, false));
    let again = core.step(Input::OutputDeclared {
        output: living_room(),
        accepts: speaker(),
    });
    assert_eq!(unavailable(&again), (false, true));
    let not_playable = NotPlayable::ServiceNotSupported {
        service: "spotify".parse().unwrap(),
    };
    let album_refused = core.step(press(2));
    assert_eq!(
        events(&album_refused),
        refused(album().id, Refusal::NotPlayable(not_playable))
    );
    assert_eq!(lives(&album_refused), only(2, Live::Refused));

    // The mark moves with the next refusal: an item the node does not know is asked of its host first (D230), and
    // refused when the host has no description of it either.
    assert!(
        core.step(press(3))
            .contains(&Output::Effect(Effect::DescribeItem {
                surface: DECK,
                item: missing()
            }))
    );
    let missing_refused = core.step(Input::ItemDescribed {
        surface: DECK,
        item: missing(),
        refused: None,
    });
    assert_eq!(
        events(&missing_refused),
        refused(missing(), Refusal::UnknownItem)
    );
    assert_eq!(lives(&missing_refused), only(3, Live::Refused));

    // A refusal changes nothing else: the output is still free.
    assert_eq!(core.step(report(1, Transport::Playing)), []);

    // The next press on the surface clears the mark, also a press that does nothing.
    let cleared = core.step(press(5));
    assert_eq!(events(&cleared), []);
    assert_eq!(lives(&cleared), Some(IDLE));
}

/// An album that its source also offers whole, at a service the speaker has no client of, is not judged by that form:
/// a press on it leads to its entries (D74), so its tile has no mark and the press is not refused. As a track, the
/// same form is unavailable.
#[test]
fn a_container_the_output_does_not_play_whole_is_not_marked_unavailable() {
    let whole = Item {
        has_children: true,
        ..album()
    };
    let mut core = node_of(vec![bookworm(), radio(), whole]);
    core.step(Input::OutputAttached {
        output: living_room(),
        accepts: speaker(),
    });
    let shown = core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 3).unwrap(),
        name: format!("{:?}", DECK),
        station: "home".parse().unwrap(),
    });
    let badges = badges(&shown).expect("the tiles are shown");
    assert_eq!(badges[2], [], "the album is entered, not refused");
    assert_eq!(
        badges[3].len(),
        1,
        "what the source does not have is marked"
    );
    assert!(
        matches!(core.plan(&living_room(), album().id), Some(Err(_))),
        "the output does not play it whole"
    );
    assert!(core.opens(album().id) && !core.opens(radio().id));
    let pressed = core.step(press(2));
    assert!(
        !events(&pressed)
            .iter()
            .any(|event| matches!(event, Event::PlayRefused { .. })),
        "{pressed:?}"
    );
    assert_ne!(lives(&pressed), only(2, Live::Refused));
}

/// What an output plays of an item is said of the two declarations alone: a connection that is away changes what a
/// press does and the tile's mark, and not the plan, so the matrix made of plans reads the same online and offline.
#[test]
fn the_plan_of_an_item_does_not_change_with_the_connections() {
    // An episode at a service on the internet that the node also keeps as a file: a press takes the file while the
    // internet is away, and the plan names the form the source prefers all the same.
    let episode = item(
        "podcasts",
        "episode",
        "Episode",
        vec![
            Form::HttpStream {
                scheme: Scheme::Https,
                url: "//podcasts.example/episode.mp3".into(),
                encoding: Encoding::default(),
                live: false,
            },
            Form::LocalFile {
                path: "kept/episode.mp3".into(),
                encoding: Encoding::default(),
            },
        ],
    );
    let mut core = attached(node_of(vec![bookworm(), radio(), album(), episode.clone()]));
    let plans = |core: &Core| {
        [bookworm().id, radio().id, album().id, episode.id, missing()]
            .map(|item| core.plan(&living_room(), item))
    };
    let online = plans(&core);
    assert!(matches!(
        &online,
        [
            Some(Ok(_)),
            Some(Ok(_)),
            Some(Err(_)),
            Some(Ok(Plan {
                via: Some(Transformer::StreamProxy),
                ..
            })),
            None
        ]
    ));
    core.step(Input::Connectivity {
        network: true,
        internet: false,
        unreached: vec![bookworm().id],
    });
    assert_eq!(plans(&core), online);
    assert_eq!(core.plan(&"elsewhere".parse().unwrap(), radio().id), None);
}

#[test]
fn a_refusal_does_not_hide_what_is_playing() {
    let mut core = with_deck_and_speaker();
    core.step(press(1));
    core.step(report(1, Transport::Playing));

    let outputs = core.step(press(2));
    assert_eq!(
        lives(&outputs),
        Some([Live::Idle, Live::Playing, Live::Refused, Live::Idle])
    );
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Effect(Effect::Play { .. })))
    );
}

#[test]
fn nothing_plays_without_the_output() {
    let mut core = node();
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 3).unwrap(),
        name: format!("{:?}", DECK),
        station: "home".parse().unwrap(),
    });
    let unavailable = Refusal::OutputUnavailable {
        output: living_room(),
    };
    assert_eq!(
        events(&core.step(press(1))),
        refused(radio().id, unavailable.clone())
    );

    // Another output does not stand in for the default one.
    let kitchen: ConfigKey = "kitchen".parse().unwrap();
    assert_eq!(
        core.step(Input::OutputAttached {
            output: kitchen.clone(),
            accepts: speaker()
        }),
        [Output::Event(Event::OutputAttached { output: kitchen })]
    );
    assert_eq!(
        events(&core.step(press(1))),
        refused(radio().id, unavailable)
    );
}

#[test]
fn a_new_press_replaces_what_plays_and_old_reports_are_ignored() {
    let mut core = with_deck_and_speaker();
    core.step(press(1));
    core.step(report(1, Transport::Playing));

    let outputs = core.step(press(0));
    assert!(matches!(
        outputs.last(),
        Some(Output::Effect(Effect::Play {
            play: PlayId(2),
            ..
        }))
    ));
    assert_eq!(
        lives(&outputs),
        only(0, Live::Starting),
        "the radio tile is no longer marked"
    );

    // The speaker ends the radio stream before it starts the file. That is not the end of the file.
    assert_eq!(core.step(report(1, Transport::Stopped)), []);
    let playing = core.step(report(2, Transport::Playing));
    assert_eq!(events(&playing), changed(&bookworm(), Transport::Playing));
    assert_eq!(lives(&playing), only(0, Live::Playing));
}

#[test]
fn reports_about_nothing_jukelet_started_are_not_recorded() {
    let mut core = with_deck_and_speaker();
    // Someone started the speaker from a phone (invariant 10).
    assert_eq!(core.step(report(7, Transport::Playing)), []);
    assert_eq!(
        core.step(Input::TransportChanged {
            output: "kitchen".parse().unwrap(),
            play: PlayId(1),
            state: Transport::Playing
        }),
        [],
        "an output that is not attached"
    );
}

#[test]
fn an_output_that_goes_away_takes_its_mark_with_it() {
    let mut core = with_deck_and_speaker();
    core.step(press(1));
    core.step(report(1, Transport::Playing));

    let detached = core.step(Input::OutputDetached {
        output: living_room(),
    });
    assert_eq!(
        events(&detached),
        [Event::OutputDetached {
            output: living_room()
        }]
    );
    assert_eq!(lives(&detached), Some(IDLE));
    assert_eq!(
        core.step(Input::OutputDetached {
            output: living_room()
        }),
        []
    );
    assert_eq!(core.step(report(1, Transport::Paused)), []);

    // Back again, it starts with nothing playing, and requests keep their numbers across the gap.
    core.step(Input::OutputAttached {
        output: living_room(),
        accepts: speaker(),
    });
    assert_eq!(core.step(report(1, Transport::Playing)), []);
    let outputs = core.step(press(1));
    assert!(matches!(
        outputs.last(),
        Some(Output::Effect(Effect::Play {
            play: PlayId(2),
            ..
        }))
    ));
}

#[test]
fn every_surface_shows_what_is_playing() {
    let mut core = with_deck_and_speaker();
    const REMOTE: SurfaceId = SurfaceId(2);
    core.step(Input::SurfaceAttached {
        surface: REMOTE,
        grid: Grid::new(1, 4).unwrap(),
        name: format!("{:?}", REMOTE),
        station: "home".parse().unwrap(),
    });
    core.step(press(1));
    let playing = core.step(report(1, Transport::Playing));
    let shown_on: Vec<SurfaceId> = playing
        .iter()
        .filter_map(|output| match output {
            Output::Effect(Effect::ShowTiles { surface, tiles, .. }) => {
                assert_eq!(tiles[1].live, Live::Playing);
                Some(*surface)
            }
            _ => None,
        })
        .collect();
    assert_eq!(shown_on, [DECK, REMOTE]);

    // A surface that attaches later sees it too.
    let late = core.step(Input::SurfaceAttached {
        surface: SurfaceId(3),
        grid: Grid::new(2, 3).unwrap(),
        name: format!("{:?}", SurfaceId(3)),
        station: "home".parse().unwrap(),
    });
    let Some(Output::Effect(Effect::ShowTiles { tiles, .. })) = late.last() else {
        panic!("the new surface is shown tiles")
    };
    assert_eq!(tiles[1].live, Live::Playing);
}

#[test]
fn stopping_asks_the_output_and_waits_for_its_report() {
    let mut core = with_deck_and_speaker();
    let stop = || Input::StopRequested {
        output: living_room(),
    };

    // Nothing of Jukelet's plays: there is nothing to stop.
    assert_eq!(core.step(stop()), []);

    core.step(press(1));
    core.step(report(1, Transport::Playing));
    assert_eq!(
        core.step(stop()),
        [Output::Effect(Effect::Stop {
            output: living_room()
        })]
    );
    // Asking is not stopping: the tile changes when the output says it stopped.
    let stopped = core.step(report(1, Transport::Stopped));
    assert_eq!(events(&stopped), changed(&radio(), Transport::Stopped));
    assert_eq!(lives(&stopped), Some(IDLE));
    assert_eq!(
        core.step(stop()),
        [],
        "and then there is nothing left to stop"
    );

    // An item that has not started yet can be stopped too; its start is over at once, without a mark.
    core.step(press(0));
    let outputs = core.step(stop());
    assert_eq!(
        events(&outputs),
        [Event::StartCancelled {
            output: living_room(),
            item: bookworm().id
        }]
    );
    assert_eq!(lives(&outputs), Some(IDLE));
    assert_eq!(
        outputs.last(),
        Some(&Output::Effect(Effect::Stop {
            output: living_room()
        }))
    );
    assert_eq!(
        core.step(Input::StopRequested {
            output: "kitchen".parse().unwrap()
        }),
        [],
        "an output that is not attached"
    );
}

/// An output that declares anew what it accepts while it plays keeps what it plays, which can still be stopped, and a
/// new press is resolved against what it accepts now (found by the review of C7).
#[test]
fn an_output_that_declares_anew_keeps_what_it_plays() {
    let mut core = with_deck_and_speaker();
    core.step(press(1));
    core.step(report(1, Transport::Playing));
    let nothing = Accepts::default();
    let declared = core.step(Input::OutputDeclared {
        output: living_room(),
        accepts: nothing,
    });
    // Nothing is asked of the output; the tiles say that it plays none of the items now (F-OUT-5), and the one that
    // plays goes on showing that.
    assert_eq!(events(&declared), []);
    assert_eq!(declared.len(), 1, "{declared:?}");
    assert_eq!(
        lives(&declared),
        Some([Live::Idle, Live::Playing, Live::Idle, Live::Idle])
    );
    let unavailable = vec![Badge {
        kind: BadgeKind::Unavailable,
        corner: Corner::TopRight,
    }];
    assert_eq!(
        badges(&declared).map(|badges| badges[..3].to_vec()),
        Some(vec![unavailable; 3])
    );
    assert_eq!(
        core.step(Input::StopRequested {
            output: living_room()
        }),
        [Output::Effect(Effect::Stop {
            output: living_room()
        })]
    );
    core.step(report(1, Transport::Stopped));
    let pressed = core.step(press(1));
    assert!(
        matches!(
            events(&pressed)[..],
            [Event::PlayRefused {
                reason: Refusal::NotPlayable(_),
                ..
            }]
        ),
        "{pressed:?}"
    );
}

/// F-TILE-3: the tile of an item that its source does not have says so with a badge on its top right corner, and
/// keeps it while its press is refused; the tiles of items the node knows have none.
#[test]
fn the_tile_of_an_item_its_source_does_not_have_is_marked_unavailable() {
    use jukelet_domain::tile::{Badge, BadgeKind, Corner};

    let badges = |outputs: &[Output]| {
        outputs.iter().find_map(|output| match output {
            Output::Effect(Effect::ShowTiles {
                surface: DECK,
                tiles,
                ..
            }) => Some(
                tiles
                    .iter()
                    .map(|tile| tile.badges.clone())
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
    };
    let unavailable = vec![Badge {
        kind: BadgeKind::Unavailable,
        corner: Corner::TopRight,
    }];
    let mut core = node();
    let shown = core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 3).unwrap(),
        name: format!("{:?}", DECK),
        station: "home".parse().unwrap(),
    });
    assert_eq!(
        badges(&shown),
        Some(vec![
            vec![],
            vec![],
            vec![],
            unavailable.clone(),
            vec![],
            vec![]
        ])
    );
    core.step(press(3));
    let pressed = core.step(Input::ItemDescribed {
        surface: DECK,
        item: missing(),
        refused: None,
    });
    assert_eq!(lives(&pressed), only(3, Live::Refused));
    assert_eq!(badges(&pressed).unwrap()[3], unavailable);
}

/// Connectivity (ADR 0018, NF-OFF-2): while the internet is away, the tiles of items that need it show the offline
/// badge and a press on them is refused at once; a file on the node plays on. An item whose source could not be
/// reached is offline, not unavailable, and so is one the node knows whose source cannot reach it. When the
/// connection is back, the badges go.
#[test]
fn what_needs_a_connection_that_is_away_is_offline_and_refused_at_once() {
    use jukelet_domain::tile::{Badge, BadgeKind, Corner};

    let badges = |outputs: &[Output]| {
        outputs.iter().find_map(|output| match output {
            Output::Effect(Effect::ShowTiles {
                surface: DECK,
                tiles,
                ..
            }) => Some(
                tiles
                    .iter()
                    .map(|tile| tile.badges.clone())
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
    };
    let badge = |kind| {
        vec![Badge {
            kind,
            corner: Corner::TopRight,
        }]
    };
    let mut core = with_deck_and_speaker();
    let away = core.step(Input::Connectivity {
        network: true,
        internet: false,
        unreached: vec![missing()],
    });
    // The radio station that needs the internet, and the item whose source is out of reach; the file plays on, and the
    // album is one the speaker cannot play in any case, which its tile says with or without the internet.
    assert_eq!(
        badges(&away),
        Some(vec![
            vec![],
            badge(BadgeKind::Offline),
            badge(BadgeKind::Unavailable),
            badge(BadgeKind::Offline),
            vec![],
            vec![]
        ])
    );
    for key in [1, 3] {
        let pressed = core.step(press(key));
        assert!(
            pressed.iter().any(|output| matches!(
                output,
                Output::Event(Event::PlayRefused {
                    reason: Refusal::Offline,
                    ..
                })
            )),
            "{pressed:?}"
        );
        assert!(
            !pressed
                .iter()
                .any(|output| matches!(output, Output::Effect(Effect::Play { .. })))
        );
    }
    let file = core.step(press(0));
    assert!(
        file.iter()
            .any(|output| matches!(output, Output::Effect(Effect::Play { .. })))
    );

    // The file, known to the node, as from a cache, whose source says it cannot reach it: offline whatever its forms,
    // as a folder on a drive that is not mounted names files that are not there.
    let unmounted = core.step(Input::Connectivity {
        network: true,
        internet: false,
        unreached: vec![missing(), bookworm().id],
    });
    assert_eq!(badges(&unmounted).unwrap()[0], badge(BadgeKind::Offline));
    let pressed = core.step(press(0));
    assert!(
        pressed.iter().any(|output| matches!(
            output,
            Output::Event(Event::PlayRefused {
                reason: Refusal::Offline,
                ..
            })
        )),
        "{pressed:?}"
    );

    // Back: the station plays again, and the item that is still not known is unavailable.
    let back = core.step(Input::Connectivity {
        network: true,
        internet: true,
        unreached: Vec::new(),
    });
    let shown = badges(&back).expect("the tiles are made again");
    assert_eq!(shown[1], vec![]);
    assert_eq!(shown[3], badge(BadgeKind::Unavailable));

    // Without a network, whatever needs one is offline, whatever the host says of the internet: the station, and the
    // file too, which the speaker would fetch from the node's file server (found by the reviews of A2).
    let none = core.step(Input::Connectivity {
        network: false,
        internet: true,
        unreached: Vec::new(),
    });
    let shown = badges(&none).expect("the tiles are made again");
    assert_eq!(shown[0], badge(BadgeKind::Offline));
    assert_eq!(shown[1], badge(BadgeKind::Offline));
}

/// An item with forms on the internet and on the node plays from the node while the internet is away; one that the
/// speaker can take only through the node's file server is offline without a network (found by the review of A2).
#[test]
fn a_form_that_needs_what_is_away_is_passed_over_and_a_transformer_needs_the_network() {
    let both = item(
        "radio",
        "both",
        "Both",
        vec![
            Form::HttpStream {
                scheme: Scheme::Http,
                url: "http://stream.example.org/a.mp3".into(),
                encoding: Encoding::default(),
                live: false,
            },
            Form::LocalFile {
                path: "stories/a.mp3".into(),
                encoding: Encoding::default(),
            },
        ],
    );
    let placement = |index: i32, id| Placement {
        key: format!("tile-{index}").parse().unwrap(),
        order: index,
        label: String::new(),
        icon: None,
        target: Some(Target::Item(id)),
        gestures: Default::default(),
    };
    let mut core = Core::new(Setup {
        rules: Default::default(),
        stations: vec![StationSetup {
            key: "home".parse().unwrap(),
            profiles: Profiles::one(Profile::new(
                "family".parse().unwrap(),
                "Family",
                "home".parse().unwrap(),
            )),
            output: living_room(),
            light: None,
        }],
        screens: BTreeMap::from([(
            "home".parse().unwrap(),
            Screen::new(
                "home".parse().unwrap(),
                "Start",
                [placement(0, both.id), placement(1, bookworm().id)],
            )
            .unwrap(),
        )]),
        items: vec![both, bookworm()],
        transformers: vec![Transformer::FileServer, Transformer::StreamProxy],
        behaviours: Default::default(),
        household_slots: Vec::new(),
        finished_rule: Default::default(),
        gestures: Default::default(),
        series: Vec::new(),
        collections: Vec::new(),
        trees: Vec::new(),
        modes: Vec::new(),
        output_accounts: Default::default(),
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 3).unwrap(),
        name: format!("{:?}", DECK),
        station: "home".parse().unwrap(),
    });
    core.step(Input::OutputAttached {
        output: living_room(),
        accepts: speaker(),
    });
    core.step(Input::Connectivity {
        network: true,
        internet: false,
        unreached: Vec::new(),
    });
    let pressed = core.step(press(0));
    let form = pressed.iter().find_map(|output| match output {
        Output::Effect(Effect::Play { plan, .. }) => Some(plan.form.clone()),
        _ => None,
    });
    assert!(matches!(form, Some(Form::LocalFile { .. })), "{pressed:?}");

    // Without a network, the speaker cannot fetch the file from the node's file server.
    core.step(Input::Connectivity {
        network: false,
        internet: false,
        unreached: Vec::new(),
    });
    let pressed = core.step(press(1));
    assert!(
        pressed.iter().any(|output| matches!(
            output,
            Output::Event(Event::PlayRefused {
                reason: Refusal::Offline,
                ..
            })
        )),
        "{pressed:?}"
    );
}
