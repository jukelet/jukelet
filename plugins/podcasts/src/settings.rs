//! The settings of an instance of the source, as the configuration writes them, and their JSON Schema.

use crate::{EVERY, Feed, interval};
use jukelet_plugin_api::settings::{self, Settings};
use serde::Deserialize;
use std::time::Duration;

/// The JSON Schema of the settings, generated from [`SettingsDocument`]: what the plugin declares to the node.
pub const SETTINGS_SCHEMA: &str = include_str!("../schema/podcasts.json");

/// What a key of a feed is: lower-case letters, digits and hyphens, as [`Feed::check`] takes it.
pub const KEY: &str = "^[a-z0-9-]+$";

/// What an interval is, as [`interval`] reads it: a whole number and `s`, `m` or `h`.
pub const INTERVAL: &str = "^[0-9]+[smh]$";

/// The settings of the podcasts source: the household's feeds.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SettingsDocument {
    /// The RSS feeds of the podcasts, each the item `feed/<key>`, whose children are its episodes, the newest first.
    pub feeds: Vec<Feed>,
    /// How often a feed is read again: a whole number and `s`, `m` or `h`, as `30m` or `2h`, of at least five
    /// minutes.
    #[serde(default, deserialize_with = "settings::present")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "String", regex(pattern = INTERVAL), extend("default" = "1h"))
    )]
    pub every: Option<String>,
}

/// What the settings say, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Configured {
    pub feeds: Vec<Feed>,
    /// How often a feed is read again.
    pub every: Duration,
}

impl SettingsDocument {
    /// Reads and checks the settings of an instance; the message names the setting at fault.
    pub fn read(written: &Settings) -> Result<Configured, String> {
        if !written.contains_key("feeds") {
            return Err("the setting 'feeds' is missing: a list of { key, url, name }".into());
        }
        let document: SettingsDocument = settings::read(written)?;
        let mut feeds: Vec<Feed> = Vec::new();
        for feed in document.feeds {
            feed.check()
                .map_err(|reason| format!("'feeds': {reason}"))?;
            if feeds.iter().any(|other| other.key == feed.key) {
                return Err(format!("'feeds': the key '{}' is given twice", feed.key));
            }
            feeds.push(feed);
        }
        let every = match document.every {
            None => EVERY,
            Some(every) => interval(&every).map_err(|reason| format!("'every': {reason}"))?,
        };
        Ok(Configured { feeds, every })
    }
}
