//! Screens and placements (ADR 0011).
//!
//! A screen has content and a layout, and the slots of a layout template. This module has the library screen,
//! whose content is a list of placements, with the automatic layout or a fixed one with a variant per grid, and
//! the slots its template reserves on every page; dynamic screens are added to it as they are built. A
//! placement may lead to another screen of the library, which is how screens form a tree that a surface
//! navigates (F-ACT-1).

use crate::id::{ConfigKey, ItemId, ParseKeyError, Slug};
use crate::layout::{Anchor, Direction, Grid, Page, Pinned, Position, Slots};
use crate::tile::{Icon, Widget};
use crate::tree::NodeAt;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

/// One entry of a library screen: what is shown at a key and what it stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    /// The placement's own key within its screen, so that statistics and undo can refer to a tile even when two
    /// tiles of one screen show the same item (ADR 0020).
    pub key: Slug,
    /// Where the placement comes in the screen's manual order; lower is earlier. Placements with the same
    /// order are sorted by key. A number instead of a list position lets a higher configuration layer move one
    /// placement without restating the others (ADR 0005).
    pub order: i32,
    pub label: String,
    pub icon: Option<Icon>,
    /// What a press on the placement does; nothing for a placement that only shows a label or an icon.
    pub target: Option<Target>,
    /// What a long and a double press on the placement do, where they do something of their own (F-ACT-7).
    pub gestures: Gestures<Target>,
}

/// What a key does for a press, a long press and a double press (F-ACT-7, F-ACT-15), where the configuration binds
/// one. A press without a binding does what the key stands for. A key without a long press of its own does what
/// `core.gesture.long-press` says; a double press is formed only on a key that has one, since only such a key waits
/// after a press to see whether a second follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Gestures<T> {
    pub press: Option<T>,
    pub long_press: Option<T>,
    pub double_press: Option<T>,
}

impl<T> Default for Gestures<T> {
    fn default() -> Self {
        Self {
            press: None,
            long_press: None,
            double_press: None,
        }
    }
}

impl<T> Gestures<T> {
    /// The same bindings, each made into another kind of target.
    pub fn map<U>(self, mut into: impl FnMut(T) -> U) -> Gestures<U> {
        Gestures {
            press: self.press.map(&mut into),
            long_press: self.long_press.map(&mut into),
            double_press: self.double_press.map(into),
        }
    }
}

impl Placement {
    /// The item the placement plays, if it plays one.
    pub fn item(&self) -> Option<ItemId> {
        match self.target {
            Some(Target::Item(item)) => Some(item),
            _ => None,
        }
    }
}

/// What a placement stands for (`docs/config-schema.md`, section 4): an item, another screen, a series, a profile, a
/// widget or a bare action. Collections come with their feature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// An item, which a press plays.
    Item(ItemId),
    /// A screen of the library, which a press opens: the surface goes to its first page and remembers where it
    /// was, so that [`Action::Back`] returns there.
    Screen(ConfigKey),
    /// An action of its own, without an item.
    Action(Action),
    /// A widget, which shows something that changes by itself; a press on it does nothing. The placement's label
    /// and icon are what it shows while it has nothing to show.
    Widget(Widget),
    /// A profile, which a press makes the station's active one (`profile.switch`, F-PRF-2). The key shows the
    /// profile's name and icon unless the placement gives its own.
    Profile(ConfigKey),
    /// A series, by its key in the configuration: "continue series" (F-PRG-3, ADR 0012). A press plays the entry
    /// that comes next for the active profile; the key shows how many of its entries the profile finished.
    Series(ConfigKey),
    /// The entries of a series, by its key in the configuration (`series-entries`, D156): a press opens the screen the
    /// core makes of them ([`ScreenId::Series`]).
    SeriesEntries(ConfigKey),
    /// A node of a source's tree, or the top of the tree (`explore`, D49): a press opens the screen the core makes of
    /// it ([`ScreenId::Tree`]).
    Explore(NodeAt),
    /// Several steps under one press (F-ACT-15, ADR 0009), in the order written, at most [`MOST_STEPS`]. Only a
    /// gesture binds one; the placement or slot keeps its own target, which the step [`Step::Default`] does.
    Steps(Vec<Step>),
    /// A one-off action that a rule does too (D101, D126): only a gesture binds one, as its action or a step of its
    /// list, written there or by a scene. [`Command::SayLeft`], which no rule does, a placement binds too (D111).
    Command(Command),
    /// A screen of the library to pin an item to, on the screen the core makes of those a profile may pin to
    /// ([`ScreenId::PinTo`]): a press places the item there (F-EXP-6). No configuration writes it.
    PinTo(ConfigKey),
}

/// A one-off action of a station that a press and a rule both do, and that shows nothing of its own (D101, D126);
/// [`Command::SayLeft`] only a press does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `playback.stop`: what plays on the station's output stops; with `after`, the station's timer `timer` starts
    /// and stops it when it runs out, whatever plays then (D127). With `fade_ms` above 0 what plays fades out over that
    /// long first (D133); with `from_press`, every press on the station starts the timer again (D134).
    Stop {
        after: Option<(ConfigKey, u32)>,
        fade_ms: u32,
        from_press: bool,
    },
    /// `timer.start`: the station's timer of this name runs out after this many milliseconds, starting again if it
    /// runs (D102).
    StartTimer { timer: ConfigKey, after_ms: u32 },
    /// `timer.cancel`: the station's timer of this name stops without running out.
    CancelTimer(ConfigKey),
    /// `http.request`: the configuration's HTTP request of this name is sent (F-ACT-4).
    Request(ConfigKey),
    /// `say.left`: "how many are left today?", what is left of a limit's count for the station's active profile, said
    /// in the household's words (F-ACT-10, D110, D111).
    SayLeft(Left),
}

/// What `say.left` says: how far the counter of the rule `rule` is from the least count its condition compares it with,
/// in the words of `say`, by the language tag of the node's messages (`en`, `pl`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Left {
    pub rule: ConfigKey,
    pub say: BTreeMap<String, Forms>,
}

/// The household's words for a number, one for each plural category of its language that it gives (D111), in which
/// `{left}` stands for the number. `zero` is the household's own, for nothing left, and `other` stands in for any
/// category it does not give.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Forms {
    pub zero: Option<String>,
    pub one: Option<String>,
    pub few: Option<String>,
    pub many: Option<String>,
    pub other: Option<String>,
}

impl Command {
    /// The action as the configuration writes it in `do`.
    pub fn name(&self) -> &'static str {
        match self {
            Command::Stop { .. } => "playback.stop",
            Command::StartTimer { .. } => "timer.start",
            Command::CancelTimer(_) => "timer.cancel",
            Command::Request(_) => "http.request",
            Command::SayLeft(_) => "say.left",
        }
    }
}

/// The most steps one press runs (ADR 0009).
pub const MOST_STEPS: usize = 16;

/// A step of a list that a gesture binds (F-ACT-15).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// What a target does, as a press on a key with it does.
    Do(Target),
    /// `tile.default`: what the key does without the binding: plays its item, continues its series, opens its screen,
    /// or does its action.
    Default,
}

/// A bare action. Layout templates (ADR 0011) put the same actions into fixed slots ([`Slot`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    /// `nav.back`: back to the screen and page the surface showed before it opened the one it shows.
    Back,
    /// `nav.home`: to the first page of the home screen, forgetting the way there.
    Home,
    /// `volume.step`: the volume of the station's output up or down by this many points, within the station's
    /// ceiling.
    Volume { by: i8 },
    /// `playback.oops`: back to what the station's output played, and at what volume, before the last press that
    /// started something there, within the household's time (F-ACT-3, D70 to D73).
    Oops,
    /// `volume.set`: the volume of the station's output to this per cent, or to the station's ceiling where it is
    /// lower.
    VolumeSet { percent: u8 },
    /// `playback.play-pause`: pauses what the station's output plays of Jukelet's, or goes on with what it paused
    /// (F-ACT-3); with neither, plays again the item last asked for, as `replay` says (D19).
    PlayPause { replay: Replay },
    /// `profile.switcher`: opens the screen the core makes of the station's selectable profiles (F-PRF-2, row A3).
    Switcher,
    /// A digit of a PIN, on the screen the core makes to ask for one (F-PRF-10). No configuration writes it.
    Digit { digit: u8 },
    /// The letters that search, or narrow further, what the screen shows: on the screen of a node of a tree and on what
    /// a search of one found, where the core puts it (F-EXP-4, D122). No configuration writes it.
    Search,
    /// A letter, or a group of letters, of a search, labelled by its placement: on the screens of letters the core makes
    /// (F-EXP-4, D120, D121). No configuration writes it.
    Letter,
    /// `playback.next`: the next item of the station's session, as `core.next` says (F-ACT-3; milestone 0.2, row D3).
    Next,
    /// `playback.previous`: the item from its start, after its first seconds; else the item before it in the session
    /// (F-ACT-3).
    Previous,
    /// `favourite.toggle`: the item that the station's output plays or holds paused becomes a favourite of the
    /// station's active profile, or stops being one (F-ACT-14, D66).
    Favourite,
    /// `say.now-playing`: "what's this song?", said on the station's output: what it plays of Jukelet's, by what the
    /// output says it plays, as the song a radio station names, or by the item's title (F-ACT-8).
    SayNowPlaying,
    /// `say.tile-name`: "what's this?", the name of the key as it is drawn, said on the station's output (F-ACT-9).
    SayTileName,
    /// `say.time`: "what time is it?", the household's time, said on the station's output (F-ACT-10).
    SayTime,
    /// `say.profile`: "who is listening?", the station's active profile, said on its output (F-ACT-10).
    SayProfile,
    /// "What's this?" on the menu of an item: the item's name, said on the station's output (F-ACT-9, F-EXP-6). No
    /// configuration writes it.
    ItemName,
    /// "Pin" on the menu of an item: the item is placed on a screen of the library, which is chosen first where the
    /// profile has several (F-EXP-6). No configuration writes it.
    ItemPin,
}

/// Which item the key of play and pause plays again when nothing of Jukelet's plays or is paused (D19).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Replay {
    /// `always`: the item last asked for, however it ended: it did not play, Jukelet stopped it, or the output
    /// stopped it by itself, as at the end of a story, or as when someone plays something else on the speaker.
    #[default]
    Always,
    /// `after-stop`: only an item that did not play or that Jukelet stopped, not one the output stopped by itself.
    AfterStop,
    /// `never`: nothing; the press is refused.
    Never,
}

/// How a screen puts its placements on keys (ADR 0011, F-SCR-2).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Layout {
    /// In the screen's order, flowed along the rows and paged by the surface's number of keys.
    #[default]
    Automatic,
    /// Arranged by hand for some grids: a surface whose grid has a variant is laid out as the variant says, and
    /// any other surface automatically, over the same placements.
    Fixed(Vec<Variant>),
}

/// The arrangement of a fixed layout for one grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variant {
    pub grid: Grid,
    /// The keys of the first page that the variant gives to placements, by the placements' keys. The other
    /// placements flow around them ([`Pinned`]).
    pub positions: BTreeMap<Slug, Position>,
}

/// A fixed slot of a layout template (ADR 0011, F-SCR-3): a key that shows the same thing on every page of every
/// screen that has the template, found on each grid by its anchor, never by an index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    /// The slot's own key within its template, by which a screen drops it.
    pub key: Slug,
    pub anchor: Anchor,
    pub content: SlotContent,
    /// The slot's own label, as a placement's is: empty for none, which leaves the key as its content names it.
    pub label: String,
    /// The slot's own icon, as a placement's is: it stands in for the one its action shows, or is what its widget
    /// shows while it has nothing to show. A paging slot has none.
    pub icon: Option<Icon>,
    /// What a long and a double press on the slot's key do, where they do something of their own (F-ACT-7).
    pub gestures: Gestures<Target>,
}

/// What a slot shows and does. The other contents of the schema draft (volume, "what's this song", the active
/// profile) come with their features.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SlotContent {
    /// A key with this action, as a placement with the bare action and the slot's label and icon would be.
    Action(Action),
    /// A key with this widget, as a placement with the widget and the slot's label and icon would be.
    Widget(Widget),
    /// Where the paging key in this direction goes when the content needs paging keys. Its key holds content
    /// when it does not (ADR 0011: the automatic layout adds paging slots only when the content overflows).
    Paging(Direction),
}

impl SlotContent {
    /// The direction a paging slot turns; nothing for a slot that holds its key.
    pub fn turns(self) -> Option<Direction> {
        match self {
            SlotContent::Paging(direction) => Some(direction),
            SlotContent::Action(_) | SlotContent::Widget(_) => None,
        }
    }
}

/// A library screen: placements in their order, a layout, and the slots of its layout template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    key: ConfigKey,
    name: String,
    placements: Vec<Placement>,
    layout: Layout,
    /// The slots of the screen's layout template, without those the screen drops; none if it has no template.
    slots: Vec<Slot>,
    /// The variants of a fixed layout resolved against the placements and the slots, in the order of the
    /// layout's variants.
    pinned: Vec<Pinned>,
}

impl Screen {
    /// A screen with the given placements, which are put in the screen's order. Two placements with the same
    /// key are refused.
    pub fn new(
        key: ConfigKey,
        name: impl Into<String>,
        placements: impl IntoIterator<Item = Placement>,
    ) -> Result<Self, DuplicatePlacement> {
        let mut placements: Vec<Placement> = placements.into_iter().collect();
        placements.sort_by(|a, b| (a.order, &a.key).cmp(&(b.order, &b.key)));
        // Equal keys are next to each other only if their order is equal too, so look at all of them.
        let mut keys: Vec<&Slug> = placements.iter().map(|placement| &placement.key).collect();
        keys.sort();
        if let Some(pair) = keys.windows(2).find(|pair| pair[0] == pair[1]) {
            return Err(DuplicatePlacement {
                screen: key,
                placement: pair[0].clone(),
            });
        }
        Ok(Self {
            key,
            name: name.into(),
            placements,
            layout: Layout::Automatic,
            slots: Vec::new(),
            pinned: Vec::new(),
        })
    }

    /// The screen with this layout in place of the one it had. What a variant says of a placement the screen
    /// does not have is passed over, and so is a grid that an earlier variant is for; the configuration's
    /// validation refuses both, and whatever else a variant cannot mean ([`Pinned::around`]).
    pub fn with_layout(mut self, layout: Layout) -> Self {
        self.layout = layout;
        self.pin();
        self
    }

    /// The screen with these slots of a layout template in place of the ones it had, in the template's order:
    /// of two slots that fall on one key of a small grid, the earlier takes it. The template, its inheritance
    /// and the slots a screen drops are the configuration's to resolve; the screen has the slots that are left.
    /// A slot outside a grid is not on it, and a variant's position at a slot's key is passed over
    /// ([`Pinned::around`]).
    pub fn with_slots(mut self, slots: impl IntoIterator<Item = Slot>) -> Self {
        self.slots = slots.into_iter().collect();
        self.pin();
        self
    }

    /// The screen without the placements `hidden` names, as if they had never been on it: the others close up in
    /// the screen's order, and what a variant says of a hidden one is passed over, as of any placement the screen
    /// does not have. Its layout, slots and the variants' other positions stay.
    pub fn without(&self, hidden: impl Fn(&Placement) -> bool) -> Self {
        let mut screen = self.clone();
        screen.placements.retain(|placement| !hidden(placement));
        screen.pin();
        screen
    }

    /// Resolves the variants of a fixed layout against the placements and the slots.
    fn pin(&mut self) {
        self.pinned = match &self.layout {
            Layout::Automatic => Vec::new(),
            Layout::Fixed(variants) => {
                let index: BTreeMap<&Slug, usize> = (self.placements.iter().enumerate())
                    .map(|(index, placement)| (&placement.key, index))
                    .collect();
                let mut pinned: Vec<Pinned> = Vec::with_capacity(variants.len());
                for variant in variants {
                    if pinned.iter().any(|known| known.grid() == variant.grid) {
                        continue;
                    }
                    let positions = (variant.positions.iter())
                        .filter_map(|(key, position)| Some((*index.get(key)?, *position)));
                    let slots = self.slots_on(variant.grid);
                    pinned.push(Pinned::around(slots, self.placements.len(), positions));
                }
                pinned
            }
        };
    }

    /// The keys the screen's slots take on a grid.
    pub fn slots_on(&self, grid: Grid) -> Slots {
        let slots = (self.slots.iter()).map(|slot| (slot.anchor, slot.content.turns()));
        Slots::on(grid, slots)
    }

    pub fn key(&self) -> &ConfigKey {
        &self.key
    }

    /// The name shown to people; the key never is (ADR 0020).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The placements in the screen's order.
    pub fn placements(&self) -> &[Placement] {
        &self.placements
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The slots of the screen's layout template, without those the screen drops.
    pub fn slots(&self) -> &[Slot] {
        &self.slots
    }

    /// Resolves one page of the screen for a key grid: with the variant of a fixed layout for exactly that grid
    /// if there is one, and automatically otherwise, both around the slots of the screen's template, so that
    /// they are at their anchors on every page and no placement is lost on any surface (S-18). An entry of the
    /// page is an index into [`placements`](Self::placements), and a slot an index into
    /// [`slots`](Self::slots).
    pub fn page(&self, grid: Grid, page: usize) -> Page {
        match self.pinned.iter().find(|pinned| pinned.grid() == grid) {
            Some(pinned) => pinned.page(page),
            None => self.slots_on(grid).automatic(self.placements.len(), page),
        }
    }
}

/// What a surface shows: a screen of the configuration's library, or one that the core makes itself: the list of a
/// container's entries (row C3 of the plan of 0.2), the profile switcher and the PIN digits (row A3), and a node of a
/// source's tree (row E1a of the plan of 0.3), a search of one (row E4) and the entries of a series (row B6). Each is a
/// variant; code that tells screens apart names every variant, so that a new one is handled where it must be.
///
/// It is written as text, as the API shows it: a library screen as its configuration key (`stories`,
/// `classic-tales/stories`). Screens that the core makes are written so that they can be no configuration key: a
/// list as the item's identifier (`itm_…`), the switcher as `@profiles`, the PIN of a profile as `@pin/<key>`, and a
/// node of a tree as `@tree/<source>/<node key>`, or `@tree/<source>` for the top of the tree, a search as
/// `@letters/…` and `@found/…`, the entries of a series as `@series/<key>`, and a notice as `@notice`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ScreenId {
    Library(ConfigKey),
    /// The entries of a container, an album or a folder, listed by its source (row C3, F-BEH-2).
    Children(ItemId),
    /// The station's selectable profiles, each a key that switches to it (F-PRF-2, row A3).
    Profiles,
    /// The digits that ask for the PIN of this profile before a device switches to it (F-PRF-4, F-PRF-10). It is a
    /// dialogue: leaving it, or the surface's leaving, goes back to the screen before it.
    Pin(ConfigKey),
    /// A node of a source's tree, or the top of the tree: its child nodes, each a key that opens it, then its entries
    /// (D49, F-EXP-1).
    Tree(NodeAt),
    /// The letters that narrow a search of a node of a tree after the keys typed so far (F-EXP-4, D120); with a group,
    /// the letters of that group, which a key of the group opened (D121).
    Letters(Search, Option<String>),
    /// What of a node of a tree has a word that starts with the keys typed (F-EXP-4, C-17, D122).
    Found(Search),
    /// The entries of a series in its order, each a key that plays it; under `unlock`, those up to the first the active
    /// profile has not finished (F-PRG-3, D156).
    Series(ConfigKey),
    /// The menu of an item, which a long press on its tile in exploration opens for a profile that may pin: "what's
    /// this?" and "pin" (F-EXP-6). A dialogue.
    Menu(ItemId),
    /// The screens of the library an item may be pinned to, each a key that places it there, where the profile has
    /// more than one (F-EXP-6). A dialogue.
    PinTo(ItemId),
    /// What the host shows on every surface for a while, such as the setup code of a node without users (ADR 0023). A
    /// dialogue, which a press on any key leaves.
    Notice,
}

/// A search of a node of a tree by letters: the node, and the keys typed so far, each as its key is labelled: a letter,
/// or the letters of a group (F-EXP-4). A label is letters only.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Search {
    pub node: NodeAt,
    pub typed: Vec<String>,
}

impl Search {
    /// The search of `node` with nothing typed.
    pub fn of(node: NodeAt) -> Self {
        Self {
            node,
            typed: Vec::new(),
        }
    }

    /// The same search after one more key.
    pub fn then(&self, key: String) -> Self {
        let mut typed = self.typed.clone();
        typed.push(key);
        Self {
            node: self.node.clone(),
            typed,
        }
    }
}

impl ScreenId {
    /// The key of the library screen, if this is one. The behaviours' rungs of a screen (ADR 0010, rungs 6 and 7)
    /// are those of a library screen, so a screen the core makes has none of its own; a new variant decides here
    /// whether that holds for it too.
    pub fn library(&self) -> Option<&ConfigKey> {
        match self {
            ScreenId::Library(key) => Some(key),
            ScreenId::Children(_)
            | ScreenId::Profiles
            | ScreenId::Pin(_)
            | ScreenId::Tree(_)
            | ScreenId::Letters(..)
            | ScreenId::Found(_)
            | ScreenId::Series(_)
            | ScreenId::Menu(_)
            | ScreenId::PinTo(_)
            | ScreenId::Notice => None,
        }
    }

    /// Whether the screen is a dialogue, which a surface leaves for the screen before it rather than keeping it in
    /// its history, and does not come back to when it attaches again.
    pub fn dialogue(&self) -> bool {
        match self {
            ScreenId::Pin(_) | ScreenId::Menu(_) | ScreenId::PinTo(_) | ScreenId::Notice => true,
            ScreenId::Library(_)
            | ScreenId::Children(_)
            | ScreenId::Profiles
            | ScreenId::Tree(_)
            | ScreenId::Letters(..)
            | ScreenId::Found(_)
            | ScreenId::Series(_) => false,
        }
    }
}

/// How the switcher is written.
const PROFILES: &str = "@profiles";
/// How a notice is written.
const NOTICE: &str = "@notice";
/// How the PIN screen of a profile begins.
const PIN: &str = "@pin/";
/// How a screen of a tree begins.
const TREE: &str = "@tree/";
/// How the letters of a search begin, and what of a node a search found.
const LETTERS: &str = "@letters/";
const FOUND: &str = "@found/";
/// How the screen of a series' entries begins.
const SERIES: &str = "@series/";
/// How the menu of an item begins, and the screens it may be pinned to.
const MENU: &str = "@menu/";
const PIN_TO: &str = "@pin-to/";
/// What comes between the keys typed, and before the group of a screen of letters.
const TYPED: char = '+';
const GROUP: char = ':';

impl From<ConfigKey> for ScreenId {
    fn from(key: ConfigKey) -> Self {
        ScreenId::Library(key)
    }
}

impl fmt::Display for ScreenId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ScreenId::Library(key) => key.fmt(f),
            ScreenId::Children(item) => item.fmt(f),
            ScreenId::Profiles => f.write_str(PROFILES),
            ScreenId::Pin(profile) => write!(f, "{PIN}{profile}"),
            ScreenId::Tree(node) => write!(f, "{TREE}{node}"),
            ScreenId::Letters(search, group) => {
                write!(f, "{LETTERS}")?;
                typed(f, &search.typed)?;
                if let Some(group) = group {
                    write!(f, "{GROUP}{group}")?;
                }
                write!(f, "/{}", search.node)
            }
            ScreenId::Found(search) => {
                write!(f, "{FOUND}")?;
                typed(f, &search.typed)?;
                write!(f, "/{}", search.node)
            }
            ScreenId::Series(series) => write!(f, "{SERIES}{series}"),
            ScreenId::Menu(item) => write!(f, "{MENU}{item}"),
            ScreenId::PinTo(item) => write!(f, "{PIN_TO}{item}"),
            ScreenId::Notice => f.write_str(NOTICE),
        }
    }
}

/// The keys typed, as a screen of a search is written: their labels between `+`.
fn typed(f: &mut fmt::Formatter<'_>, keys: &[String]) -> fmt::Result {
    for (index, key) in keys.iter().enumerate() {
        if index > 0 {
            write!(f, "{TYPED}")?;
        }
        f.write_str(key)?;
    }
    Ok(())
}

/// The keys typed as a screen of a search writes them: none, or labels of letters between `+`.
fn keys(text: &str) -> Result<Vec<String>, ParseKeyError> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    text.split(TYPED).map(label).collect()
}

/// The label of a key of letters, or of a group: letters only.
fn label(text: &str) -> Result<String, ParseKeyError> {
    match text.chars().find(|character| !character.is_alphabetic()) {
        _ if text.is_empty() => Err(ParseKeyError::Empty),
        Some(other) => Err(ParseKeyError::InvalidCharacter(other)),
        None => Ok(text.into()),
    }
}

impl core::str::FromStr for ScreenId {
    type Err = ParseKeyError;

    /// A list is written as its container's identifier, which no configuration key can be: `_` is not in a key; the
    /// others the core makes start with `@`, which is not in a key either.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text == PROFILES {
            return Ok(ScreenId::Profiles);
        }
        if text == NOTICE {
            return Ok(ScreenId::Notice);
        }
        if let Some(profile) = text.strip_prefix(PIN) {
            return profile.parse().map(ScreenId::Pin);
        }
        if let Some(series) = text.strip_prefix(SERIES) {
            return series.parse().map(ScreenId::Series);
        }
        // An item's identifier has `_`, which no key has: what is not one is refused for that character.
        let item = |text: &str| {
            text.parse::<ItemId>()
                .map_err(|_| ParseKeyError::InvalidCharacter('@'))
        };
        if let Some(of) = text.strip_prefix(MENU) {
            return item(of).map(ScreenId::Menu);
        }
        if let Some(of) = text.strip_prefix(PIN_TO) {
            return item(of).map(ScreenId::PinTo);
        }
        if let Some(node) = text.strip_prefix(TREE) {
            return node.parse().map(ScreenId::Tree);
        }
        if let Some(rest) = text.strip_prefix(LETTERS) {
            let (keys_typed, node) = rest.split_once('/').ok_or(ParseKeyError::Empty)?;
            let (typed, group) = match keys_typed.split_once(GROUP) {
                Some((typed, group)) => (keys(typed)?, Some(label(group)?)),
                None => (keys(keys_typed)?, None),
            };
            let node = node.parse()?;
            return Ok(ScreenId::Letters(Search { node, typed }, group));
        }
        if let Some(rest) = text.strip_prefix(FOUND) {
            let (typed, node) = rest.split_once('/').ok_or(ParseKeyError::Empty)?;
            let typed = keys(typed)?;
            if typed.is_empty() {
                return Err(ParseKeyError::Empty);
            }
            let node = node.parse()?;
            return Ok(ScreenId::Found(Search { node, typed }));
        }
        match text.parse::<ItemId>() {
            Ok(item) => Ok(ScreenId::Children(item)),
            Err(_) => text.parse().map(ScreenId::Library),
        }
    }
}

/// Two placements of one screen have the same key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicatePlacement {
    pub screen: ConfigKey,
    pub placement: Slug,
}

impl fmt::Display for DuplicatePlacement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "screen '{}' has two placements with the key '{}'",
            self.screen, self.placement
        )
    }
}

impl core::error::Error for DuplicatePlacement {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Cell;
    use alloc::string::ToString;
    use alloc::vec;

    fn placement(key: &str, order: i32) -> Placement {
        Placement {
            key: key.parse().unwrap(),
            order,
            label: key.to_string(),
            icon: None,
            target: None,
            gestures: Default::default(),
        }
    }

    fn screen(placements: Vec<Placement>) -> Result<Screen, DuplicatePlacement> {
        Screen::new("stories".parse().unwrap(), "Stories", placements)
    }

    fn keys(screen: &Screen) -> Vec<&str> {
        screen
            .placements()
            .iter()
            .map(|placement| placement.key.as_str())
            .collect()
    }

    #[test]
    fn placements_follow_their_order_not_the_order_they_were_given_in() {
        let screen = screen(vec![
            placement("lullabies", 30),
            placement("fireman-sam", 10),
            placement("bookworm", 20),
        ])
        .unwrap();
        assert_eq!(keys(&screen), ["fireman-sam", "bookworm", "lullabies"]);
        assert_eq!(screen.name(), "Stories");
        assert_eq!(screen.key().to_string(), "stories");
    }

    #[test]
    fn equal_orders_are_sorted_by_key() {
        let screen = screen(vec![
            placement("b", 0),
            placement("c", -5),
            placement("a", 0),
        ])
        .unwrap();
        assert_eq!(keys(&screen), ["c", "a", "b"]);
    }

    #[test]
    fn a_placement_key_is_unique_in_its_screen() {
        let error = screen(vec![
            placement("monk", 10),
            placement("beatles", 20),
            placement("monk", 30),
        ])
        .unwrap_err();
        assert_eq!(error.placement.as_str(), "monk");
        assert_eq!(
            error.to_string(),
            "screen 'stories' has two placements with the key 'monk'"
        );
    }

    #[test]
    fn two_placements_may_show_the_same_item() {
        let item = ItemId::derive(&"radio".parse().unwrap(), "trojka");
        let twice = ["morning", "evening"].map(|key| Placement {
            target: Some(Target::Item(item)),
            ..placement(key, 0)
        });
        let screen = screen(twice.to_vec()).unwrap();
        assert_eq!(screen.placements()[1].item(), Some(item));
    }

    #[test]
    fn only_a_placement_with_an_item_has_an_item() {
        let to_music = Placement {
            target: Some(Target::Screen("music".parse().unwrap())),
            ..placement("music", 0)
        };
        let back = Placement {
            target: Some(Target::Action(Action::Back)),
            ..placement("back", 0)
        };
        assert_eq!(to_music.item(), None);
        assert_eq!(back.item(), None);
        assert_eq!(placement("label", 0).item(), None);
    }

    #[test]
    fn a_page_refers_to_placements_in_screen_order() {
        let screen = screen(
            (0..7)
                .map(|n| placement(&alloc::format!("p{n}"), 70 - n * 10))
                .collect(),
        )
        .unwrap();
        // 7 placements on 2 × 3 keys: four per page and two paging keys.
        let second = screen.page(Grid::new(2, 3).unwrap(), 1);
        assert_eq!(second.count, 2);
        let shown: Vec<&str> = second
            .cells
            .iter()
            .filter_map(|cell| match cell {
                Cell::Entry(index) => Some(screen.placements()[*index].key.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(shown, ["p2", "p1", "p0"]);
    }

    fn shown(screen: &Screen, grid: Grid, page: usize) -> Vec<&str> {
        screen
            .page(grid, page)
            .cells
            .iter()
            .map(|cell| match cell {
                Cell::Entry(index) => screen.placements()[*index].key.as_str(),
                Cell::Slot(index) => screen.slots()[*index].key.as_str(),
                Cell::Turn(_) => "turn",
                Cell::Empty => "",
            })
            .collect()
    }

    fn variant(grid: &str, positions: &[(&str, u8, u8)]) -> Variant {
        Variant {
            grid: grid.parse().unwrap(),
            positions: positions
                .iter()
                .map(|&(key, row, column)| (key.parse().unwrap(), Position { row, column }))
                .collect(),
        }
    }

    #[test]
    fn a_fixed_layout_is_used_on_the_grid_of_its_variant_only() {
        let fixed = Layout::Fixed(vec![variant("3x2", &[("c", 0, 0), ("a", 1, 2)])]);
        let screen = screen(vec![
            placement("a", 1),
            placement("b", 2),
            placement("c", 3),
        ])
        .unwrap()
        .with_layout(fixed.clone());
        assert_eq!(screen.layout(), &fixed);
        let mini = Grid::new(2, 3).unwrap();
        assert_eq!(shown(&screen, mini, 0), ["c", "b", "", "", "", "a"]);
        // Another grid has no variant and falls back to the automatic layout over the same placements.
        let row = Grid::new(1, 3).unwrap();
        assert_eq!(shown(&screen, row, 0), ["a", "b", "c"]);
        // So does a grid with the same number of keys in another shape.
        let column = Grid::new(3, 2).unwrap();
        assert_eq!(shown(&screen, column, 0), ["a", "b", "c", "", "", ""]);
    }

    #[test]
    fn a_variant_follows_placements_by_key_whatever_their_order() {
        let screen = screen(vec![placement("a", 1), placement("b", 2)])
            .unwrap()
            .with_layout(Layout::Fixed(vec![variant("2x1", &[("a", 0, 1)])]));
        assert_eq!(shown(&screen, Grid::new(1, 2).unwrap(), 0), ["b", "a"]);
        // A placement that moves in the order stays where the variant puts it.
        let moved = Screen::new(
            "stories".parse().unwrap(),
            "Stories",
            [placement("a", 3), placement("b", 2)],
        )
        .unwrap()
        .with_layout(screen.layout().clone());
        assert_eq!(shown(&moved, Grid::new(1, 2).unwrap(), 0), ["b", "a"]);
    }

    #[test]
    fn what_a_layout_cannot_mean_is_passed_over() {
        let screen = screen(vec![placement("a", 1), placement("b", 2)])
            .unwrap()
            .with_layout(Layout::Fixed(vec![
                variant("2x1", &[("nowhere", 0, 0), ("b", 0, 0)]),
                // A second variant for the same grid.
                variant("2x1", &[("a", 0, 0)]),
            ]));
        assert_eq!(shown(&screen, Grid::new(1, 2).unwrap(), 0), ["b", "a"]);
        // Back to automatic.
        let automatic = screen.with_layout(Layout::Automatic);
        assert_eq!(shown(&automatic, Grid::new(1, 2).unwrap(), 0), ["a", "b"]);
    }

    fn slot(key: &str, anchor: &str, content: SlotContent) -> Slot {
        Slot {
            key: key.parse().unwrap(),
            anchor: anchor.parse().unwrap(),
            content,
            label: String::new(),
            icon: None,
            gestures: Default::default(),
        }
    }

    fn back(anchor: &str) -> Slot {
        slot("back", anchor, SlotContent::Action(Action::Back))
    }

    #[test]
    fn slots_hold_their_keys_on_every_page_and_the_placements_flow_around_them() {
        let screen = screen(
            (1..=7)
                .map(|n| placement(&alloc::format!("p{n}"), n))
                .collect(),
        )
        .unwrap()
        .with_slots([back("top-left")]);
        let mini = Grid::new(2, 3).unwrap();
        // Seven placements and "back" on six keys: three placements and two paging keys a page.
        assert_eq!(
            shown(&screen, mini, 0),
            ["back", "p1", "p2", "p3", "turn", "turn"]
        );
        assert_eq!(
            shown(&screen, mini, 1),
            ["back", "p4", "p5", "p6", "turn", "turn"]
        );
        assert_eq!(
            shown(&screen, mini, 2),
            ["back", "p7", "", "", "turn", "turn"]
        );
        // On a grid of its own size the template is the same, at the same anchor.
        let xl = Grid::new(4, 8).unwrap();
        assert_eq!(shown(&screen, xl, 0)[..3], ["back", "p1", "p2"]);
        assert_eq!(screen.page(xl, 0).count, 1);
    }

    #[test]
    fn paging_slots_say_where_the_paging_keys_go_and_hold_content_when_none_are_needed() {
        let paging = [
            slot(
                "earlier",
                "top-right",
                SlotContent::Paging(Direction::Previous),
            ),
            slot(
                "later",
                "bottom-right",
                SlotContent::Paging(Direction::Next),
            ),
        ];
        let many = screen(
            (1..=7)
                .map(|n| placement(&alloc::format!("p{n}"), n))
                .collect(),
        )
        .unwrap()
        .with_slots(paging.clone());
        let mini = Grid::new(2, 3).unwrap();
        let first = many.page(mini, 0);
        assert!(matches!(
            first.cells[2],
            Cell::Turn(crate::layout::Turn {
                direction: Direction::Previous,
                to: None
            })
        ));
        assert!(matches!(
            first.cells[5],
            Cell::Turn(crate::layout::Turn {
                direction: Direction::Next,
                to: Some(1)
            })
        ));
        assert_eq!(
            shown(&many, mini, 0),
            ["p1", "p2", "turn", "p3", "p4", "turn"]
        );
        assert_eq!(
            shown(&many, mini, 1),
            ["p5", "p6", "turn", "p7", "", "turn"]
        );
        // Content that fits needs no paging keys, and their keys hold placements.
        let few = screen(
            (1..=6)
                .map(|n| placement(&alloc::format!("p{n}"), n))
                .collect(),
        )
        .unwrap()
        .with_slots(paging);
        assert_eq!(shown(&few, mini, 0), ["p1", "p2", "p3", "p4", "p5", "p6"]);
    }

    #[test]
    fn a_variant_flows_around_the_slots_and_a_position_at_a_slot_is_passed_over() {
        let fixed = Layout::Fixed(vec![variant("3x2", &[("c", 0, 0), ("a", 1, 2)])]);
        let screen = screen(vec![
            placement("a", 1),
            placement("b", 2),
            placement("c", 3),
        ])
        .unwrap()
        .with_layout(fixed.clone())
        .with_slots([back("top-left")]);
        let mini = Grid::new(2, 3).unwrap();
        // "c" was to be at the top left, which "back" holds; it flows.
        assert_eq!(shown(&screen, mini, 0), ["back", "b", "c", "", "", "a"]);
        // The order in which the layout and the slots are given changes nothing.
        let other_way = super::Screen::new(
            "stories".parse().unwrap(),
            "Stories",
            [placement("a", 1), placement("b", 2), placement("c", 3)],
        )
        .unwrap()
        .with_slots([back("top-left")])
        .with_layout(fixed);
        assert_eq!(other_way, screen);
    }

    #[test]
    fn a_screen_of_a_tree_is_written_so_that_it_is_no_key() {
        for text in ["@tree/music", "@tree/music/Stories/Strażak Sam"] {
            let id: ScreenId = text.parse().unwrap();
            assert!(matches!(id, ScreenId::Tree(_)), "{text}");
            assert_eq!(id.to_string(), text);
            assert_eq!(id.library(), None);
            assert!(!id.dialogue());
        }
        assert!("@tree/".parse::<ScreenId>().is_err());
    }

    #[test]
    fn a_screen_of_a_search_is_written_with_the_keys_typed_before_its_node() {
        for text in [
            "@letters//radio/tag/jazz",
            "@letters/M+O/radio/tag/jazz",
            "@letters/M:ŁMN/files/Stories",
            "@found/M/radio/tag/jazz",
            "@found/ABC+Ł/files",
        ] {
            let id: ScreenId = text.parse().unwrap();
            assert!(
                matches!(id, ScreenId::Letters(..) | ScreenId::Found(_)),
                "{text}"
            );
            assert_eq!(id.to_string(), text);
            assert_eq!(id.library(), None);
            assert!(!id.dialogue());
        }
        let id: ScreenId = "@letters/M+O:PQR/radio/tag/jazz".parse().unwrap();
        let search = Search::of("radio/tag/jazz".parse().unwrap()).then("M".into());
        assert_eq!(
            id,
            ScreenId::Letters(search.then("O".into()), Some("PQR".into()))
        );
        for wrong in [
            "@found//radio",
            "@found/M",
            "@letters/M1/radio",
            "@letters/M:/radio",
            "@found/M++O/radio",
        ] {
            assert!(wrong.parse::<ScreenId>().is_err(), "{wrong}");
        }
    }
}
