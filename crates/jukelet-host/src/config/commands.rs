//! The commands that change the configuration one thing at a time (`screen.*`, `tile.*`, `behaviour.set` and
//! `behaviour.clear`), each made into the edits of `config.change` (F-MCP-3, F-SCR-4, ADR 0044).
//!
//! A command is read against the configuration as its layers write it, merged ([`super::editor::Editor::written`]):
//! that is where it finds the keys, orders, variants and lists it changes. What it makes is a list of edits, which
//! the node makes as `config.change` makes its own, so that the configuration that results is validated as a whole
//! and written into the household's documents in place. This module only reads and answers edits; it neither reads
//! files nor validates more than it needs to say what it would change.
//!
//! The profiles, items, collections and rules have modules of their own ([`profiles`], [`items`], [`collections`],
//! [`rules`]), built on what this one has.

mod collections;
mod items;
mod profiles;
mod rules;

pub use collections::{
    add_to_collection, create_collection, move_in_collection, remove_collection,
    remove_from_collection,
};
pub use items::update_item;
pub use profiles::{
    attach_screen, create_profile, detach_screen, remove_profile, set_home, update_profile,
};
pub use rules::{add_rule, remove_rule, update_rule};

use crate::config::withheld::{PRIVATE, keyed_by_profiles, profiles_named, stand_in};
use jukelet_api::behaviour::BehaviourPlace;
use jukelet_api::config::Edit;
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::screen::{
    CreateScreen, LayoutMode, ListedScreen, RemoveScreen, ScreenDetails, ScreenList, ScreenPart,
    TemplateChoice, TileCell, TileDetails, UpdateScreen,
};
use jukelet_api::surface::Gesture;
use jukelet_api::tile::{
    ActionStep, AddTile, BindTile, Binding, HideTile, MoveTile, RemoveTile, ShowTile, TileContent,
    TileIcon, TileItem, TilePart, TilePosition, UnbindTile, UpdateTile,
};
use jukelet_core::config::layers::REMOVE;
use jukelet_core::config::{NewPlacement, ORDER_STEP, new_order};
use jukelet_domain::id::ItemId;
use jukelet_domain::layout::{Grid, Position};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

/// The configuration as written, merged from its layers.
pub type Written = Map<String, Value>;

/// The configuration as written: merged from every layer, and what the defaults and the packs say below the
/// household's documents.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Layered {
    pub merged: Written,
    /// The merge before templates make their rules, where a rule made from a template is written as it names it.
    pub as_written: Written,
    pub below: Written,
}

/// What the node knows beyond what the configuration writes.
pub struct Context<'a> {
    /// Where an item is at its source, by its identifier: its source's key and the source's identifier of it.
    pub item: &'a dyn Fn(ItemId) -> Option<(String, String)>,
    /// Whether a slot of the screen's layout template takes a key of a grid.
    pub slot_takes: &'a dyn Fn(&str, Grid, Position) -> bool,
    /// What the defaults and the packs say, below the household's documents.
    pub below: &'a Written,
    /// The configuration merged before templates make their rules ([`Layered::as_written`]).
    pub as_written: &'a Written,
    /// The grids of the surfaces the node has attached, each once: those a fixed layout is first written for.
    pub grids: &'a [Grid],
    /// Whether a profile, by its key, is one the caller may not be told of: a refusal does not name it.
    pub hidden: &'a dyn Fn(&str) -> bool,
    /// Whether the node runs a profile so keyed, written in a document or made by the core, as the household's own.
    pub runs: &'a dyn Fn(&str) -> bool,
}

/// What `keys` lead to in `written`, if anything.
fn under<'a>(written: &'a Written, keys: &[&str]) -> Option<&'a Value> {
    let (first, rest) = keys.split_first()?;
    (rest.iter()).try_fold(written.get(*first)?, |value, key| value.get(*key))
}

/// A value put where the defaults or the packs said `below`, so that nothing of theirs stays beside it: a map is put
/// key by key over what is below it, so each key it lacks that they have is taken away with the marker, at any depth.
fn replacing(below: Option<&Value>, new: Value) -> Value {
    match (below, new) {
        (Some(Value::Object(below)), Value::Object(mut new)) => {
            for (key, value) in below {
                match new.remove(key) {
                    Some(given) => {
                        new.insert(key.clone(), replacing(Some(value), given));
                    }
                    None => {
                        new.insert(key.clone(), json!({ REMOVE: true }));
                    }
                }
            }
            Value::Object(new)
        }
        (_, new) => new,
    }
}

/// Why a key cannot be given to something new: the defaults or a pack have something of that key, which the
/// household's documents took away, and what is new would be merged with it.
fn taken_below(what: &str, key: &str) -> Error {
    refused(
        "key-taken",
        format!(
            "a pack or the defaults have {what} '{key}', which the household's documents took away; something new \
             under that key would be merged with it, so give it another key"
        ),
    )
}

/// A command made into edits: the key of what it makes or changes, and the edits, in their order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Compiled {
    pub key: String,
    pub edits: Vec<Edit>,
    /// Edits that only take away a reference to what the command removes, as a profile's hiding of a removed tile:
    /// part of the same step, and not checked against what the caller may edit, as they give nothing and tell nothing.
    pub cleanup: Vec<Edit>,
    /// Edits that detach what the command removes from the lists that attach it, as a removed screen from a mode's or
    /// a profile's list of screens: part of the same step and checked against what the caller may edit, as
    /// `config.change` checks them, as they change what a mode or a profile shows; a refusal names the list. They are
    /// not the caller's to name, so the profiles their paths go through are not asked as the arguments' are.
    pub detached: Vec<Edit>,
    /// The key of the profile the command makes, which names no profile there is yet: not asked as one the caller
    /// names, as its arguments' and its edits' profiles are.
    pub creates: Option<String>,
}

/// The fields of a placement that say what it stands for: one of them at most.
const CONTENT: [&str; 9] = [
    "item",
    "collection",
    "series",
    "series-entries",
    "screen",
    "explore",
    "action",
    "with",
    "widget",
];

/// How long a key made from a label is at most.
const KEY_MOST: usize = 40;

fn refused(reason: &str, message: String) -> Error {
    Error {
        kind: ErrorKind::Validation,
        message,
        reason: Some(reason.into()),
    }
}

fn path(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

fn set(keys: &[&str], value: Value) -> Edit {
    Edit::Set {
        path: path(keys),
        value,
    }
}

/// Takes out what the layers say at `keys`: out of the household's documents, or with the removal marker where a
/// pack or the defaults say it.
fn remove(keys: &[&str]) -> Edit {
    set(keys, json!({ REMOVE: true }))
}

fn screens(written: &Written) -> Option<&Map<String, Value>> {
    written.get("screens").and_then(Value::as_object)
}

fn screen<'a>(written: &'a Written, key: &str) -> Result<&'a Map<String, Value>, Error> {
    (screens(written).and_then(|screens| screens.get(key)))
        .and_then(Value::as_object)
        .ok_or_else(|| refused("no-such-screen", format!("there is no screen '{key}'")))
}

fn placements(screen: &Map<String, Value>) -> Option<&Map<String, Value>> {
    screen.get("placements").and_then(Value::as_object)
}

fn tile<'a>(
    written: &'a Written,
    screen_key: &str,
    key: &str,
) -> Result<&'a Map<String, Value>, Error> {
    let screen = screen(written, screen_key)?;
    (placements(screen).and_then(|placements| placements.get(key)))
        .and_then(Value::as_object)
        .ok_or_else(|| no_such_tile(screen_key, key))
}

/// The refusal of a tile there is not.
pub fn no_such_tile(screen_key: &str, key: &str) -> Error {
    refused(
        "no-such-tile",
        format!("the screen '{screen_key}' has no tile '{key}'"),
    )
}

/// A tile of a screen as its order reads it.
#[derive(Debug, Clone, PartialEq)]
struct Ordered {
    key: String,
    order: i32,
    /// Its label, or its key where it has none: what the alphabet orders it by.
    name: String,
}

/// The tiles of a screen in the screen's order: by their order, then by their keys.
fn ordered(screen: &Map<String, Value>) -> Vec<Ordered> {
    let mut tiles: Vec<Ordered> = (placements(screen).into_iter().flatten())
        .map(|(key, placement)| Ordered {
            key: key.clone(),
            order: (placement.get("order").and_then(Value::as_i64))
                .and_then(|order| i32::try_from(order).ok())
                .unwrap_or(0),
            name: (placement.get("label").and_then(Value::as_str))
                .unwrap_or(key)
                .to_owned(),
        })
        .collect();
    tiles.sort_by(|a, b| (a.order, &a.key).cmp(&(b.order, &b.key)));
    tiles
}

/// A key made from a text: lower-case letters and digits, with the letters of other alphabets of Latin script as their
/// base letters, and hyphens between words; nothing where none is left.
pub fn key_from(text: &str) -> Option<String> {
    let mut key = String::new();
    for character in text.chars().flat_map(char::to_lowercase) {
        let base: &str = match character {
            'a'..='z' | '0'..='9' => {
                key.push(character);
                continue;
            }
            'ą' | 'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => "a",
            'ć' | 'č' | 'ç' => "c",
            'ď' => "d",
            'ę' | 'è' | 'é' | 'ê' | 'ë' | 'ě' | 'ē' => "e",
            'ì' | 'í' | 'î' | 'ï' => "i",
            'ł' | 'ľ' => "l",
            'ń' | 'ň' | 'ñ' => "n",
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => "o",
            'ř' => "r",
            'ś' | 'š' => "s",
            'ß' => "ss",
            'ť' => "t",
            'ù' | 'ú' | 'û' | 'ü' | 'ů' => "u",
            'ý' | 'ÿ' => "y",
            'ź' | 'ż' | 'ž' => "z",
            'æ' => "ae",
            'œ' => "oe",
            _ => "-",
        };
        if base == "-" {
            if !key.is_empty() && !key.ends_with('-') {
                key.push('-');
            }
        } else {
            key.push_str(base);
        }
    }
    let mut key: String = key.chars().take(KEY_MOST).collect();
    while key.ends_with('-') {
        key.pop();
    }
    (!key.is_empty()).then_some(key)
}

/// A key made from `text` that `taken` does not have, numbered from 2 where it would be taken; `fallback` where the
/// text gives none.
fn free_key(text: Option<&str>, fallback: &str, taken: impl Fn(&str) -> bool) -> String {
    let base = text
        .and_then(key_from)
        .unwrap_or_else(|| fallback.to_owned());
    if !taken(&base) {
        return base;
    }
    (2..)
        .map(|number| format!("{base}-{number}"))
        .find(|key| !taken(key))
        .expect("some number is free")
}

/// What a tile's content is written as, in place of its fields: `item: { source, path }`, `collection: <key>` and
/// the others.
fn content_fields(content: &TileContent, context: &Context) -> Result<Map<String, Value>, Error> {
    let mut fields = Map::new();
    match content {
        TileContent::Item(TileItem::AtSource(at)) => {
            fields.insert(
                "item".into(),
                json!({ "source": at.source, "path": at.path }),
            );
        }
        TileContent::Item(TileItem::Identifier(id)) => {
            let item: ItemId = id.parse().map_err(|_| {
                refused(
                    "malformed",
                    format!("'{id}' is no item's identifier; give the item's `source` and `path`"),
                )
            })?;
            let (source, path) = (context.item)(item).ok_or_else(|| {
                refused(
                    "unknown-item",
                    format!(
                        "the node does not know where the item {id} is at its source; give its `source` and `path`, \
                         as `source.search` answers them"
                    ),
                )
            })?;
            fields.insert("item".into(), json!({ "source": source, "path": path }));
        }
        TileContent::Collection(key) => {
            fields.insert("collection".into(), json!(key));
        }
        TileContent::Series(key) => {
            fields.insert("series".into(), json!(key));
        }
        TileContent::SeriesEntries(key) => {
            fields.insert("series-entries".into(), json!(key));
        }
        TileContent::Screen(key) => {
            fields.insert("screen".into(), json!(key));
        }
        TileContent::Explore(node) => {
            fields.insert("explore".into(), json!(node));
        }
        TileContent::Action(ActionStep { action, with }) => {
            fields.insert("action".into(), json!(action));
            if let Some(with) = with {
                fields.insert("with".into(), with.clone());
            }
        }
    }
    Ok(fields)
}

/// What a tile's key is made from where none is given: its label, or else what it stands for.
fn named_by(label: Option<&str>, content: Option<&TileContent>) -> Option<String> {
    if let Some(label) = label {
        return Some(label.to_owned());
    }
    let last = |text: &str| {
        (text.rsplit([':', '/']).next())
            .map(|last| last.rsplit_once('.').map_or(last, |(stem, _)| stem))
            .unwrap_or(text)
            .to_owned()
    };
    Some(match content? {
        TileContent::Item(TileItem::AtSource(at)) => last(&at.path),
        TileContent::Item(TileItem::Identifier(id)) => id.clone(),
        TileContent::Collection(key)
        | TileContent::Series(key)
        | TileContent::SeriesEntries(key)
        | TileContent::Screen(key) => last(key),
        TileContent::Explore(node) => last(node),
        TileContent::Action(step) => step.action.replace('.', "-"),
    })
}

fn icon_value(icon: &TileIcon) -> Result<Value, Error> {
    if icon.emoji.is_none() && icon.file.is_none() {
        return Err(refused(
            "malformed",
            "an icon has an `emoji`, a `file` or both".into(),
        ));
    }
    serde_json::to_value(icon).map_err(|error| refused("malformed", error.to_string()))
}

/// Where a tile goes on a screen: its order, the orders of other tiles that change to make room, and the keys of the
/// variants of a fixed layout it is given.
#[derive(Debug, Default, PartialEq)]
struct Placed {
    order: Option<i32>,
    renumbered: Vec<(String, i32)>,
    cells: Vec<(String, [u8; 2])>,
}

/// The variants of a screen's fixed layout, by their grids: the tiles each puts on a key.
fn variants(screen: &Map<String, Value>) -> Vec<(String, Map<String, Value>)> {
    let layout = screen.get("layout").and_then(Value::as_object);
    (layout
        .and_then(|layout| layout.get("variants"))
        .and_then(Value::as_object))
    .into_iter()
    .flatten()
    .filter_map(|(grid, tiles)| Some((grid.clone(), tiles.as_object()?.clone())))
    .collect()
}

fn is_fixed(screen: &Map<String, Value>) -> bool {
    (screen.get("layout").and_then(|layout| layout.get("mode"))).and_then(Value::as_str)
        == Some("fixed")
}

/// The keys of a variant that its tiles take, other than `moving`'s, counted from 0.
fn taken_cells(tiles: &Map<String, Value>, moving: &str) -> Vec<(String, Position)> {
    (tiles.iter())
        .filter(|(key, _)| key.as_str() != moving)
        .filter_map(|(key, cell)| {
            let cell = cell.as_array()?;
            let row = u8::try_from(cell.first()?.as_u64()?).ok()?.checked_sub(1)?;
            let column = u8::try_from(cell.get(1)?.as_u64()?).ok()?.checked_sub(1)?;
            Some((key.clone(), Position { row, column }))
        })
        .collect()
}

/// Where a tile goes, as `at` says, among the screen's other tiles (F-SCR-4). `moving` is the tile's key, which is
/// not counted among the others; `name` is what the alphabet orders it by.
fn place(
    screen_key: &str,
    screen: &Map<String, Value>,
    moving: &str,
    name: &str,
    at: &TilePosition,
    context: &Context,
) -> Result<Placed, Error> {
    let others: Vec<Ordered> = (ordered(screen).into_iter())
        .filter(|tile| tile.key != moving)
        .collect();
    let index = match at {
        TilePosition::End | TilePosition::FirstFree => others.len(),
        TilePosition::Alphabetical => {
            let name = name.to_lowercase();
            (others.iter())
                .position(|tile| tile.name.to_lowercase() > name)
                .unwrap_or(others.len())
        }
        TilePosition::Before(key) | TilePosition::After(key) => {
            if key.as_str() == moving {
                return Err(refused(
                    "malformed",
                    format!("the tile '{moving}' cannot go before or after itself"),
                ));
            }
            let found = (others.iter()).position(|tile| tile.key == key.as_str());
            let found = found.ok_or_else(|| no_such_tile(screen_key, key.as_str()))?;
            match at {
                TilePosition::After(_) => found + 1,
                _ => found,
            }
        }
        TilePosition::Cell(cell) => {
            // A cell is a key of a variant, which only a fixed layout uses: on an automatic one it would be kept and
            // not used, and the tile would not be where it was put.
            if !is_fixed(screen) {
                return Err(refused(
                    "not-fixed",
                    format!(
                        "the screen '{screen_key}' is laid out automatically, so a tile has no cell of its own; make \
                         its layout fixed first, or name a place in its order"
                    ),
                ));
            }
            let grid: Grid = cell
                .variant
                .parse()
                .map_err(|error| refused("malformed", format!("'{}': {error}", cell.variant)))?;
            let position = (cell.row.checked_sub(1))
                .zip(cell.column.checked_sub(1))
                .map(|(row, column)| Position { row, column })
                .filter(|position| grid.index(*position).is_some())
                .ok_or_else(|| {
                    refused(
                        "malformed",
                        format!(
                            "the grid {grid} has rows 1 to {} and columns 1 to {}",
                            grid.rows(),
                            grid.columns()
                        ),
                    )
                })?;
            // The variant of the grid, by the grid it names however it is written, so that one grid has one variant.
            let (name, variant) = (variants(screen).into_iter())
                .find(|(written, _)| written.parse::<Grid>().ok() == Some(grid))
                .unwrap_or_else(|| (grid.to_string(), Map::new()));
            if let Some((other, _)) =
                (taken_cells(&variant, moving).into_iter()).find(|(_, taken)| *taken == position)
            {
                return Err(refused(
                    "cell-taken",
                    format!(
                        "the tile '{other}' is at row {}, column {} of the variant {grid}",
                        cell.row, cell.column
                    ),
                ));
            }
            if (context.slot_takes)(screen_key, grid, position) {
                return Err(refused(
                    "cell-taken",
                    format!(
                        "a slot of the screen's layout template is at row {}, column {} of the variant {grid}",
                        cell.row, cell.column
                    ),
                ));
            }
            let mut placed = Placed {
                cells: vec![(name, [cell.row, cell.column])],
                ..Placed::default()
            };
            // A new tile goes after the others in the screen's order, for the grids the variant is not for.
            if !(placements(screen).is_some_and(|placements| placements.contains_key(moving))) {
                placed.order = Some(new_order(
                    NewPlacement::End,
                    others.iter().map(|tile| tile.order),
                ));
            }
            return Ok(placed);
        }
    };
    // Reckoned in i64, as the middle of two orders far apart, or the order before the first, does not fit in an i32.
    let previous = index.checked_sub(1).map(|at| i64::from(others[at].order));
    let next = others.get(index).map(|tile| i64::from(tile.order));
    let step = i64::from(ORDER_STEP);
    let found = match (previous, next) {
        (_, None) => Some(
            i64::from(new_order(
                NewPlacement::End,
                others.iter().map(|tile| tile.order),
            ))
            .max(previous.map_or(step, |last| last + step)),
        ),
        (None, Some(next)) => Some(next - step),
        (Some(previous), Some(next)) if next - previous >= 2 => {
            Some(previous + (next - previous) / 2)
        }
        (Some(_), Some(_)) => None,
    };
    let mut placed = Placed::default();
    placed.order = Some(match found.and_then(|order| i32::try_from(order).ok()) {
        Some(order) => order,
        // No room between them, or none in an order at all: the screen's tiles are numbered anew in tens, in their
        // order, with this one in its place.
        None => {
            let mut order = 0;
            for (at, tile) in others.iter().enumerate() {
                if at == index {
                    order += ORDER_STEP;
                }
                order += ORDER_STEP;
                if tile.order != order {
                    placed.renumbered.push((tile.key.clone(), order));
                }
            }
            ORDER_STEP * i32::try_from(index + 1).unwrap_or(i32::MAX / ORDER_STEP)
        }
    });
    if *at == TilePosition::FirstFree && is_fixed(screen) {
        for (variant, tiles) in variants(screen) {
            let Ok(grid) = variant.parse::<Grid>() else {
                continue;
            };
            let taken = taken_cells(&tiles, moving);
            let keys: Vec<Position> = (0..grid.keys())
                .filter_map(|index| grid.position(index))
                .filter(|position| !(context.slot_takes)(screen_key, grid, *position))
                .collect();
            // Where another tile of the screen has no key of the variant, the tiles flow to a second page, and the last
            // two keys no slot takes page, as `first_variants` leaves them: the tile flows with the others there.
            let overflows = (placements(screen).into_iter().flatten())
                .any(|(other, _)| other != moving && !tiles.contains_key(other));
            let usable = match overflows {
                true => keys.len().saturating_sub(2),
                false => keys.len(),
            };
            let free = (keys.into_iter().take(usable))
                .find(|position| !taken.iter().any(|(_, taken)| taken == position));
            if let Some(free) = free {
                placed
                    .cells
                    .push((variant, [free.row + 1, free.column + 1]));
            }
        }
    }
    Ok(placed)
}

/// The edits that put a tile where [`place`] said.
fn placed_edits(screen_key: &str, key: &str, placed: &Placed, edits: &mut Vec<Edit>) {
    for (other, order) in &placed.renumbered {
        edits.push(set(
            &["screens", screen_key, "placements", other, "order"],
            json!(order),
        ));
    }
    for (variant, cell) in &placed.cells {
        edits.push(set(
            &["screens", screen_key, "layout", "variants", variant, key],
            json!(cell),
        ));
    }
}

fn template_value(template: &TemplateChoice) -> Result<Value, Error> {
    match template {
        TemplateChoice::Template(key) => Ok(json!(key)),
        TemplateChoice::None(false) => Ok(json!(false)),
        TemplateChoice::None(true) => Err(refused(
            "malformed",
            "a template is a template's key, or `false` for none".into(),
        )),
    }
}

fn layout_word(layout: LayoutMode) -> &'static str {
    match layout {
        LayoutMode::Automatic => "automatic",
        LayoutMode::Fixed => "fixed",
    }
}

/// `screen.create`.
pub fn create_screen(
    written: &Written,
    command: &CreateScreen,
    context: &Context,
) -> Result<Compiled, Error> {
    let here = |key: &str| screens(written).is_some_and(|screens| screens.contains_key(key));
    let below = |key: &str| under(context.below, &["screens", key]).is_some();
    let exists = |key: &str| here(key) || below(key);
    let key = match &command.screen {
        Some(key) if here(&key.to_string()) => {
            return Err(refused(
                "key-taken",
                format!("there is a screen '{key}' already"),
            ));
        }
        Some(key) if below(&key.to_string()) => {
            return Err(taken_below("a screen", &key.to_string()));
        }
        Some(key) => key.to_string(),
        None => free_key(Some(&command.name), "screen", exists),
    };
    let mut value = Map::new();
    value.insert("name".into(), json!(command.name));
    if let Some(template) = &command.template {
        value.insert("template".into(), template_value(template)?);
    }
    match command.layout {
        Some(LayoutMode::Fixed) => {
            let variants = first_variants(&key, &Map::new(), context)?;
            value.insert(
                "layout".into(),
                json!({ "mode": "fixed", "variants": variants }),
            );
        }
        Some(LayoutMode::Automatic) => {
            value.insert("layout".into(), json!({ "mode": "automatic" }));
        }
        None => {}
    }
    Ok(Compiled {
        creates: None,
        cleanup: Vec::new(),
        detached: Vec::new(),
        edits: vec![set(&["screens", &key], Value::Object(value))],
        key,
    })
}

/// The variants a screen made fixed without any is given: one for the grid of each surface the node has attached, with
/// the screen's tiles in its order in the first keys of each that no slot of its template takes, row by row. Where
/// they do not all fit, the last two of those keys are left for paging, as the layout pages the rest (D593). Refused
/// where the node has attached no surface, since there is no grid to write a variant for.
fn first_variants(
    key: &str,
    screen: &Map<String, Value>,
    context: &Context,
) -> Result<Map<String, Value>, Error> {
    if context.grids.is_empty() {
        return Err(refused(
            "no-grid",
            format!(
                "a fixed layout says where each tile is on a grid of keys, and no surface is attached to tell its \
                 grid; make the screen '{key}' fixed once a surface is attached, or leave it automatic"
            ),
        ));
    }
    let tiles = ordered(screen);
    let mut variants = Map::new();
    for &grid in context.grids {
        let free: Vec<Position> = (0..grid.rows())
            .flat_map(|row| (0..grid.columns()).map(move |column| Position { row, column }))
            .filter(|&position| !(context.slot_takes)(key, grid, position))
            .collect();
        let fits = match tiles.len() <= free.len() {
            true => tiles.len(),
            false => free.len().saturating_sub(2),
        };
        let cells: Map<String, Value> = (tiles.iter().zip(&free))
            .take(fits)
            .map(|(tile, at)| {
                let cell = json!([u16::from(at.row) + 1, u16::from(at.column) + 1]);
                (tile.key.clone(), cell)
            })
            .collect();
        variants.insert(grid.to_string(), Value::Object(cells));
    }
    Ok(variants)
}

/// `screen.update`.
pub fn update_screen(
    written: &Written,
    command: &UpdateScreen,
    context: &Context,
) -> Result<Compiled, Error> {
    let key = command.screen.to_string();
    let found = screen(written, &key)?;
    // A screen made fixed is given its first variants around the slots of its template as the node has it now; with
    // the template changed in the same call they would be around the old one's.
    let template_changes =
        command.template.is_some() || command.unset.contains(&ScreenPart::Template);
    if template_changes && command.layout == Some(LayoutMode::Fixed) && variants(found).is_empty() {
        return Err(refused(
            "template-and-layout",
            format!(
                "the screen '{key}' is given its first fixed layout around the slots of its template, so its template \
                 is changed first and its layout made fixed in a second call"
            ),
        ));
    }
    let mut edits = Vec::new();
    if let Some(name) = &command.name {
        edits.push(set(&["screens", &key, "name"], json!(name)));
    }
    if let Some(template) = &command.template {
        edits.push(set(
            &["screens", &key, "template"],
            template_value(template)?,
        ));
    }
    if let Some(layout) = command.layout {
        edits.push(set(
            &["screens", &key, "layout", "mode"],
            json!(layout_word(layout)),
        ));
        // A screen made fixed keeps the variants it has, as one a higher layer made automatic does; one without any
        // is given its first ones.
        if layout == LayoutMode::Fixed && variants(found).is_empty() {
            edits.push(set(
                &["screens", &key, "layout", "variants"],
                Value::Object(first_variants(&key, found, context)?),
            ));
        }
    }
    for part in &command.unset {
        match part {
            ScreenPart::Template if command.template.is_none() => {
                edits.push(remove(&["screens", &key, "template"]));
            }
            ScreenPart::Layout if command.layout.is_none() => {
                edits.push(remove(&["screens", &key, "layout", "mode"]));
            }
            _ => {
                return Err(refused(
                    "malformed",
                    "a part of the screen is either given or unset, not both".into(),
                ));
            }
        }
    }
    Ok(Compiled {
        creates: None,
        cleanup: Vec::new(),
        detached: Vec::new(),
        key,
        edits,
    })
}

/// `screen.remove`. The lists that attach the screen, a profile's `screens` and a mode's, give it up in the same step,
/// checked as edits of the modes and the profiles are ([`Compiled::detached`]); what names it alone, a profile's
/// `home`, a mode's only screen or a profile's, a tile of another screen that opens it, a rule started by a press on
/// it, refuses the removal with `screen-in-use`, for the household to change first.
pub fn remove_screen(
    written: &Written,
    command: &RemoveScreen,
    context: &Context,
) -> Result<Compiled, Error> {
    let key = command.screen.to_string();
    screen(written, &key)?;
    let in_use = |why: String| {
        refused(
            "screen-in-use",
            format!("the screen '{key}' cannot be removed: {why}"),
        )
    };
    let section = |name: &str| written.get(name).and_then(Value::as_object);
    for (profile, found) in section("profiles").into_iter().flatten() {
        if found.get("home").and_then(Value::as_str) == Some(&key) {
            return Err(in_use(match (context.hidden)(profile) {
                true => "it is the home screen of a profile".into(),
                false => format!("it is the home screen of the profile '{profile}'"),
            }));
        }
    }
    for (other, found) in screens(written).into_iter().flatten() {
        let tiles = (found.as_object().and_then(placements))
            .into_iter()
            .flatten();
        for (tile, placed) in tiles.filter(|_| *other != key) {
            if placed.get("screen").and_then(Value::as_str) == Some(&key) {
                return Err(in_use(format!(
                    "the tile '{tile}' of the screen '{other}' opens it"
                )));
            }
        }
    }
    let on_screen = |press: &str| press.rsplit_once('/').map(|(screen, _)| screen) == Some(&key);
    if let Some(rule) = pressed_rule(written, on_screen) {
        return Err(in_use(format!("{rule} is started by a press on it")));
    }
    let mut detached = Vec::new();
    for (mode, found) in section("modes").into_iter().flatten() {
        let Some(list) = found.get("screens").and_then(Value::as_array) else {
            continue;
        };
        let kept: Vec<Value> = (list.iter())
            .filter(|screen| screen.as_str() != Some(&key))
            .cloned()
            .collect();
        if kept.is_empty() && !list.is_empty() {
            // A mode without screens shows the active profile's: taking the last away would not take it out.
            return Err(in_use(format!(
                "it is the only screen of the mode '{mode}'"
            )));
        }
        if kept.len() != list.len() {
            detached.push(set(&["modes", mode, "screens"], Value::Array(kept)));
        }
    }
    for (profile, found) in section("profiles").into_iter().flatten() {
        let Some(list) = found.get("screens").and_then(Value::as_array) else {
            continue;
        };
        let kept: Vec<Value> = (list.iter())
            .filter(|entry| {
                entry.as_str() != Some(&key)
                    && entry.get("screen").and_then(Value::as_str) != Some(&key)
            })
            .cloned()
            .collect();
        if kept.is_empty() && !list.is_empty() {
            // A profile's list holds its home, so no valid one holds this screen alone; an empty list would be
            // refused by the configuration's check, and is refused here first, as a mode's only screen is.
            return Err(in_use(match (context.hidden)(profile) {
                true => "it is the only screen of a profile".into(),
                false => format!("it is the only screen of the profile '{profile}'"),
            }));
        }
        if kept.len() != list.len() {
            detached.push(set(&["profiles", profile, "screens"], Value::Array(kept)));
        }
    }
    Ok(Compiled {
        creates: None,
        cleanup: Vec::new(),
        detached,
        edits: vec![remove(&["screens", &key])],
        key,
    })
}

/// `tile.add`.
pub fn add_tile(
    written: &Written,
    command: &AddTile,
    context: &Context,
) -> Result<Compiled, Error> {
    let screen_key = command.screen.to_string();
    let found = screen(written, &screen_key)?;
    let here = |key: &str| placements(found).is_some_and(|placements| placements.contains_key(key));
    let below =
        |key: &str| under(context.below, &["screens", &screen_key, "placements", key]).is_some();
    let exists = |key: &str| here(key) || below(key);
    let key = match &command.tile {
        Some(key) if here(key.as_str()) => {
            return Err(refused(
                "key-taken",
                format!("the screen '{screen_key}' has a tile '{key}' already"),
            ));
        }
        Some(key) if below(key.as_str()) => return Err(taken_below("a tile", key.as_str())),
        Some(key) => key.to_string(),
        None => free_key(
            named_by(command.label.as_deref(), command.content.as_ref()).as_deref(),
            "tile",
            exists,
        ),
    };
    let mut value = match &command.content {
        Some(content) => content_fields(content, context)?,
        None => Map::new(),
    };
    if let Some(label) = &command.label {
        value.insert("label".into(), json!(label));
    }
    if let Some(icon) = &command.icon {
        value.insert("icon".into(), icon_value(icon)?);
    }
    let name = command.label.clone().unwrap_or_else(|| key.clone());
    let at = command.at.clone().unwrap_or(TilePosition::End);
    let placed = place(&screen_key, found, &key, &name, &at, context)?;
    let order = placed.order.unwrap_or(ORDER_STEP);
    let mut tile = Map::new();
    tile.insert("order".into(), json!(order));
    tile.extend(value);
    let mut edits = vec![set(
        &["screens", &screen_key, "placements", &key],
        Value::Object(tile),
    )];
    placed_edits(&screen_key, &key, &placed, &mut edits);
    Ok(Compiled {
        creates: None,
        cleanup: Vec::new(),
        detached: Vec::new(),
        key,
        edits,
    })
}

/// `tile.update`.
pub fn update_tile(
    written: &Written,
    command: &UpdateTile,
    context: &Context,
) -> Result<Compiled, Error> {
    let screen_key = command.screen.to_string();
    let key = command.tile.to_string();
    let found = tile(written, &screen_key, &key)?;
    let at = |field: &str| path(&["screens", &screen_key, "placements", &key, field]);
    let mut edits = Vec::new();
    let given = |part: TilePart| match part {
        TilePart::Label => command.label.is_some(),
        TilePart::Icon => command.icon.is_some(),
        TilePart::Content => command.content.is_some(),
    };
    if let Some(part) = command.unset.iter().find(|part| given(**part)) {
        return Err(refused(
            "malformed",
            format!("the tile's {part:?} is either given or unset, not both").to_lowercase(),
        ));
    }
    if let Some(content) = &command.content {
        let fields = content_fields(content, context)?;
        // What the tile stood for before goes, so that it stands for one thing.
        for field in CONTENT {
            if found.contains_key(field) && !fields.contains_key(field) {
                edits.push(Edit::Set {
                    path: at(field),
                    value: json!({ REMOVE: true }),
                });
            }
        }
        for (field, value) in fields {
            // A map is put key by key over the household's own, which loses the keys it does not have; what the
            // defaults or a pack say of it is taken away with the marker.
            let below = under(
                context.below,
                &["screens", &screen_key, "placements", &key, &field],
            );
            edits.push(Edit::Set {
                path: at(&field),
                value: replacing(below, value),
            });
        }
    }
    if let Some(label) = &command.label {
        edits.push(Edit::Set {
            path: at("label"),
            value: json!(label),
        });
    }
    if let Some(icon) = &command.icon {
        let below = under(
            context.below,
            &["screens", &screen_key, "placements", &key, "icon"],
        );
        edits.push(Edit::Set {
            path: at("icon"),
            value: replacing(below, icon_value(icon)?),
        });
    }
    for part in &command.unset {
        let fields: Vec<&str> = match part {
            TilePart::Label => vec!["label"],
            TilePart::Icon => vec!["icon"],
            TilePart::Content => CONTENT.to_vec(),
        };
        for field in fields
            .into_iter()
            .filter(|field| found.contains_key(*field))
        {
            edits.push(Edit::Set {
                path: at(field),
                value: json!({ REMOVE: true }),
            });
        }
    }
    Ok(Compiled {
        creates: None,
        cleanup: Vec::new(),
        detached: Vec::new(),
        key,
        edits,
    })
}

/// `tile.move`.
pub fn move_tile(
    written: &Written,
    command: &MoveTile,
    context: &Context,
) -> Result<Compiled, Error> {
    let screen_key = command.screen.to_string();
    let key = command.tile.to_string();
    let found = tile(written, &screen_key, &key)?;
    let screen = screen(written, &screen_key)?;
    let name = (found.get("label").and_then(Value::as_str))
        .unwrap_or(&key)
        .to_owned();
    let placed = place(&screen_key, screen, &key, &name, &command.at, context)?;
    let mut edits = Vec::new();
    if let Some(order) = placed.order {
        edits.push(set(
            &["screens", &screen_key, "placements", &key, "order"],
            json!(order),
        ));
    }
    placed_edits(&screen_key, &key, &placed, &mut edits);
    Ok(Compiled {
        creates: None,
        cleanup: Vec::new(),
        detached: Vec::new(),
        key,
        edits,
    })
}

/// The edits that take `tile` out of the lists of the profiles that hide it, as a removed tile is no longer there to
/// hide.
fn unhidden_everywhere(written: &Written, screen_key: &str, key: &str, edits: &mut Vec<Edit>) {
    let profiles = written.get("profiles").and_then(Value::as_object);
    for (profile, written) in profiles.into_iter().flatten() {
        let Some(list) = written.get("screens").and_then(Value::as_array) else {
            continue;
        };
        if let Some(list) = without_hidden(list, screen_key, key) {
            edits.push(set(&["profiles", profile, "screens"], Value::Array(list)));
        }
    }
}

/// A profile's list of screens without `tile` among the hidden placements of the screen; nothing where it does not
/// hide it.
fn without_hidden(list: &[Value], screen_key: &str, tile: &str) -> Option<Vec<Value>> {
    let mut changed = false;
    let list = (list.iter())
        .map(|entry| {
            let Some(attached) = entry.as_object() else {
                return entry.clone();
            };
            if attached.get("screen").and_then(Value::as_str) != Some(screen_key) {
                return entry.clone();
            }
            let hidden: Vec<Value> = (attached.get("hidden-placements").and_then(Value::as_array))
                .into_iter()
                .flatten()
                .filter(|hidden| hidden.as_str() != Some(tile))
                .cloned()
                .collect();
            let before = attached
                .get("hidden-placements")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            if hidden.len() == before {
                return entry.clone();
            }
            changed = true;
            match hidden.is_empty() {
                true => json!(screen_key),
                false => {
                    let mut attached = attached.clone();
                    attached.insert("hidden-placements".into(), Value::Array(hidden));
                    Value::Object(attached)
                }
            }
        })
        .collect();
    changed.then_some(list)
}

/// The rule, of the household or of a mode, that a press `pressed` picks out starts (its `when.press`, written
/// `<screen>/<tile>`), said as a refusal says it: "the rule 'r'", or "the rule 'r' of the mode 'm'".
fn pressed_rule(written: &Written, pressed: impl Fn(&str) -> bool) -> Option<String> {
    let started = |rules: Option<&Value>| -> Option<String> {
        (rules.and_then(Value::as_object).into_iter().flatten()).find_map(|(rule, found)| {
            let press = found.pointer("/when/press").and_then(Value::as_str)?;
            pressed(press).then(|| rule.clone())
        })
    };
    if let Some(rule) = started(written.get("rules")) {
        return Some(format!("the rule '{rule}'"));
    }
    let modes = written.get("modes").and_then(Value::as_object);
    (modes.into_iter().flatten()).find_map(|(mode, found)| {
        let rule = started(found.get("rules"))?;
        Some(format!("the rule '{rule}' of the mode '{mode}'"))
    })
}

/// `tile.remove`. A tile a rule is started by a press on, of the household's or of a mode's, is refused with
/// `tile-in-use`, as `screen.remove` refuses a screen: the rule is the household's to change first.
pub fn remove_tile(written: &Written, command: &RemoveTile) -> Result<Compiled, Error> {
    let screen_key = command.screen.to_string();
    let key = command.tile.to_string();
    tile(written, &screen_key, &key)?;
    let press = format!("{screen_key}/{key}");
    if let Some(rule) = pressed_rule(written, |pressed| pressed == press) {
        return Err(refused(
            "tile-in-use",
            format!(
                "the tile '{key}' of the screen '{screen_key}' cannot be removed: {rule} is started by a press on it"
            ),
        ));
    }
    let screen = screen(written, &screen_key)?;
    let mut edits = vec![remove(&["screens", &screen_key, "placements", &key])];
    for (variant, tiles) in variants(screen) {
        if tiles.contains_key(&key) {
            edits.push(remove(&[
                "screens",
                &screen_key,
                "layout",
                "variants",
                &variant,
                &key,
            ]));
        }
    }
    let mut cleanup = Vec::new();
    unhidden_everywhere(written, &screen_key, &key, &mut cleanup);
    Ok(Compiled {
        creates: None,
        key,
        edits,
        cleanup,
        detached: Vec::new(),
    })
}

fn gesture_word(gesture: Gesture) -> &'static str {
    match gesture {
        Gesture::Press => "press",
        Gesture::LongPress => "long-press",
        Gesture::DoublePress => "double-press",
    }
}

/// `tile.bind`. The binding is written as a list of steps, also for one action: a list replaces what a pack or the
/// defaults bound there whole, where a map would be merged with it field by field.
pub fn bind_tile(written: &Written, command: &BindTile) -> Result<Compiled, Error> {
    let screen_key = command.screen.to_string();
    let key = command.tile.to_string();
    tile(written, &screen_key, &key)?;
    let steps: Vec<&ActionStep> = match &command.action {
        Binding::One(step) => vec![step],
        Binding::Steps(steps) => steps.iter().collect(),
    };
    if steps.is_empty() {
        return Err(refused(
            "malformed",
            "a binding has one step at least; `tile.unbind` takes a binding away".into(),
        ));
    }
    let steps: Vec<Value> = (steps.into_iter())
        .map(|step| {
            let mut written = Map::new();
            written.insert("do".into(), json!(step.action));
            if let Some(with) = &step.with {
                written.insert("with".into(), with.clone());
            }
            Value::Object(written)
        })
        .collect();
    let gesture = gesture_word(command.gesture);
    Ok(Compiled {
        creates: None,
        cleanup: Vec::new(),
        detached: Vec::new(),
        edits: vec![set(
            &[
                "screens",
                &screen_key,
                "placements",
                &key,
                "gestures",
                gesture,
            ],
            Value::Array(steps),
        )],
        key,
    })
}

/// `tile.unbind`.
pub fn unbind_tile(written: &Written, command: &UnbindTile) -> Result<Compiled, Error> {
    let screen_key = command.screen.to_string();
    let key = command.tile.to_string();
    let found = tile(written, &screen_key, &key)?;
    let gesture = gesture_word(command.gesture);
    let bound = (found.get("gestures").and_then(Value::as_object))
        .is_some_and(|gestures| gestures.contains_key(gesture));
    let edits = match bound {
        true => vec![remove(&[
            "screens",
            &screen_key,
            "placements",
            &key,
            "gestures",
            gesture,
        ])],
        false => Vec::new(),
    };
    Ok(Compiled {
        creates: None,
        cleanup: Vec::new(),
        detached: Vec::new(),
        key,
        edits,
    })
}

/// The refusal of a profile there is not, and of one the caller may not be told of, which is refused the same.
pub fn no_such_profile(profile: &str) -> Error {
    refused(
        "no-such-profile",
        format!("there is no profile '{profile}'"),
    )
}

/// A behaviour the node does not have, as `behaviour.explain` refuses one: a key that reaches a rung's own map, as
/// `profiles.dad` would reach the values a screen has for one profile, is no behaviour either, and is refused alike,
/// whatever profile it names.
pub fn no_such_behaviour(behaviour: &str) -> Error {
    refused(
        "no-such-behaviour",
        format!("there is no behaviour '{behaviour}'"),
    )
}

/// The keys an edit's path reaches through a map of profiles: the household's `profiles`, and a rung's values for one
/// profile, `behaviours.profiles` of a screen, a tile or a mode and `items.<item>.profiles` ("Behaviours as built"):
/// the profiles it names by where it writes, which a command's arguments may not say. A key `profiles` elsewhere, as a
/// screen's, is another thing's.
pub fn profiles_on_path(edit: &Edit) -> Vec<&str> {
    let (Edit::Set { path, .. } | Edit::Drop { path }) = edit;
    (1..path.len())
        .filter(|at| path[..*at] == ["profiles"] || keyed_by_profiles(&path[..*at]))
        .map(|at| path[at].as_str())
        .collect()
}

/// A profile's list of screens as written, or, for a profile without one, the list of every screen of the library,
/// which it has now.
fn profile_screens(written: &Written, profile: &str) -> Result<(Vec<Value>, bool), Error> {
    let found = (written.get("profiles").and_then(Value::as_object))
        .and_then(|profiles| profiles.get(profile))
        .and_then(Value::as_object)
        .ok_or_else(|| no_such_profile(profile))?;
    match found.get("screens").and_then(Value::as_array) {
        Some(list) => Ok((list.clone(), true)),
        None => Ok((
            (screens(written).into_iter().flatten())
                .map(|(key, _)| json!(key))
                .collect(),
            false,
        )),
    }
}

/// `tile.hide-for`.
pub fn hide_tile(written: &Written, command: &HideTile) -> Result<Compiled, Error> {
    let screen_key = command.screen.to_string();
    let key = command.tile.to_string();
    let profile = command.profile.to_string();
    tile(written, &screen_key, &key)?;
    let (mut list, listed) = profile_screens(written, &profile)?;
    if !listed {
        // The tiles a profile hides are written in its list of screens; a list made up of today's screens would keep
        // it from every screen made later, which the profile now sees (`docs/config-schema.md`, `profiles`).
        return Err(refused(
            "screens-list-needed",
            format!(
                "the profile '{profile}' sees every screen; give it a list of its screens first"
            ),
        ));
    }
    let entry = (list.iter_mut())
        .find(|entry| {
            entry.as_str() == Some(&screen_key)
                || entry.get("screen").and_then(Value::as_str) == Some(&screen_key)
        })
        .ok_or_else(|| {
            refused(
                "screen-not-attached",
                format!(
                    "the screen '{screen_key}' is not attached to the profile '{profile}', which sees none of its \
                     tiles"
                ),
            )
        })?;
    let mut hidden: Vec<Value> = (entry.get("hidden-placements").and_then(Value::as_array))
        .cloned()
        .unwrap_or_default();
    if hidden.iter().any(|hidden| hidden.as_str() == Some(&key)) {
        return Ok(Compiled {
            creates: None,
            cleanup: Vec::new(),
            detached: Vec::new(),
            key,
            edits: Vec::new(),
        });
    }
    hidden.push(json!(key));
    // The entry keeps what else it says, as `without_hidden` keeps it; a bare key becomes a map.
    let mut attached = match entry.as_object() {
        Some(attached) => attached.clone(),
        None => Map::from_iter([("screen".to_owned(), json!(screen_key))]),
    };
    attached.insert("hidden-placements".into(), Value::Array(hidden));
    *entry = Value::Object(attached);
    Ok(Compiled {
        creates: None,
        cleanup: Vec::new(),
        detached: Vec::new(),
        edits: vec![set(&["profiles", &profile, "screens"], Value::Array(list))],
        key,
    })
}

/// `tile.show-for`.
pub fn show_tile(written: &Written, command: &ShowTile) -> Result<Compiled, Error> {
    let screen_key = command.screen.to_string();
    let key = command.tile.to_string();
    let profile = command.profile.to_string();
    tile(written, &screen_key, &key)?;
    let (list, listed) = profile_screens(written, &profile)?;
    let edits = match (listed, without_hidden(&list, &screen_key, &key)) {
        (true, Some(list)) => vec![set(&["profiles", &profile, "screens"], Value::Array(list))],
        _ => Vec::new(),
    };
    Ok(Compiled {
        creates: None,
        cleanup: Vec::new(),
        detached: Vec::new(),
        key,
        edits,
    })
}

/// Refuses a place of a behaviour whose screen, or the tile of it, there is not, rather than make it blank where the
/// value is written.
fn place_is_there(written: &Written, place: &BehaviourPlace) -> Result<(), Error> {
    if let Some(screen_key) = &place.screen {
        let screen_key = screen_key.to_string();
        match &place.tile {
            Some(key) => tile(written, &screen_key, key.as_str()).map(|_| ())?,
            None => screen(written, &screen_key).map(|_| ())?,
        };
    }
    Ok(())
}

/// The keys that lead to a behaviour's value at a place of the cascade (`docs/config-schema.md`, "Behaviours as
/// built").
pub fn behaviour_path(behaviour: &str, place: &BehaviourPlace) -> Result<Vec<String>, Error> {
    let BehaviourPlace {
        profile,
        item_type,
        screen,
        tile,
        item,
    } = place;
    let with = |what: &str| refused("malformed", format!("a behaviour's value {what}"));
    // A behaviour's key is namespaced, as `core.next`; one without a dot would name a rung's own key, as
    // `profiles`, and write where the place does not say.
    let word = |text: &str| !text.is_empty() && !text.contains('.') && text != "profiles";
    if !behaviour.contains('.') || behaviour.starts_with('.') || behaviour.ends_with('.') {
        return Err(with(&format!(
            "is of a behaviour named with its namespace, as `core.next`, not '{behaviour}'"
        )));
    }
    if item_type
        .as_deref()
        .is_some_and(|item_type| !word(item_type))
    {
        return Err(with("by item type names the type alone, as `album`"));
    }
    if tile.is_some() && screen.is_none() {
        return Err(with("on a tile names the tile's screen too"));
    }
    if item_type.is_some() && (screen.is_some() || item.is_some()) {
        return Err(with(
            "by item type is the household's or a profile's, not a screen's, a tile's or an item's",
        ));
    }
    if item.is_some() && screen.is_some() {
        return Err(with("is set on a screen, a tile or an item, one of them"));
    }
    let mut path: Vec<String> = Vec::new();
    let for_profile = |path: &mut Vec<String>| {
        if let Some(profile) = profile {
            path.extend(["profiles".to_owned(), profile.to_string()]);
        }
    };
    match (item, screen) {
        (Some(item), _) => {
            path.extend(["items".to_owned(), item.to_string()]);
            for_profile(&mut path);
        }
        (None, Some(screen)) => {
            path.extend(["screens".to_owned(), screen.to_string()]);
            if let Some(tile) = tile {
                path.extend(["placements".to_owned(), tile.to_string()]);
            }
            path.push("behaviours".to_owned());
            for_profile(&mut path);
        }
        (None, None) => {
            if let Some(profile) = profile {
                path.extend(["profiles".to_owned(), profile.to_string()]);
            }
            path.push("behaviours".to_owned());
            if let Some(item_type) = item_type {
                path.push(item_type.clone());
            }
        }
    }
    path.push(behaviour.to_owned());
    Ok(path)
}

/// What the layers say at a path, if anything.
fn at<'a>(written: &'a Written, path: &[String]) -> Option<&'a Value> {
    let (first, rest) = path.split_first()?;
    let mut value = written.get(first)?;
    for key in rest {
        value = value.as_object()?.get(key)?;
    }
    Some(value)
}

/// `behaviour.set`.
pub fn set_behaviour(
    written: &Written,
    behaviour: &str,
    place: &BehaviourPlace,
    value: &Value,
    context: &Context,
) -> Result<Compiled, Error> {
    let path = behaviour_path(behaviour, place)?;
    place_is_there(written, place)?;
    // A map is put over what the defaults or a pack say there with the marker on each key of theirs it lacks, so that
    // nothing of theirs is merged into it (D594).
    let keys: Vec<&str> = path.iter().map(String::as_str).collect();
    let value = replacing(under(context.below, &keys), value.clone());
    Ok(Compiled {
        creates: None,
        cleanup: Vec::new(),
        detached: Vec::new(),
        key: behaviour.to_owned(),
        edits: vec![Edit::Set { path, value }],
    })
}

/// `behaviour.clear`: nothing where no layer sets the value there.
pub fn clear_behaviour(
    written: &Written,
    behaviour: &str,
    place: &BehaviourPlace,
) -> Result<Compiled, Error> {
    let path = behaviour_path(behaviour, place)?;
    place_is_there(written, place)?;
    let edits = match at(written, &path) {
        Some(_) => vec![Edit::Set {
            path,
            value: json!({ REMOVE: true }),
        }],
        None => Vec::new(),
    };
    Ok(Compiled {
        creates: None,
        cleanup: Vec::new(),
        detached: Vec::new(),
        key: behaviour.to_owned(),
        edits,
    })
}

/// `screen.list`: the screens of the library as written.
pub fn list_screens(written: &Written) -> ScreenList {
    let screens = (screens(written).into_iter().flatten())
        .filter_map(|(key, screen)| {
            let screen = screen.as_object()?;
            Some(ListedScreen {
                screen: key.parse().ok()?,
                name: (screen.get("name").and_then(Value::as_str))
                    .unwrap_or(key)
                    .to_owned(),
                tiles: placements(screen).map_or(0, |placements| {
                    u32::try_from(placements.len()).unwrap_or(u32::MAX)
                }),
            })
        })
        .collect();
    ScreenList { screens }
}

/// What a placement as written stands for, as `tile.add` takes it.
fn content_of(placement: &Map<String, Value>) -> Option<TileContent> {
    let text = |field: &str| {
        placement
            .get(field)
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    if let Some(item) = placement.get("item") {
        return Some(TileContent::Item(match item {
            Value::String(id) => TileItem::Identifier(id.clone()),
            item => TileItem::AtSource(jukelet_api::tile::ItemAtSource {
                source: item.get("source")?.as_str()?.to_owned(),
                path: (item.get("path").or_else(|| item.get("uri")))?
                    .as_str()?
                    .to_owned(),
            }),
        }));
    }
    let content = if let Some(key) = text("collection") {
        TileContent::Collection(key)
    } else if let Some(key) = text("series") {
        TileContent::Series(key)
    } else if let Some(key) = text("series-entries") {
        TileContent::SeriesEntries(key)
    } else if let Some(key) = text("screen") {
        TileContent::Screen(key)
    } else if let Some(node) = text("explore") {
        TileContent::Explore(node)
    } else {
        TileContent::Action(ActionStep {
            action: text("action")?,
            with: placement.get("with").cloned(),
        })
    };
    Some(content)
}

/// `screen.get`: a screen of the library and its tiles as written, in the screen's order, each under its key. `written`
/// is the configuration as the caller is shown it, a hidden profile's key read `private` where a value names it, as
/// `config.get` shows it; a tile's `profiles` read so too, by `hidden`.
pub fn screen_details(
    written: &Written,
    key: &str,
    hidden: &dyn Fn(&str) -> bool,
) -> Result<ScreenDetails, Error> {
    let found = screen(written, key)?;
    let variants = variants(found);
    let tiles = (ordered(found).into_iter())
        .filter_map(|tile| {
            let placement = placements(found)?.get(&tile.key)?.as_object()?;
            let bound = (placement.get("gestures").and_then(Value::as_object))
                .map(|gestures| gestures.keys().cloned().collect())
                .unwrap_or_default();
            let cells = (variants.iter())
                .filter_map(|(variant, tiles)| {
                    let (_, at) = (taken_cells(tiles, ""))
                        .into_iter()
                        .find(|(key, _)| *key == tile.key)?;
                    Some(TileCell {
                        variant: variant.clone(),
                        row: at.row + 1,
                        column: at.column + 1,
                    })
                })
                .collect();
            let mut named = BTreeSet::new();
            profiles_named(&Value::Object(placement.clone()), &mut named);
            let named: BTreeSet<String> = (named.into_iter())
                // An entry's key shown in place of a hidden profile's, as `private-2`, is one such profile.
                .map(|profile| match hidden(&profile) || stand_in(&profile) {
                    true => PRIVATE.to_owned(),
                    false => profile,
                })
                .collect();
            Some(TileDetails {
                profiles: named.into_iter().collect(),
                tile: tile.key.parse().ok()?,
                order: tile.order,
                label: placement
                    .get("label")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                icon: (placement.get("icon").cloned())
                    .and_then(|icon| serde_json::from_value(icon).ok()),
                content: content_of(placement),
                bound,
                cells,
            })
        })
        .collect();
    Ok(ScreenDetails {
        screen: key
            .parse()
            .map_err(|error| refused("malformed", format!("'{key}': {error}")))?,
        name: (found.get("name").and_then(Value::as_str))
            .unwrap_or(key)
            .to_owned(),
        layout: (if is_fixed(found) {
            "fixed"
        } else {
            "automatic"
        })
        .to_owned(),
        variants: variants.into_iter().map(|(grid, _)| grid).collect(),
        tiles,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `screen.remove` that would leave a profile's list of screens empty is refused with `screen-in-use`, as a
    /// mode's only screen is, naming the profile, or "a profile" where the caller may not be told of it. A list always
    /// holds the profile's home on a valid configuration, so the written map here is one the configuration refuses.
    #[test]
    fn a_profile_s_only_screen_is_not_removed() {
        let written: Written = serde_json::from_value(json!({
            "profiles": {
                "leo": { "home": "music", "screens": ["extra"] },
            },
            "screens": { "music": {}, "extra": {} },
        }))
        .unwrap();
        let below = Written::new();
        let item = |_: ItemId| None;
        let slot_takes = |_: &str, _: Grid, _: Position| false;
        let remove = RemoveScreen {
            screen: "extra".parse().unwrap(),
            dry_run: false,
            session: None,
            description: None,
        };
        for (hidden, said) in [
            (false, "it is the only screen of the profile 'leo'"),
            (true, "it is the only screen of a profile"),
        ] {
            let context = Context {
                item: &item,
                slot_takes: &slot_takes,
                below: &below,
                as_written: &Written::new(),
                grids: &[],
                hidden: &|_| hidden,
                runs: &|_| false,
            };
            let refused = remove_screen(&written, &remove, &context).unwrap_err();
            assert_eq!(refused.reason.as_deref(), Some("screen-in-use"));
            assert_eq!(
                refused.message,
                format!("the screen 'extra' cannot be removed: {said}")
            );
        }
    }

    /// `tile.hide-for` adds the tile to the entry of the screen in the profile's list and leaves the rest of the entry
    /// as written: a bare key becomes `{ screen, hidden-placements }`, and an entry's other fields are kept.
    #[test]
    fn a_hidden_tile_keeps_the_rest_of_the_entry() {
        let written: Written = serde_json::from_value(json!({
            "profiles": { "leo": { "screens": [
                "music",
                { "screen": "grid", "hidden-placements": ["one"], "note": "kept" },
            ] } },
            "screens": {
                "music": { "placements": { "tune": { "order": 10 } } },
                "grid": { "placements": { "one": { "order": 10 }, "two": { "order": 20 } } },
            },
        }))
        .unwrap();
        let hide = |screen: &str, tile: &str| HideTile {
            screen: screen.parse().unwrap(),
            tile: tile.parse().unwrap(),
            profile: "leo".parse().unwrap(),
            dry_run: false,
            session: None,
            description: None,
        };
        let list = |compiled: Compiled| match &compiled.edits[..] {
            [Edit::Set { value, .. }] => value.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            list(hide_tile(&written, &hide("grid", "two")).unwrap())[1],
            json!({ "screen": "grid", "hidden-placements": ["one", "two"], "note": "kept" })
        );
        assert_eq!(
            list(hide_tile(&written, &hide("music", "tune")).unwrap())[0],
            json!({ "screen": "music", "hidden-placements": ["tune"] })
        );
    }

    #[test]
    fn a_key_is_made_of_base_letters_digits_and_hyphens() {
        assert_eq!(
            key_from("Strażak Sam: odc. 1").as_deref(),
            Some("strazak-sam-odc-1")
        );
        assert_eq!(key_from("  Ćma & Żaba!  ").as_deref(), Some("cma-zaba"));
        assert_eq!(key_from("Größe").as_deref(), Some("grosse"));
        assert_eq!(key_from("🚒 ✨"), None);
        let long = key_from(&"a ".repeat(40)).unwrap();
        assert!(long.len() <= KEY_MOST && !long.ends_with('-'), "{long}");
        let taken = |key: &str| ["radio", "radio-2"].contains(&key);
        assert_eq!(free_key(Some("Radio"), "tile", taken), "radio-3");
        assert_eq!(free_key(Some("🎵"), "tile", taken), "tile");
    }

    /// A fixed layout's first variants: the tiles in order in the keys no slot takes, two left for paging where they
    /// do not all fit; and none without a grid, which is refused.
    #[test]
    fn a_screen_made_fixed_is_given_its_first_variants() {
        let screen = json!({ "placements": {
            "a": { "order": 10 }, "b": { "order": 20 }, "c": { "order": 30 }, "d": { "order": 40 },
        } });
        let screen = screen.as_object().unwrap();
        let below = Written::new();
        let item = |_: ItemId| None;
        let first_key = |_: &str, _: Grid, at: Position| at == Position { row: 0, column: 0 };
        let grids = ["2x2".parse().unwrap(), "3x2".parse().unwrap()];
        let context = Context {
            item: &item,
            slot_takes: &first_key,
            below: &below,
            as_written: &Written::new(),
            grids: &grids,
            hidden: &|_| false,
            runs: &|_| false,
        };
        assert_eq!(
            Value::Object(first_variants("s", screen, &context).unwrap()),
            json!({
                // Three keys free of four, for four tiles: one tile, and two keys for paging.
                "2x2": { "a": [1, 2] },
                "3x2": { "a": [1, 2], "b": [1, 3], "c": [2, 1], "d": [2, 2] },
            })
        );
        let context = Context {
            grids: &[],
            ..context
        };
        let refused = first_variants("s", screen, &context).unwrap_err();
        assert_eq!(refused.reason.as_deref(), Some("no-grid"));
    }

    /// A place between two orders far apart, before the lowest or after the highest is reckoned without overflow:
    /// where it does not fit an order, the screen's tiles are numbered anew.
    #[test]
    fn an_order_far_out_is_reckoned_without_overflow() {
        let screen = json!({ "placements": {
            "low": { "order": -2_000_000_000 }, "high": { "order": 2_000_000_000 },
        } });
        let screen = screen.as_object().unwrap();
        let below = Written::new();
        let item = |_: ItemId| None;
        let no_slot = |_: &str, _: Grid, _: Position| false;
        let context = Context {
            item: &item,
            slot_takes: &no_slot,
            below: &below,
            as_written: &Written::new(),
            grids: &[],
            hidden: &|_| false,
            runs: &|_| false,
        };
        let at = |position: TilePosition| {
            super::place("s", screen, "new", "New", &position, &context).unwrap()
        };
        let between = at(TilePosition::After("low".parse().unwrap()));
        assert_eq!((between.order, between.renumbered), (Some(0), Vec::new()));
        let before = at(TilePosition::Before("low".parse().unwrap()));
        assert_eq!(before.order, Some(-2_000_000_010));

        let screen = json!({ "placements": {
            "low": { "order": i32::MIN }, "high": { "order": i32::MAX },
        } });
        let screen = screen.as_object().unwrap();
        let at = |position: TilePosition| {
            super::place("s", screen, "new", "New", &position, &context).unwrap()
        };
        let first = at(TilePosition::Before("low".parse().unwrap()));
        assert_eq!(first.order, Some(10));
        assert_eq!(
            first.renumbered,
            [("low".to_owned(), 20), ("high".to_owned(), 30)]
        );
        let last = at(TilePosition::End);
        assert_eq!(last.order, Some(30));
        assert_eq!(
            last.renumbered,
            [("low".to_owned(), 10), ("high".to_owned(), 20)]
        );
    }

    /// A behaviour's map set where the defaults or a pack have one is put over theirs with the marker on each key of
    /// theirs it lacks, so that nothing of theirs is merged into it (D594).
    #[test]
    fn a_behaviour_set_replaces_what_is_below_it() {
        let below = json!({ "screens": { "music": { "behaviours": {
            "x.press": { "action": "profile.switch", "with": { "profile": "leo" } } } } } });
        let below = below.as_object().unwrap().clone();
        let item = |_: ItemId| None;
        let no_slot = |_: &str, _: Grid, _: Position| false;
        let context = Context {
            item: &item,
            slot_takes: &no_slot,
            below: &below,
            as_written: &Written::new(),
            grids: &[],
            hidden: &|_| false,
            runs: &|_| false,
        };
        let place = BehaviourPlace {
            profile: None,
            item_type: None,
            screen: Some("music".parse().unwrap()),
            tile: None,
            item: None,
        };
        let compiled = set_behaviour(
            &below,
            "x.press",
            &place,
            &json!({ "action": "nav.back" }),
            &context,
        )
        .unwrap();
        assert_eq!(
            compiled.edits,
            [Edit::Set {
                path: ["screens", "music", "behaviours", "x.press"]
                    .map(String::from)
                    .to_vec(),
                value: json!({ "action": "nav.back", "with": { REMOVE: true } }),
            }]
        );
    }

    fn place(
        profile: Option<&str>,
        item_type: Option<&str>,
        screen: Option<&str>,
        tile: Option<&str>,
    ) -> BehaviourPlace {
        BehaviourPlace {
            profile: profile.map(|key| key.parse().unwrap()),
            item_type: item_type.map(str::to_owned),
            screen: screen.map(|key| key.parse().unwrap()),
            tile: tile.map(|key| key.parse().unwrap()),
            item: None,
        }
    }

    #[test]
    fn a_behaviour_is_written_where_its_place_of_the_cascade_reads_it() {
        let at =
            |place: BehaviourPlace| behaviour_path("core.next", &place).map(|path| path.join("."));
        assert_eq!(
            at(place(None, None, None, None)),
            Ok("behaviours.core.next".into())
        );
        assert_eq!(
            at(place(None, Some("album"), None, None)),
            Ok("behaviours.album.core.next".into())
        );
        assert_eq!(
            at(place(Some("leo"), Some("album"), None, None)),
            Ok("profiles.leo.behaviours.album.core.next".into())
        );
        assert_eq!(
            at(place(Some("leo"), None, Some("music"), Some("tune"))),
            Ok("screens.music.placements.tune.behaviours.profiles.leo.core.next".into())
        );
        let malformed = |place| at(place).unwrap_err().reason;
        let named =
            |behaviour: &str| behaviour_path(behaviour, &place(None, None, Some("music"), None));
        assert_eq!(
            named("profiles").unwrap_err().reason.as_deref(),
            Some("malformed")
        );
        assert_eq!(
            named("next").unwrap_err().reason.as_deref(),
            Some("malformed")
        );
        assert_eq!(
            at(place(Some("leo"), Some("profiles"), None, None))
                .unwrap_err()
                .reason
                .as_deref(),
            Some("malformed")
        );
        assert_eq!(
            malformed(place(None, None, None, Some("tune"))).as_deref(),
            Some("malformed")
        );
        assert_eq!(
            malformed(place(None, Some("album"), Some("music"), None)).as_deref(),
            Some("malformed")
        );
    }

    /// An edit's path names the profiles it goes through a map `profiles` to, at any depth, and no other key.
    #[test]
    fn an_edit_names_the_profiles_its_path_goes_through() {
        let at = |path: &[&str]| Edit::Drop {
            path: path.iter().map(|key| (*key).to_owned()).collect(),
        };
        let screen = at(&[
            "screens",
            "music",
            "behaviours",
            "profiles",
            "dad",
            "core.next",
        ]);
        assert_eq!(profiles_on_path(&screen), ["dad"]);
        assert_eq!(
            profiles_on_path(&at(&["profiles", "leo", "screens"])),
            ["leo"]
        );
        assert_eq!(
            profiles_on_path(&at(&["items", "radio:1", "profiles", "mia", "core.label"])),
            ["mia"]
        );
        // A screen or a tile whose key is `profiles` is no map of profiles.
        assert!(
            profiles_on_path(&at(&["screens", "profiles", "placements", "profiles"])).is_empty()
        );
        assert!(profiles_on_path(&at(&["screens", "music", "behaviours", "core.next"])).is_empty());
    }
}
