//! Core scenarios for playback: flow 1, from a key press to the output playing (`docs/architecture/flows.md`).

use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, Refusal, Setup, SurfaceId, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::Item;
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Form, NotPlayable, Plan, Scheme, Transformer};
use jukelet_domain::screen::{Placement, Screen};

const DECK: SurfaceId = SurfaceId(1);

fn living_room() -> ConfigKey {
    "living-room".parse().unwrap()
}

fn item(kind: &str, external: &str, title: &str, forms: Vec<Form>) -> Item {
    Item {
        id: ItemId::derive(&kind.parse().unwrap(), external),
        title: title.into(),
        forms,
    }
}

fn bookworm() -> Item {
    let path = "stories/bookworm.mp3";
    item(
        "local-files",
        path,
        "Mól książkowy",
        vec![Form::LocalFile { path: path.into() }],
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
        }],
    )
}

fn album() -> Item {
    let uri = "spotify:album:4aawyAB9vmqN3uQ7FjRGTy";
    let form = Form::ServiceUri {
        service: "spotify".parse().unwrap(),
        uri: uri.into(),
    };
    item("spotify", uri, "Global Warming", vec![form])
}

/// An item that a placement shows but the node does not know.
fn missing() -> ItemId {
    ItemId::derive(&"local-files".parse().unwrap(), "deleted.mp3")
}

/// A node with four tiles in a row: a file, a radio station, an album and a deleted file.
fn node() -> Core {
    let placements = [bookworm().id, radio().id, album().id, missing()]
        .into_iter()
        .enumerate()
        .map(|(index, id)| Placement {
            key: format!("tile-{index}").parse().unwrap(),
            order: index as i32,
            label: String::new(),
            icon: None,
            item: Some(id),
        });
    Core::new(Setup {
        home: Screen::new("home".parse().unwrap(), "Start", placements).unwrap(),
        items: vec![bookworm(), radio(), album()],
        default_output: living_room(),
        transformers: vec![Transformer::FileServer, Transformer::StreamProxy],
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
    let mut core = node();
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 3).unwrap(),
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

fn changed(item: &Item, state: Transport) -> Vec<Output> {
    vec![Output::Event(Event::PlaybackChanged {
        output: living_room(),
        item: item.id,
        state,
    })]
}

fn refused(item: ItemId, reason: Refusal) -> Vec<Output> {
    vec![Output::Event(Event::PlayRefused {
        surface: DECK,
        item,
        reason,
    })]
}

#[test]
fn a_press_on_a_tile_plays_its_item_on_the_default_output() {
    let mut core = with_deck_and_speaker();

    // The speaker fetches plain HTTP, so the stream is handed over as it is.
    let form = radio().forms[0].clone();
    assert_eq!(
        core.step(press(1)),
        [
            Output::Event(Event::PlayRequested {
                surface: DECK,
                output: living_room(),
                item: radio().id
            }),
            Output::Effect(Effect::Play {
                output: living_room(),
                play: PlayId(1),
                item: radio().id,
                plan: Plan { form, via: None },
            }),
        ]
    );

    // The output reports as the stream starts, and later that it ended.
    assert_eq!(
        core.step(report(1, Transport::Transitioning)),
        changed(&radio(), Transport::Transitioning)
    );
    assert_eq!(
        core.step(report(1, Transport::Playing)),
        changed(&radio(), Transport::Playing)
    );
    assert_eq!(
        core.step(report(1, Transport::Paused)),
        changed(&radio(), Transport::Paused)
    );
    assert_eq!(
        core.step(report(1, Transport::Stopped)),
        changed(&radio(), Transport::Stopped)
    );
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
fn what_cannot_be_played_is_refused_with_the_reason() {
    let mut core = with_deck_and_speaker();
    let not_playable = NotPlayable::ServiceNotSupported {
        service: "spotify".parse().unwrap(),
    };
    assert_eq!(
        core.step(press(2)),
        refused(album().id, Refusal::NotPlayable(not_playable))
    );
    assert_eq!(
        core.step(press(3)),
        refused(missing(), Refusal::UnknownItem)
    );
    // A refusal changes nothing: the output is still free.
    assert_eq!(core.step(report(1, Transport::Playing)), []);
}

#[test]
fn nothing_plays_without_the_output() {
    let mut core = node();
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 3).unwrap(),
    });
    let unavailable = Refusal::OutputUnavailable {
        output: living_room(),
    };
    assert_eq!(
        core.step(press(1)),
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
    assert_eq!(core.step(press(1)), refused(radio().id, unavailable));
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

    // The speaker ends the radio stream before it starts the file. That is not the end of the file.
    assert_eq!(core.step(report(1, Transport::Stopped)), []);
    assert_eq!(
        core.step(report(2, Transport::Transitioning)),
        changed(&bookworm(), Transport::Transitioning)
    );
    assert_eq!(
        core.step(report(2, Transport::Playing)),
        changed(&bookworm(), Transport::Playing)
    );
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
fn an_output_that_comes_back_starts_with_nothing_playing() {
    let mut core = with_deck_and_speaker();
    core.step(press(1));
    core.step(report(1, Transport::Playing));

    assert_eq!(
        core.step(Input::OutputDetached {
            output: living_room()
        }),
        [Output::Event(Event::OutputDetached {
            output: living_room()
        })]
    );
    assert_eq!(
        core.step(Input::OutputDetached {
            output: living_room()
        }),
        []
    );
    assert_eq!(core.step(report(1, Transport::Paused)), []);

    core.step(Input::OutputAttached {
        output: living_room(),
        accepts: speaker(),
    });
    assert_eq!(core.step(report(1, Transport::Playing)), []);
    // Requests keep their numbers across the gap.
    let outputs = core.step(press(1));
    assert!(matches!(
        outputs.last(),
        Some(Output::Effect(Effect::Play {
            play: PlayId(2),
            ..
        }))
    ));
}
