//! Navigation and screens: which page of which screen each surface shows (ADR 0011), how it got there, and the
//! tiles for it.
//!
//! Every surface has its own navigation: the screen and page it shows, and the history of the screens it came
//! from, which [`Action::Back`] walks and [`Action::Home`] forgets. Opening a screen adds to the history; turning
//! a page does not. Navigation shared between the surfaces of a station (F-CS-3) is not built yet.
//!
//! A screen's page is resolved for each surface's grid with the screen's layout and the slots of its layout
//! template ([`Screen::page`]); a slot's key behaves as a placement with the slot's action would.
//!
//! A surface that leaves is remembered by its name, so that it comes back where it was (S-26): with the same
//! screen, page and history. A configuration change that removes a screen takes it out of every history, and a
//! surface that shows it goes back to the newest screen of its history that is left, or home.

use crate::behaviour::{Behaviours, Context, ICON, LABEL, Value};
use crate::collection::{self, CollectionSetup};
use crate::favourite::Favourites;
use crate::gesture::{Binds, Gesture};
use crate::playback::{OnOutput, Origin};
use crate::profile::{Profile, Profiles};
use crate::progress::{Progress, Progresses};
use crate::rules::{Denial, Exploration, FeedbackBadge, PlayDenials};
use crate::series::AllSeries;
use crate::{Effect, Event, Output, SurfaceId, Transport};
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use jukelet_domain::id::Slug;
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::layout::{Cell, Direction, Grid, Page, Turn};
use jukelet_domain::screen::{
    Action, Command, Gestures, Placement, Replay, Screen, ScreenId, SlotContent, Step, Target,
};
use jukelet_domain::tile::{
    Badge, BadgeKind, Corner, Icon, ImageRef, Live, OwnerMark, Tile, Widget,
};
use jukelet_domain::tree::NodeAt;

/// How many screens a history holds. Opening one more forgets the oldest, so a loop of screens that lead to
/// each other cannot grow it without end; going back that far is not something a household does.
pub const HISTORY: usize = 32;

/// How many surfaces that left are remembered. A surface that leaves after that many others, and has not come
/// back, starts again at home; one more device than a household has is plenty.
pub const REMEMBERED: usize = 8;

#[derive(Debug, Clone)]
pub(crate) struct Navigation {
    screens: Screens,
    home: ConfigKey,
    surfaces: BTreeMap<SurfaceId, Shown>,
    /// Where the surfaces that left were, by their names; the one that left longest ago first.
    departed: Vec<(String, Trail)>,
    /// The screens of the library that a rule with the badge `limit` closes to the station's active profile, as the
    /// tiles last showed them: every item of theirs is denied so (D145). A press does not open one.
    closed: BTreeMap<ConfigKey, Denial>,
}

/// A screen at a page.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Visit {
    screen: ScreenId,
    page: usize,
}

/// Where a surface is and how it got there.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Trail {
    at: Visit,
    /// The screens the surface came from, the newest last; at most [`HISTORY`].
    history: Vec<Visit>,
}

impl Trail {
    /// Goes to the first page of a screen and remembers where it was, as opening a screen does, unless that was a
    /// dialogue, which is not come back to; says where it is.
    fn visit(&mut self, screen: ScreenId) -> Visit {
        let from = core::mem::replace(&mut self.at, Visit { screen, page: 0 });
        if from.screen.dialogue() {
            // Back to the screen before the dialogue: that one, from the history, rather than a second visit of it
            // (found by the review of A3).
            if self.history.last().map(|visit| &visit.screen) == Some(&self.at.screen)
                && let Some(before) = self.history.pop()
            {
                self.at = before;
            }
            return self.at.clone();
        }
        if self.history.len() == HISTORY {
            self.history.remove(0);
        }
        self.history.push(from);
        self.at.clone()
    }

    /// Leaves the screen shown for the newest of the history, as "back" does, or else home; says where it is.
    fn leave(&mut self, home: &ConfigKey) -> Visit {
        self.at = self.history.pop().unwrap_or(Visit {
            screen: ScreenId::Library(home.clone()),
            page: 0,
        });
        self.at.clone()
    }

    /// Whether the surface is on this screen or may come back to it.
    fn has(&self, screen: &ScreenId) -> bool {
        self.at.screen == *screen || self.history.iter().any(|visit| visit.screen == *screen)
    }

    fn home(home: &ConfigKey) -> Self {
        Self {
            at: Visit {
                screen: ScreenId::Library(home.clone()),
                page: 0,
            },
            history: Vec::new(),
        }
    }

    /// Takes the screens that are no longer there out of the history. If the screen shown is gone, the surface
    /// goes to the newest screen of the history that is left, as a press on "back" would, or else home. Says
    /// whether the screen shown changed.
    ///
    /// A screen that was between two visits of another leaves them side by side; they become one, the newer, so
    /// that "back" never leads to the screen it starts from. The same holds for the newest visit and the screen
    /// shown.
    fn settle(&mut self, screens: &Screens, home: &ConfigKey) -> bool {
        self.history
            .retain(|visit| screens.get(&visit.screen).is_some());
        self.history.dedup_by(|newer, older| {
            let same = newer.screen == older.screen;
            if same {
                older.page = newer.page;
            }
            same
        });
        let moved = screens.get(&self.at.screen).is_none();
        if moved {
            self.at = self.history.pop().unwrap_or(Visit {
                screen: ScreenId::Library(home.clone()),
                page: 0,
            });
        } else if self.history.last().map(|visit| &visit.screen) == Some(&self.at.screen) {
            self.history.pop();
        }
        moved
    }
}

/// What an attached surface shows.
#[derive(Debug, Clone)]
struct Shown {
    /// The name the surface attached under, by which it is remembered when it leaves.
    name: String,
    grid: Grid,
    trail: Trail,
    /// The key whose last press was refused. The mark stays until the next press on the surface; the core counts
    /// time now (for starts that time out), but letting the mark fade by itself is not built.
    refused: Option<usize>,
    /// Why the press on the refused key did not play, if it was a play that was refused: what the API says of the key
    /// (F-OUT-5).
    because: Option<crate::Refusal>,
    /// Whether the key was marked as refused in the step under way, so that only a refusal of that step says why.
    marked_now: bool,
    /// The key that was pressed and waits to see whether a second press follows (D58); drawn as pressed until it acts
    /// or the surface's screen changes.
    pressed: Option<usize>,
    /// The key whose list was asked for and is not shown yet (ADR 0038): drawn busy until the list opens, the press
    /// is refused, or the surface's screen changes.
    awaited: Option<usize>,
    /// Counts the changes of what the keys of the surface stand for: another screen or page, or the screen shown made
    /// again, or the configuration changed. A gesture formed over a while acts only if this has not changed since
    /// its key went down (F-ACT-7).
    view: u32,
    /// What the surface was last sent, so that it is sent tiles only when something changes: the screen, the
    /// page, the number of pages, and the tiles. The screen and the number of pages can change while the tiles
    /// stay.
    sent: Option<(ScreenId, usize, usize, Vec<Tile>)>,
}

/// What a key stands for under a gesture, as a press finds it before it does anything.
// A target is larger than a page; it lives only while a press is found, so its size does not matter.
#[allow(clippy::large_enum_variant)]
enum Chosen {
    /// A paging key, which turns to the page of this number.
    Page(usize),
    /// What the key binds for the gesture, or what it stands for where it binds nothing; what it does without its
    /// gestures, which the step `tile.default` does; and the placement it is, if it is one.
    Target {
        target: Option<Target>,
        own: Option<Target>,
        origin: Option<Origin>,
    },
}

/// What a press on a surface turned out to be.
pub(crate) enum Pressed {
    /// Navigation dealt with it; these are the events.
    Handled(Vec<Output>),
    /// The key steps the volume of the station's output by this much.
    Volume {
        by: i8,
    },
    /// The key sets the volume of the station's output to this per cent, within the station's ceiling.
    VolumeSet {
        percent: u8,
    },
    /// The key runs these targets in their order, each as a press on a key with it would, all from one origin
    /// (F-ACT-15): navigation does each with [`Navigation::go`].
    Steps {
        steps: Vec<Target>,
        origin: Option<Origin>,
    },
    /// The key pauses what the station's output plays, or goes on with what it paused, or plays an item again.
    PlayPause {
        replay: Replay,
    },
    /// The key makes this profile the station's active one.
    Profile {
        profile: ConfigKey,
    },
    /// The key opens the screen of the station's selectable profiles.
    Switcher,
    /// The key enters a digit of a PIN.
    Digit {
        digit: u8,
    },
    /// The key opens the letters that search, or narrow further, what the surface shows (F-EXP-4).
    Search,
    /// The key types the letter or group of letters its placement is labelled with, from this placement (F-EXP-4).
    Letter {
        origin: Option<Origin>,
    },
    /// The key undoes what the last press that started something on the station changed (D70 to D73).
    Oops,
    /// The key plays the next item of the station's session, or the one before.
    Next,
    Previous,
    /// The key marks what the station's output plays as a favourite of the active profile, or takes the mark away.
    Favourite,
    /// The key says what the station's output plays (F-ACT-8).
    SayNowPlaying,
    /// The key says its own name (F-ACT-9).
    SayTileName,
    /// The key says the household's time (F-ACT-10).
    SayTime,
    /// The key says who is listening (F-ACT-10).
    SayProfile,
    /// The key says the name of the item whose menu the surface shows (F-EXP-6).
    ItemName,
    /// The key pins the item whose menu the surface shows, to a screen that is chosen first where there are several.
    ItemPin,
    /// The key pins the item the surface chooses a screen for to this screen of the library.
    PinTo {
        screen: ConfigKey,
    },
    /// The key does a one-off action that a rule does too (D126).
    Command(Command),
    /// The key shows this item, from this placement.
    Item {
        item: ItemId,
        origin: Option<Origin>,
    },
    /// The key opens this node of a source's tree, or the top of the tree (D49), from this placement.
    Explore {
        node: NodeAt,
        origin: Option<Origin>,
    },
    /// The key continues this series, from this placement.
    Series {
        series: ConfigKey,
        origin: Option<Origin>,
    },
    /// The key would open this screen of the library, which a rule with the badge `limit` closes (D145).
    Closed {
        screen: ConfigKey,
        denial: Denial,
    },
    /// The key opens the screen of this series' entries (D156), which the core makes.
    SeriesEntries {
        series: ConfigKey,
    },
}

/// The page of a visit on a grid, if its screen is there.
fn resolve<'a>(screens: &'a Screens, visit: &Visit, grid: Grid) -> Option<(&'a Screen, Page)> {
    let screen = screens.get(&visit.screen)?;
    Some((screen, screen.page(grid, visit.page)))
}

/// The screens a surface can be on: the library's, and those the core made and a surface shows or may come back to.
#[derive(Debug, Clone, Default)]
struct Screens {
    library: BTreeMap<ConfigKey, Screen>,
    made: BTreeMap<ScreenId, Screen>,
}

impl Screens {
    /// The screen by its identifier, if it is there. Every screen a surface can be on is found here, so that paging,
    /// history and tiles have one way to it whatever made the screen.
    fn get(&self, id: &ScreenId) -> Option<&Screen> {
        match id {
            ScreenId::Library(key) => self.library.get(key),
            ScreenId::Children(_)
            | ScreenId::Profiles
            | ScreenId::Pin(_)
            | ScreenId::Tree(_)
            | ScreenId::Letters(..)
            | ScreenId::Found(_)
            | ScreenId::Series(_)
            | ScreenId::Menu(_)
            | ScreenId::PinTo(_)
            | ScreenId::Notice => self.made.get(id),
        }
    }
}

impl Navigation {
    /// Navigation over these screens, which every surface starts on `home` of. A reference to a screen that is
    /// not among them leads nowhere: the configuration's validation sees to it that there is none.
    pub(crate) fn new(screens: BTreeMap<ConfigKey, Screen>, home: ConfigKey) -> Self {
        Self {
            screens: Screens {
                library: screens,
                made: BTreeMap::new(),
            },
            home,
            surfaces: BTreeMap::new(),
            departed: Vec::new(),
            closed: BTreeMap::new(),
        }
    }

    /// The screens changed. Screens that are gone leave every history, and a surface whose screen is gone goes
    /// to the newest one of its history that is left, or home; that is an event, as a page that a smaller
    /// screen no longer has is. Surfaces that left are treated alike, without events. The mark of a refused press
    /// stays only with `marks`, when every key means and plays what it did.
    pub(crate) fn set(
        &mut self,
        screens: BTreeMap<ConfigKey, Screen>,
        home: ConfigKey,
        marks: bool,
    ) -> Vec<Output> {
        self.screens.library = screens;
        self.home = home;
        for (_, trail) in &mut self.departed {
            trail.settle(&self.screens, &self.home);
        }
        let mut events = Vec::new();
        for (&surface, shown) in &mut self.surfaces {
            if !marks {
                shown.refused = None;
                shown.because = None;
                shown.pressed = None;
                shown.awaited = None;
                shown.view = shown.view.wrapping_add(1);
            }
            let moved = shown.trail.settle(&self.screens, &self.home);
            let at = &mut shown.trail.at;
            let turned = match resolve(&self.screens, at, shown.grid) {
                Some((_, page)) => core::mem::replace(&mut at.page, page.number) != page.number,
                None => false,
            };
            if (moved || turned) && marks {
                shown.pressed = None;
                shown.awaited = None;
                shown.view = shown.view.wrapping_add(1);
            }
            if !moved && !turned {
                continue;
            }
            events.push(Output::Event(if moved {
                Event::ScreenShown {
                    surface,
                    screen: at.screen.clone(),
                    page: at.page,
                }
            } else {
                Event::PageTurned {
                    surface,
                    page: at.page,
                }
            }));
        }
        self.forget_unused();
        events
    }

    /// Opens a screen the core made on a surface, as a placement opens a library screen: the surface goes to its first
    /// page, and "back" returns to where it was. Opening one with the identifier of a screen made before replaces that.
    /// A surface that is not attached opens nothing.
    pub(crate) fn open(&mut self, surface: SurfaceId, id: ScreenId, screen: Screen) -> Vec<Output> {
        let Some(shown) = self.surfaces.get_mut(&surface) else {
            return Vec::new();
        };
        shown.refused = None;
        shown.because = None;
        shown.pressed = None;
        shown.awaited = None;
        shown.view = shown.view.wrapping_add(1);
        let to = shown.trail.visit(id.clone());
        let mut events = vec![Output::Event(Event::ScreenShown {
            surface,
            screen: to.screen,
            page: to.page,
        })];
        events.extend(self.replace(id, screen));
        self.forget_unused();
        events
    }

    /// Puts a screen the core made in the place of the one made before with its identifier. Other surfaces that show
    /// it stay on it, on the nearest page it has, and say so if the page changed; their tiles follow with the step.
    fn replace(&mut self, id: ScreenId, screen: Screen) -> Vec<Output> {
        self.screens.made.insert(id.clone(), screen);
        let mut events = Vec::new();
        for (&surface, shown) in &mut self.surfaces {
            let at = &mut shown.trail.at;
            if at.screen != id {
                continue;
            }
            shown.pressed = None;
            shown.awaited = None;
            shown.view = shown.view.wrapping_add(1);
            if let Some((_, page)) = resolve(&self.screens, at, shown.grid)
                && core::mem::replace(&mut at.page, page.number) != page.number
            {
                events.push(Output::Event(Event::PageTurned {
                    surface,
                    page: at.page,
                }));
            }
        }
        events
    }

    /// Every surface that shows the screen `id` leaves it for the screen before it, as "back" would, or else home, as
    /// when a PIN was taken or the switching was locked.
    pub(crate) fn close(&mut self, id: &ScreenId) -> Vec<Output> {
        let mut events = Vec::new();
        for (&surface, shown) in &mut self.surfaces {
            if shown.trail.at.screen != *id {
                continue;
            }
            shown.refused = None;
            shown.because = None;
            shown.pressed = None;
            shown.awaited = None;
            shown.view = shown.view.wrapping_add(1);
            let mut to = shown.trail.leave(&self.home);
            if let Some((_, page)) = resolve(&self.screens, &to, shown.grid) {
                to.page = page.number;
                shown.trail.at.page = page.number;
            }
            events.push(Output::Event(Event::ScreenShown {
                surface,
                screen: to.screen,
                page: to.page,
            }));
        }
        self.forget_unused();
        events
    }

    /// The name of an attached surface, which it is known by when it leaves and comes back.
    pub(crate) fn name(&self, surface: SurfaceId) -> Option<&str> {
        (self.surfaces.get(&surface)).map(|shown| shown.name.as_str())
    }

    /// Whether the surface named `name`, attached or one that left, shows a screen that `which` picks, or may come
    /// back to one.
    pub(crate) fn reaches(&self, name: &str, which: impl Fn(&ScreenId) -> bool) -> bool {
        let on = |trail: &Trail| {
            which(&trail.at.screen) || trail.history.iter().any(|visit| which(&visit.screen))
        };
        (self.surfaces.values()).any(|shown| shown.name == name && on(&shown.trail))
            || (self.departed.iter()).any(|(left, trail)| left == name && on(trail))
    }

    /// Whether a key of the station's screens stands for `item`: a placement of a screen of the library as the active
    /// profile sees it, or of a screen the core made that a surface shows or may come back to, as the entries of a
    /// container, a tree or a series. A press reaches only such an item; one the profile does not see is on none of
    /// them.
    pub(crate) fn offers(&self, item: ItemId) -> bool {
        (self.screens.library.values())
            .chain(self.screens.made.values())
            .any(|screen| {
                (screen.placements().iter()).any(|placement| placement.item() == Some(item))
            })
    }

    /// Whether an attached surface shows the screen `id`.
    pub(crate) fn shows(&self, id: &ScreenId) -> bool {
        (self.surfaces.values()).any(|shown| shown.trail.at.screen == *id)
    }

    /// A screen a surface can be on, whatever made it.
    pub(crate) fn screen(&self, id: &ScreenId) -> Option<&Screen> {
        self.screens.get(id)
    }

    /// The screens the core made that a surface shows or may come back to.
    pub(crate) fn made(&self) -> impl Iterator<Item = &ScreenId> {
        self.screens.made.keys()
    }

    /// The screen the core made that has this identifier, if surfaces show it or may come back to it.
    pub(crate) fn made_screen(&self, id: &ScreenId) -> Option<&Screen> {
        self.screens.made.get(id)
    }

    /// A screen the core made is made again with what it shows changed: surfaces on it stay, on the nearest page it
    /// has, and say so if the page changed.
    pub(crate) fn remade(&mut self, id: &ScreenId, screen: Screen) -> Vec<Output> {
        match self.screens.made.contains_key(id) {
            true => self.replace(id.clone(), screen),
            false => Vec::new(),
        }
    }

    /// A screen the core made is made again, as a change of the configuration may change it, or is no longer there
    /// (`None`). Surfaces stay on it, on the nearest page it still has, or leave it as they leave a screen that is
    /// gone, when [`set`](Self::set) settles them.
    pub(crate) fn remake(&mut self, id: &ScreenId, screen: Option<Screen>) {
        match screen {
            Some(screen) => {
                if let Some(made) = self.screens.made.get_mut(id) {
                    *made = screen;
                }
            }
            None => {
                self.screens.made.remove(id);
            }
        }
        for shown in self.surfaces.values_mut() {
            if shown.trail.at.screen == *id {
                shown.pressed = None;
                shown.awaited = None;
                shown.view = shown.view.wrapping_add(1);
            }
        }
    }

    /// Settles the surfaces after screens the core made were taken away ([`remake`](Self::remake) with `None`): each
    /// leaves those for the newest screen of its history that is left, or home, as [`set`](Self::set) says, keeping
    /// the mark of a refused press.
    pub(crate) fn settle(&mut self) -> Vec<Output> {
        let screens = core::mem::take(&mut self.screens.library);
        let home = self.home.clone();
        self.set(screens, home, true)
    }

    /// Forgets the screens the core made that no surface shows or may come back to, the surfaces that left included.
    fn forget_unused(&mut self) {
        let (surfaces, departed) = (&self.surfaces, &self.departed);
        self.screens.made.retain(|id, _| {
            surfaces.values().any(|shown| shown.trail.has(id))
                || departed.iter().any(|(_, trail)| trail.has(id))
        });
    }

    /// Whether these screens or this home are not the ones shown now, so that a key may mean something else.
    pub(crate) fn differs(&self, screens: &BTreeMap<ConfigKey, Screen>, home: &ConfigKey) -> bool {
        self.screens.library != *screens || self.home != *home
    }

    /// Another listener takes the station: every surface goes to the first page of `home` and forgets its history,
    /// and so does every surface that left, for when it comes back. The mark of a refused press goes. A surface that
    /// already shows the first page of `home` without a history stays, without an event.
    pub(crate) fn restart(&mut self, home: ConfigKey) -> Vec<Output> {
        self.home = home;
        for (_, trail) in &mut self.departed {
            *trail = Trail::home(&self.home);
        }
        let mut events = Vec::new();
        for (&surface, shown) in &mut self.surfaces {
            shown.refused = None;
            shown.because = None;
            shown.pressed = None;
            shown.awaited = None;
            shown.view = shown.view.wrapping_add(1);
            if at_home(&shown.trail, &self.home) {
                continue;
            }
            shown.trail = Trail::home(&self.home);
            events.push(Output::Event(Event::ScreenShown {
                surface,
                screen: ScreenId::Library(self.home.clone()),
                page: 0,
            }));
        }
        self.forget_unused();
        events
    }

    /// A surface attaches. One that was here under the same name comes back to the screen, page and history it
    /// left with, as far as they are still there; another starts on the first page of the home screen. One
    /// that attaches again without having left, with another grid, keeps where it is. The page is the nearest
    /// one the grid has.
    pub(crate) fn attach(&mut self, surface: SurfaceId, grid: Grid, name: String) -> Vec<Output> {
        let mut view = 0;
        let mut trail = match self.surfaces.remove(&surface) {
            Some(shown) => {
                view = shown.view.wrapping_add(1);
                shown.trail
            }
            None => match self.departed.iter().position(|(left, _)| *left == name) {
                Some(index) => self.departed.remove(index).1,
                None => Trail::home(&self.home),
            },
        };
        if let Some((_, page)) = resolve(&self.screens, &trail.at, grid) {
            trail.at.page = page.number;
        }
        self.surfaces.insert(
            surface,
            Shown {
                name,
                grid,
                trail,
                refused: None,
                because: None,
                marked_now: false,
                pressed: None,
                awaited: None,
                view,
                sent: None,
            },
        );
        vec![Output::Event(Event::SurfaceAttached { surface })]
    }

    /// A surface leaves; where it was is remembered under its name, in place of anything remembered under that
    /// name before, and at most [`REMEMBERED`] surfaces are.
    pub(crate) fn detach(&mut self, surface: SurfaceId) -> Vec<Output> {
        let Some(mut shown) = self.surfaces.remove(&surface) else {
            return Vec::new();
        };
        // A surface does not come back to a dialogue, such as the digits of a PIN.
        if shown.trail.at.screen.dialogue() {
            shown.trail.leave(&self.home);
        }
        self.departed.retain(|(name, _)| *name != shown.name);
        self.departed.push((shown.name, shown.trail));
        if self.departed.len() > REMEMBERED {
            self.departed.remove(0);
        }
        self.forget_unused();
        vec![Output::Event(Event::SurfaceDetached { surface })]
    }

    /// What a press means. A paging key that leads somewhere turns the page; a placement with an item asks for
    /// that item; one with a screen opens it; "back" and "home" go where they say, from a placement or from a
    /// slot of the screen's template alike. A press on an empty key, on
    /// a key the grid does not have, on a placement without a target, on a widget, on a key that leads nowhere or
    /// on an unknown surface does nothing. Every press clears the mark of an earlier refusal.
    ///
    /// A press, a long or a double press does what the key binds for it, and what the key stands for where it binds
    /// nothing; a list of steps is handed back as such, with `tile.default` made into the key's own target.
    pub(crate) fn press(&mut self, surface: SurfaceId, key: usize, gesture: Gesture) -> Pressed {
        let chosen = self.chosen(surface, key, gesture);
        let Some(shown) = self.surfaces.get_mut(&surface) else {
            return Pressed::Handled(Vec::new());
        };
        shown.refused = None;
        shown.because = None;
        shown.pressed = None;
        shown.awaited = None;
        let (target, own, origin) = match chosen {
            None => return Pressed::Handled(Vec::new()),
            Some(Chosen::Page(page)) => {
                shown.trail.at.page = page;
                shown.view = shown.view.wrapping_add(1);
                return Pressed::Handled(vec![Output::Event(Event::PageTurned { surface, page })]);
            }
            Some(Chosen::Target {
                target,
                own,
                origin,
            }) => (target, own, origin),
        };
        if let Some(Target::Steps(steps)) = target {
            let steps = (steps.into_iter())
                .filter_map(|step| match step {
                    Step::Do(target) => Some(target),
                    Step::Default => own.clone(),
                })
                .collect();
            return Pressed::Steps { steps, origin };
        }
        self.go(surface, target, origin)
    }

    /// The profiles a press would make the station's active one, found before the press does anything: the profile
    /// of a key that switches, by what it stands for or by a step of its list, a scene's steps included, and on a
    /// screen of a PIN's digits the profile the PIN is for, to which a digit leads. None for any other key.
    pub(crate) fn switches(
        &self,
        surface: SurfaceId,
        key: usize,
        gesture: Gesture,
    ) -> Vec<ConfigKey> {
        let Some(Chosen::Target { target, own, .. }) = self.chosen(surface, key, gesture) else {
            return Vec::new();
        };
        let pin = match self.at(surface) {
            Some((ScreenId::Pin(profile), _)) => Some(profile),
            _ => None,
        };
        let switched = |target: Option<&Target>| match target {
            Some(Target::Profile(profile)) => Some(profile.clone()),
            Some(Target::Action(Action::Digit { .. })) => pin.clone(),
            _ => None,
        };
        match &target {
            Some(Target::Steps(steps)) => (steps.iter())
                .filter_map(|step| match step {
                    Step::Do(target) => switched(Some(target)),
                    Step::Default => switched(own.as_ref()),
                })
                .collect(),
            target => switched(target.as_ref()).into_iter().collect(),
        }
    }

    /// What the key `key` of a surface stands for under a gesture, as a press finds it; none for a surface it does
    /// not know and a screen the surface cannot show.
    fn chosen(&self, surface: SurfaceId, key: usize, gesture: Gesture) -> Option<Chosen> {
        let shown = self.surfaces.get(&surface)?;
        let (screen, current) = resolve(&self.screens, &shown.trail.at, shown.grid)?;
        let mut origin = None;
        // What the key does without its gestures, which the step `tile.default` does.
        let mut own = None;
        let target = match current.cells.get(key) {
            Some(Cell::Turn(Turn { to: Some(to), .. })) => {
                return Some(Chosen::Page(screen.page(shown.grid, *to).number));
            }
            Some(Cell::Entry(index)) => {
                let placement = &screen.placements()[*index];
                origin = Some(Origin {
                    screen: shown.trail.at.screen.clone(),
                    placement: placement.key.clone(),
                });
                own = placement.target.clone();
                bound(&placement.gestures, gesture).or_else(|| own.clone())
            }
            Some(Cell::Slot(index)) => {
                let slot = &screen.slots()[*index];
                own = match slot.content {
                    SlotContent::Action(action) => Some(Target::Action(action)),
                    // A widget shows; a press on it does nothing.
                    SlotContent::Paging(_) | SlotContent::Widget(_) => None,
                };
                bound(&slot.gestures, gesture).or_else(|| own.clone())
            }
            _ => None,
        };
        Some(Chosen::Target {
            target,
            own,
            origin,
        })
    }

    /// What a press on a key that stands for `target` leads to, from `origin`: navigation does what leads elsewhere on
    /// the surface, and says what else the key asks for.
    pub(crate) fn go(
        &mut self,
        surface: SurfaceId,
        target: Option<Target>,
        origin: Option<Origin>,
    ) -> Pressed {
        let Some(shown) = self.surfaces.get_mut(&surface) else {
            return Pressed::Handled(Vec::new());
        };
        let trail = &mut shown.trail;
        let to = match target {
            Some(Target::Item(item)) => return Pressed::Item { item, origin },
            Some(Target::Series(series)) => return Pressed::Series { series, origin },
            Some(Target::SeriesEntries(series)) => return Pressed::SeriesEntries { series },
            Some(Target::Explore(node)) => return Pressed::Explore { node, origin },
            Some(Target::Profile(profile)) => return Pressed::Profile { profile },
            Some(Target::Command(command)) => return Pressed::Command(command),
            Some(Target::Action(Action::Volume { by })) => return Pressed::Volume { by },
            Some(Target::Action(Action::VolumeSet { percent })) => {
                return Pressed::VolumeSet { percent };
            }
            Some(Target::Action(Action::PlayPause { replay })) => {
                return Pressed::PlayPause { replay };
            }
            Some(Target::Action(Action::Switcher)) => return Pressed::Switcher,
            Some(Target::Action(Action::Digit { digit })) => return Pressed::Digit { digit },
            Some(Target::Action(Action::Search)) => return Pressed::Search,
            Some(Target::Action(Action::Letter)) => return Pressed::Letter { origin },
            Some(Target::Action(Action::Next)) => return Pressed::Next,
            Some(Target::Action(Action::Previous)) => return Pressed::Previous,
            Some(Target::Action(Action::Favourite)) => return Pressed::Favourite,
            Some(Target::Action(Action::SayNowPlaying)) => return Pressed::SayNowPlaying,
            Some(Target::Action(Action::SayTileName)) => return Pressed::SayTileName,
            Some(Target::Action(Action::SayTime)) => return Pressed::SayTime,
            Some(Target::Action(Action::SayProfile)) => return Pressed::SayProfile,
            Some(Target::Action(Action::ItemName)) => return Pressed::ItemName,
            Some(Target::Action(Action::ItemPin)) => return Pressed::ItemPin,
            Some(Target::PinTo(screen)) => return Pressed::PinTo { screen },
            Some(Target::Action(Action::Oops)) => return Pressed::Oops,
            Some(Target::Screen(to)) if self.closed.contains_key(&to) => {
                let denial = self.closed[&to].clone();
                return Pressed::Closed { screen: to, denial };
            }
            Some(Target::Screen(to)) if self.screens.library.contains_key(&to) => {
                trail.visit(ScreenId::Library(to))
            }
            // A dialogue is left for the screen before it, however far back that is.
            Some(Target::Action(Action::Back)) if trail.at.screen.dialogue() => {
                let mut back = trail.leave(&self.home);
                if let Some((_, page)) = resolve(&self.screens, &back, shown.grid) {
                    back.page = page.number;
                    trail.at.page = page.number;
                }
                back
            }
            Some(Target::Action(Action::Back)) => match trail.history.pop() {
                Some(mut back) => {
                    // The screen may have fewer pages than when the surface left it.
                    if let Some((_, page)) = resolve(&self.screens, &back, shown.grid) {
                        back.page = page.number;
                    }
                    trail.at = back;
                    trail.at.clone()
                }
                None => return Pressed::Handled(Vec::new()),
            },
            Some(Target::Action(Action::Home)) if !at_home(trail, &self.home) => {
                *trail = Trail::home(&self.home);
                trail.at.clone()
            }
            _ => return Pressed::Handled(Vec::new()),
        };
        shown.view = shown.view.wrapping_add(1);
        self.forget_unused();
        Pressed::Handled(vec![Output::Event(Event::ScreenShown {
            surface,
            screen: to.screen,
            page: to.page,
        })])
    }

    /// The grid of an attached surface.
    pub(crate) fn grid(&self, surface: SurfaceId) -> Option<Grid> {
        self.surfaces.get(&surface).map(|shown| shown.grid)
    }

    /// The items placed on the page of a library screen that a surface shows, in the order of its keys: what it costs
    /// to find them grows with the keys of the surface, not with the placements of the screen.
    pub(crate) fn items_shown(&self, surface: SurfaceId) -> Vec<ItemId> {
        let Some(shown) = self.surfaces.get(&surface) else {
            return Vec::new();
        };
        if shown.trail.at.screen.library().is_none() {
            return Vec::new();
        }
        let Some((screen, page)) = resolve(&self.screens, &shown.trail.at, shown.grid) else {
            return Vec::new();
        };
        (page.cells.iter())
            .filter_map(|cell| match cell {
                Cell::Entry(index) => screen.placements().get(*index),
                _ => None,
            })
            .filter_map(|placement| match placement.target {
                Some(Target::Item(item)) => Some(item),
                _ => None,
            })
            .collect()
    }

    /// The screen and the page a surface shows.
    pub(crate) fn at(&self, surface: SurfaceId) -> Option<(ScreenId, usize)> {
        let at = &self.surfaces.get(&surface)?.trail.at;
        Some((at.screen.clone(), at.page))
    }

    /// The gestures the key the surface shows at `key` has actions of its own for.
    pub(crate) fn binds(&self, surface: SurfaceId, key: usize) -> Binds {
        let gestures = self.gestures(surface, key);
        Binds {
            long_press: gestures.is_some_and(|gestures| gestures.long_press.is_some()),
            double_press: gestures.is_some_and(|gestures| gestures.double_press.is_some()),
        }
    }

    /// The gestures of the placement or the slot the surface shows at `key`.
    fn gestures(&self, surface: SurfaceId, key: usize) -> Option<&Gestures<Target>> {
        let shown = self.surfaces.get(&surface)?;
        let (screen, page) = resolve(&self.screens, &shown.trail.at, shown.grid)?;
        match page.cells.get(key)? {
            Cell::Entry(index) => Some(&screen.placements()[*index].gestures),
            Cell::Slot(index) => Some(&screen.slots()[*index].gestures),
            _ => None,
        }
    }

    /// Where the behaviours of the key the surface shows at `key` are looked up: the library screen and its placement,
    /// and the placement's item. A slot of the template and a key of a screen the core made have no placement.
    pub(crate) fn place(
        &self,
        surface: SurfaceId,
        key: usize,
    ) -> Option<(Option<ConfigKey>, Option<Slug>, Option<ItemId>)> {
        let shown = self.surfaces.get(&surface)?;
        let (screen, page) = resolve(&self.screens, &shown.trail.at, shown.grid)?;
        let library = shown.trail.at.screen.library().cloned();
        match page.cells.get(key)? {
            Cell::Entry(index) => {
                let placement = &screen.placements()[*index];
                let at = library.is_some().then(|| placement.key.clone());
                Some((library, at, placement.item()))
            }
            _ => Some((library, None, None)),
        }
    }

    /// Where the surface is, the screen and its page, and the cell it shows at `key` there; none for a surface not
    /// attached or a page that is not there.
    pub(crate) fn shown_at(&self, surface: SurfaceId, key: usize) -> Option<String> {
        let shown = self.surfaces.get(&surface)?;
        let (_, page) = resolve(&self.screens, &shown.trail.at, shown.grid)?;
        Some(format!("{:?} {:?}", shown.trail.at, page.cells.get(key)))
    }

    /// What the key the surface shows at `key` is set up as: its placement or its slot of the template, with its label,
    /// icon and what it does as the screen gives them, and never what it shows now, which a widget's key changes as
    /// what it shows changes (what plays, the active profile). None for another cell, a surface not attached or a page
    /// that is not there.
    pub(crate) fn set_up_as(&self, surface: SurfaceId, key: usize) -> Option<String> {
        let shown = self.surfaces.get(&surface)?;
        let (screen, page) = resolve(&self.screens, &shown.trail.at, shown.grid)?;
        match page.cells.get(key)? {
            Cell::Entry(index) => Some(format!("{:?}", screen.placements().get(*index)?)),
            Cell::Slot(index) => Some(format!("{:?}", screen.slots().get(*index)?)),
            _ => None,
        }
    }

    /// The words of the key the surface shows at `key`, as it was last drawn: its label, which for an item is the item's
    /// title where the placement gives none (F-ACT-9). None for a key drawn without words, as an icon alone.
    pub(crate) fn tile_name(&self, surface: SurfaceId, key: usize) -> Option<&str> {
        let (_, _, _, tiles) = self.surfaces.get(&surface)?.sent.as_ref()?;
        let label = tiles.get(key)?.label.trim();
        (!label.is_empty()).then_some(label)
    }

    /// Whether the key the surface shows at `key` was last drawn blank: no words, no icon, no widget.
    pub(crate) fn blank(&self, surface: SurfaceId, key: usize) -> bool {
        let tile = (self.surfaces.get(&surface))
            .and_then(|shown| shown.sent.as_ref())
            .and_then(|(_, _, _, tiles)| tiles.get(key));
        tile.is_none_or(|tile| {
            tile.label.trim().is_empty() && tile.icon.is_none() && tile.widget.is_none()
        })
    }

    /// Marks the key as pressed while it waits to see whether a second press follows (D58).
    pub(crate) fn wait(&mut self, surface: SurfaceId, key: usize) {
        if let Some(shown) = self.surfaces.get_mut(&surface) {
            shown.pressed = Some(key);
        }
    }

    /// Marks the key whose list was asked for as busy until the list opens or the press is refused (ADR 0038).
    pub(crate) fn await_list(&mut self, surface: SurfaceId, key: usize) {
        if let Some(shown) = self.surfaces.get_mut(&surface) {
            shown.awaited = Some(key);
        }
    }

    /// Takes away the busy mark of a key whose list was asked for: it came, or it was refused.
    pub(crate) fn listed(&mut self, surface: SurfaceId) {
        if let Some(shown) = self.surfaces.get_mut(&surface) {
            shown.awaited = None;
        }
    }

    /// How many times what the keys of the surface stand for has changed; 0 for a surface that is not attached.
    pub(crate) fn view(&self, surface: SurfaceId) -> u32 {
        self.surfaces.get(&surface).map_or(0, |shown| shown.view)
    }

    /// Marks the key as refused, as feedback on the surface that asked (invariant 5).
    /// Takes away the mark of a refused key on a surface: a list of steps that moved the surface elsewhere leaves no
    /// mark on a key that was not pressed.
    pub(crate) fn forget_refusal(&mut self, surface: SurfaceId) {
        if let Some(shown) = self.surfaces.get_mut(&surface) {
            shown.refused = None;
            shown.because = None;
        }
    }

    pub(crate) fn refuse(&mut self, surface: SurfaceId, key: usize) {
        if let Some(shown) = self.surfaces.get_mut(&surface) {
            shown.refused = Some(key);
            shown.because = None;
            shown.marked_now = true;
        }
    }

    /// Says why the key of the surface that the step marked as refused did not play.
    pub(crate) fn refused_because(&mut self, surface: SurfaceId, reason: &crate::Refusal) {
        let marked = (self.surfaces.get_mut(&surface))
            .filter(|shown| shown.marked_now && shown.refused.is_some());
        if let Some(shown) = marked {
            shown.because = Some(reason.clone());
        }
    }

    /// The step is over: a refusal of a later one says nothing of the keys marked in it.
    pub(crate) fn marked(&mut self) {
        for shown in self.surfaces.values_mut() {
            shown.marked_now = false;
        }
    }

    /// The key of the surface marked as refused and why it did not play, if a play was refused.
    pub(crate) fn refusal(&self, surface: SurfaceId) -> Option<(usize, &crate::Refusal)> {
        let shown = self.surfaces.get(&surface)?;
        Some((shown.refused?, shown.because.as_ref()?))
    }

    /// Composes the tiles of every surface from the screens and from what is playing, and returns an effect
    /// for each surface whose tiles differ from what it was last sent. A surface whose screen is not there,
    /// which only a setup that did not pass validation can cause, is shown empty keys.
    /// The tiles of every surface that changed since it was last sent them, with what plays now, the station's
    /// profiles and its active one, who sees items with the names and icons the behaviours give them.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn refresh(
        &mut self,
        playback: OnOutput<'_>,
        profiles: &Profiles,
        profile: &Profile,
        (owners, household): (&BTreeMap<ConfigKey, Profile>, &ConfigKey),
        mode: Option<&ConfigKey>,
        behaviours: &Behaviours,
        progresses: &Progresses,
        favourites: &Favourites,
        series: &AllSeries,
        ceiling: Option<(u8, bool)>,
        exploration: &Exploration,
        denials: &PlayDenials,
        collections: &BTreeMap<ItemId, CollectionSetup>,
        locked: &Unlocked,
    ) -> Vec<Output> {
        let mut effects = Vec::new();
        // The screens of the library that the rules close now, before any tile shows a key into one.
        self.closed = match denials.is_empty() {
            true => BTreeMap::new(),
            false => (self.screens.library.iter())
                .filter_map(|(key, screen)| {
                    Some((
                        key.clone(),
                        closed_screen(screen, denials, collections, playback)?,
                    ))
                })
                .collect(),
        };
        for (&surface, shown) in &mut self.surfaces {
            let trail = &shown.trail;
            let (page, pages, tiles) = match resolve(&self.screens, &trail.at, shown.grid) {
                Some((screen, page)) => {
                    let lead = Lead {
                        screens: &self.screens,
                        back: !trail.history.is_empty(),
                        home: !at_home(trail, &self.home),
                        profiles,
                        profile,
                        owners,
                        household,
                        mode,
                        behaviours,
                        progresses,
                        favourites,
                        series,
                        ceiling,
                        exploration,
                        denials,
                        collections,
                        closed: &self.closed,
                        locked,
                    };
                    let tiles = (page.cells.iter().enumerate())
                        .map(|(key, cell)| {
                            let mut tile = compose(
                                &trail.at.screen,
                                screen,
                                cell,
                                shown.refused == Some(key),
                                &lead,
                                playback,
                            );
                            held(&mut tile, screen, cell, lead.profile);
                            let double_press = match cell {
                                Cell::Entry(index) => {
                                    screen.placements()[*index].gestures.double_press.is_some()
                                }
                                Cell::Slot(index) => {
                                    screen.slots()[*index].gestures.double_press.is_some()
                                }
                                _ => false,
                            };
                            let live = match key {
                                _ if shown.pressed == Some(key) => Live::Pressed,
                                _ if shown.awaited == Some(key) && shown.refused != Some(key) => {
                                    Live::Starting
                                }
                                _ => tile.live,
                            };
                            Tile {
                                live,
                                double_press,
                                ..tile
                            }
                        })
                        .collect();
                    (page.number, page.count, tiles)
                }
                None => (0, 1, vec![Tile::default(); shown.grid.keys()]),
            };
            let now = (trail.at.screen.clone(), page, pages, tiles);
            if shown.sent.as_ref() != Some(&now) {
                let (screen, _, _, tiles) = now.clone();
                shown.sent = Some(now);
                effects.push(Output::Effect(Effect::ShowTiles {
                    surface,
                    screen,
                    page,
                    pages,
                    tiles,
                }));
            }
        }
        effects
    }
}

/// Marks unavailable a key whose press would switch the station to another profile while its active profile is a
/// private one that keeps the devices from switching away (F-PRF-3): a press is refused, as it is on a key of a
/// profile or the switcher, also where the switch is one step of a list that a scene or a gesture binds to the press,
/// which refuses the whole list (ADR 0009).
fn held(tile: &mut Tile, screen: &Screen, cell: &Cell, profile: &Profile) {
    let unavailable = Badge {
        kind: BadgeKind::Unavailable,
        corner: Corner::TopRight,
    };
    if profile.lets_devices_switch() || tile.badges.contains(&unavailable) {
        return;
    }
    let (own, press) = match cell {
        Cell::Entry(index) => {
            let placement = &screen.placements()[*index];
            (placement.target.clone(), placement.gestures.press.clone())
        }
        Cell::Slot(index) => {
            let slot = &screen.slots()[*index];
            let own = match slot.content {
                SlotContent::Action(action) => Some(Target::Action(action)),
                SlotContent::Paging(_) | SlotContent::Widget(_) => None,
            };
            (own, slot.gestures.press.clone())
        }
        _ => return,
    };
    let switches = |target: Option<&Target>| {
        matches!(
            target,
            Some(Target::Profile(_) | Target::Action(Action::Switcher))
        )
    };
    let pressed = press.or_else(|| own.clone());
    let held = match &pressed {
        Some(Target::Steps(steps)) => steps.iter().any(|step| match step {
            Step::Do(target) => switches(Some(target)),
            Step::Default => switches(own.as_ref()),
        }),
        target => switches(target.as_ref()),
    };
    if held {
        tile.badges.push(unavailable);
    }
}

/// What a key binds for `gesture`; nothing where it binds none, and the key's own target is what it does.
fn bound(gestures: &Gestures<Target>, gesture: Gesture) -> Option<Target> {
    match gesture {
        Gesture::Press => gestures.press.clone(),
        Gesture::LongPress => gestures.long_press.clone(),
        Gesture::DoublePress => gestures.double_press.clone(),
    }
}

/// Whether "home" would change nothing: the surface shows the first page of the home screen and has no history.
fn at_home(trail: &Trail, home: &ConfigKey) -> bool {
    let home = ScreenId::Library(home.clone());
    trail.history.is_empty() && trail.at.screen == home && trail.at.page == 0
}

/// Where the navigation keys of a surface lead now.
struct Lead<'a> {
    screens: &'a Screens,
    /// Whether "back" leads anywhere.
    back: bool,
    /// Whether "home" leads anywhere.
    home: bool,
    /// The station's profiles, which keys that switch to one show.
    profiles: &'a Profiles,
    /// The station's active profile, which its widget shows.
    profile: &'a Profile,
    /// Every profile of the household, of which one owns what the station's output plays (F-SES-6).
    owners: &'a BTreeMap<ConfigKey, Profile>,
    /// The key of the household's profile, which owns what nobody named a profile for.
    household: &'a ConfigKey,
    /// The mode active on the station, whose behaviours are above all others (D157).
    mode: Option<&'a ConfigKey>,
    /// The behaviours, which give an item the name and icon the active profile sees it with.
    behaviours: &'a Behaviours,
    /// How far each profile got in each item, which an item's tile shows for the active profile (F-PRG-7).
    progresses: &'a Progresses,
    /// The favourites of each profile, which an item's tile and the key of favourites show for the active profile
    /// (F-ACT-14).
    favourites: &'a Favourites,
    /// The series, which a key of "continue series" is named after and counts the finished entries of.
    series: &'a AllSeries,
    /// The ceiling of the station output's volume, and whether the volume is at it or above: the "max" badge of the
    /// volume keys (F-RULE-5). Nothing for an output without a station.
    ceiling: Option<(u8, bool)>,
    /// What the rules let the active profile explore: the lock of a library key into a tree (D124).
    exploration: &'a Exploration,
    /// What the rules deny the active profile to play: the 🌙 of a key of a limit (D145).
    denials: &'a PlayDenials,
    /// The collections, which a limit closes when it closes all they list.
    collections: &'a BTreeMap<ItemId, CollectionSetup>,
    /// The screens of the library a limit closes.
    closed: &'a BTreeMap<ConfigKey, Denial>,
    /// What `unlock` keeps from the active profile now, and passes over (D155).
    locked: &'a Unlocked,
}

/// What the rules' `unlock` does to the entries of series for the active profile of a station now (D155).
#[derive(Debug, Default)]
pub(crate) struct Unlocked {
    /// The entries kept from it, with the badge of the rule's feedback, which their keys show.
    pub(crate) locked: BTreeMap<ItemId, FeedbackBadge>,
    /// The entries of each series under `unlock` that a `play: deny` keeps from it, which `unlock` and "continue
    /// series" pass over: the count of the series' key does not count them, as it does not count those the profile does
    /// not see.
    pub(crate) passed: BTreeMap<ConfigKey, alloc::collections::BTreeSet<ItemId>>,
}

impl Lead<'_> {
    /// The label and the icon of a placement: its own, or else, for an item, those that the behaviours `core.label`
    /// and `core.icon` give it for the active profile there (F-SRC-6). An empty label is none, and leaves the tile
    /// to be named after its item.
    fn look<'p>(
        &'p self,
        screen: Option<&ConfigKey>,
        placement: &'p Placement,
    ) -> (&'p str, Option<&'p Icon>) {
        let own = (placement.label.as_str(), placement.icon.as_ref());
        match placement.item() {
            Some(item) => {
                let context = Context {
                    profile: Some(&self.profile.key),
                    item_type: None,
                    screen,
                    placement: Some(&placement.key),
                    item: Some(item),
                    mode: self.mode,
                };
                self.overridden(own, &context)
            }
            None => own,
        }
    }

    /// `own` where it says something, and else what the behaviours give in the context.
    fn overridden<'p>(
        &'p self,
        (label, icon): (&'p str, Option<&'p Icon>),
        context: &Context,
    ) -> (&'p str, Option<&'p Icon>) {
        let label = match label.is_empty() {
            false => label,
            true => match self.behaviours.value(LABEL, context) {
                Some(Value::Text(label)) => label.as_str(),
                _ => "",
            },
        };
        let icon = icon.or_else(|| match self.behaviours.value(ICON, context) {
            Some(Value::Icon(icon)) => icon.as_ref(),
            _ => None,
        });
        (label, icon)
    }
}

/// The tile composer: what a cell of a resolved page looks like now. A slot of the template looks as a
/// placement with its action or its widget and with the slot's label and icon would.
fn compose(
    id: &ScreenId,
    screen: &Screen,
    cell: &Cell,
    refused: bool,
    lead: &Lead,
    playback: OnOutput<'_>,
) -> Tile {
    match cell {
        Cell::Empty => Tile::default(),
        Cell::Slot(index) => {
            let slot = &screen.slots()[*index];
            let (label, icon) = (slot.label.as_str(), slot.icon.as_ref());
            match slot.content {
                SlotContent::Action(action) => {
                    let target = Target::Action(action);
                    tile(Some(&target), label, icon, refused, lead, playback)
                }
                SlotContent::Widget(widget) => shows(widget, label, icon, lead, playback),
                // A paging slot is a paging key where the content needs one, and is never a slot cell.
                SlotContent::Paging(_) => Tile::default(),
            }
        }
        Cell::Entry(index) => {
            let placement = &screen.placements()[*index];
            let target = placement.target.as_ref();
            let (label, icon) = lead.look(id.library(), placement);
            if let Some(Target::Widget(widget)) = target {
                return shows(*widget, label, icon, lead, playback);
            }
            let mut tile = tile(target, label, icon, refused, lead, playback);
            // A key of the library into a node of a tree that the rules do not let the active profile explore keeps
            // its place and says so before it is pressed (D124). The keys of a tree's screens are only those that
            // may be explored.
            // Its badge is the one of the rule's feedback (D97).
            if let (Some(_), Some(Target::Explore(node))) = (id.library(), target)
                && let Some(denial) = lead.exploration.refusal(node, &[])
            {
                let kind = match denial.feedback.badge {
                    FeedbackBadge::Lock => BadgeKind::Lock,
                    FeedbackBadge::Limit => BadgeKind::Limit,
                    FeedbackBadge::Max => BadgeKind::Max,
                };
                tile.badges.push(Badge {
                    kind,
                    corner: Corner::TopRight,
                });
            }
            tile
        }
        // A paging key that leads nowhere keeps its place and stays dark.
        Cell::Turn(Turn { to: None, .. }) => Tile::default(),
        Cell::Turn(Turn { direction, .. }) => Tile {
            icon: Some(Icon::Emoji(String::from(match direction {
                Direction::Previous => "⬅",
                Direction::Next => "➡",
            }))),
            ..Tile::default()
        },
    }
}

/// What a widget shows now. `label` and `icon` are what it shows while it has nothing to show: those its placement or
/// its slot gives; without them the key is dark.
///
/// The active-profile widget shows the name and the icon of the station's active profile, whatever its placement
/// gives: a profile is always active, so it always has something to show (F-PRF-7). A private profile is shown as
/// [`PRIVATE`] with the [`NEUTRAL`] mark, never by its name or its icon (C-04).
///
/// The now-playing widget shows what the station's output plays of Jukelet's, or the start that timed out on it, as
/// the placement whose press started it shows it, with the configuration as it is now: its icon, and its label or
/// else the item's title; and its live state, with the busy indicator while it starts. When that placement is gone,
/// its screen is gone, or it now plays another item, the widget shows the item as such: its title and no icon. In
/// both cases the name and the icon that `core.label` and `core.icon` give the item for the active profile stand in
/// for a label and an icon the placement does not give (F-SRC-6). Position, progress and the artwork of what plays
/// come with stage C, which brings them from the outputs and sources. A badge in its
/// top right corner says whose session it is, where that is not the active profile ([`owner`]).
/// With nothing of Jukelet's there, it shows what someone else plays on the output, as the output names it: its title,
/// else its artist, else what the placement gives, with its live state and no badge, as it has no owner (F-SES-8).
fn shows(
    widget: Widget,
    label: &str,
    icon: Option<&Icon>,
    lead: &Lead,
    playback: OnOutput<'_>,
) -> Tile {
    match widget {
        Widget::ActiveProfile if lead.profile.private => Tile {
            icon: Some(Icon::Emoji(NEUTRAL.into())),
            label: PRIVATE.into(),
            widget: Some(widget),
            ..Tile::default()
        },
        Widget::ActiveProfile => Tile {
            icon: lead.profile.icon.clone(),
            label: lead.profile.name.clone(),
            widget: Some(widget),
            ..Tile::default()
        },
        Widget::NowPlaying => match playback.now() {
            // What someone else plays there: what the output says of it, and no badge, as it has no owner (F-SES-8).
            None if let Some(foreign) = playback.foreign() => Tile {
                icon: icon.cloned(),
                label: (foreign.title.clone())
                    .or_else(|| foreign.artist.clone())
                    .unwrap_or_else(|| label.into()),
                live: match foreign.state {
                    Transport::Paused => Live::Paused,
                    Transport::Transitioning => Live::Starting,
                    _ => Live::Playing,
                },
                widget: Some(widget),
                ..Tile::default()
            },
            None => Tile {
                icon: icon.cloned(),
                label: label.into(),
                widget: Some(widget),
                ..Tile::default()
            },
            Some(now) => {
                let origin = now.asked.origin.as_ref();
                // The placement's look only while it still plays this item: a change may have kept its key and
                // given it another item (found by the review of B5).
                let plays = Some(Target::Item(now.asked.item));
                let placement = origin.and_then(|origin| {
                    let screen = lead.screens.get(&origin.screen)?;
                    let mut placements = screen.placements().iter();
                    placements.find(|placement| placement.key == origin.placement)
                });
                let placement = placement.filter(|placement| placement.target == plays);
                let own = match placement {
                    Some(placement) => (placement.label.as_str(), placement.icon.as_ref()),
                    None => ("", None),
                };
                // The item's own name and icon for the active profile, there where it was pressed if that is still
                // the placement that plays it.
                let context = Context {
                    profile: Some(&lead.profile.key),
                    item_type: None,
                    screen: (origin.filter(|_| placement.is_some()))
                        .and_then(|origin| origin.screen.library()),
                    placement: placement.map(|placement| &placement.key),
                    item: Some(now.asked.item),
                    mode: lead.mode,
                };
                let (label, icon) = lead.overridden(own, &context);
                let label = match label.is_empty() {
                    true => now.asked.title.clone(),
                    false => label.into(),
                };
                // Whether what plays is a favourite of the active profile (D67), in the top left corner, since the top
                // right one is the owner's: the busy indicator covers it while the item starts. A start that did not
                // play has no session, and the key of favourites refuses it: no heart then (found by the review of G1).
                let plays = now.live != Live::Failed;
                let favourite = (plays && lead.favourites.is(&lead.profile.key, now.asked.item))
                    .then_some(Badge {
                        kind: BadgeKind::Favourite,
                        corner: Corner::TopLeft,
                    });
                Tile {
                    icon: icon.cloned(),
                    label,
                    live: now.live,
                    badges: favourite.into_iter().chain(owner(lead, playback)).collect(),
                    widget: Some(widget),
                    double_press: false,
                    label_required: false,
                }
            }
        },
    }
}

/// The badge of the profile that owns the session of the station's output (F-SES-6), in the top right corner: the
/// top left one is the busy indicator's. It shows whenever the owner is not the station's active profile, whether the
/// station offers the owner or not, as a session may come from outside the station: from the remote, a rule or a group.
/// The active profile's own session needs none, and neither does one of the household's profile, which is nobody's. A
/// private owner is "another profile" with the [`NEUTRAL`] mark, never its name (F-SES-6, C-04). A profile the
/// household no longer has gets none: its name and icon are not known.
fn owner(lead: &Lead, playback: OnOutput<'_>) -> Option<Badge> {
    let session = playback.session()?;
    let key = &session.whose.owner;
    if *key == lead.profile.key || key == lead.household {
        return None;
    }
    let profile = lead.owners.get(key)?;
    if profile.private {
        return Some(Badge {
            kind: BadgeKind::Owner {
                name: ANOTHER_PROFILE.into(),
                mark: OwnerMark::Emoji(NEUTRAL.into()),
            },
            corner: Corner::TopRight,
        });
    }
    let mark = match &profile.icon {
        Some(Icon::Emoji(emoji))
        | Some(Icon::Picture {
            instead: Some(emoji),
            ..
        }) => OwnerMark::Emoji(emoji.clone()),
        // The first letter, not the first character: a name may start with an emoji or a digit, which the font of
        // labels may not have. A name without a letter gets no badge.
        _ => {
            let letter = profile.name.chars().find(|c| c.is_alphabetic())?;
            OwnerMark::Letter(letter.to_uppercase().next()?)
        }
    };
    Some(Badge {
        kind: BadgeKind::Owner {
            name: profile.name.clone(),
            mark,
        },
        corner: Corner::TopRight,
    })
}

/// What the active-profile widget says of a private profile in place of its name: the neutral value of C-04, which the
/// API and external state report too. It is the same in every language, as the word `max` of a volume key is, since a
/// tile's label is not a message of the catalogues.
const PRIVATE: &str = crate::profile::PRIVATE;

/// What an owner badge says of a private profile in place of its name, for those who hear the badge read.
const ANOTHER_PROFILE: &str = "another profile";

/// The mark of a profile that is not named: a silhouette, which says that someone listens and not who.
const NEUTRAL: &str = "👤";

/// The rule that closes `item` to the active profile with the badge `limit` (D145): one that denies the item itself, as
/// a press on it would be refused, or, for a collection, every item it lists, or the container it lists the entries of.
/// A collection of favourites, which changes with every mark, is never closed so. A denial with another badge shows
/// only when a press meets it (D97).
pub(crate) fn closed_item(
    item: ItemId,
    denials: &PlayDenials,
    collections: &BTreeMap<ItemId, CollectionSetup>,
    playback: OnOutput<'_>,
) -> Option<Denial> {
    if denials.is_empty() {
        return None;
    }
    let limit = |denial: Denial| (denial.feedback.badge == FeedbackBadge::Limit).then_some(denial);
    if let Some(denial) = playback.denial(item, denials) {
        return limit(denial);
    }
    match &collections.get(&item)?.rule {
        collection::Rule::Static(items) => {
            let mut denials = items.iter().map(|item| playback.denial(*item, denials));
            let first = limit(denials.next()??)?;
            denials
                .all(|denial| {
                    denial.is_some_and(|denial| denial.feedback.badge == FeedbackBadge::Limit)
                })
                .then_some(first)
        }
        collection::Rule::Latest { of, .. } | collection::Rule::Random { of, .. } => {
            limit(playback.denial(*of, denials)?)
        }
        collection::Rule::Favourites(_) => None,
    }
}

/// The rule that closes a screen of the library with the badge `limit` (D145): it has an item, and every key of it
/// that plays or opens something is an item a limit closes; the first such item's rule. Keys of navigation, of the
/// volume and of widgets do not count; a key into another screen, a series, a tree or a profile keeps it open.
fn closed_screen(
    screen: &Screen,
    denials: &PlayDenials,
    collections: &BTreeMap<ItemId, CollectionSetup>,
    playback: OnOutput<'_>,
) -> Option<Denial> {
    let mut first = None;
    for placement in screen.placements() {
        match &placement.target {
            Some(Target::Item(item)) => {
                let denial = closed_item(*item, denials, collections, playback)?;
                first.get_or_insert(denial);
            }
            Some(Target::Action(_) | Target::Widget(_)) | None => {}
            Some(_) => return None,
        }
    }
    first
}

/// What a key that stands for `target` looks like now, with the label and the icon its placement gives.
fn tile(
    target: Option<&Target>,
    label: &str,
    icon: Option<&Icon>,
    refused: bool,
    lead: &Lead,
    playback: OnOutput<'_>,
) -> Tile {
    let (named, own) = match target {
        // A key that leads nowhere keeps its place and stays dark, as a paging key does.
        Some(Target::Action(Action::Back)) if !lead.back => return Tile::default(),
        Some(Target::Action(Action::Home)) if !lead.home => return Tile::default(),
        // A placement without a label of its own is named after its item or its screen.
        Some(Target::Item(item)) => (playback.title(*item), None),
        Some(Target::Screen(to)) => (lead.screens.library.get(to).map(Screen::name), None),
        Some(Target::Series(series) | Target::SeriesEntries(series)) => (
            lead.series.setup(series).map(|setup| setup.name.as_str()),
            None,
        ),
        // The configuration names a key of a profile after the profile, and gives it the profile's icon.
        Some(Target::Profile(_)) => (None, None),
        // A key into a tree is named by its placement: the node's name on a screen of the tree.
        Some(Target::Explore(_)) => (None, None),
        Some(Target::Action(Action::Back)) => (None, Some("↩")),
        Some(Target::Action(Action::Home)) => (None, Some("🏠")),
        Some(Target::Action(Action::Switcher)) => (None, Some("👥")),
        // A digit is named by its placement, and so is a letter.
        Some(Target::Action(Action::Digit { .. } | Action::Letter)) => (None, None),
        Some(Target::Action(Action::Search)) => (None, Some("🔍")),
        Some(Target::Action(Action::Volume { by })) if *by < 0 => (None, Some("🔉")),
        Some(Target::Action(Action::Volume { .. })) => (None, Some("🔊")),
        Some(Target::Action(Action::VolumeSet { .. })) => (None, Some("🔈")),
        Some(Target::Action(Action::Oops)) => (None, Some("⏪")),
        Some(Target::Action(Action::SayNowPlaying)) => (None, Some("🎵")),
        Some(Target::Action(Action::SayTileName)) => (None, Some("❔")),
        Some(Target::Action(Action::SayTime)) => (None, Some("🕐")),
        Some(Target::Action(Action::SayProfile)) => (None, Some("🎧")),
        Some(Target::Action(Action::ItemName)) => (None, Some("❔")),
        Some(Target::Action(Action::ItemPin)) => (None, Some("📌")),
        // A screen to pin to is named as the screen is.
        Some(Target::PinTo(to)) => (lead.screens.library.get(to).map(Screen::name), None),
        // What a press does: pause while the station's output plays, else play.
        Some(Target::Action(Action::PlayPause { .. })) if playback.plays() => (None, Some("⏸")),
        Some(Target::Action(Action::PlayPause { .. })) => (None, Some("▶️")),
        Some(Target::Action(Action::Next)) => (None, Some("⏭")),
        Some(Target::Action(Action::Previous)) => (None, Some("⏮")),
        // Whether what the station's output plays or holds paused is a favourite of the active profile (D67): what a
        // press would undo. With nothing there, the empty heart, which a press does not fill.
        Some(Target::Action(Action::Favourite)) => match playback.session() {
            Some(session) if lead.favourites.is(&lead.profile.key, session.item()) => {
                (None, Some("❤️"))
            }
            _ => (None, Some("🤍")),
        },
        // "How many are left?", which a placement binds as its own action (D111).
        Some(Target::Command(Command::SayLeft(_))) => (None, Some("⏳")),
        // Composed by `shows`; a widget's own label and icon are what it shows while it has nothing to show.
        // Only a gesture binds a list of steps; the key shows what it stands for.
        Some(Target::Widget(_) | Target::Steps(_) | Target::Command(_)) | None => (None, None),
    };
    let live = match target {
        _ if refused => Live::Refused,
        Some(Target::Item(item)) => playback.live(*item),
        // A key of a series shows what plays when an entry of the series plays.
        Some(Target::Series(series)) => match playback.now() {
            Some(now)
                if (lead.series.playable(series))
                    .is_some_and(|entries| entries.contains(&now.asked.item)) =>
            {
                now.live
            }
            _ => Live::Idle,
        },
        _ => Live::Idle,
    };
    let label = match label.is_empty() {
        true => named.unwrap_or_default().into(),
        false => label.into(),
    };
    // "Back", "home" and the volume have an icon of their own unless the placement or the slot gives one. Play and pause shows
    // what a press does, whatever the placement gives, and so does the favourite key. An item shows the picture its
    // source has of it unless the placement or a behaviour gives an icon (NF-OFF-3).
    let icon = match target {
        Some(Target::Action(Action::PlayPause { .. } | Action::Favourite)) => {
            own.map(|icon| Icon::Emoji(icon.into()))
        }
        Some(Target::Item(item)) if icon.is_none() && playback.artwork(*item) => {
            Some(Icon::Picture {
                image: ImageRef::Artwork(*item),
                instead: None,
                as_given: playback.artwork_as_given(*item),
            })
        }
        _ => icon
            .cloned()
            .or_else(|| own.map(|icon| Icon::Emoji(icon.into()))),
    };
    // An item the core was not given is one its source does not have, or not now.
    let badges = match target {
        // How far the active profile got in the item (F-PRG-7), in the top left corner, which the busy indicator
        // covers while the item starts; an item its source does not have now keeps it (found by the review of D2).
        Some(Target::Item(item)) => {
            let progress = lead.progresses.get(&lead.profile.key, *item);
            let kind = progress.and_then(|progress| match progress {
                Progress { finished: true, .. } => Some(BadgeKind::Finished),
                Progress { position_ms, .. } if *position_ms > 0 => Some(BadgeKind::InProgress),
                _ => None,
            });
            // What needs a connection that is away is offline, whether the node knows it or not (ADR 0018); what the
            // active profile hears with an account that is not signed in needs the sign-in, whether the node knows it
            // or not (F-SRC-9), and says so only while its connection is there, as nobody signs in without one. What
            // the source does not have, and what the station's output plays in none of its forms (F-OUT-5,
            // ADR 0015), is unavailable. Each says why a press does nothing, and goes before the mark of a favourite
            // in their corner (D67).
            let unavailable = if playback.offline(*item) {
                Some(BadgeKind::Offline)
            } else if playback.unauthorised(*item, lead.behaviours, &lead.profile.key, lead.mode) {
                Some(BadgeKind::AuthorisationNeeded)
            } else {
                (playback.title(*item).is_none() || playback.unplayable(*item))
                    .then_some(BadgeKind::Unavailable)
            };
            // An entry of a series that `unlock` keeps from the profile says so wherever it is (D155, S-28).
            let locked = (lead.locked.locked.get(item)).map(|badge| match badge {
                FeedbackBadge::Limit => BadgeKind::Limit,
                FeedbackBadge::Lock | FeedbackBadge::Max => BadgeKind::Lock,
            });
            // A limit that closes the item says so before a press (D145), after what is away and before a favourite.
            let top_right = unavailable
                .or(locked)
                .or_else(|| {
                    closed_item(*item, lead.denials, lead.collections, playback)
                        .map(|_| BadgeKind::Limit)
                })
                .or_else(|| {
                    (lead.favourites.is(&lead.profile.key, *item)).then_some(BadgeKind::Favourite)
                });
            (kind.into_iter().map(|kind| (kind, Corner::TopLeft)))
                .chain(top_right.map(|kind| (kind, Corner::TopRight)))
                .map(|(kind, corner)| Badge { kind, corner })
                .collect()
        }
        // How many entries of the series the active profile finished, of how many (F-PRG-7), in the top right corner:
        // the busy indicator takes the top left one while an entry starts.
        Some(Target::Series(series)) => {
            let usable = |entry| {
                playback.usable(entry, lead.behaviours, &lead.profile.key, lead.mode)
                    && !(lead.locked.passed.get(series))
                        .is_some_and(|passed| passed.contains(&entry))
            };
            (lead
                .series
                .count(series, lead.progresses, &lead.profile.key, usable))
            .map(|(done, total)| Badge {
                kind: BadgeKind::Count { done, total },
                corner: Corner::TopRight,
            })
            .into_iter()
            .collect()
        }
        // A volume key that goes no higher says so before it is pressed (F-RULE-5): one that raises the volume while it
        // is at the ceiling, and one that sets more than the ceiling, which a press would cap.
        Some(Target::Action(Action::Volume { by }))
            if *by > 0 && lead.ceiling.is_some_and(|(_, at)| at) =>
        {
            vec![Badge {
                kind: BadgeKind::Max,
                corner: Corner::TopRight,
            }]
        }
        Some(Target::Action(Action::VolumeSet { percent }))
            if lead.ceiling.is_some_and(|(ceiling, _)| *percent > ceiling) =>
        {
            vec![Badge {
                kind: BadgeKind::Max,
                corner: Corner::TopRight,
            }]
        }
        // A screen of the library whose items a limit all closes (D145).
        Some(Target::Screen(to)) if lead.closed.contains_key(to) => vec![Badge {
            kind: BadgeKind::Limit,
            corner: Corner::TopRight,
        }],
        // A profile the station does not offer, and every profile and the switcher while the active profile is a
        // private one that keeps the devices from switching away from it (F-PRF-3): a press is refused.
        Some(Target::Profile(_) | Target::Action(Action::Switcher))
            if !lead.profile.lets_devices_switch() =>
        {
            vec![Badge {
                kind: BadgeKind::Unavailable,
                corner: Corner::TopRight,
            }]
        }
        Some(Target::Profile(profile)) if lead.profiles.get(profile).is_none() => vec![Badge {
            kind: BadgeKind::Unavailable,
            corner: Corner::TopRight,
        }],
        _ => Vec::new(),
    };
    // An item whose source asks that what plays be named where it is shown keeps a line of its label beside a
    // picture shown as given.
    let label_required = match target {
        Some(Target::Item(item)) => playback.metadata_required(*item),
        _ => false,
    };
    Tile {
        icon,
        label,
        live,
        badges,
        widget: None,
        double_press: false,
        label_required,
    }
}
