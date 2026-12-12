//! A pack's documents put in its namespace, as the layer of packs reads them.
//!
//! A pack writes its keys without a namespace, and refers only to what it defines itself ([`super::defined`]). In the
//! layer, its entities are `<namespace>/<key>`, so the namespace is put in front of every key the pack defines and of
//! every value that names one: a placement's screen, series, collection and tree, a screen's layout template, a
//! mode's screens, the rules of a mode, which share their keys with the household's rules, a rule's template, the
//! press a rule listens to, the scene, mode and rule of an action, and the series a restriction unlocks. A pack's
//! timers are its own too: their names take the namespace, and `playback.stop` with `after` and no timer of its own,
//! which runs the household's `sleep`, runs the pack's.
//!
//! A rule of a mode made from a template of the pack is put in the namespace as it is made, with the values the pack
//! gives it, so that a value takes the namespace for the field it fills, whatever the kind of its parameter. In a
//! template, a hole (`$name`) is left as it is: the household's rule made from it gives its value, which names what
//! the household names. A parameter's default is the pack's, so it takes the namespace where its hole fills a field
//! that names a key. What the pack may not name, as a profile, a counter or a webhook, is not looked for: the pack is
//! refused for it before. The plugin that an item or a container at a source names is no key of the pack's: the node
//! binds it to a source of the household's ([`super::bind`]).

use super::PERMITTED;
use super::templates::{self, SECTION as TEMPLATES};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::String;
use jukelet_domain::id::Slug;
use serde_json::{Map, Value};

/// The timer that `playback.stop` with `after` runs unless it names one.
const SLEEP: &str = "sleep";

/// What a hole is written as while it is found which fields the holes of a template fill: no value a person writes
/// begins with it.
const PROBE: char = '\u{0}';

/// What puts one pack's documents in its namespace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Namespacing {
    namespace: Slug,
    /// The rules of the pack's modes made from its templates, by the mode's key and the rule's, as written.
    made: BTreeMap<String, BTreeMap<String, Value>>,
    /// The parameters of each of the pack's rule templates whose hole fills a field that names a key, by the
    /// template's name as written.
    naming: BTreeMap<String, BTreeSet<String>>,
}

impl Namespacing {
    /// The namespacing of the pack with this namespace, whose documents together define `pack` (as
    /// [`super::gather`] makes it): a rule of a mode in one document may be made from a template in another.
    #[must_use]
    pub fn new(namespace: Slug, pack: &Map<String, Value>) -> Self {
        let mut probe = Namespacing {
            namespace,
            made: BTreeMap::new(),
            naming: BTreeMap::new(),
        };
        let templates = pack.get(TEMPLATES).and_then(Value::as_object);
        let naming = (templates.into_iter().flatten())
            .map(|(name, template)| {
                let mut rule = template.get("rule").cloned().unwrap_or_default();
                probed(&mut rule);
                probe.rule(&mut rule);
                let mut naming = BTreeSet::new();
                let named = format!("{}/{PROBE}", probe.namespace);
                filled(&rule, &named, &mut naming);
                (name.clone(), naming)
            })
            .collect();
        let mut expanded = pack.clone();
        let made = templates::expand(&mut expanded).made;
        let modes = expanded.get("modes").and_then(Value::as_object);
        probe.made = (modes.into_iter().flatten())
            .map(|(mode, written)| {
                let rules = written.get("rules").and_then(Value::as_object);
                let rules = (rules.into_iter().flatten())
                    .filter(|(key, _)| made.contains_key(*key))
                    .map(|(key, rule)| (key.clone(), rule.clone()))
                    .collect();
                (mode.clone(), rules)
            })
            .collect();
        probe.naming = naming;
        probe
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
                    self.entity(section, &key, &mut entity);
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

    fn entity(&self, section: &str, key: &str, entity: &mut Value) {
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
                let made = self.made.get(key);
                if let Some(Value::Object(rules)) = entity.get_mut("rules") {
                    *rules = core::mem::take(rules)
                        .into_iter()
                        .map(|(key, mut rule)| {
                            if let Some(made) = made.and_then(|made| made.get(&key)) {
                                rule = made.clone();
                            }
                            self.rule(&mut rule);
                            (self.named(&key), rule)
                        })
                        .collect();
                }
            }
            TEMPLATES => {
                let naming = self.naming.get(key);
                for (name, parameter) in values_by_name(entity.get_mut("parameters")) {
                    if naming.is_some_and(|naming| naming.contains(name)) {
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
            // Series, collections and trees name only items, and the plugins of items and containers at a source,
            // which are bound.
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
        // A rule of the pack still made from a template is one whose template or values are wrong, for which the pack
        // is refused.
        self.key(rule.get_mut("template"));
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

fn values_by_name(
    map: Option<&mut Value>,
) -> impl Iterator<Item = (&String, &mut Map<String, Value>)> {
    let map = match map {
        Some(Value::Object(map)) => Some(map),
        _ => None,
    };
    (map.into_iter().flatten()).filter_map(|(name, value)| Some((name, value.as_object_mut()?)))
}

/// Writes every hole of a template's rule as [`PROBE`] and the parameter's name, which is no hole.
fn probed(value: &mut Value) {
    match value {
        Value::String(written) => {
            if let Some(name) = templates::hole(written) {
                *written = format!("{PROBE}{name}");
            }
        }
        Value::Array(values) => values.iter_mut().for_each(probed),
        Value::Object(map) => map.values_mut().for_each(probed),
        _ => {}
    }
}

/// The parameters whose probed hole took the namespace: those written as `named` and the parameter's name.
fn filled(value: &Value, named: &str, found: &mut BTreeSet<String>) {
    match value {
        Value::String(written) => {
            if let Some(name) = written.strip_prefix(named) {
                found.insert(name.into());
            }
        }
        Value::Array(values) => values.iter().for_each(|value| filled(value, named, found)),
        Value::Object(map) => map.values().for_each(|value| filled(value, named, found)),
        _ => {}
    }
}
