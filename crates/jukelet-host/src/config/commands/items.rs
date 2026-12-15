//! `item.update`: an item's own name, icon and visibility, made into the edits of `config.change` as behaviours of the
//! item (`core.label`, `core.icon`, `core.hidden`; "Behaviours as built").

use super::{
    Compiled, Context, Written, at, behaviour_path, icon_value, refused, replacing, under,
};
use jukelet_api::behaviour::BehaviourPlace;
use jukelet_api::config::Edit;
use jukelet_api::error::Error;
use jukelet_api::item::{ItemPart, UpdateItem};
use jukelet_core::behaviour::{HIDDEN, ICON, LABEL};
use jukelet_core::config::layers::REMOVE;
use jukelet_domain::id::ItemId;
use serde_json::{Value, json};

fn behaviour(part: ItemPart) -> &'static str {
    match part {
        ItemPart::Label => LABEL,
        ItemPart::Icon => ICON,
        ItemPart::Hidden => HIDDEN,
    }
}

/// `item.update`. The item is one the node knows where it is at its source, or one the configuration has values of
/// already: an identifier the node knows nothing of is refused with `unknown-item`, as it would write values for no
/// item there is.
pub fn update_item(
    written: &Written,
    command: &UpdateItem,
    context: &Context,
) -> Result<Compiled, Error> {
    let item: ItemId = command.item.parse().map_err(|_| {
        refused(
            "malformed",
            format!("'{}' is no item's identifier", command.item),
        )
    })?;
    let key = item.to_string();
    let written_already = under(written, &["items", &key]).is_some();
    if !written_already && (context.item)(item).is_none() {
        return Err(refused(
            "unknown-item",
            format!(
                "the node does not know the item {key}: give the identifier of an item on a screen, among the \
                 entries of a series or a collection"
            ),
        ));
    }
    let given = |part: ItemPart| match part {
        ItemPart::Label => command.label.is_some(),
        ItemPart::Icon => command.icon.is_some(),
        ItemPart::Hidden => command.hidden.is_some(),
    };
    if let Some(part) = command.unset.iter().find(|part| given(**part)) {
        return Err(refused(
            "malformed",
            format!(
                "the item's {} is either given or unset, not both",
                behaviour(*part)
            ),
        ));
    }
    let place = BehaviourPlace {
        profile: command.profile.clone(),
        item: Some(item),
        ..BehaviourPlace::default()
    };
    let mut edits = Vec::new();
    let mut put = |name: &str, value: Value| -> Result<(), Error> {
        let path = behaviour_path(name, &place)?;
        let keys: Vec<&str> = path.iter().map(String::as_str).collect();
        let value = replacing(under(context.below, &keys), value);
        edits.push(Edit::Set { path, value });
        Ok(())
    };
    if let Some(label) = &command.label {
        put(LABEL, json!(label))?;
    }
    if let Some(icon) = &command.icon {
        put(ICON, icon_value(icon)?)?;
    }
    if let Some(hidden) = command.hidden {
        put(HIDDEN, json!(hidden))?;
    }
    for part in &command.unset {
        let path = behaviour_path(behaviour(*part), &place)?;
        if at(written, &path).is_some() {
            edits.push(Edit::Set {
                path,
                value: json!({ REMOVE: true }),
            });
        }
    }
    Ok(Compiled {
        key,
        edits,
        ..Compiled::default()
    })
}
