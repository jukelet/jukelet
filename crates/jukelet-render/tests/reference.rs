//! Reference-image tests (NF-TEST-2, ADR 0022).
//!
//! Every case is rendered for every profile and compared, pixel for pixel, with the image stored in
//! `tests/reference/<size>/<case>.png`. The renderer uses nothing from the machine, so the comparison is exact
//! and runs on every platform in CI.
//!
//! When a comparison fails, the test writes three images side by side (stored, drawn now, and the pixels that
//! differ in red) to `target/reference-differences/`, which CI uploads.
//!
//! After a deliberate change to the renderer or the fonts, regenerate the stored images and commit them with
//! the change, so that the review shows the old and the new picture:
//!
//! ```sh
//! JUKELET_UPDATE_REFERENCES=1 cargo test -p jukelet-render --test reference
//! ```

use jukelet_domain::tile::{
    Badge, BadgeKind, Corner, Icon, ImageRef, Live, OwnerMark, Tile, Widget,
};
use jukelet_render::{FontSet, Image, Picture, Profile, Theme, render};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Tile sides in pixels: Stream Deck MK.2, Stream Deck XL, and a tile enlarged in the WebUI.
const SIZES: [u16; 3] = [72, 96, 144];

/// File name, tile, and the picture of its icon if the host has one. A new feature of the tile description adds
/// its cases here.
fn cases() -> Vec<(&'static str, Tile, Option<Picture>)> {
    let tile = |icon: Option<&str>, label: &str| Tile {
        icon: icon.map(|emoji| Icon::Emoji(emoji.into())),
        label: label.into(),
        ..Tile::default()
    };
    let live = |live| Tile {
        live,
        ..tile(Some("🚒"), "Strażak Sam")
    };
    let plain = vec![
        ("empty", tile(None, "")),
        ("label", tile(None, "Radio")),
        ("label-polish-letters", tile(None, "Zażółć gęślą jaźń")),
        ("label-three-lines", tile(None, "Mała nocna muzyka")),
        (
            "label-truncated",
            tile(
                None,
                "Zażółć gęślą jaźń w Szczebrzeszynie chrząszcz brzmi w trzcinie",
            ),
        ),
        (
            "label-long-word",
            tile(None, "Konstantynopolitańczykowianeczka"),
        ),
        ("icon", tile(Some("📖"), "")),
        ("icon-sequence", tile(Some("👨\u{200d}👩\u{200d}👧"), "")),
        // The paging keys of the automatic layout.
        ("icon-previous-page", tile(Some("⬅"), "")),
        ("icon-next-page", tile(Some("➡"), "")),
        // A character of a code read off the keys, as the setup code of a node without users is shown: a letter and a
        // digit, each as large as an icon, in the font of labels.
        (
            "icon-character-letter",
            Tile {
                icon: Some(Icon::Character('K')),
                ..Tile::default()
            },
        ),
        (
            "icon-character-digit",
            Tile {
                icon: Some(Icon::Character('7')),
                ..Tile::default()
            },
        ),
        ("icon-and-label", tile(Some("🚒"), "Strażak Sam")),
        (
            "icon-and-label-truncated",
            tile(
                Some("📖"),
                "Baśnie braci Grimm i inne opowieści na dobranoc",
            ),
        ), // Live states: a frame around the tile.
        ("live-starting", live(Live::Starting)),
        ("live-playing", live(Live::Playing)),
        ("live-paused", live(Live::Paused)),
        ("live-refused", live(Live::Refused)),
        ("live-failed", live(Live::Failed)),
        ("live-pressed", live(Live::Pressed)),
        (
            "live-failed-label",
            Tile {
                live: Live::Failed,
                ..tile(None, "Mała nocna muzyka")
            },
        ),
    ];
    let mut cases: Vec<_> = plain
        .into_iter()
        .map(|(name, tile)| (name, tile, None))
        .collect();

    // Pictures, as the host hands them over decoded, and what stands in for one the host does not have.
    let picture = |instead: Option<&str>, label: &str| Tile {
        icon: Some(Icon::Picture {
            image: ImageRef::File("tiles/picture.png".into()),
            instead: instead.map(Into::into),
            as_given: false,
        }),
        label: label.into(),
        ..Tile::default()
    };
    // A picture that its source lets be shown only as given: whole, with the marks beside it and nothing over it.
    let given = |label: &str, live: Live, badges: Vec<Badge>| Tile {
        icon: Some(Icon::Picture {
            image: ImageRef::File("tiles/picture.png".into()),
            instead: None,
            as_given: true,
        }),
        label: label.into(),
        live,
        badges,
        ..Tile::default()
    };
    let badge = |kind: BadgeKind, corner: Corner| Badge { kind, corner };
    cases.extend([
        (
            "picture-as-given",
            given("", Live::Idle, Vec::new()),
            Some(painting()),
        ),
        (
            "picture-as-given-and-label",
            given("Kind of Blue", Live::Playing, Vec::new()),
            Some(painting()),
        ),
        (
            "picture-as-given-badge",
            given(
                "Kind of Blue",
                Live::Idle,
                vec![badge(BadgeKind::Favourite, Corner::TopRight)],
            ),
            Some(painting()),
        ),
        (
            "picture-as-given-badges",
            given(
                "",
                Live::Idle,
                vec![
                    badge(BadgeKind::InProgress, Corner::TopLeft),
                    badge(BadgeKind::Favourite, Corner::TopRight),
                ],
            ),
            Some(painting()),
        ),
        (
            "picture-as-given-count",
            given(
                "Kind of Blue",
                Live::Idle,
                vec![badge(
                    BadgeKind::Count {
                        done: 12,
                        total: 120,
                    },
                    Corner::TopRight,
                )],
            ),
            Some(painting()),
        ),
        (
            "picture-as-given-badge-alone",
            given(
                "",
                Live::Idle,
                vec![badge(BadgeKind::Favourite, Corner::TopRight)],
            ),
            Some(painting()),
        ),
        // A series with a long name and its count: the least room an ordinary tile leaves a picture.
        (
            "picture-as-given-count-long-label",
            given(
                "Baśnie braci Grimm i inne opowieści",
                Live::Idle,
                vec![badge(
                    BadgeKind::Count {
                        done: 12,
                        total: 120,
                    },
                    Corner::TopRight,
                )],
            ),
            Some(painting()),
        ),
        // The same for an item whose source asks that it be named where it is shown: its label keeps one line.
        (
            "picture-as-given-count-long-label-required",
            Tile {
                label_required: true,
                ..given(
                    "Baśnie braci Grimm i inne opowieści",
                    Live::Idle,
                    vec![badge(
                        BadgeKind::Count {
                            done: 12,
                            total: 120,
                        },
                        Corner::TopRight,
                    )],
                )
            },
            Some(painting()),
        ),
        (
            "picture-as-given-count-and-badge",
            given(
                "Kind of Blue",
                Live::Idle,
                vec![
                    badge(BadgeKind::InProgress, Corner::TopLeft),
                    badge(
                        BadgeKind::Count {
                            done: 12,
                            total: 120,
                        },
                        Corner::TopRight,
                    ),
                ],
            ),
            Some(painting()),
        ),
        (
            "picture-as-given-starting",
            given("", Live::Starting, Vec::new()),
            Some(painting()),
        ),
        (
            "picture-as-given-pressed",
            given("Kind of Blue", Live::Pressed, Vec::new()),
            Some(painting()),
        ),
        (
            "picture-as-given-wide",
            given(
                "Kolej",
                Live::Idle,
                vec![badge(BadgeKind::AuthorisationNeeded, Corner::TopRight)],
            ),
            Some(stripes()),
        ),
    ]);
    cases.extend([
        ("picture", picture(None, ""), Some(painting())),
        (
            "picture-and-label",
            picture(None, "Mól książkowy"),
            Some(painting()),
        ),
        ("picture-with-transparency", picture(None, ""), Some(disc())),
        (
            "picture-wide-and-label",
            picture(None, "Kolej"),
            Some(stripes()),
        ),
        (
            "picture-playing",
            Tile {
                live: Live::Playing,
                ..picture(None, "Mól książkowy")
            },
            Some(painting()),
        ),
        ("picture-missing", picture(None, ""), None),
        (
            "picture-missing-and-label",
            picture(None, "Mól książkowy"),
            None,
        ),
        (
            "picture-missing-with-emoji-instead",
            picture(Some("📖"), "Mól książkowy"),
            None,
        ),
    ]);

    // Badges: an item its source does not have, on its own, under an icon, with a label alone, with the frame of a
    // refused press, and on every corner.
    let unavailable = |corner| Badge {
        kind: BadgeKind::Unavailable,
        corner,
    };
    let badged = |tile: Tile, corners: &[Corner]| Tile {
        badges: corners.iter().map(|&corner| unavailable(corner)).collect(),
        ..tile
    };
    cases.extend([
        (
            "badge-unavailable",
            badged(tile(None, ""), &[Corner::TopRight]),
            None,
        ),
        (
            "badge-unavailable-icon-and-label",
            badged(tile(Some("📖"), "Mól książkowy"), &[Corner::TopRight]),
            None,
        ),
        (
            "badge-unavailable-label",
            badged(tile(None, "Kolorowe bajki"), &[Corner::TopRight]),
            None,
        ),
        // A label of three lines alone, which a badge must not cover (found by the review of B4).
        (
            "badge-unavailable-label-three-lines",
            badged(
                tile(None, "Wielki pożar w kuchni strażaka"),
                &[Corner::TopRight],
            ),
            None,
        ),
        (
            "badge-unavailable-refused",
            badged(live(Live::Refused), &[Corner::TopRight]),
            None,
        ),
        (
            "badge-unavailable-picture",
            badged(picture(None, "Mól książkowy"), &[Corner::TopRight]),
            Some(painting()),
        ),
        // An item that needs a connection that is away (ADR 0018, NF-OFF-2): a plug, under an icon and with the frame
        // of a press refused at once.
        (
            "badge-offline",
            Tile {
                badges: vec![Badge {
                    kind: BadgeKind::Offline,
                    corner: Corner::TopRight,
                }],
                ..tile(Some("📻"), "Trójka")
            },
            None,
        ),
        (
            "badge-offline-refused",
            Tile {
                badges: vec![Badge {
                    kind: BadgeKind::Offline,
                    corner: Corner::TopRight,
                }],
                ..live(Live::Refused)
            },
            None,
        ),
        // An item whose account is not signed in (F-SRC-9): a key, under an icon and with the frame of a press refused
        // at once.
        (
            "badge-authorisation-needed",
            Tile {
                badges: vec![Badge {
                    kind: BadgeKind::AuthorisationNeeded,
                    corner: Corner::TopRight,
                }],
                ..tile(Some("🎵"), "Kołysanki")
            },
            None,
        ),
        (
            "badge-authorisation-needed-refused",
            Tile {
                badges: vec![Badge {
                    kind: BadgeKind::AuthorisationNeeded,
                    corner: Corner::TopRight,
                }],
                ..live(Live::Refused)
            },
            None,
        ),
        // The busy indicator: an hourglass in the top left corner while an item starts, with a label alone (which it
        // must not cover), a short label, and a picture.
        (
            "busy-label-three-lines",
            Tile {
                live: Live::Starting,
                ..tile(None, "Wielki pożar w kuchni strażaka")
            },
            None,
        ),
        (
            "busy-label",
            Tile {
                live: Live::Starting,
                ..tile(None, "Radio")
            },
            None,
        ),
        (
            "busy-picture",
            Tile {
                live: Live::Starting,
                ..picture(None, "Mól książkowy")
            },
            Some(painting()),
        ),
        (
            "badge-corners",
            badged(
                tile(None, ""),
                &[Corner::TopLeft, Corner::TopRight, Corner::TopLeft],
            ),
            None,
        ),
    ]);

    // The owner of what plays (F-SES-6), on the now-playing widget: a profile's emoji, and the first letter of the
    // name of one without, while it plays and while it starts beside the busy indicator.
    let owned = |mark: OwnerMark, live: Live| Tile {
        live,
        badges: vec![Badge {
            kind: BadgeKind::Owner {
                name: "Mia".into(),
                mark,
            },
            corner: Corner::TopRight,
        }],
        widget: Some(Widget::NowPlaying),
        ..tile(Some("🚒"), "Wielki pożar")
    };
    cases.extend([
        (
            "badge-owner-emoji",
            owned(OwnerMark::Emoji("🦄".into()), Live::Playing),
            None,
        ),
        (
            "badge-owner-letter",
            owned(OwnerMark::Letter('M'), Live::Playing),
            None,
        ),
        (
            "badge-owner-letter-starting",
            owned(OwnerMark::Letter('Ż'), Live::Starting),
            None,
        ),
    ]);

    // The keys of next and previous (row D3): the navigation gives them their sign and no name.
    cases.extend([
        ("key-next", tile(Some("⏭"), ""), None),
        ("key-previous", tile(Some("⏮"), ""), None),
        // The key of favourites shows whether what plays is a favourite of the active profile (D67).
        ("key-favourite", tile(Some("🤍"), ""), None),
        ("key-favourite-marked", tile(Some("❤️"), ""), None),
    ]);

    // A volume key that goes no higher (F-RULE-5, ADR 0009): the word "max" in its top right corner.
    cases.push((
        "badge-max",
        Tile {
            badges: vec![Badge {
                kind: BadgeKind::Max,
                corner: Corner::TopRight,
            }],
            ..tile(Some("🔊"), "")
        },
        None,
    ));

    // A node of a tree a rule does not let the active profile explore (F-EXP-7, D124): a padlock in the top right corner.
    cases.push((
        "badge-lock",
        Tile {
            badges: vec![Badge {
                kind: BadgeKind::Lock,
                corner: Corner::TopRight,
            }],
            ..tile(Some("📻"), "Radio")
        },
        None,
    ));
    // The same for a rule whose feedback is `limit`: a moon.
    cases.push((
        "badge-limit",
        Tile {
            badges: vec![Badge {
                kind: BadgeKind::Limit,
                corner: Corner::TopRight,
            }],
            ..tile(Some("📻"), "Radio")
        },
        None,
    ));

    // Progress on an item's tile (F-PRG-7): finished, and begun, in the top left corner, beside a badge of the top
    // right one.
    let progressed = |kind: BadgeKind| Tile {
        badges: vec![Badge {
            kind,
            corner: Corner::TopLeft,
        }],
        ..tile(Some("🚒"), "Wielki pożar")
    };
    cases.extend([
        ("badge-finished", progressed(BadgeKind::Finished), None),
        ("badge-in-progress", progressed(BadgeKind::InProgress), None),
        (
            "badge-in-progress-unavailable",
            Tile {
                badges: vec![
                    Badge {
                        kind: BadgeKind::InProgress,
                        corner: Corner::TopLeft,
                    },
                    unavailable(Corner::TopRight),
                ],
                ..tile(None, "Kolorowe bajki")
            },
            None,
        ),
        // A favourite of the active profile (D67), in the top right corner, beside its progress.
        (
            "badge-favourite-in-progress",
            Tile {
                badges: vec![
                    Badge {
                        kind: BadgeKind::InProgress,
                        corner: Corner::TopLeft,
                    },
                    Badge {
                        kind: BadgeKind::Favourite,
                        corner: Corner::TopRight,
                    },
                ],
                ..tile(Some("🚒"), "Wielki pożar")
            },
            None,
        ),
        // "Continue series": how many entries the profile finished, in a pill as wide as its text needs, also while
        // the series plays.
        (
            "badge-count",
            Tile {
                badges: vec![Badge {
                    kind: BadgeKind::Count {
                        done: 12,
                        total: 70,
                    },
                    corner: Corner::TopRight,
                }],
                ..tile(Some("🚒"), "Strażak Sam")
            },
            None,
        ),
        (
            "badge-count-long-playing",
            Tile {
                live: Live::Playing,
                badges: vec![Badge {
                    kind: BadgeKind::Count {
                        done: 1234,
                        total: 1500,
                    },
                    corner: Corner::TopRight,
                }],
                ..tile(None, "Kolorowe bajki")
            },
            None,
        ),
        // A count too wide for the pill even in the smallest size: the finished entries alone, and nothing outside
        // the pill.
        (
            "badge-count-overflow",
            Tile {
                badges: vec![Badge {
                    kind: BadgeKind::Count {
                        done: 1_234_567,
                        total: 9_999_999,
                    },
                    corner: Corner::TopRight,
                }],
                ..tile(Some("🚒"), "Strażak Sam")
            },
            None,
        ),
    ]);
    cases
}

/// Cases on a key whose device hides an edge of it, with the per cent of the side it hides: the frame of what plays,
/// the busy indicator and a badge all move inside what is shown.
fn hiding_cases() -> Vec<(&'static str, Tile, Option<Picture>, u8)> {
    let tile = |live, label: &str| Tile {
        icon: Some(Icon::Emoji("🚒".into())),
        label: label.into(),
        live,
        ..Tile::default()
    };
    vec![
        (
            "hidden-edge-playing",
            tile(Live::Playing, "Strażak Sam"),
            None,
            4,
        ),
        (
            "hidden-edge-starting",
            tile(Live::Starting, "Strażak Sam"),
            None,
            4,
        ),
        (
            "hidden-edge-badge",
            Tile {
                badges: vec![Badge {
                    kind: BadgeKind::Unavailable,
                    corner: Corner::TopRight,
                }],
                ..tile(Live::Refused, "Strażak Sam")
            },
            None,
            4,
        ),
        (
            "hidden-edge-picture",
            Tile {
                icon: Some(Icon::Picture {
                    image: ImageRef::File("tiles/picture.png".into()),
                    instead: None,
                    as_given: false,
                }),
                ..tile(Live::Playing, "Mól książkowy")
            },
            Some(painting()),
            8,
        ),
        // A key whose hidden edge leaves a picture shown as given little room, with a count: one line of the label
        // leaves it a third of the key rounded down, on every side these images are drawn at, so the label keeps a
        // line, required or not (D206; until 2026-12-07 the third was rounded half up and the label went on 72
        // pixels). Where the line is not enough, on a key of 75 pixels, the renderer's tests show the label going.
        (
            "hidden-edge-picture-as-given-count",
            given_count(false),
            Some(painting()),
            7,
        ),
        (
            "hidden-edge-picture-as-given-count-required",
            given_count(true),
            Some(painting()),
            7,
        ),
    ]
}

/// A series with a long name and its count, whose cover is shown as given, and whose label is required or not.
fn given_count(required: bool) -> Tile {
    Tile {
        icon: Some(Icon::Picture {
            image: ImageRef::File("tiles/picture.png".into()),
            instead: None,
            as_given: true,
        }),
        label: "Baśnie braci Grimm i inne opowieści".into(),
        badges: vec![Badge {
            kind: BadgeKind::Count {
                done: 12,
                total: 120,
            },
            corner: Corner::TopRight,
        }],
        label_required: required,
        ..Tile::default()
    }
}

/// An opaque picture of 80 × 80 pixels: a sky that turns from blue to orange, with a yellow sun and green ground.
fn painting() -> Picture {
    let mut rgba = Vec::new();
    for y in 0..80u32 {
        for x in 0..80u32 {
            let (dx, dy) = (x as i32 - 52, y as i32 - 34);
            let pixel = if dx * dx + dy * dy <= 12 * 12 {
                [250, 210, 40]
            } else if y >= 56 {
                [40, 140 + (x % 8) as u8 * 4, 60]
            } else {
                [(60 + y * 3) as u8, (90 + y) as u8, (220 - y * 2) as u8]
            };
            rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
        }
    }
    Picture::new(80, 80, rgba).unwrap()
}

/// A red disc on a transparent ground, 48 × 48 pixels, with an edge that fades over two pixels.
fn disc() -> Picture {
    let mut rgba = Vec::new();
    for y in 0..48i32 {
        for x in 0..48i32 {
            let distance = ((x * 2 - 47).pow(2) + (y * 2 - 47).pow(2)) as f32;
            let inside = (40.0 - distance.sqrt() / 1.0).clamp(0.0, 4.0) / 4.0;
            rgba.extend_from_slice(&[220, 40, 50, (inside * 255.0) as u8]);
        }
    }
    Picture::new(48, 48, rgba).unwrap()
}

/// A picture three times wider than it is high: stripes of four colours.
fn stripes() -> Picture {
    const COLOURS: [[u8; 4]; 4] = [
        [230, 60, 60, 255],
        [240, 200, 50, 255],
        [60, 170, 90, 255],
        [60, 110, 220, 255],
    ];
    let mut rgba = Vec::new();
    for _ in 0..40 {
        for x in 0..120 {
            rgba.extend_from_slice(&COLOURS[x / 30]);
        }
    }
    Picture::new(120, 40, rgba).unwrap()
}

#[test]
fn tiles_match_their_reference_images() {
    let fonts = FontSet::new(
        include_bytes!("../fonts/NotoSans-Regular.ttf"),
        include_bytes!("../fonts/NotoEmoji[wght].ttf"),
    )
    .expect("the bundled fonts are readable");
    let update = std::env::var_os("JUKELET_UPDATE_REFERENCES").is_some();
    let references = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/reference");
    let differences = differences_directory();
    // Differences of an earlier run would be uploaded as if they were of this one.
    let _ = fs::remove_dir_all(&differences);

    let mut failures = Vec::new();
    let mut expected_files = BTreeSet::new();
    for size in SIZES {
        let hiding = hiding_cases().into_iter();
        let all = (cases()
            .into_iter()
            .map(|(name, tile, picture)| (name, tile, picture, 0)))
        .chain(hiding);
        for (name, tile, picture, hidden) in all {
            let drawn = render(
                &tile,
                picture.as_ref(),
                &Profile::hiding(size, hidden),
                &Theme::default(),
                &fonts,
            )
            .expect("the tile renders");
            let path = references
                .join(size.to_string())
                .join(format!("{name}.png"));
            expected_files.insert(path.clone());

            let stored = path.exists().then(|| read_png(&path));
            if stored.as_ref() == Some(&Stored::of(&drawn)) {
                continue;
            }
            if update {
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                write_png(&path, &Stored::of(&drawn));
                continue;
            }
            match stored {
                None => failures.push(format!(
                    "{size}/{name}: no reference image at {}",
                    path.display()
                )),
                Some(stored) => {
                    let report = differences.join(format!("{size}-{name}.png"));
                    fs::create_dir_all(&differences).unwrap();
                    write_png(&report, &side_by_side(&stored, &Stored::of(&drawn)));
                    failures.push(format!(
                        "{size}/{name}: differs from the reference, see {}",
                        report.display()
                    ));
                }
            }
        }
    }

    // A reference image that no case draws is a leftover of a removed or renamed case.
    for path in stored_files(&references) {
        if !expected_files.contains(&path) {
            if update {
                fs::remove_file(&path).unwrap();
            } else {
                failures.push(format!(
                    "{}: no case draws this reference image",
                    path.display()
                ));
            }
        }
    }

    assert!(
        failures.is_empty(),
        "{} reference image(s) do not match:\n  {}\n\nIf the change is intended, regenerate them with\n  \
         JUKELET_UPDATE_REFERENCES=1 cargo test -p jukelet-render --test reference\nand commit the images.",
        failures.len(),
        failures.join("\n  ")
    );
}

/// Pixels as they are stored in a file: rows of red, green and blue bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stored {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}

impl Stored {
    fn of(image: &Image) -> Self {
        Self {
            width: image.width().into(),
            height: image.height().into(),
            rgb: image.as_rgb().to_vec(),
        }
    }

    fn pixel(&self, x: u32, y: u32) -> Option<[u8; 3]> {
        (x < self.width && y < self.height).then(|| {
            let at = ((y * self.width + x) * 3) as usize;
            [self.rgb[at], self.rgb[at + 1], self.rgb[at + 2]]
        })
    }
}

/// The stored image, the drawn image and their difference, with a gap between them. In the third panel a pixel
/// that differs is red and one that agrees is a dark copy of the stored image.
fn side_by_side(stored: &Stored, drawn: &Stored) -> Stored {
    const GAP: u32 = 4;
    const GAP_COLOUR: [u8; 3] = [128, 128, 128];
    let width = stored.width.max(drawn.width);
    let height = stored.height.max(drawn.height);
    let mut rgb = Vec::new();
    for y in 0..height {
        for panel in 0..3 {
            for x in 0..width {
                let (was, is) = (stored.pixel(x, y), drawn.pixel(x, y));
                let colour = match panel {
                    0 => was.unwrap_or(GAP_COLOUR),
                    1 => is.unwrap_or(GAP_COLOUR),
                    _ if was != is => [255, 0, 0],
                    _ => was
                        .map(|colour| colour.map(|channel| channel / 3))
                        .unwrap_or(GAP_COLOUR),
                };
                rgb.extend_from_slice(&colour);
            }
            if panel < 2 {
                rgb.extend_from_slice(&GAP_COLOUR.repeat(GAP as usize));
            }
        }
    }
    Stored {
        width: width * 3 + GAP * 2,
        height,
        rgb,
    }
}

fn read_png(path: &Path) -> Stored {
    let file = fs::File::open(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let mut reader = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let size = reader
        .output_buffer_size()
        .expect("the image fits in memory");
    let mut rgb = vec![0; size];
    let info = reader
        .next_frame(&mut rgb)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    assert_eq!(
        (info.color_type, info.bit_depth),
        (png::ColorType::Rgb, png::BitDepth::Eight),
        "{}: reference images are 8-bit RGB",
        path.display()
    );
    rgb.truncate(info.buffer_size());
    Stored {
        width: info.width,
        height: info.height,
        rgb,
    }
}

fn write_png(path: &Path, picture: &Stored) {
    let file = fs::File::create(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let mut encoder =
        png::Encoder::new(std::io::BufWriter::new(file), picture.width, picture.height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&picture.rgb).unwrap();
    writer.finish().unwrap();
}

fn stored_files(references: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let Ok(sizes) = fs::read_dir(references) else {
        return files;
    };
    for size in sizes.flatten() {
        if let Ok(images) = fs::read_dir(size.path()) {
            files.extend(images.flatten().map(|image| image.path()));
        }
    }
    files
}

/// `target/reference-differences` of the workspace, wherever Cargo was started.
fn differences_directory() -> PathBuf {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("crates/<name>");
    workspace.join("target/reference-differences")
}
