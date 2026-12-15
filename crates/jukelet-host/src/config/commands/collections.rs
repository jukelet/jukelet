//! `collection.*`: a static collection and its items, each made into the edits of `config.change`.

use super::{
    Compiled, Context, Written, content_fields, free_key, refused, remove, set, taken_below, under,
};
use jukelet_api::collection::{
    AddToCollection, CreateCollection, MoveInCollection, RemoveCollection, RemoveFromCollection,
};
use jukelet_api::error::Error;
use jukelet_api::tile::{TileContent, TileItem};
use serde_json::{Map, Value, json};

fn collection<'a>(written: &'a Written, key: &str) -> Result<&'a Map<String, Value>, Error> {
    (written.get("collections").and_then(Value::as_object))
        .and_then(|collections| collections.get(key))
        .and_then(Value::as_object)
        .ok_or_else(|| {
            refused(
                "no-such-collection",
                format!("there is no collection '{key}'"),
            )
        })
}

/// The items of a static collection as written, or the refusal of one a rule makes.
fn listed(written: &Written, key: &str) -> Result<Vec<Value>, Error> {
    let found = collection(written, key)?;
    match (found.get("static"), found.get("smart")) {
        (Some(Value::Array(items)), _) => Ok(items.clone()),
        (_, Some(_)) => Err(refused(
            "not-static",
            format!(
                "the collection '{key}' is made by a rule (`smart`), which lists its items itself; only a static \
                 collection's items are changed one by one"
            ),
        )),
        _ => Ok(Vec::new()),
    }
}

/// An item of a collection as written: `{ source, path }`, as a tile's item is.
fn reference(item: &TileItem, context: &Context) -> Result<Value, Error> {
    let mut fields = content_fields(&TileContent::Item(item.clone()), context)?;
    Ok(fields.remove("item").unwrap_or(Value::Null))
}

/// A position counted from 1 within `0..=most` (the end where `most` is the length after an item is added), as an
/// index from 0.
fn index(position: u32, most: usize, key: &str) -> Result<usize, Error> {
    let at = usize::try_from(position).unwrap_or(usize::MAX);
    match at {
        1.. if at <= most => Ok(at - 1),
        _ => Err(refused(
            "no-such-position",
            format!(
                "the collection '{key}' has positions 1 to {most} here; position {position} is none of them"
            ),
        )),
    }
}

fn written_list(key: &str, items: Vec<Value>) -> Vec<jukelet_api::config::Edit> {
    vec![set(&["collections", key, "static"], Value::Array(items))]
}

/// `collection.create`.
pub fn create_collection(
    written: &Written,
    command: &CreateCollection,
    context: &Context,
) -> Result<Compiled, Error> {
    let here = |key: &str| {
        (written.get("collections").and_then(Value::as_object))
            .is_some_and(|collections| collections.contains_key(key))
    };
    let below = |key: &str| under(context.below, &["collections", key]).is_some();
    let key = match &command.collection {
        Some(key) if here(&key.to_string()) => {
            return Err(refused(
                "key-taken",
                format!("there is a collection '{key}' already"),
            ));
        }
        Some(key) if below(&key.to_string()) => {
            return Err(taken_below("a collection", &key.to_string()));
        }
        Some(key) => key.to_string(),
        None => free_key(Some(&command.name), "collection", |key| {
            here(key) || below(key)
        }),
    };
    if command.items.is_empty() {
        return Err(refused(
            "no-items",
            "a static collection lists at least one item: give its `items`".into(),
        ));
    }
    let items = (command.items.iter())
        .map(|item| reference(item, context))
        .collect::<Result<Vec<Value>, Error>>()?;
    Ok(Compiled {
        edits: vec![set(
            &["collections", &key],
            json!({ "name": command.name, "static": items }),
        )],
        key,
        ..Compiled::default()
    })
}

/// `collection.add`.
pub fn add_to_collection(
    written: &Written,
    command: &AddToCollection,
    context: &Context,
) -> Result<Compiled, Error> {
    let key = command.collection.to_string();
    let mut items = listed(written, &key)?;
    let at = match command.position {
        Some(position) => index(position, items.len() + 1, &key)?,
        None => items.len(),
    };
    items.insert(at, reference(&command.item, context)?);
    Ok(Compiled {
        edits: written_list(&key, items),
        key,
        ..Compiled::default()
    })
}

/// `collection.remove-item`.
pub fn remove_from_collection(
    written: &Written,
    command: &RemoveFromCollection,
) -> Result<Compiled, Error> {
    let key = command.collection.to_string();
    let mut items = listed(written, &key)?;
    let at = index(command.position, items.len(), &key)?;
    if items.len() == 1 {
        return Err(refused(
            "last-item",
            format!(
                "the collection '{key}' lists this item alone, and a static collection lists at least one; remove the \
                 collection instead"
            ),
        ));
    }
    items.remove(at);
    Ok(Compiled {
        edits: written_list(&key, items),
        key,
        ..Compiled::default()
    })
}

/// `collection.move-item`: nothing where the item stays where it is.
pub fn move_in_collection(
    written: &Written,
    command: &MoveInCollection,
) -> Result<Compiled, Error> {
    let key = command.collection.to_string();
    let mut items = listed(written, &key)?;
    let from = index(command.from, items.len(), &key)?;
    let to = index(command.to, items.len(), &key)?;
    let edits = match from == to {
        true => Vec::new(),
        false => {
            let item = items.remove(from);
            items.insert(to, item);
            written_list(&key, items)
        }
    };
    Ok(Compiled {
        edits,
        key,
        ..Compiled::default()
    })
}

/// Where a value of the configuration names the collection `key` (a member `collection` whose value it is), said as a
/// refusal says it: a tile by its screen, anything else by its path.
fn named_at(value: &Value, path: &mut Vec<String>, key: &str) -> Option<String> {
    match value {
        Value::Object(map) => {
            if map.get("collection").and_then(Value::as_str) == Some(key) {
                return Some(match path.as_slice() {
                    [screens, screen, placements, tile, ..]
                        if screens == "screens" && placements == "placements" =>
                    {
                        format!("the tile '{tile}' of the screen '{screen}' stands for it")
                    }
                    _ => format!("'{}' names it", path.join(".")),
                });
            }
            for (member, inner) in map {
                path.push(member.clone());
                let found = named_at(inner, path, key);
                path.pop();
                if found.is_some() {
                    return found;
                }
            }
            None
        }
        Value::Array(values) => {
            for (at, inner) in values.iter().enumerate() {
                path.push(at.to_string());
                let found = named_at(inner, path, key);
                path.pop();
                if found.is_some() {
                    return found;
                }
            }
            None
        }
        _ => None,
    }
}

/// `collection.remove`: refused with `collection-in-use` while a tile stands for it or anything else names it.
pub fn remove_collection(written: &Written, command: &RemoveCollection) -> Result<Compiled, Error> {
    let key = command.collection.to_string();
    listed(written, &key)?;
    for (section, value) in written {
        let mut path = vec![section.clone()];
        let found = match section.as_str() {
            // The collection's own entry names it nowhere.
            "collections" => (value.as_object().into_iter().flatten())
                .filter(|(other, _)| **other != key)
                .find_map(|(other, inner)| {
                    path.push(other.clone());
                    let found = named_at(inner, &mut path, &key);
                    path.pop();
                    found
                }),
            _ => named_at(value, &mut path, &key),
        };
        if let Some(found) = found {
            return Err(refused(
                "collection-in-use",
                format!("the collection '{key}' cannot be removed: {found}"),
            ));
        }
    }
    Ok(Compiled {
        edits: vec![remove(&["collections", &key])],
        key,
        ..Compiled::default()
    })
}
