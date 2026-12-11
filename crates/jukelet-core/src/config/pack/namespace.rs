//! A pack's documents put in its namespace, as the layer of packs reads them.
//!
//! A pack writes its keys without a namespace, and refers only to what it defines itself ([`super::defined`]). In the
//! layer, its entities are `<namespace>/<key>`, so the namespace is put in front of every key the pack defines and of
//! every value that names one: a placement's screen, series, collection and tree, a screen's layout template, a
//! mode's screens, the rules of a mode, which share their keys with the household's rules, a rule's template and
//! the values its parameters of the kind `key` are given, the press a rule listens to, the scene, mode and rule of an
//! action, and the series a restriction unlocks. A pack's timers are its own too: their names take the namespace,
//! and `playback.stop` with `after` and no timer of its own, which runs the household's `sleep`, runs the pack's.
//!
//! A value that is a hole of a template (`$name`) is left as it is: the rule made from the template gives it. What the
//! pack may not name, as a profile or a source, is not looked for: the pack is refused for it before.

use super::PERMITTED;
use super::templates::{self, SECTION as TEMPLATES};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::String;
use jukelet_domain::id::Slug;
use serde_json::{Map, Value};

/// The kind of a template's parameter whose value is a key or a name, as a timer's.
const KEY: &str = "key";

/// The timer that `playback.stop` with `after` runs unless it names one.
const SLEEP: &str = "sleep";

/// What puts one pack's documents in its namespace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Namespacing {
    namespace: Slug,
    /// The parameters of the kind `key` of each of the pack's rule templates, by the template's name as written.
    keyed: BTreeMap<String, BTreeSet<String>>,
}

impl Namespacing {
    /// The namespacing of the pack with this namespace, whose documents together define `pack` (as
    /// [`super::gather`] makes it): a rule of a mode in one document may be made from a template in another.
    #[must_use]
    pub fn new(namespace: Slug, pack: &Map<String, Value>) -> Self {
        let templates = pack.get(TEMPLATES).and_then(Value::as_object);
        let keyed = (templates.into_iter().flatten())
            .map(|(name, template)| {
                let parameters = template.get("parameters").and_then(Value::as_object);
                let keyed = (parameters.into_iter().flatten())
                    .filter(|(_, parameter)| {
                        parameter.get("type").and_then(Value::as_str) == Some(KEY)
                    })
                    .map(|(parameter, _)| parameter.clone())
                    .collect();
                (name.clone(), keyed)
            })
            .collect();
        Namespacing { namespace, keyed }
    }

    /// Puts one of the pack's documents in the namespace: its sections' keys, and the values that name what the pack
    /// defines.
    pub fn apply(&self, document: &mut Map<String, Value>) {
        for (section, entities) in document.iter_mut() {
            if !PERMITTED.iter().any(|(permitted, _)| permitted == section) {
                continue;
            }
            let Value::Object(entities) = entities else {
                continue;
            };
            *entities = core::mem::take(entities)
                .into_iter()
                .map(|(key, mut entity)| {
                    self.entity(section, &mut entity);
                    (self.named(&key), entity)
                })
                .collect();
        }
    }

    fn named(&self, written: &str) -> String {
        format!("{}/{written}", self.namespace)
    }

    /// A value that names a key of the pack, or a timer of it, in the namespace; a hole as it is.
    fn key(&self, value: Option<&mut Value>) {
        if let Some(Value::String(written)) = value
            && !written.is_empty()
            && templates::hole(written).is_none()
        {
            *written = self.named(written);
        }
    }

    fn keys(&self, value: Option<&mut Value>) {
        if let Some(Value::Array(values)) = value {
            values.iter_mut().for_each(|value| self.key(Some(value)));
        }
    }

    fn entity(&self, section: &str, entity: &mut Value) {
        let Value::Object(entity) = entity else {
            return;
        };
        match section {
            "screens" => self.screen(entity),
            "templates" => {
                for slot in values(entity.get_mut("slots")) {
                    self.action(slot);
                    self.gestures(slot.get_mut("gestures"));
                }
            }
            "modes" => {
                self.keys(entity.get_mut("screens"));
                if let Some(Value::Object(rules)) = entity.get_mut("rules") {
                    *rules = core::mem::take(rules)
                        .into_iter()
                        .map(|(key, mut rule)| {
                            self.rule(&mut rule);
                            (self.named(&key), rule)
                        })
                        .collect();
                }
            }
            TEMPLATES => {
                for parameter in values(entity.get_mut("parameters")) {
                    if parameter.get("type").and_then(Value::as_str) == Some(KEY) {
                        self.key(parameter.get_mut("default"));
                    }
                }
                if let Some(rule) = entity.get_mut("rule") {
                    self.rule(rule);
                }
            }
            "scenes" => {
                if let Some(Value::Array(steps)) = entity.get_mut("steps") {
                    for step in steps.iter_mut().filter_map(Value::as_object_mut) {
                        self.action(step);
                    }
                }
            }
            // Series, collections and trees name only items and the household's sources, which a pack may not.
            _ => {}
        }
    }

    fn screen(&self, screen: &mut Map<String, Value>) {
        // `template: false` opts out of templates and is no key.
        self.key(screen.get_mut("template"));
        for placement in values(screen.get_mut("placements")) {
            for field in ["screen", "series", "series-entries", "collection"] {
                self.key(placement.get_mut(field));
            }
            // A tree of the pack, or a node of one, as `tales/grimm`: the tree's key comes first.
            self.key(placement.get_mut("explore"));
            self.action(placement);
            self.gestures(placement.get_mut("gestures"));
        }
    }

    /// The bindings of a placement's or a slot's gestures: one action, or a list of steps.
    fn gestures(&self, gestures: Option<&mut Value>) {
        let Some(Value::Object(gestures)) = gestures else {
            return;
        };
        for binding in gestures.values_mut() {
            match binding {
                Value::Object(binding) => self.action(binding),
                Value::Array(steps) => {
                    for step in steps.iter_mut().filter_map(Value::as_object_mut) {
                        self.action(step);
                    }
                }
                _ => {}
            }
        }
    }

    /// What an action names in its `with`. An action is named in `do`, as a step and a rule's effect do, or in
    /// `action`, as a placement, a slot and a gesture do.
    fn action(&self, holder: &mut Map<String, Value>) {
        let name = (holder.get("do").or_else(|| holder.get("action")))
            .and_then(Value::as_str)
            .map(String::from);
        let Some(Value::Object(with)) = holder.get_mut("with") else {
            return;
        };
        for field in ["scene", "mode", "rule", "timer"] {
            self.key(with.get_mut(field));
        }
        if name.as_deref() == Some("playback.stop")
            && with.contains_key("after")
            && !with.contains_key("timer")
        {
            with.insert("timer".into(), Value::String(self.named(SLEEP)));
        }
    }

    fn rule(&self, rule: &mut Value) {
        let Value::Object(rule) = rule else {
            return;
        };
        if let Some(Value::String(template)) = rule.get("template") {
            let keyed = self.keyed.get(template).cloned().unwrap_or_default();
            for (parameter, value) in values_by_name(rule.get_mut("with")) {
                if keyed.contains(parameter) {
                    self.key(Some(value));
                }
            }
            self.key(rule.get_mut("template"));
        }
        if let Some(condition) = rule.get_mut("if") {
            self.condition(condition);
        }
        if let Some(Value::Object(when)) = rule.get_mut("when") {
            // A press names a placement of the pack's screen, as `stories/calm`: the screen's key comes first.
            self.key(when.get_mut("press"));
            self.key(when.get_mut("timer"));
        }
        if let Some(Value::Array(effects)) = rule.get_mut("then") {
            for effect in effects.iter_mut().filter_map(Value::as_object_mut) {
                self.action(effect);
                if let Some(Value::Object(restrict)) = effect.get_mut("restrict") {
                    self.keys(restrict.get_mut("unlock"));
                    self.keys(restrict.get_mut("nodes"));
                    self.keys(restrict.get_mut("except"));
                }
            }
        }
    }

    fn condition(&self, condition: &mut Value) {
        let Value::Object(condition) = condition else {
            return;
        };
        self.key(condition.get_mut("mode"));
        for field in ["all", "any"] {
            if let Some(Value::Array(inner)) = condition.get_mut(field) {
                inner.iter_mut().for_each(|inner| self.condition(inner));
            }
        }
        if let Some(inner) = condition.get_mut("not") {
            self.condition(inner);
        }
    }
}

/// The maps inside a map, as a screen's placements are: what is no map is passed over.
fn values(map: Option<&mut Value>) -> impl Iterator<Item = &mut Map<String, Value>> {
    let map = match map {
        Some(Value::Object(map)) => Some(map),
        _ => None,
    };
    (map.into_iter().flatten()).filter_map(|(_, value)| value.as_object_mut())
}

fn values_by_name(map: Option<&mut Value>) -> impl Iterator<Item = (&String, &mut Value)> {
    let map = match map {
        Some(Value::Object(map)) => Some(map),
        _ => None,
    };
    map.into_iter().flatten()
}
