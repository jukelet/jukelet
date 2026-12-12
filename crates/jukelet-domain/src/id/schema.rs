//! The JSON Schema of the identifiers that configuration documents write (F-CFG-2): a text that matches the
//! identifier's pattern. The patterns say what the parsers of [`Slug`], [`ConfigKey`] and [`ItemId`] accept, in the
//! form a JSON Schema validator reads.

use super::{ConfigKey, ItemId, Slug};
use alloc::borrow::Cow;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};

/// What a [`Slug`] is: a letter or a digit, then letters, digits and hyphens, all ASCII and lower case.
pub const SLUG_PATTERN: &str = "^[a-z0-9][a-z0-9-]*$";

/// What a [`ConfigKey`] is: a slug, or the slug of a pack's namespace, `/` and a slug.
pub const CONFIG_KEY_PATTERN: &str = "^([a-z0-9][a-z0-9-]*/)?[a-z0-9][a-z0-9-]*$";

/// What an [`ItemId`] is: `itm_` and 26 lower-case digits of Crockford's base 32 (no `i`, `l`, `o` or `u`), of
/// which the first is at most 7, as the digits hold 128 bits.
pub const ITEM_ID_PATTERN: &str = "^itm_[0-7][0-9a-hjkmnp-tv-z]{25}$";

impl JsonSchema for Slug {
    fn schema_name() -> Cow<'static, str> {
        "Slug".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "pattern": SLUG_PATTERN,
            "description": "One lower-case word: letters a to z, digits and hyphens, starting with a letter or a \
                            digit, as `spotify` or `classic-tales`.",
        })
    }
}

impl JsonSchema for ConfigKey {
    fn schema_name() -> Cow<'static, str> {
        "ConfigKey".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "pattern": CONFIG_KEY_PATTERN,
            "description": "The key of an entity of the configuration: one lower-case word of letters a to z, \
                            digits and hyphens, as `stories`; an entity of a pack is written with the pack's \
                            namespace in front, as `classic-tales/stories`. A key never changes; the name people \
                            see is written beside it.",
        })
    }
}

impl JsonSchema for ItemId {
    fn schema_name() -> Cow<'static, str> {
        "ItemId".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "pattern": ITEM_ID_PATTERN,
            "description": "The identifier of an item: `itm_` and 26 characters. Every node derives the same \
                            identifier from where a source has the item.",
        })
    }
}
