//! Rule templates (ADR 0009, D37, D131): a rule with holes, and the values a rule fills them with.
//!
//! The section `rule-templates` names templates; each has `parameters` and a `rule`, an ordinary rule without a
//! `scope` whose values may be **holes**: a text that is `$` and a parameter's name, or `$rule`, the name of the key
//! of the rule made from the template. A hole is a whole value, never part of a text. A rule of the section `rules` that writes
//! `template` names one, gives its values in `with`, and writes its own `scope`:
//!
//! ```yaml
//! rule-templates:
//!   quiet-hours:
//!     parameters:
//!       from: { type: time }
//!       until: { type: time }
//!     rule:
//!       if: { time-between: [$from, $until] }
//!       then:
//!         - restrict: { play: deny }
//! rules:
//!   mia-night:
//!     scope: { profile: mia }
//!     template: quiet-hours
//!     with: { from: "20:00", until: "07:00" }
//! ```
//!
//! [`expand`] puts the rule a template makes in the place of every such rule of the effective document, before the
//! model reads it, so that the rest of the configuration, and whoever shows it, sees ordinary rules. What it finds
//! wrong with a template or with the values a rule gives is a problem; a rule that cannot be made is left out of the
//! document, so that nothing else is said of it.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, Slug};
use serde_json::{Map, Value};

use super::Problem;

/// The section of the templates.
pub const SECTION: &str = "rule-templates";

/// The hole that stands for the key of the rule made from a template.
const RULE_HOLE: &str = "rule";

/// The fields of a template, which [`expand`] reads and the configuration's JSON Schema allows.
pub const TEMPLATE_FIELDS: [&str; 2] = ["parameters", "rule"];

/// The fields of a template's parameter, which [`expand`] reads and the configuration's JSON Schema allows.
pub const PARAMETER_FIELDS: [&str; 5] = ["type", "default", "optional", "min", "max"];

/// The fields of a rule made from a template, which [`expand`] reads and the configuration's JSON Schema allows.
pub const MADE_RULE_FIELDS: [&str; 3] = ["template", "with", "scope"];

/// The longest duration a parameter takes, in milliseconds: a day.
const LONGEST_MS: u64 = 24 * 60 * 60 * 1000;

/// What a parameter takes (D131). Only the shape of a value is checked here; what it means, as whether a profile
/// exists, is checked in the rule it makes, as in any rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A whole number, within `min` and `max`.
    Number,
    Boolean,
    /// A time, as `90s`, `20m` or `2h`, within `min` and `max`: what every time of a rule reads.
    Duration,
    /// A time of day, as `HH:MM`.
    Time,
    /// A reference to an item, as a placement's `item` writes it.
    Item,
    /// A list of references to items.
    Items,
    /// A list of item types.
    Types,
    /// A list of days of the week.
    Days,
    /// A profile's key.
    Profile,
    /// A key of the configuration, or a name such as a counter's or a timer's.
    Key,
    /// Words said, by language tag, as a feedback's `say` writes them (D146).
    Words,
}

impl Kind {
    const ALL: [(&'static str, Kind); 11] = [
        ("number", Kind::Number),
        ("boolean", Kind::Boolean),
        ("duration", Kind::Duration),
        ("time", Kind::Time),
        ("item", Kind::Item),
        ("items", Kind::Items),
        ("types", Kind::Types),
        ("days", Kind::Days),
        ("profile", Kind::Profile),
        ("key", Kind::Key),
        ("words", Kind::Words),
    ];

    /// The kinds as a parameter's `type` writes them.
    #[cfg(feature = "schema")]
    fn names() -> impl Iterator<Item = &'static str> {
        Kind::ALL.iter().map(|(name, _)| *name)
    }

    fn named(name: &str) -> Option<Kind> {
        (Kind::ALL.iter()).find_map(|(written, kind)| (*written == name).then_some(*kind))
    }

    /// The kind as a parameter's `type` writes it.
    fn written(self) -> &'static str {
        (Kind::ALL.iter())
            .find_map(|(written, kind)| (*kind == self).then_some(*written))
            .unwrap_or_default()
    }

    /// Whether the parameter takes `min` and `max`.
    fn ranged(self) -> bool {
        matches!(self, Kind::Number | Kind::Duration)
    }

    /// The value as a number to compare with a range: the number, or the duration in milliseconds. Nothing if it is
    /// not of the kind, with what it should be.
    fn measure(self, value: &Value) -> Result<Option<i128>, String> {
        match self {
            Kind::Number => match value.as_i64() {
                Some(number) => Ok(Some(i128::from(number))),
                None => Err("a whole number".into()),
            },
            Kind::Duration => match value.as_str().and_then(duration_ms) {
                Some(ms) => Ok(Some(i128::from(ms))),
                None => Err("a time, as 90s, 20m or 2h, up to a day".into()),
            },
            Kind::Boolean => match value.is_boolean() {
                true => Ok(None),
                false => Err("true or false".into()),
            },
            Kind::Time => match value.as_str().is_some_and(time_of_day) {
                true => Ok(None),
                false => Err("a time of day as HH:MM, as \"20:00\"".into()),
            },
            Kind::Item => match value.is_string() || value.is_object() {
                true => Ok(None),
                false => Err("an item, as { source: files, path: Stories }".into()),
            },
            Kind::Items => match value.as_array() {
                Some(items)
                    if items
                        .iter()
                        .all(|item| item.is_string() || item.is_object()) =>
                {
                    Ok(None)
                }
                _ => Err("a list of items, as [ { source: files, path: Stories } ]".into()),
            },
            Kind::Types | Kind::Days => match value.as_array() {
                Some(list) if list.iter().all(Value::is_string) => Ok(None),
                _ if self == Kind::Types => Err("a list of item types, as [episode]".into()),
                _ => Err("a list of days, as [mon, tue]".into()),
            },
            Kind::Words => match value.as_object() {
                Some(words) if words.values().all(Value::is_string) => Ok(None),
                _ => Err("words by language, as { pl: \"Na dziś to już wszystko.\" }".into()),
            },
            Kind::Profile | Kind::Key => {
                match value
                    .as_str()
                    .is_some_and(|key| key.parse::<ConfigKey>().is_ok())
                {
                    true => Ok(None),
                    false => Err("a key, lower-case letters, digits and hyphens".into()),
                }
            }
        }
    }
}

/// What a parameter's `type` may say, for the configuration's JSON Schema.
#[cfg(feature = "schema")]
pub(super) fn parameter_types() -> impl Iterator<Item = &'static str> {
    Kind::names()
}

/// A parameter of a template, as it was read.
#[derive(Debug, Clone)]
struct Parameter {
    kind: Kind,
    default: Option<Value>,
    optional: bool,
    min: Option<(i128, Value)>,
    max: Option<(i128, Value)>,
}

impl Parameter {
    /// Whether `value` is one the parameter takes; if not, what it takes.
    fn check(&self, value: &Value) -> Result<(), String> {
        let measured = self.kind.measure(value)?;
        let Some(measured) = measured else {
            return Ok(());
        };
        let shown = |bound: &Value| match bound {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        match (&self.min, &self.max) {
            (Some((min, low)), Some((max, high))) if measured < *min || measured > *max => {
                Err(format!("from {} to {}", shown(low), shown(high)))
            }
            (Some((min, low)), None) if measured < *min => Err(format!("at least {}", shown(low))),
            (None, Some((max, high))) if measured > *max => Err(format!("at most {}", shown(high))),
            _ => Ok(()),
        }
    }
}

/// A template that was read whole: its parameters, and its rule with holes.
#[derive(Debug, Clone)]
struct Template {
    parameters: BTreeMap<String, Parameter>,
    rule: Map<String, Value>,
}

/// What [`expand`] did: the rules it made, each with its template, and what it found wrong.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Expanded {
    /// The rules made from a template, by their key, with the template's name.
    pub made: BTreeMap<String, String>,
    pub problems: Vec<Problem>,
}

/// Puts the rule a template makes in the place of every rule of `document` that names one, and checks every
/// template, used or not (D131). The values of a rule are checked against the template's parameters; a rule whose
/// template is missing or wrong, or whose values are, is left out, and the problems say why.
pub fn expand(document: &mut Map<String, Value>) -> Expanded {
    let mut problems = Vec::new();
    let mut from_templates = BTreeMap::new();
    let mut problem = |path: String, message: String| {
        problems.push(Problem { path, message });
    };
    let templates = match document.get(SECTION) {
        None | Some(Value::Null) => BTreeMap::new(),
        Some(Value::Object(written)) => (written.iter())
            .filter_map(|(name, template)| {
                let at = format!("{SECTION}.{name}");
                if let Err(error) = name.parse::<ConfigKey>() {
                    problem(at.clone(), format!("a template's name is a key: {error}"));
                }
                Some((name.clone(), read(&at, template, &mut problem)?))
            })
            .collect(),
        Some(_) => {
            problem(
                SECTION.into(),
                "the templates are a map of names to templates".into(),
            );
            BTreeMap::new()
        }
    };
    if let Some(Value::Object(rules)) = document.get_mut("rules") {
        made_from_templates(
            "rules",
            rules,
            &templates,
            &mut from_templates,
            &mut problem,
        );
    }
    // A mode's rules are made from templates as the household's are (D157).
    if let Some(Value::Object(modes)) = document.get_mut("modes") {
        for (mode, written) in modes.iter_mut() {
            if let Some(Value::Object(rules)) = written.get_mut("rules") {
                let at = format!("modes.{mode}.rules");
                made_from_templates(&at, rules, &templates, &mut from_templates, &mut problem);
            }
        }
    }
    problems.sort_by(|one, other| one.path.cmp(&other.path));
    Expanded {
        made: from_templates,
        problems,
    }
}

/// Puts the rule a template makes in the place of every rule of `rules`, written at `at`, that names one, and leaves
/// out one whose template or values are wrong; notes each rule made, by its key, with the template's name.
fn made_from_templates(
    at: &str,
    rules: &mut Map<String, Value>,
    templates: &BTreeMap<String, Template>,
    from_templates: &mut BTreeMap<String, String>,
    problem: &mut impl FnMut(String, String),
) {
    let mut gone = Vec::new();
    for (key, rule) in rules.iter_mut() {
        let Some(written) = rule.as_object() else {
            continue;
        };
        let Some(named) = written.get("template") else {
            if written.contains_key("with") {
                let message = "`with` gives the values of a template; this rule names none".into();
                problem(format!("{at}.{key}.with"), message);
                gone.push(key.clone());
            }
            continue;
        };
        let rule_at = format!("{at}.{key}");
        match make(&rule_at, key, written, named, templates, problem) {
            Some(made) => {
                let name = named.as_str().unwrap_or_default().to_string();
                from_templates.insert(key.clone(), name);
                *rule = Value::Object(made);
            }
            None => gone.push(key.clone()),
        }
    }
    for key in gone {
        rules.remove(&key);
    }
}

/// Reads the template written at `at`, or says what is wrong with it.
fn read(at: &str, written: &Value, problem: &mut impl FnMut(String, String)) -> Option<Template> {
    let Some(written) = written.as_object() else {
        problem(
            at.into(),
            "a template is a map with `parameters` and `rule`".into(),
        );
        return None;
    };
    let mut fine = true;
    for field in written.keys() {
        if !TEMPLATE_FIELDS.contains(&field.as_str()) {
            let expected = listed(&TEMPLATE_FIELDS, "or");
            let message = format!("unknown field `{field}`, expected {expected}");
            problem(format!("{at}.{field}"), message);
            fine = false;
        }
    }
    let mut parameters = BTreeMap::new();
    match written.get("parameters") {
        None | Some(Value::Null) => {}
        Some(Value::Object(written)) => {
            for (name, parameter) in written {
                let at = format!("{at}.parameters.{name}");
                if name == RULE_HOLE || name.parse::<Slug>().is_err() {
                    let message = format!(
                        "a parameter's name is lower-case letters, digits and hyphens, and not `{RULE_HOLE}`, \
                         which stands for the key of the rule"
                    );
                    problem(at.clone(), message);
                    fine = false;
                }
                match parameter_of(&at, parameter, problem) {
                    Some(parameter) => {
                        parameters.insert(name.clone(), parameter);
                    }
                    None => fine = false,
                }
            }
        }
        Some(_) => {
            problem(
                format!("{at}.parameters"),
                "the parameters are a map of names to parameters".into(),
            );
            fine = false;
        }
    }
    let rule = match written.get("rule") {
        Some(Value::Object(rule)) => rule.clone(),
        Some(_) => {
            problem(
                format!("{at}.rule"),
                "a template's rule is a map, as a rule is".into(),
            );
            return None;
        }
        None => {
            problem(at.into(), "a template has a `rule`".into());
            return None;
        }
    };
    for field in ["scope", "template", "with"] {
        if rule.contains_key(field) {
            let message = match field {
                "scope" => "the rule made from a template writes its own scope".to_string(),
                _ => "a template's rule is not made from a template itself".to_string(),
            };
            problem(format!("{at}.rule.{field}"), message);
            fine = false;
        }
    }
    let mut used = BTreeMap::new();
    holes(
        &Value::Object(rule.clone()),
        &format!("{at}.rule"),
        &mut used,
    );
    for (hole, place) in &used {
        if hole != RULE_HOLE && !parameters.contains_key(hole) {
            problem(
                place.clone(),
                format!("the template has no parameter `{hole}`"),
            );
            fine = false;
        }
    }
    // An optional parameter the rule does not use is left out of the template: a household's template that takes the
    // place of a built-in one need not use what a later release adds to it. A rule that gives it a value is told that
    // the template has no such parameter.
    parameters.retain(|name, parameter| used.contains_key(name) || !parameter.optional);
    for name in parameters.keys() {
        if !used.contains_key(name) {
            let message = "the template's rule does not use this parameter".into();
            problem(format!("{at}.parameters.{name}"), message);
            fine = false;
        }
    }
    fine.then_some(Template { parameters, rule })
}

/// Reads a parameter written at `at`, or says what is wrong with it.
fn parameter_of(
    at: &str,
    written: &Value,
    problem: &mut impl FnMut(String, String),
) -> Option<Parameter> {
    let Some(written) = written.as_object() else {
        problem(at.into(), "a parameter is a map with its `type`".into());
        return None;
    };
    let mut fine = true;
    for field in written.keys() {
        if !PARAMETER_FIELDS.contains(&field.as_str()) {
            let expected = listed(&PARAMETER_FIELDS, "or");
            let message = format!("unknown field `{field}`, expected {expected}");
            problem(format!("{at}.{field}"), message);
            fine = false;
        }
    }
    let names = || {
        let names: Vec<&str> = Kind::ALL.iter().map(|(name, _)| *name).collect();
        names.join(", ")
    };
    let kind = match written.get("type").and_then(Value::as_str).map(Kind::named) {
        Some(Some(kind)) => kind,
        _ => {
            problem(
                format!("{at}.type"),
                format!("a parameter's type is one of {}", names()),
            );
            return None;
        }
    };
    let optional = match written.get("optional") {
        None => false,
        Some(Value::Bool(optional)) => *optional,
        Some(_) => {
            problem(format!("{at}.optional"), "optional is true or false".into());
            fine = false;
            false
        }
    };
    let mut bound = |field: &str| -> Option<(i128, Value)> {
        let value = written.get(field)?;
        if !kind.ranged() {
            let message = format!("only a number and a duration have a `{field}`");
            problem(format!("{at}.{field}"), message);
            fine = false;
            return None;
        }
        match kind.measure(value) {
            Ok(Some(measured)) => Some((measured, value.clone())),
            Ok(None) => None,
            Err(expected) => {
                problem(format!("{at}.{field}"), format!("`{field}` is {expected}"));
                fine = false;
                None
            }
        }
    };
    let (min, max) = (bound("min"), bound("max"));
    if let (Some((min, _)), Some((max, _))) = (&min, &max)
        && min > max
    {
        problem(format!("{at}.max"), "max is less than min".into());
        fine = false;
    }
    let parameter = Parameter {
        kind,
        default: written.get("default").cloned(),
        optional,
        min,
        max,
    };
    if let Some(default) = &parameter.default {
        if optional {
            let message =
                "an optional parameter is left out when it is not given; it has no default".into();
            problem(format!("{at}.default"), message);
            fine = false;
        } else if let Err(expected) = parameter.check(default) {
            problem(
                format!("{at}.default"),
                format!("the default is not {expected}"),
            );
            fine = false;
        }
    }
    fine.then_some(parameter)
}

/// Fields as a problem names them: `` `a`, `b` or `c` `` with `last` as `or`.
fn listed(fields: &[&str], last: &str) -> String {
    let quoted: Vec<String> = fields.iter().map(|field| format!("`{field}`")).collect();
    match quoted.split_last() {
        Some((only, [])) => only.clone(),
        Some((final_one, rest)) => format!("{} {last} {final_one}", rest.join(", ")),
        None => String::new(),
    }
}

/// The holes of a value, each with the place of its first use.
fn holes(value: &Value, at: &str, found: &mut BTreeMap<String, String>) {
    match value {
        Value::String(text) => {
            if let Some(name) = hole(text) {
                found.entry(name.into()).or_insert_with(|| at.into());
            }
        }
        Value::Array(list) => {
            for (index, value) in list.iter().enumerate() {
                holes(value, &format!("{at}.{index}"), found);
            }
        }
        Value::Object(map) => {
            for (key, value) in map {
                holes(value, &format!("{at}.{key}"), found);
            }
        }
        _ => {}
    }
}

/// The parameter a text is a hole of: `$` and a name.
pub fn hole(text: &str) -> Option<&str> {
    text.strip_prefix('$').filter(|name| !name.is_empty())
}

/// The rule written at `at` with the key `key`, made from the template `named` with its values; or nothing, and
/// what is wrong.
fn make(
    at: &str,
    key: &str,
    written: &Map<String, Value>,
    named: &Value,
    templates: &BTreeMap<String, Template>,
    problem: &mut impl FnMut(String, String),
) -> Option<Map<String, Value>> {
    let mut fine = true;
    for field in written.keys() {
        if !MADE_RULE_FIELDS.contains(&field.as_str()) {
            let fields = listed(&MADE_RULE_FIELDS, "and");
            let message = format!(
                "a rule made from a template writes only {fields}; `{field}` belongs in the template"
            );
            problem(format!("{at}.{field}"), message);
            fine = false;
        }
    }
    let Some(template) = named.as_str().and_then(|name| templates.get(name)) else {
        let message = match named.as_str() {
            Some(name) => format!("there is no template '{name}' in `{SECTION}`, or it is wrong"),
            None => "a rule's template is the name of one".into(),
        };
        problem(format!("{at}.template"), message);
        return None;
    };
    let given = match written.get("with") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(given)) => given.clone(),
        Some(_) => {
            problem(
                format!("{at}.with"),
                "`with` is a map of the template's parameters to values".into(),
            );
            return None;
        }
    };
    for name in given.keys() {
        if !template.parameters.contains_key(name) {
            let names: Vec<&str> = template.parameters.keys().map(String::as_str).collect();
            let message = match names.is_empty() {
                true => format!("the template has no parameter `{name}`; it has none"),
                false => format!(
                    "the template has no parameter `{name}`; it has {}",
                    names.join(", ")
                ),
            };
            problem(format!("{at}.with.{name}"), message);
            fine = false;
        }
    }
    let mut values = BTreeMap::new();
    // The name of the rule's key, without the namespace of a pack, which a counter's name does not take.
    let name = key
        .parse::<ConfigKey>()
        .map_or(key.into(), |key| key.name().to_string());
    values.insert(String::from(RULE_HOLE), Some(Value::String(name)));
    for (name, parameter) in &template.parameters {
        let value = match (given.get(name), &parameter.default) {
            (Some(value), _) => match parameter.check(value) {
                Ok(()) => Some(value.clone()),
                Err(expected) => {
                    problem(
                        format!("{at}.with.{name}"),
                        format!("`{name}` is {expected}"),
                    );
                    fine = false;
                    continue;
                }
            },
            (None, Some(default)) => Some(default.clone()),
            (None, None) if parameter.optional => None,
            (None, None) => {
                problem(
                    format!("{at}.with"),
                    format!("the template needs a value of `{name}`"),
                );
                fine = false;
                continue;
            }
        };
        values.insert(name.clone(), value);
    }
    if !fine {
        return None;
    }
    let mut made = Map::new();
    if let Some(scope) = written.get("scope") {
        made.insert("scope".into(), scope.clone());
    }
    for (field, value) in &template.rule {
        if let Some(value) = fill(value, &values) {
            made.insert(field.clone(), value);
        }
    }
    Some(made)
}

/// A value with its holes filled; nothing for a hole of an optional parameter that was not given, which leaves out
/// the field or the entry of a list it stands for.
fn fill(value: &Value, values: &BTreeMap<String, Option<Value>>) -> Option<Value> {
    match value {
        Value::String(text) => match hole(text).and_then(|name| values.get(name)) {
            Some(value) => value.clone(),
            None => Some(value.clone()),
        },
        Value::Array(list) => Some(Value::Array(
            list.iter()
                .filter_map(|value| fill(value, values))
                .collect(),
        )),
        Value::Object(map) => Some(Value::Object(
            (map.iter())
                .filter_map(|(key, value)| Some((key.clone(), fill(value, values)?)))
                .collect(),
        )),
        _ => Some(value.clone()),
    }
}

/// A duration as a parameter writes it, in milliseconds: `90s`, `20m`, `2h`, up to a day. Milliseconds are left out,
/// since not every time of a rule takes them (`catch-up` does not).
fn duration_ms(written: &str) -> Option<u64> {
    let unit = written.chars().last()?;
    let factor = match unit {
        's' => 1000,
        'm' => 60_000,
        'h' => 3_600_000,
        _ => return None,
    };
    let digits = written.strip_suffix(unit)?;
    // Digits only: the number parser would also take a sign.
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits
        .parse::<u64>()
        .ok()?
        .checked_mul(factor)
        .filter(|ms| *ms <= LONGEST_MS)
}

/// Whether a text is a time of day as `HH:MM`.
fn time_of_day(written: &str) -> bool {
    super::minute(written).is_some()
}

/// A template's rule with a value in every hole, for checking what the template itself says.
#[derive(Debug, Clone, PartialEq)]
pub struct Sampled {
    /// The template's name.
    pub template: String,
    pub rule: Map<String, Value>,
    /// The holes the rule was made with, each where it was filled.
    pub holes: Vec<Hole>,
}

/// A hole of a template's rule, filled for [`sampled`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hole {
    /// Where in the rule, as the keys that lead there: `then.0.with.profile`.
    pub at: String,
    /// The parameter, or `rule` for the key of the rule made.
    pub parameter: String,
    /// What the hole was filled with.
    pub value: Value,
    /// Whether the value is the parameter's default, which the template gives, and not one made up for the check.
    pub default: bool,
    /// The parameter's type as written, as `number`; nothing for the key of the rule.
    pub kind: Option<&'static str>,
}

/// Every template of `document` that is read whole, made into a rule with a value in every hole: the parameter's
/// default, or else a made-up value of its kind. What such a rule refers to outside its holes is what the template
/// itself refers to, whoever makes a rule from it, and so is what a default refers to. A template that is wrong is
/// left out; [`expand`] says why.
#[must_use]
pub fn sampled(document: &Map<String, Value>) -> Vec<Sampled> {
    let Some(Value::Object(written)) = document.get(SECTION) else {
        return Vec::new();
    };
    let mut made = Vec::new();
    for (name, template) in written {
        let Some(template) = read("", template, &mut |_, _| {}) else {
            continue;
        };
        let mut values = BTreeMap::new();
        let key = Hole {
            at: String::new(),
            parameter: RULE_HOLE.into(),
            value: Value::String(name.clone()),
            default: false,
            kind: None,
        };
        values.insert(String::from(RULE_HOLE), key);
        for (parameter, read) in &template.parameters {
            let hole = Hole {
                at: String::new(),
                parameter: parameter.clone(),
                value: read.sample(),
                default: read.default.is_some(),
                kind: Some(read.kind.written()),
            };
            values.insert(parameter.clone(), hole);
        }
        let mut holes = Vec::new();
        let rule = (template.rule.iter())
            .map(|(field, value)| (field.clone(), filled(value, &values, field, &mut holes)))
            .collect();
        made.push(Sampled {
            template: name.clone(),
            rule,
            holes,
        });
    }
    made
}

/// A value with its holes filled with the values of `holes`, noting each where it was filled.
fn filled(value: &Value, holes: &BTreeMap<String, Hole>, at: &str, found: &mut Vec<Hole>) -> Value {
    match value {
        Value::String(text) => match hole(text).and_then(|name| holes.get(name)) {
            Some(hole) => {
                found.push(Hole {
                    at: at.into(),
                    ..hole.clone()
                });
                hole.value.clone()
            }
            None => value.clone(),
        },
        Value::Array(list) => Value::Array(
            (list.iter().enumerate())
                .map(|(index, value)| filled(value, holes, &format!("{at}.{index}"), found))
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            (map.iter())
                .map(|(key, value)| {
                    (
                        key.clone(),
                        filled(value, holes, &format!("{at}.{key}"), found),
                    )
                })
                .collect(),
        ),
        _ => value.clone(),
    }
}

impl Parameter {
    /// A value the parameter takes: its default, or else one of its kind within its range.
    fn sample(&self) -> Value {
        if let Some(default) = &self.default {
            return default.clone();
        }
        let bound = (self.min.as_ref())
            .or(self.max.as_ref())
            .map(|(_, written)| written.clone());
        let text = |text: &str| Value::String(text.into());
        match self.kind {
            Kind::Number => bound.unwrap_or(Value::from(0)),
            Kind::Duration => bound.unwrap_or_else(|| text("1m")),
            Kind::Boolean => Value::Bool(false),
            Kind::Time => text("00:00"),
            Kind::Item => text(SAMPLE_ITEM),
            Kind::Items => Value::Array(alloc::vec![text(SAMPLE_ITEM)]),
            Kind::Types => Value::Array(alloc::vec![text("episode")]),
            Kind::Days => Value::Array(alloc::vec![text("mon")]),
            Kind::Profile => text("profile"),
            Kind::Key => text("key"),
            Kind::Words => Value::Object(Map::from_iter([("en".into(), text("…"))])),
        }
    }
}

/// An item's identifier, for a sample of a parameter that takes an item.
const SAMPLE_ITEM: &str = "itm_00000000000000000000000000";

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn document(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            _ => unreachable!(),
        }
    }

    #[test]
    fn a_rule_is_made_from_its_template_with_defaults_and_without_optional_values() {
        let mut written = document(json!({
            "rule-templates": {
                "limit": {
                    "parameters": {
                        "limit": { "type": "number", "min": 0, "max": 50 },
                        "items": { "type": "items", "optional": true },
                        "grace": { "type": "duration", "default": "60s" },
                    },
                    "rule": {
                        "counter": { "name": "$rule", "window": "day", "counts": { "items": "$items" } },
                        "grace": "$grace",
                        "if": { "counter": "$rule", "at-least": "$limit" },
                        "then": [ { "restrict": { "play": "deny", "items": "$items" } } ],
                    },
                },
            },
            "rules": {
                "mia": { "scope": { "profile": "mia" }, "template": "limit", "with": { "limit": 3 } },
            },
        }));
        let expanded = expand(&mut written);
        assert_eq!(expanded.problems, []);
        assert_eq!(expanded.made.get("mia").map(String::as_str), Some("limit"));
        assert_eq!(
            written["rules"]["mia"],
            json!({
                "scope": { "profile": "mia" },
                "counter": { "name": "mia", "window": "day", "counts": {} },
                "grace": "60s",
                "if": { "counter": "mia", "at-least": 3 },
                "then": [ { "restrict": { "play": "deny" } } ],
            })
        );
    }

    #[test]
    fn wrong_values_and_wrong_templates_are_said_and_their_rules_left_out() {
        let mut written = document(json!({
            "rule-templates": {
                "ceiling": {
                    "parameters": { "percent": { "type": "number", "min": 0, "max": 100 } },
                    "rule": { "then": [ { "restrict": { "volume.max": "$percent" } } ] },
                },
                "broken": {
                    "parameters": { "unused": { "type": "time" } },
                    "rule": { "scope": "household", "then": [ { "restrict": { "volume.max": "$missing" } } ] },
                },
            },
            "rules": {
                "loud": { "scope": "household", "template": "ceiling", "with": { "percent": 120 } },
                "none": { "scope": "household", "template": "ceiling" },
                "odd": { "scope": "household", "template": "ceiling", "with": { "percent": 10, "x": 1 } },
                "extra": { "scope": "household", "template": "ceiling", "with": { "percent": 10 }, "if": {} },
                "missing": { "scope": "household", "template": "nowhere" },
                "uses-broken": { "scope": "household", "template": "broken" },
                "plain": { "scope": "household", "with": { "percent": 10 }, "then": [] },
                "fine": { "scope": "household", "template": "ceiling", "with": { "percent": 30 } },
            },
        }));
        let expanded = expand(&mut written);
        let said: Vec<(&str, &str)> = (expanded.problems.iter())
            .map(|problem| (problem.path.as_str(), problem.message.as_str()))
            .collect();
        assert_eq!(
            said,
            [
                (
                    "rule-templates.broken.parameters.unused",
                    "the template's rule does not use this parameter"
                ),
                (
                    "rule-templates.broken.rule.scope",
                    "the rule made from a template writes its own scope"
                ),
                (
                    "rule-templates.broken.rule.then.0.restrict.volume.max",
                    "the template has no parameter `missing`"
                ),
                (
                    "rules.extra.if",
                    "a rule made from a template writes only `template`, `with` and `scope`; `if` belongs in the \
                     template"
                ),
                ("rules.loud.with.percent", "`percent` is from 0 to 100"),
                (
                    "rules.missing.template",
                    "there is no template 'nowhere' in `rule-templates`, or it is wrong"
                ),
                ("rules.none.with", "the template needs a value of `percent`"),
                (
                    "rules.odd.with.x",
                    "the template has no parameter `x`; it has percent"
                ),
                (
                    "rules.plain.with",
                    "`with` gives the values of a template; this rule names none"
                ),
                (
                    "rules.uses-broken.template",
                    "there is no template 'broken' in `rule-templates`, or it is wrong"
                ),
            ]
        );
        let left: Vec<&String> = written["rules"].as_object().unwrap().keys().collect();
        assert_eq!(left, ["fine"]);
    }

    #[test]
    fn the_hole_of_the_rule_is_the_name_of_its_key() {
        let mut written = document(json!({
            "rule-templates": {
                "own": { "rule": { "counter": { "name": "$rule" } } },
            },
            "rules": { "kids/stories": { "scope": "household", "template": "own" } },
        }));
        assert_eq!(expand(&mut written).problems, []);
        assert_eq!(
            written["rules"]["kids/stories"]["counter"]["name"],
            json!("stories")
        );
    }

    #[test]
    fn parameters_are_checked_by_their_kind() {
        let parameter = |kind| Parameter {
            kind,
            default: None,
            optional: false,
            min: None,
            max: None,
        };
        assert!(parameter(Kind::Duration).check(&json!("20m")).is_ok());
        assert!(parameter(Kind::Duration).check(&json!("500ms")).is_err());
        assert!(parameter(Kind::Duration).check(&json!("25h")).is_err());
        assert!(parameter(Kind::Duration).check(&json!("-5s")).is_err());
        assert!(parameter(Kind::Time).check(&json!("07:30")).is_ok());
        assert!(parameter(Kind::Time).check(&json!("7:30")).is_err());
        assert!(parameter(Kind::Boolean).check(&json!("yes")).is_err());
        assert!(parameter(Kind::Profile).check(&json!("Mia")).is_err());
        assert!(
            parameter(Kind::Items)
                .check(&json!([{ "source": "files", "path": "x" }]))
                .is_ok()
        );
        assert!(parameter(Kind::Types).check(&json!(["episode"])).is_ok());
        let ranged = Parameter {
            min: Some((0, json!("0s"))),
            max: Some((600_000, json!("600s"))),
            ..parameter(Kind::Duration)
        };
        assert_eq!(ranged.check(&json!("11m")), Err("from 0s to 600s".into()));
        assert!(ranged.check(&json!("10m")).is_ok());
    }
}
