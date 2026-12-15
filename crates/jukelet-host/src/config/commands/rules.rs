//! `rule.*`: a rule made from a built-in rule template, the household's or a mode's, made into the edits of
//! `config.change` as the rule is written, `{ scope, template, with }` (ADR 0009, D131).

use super::{Compiled, Context, Written, free_key, refused, remove, replacing, set, under};
use jukelet_api::error::Error;
use jukelet_api::rule::{AddRule, RemoveRule, RuleScope, RuleTemplate, UpdateRule};
use jukelet_domain::id::ConfigKey;
use serde_json::{Map, Value, json};

/// The keys that lead to the rules a command is about: the household's, or a mode's own.
fn rules_at(written: &Written, mode: Option<&ConfigKey>) -> Result<Vec<String>, Error> {
    match mode {
        None => Ok(vec!["rules".into()]),
        Some(mode) => {
            let mode = mode.to_string();
            (written.get("modes").and_then(|modes| modes.get(&mode)))
                .ok_or_else(|| refused("no-such-mode", format!("there is no mode '{mode}'")))?;
            Ok(vec!["modes".into(), mode, "rules".into()])
        }
    }
}

fn keys(path: &[String]) -> Vec<&str> {
    path.iter().map(String::as_str).collect()
}

/// What `path` leads to in `written`.
fn found<'a>(written: &'a Written, path: &[String]) -> Option<&'a Value> {
    let (first, rest) = path.split_first()?;
    (rest.iter()).try_fold(written.get(first)?, |value, key| value.get(key))
}

/// How a refusal names a rule: "the rule 'r'", or "the rule 'r' of the mode 'm'".
fn said(rule: &str, mode: Option<&ConfigKey>) -> String {
    match mode {
        Some(mode) => format!("the rule '{rule}' of the mode '{mode}'"),
        None => format!("the rule '{rule}'"),
    }
}

/// A rule of the household or of a mode made from one of the built-in templates, as written: refused where there is
/// none, and where it is written by hand or made from another template, which only a person changes.
fn templated<'a>(
    written: &'a Written,
    at: &[String],
    rule: &str,
    mode: Option<&ConfigKey>,
) -> Result<&'a Map<String, Value>, Error> {
    let mut path = at.to_vec();
    path.push(rule.to_owned());
    let found = (found(written, &path).and_then(Value::as_object))
        .ok_or_else(|| refused("no-such-rule", format!("there is no {}", said(rule, mode))))?;
    let template = found.get("template").and_then(Value::as_str);
    if !(RuleTemplate::ALL.iter()).any(|built_in| Some(built_in.name()) == template) {
        return Err(refused(
            "not-from-a-template",
            format!(
                "{} is not made from a built-in rule template; a person changes it, signed in",
                said(rule, mode)
            ),
        ));
    }
    Ok(found)
}

fn scope_value(scope: &RuleScope) -> Value {
    serde_json::to_value(scope).unwrap_or(Value::Null)
}

/// `rule.add`.
pub fn add_rule(_: &Written, command: &AddRule, context: &Context) -> Result<Compiled, Error> {
    // A rule made from a template is read as written, before the template makes it.
    let written = context.as_written;
    let at = rules_at(written, command.mode.as_ref())?;
    let template = command.template.name();
    // The template is the household's to keep: one the household took away is not there to make a rule from.
    if found(written, &["rule-templates".into(), template.into()]).is_none() {
        return Err(refused(
            "no-such-template",
            format!("there is no rule template '{template}'"),
        ));
    }
    let entry = |key: &str| {
        let mut path = at.clone();
        path.push(key.to_owned());
        path
    };
    let here = |key: &str| found(written, &entry(key)).is_some();
    let below = |key: &str| under(context.below, &keys(&entry(key))).is_some();
    let key = match &command.rule {
        Some(key) if here(&key.to_string()) || below(&key.to_string()) => {
            return Err(refused(
                "key-taken",
                format!(
                    "{} is there already, or kept by a pack or the defaults; give the new rule another key",
                    said(&key.to_string(), command.mode.as_ref())
                ),
            ));
        }
        Some(key) => key.to_string(),
        None => free_key(Some(template), "rule", |key| here(key) || below(key)),
    };
    let mut value = Map::new();
    value.insert("scope".into(), scope_value(&command.scope));
    value.insert("template".into(), json!(template));
    if !command.with.is_empty() {
        value.insert("with".into(), Value::Object(command.with.clone()));
    }
    Ok(Compiled {
        edits: vec![set(&keys(&entry(&key)), Value::Object(value))],
        key,
        ..Compiled::default()
    })
}

/// `rule.update`.
pub fn update_rule(
    _: &Written,
    command: &UpdateRule,
    context: &Context,
) -> Result<Compiled, Error> {
    // A rule made from a template is read as written, before the template makes it.
    let written = context.as_written;
    let at = rules_at(written, command.mode.as_ref())?;
    let key = command.rule.to_string();
    let found = templated(written, &at, &key, command.mode.as_ref())?;
    if let Some(name) = command
        .unset
        .iter()
        .find(|name| command.with.contains_key(*name))
    {
        return Err(refused(
            "malformed",
            format!("the value of '{name}' is either given or unset, not both"),
        ));
    }
    let mut path = at.clone();
    path.push(key.clone());
    let to = |more: &[&str]| -> Vec<String> {
        let mut to = path.clone();
        to.extend(more.iter().map(|key| (*key).to_owned()));
        to
    };
    let mut edits = Vec::new();
    if let Some(scope) = &command.scope {
        // A scope is one member: what the rule's scope named before goes, as what a pack or the defaults said.
        let mut value = scope_value(scope);
        if let (Some(Value::Object(before)), Value::Object(new)) = (found.get("scope"), &mut value)
        {
            for member in before.keys() {
                if !new.contains_key(member) {
                    new.insert(
                        member.clone(),
                        json!({ jukelet_core::config::layers::REMOVE: true }),
                    );
                }
            }
        }
        let below = under(context.below, &keys(&to(&["scope"])));
        edits.push(set(&keys(&to(&["scope"])), replacing(below, value)));
    }
    for (name, value) in &command.with {
        edits.push(set(&keys(&to(&["with", name])), value.clone()));
    }
    let values = found.get("with").and_then(Value::as_object);
    for name in &command.unset {
        if values.is_some_and(|values| values.contains_key(name)) {
            edits.push(remove(&keys(&to(&["with", name]))));
        }
    }
    Ok(Compiled {
        key,
        edits,
        ..Compiled::default()
    })
}

/// The rule other than `except` of the household or of a mode that counts with the counter named `counter` (a member
/// `counter` whose value is the name, as a condition `{ counter: <name> }` is written), said as a refusal says it.
/// `written` is the configuration as the core reads it, the rules templates make in place.
fn counting(written: &Written, counter: &str, except: &[String]) -> Option<String> {
    fn names(value: &Value, counter: &str) -> bool {
        match value {
            Value::Object(map) => map.iter().any(|(member, inner)| {
                (member == "counter" && inner.as_str() == Some(counter)) || names(inner, counter)
            }),
            Value::Array(values) => values.iter().any(|inner| names(inner, counter)),
            _ => false,
        }
    }
    let of = |rules: Option<&Value>, at: Vec<String>, mode: Option<&str>| -> Option<String> {
        (rules.and_then(Value::as_object).into_iter().flatten()).find_map(|(rule, value)| {
            let mut path = at.clone();
            path.push(rule.clone());
            (path != except && names(value, counter)).then(|| match mode {
                Some(mode) => format!("the rule '{rule}' of the mode '{mode}'"),
                None => format!("the rule '{rule}'"),
            })
        })
    };
    if let Some(rule) = of(written.get("rules"), vec!["rules".into()], None) {
        return Some(rule);
    }
    let modes = written.get("modes").and_then(Value::as_object);
    (modes.into_iter().flatten()).find_map(|(mode, value)| {
        let at = vec!["modes".into(), mode.clone(), "rules".into()];
        of(value.get("rules"), at, Some(mode))
    })
}

/// `rule.remove`: refused with `rule-in-use` while another rule counts with its counter.
pub fn remove_rule(
    merged: &Written,
    command: &RemoveRule,
    context: &Context,
) -> Result<Compiled, Error> {
    // A rule made from a template is read as written, before the template makes it.
    let written = context.as_written;
    let at = rules_at(written, command.mode.as_ref())?;
    let key = command.rule.to_string();
    templated(written, &at, &key, command.mode.as_ref())?;
    let mut path = at.clone();
    path.push(key.clone());
    // A condition names a counter by its name, which only a rule of the household's keeps (a mode's reads the
    // household's): the rule is in use where another counts with the counter it keeps, as the core reads the rule,
    // the template's made in place. A mode's rule, or one that keeps no counter, is counted with by none.
    let kept = match command.mode {
        Some(_) => None,
        None => found(merged, &path)
            .and_then(|rule| rule.get("counter"))
            .and_then(|counter| counter.get("name"))
            .and_then(Value::as_str),
    };
    if let Some(other) = kept.and_then(|counter| counting(merged, counter, &path)) {
        return Err(refused(
            "rule-in-use",
            format!(
                "{} cannot be removed: {other} counts with its counter",
                said(&key, command.mode.as_ref())
            ),
        ));
    }
    Ok(Compiled {
        edits: vec![remove(&keys(&path))],
        key,
        ..Compiled::default()
    })
}
