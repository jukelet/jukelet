//! Private profiles through the API (F-PRF-3, C-04, threat model 4.8): a caller that may see one corrects it as any
//! other profile.

mod common;

use common::*;
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::favourite::{Favourite, Favourites, SetFavourite};
use jukelet_api::rules::Reset;
use jukelet_api::series::Finish;
use jukelet_domain::id::ConfigKey;
use jukelet_host::caller::{Caller, Role};
use std::collections::BTreeSet;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

/// The common household with Mia, whom the station offers, and Dad's private profile, which no station offers.
fn home() -> Household {
    let document = HOUSEHOLD
        .replacen(
            "  family: { name: Rodzina, home: stories }\n",
            "  family: { name: Rodzina, home: stories }\n  mia: { name: Mia, home: stories }\n  \
               dad: { name: Dad, home: stories, visibility: private }\n",
            1,
        )
        .replacen(
            "    default-profile: family\n",
            "    default-profile: family\n    selectable-profiles: [family, mia]\n",
            1,
        );
    household(&document)
}

/// A member whose own private profiles are `own`, permitted no profile.
fn member(own: &[&str]) -> Caller {
    let own = own.iter().map(|profile| key(profile)).collect();
    Caller::user("someone", Role::Member, None, own, BTreeSet::new()).unwrap()
}

fn reason(error: Error) -> (ErrorKind, String) {
    (error.kind, error.reason.unwrap_or_default())
}

/// `progress.finish`, `counters.reset` and `favourite.set` correct a private profile, which no station offers, as any
/// other profile of the household's; a key that is no profile is still refused.
#[test]
fn a_private_profile_is_corrected_as_any_other() {
    let mut home = home();
    for caller in [Caller::local(), member(&["dad"])] {
        home.node
            .finish_progress(
                &caller,
                &Finish {
                    profile: key("dad"),
                    item: item("sam/1"),
                },
            )
            .unwrap();
        home.node
            .set_favourite(
                &caller,
                &SetFavourite {
                    profile: key("dad"),
                    item: item("sam/1"),
                    favourite: true,
                },
            )
            .unwrap();
        let favourites = home
            .node
            .favourites(
                &caller,
                &Favourites {
                    profile: key("dad"),
                },
            )
            .unwrap();
        assert_eq!(
            favourites.favourites,
            [Favourite {
                item: item("sam/1"),
                title: Some("Wielki pożar".into()),
            }]
        );
        // The profile is known: what is refused is the counter, which the household does not have.
        let refused = home
            .node
            .reset_counter(
                &caller,
                &Reset {
                    profile: key("dad"),
                    counter: "sam-today".into(),
                },
            )
            .unwrap_err();
        assert_eq!(
            reason(refused),
            (ErrorKind::Validation, "no-such-counter".into())
        );
    }
    let refused = home
        .node
        .finish_progress(
            &Caller::local(),
            &Finish {
                profile: key("nobody"),
                item: item("sam/1"),
            },
        )
        .unwrap_err();
    assert_eq!(
        reason(refused),
        (ErrorKind::Validation, "no-such-profile".into())
    );
}
