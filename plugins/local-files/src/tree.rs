//! The tree of the media folder (ADR 0032): a node for each folder, with its folders as child nodes and its audio
//! files as entries.
//!
//! A node's key is the folder's identifier as an item, so it stays the same for as long as the folder is not moved.
//! The roots are the folders at the top of the media folder and, when audio files lie there too, one node more for
//! them, keyed [`TOP`] and named after the media folder, so that every file is in the tree.

use super::{LocalFiles, composed, identifier};
use jukelet_plugin_api::tree_provider::{Node, NodeKind, NodePage, TreeProvider};
use jukelet_plugin_api::types::{Error, ItemPage, Page};
use std::path::{Path, PathBuf};

/// The key of the node of the files at the top of the media folder. No folder has it as its identifier: an identifier
/// has no part `.`.
pub(crate) const TOP: &str = ".";

impl LocalFiles {
    /// The folder a node's key names, with the key as the source writes it; nothing for the node [`TOP`].
    fn folder_of(&self, key: &str) -> Result<(PathBuf, Option<String>), Error> {
        if key == TOP {
            return Ok((self.root()?, None));
        }
        let path = self.locate(key)?;
        if !path.is_dir() {
            return Err(Error::NotFound);
        }
        Ok((path, Some(identifier(key))))
    }

    /// The names of a folder's entries that are folders, or that are not, in the order of [`LocalFiles::names`].
    fn names_of(&self, folder: &Path, folders: bool) -> Result<Vec<(String, String)>, Error> {
        let mut names = self.names(folder)?;
        names.retain(|(_, stored)| folder.join(stored).is_dir() == folders);
        Ok(names)
    }

    /// The node of a folder with this identifier.
    fn node(&self, id: String, path: &Path) -> Node {
        let named = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&id);
        let has_folders = (self.names_of(path, true)).is_ok_and(|folders| !folders.is_empty());
        Node {
            name: composed(named),
            key: id,
            icon: None,
            kind: if has_folders {
                NodeKind::Category
            } else {
                NodeKind::Listing
            },
            explicit: None,
        }
    }
}

impl TreeProvider for LocalFiles {
    fn roots(&mut self) -> Result<Vec<Node>, Error> {
        let root = self.root()?;
        let folders = self.names_of(&root, true)?;
        let mut roots: Vec<Node> = (folders.into_iter())
            .map(|(name, stored)| self.node(name, &root.join(stored)))
            .collect();
        if !self.names_of(&root, false)?.is_empty() {
            let named = root
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(TOP);
            roots.push(Node {
                key: TOP.into(),
                name: composed(named),
                icon: None,
                kind: NodeKind::Listing,
                explicit: None,
            });
        }
        Ok(roots)
    }

    /// The cursor is the index of the first node of the page.
    fn child_nodes(&mut self, key: String, page: Page) -> Result<NodePage, Error> {
        let (folder, id) = self.folder_of(&key)?;
        let folders = match id {
            Some(_) => self.names_of(&folder, true)?,
            None => Vec::new(),
        };
        let (start, end) = window(&page, folders.len())?;
        let nodes = (folders[start..end].iter()).map(|(name, stored)| {
            let id = match &id {
                Some(parent) => format!("{parent}/{name}"),
                None => name.clone(),
            };
            self.node(id, &folder.join(stored))
        });
        Ok(NodePage {
            nodes: nodes.collect(),
            next: (end < folders.len()).then(|| end.to_string()),
        })
    }

    /// The cursor is the index of the first entry of the page.
    fn entries(&mut self, key: String, page: Page) -> Result<ItemPage, Error> {
        let (folder, id) = self.folder_of(&key)?;
        // Only the page asked for is described, so that a large folder's tags are not all read for one page.
        let files = self.names_of(&folder, false)?;
        let (start, end) = window(&page, files.len())?;
        Ok(ItemPage {
            items: self.describe_all(&folder, id.as_deref(), &files[start..end]),
            next: (end < files.len()).then(|| end.to_string()),
        })
    }

    /// The source does not search: the core filters the entries it has (ADR 0016).
    fn entries_by_prefix(&mut self, key: String, _: String, _: Page) -> Result<ItemPage, Error> {
        self.folder_of(&key)?;
        Err(Error::NotSupported)
    }
}

/// The indices of a page of `length` things, from the cursor that names the first.
pub(crate) fn window(page: &Page, length: usize) -> Result<(usize, usize), Error> {
    let start = match &page.cursor {
        None => 0,
        Some(cursor) => (cursor.parse::<usize>().ok())
            .filter(|start| *start <= length)
            .ok_or_else(|| Error::Other(format!("'{cursor}' is not a cursor of this source")))?,
    };
    Ok((start, length.min(start.saturating_add(page.limit as usize))))
}
