use alloc::string::String;
use core::fmt;
use core::str::FromStr;

/// One lower-case word of a configuration key: `stories`, `classic-tales`, `spotify`.
///
/// It starts with a letter or a digit and continues with letters, digits and hyphens, all ASCII and lower case,
/// as the configuration schema requires (`docs/config-schema.md`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Slug(String);

impl Slug {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Slug {
    type Err = ParseKeyError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        check_slug(text)?;
        Ok(Self(text.into()))
    }
}

impl fmt::Display for Slug {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn check_slug(text: &str) -> Result<(), ParseKeyError> {
    let mut characters = text.chars();
    match characters.next() {
        None => return Err(ParseKeyError::Empty),
        Some('-') => return Err(ParseKeyError::LeadingHyphen),
        Some(first) => check_character(first)?,
    }
    characters.try_for_each(check_character)
}

fn check_character(character: char) -> Result<(), ParseKeyError> {
    match character {
        'a'..='z' | '0'..='9' | '-' => Ok(()),
        other => Err(ParseKeyError::InvalidCharacter(other)),
    }
}

/// The key of a configured entity: a slug, optionally prefixed by the namespace of the pack that defines the
/// entity (`stories`, `classic-tales/stories`).
///
/// A key is unique per entity type in the household and never changes; the name shown to people is a separate
/// field (ADR 0020). Keys order by namespace first, with the household's own entities before those of packs.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ConfigKey {
    namespace: Option<Slug>,
    name: Slug,
}

impl ConfigKey {
    /// A key of the household's own configuration.
    pub fn local(name: Slug) -> Self {
        Self {
            namespace: None,
            name,
        }
    }

    /// A key of an entity defined by the pack `namespace`.
    pub fn in_pack(namespace: Slug, name: Slug) -> Self {
        Self {
            namespace: Some(namespace),
            name,
        }
    }

    /// The pack that defines the entity, if a pack does.
    pub fn namespace(&self) -> Option<&Slug> {
        self.namespace.as_ref()
    }

    pub fn name(&self) -> &Slug {
        &self.name
    }
}

impl FromStr for ConfigKey {
    type Err = ParseKeyError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text.split_once('/') {
            None => Ok(Self::local(text.parse()?)),
            Some((namespace, name)) => Ok(Self::in_pack(namespace.parse()?, name.parse()?)),
        }
    }
}

impl fmt::Display for ConfigKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(namespace) = &self.namespace {
            write!(f, "{namespace}/")?;
        }
        write!(f, "{}", self.name)
    }
}

/// Why a text is not a slug or a configuration key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseKeyError {
    /// The key, its namespace or its name is empty.
    Empty,
    /// A slug starts with a hyphen.
    LeadingHyphen,
    /// A character other than `a`–`z`, `0`–`9` and `-`; a second `/` is reported here too.
    InvalidCharacter(char),
}

impl fmt::Display for ParseKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("a key and its namespace must not be empty"),
            Self::LeadingHyphen => f.write_str("a key must start with a letter or a digit"),
            Self::InvalidCharacter(character) => write!(
                f,
                "a key may contain only a-z, 0-9 and '-', with one '/' after a pack namespace; found {character:?}"
            ),
        }
    }
}

impl core::error::Error for ParseKeyError {}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    #[test]
    fn a_local_key_is_one_slug() {
        let key: ConfigKey = "stories".parse().unwrap();
        assert_eq!(key.namespace(), None);
        assert_eq!(key.name().as_str(), "stories");
        assert_eq!(key.to_string(), "stories");
    }

    #[test]
    fn a_pack_key_has_a_namespace() {
        let key: ConfigKey = "classic-tales/stories".parse().unwrap();
        assert_eq!(key.namespace().map(Slug::as_str), Some("classic-tales"));
        assert_eq!(key.name().as_str(), "stories");
        assert_eq!(key.to_string(), "classic-tales/stories");
    }

    #[test]
    fn keys_may_start_with_a_digit() {
        assert!("3-little-pigs".parse::<ConfigKey>().is_ok());
    }

    #[test]
    fn invalid_keys_are_refused_with_the_reason() {
        let cases = [
            ("", ParseKeyError::Empty),
            ("/stories", ParseKeyError::Empty),
            ("pack/", ParseKeyError::Empty),
            ("-stories", ParseKeyError::LeadingHyphen),
            ("pack/-stories", ParseKeyError::LeadingHyphen),
            ("Stories", ParseKeyError::InvalidCharacter('S')),
            ("stories for children", ParseKeyError::InvalidCharacter(' ')),
            ("baśnie", ParseKeyError::InvalidCharacter('ś')),
            ("a/b/c", ParseKeyError::InvalidCharacter('/')),
            ("a_b", ParseKeyError::InvalidCharacter('_')),
        ];
        for (text, reason) in cases {
            assert_eq!(text.parse::<ConfigKey>(), Err(reason), "{text:?}");
        }
    }

    #[test]
    fn the_same_name_in_a_pack_is_a_different_key() {
        let local: ConfigKey = "stories".parse().unwrap();
        let pack: ConfigKey = "classic-tales/stories".parse().unwrap();
        assert_ne!(local, pack);
        assert!(local < pack, "the household's own entities come first");
    }
}
