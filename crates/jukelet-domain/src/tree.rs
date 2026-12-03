//! Category trees (ADR 0016, ADR 0032): the nodes that exploration screens are made from.

use crate::id::{ConfigKey, ParseKeyError, Slug};
use alloc::format;
use alloc::string::String;
use core::fmt;
use core::str::FromStr;

/// A node of a source's tree, or the top of the tree: where a placement `explore` leads (D49).
///
/// It is written `<source>` for the top and `<source>/<node key>` for a node, as the configuration writes it. The
/// source is one of the household's own, whose key has no namespace, so the first `/` ends it; a node key is the
/// provider's and may have `/` in it, as a folder's path has.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeAt {
    pub source: ConfigKey,
    /// The node's key in the source's tree; none for the top, whose nodes are the tree's roots.
    pub node: Option<String>,
}

impl NodeAt {
    /// A name for the node where its provider's is not known: its key's last part, or the source's key for the top of
    /// the tree and for a node whose key's last part is `.`, which names no folder.
    pub fn short_name(&self) -> String {
        let last = (self.node.as_deref()).and_then(|key| key.rsplit('/').next());
        match last {
            Some(part) if !part.is_empty() && part != "." => part.into(),
            _ => format!("{}", self.source),
        }
    }
}

impl fmt::Display for NodeAt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.source)?;
        match &self.node {
            Some(node) => write!(f, "/{node}"),
            None => Ok(()),
        }
    }
}

impl FromStr for NodeAt {
    type Err = ParseKeyError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (source, node) = match text.split_once('/') {
            Some((_, "")) => return Err(ParseKeyError::Empty),
            Some((source, node)) => (source, Some(node.into())),
            None => (text, None),
        };
        Ok(Self {
            source: ConfigKey::local(source.parse::<Slug>()?),
            node,
        })
    }
}

/// A node below another, or among the roots, as its provider names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// Its key in the source's tree, stable across calls.
    pub key: String,
    /// Its name in the household's language or in its source's (ADR 0032).
    pub name: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    #[test]
    fn a_node_is_written_after_its_source() {
        let top: NodeAt = "music".parse().unwrap();
        assert_eq!(top.node, None);
        assert_eq!(top.to_string(), "music");
        let folder: NodeAt = "music/Stories/Strażak Sam".parse().unwrap();
        assert_eq!(folder.source.to_string(), "music");
        assert_eq!(folder.node.as_deref(), Some("Stories/Strażak Sam"));
        assert_eq!(folder.to_string(), "music/Stories/Strażak Sam");
        assert_eq!(folder.short_name(), "Strażak Sam");
        assert_eq!(top.short_name(), "music");
        assert_eq!("music/.".parse::<NodeAt>().unwrap().short_name(), "music");
        for wrong in ["", "music/", "Music/Stories", "/Stories"] {
            assert!(wrong.parse::<NodeAt>().is_err(), "'{wrong}'");
        }
    }
}
