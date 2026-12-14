//! The settings of a connection to a broker: where the broker is, who the node is to it, and under which topics the
//! node's state and Home Assistant's discovery are published.

use jukelet_plugin_api::settings;
use serde::Deserialize;
use std::fmt;

/// The JSON Schema of the settings, generated from [`SettingsDocument`]: what the plugin declares to the node.
pub const SETTINGS_SCHEMA: &str = include_str!("../schema/mqtt.json");

/// The port of MQTT without TLS.
pub const PORT: u16 = 1883;

/// The base topic when the settings name none.
pub const BASE: &str = "jukelet";

/// The prefix of Home Assistant's discovery when the settings name none; Home Assistant's own default.
pub const DISCOVERY: &str = "homeassistant";

/// The level under the base topic where the node says whether it is connected: `online` or `offline`, retained.
pub const STATUS: &str = "status";

/// The broker, written `mqtt://<host>` or `mqtt://<host>:<port>`: a host name, an IPv4 address or an IPv6 address in
/// brackets. The scheme leaves room for `mqtts://`, MQTT over TLS, which the client does not speak yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broker {
    pub host: String,
    pub port: u16,
}

impl Broker {
    pub fn parse(text: &str) -> Result<Broker, String> {
        // A text with a `@` may hold a user and a password, as `mqtt://user:password@host` does, and why it is
        // refused goes to the node's log: it is not quoted then.
        let shown = |why: &str| match text.contains('@') {
            true => {
                format!("the broker, not shown here as it has a `@`, cannot be named so: {why}")
            }
            false => format!("'{text}' cannot name a broker: {why}"),
        };
        let Some(rest) = text.strip_prefix("mqtt://") else {
            if text.starts_with("mqtts://") {
                return Err(shown("MQTT over TLS is not supported yet; use `mqtt://`"));
            }
            return Err(shown("write it `mqtt://<host>` or `mqtt://<host>:<port>`"));
        };
        if rest.contains('@') {
            return Err(shown(
                "the user and the password are settings of their own, the password a secret",
            ));
        }
        if rest.contains(['/', '?', '#']) {
            return Err(shown("a broker has a host and a port, and no path"));
        }
        let (host, port) = if let Some(bracketed) = rest.strip_prefix('[') {
            let Some((host, after)) = bracketed.split_once(']') else {
                return Err(shown("an IPv6 address ends with `]`"));
            };
            if host.parse::<std::net::Ipv6Addr>().is_err() {
                return Err(shown("there is no IPv6 address in the brackets"));
            }
            match after.strip_prefix(':') {
                Some(port) => (host, Some(port)),
                None if after.is_empty() => (host, None),
                None => return Err(shown("the port follows the address after `:`")),
            }
        } else {
            match rest.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (rest, None),
            }
        };
        if host.is_empty() {
            return Err(shown("it names no host"));
        }
        if !rest.starts_with('[') && !host_name(host) {
            return Err(shown(
                "a host is a name of letters, digits, `-` and `.`, or an IPv4 address",
            ));
        }
        let port = match port {
            None => PORT,
            Some(port) => match port.parse::<u16>() {
                Ok(port) if port > 0 => port,
                _ => return Err(shown("a port is a number from 1 to 65535")),
            },
        };
        Ok(Broker {
            host: host.to_owned(),
            port,
        })
    }
}

impl fmt::Display for Broker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.host.contains(':') {
            write!(f, "mqtt://[{}]:{}", self.host, self.port)
        } else {
            write!(f, "mqtt://{}:{}", self.host, self.port)
        }
    }
}

/// Whether a host is a name of DNS's letters, digits, hyphens and dots, which an IPv4 address also is.
fn host_name(host: &str) -> bool {
    (host.split('.')).all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

/// The password at the broker: the value of the secret the settings name (`password: { secret: <name> }`), which the
/// host reads from the node's identity data. It is never shown, not even in a debug print.
#[derive(Clone, PartialEq, Eq)]
pub struct Password(String);

impl Password {
    pub fn new(value: impl Into<String>) -> Password {
        Password(value.into())
    }

    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Password(…)")
    }
}

/// The settings of the MQTT integration: the household's broker, where the node publishes its state and takes
/// commands, as Home Assistant discovers them.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SettingsDocument {
    /// The broker, as `mqtt://<host>` or `mqtt://<host>:<port>` (1883 without a port): a host name, an IPv4 address,
    /// or an IPv6 address in brackets. MQTT over TLS is not supported yet.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = "^mqtt://[^@/?#]+$")))]
    pub broker: String,
    /// The user the node signs in to the broker as; none for a broker that lets anyone in.
    #[serde(default, deserialize_with = "settings::present")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub user: Option<String>,
    /// The user's password, best kept as a secret of the node and named here as `{ secret: <name> }`. Only with a
    /// user.
    #[serde(default, deserialize_with = "settings::present")]
    #[cfg_attr(feature = "schema", schemars(schema_with = "secret_text"))]
    pub password: Option<String>,
    /// The topic every topic of the node's state and commands begins with, also the node's client identifier at the
    /// broker: two nodes on one broker need two. Levels of ASCII letters, digits, `-` and `_`, separated by `/`.
    #[serde(default, deserialize_with = "settings::present")]
    #[cfg_attr(feature = "schema", schemars(with = "String", extend("default" = BASE)))]
    pub base: Option<String>,
    /// The prefix of Home Assistant's discovery, as Home Assistant is set up to read it.
    #[serde(default, deserialize_with = "settings::present")]
    #[cfg_attr(feature = "schema", schemars(with = "String", extend("default" = DISCOVERY)))]
    pub discovery: Option<String>,
}

/// The schema of a setting that grants access: a text, or `{ secret: <name> }`, a secret the node keeps, which it fills
/// in before the plugin reads the settings. A form does not show it, and the node withholds it from those who read
/// the configuration: it is `writeOnly`.
#[cfg(feature = "schema")]
fn secret_text(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [
            { "type": "string" },
            {
                "type": "object",
                "properties": { "secret": { "type": "string", "description": "The name of a secret of the node." } },
                "required": ["secret"],
                "additionalProperties": false
            }
        ],
        "writeOnly": true
    })
}

/// The settings of a connection to a broker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub broker: Broker,
    /// The user the node signs in as; none for a broker that lets anyone in.
    pub user: Option<String>,
    /// The user's password; only with a user, as MQTT 3.1.1 sends a password only after a user name.
    pub password: Option<Password>,
    /// The topic every topic of the node's state and commands begins with. It is also the client's identifier at the
    /// broker, which lets one client of an identifier in at a time: two nodes on one broker need two base topics, as
    /// their topics would mix anyway.
    pub base: String,
    /// The prefix of Home Assistant's discovery, as Home Assistant is set up to read it.
    pub discovery: String,
}

impl Settings {
    /// The settings of a broker that lets anyone in, with the base topic and discovery prefix their defaults.
    pub fn new(broker: Broker) -> Settings {
        Settings {
            broker,
            user: None,
            password: None,
            base: BASE.to_owned(),
            discovery: DISCOVERY.to_owned(),
        }
    }

    /// Checks the settings; the message names the setting at fault.
    pub fn check(&self) -> Result<(), String> {
        if let Some(user) = &self.user
            && (user.is_empty() || user.contains(char::is_control))
        {
            return Err("`user` is one line, and not empty".into());
        }
        if let Some(password) = &self.password {
            if self.user.is_none() {
                return Err(
                    "`password` needs a `user`: MQTT sends a password only with a user".into(),
                );
            }
            if password.reveal().is_empty() {
                return Err("`password` is empty".into());
            }
        }
        check_prefix("base", &self.base)?;
        check_prefix("discovery", &self.discovery)?;
        if self.base == self.discovery {
            return Err(format!(
                "`base` and `discovery` are both '{}': the node's topics and Home Assistant's discovery need \
                 places of their own",
                self.base
            ));
        }
        Ok(())
    }

    /// The settings as the configuration writes them ([`SettingsDocument`]), after the host filled in the secret of
    /// `password`. They are checked as [`Settings::check`] checks them; the message names the setting at fault, and
    /// never quotes what `password` holds.
    pub fn read(written: &serde_json::Map<String, serde_json::Value>) -> Result<Settings, String> {
        if !written.contains_key("broker") {
            return Err(
                "`broker` is missing: it names the broker, as `mqtt://broker.example`".into(),
            );
        }
        let document: SettingsDocument =
            settings::read(written).map_err(|reason| match reason.starts_with("'password'") {
                true => "`password` is a text".to_owned(),
                false => reason,
            })?;
        let mut settings = Settings::new(
            Broker::parse(&document.broker).map_err(|reason| format!("`broker`: {reason}"))?,
        );
        settings.user = document.user;
        settings.password = document.password.map(Password::new);
        if let Some(base) = document.base {
            settings.base = base;
        }
        if let Some(discovery) = document.discovery {
            settings.discovery = discovery;
        }
        settings.check()?;
        Ok(settings)
    }

    /// The client's identifier at the broker: the base topic.
    pub fn client_id(&self) -> &str {
        &self.base
    }

    /// The topic where the node says whether it is connected: `<base>/status`.
    pub fn status_topic(&self) -> String {
        format!("{}/{STATUS}", self.base)
    }
}

/// Checks the base topic or the discovery prefix: levels of ASCII letters, digits, `-` and `_`, separated by `/`.
/// MQTT allows more, but these are the characters Home Assistant allows in the identifiers of its topics, and they
/// can never be a wildcard (`+`, `#`) or a topic of the broker's own (`$…`).
pub fn check_prefix(setting: &str, prefix: &str) -> Result<(), String> {
    let level = |level: &str| {
        !level.is_empty()
            && (level.bytes())
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    };
    if prefix.split('/').all(level) {
        Ok(())
    } else {
        Err(format!(
            "`{setting}` '{prefix}' is not a topic the node can use: levels of letters, digits, `-` and `_`, \
             separated by `/`"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn broker(host: &str, port: u16) -> Broker {
        Broker {
            host: host.into(),
            port,
        }
    }

    #[test]
    fn a_broker_is_written_as_a_url_of_mqtt() {
        assert_eq!(
            Broker::parse("mqtt://broker.lan"),
            Ok(broker("broker.lan", PORT))
        );
        assert_eq!(
            Broker::parse("mqtt://broker:1884"),
            Ok(broker("broker", 1884))
        );
        assert_eq!(
            Broker::parse("mqtt://192.0.2.7"),
            Ok(broker("192.0.2.7", PORT))
        );
        assert_eq!(
            Broker::parse("mqtt://[fd00::7]:1885"),
            Ok(broker("fd00::7", 1885))
        );
        assert_eq!(
            Broker::parse("mqtt://[fd00::7]"),
            Ok(broker("fd00::7", PORT))
        );
        assert_eq!(broker("fd00::7", 1885).to_string(), "mqtt://[fd00::7]:1885");
        assert_eq!(
            broker("broker.lan", PORT).to_string(),
            "mqtt://broker.lan:1883"
        );
    }

    #[test]
    fn what_cannot_name_a_broker_is_refused() {
        let refused = |text: &str, why: &str| {
            let message = Broker::parse(text).unwrap_err();
            assert!(message.contains(why), "{text}: {message}");
        };
        refused("mqtts://broker.lan", "TLS is not supported yet");
        refused("broker.lan", "write it `mqtt://<host>`");
        refused("http://broker.lan", "write it `mqtt://<host>`");
        refused("mqtt://user:made-up@broker.lan", "settings of their own");
        // What may hold a password is not quoted.
        for text in ["mqtt://user:made-up@broker.lan", "user:made-up@broker.lan"] {
            let message = Broker::parse(text).unwrap_err();
            assert!(!message.contains("made-up"), "{message}");
        }
        refused("mqtt://broker.lan/topic", "no path");
        refused("mqtt://", "no host");
        refused("mqtt://:1883", "no host");
        refused("mqtt://broker.lan:0", "from 1 to 65535");
        refused("mqtt://broker.lan:65536", "from 1 to 65535");
        refused("mqtt://broker.lan:port", "from 1 to 65535");
        refused("mqtt://bro ker", "a host is a name");
        refused("mqtt://-broker", "a host is a name");
        refused("mqtt://[fd00::7", "ends with `]`");
        refused("mqtt://[broker]", "no IPv6 address");
        refused("mqtt://[fd00::7]1883", "after `:`");
    }

    #[test]
    fn settings_are_checked() {
        let base = Settings::new(broker("broker.lan", PORT));
        assert_eq!(base.check(), Ok(()));
        assert_eq!(base.client_id(), "jukelet");
        assert_eq!(base.status_topic(), "jukelet/status");
        let with = |change: fn(&mut Settings)| {
            let mut settings = base.clone();
            change(&mut settings);
            settings.check()
        };
        assert_eq!(
            with(|s| {
                s.user = Some("jukelet".into());
                s.password = Some(Password::new("made-up"));
                s.base = "home/jukelet".into();
                s.discovery = "ha_discovery".into();
            }),
            Ok(())
        );
        let refused = |result: Result<(), String>, why: &str| {
            let message = result.unwrap_err();
            assert!(message.contains(why), "{message}");
        };
        refused(
            with(|s| s.password = Some(Password::new("made-up"))),
            "needs a `user`",
        );
        refused(with(|s| s.user = Some(String::new())), "`user` is one line");
        refused(with(|s| s.user = Some("a\nb".into())), "`user` is one line");
        refused(
            with(|s| {
                s.user = Some("jukelet".into());
                s.password = Some(Password::new(""));
            }),
            "`password` is empty",
        );
        refused(with(|s| s.base = "jukelet/#".into()), "`base` 'jukelet/#'");
        refused(with(|s| s.base = "jukelet/+/x".into()), "`base`");
        refused(with(|s| s.base = "/jukelet".into()), "`base`");
        refused(with(|s| s.base = "jukelet/".into()), "`base`");
        refused(with(|s| s.base = "juke//let".into()), "`base`");
        refused(with(|s| s.base = "$SYS".into()), "`base`");
        refused(with(|s| s.base = "juke let".into()), "`base`");
        refused(with(|s| s.base = String::new()), "`base`");
        refused(
            with(|s| s.discovery = "home assistant".into()),
            "`discovery`",
        );
        refused(
            with(|s| s.discovery = "jukelet".into()),
            "places of their own",
        );
    }

    #[test]
    fn a_password_is_never_shown() {
        let mut settings = Settings::new(broker("broker.lan", PORT));
        settings.user = Some("jukelet".into());
        settings.password = Some(Password::new("made-up-secret"));
        let shown = format!("{settings:?}");
        assert!(!shown.contains("made-up-secret"), "{shown}");
        assert!(shown.contains("Password(…)"), "{shown}");
    }

    fn read(written: serde_json::Value) -> Result<Settings, String> {
        Settings::read(written.as_object().unwrap())
    }

    #[test]
    fn settings_are_read_as_the_configuration_writes_them() {
        let written = read(serde_json::json!({
            "broker": "mqtt://broker.example:1884",
            "user": "jukelet",
            "password": "made-up-secret",
            "base": "home/jukelet",
            "discovery": "ha",
        }));
        let mut settings = Settings::new(broker("broker.example", 1884));
        settings.user = Some("jukelet".into());
        settings.password = Some(Password::new("made-up-secret"));
        settings.base = "home/jukelet".into();
        settings.discovery = "ha".into();
        assert_eq!(written, Ok(settings));

        let only_a_broker = read(serde_json::json!({ "broker": "mqtt://broker.example" }));
        assert_eq!(
            only_a_broker,
            Ok(Settings::new(broker("broker.example", PORT)))
        );
    }

    #[test]
    fn settings_that_cannot_be_read_are_refused_by_name() {
        let refused = |written: serde_json::Value, part: &str| {
            let error = read(written).unwrap_err();
            assert!(error.contains(part), "{error}");
        };
        refused(serde_json::json!({}), "`broker` is missing");
        refused(
            serde_json::json!({ "broker": 1883 }),
            "'broker': invalid type",
        );
        refused(
            serde_json::json!({ "broker": "mqtt://broker.example", "user": "jukelet", "password": 4321 }),
            "`password` is a text",
        );
        refused(
            serde_json::json!({ "broker": "broker.example" }),
            "`broker`: 'broker.example' cannot name a broker",
        );
        refused(
            serde_json::json!({ "broker": "mqtt://broker.example", "port": 1883 }),
            "unknown field `port`",
        );
        refused(
            serde_json::json!({ "broker": "mqtt://broker.example", "password": "made-up-secret" }),
            "`password` needs a `user`",
        );
        refused(
            serde_json::json!({ "broker": "mqtt://broker.example", "base": "#" }),
            "`base`",
        );
    }
}
