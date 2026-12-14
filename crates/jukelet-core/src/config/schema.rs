//! The JSON Schema of a configuration document (F-CFG-2, ADR 0005).
//!
//! It is derived from the types a document is read into, so that what the schema allows and what the program reads
//! cannot drift apart: a section, a field or a word that the types know is in the schema, and one they refuse is not.
//! It describes the shape of the **effective** document, the merge of the layers, as it is before the rules made from
//! templates take the place of the rules that name them. The texts that [`super::validate`] reads with a grammar,
//! times, periods and anchors, have the grammar's pattern, which sits beside its reader, and the numbers it holds to a
//! range have the range, from the constants it checks with; several fields that the node gives a value when a
//! document leaves them out, as `oops-within`, have that value as their default. Tests of the host feed the same
//! values to the node and to the schema. What
//! `validate` checks beyond that (references between entities, how long a time may be, a value that depends on
//! another, a field that needs another) is not in it, and neither are the values of behaviours and the settings of
//! plugins, which the node knows only when it runs.
//! `schemas/config.json` at the root of the repository is this function's output, and a test keeps it in step.
//!
//! [`layer_schema`] is made from it for one document of a layer, which may say part of an entity or remove one, and
//! [`pack_schema`] for a content pack's documents; [`pack_manifest_schema`] is that of a pack's manifest. Each is in
//! `schemas/` too.

mod layer;
mod pack;

pub use layer::layer_schema;
pub use pack::{pack_manifest_schema, pack_schema};

use super::templates::parameter_types;
use super::{
    AttachedScreenDocument, BindingDocument, Document, OneActionDocument, OverriddenScreenDocument,
};
use super::{
    HistorySettings, RuleDocument, ScopeDocument, StepDocument, TemplateChoice, period_text,
};
use crate::gesture;
use alloc::borrow::Cow;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, Slug};
use schemars::generate::SchemaSettings;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde_json::{Map, Value};

/// The title of the schema.
const TITLE: &str = "Jukelet configuration document";

/// What the schema says of itself: what it describes, and what the node checks that it does not. An editor or a
/// program that reads only the schema learns it here.
const DESCRIPTION: &str = "A configuration document of a Jukelet node: the merge of the household's layers, as the \
    node reads it. A file of one layer that overrides part of an entity, or removes one with `$remove`, need not \
    follow it.\n\nThe schema describes the document as YAML 1.2 reads it, as the node does. A reader of YAML 1.1 takes \
    a time of day such as `20:00` written without quotes for the number 1200, so an editor that checks with one \
    refuses it: write times of day in quotes, as `\"20:00\"`.\n\nThe node checks more than this schema says: how long \
    a time or a period written as text may be, which its pattern here does not bound; values that depend on another, \
    as a dimmed brightness below the station's or a limit that only some smart collections take; how many steps a list \
    or a scene has, and that some lists are not empty; references between entities (a screen, a profile or a source \
    named elsewhere); a rule made from a template against the template; and that what must say exactly one of several \
    fields, such as a trigger, a condition or a restriction, says one. A whole number written with a fraction, as \
    `50.0`, is refused too. The settings of plugins and the values of behaviours are free-form here: the plugins and \
    the behaviours say what they take.";

/// The JSON Schema, draft 2020-12, of a configuration document of the schema version this program reads
/// ([`super::SCHEMA`]).
#[must_use]
pub fn schema() -> Value {
    let generator = SchemaSettings::draft2020_12().into_generator();
    let mut schema = generator.into_root_schema_for::<Document>();
    schema.insert("title".into(), TITLE.into());
    schema.insert("description".into(), DESCRIPTION.into());
    let mut schema = schema.to_value();
    without_null_defaults(&mut schema);
    schema
}

/// Takes `"default": null` out of every schema in `value`. A field that may be left out has it from its type, and it
/// says no more than leaving the field out does; an editor would offer to write `null`.
fn without_null_defaults(value: &mut Value) {
    match value {
        Value::Object(map) => {
            if map.get("default") == Some(&Value::Null) {
                map.remove("default");
            }
            map.values_mut().for_each(without_null_defaults);
        }
        Value::Array(values) => values.iter_mut().for_each(without_null_defaults),
        _ => {}
    }
}

/// The time after a press within which "oops" undoes it, without `oops-within`, as a document writes it.
pub(super) fn oops_within() -> String {
    span_text(gesture::OOPS_MS / 1000)
}

/// How long a key is held before its press is a long one, without `long-press-after`, as a document writes it.
pub(super) fn long_press_after() -> String {
    short_time_text(gesture::LONG_PRESS_MS)
}

/// How soon a second press makes a double press, without `double-press-within`, as a document writes it.
pub(super) fn double_press_within() -> String {
    short_time_text(gesture::DOUBLE_PRESS_MS)
}

/// How long detail is kept without `retention.detail`, as a document writes it.
pub(super) fn retention_detail() -> String {
    (HistorySettings::default().detail).map_or_else(|| "none".into(), period_text)
}

/// How long totals are kept without `retention.totals`, as a document writes it.
pub(super) fn retention_totals() -> String {
    period_text(HistorySettings::default().totals)
}

/// A time span in seconds as a document writes it, in the largest unit that holds it whole: `5m` for 300.
fn span_text(seconds: u32) -> String {
    match seconds {
        0 => "0s".into(),
        _ if seconds.is_multiple_of(3600) => format!("{}h", seconds / 3600),
        _ if seconds.is_multiple_of(60) => format!("{}m", seconds / 60),
        _ => format!("{seconds}s"),
    }
}

/// A short time in milliseconds as a document writes it: `1s` for 1000, `600ms` for 600.
fn short_time_text(ms: u32) -> String {
    match ms {
        0 => "0ms".into(),
        _ if ms.is_multiple_of(1000) => format!("{}s", ms / 1000),
        _ => format!("{ms}ms"),
    }
}

impl JsonSchema for BindingDocument {
    fn schema_name() -> Cow<'static, str> {
        "BindingDocument".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let one = generator.subschema_for::<OneActionDocument>();
        let steps = generator.subschema_for::<Vec<StepDocument>>();
        json_schema!({
            "description": "What a key does: one action, as `{ action: volume.step, with: { by: 5 } }`, or a list \
                            of steps, as `[{ do: volume.set, with: { percent: 20 } }, { do: tile.default }]`.",
            "anyOf": [one, steps],
        })
    }
}

impl JsonSchema for TemplateChoice {
    fn schema_name() -> Cow<'static, str> {
        "TemplateChoice".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let key = generator.subschema_for::<ConfigKey>();
        json_schema!({
            "description": "The key of a layout template, or `false` for none at all.",
            "anyOf": [key, { "const": false }],
        })
    }
}

impl JsonSchema for AttachedScreenDocument {
    fn schema_name() -> Cow<'static, str> {
        "AttachedScreenDocument".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let key = generator.subschema_for::<ConfigKey>();
        let overridden = generator.subschema_for::<OverriddenScreenDocument>();
        json_schema!({
            "description": "A screen of the profile: the screen's key, or `{ screen, hidden-placements }` with the \
                            keys of the screen's placements the profile does without.",
            "anyOf": [key, overridden],
        })
    }
}

/// A rule as a document writes it: the rule itself, or a rule made from a template. The model never reads the second:
/// the rules templates make take their place before it reads the document.
pub(super) struct WrittenRule;

impl JsonSchema for WrittenRule {
    fn schema_name() -> Cow<'static, str> {
        "WrittenRule".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let rule = generator.subschema_for::<RuleDocument>();
        let made = generator.subschema_for::<TemplatedRule>();
        json_schema!({ "anyOf": [rule, made] })
    }
}

/// A rule made from a template of `rule-templates`: the template, the values of its parameters and the rule's own
/// scope. Everything else the rule says is the template's.
// The shape `templates::expand` reads; only the schema uses this type. A test holds its fields to
// `templates::MADE_RULE_FIELDS`.
#[derive(JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[allow(dead_code, reason = "a shape for the schema, never made")]
struct TemplatedRule {
    /// `household`, or one of `{ profile: … }`, `{ station: … }` and `{ output: <output>/<device> }`.
    scope: ScopeDocument,
    /// The name of the template, a key of `rule-templates`.
    template: ConfigKey,
    /// The values of the template's parameters, by their names; none without it, or with nothing under it.
    #[serde(default)]
    with: Option<Map<String, Value>>,
}

/// A rule template: a rule with holes, and the parameters whose values fill them. A hole is a whole value of the rule
/// that is `$` and a parameter's name, or `$rule`, the key of the rule made from the template.
// The shape `templates::expand` reads; only the schema uses this type. A test holds its fields to
// `templates::TEMPLATE_FIELDS`.
#[derive(JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[allow(dead_code, reason = "a shape for the schema, never made")]
pub(super) struct RuleTemplate {
    /// The parameters, by their names, which are not `rule`; none without it, or with nothing under it.
    #[serde(default)]
    parameters: Option<BTreeMap<Slug, TemplateParameter>>,
    /// A rule as `rules` writes one, without `scope`, whose values may be holes.
    rule: Map<String, Value>,
}

/// A parameter of a rule template.
// The shape `templates::expand` reads; only the schema uses this type. A test holds its fields to
// `templates::PARAMETER_FIELDS`.
#[derive(JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[allow(dead_code, reason = "a shape for the schema, never made")]
struct TemplateParameter {
    /// What the parameter takes.
    #[serde(rename = "type")]
    kind: ParameterType,
    /// The value a rule that gives none fills the holes with, of the kind `type` says.
    #[serde(default)]
    #[schemars(with = "Given")]
    default: Option<Given>,
    /// Whether a rule may leave the parameter out: a field or an entry of a list that is its hole is then left out of
    /// the rule made. An optional parameter has no default.
    #[serde(default)]
    optional: bool,
    /// For a number and a duration: the least value a rule may give, a whole number or a time as `90s`.
    #[serde(default)]
    #[schemars(with = "Bound")]
    min: Option<Bound>,
    /// For a number and a duration: the greatest value a rule may give, a whole number or a time as `90s`.
    #[serde(default)]
    #[schemars(with = "Bound")]
    max: Option<Bound>,
}

/// A value of a parameter, of the kind its `type` says: any value but null, which no kind takes.
struct Given;

impl JsonSchema for Given {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "Given".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "not": { "type": "null" } })
    }
}

/// A bound of a parameter: a whole number for a number, a time as text for a duration.
struct Bound;

impl JsonSchema for Bound {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "Bound".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": ["integer", "string"] })
    }
}

/// What a parameter of a rule template takes, as its `type` says.
struct ParameterType;

impl JsonSchema for ParameterType {
    fn schema_name() -> Cow<'static, str> {
        "ParameterType".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        let names: Vec<&str> = parameter_types().collect();
        json_schema!({
            "description": "What the parameter takes: `number`, a whole number; `duration`, a time as `90s`, `20m` or \
                            `2h`; `time`, a time of day as `HH:MM`; an item, a list of items, item types or days; a \
                            profile's key, another key, or words by language.",
            "type": "string",
            "enum": names,
        })
    }
}
