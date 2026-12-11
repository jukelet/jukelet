//! Favourites through a node that keeps its state (F-ACT-14; D66, D68): the key of favourites marks what plays for the
//! active profile, the node keeps the mark in its state database, and the API lists favourites and sets them.

mod common;

use common::*;
use jukelet_api::error::ErrorKind;
use jukelet_api::favourite::{Favourite, Favourites, SetFavourite};
use jukelet_core::Event;
use jukelet_domain::id::ConfigKey;
use jukelet_host::caller::Caller;
use jukelet_host::node::Node;
use jukelet_host::storage::SqliteStore;
use std::path::{Path, PathBuf};

fn folder(test: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("favourites")
        .join(test);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// The common household with the key of favourites after its four items: the second key of the second row.
fn household_at(folder: &Path) -> (Node, Simulators) {
    let document = HOUSEHOLD.replacen(
        "label: \"Missing\" }\n",
        "label: \"Missing\" }\n      heart: { order: 50, action: favourite.toggle }\n",
        1,
    );
    assert_ne!(document, HOUSEHOLD, "the heart is added");
    let config = jukelet_host::config::parse(&document, "home.yaml").unwrap();
    let plugins = Simulators::default();
    let store = Box::new(SqliteStore::open(folder.join("state.db")).unwrap());
    let node =
        Node::start_keeping(folder, store, &config, &plugins, None).expect("the node starts");
    (node, plugins)
}

fn press(node: &mut Node, plugins: &Simulators, row: u8, column: u8) -> Vec<Event> {
    let surface = plugins.surface.borrow().clone().expect("the deck is there");
    surface.borrow_mut().press("deck", row, column).unwrap();
    node.pump();
    node.take_events()
}

fn favourites(node: &Node, profile: &str) -> Vec<Favourite> {
    node.favourites(
        &Caller::local(),
        &Favourites {
            profile: profile.parse().unwrap(),
        },
    )
    .expect("the profile is there")
    .favourites
}

#[test]
fn a_favourite_marked_on_the_deck_is_kept_across_a_restart_and_listed_by_the_api() {
    let folder = folder("restart");
    let family: ConfigKey = "family".parse().unwrap();
    let (mut node, plugins) = household_at(&folder);
    press(&mut node, &plugins, 0, 0);
    let events = press(&mut node, &plugins, 1, 1);
    assert!(
        events.contains(&Event::FavouriteChanged {
            profile: family.clone(),
            item: item("sam/1"),
            favourite: true,
        }),
        "{events:?}"
    );
    node.shut_down();
    drop(node);

    let (mut node, _plugins) = household_at(&folder);
    assert_eq!(
        favourites(&node, "family"),
        [Favourite {
            item: item("sam/1"),
            title: Some("Wielki pożar".into()),
        }]
    );
    node.set_favourite(
        &Caller::local(),
        &SetFavourite {
            profile: family.clone(),
            item: item("trojka"),
            favourite: true,
        },
    )
    .expect("the radio is marked");
    assert_eq!(
        (favourites(&node, "family").into_iter())
            .map(|favourite| favourite.item)
            .collect::<Vec<_>>(),
        [item("trojka"), item("sam/1")]
    );
    node.set_favourite(
        &Caller::local(),
        &SetFavourite {
            profile: family,
            item: item("sam/1"),
            favourite: false,
        },
    )
    .expect("the mark is taken away");
    assert_eq!(favourites(&node, "family").len(), 1);
}

#[test]
fn the_api_refuses_an_unknown_profile_and_marking_an_unknown_item() {
    let folder = folder("refused");
    let (mut node, _plugins) = household_at(&folder);
    let error = node
        .favourites(
            &Caller::local(),
            &Favourites {
                profile: "nobody".parse().unwrap(),
            },
        )
        .unwrap_err();
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Validation, Some("no-such-profile"))
    );
    let unknown = item("nowhere");
    let error = node
        .set_favourite(
            &Caller::local(),
            &SetFavourite {
                profile: "family".parse().unwrap(),
                item: unknown,
                favourite: true,
            },
        )
        .unwrap_err();
    assert_eq!(error.reason.as_deref(), Some("unknown-item"));
    // Taking a mark away from an item the node does not know is allowed, and changes nothing here.
    node.set_favourite(
        &Caller::local(),
        &SetFavourite {
            profile: "family".parse().unwrap(),
            item: unknown,
            favourite: false,
        },
    )
    .expect("nothing to take away is not an error");
}
