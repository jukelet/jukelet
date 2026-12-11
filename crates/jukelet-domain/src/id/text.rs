//! Identifiers are written as text wherever they are stored or sent: in configuration documents, in state and
//! in the application API. Reading one checks it, so an invalid identifier never enters the program.

use super::{ConfigKey, ItemId, NodeId, RecordId, Slug};
use crate::screen::ScreenId;
use alloc::string::String;
use core::fmt::Display;
use core::str::FromStr;
use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

macro_rules! as_text {
    ($($identifier:ty),*) => {$(
        impl Serialize for $identifier {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }

        impl<'de> Deserialize<'de> for $identifier {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                parse(&String::deserialize(deserializer)?)
            }
        }
    )*};
}

as_text!(Slug, ConfigKey, ItemId, ScreenId, NodeId, RecordId);

fn parse<T, E>(text: &str) -> Result<T, E>
where
    T: FromStr,
    T::Err: Display,
    E: Error,
{
    text.parse()
        .map_err(|reason| E::custom(format_args!("'{text}': {reason}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    #[test]
    fn identifiers_are_json_strings() {
        let key: ConfigKey = "classic-tales/stories".parse().unwrap();
        assert_eq!(
            serde_json::to_string(&key).unwrap(),
            r#""classic-tales/stories""#
        );
        assert_eq!(
            serde_json::from_str::<ConfigKey>(r#""classic-tales/stories""#).unwrap(),
            key
        );

        // A library screen is written as its key, so the API's form of a screen did not change with `ScreenId`.
        let screen = ScreenId::Library(key.clone());
        assert_eq!(
            serde_json::to_string(&screen).unwrap(),
            r#""classic-tales/stories""#
        );
        assert_eq!(
            serde_json::from_str::<ScreenId>(r#""classic-tales/stories""#).unwrap(),
            screen
        );

        // The screens the core makes of profiles and of trees start with `@`, which no key has.
        for (screen, written) in [
            (ScreenId::Profiles, r#""@profiles""#),
            (ScreenId::Pin("mia".parse().unwrap()), r#""@pin/mia""#),
            (
                ScreenId::Pin("family/parent".parse().unwrap()),
                r#""@pin/family/parent""#,
            ),
            (
                ScreenId::Tree("music/Stories/Strażak Sam".parse().unwrap()),
                r#""@tree/music/Stories/Strażak Sam""#,
            ),
            (ScreenId::Tree("radio".parse().unwrap()), r#""@tree/radio""#),
            (
                ScreenId::Menu("itm_1g8khkdfs4dpbefgsrdd0w0f97".parse().unwrap()),
                r#""@menu/itm_1g8khkdfs4dpbefgsrdd0w0f97""#,
            ),
            (
                ScreenId::PinTo("itm_1g8khkdfs4dpbefgsrdd0w0f97".parse().unwrap()),
                r#""@pin-to/itm_1g8khkdfs4dpbefgsrdd0w0f97""#,
            ),
            (ScreenId::Notice, r#""@notice""#),
        ] {
            assert_eq!(serde_json::to_string(&screen).unwrap(), written);
            assert_eq!(serde_json::from_str::<ScreenId>(written).unwrap(), screen);
        }
        assert!(serde_json::from_str::<ScreenId>(r#""@pin/""#).is_err());
        assert!(serde_json::from_str::<ScreenId>(r#""@other""#).is_err());

        let node = NodeId::new(42);
        assert_eq!(
            serde_json::to_string(&node).unwrap(),
            r#""nod_000000000001a""#
        );
        assert_eq!(
            serde_json::from_str::<NodeId>(r#""nod_000000000001a""#).unwrap(),
            node
        );
        let record = RecordId::new(crate::id::RecordKind::Audit, 1, 2, node);
        let json = serde_json::to_string(&record).unwrap();
        assert_eq!(json, alloc::format!("\"{record}\""));
        assert!(json.starts_with(r#""aud_"#));
        assert_eq!(serde_json::from_str::<RecordId>(&json).unwrap(), record);

        let item = ItemId::derive(&"radio".parse().unwrap(), "trojka");
        let json = serde_json::to_string(&item).unwrap();
        assert_eq!(json, alloc::format!("\"{item}\""));
        assert_eq!(serde_json::from_str::<ItemId>(&json).unwrap(), item);

        assert_eq!(
            serde_json::from_str::<Slug>(r#""spotify""#)
                .unwrap()
                .as_str(),
            "spotify"
        );
    }

    #[test]
    fn an_invalid_identifier_is_refused_with_the_reason() {
        let error = serde_json::from_str::<ConfigKey>(r#""Stories for children""#)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("'Stories for children'") && error.contains("a-z"),
            "{error}"
        );
        let error = serde_json::from_str::<ItemId>(r#""itm_123""#)
            .unwrap_err()
            .to_string();
        assert!(error.contains("26 characters"), "{error}");
        assert!(
            serde_json::from_str::<Slug>("42").is_err(),
            "a number is not an identifier"
        );
    }
}
