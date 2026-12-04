use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::tree_provider::{Node as TreeNode, NodeKind, NodePage, TreeProvider};
use jukelet_plugin_api::types::{
    Artwork, ContentPolicy, Error, ExternalId, Item, ItemKind, ItemPage, Page, Picture,
    PlayableForm,
};

/// One entry of a simulated catalogue: an item with the forms it can be played in and what is inside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub id: ExternalId,
    pub title: String,
    /// The playable forms, in order of preference; empty for something that can only be opened.
    pub forms: Vec<PlayableForm>,
    pub children: Vec<Node>,
    /// The picture the source hands over as the item's artwork, if it has one.
    pub picture: Option<Picture>,
    /// What kind of item it is: a folder for [`Node::folder`] and a track for [`Node::track`] unless changed.
    pub kind: Option<ItemKind>,
    /// What the source asks of how it is played: nothing unless changed.
    pub policy: ContentPolicy,
}

impl Node {
    /// Something to open: an album, a folder, a category.
    pub fn folder(id: &str, title: &str, children: Vec<Node>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            forms: Vec::new(),
            children,
            picture: None,
            kind: Some(ItemKind::Folder),
            policy: ContentPolicy::default(),
        }
    }

    /// Something to play in one form.
    pub fn track(id: &str, title: &str, form: PlayableForm) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            forms: vec![form],
            children: Vec::new(),
            picture: None,
            kind: Some(ItemKind::Track),
            policy: ContentPolicy::default(),
        }
    }

    /// The same entry as another kind of item, or as one whose kind the source does not know.
    pub fn with_kind(self, kind: Option<ItemKind>) -> Self {
        Self { kind, ..self }
    }

    /// The same entry, with a service's terms that no other sound is heard over it (`no-overlap`), as a Spotify
    /// track's are.
    pub fn without_overlap(self) -> Self {
        Self {
            policy: ContentPolicy { no_overlap: true },
            ..self
        }
    }

    /// The same entry, with this picture as its artwork.
    pub fn with_picture(self, picture: Picture) -> Self {
        Self {
            picture: Some(picture),
            ..self
        }
    }

    /// The entry as an item, inside the entries `ancestors` names, the nearest first.
    fn item(&self, ancestors: Vec<ExternalId>) -> Item {
        Item {
            external: self.id.clone(),
            title: self.title.clone(),
            subtitle: None,
            duration_ms: None,
            artwork: self.picture.as_ref().map(|_| Artwork::FromSource),
            playable: !self.forms.is_empty(),
            has_children: !self.children.is_empty(),
            kind: self.kind,
            number: None,
            released: None,
            policy: self.policy,
            ancestors,
        }
    }

    /// The entry `id` inside this one, with the entries it is inside of, the nearest first, up to this one.
    fn find(&self, id: &str) -> Option<(&Node, Vec<ExternalId>)> {
        if self.id == id {
            return Some((self, Vec::new()));
        }
        let (found, mut ancestors) = self.children.iter().find_map(|child| child.find(id))?;
        ancestors.push(self.id.clone());
        Some((found, ancestors))
    }

    /// The entries inside this one, which is inside `ancestors`, as items.
    fn child_items<'a>(
        &'a self,
        ancestors: &[ExternalId],
    ) -> impl Iterator<Item = (&'a Node, Item)> + 'a {
        let within: Vec<ExternalId> = core::iter::once(self.id.clone())
            .chain(ancestors.iter().cloned())
            .collect();
        (self.children.iter()).map(move |child| (child, child.item(within.clone())))
    }
}

/// A source with a fixed catalogue, and a tree of it (ADR 0032): every entry that can only be opened is a node,
/// keyed by its identifier, with such entries inside it as its child nodes and the others as its entries.
#[derive(Debug, Clone)]
pub struct SimulatedSource {
    roots: Vec<Node>,
}

impl SimulatedSource {
    /// A source that offers `roots` and everything inside them. Identifiers must be distinct in the whole
    /// catalogue.
    pub fn new(roots: Vec<Node>) -> Self {
        Self { roots }
    }

    fn find(&self, id: &str) -> Result<&Node, Error> {
        self.locate(id).map(|(node, _)| node)
    }

    /// The entry `id` with the entries it is inside of, the nearest first.
    fn locate(&self, id: &str) -> Result<(&Node, Vec<ExternalId>), Error> {
        self.roots
            .iter()
            .find_map(|root| root.find(id))
            .ok_or(Error::NotFound)
    }

    /// The entry a node of the tree stands for, with the entries it is inside of.
    fn branch(&self, key: &str) -> Result<(&Node, Vec<ExternalId>), Error> {
        self.locate(key)
            .ok()
            .filter(|(node, _)| node.is_branch())
            .ok_or(Error::NotFound)
    }
}

impl Node {
    /// Whether the entry is a node of the tree: it can only be opened.
    fn is_branch(&self) -> bool {
        self.forms.is_empty() && !self.children.is_empty()
    }

    fn tree_node(&self) -> TreeNode {
        TreeNode {
            key: self.id.clone(),
            name: self.title.clone(),
            icon: None,
            kind: if self.children.iter().any(Node::is_branch) {
                NodeKind::Category
            } else {
                NodeKind::Listing
            },
            explicit: None,
        }
    }
}

/// The part of `all` that a page asks for: the cursor is the index of its first.
fn paged<T: Clone>(all: &[T], page: &Page) -> Result<(Vec<T>, Option<String>), Error> {
    let start = match &page.cursor {
        None => 0,
        Some(cursor) => cursor
            .parse::<usize>()
            .ok()
            .filter(|start| *start <= all.len())
            .ok_or_else(|| Error::Other(format!("'{cursor}' is not a cursor of this source")))?,
    };
    let end = all.len().min(start.saturating_add(page.limit as usize));
    Ok((
        all[start..end].to_vec(),
        (end < all.len()).then(|| end.to_string()),
    ))
}

impl TreeProvider for SimulatedSource {
    fn roots(&mut self) -> Result<Vec<TreeNode>, Error> {
        Ok((self.roots.iter())
            .filter(|root| root.is_branch())
            .map(Node::tree_node)
            .collect())
    }

    fn child_nodes(&mut self, key: String, page: Page) -> Result<NodePage, Error> {
        let nodes: Vec<TreeNode> = (self.branch(&key)?.0.children.iter())
            .filter(|child| child.is_branch())
            .map(Node::tree_node)
            .collect();
        let (nodes, next) = paged(&nodes, &page)?;
        Ok(NodePage { nodes, next })
    }

    fn entries(&mut self, key: String, page: Page) -> Result<ItemPage, Error> {
        let (branch, ancestors) = self.branch(&key)?;
        let entries: Vec<Item> = (branch.child_items(&ancestors))
            .filter(|(child, _)| !child.is_branch())
            .map(|(_, item)| item)
            .collect();
        let (items, next) = paged(&entries, &page)?;
        Ok(ItemPage { items, next })
    }

    /// Entries with a word of their title starting with `prefix`, ignoring case.
    fn entries_by_prefix(
        &mut self,
        key: String,
        prefix: String,
        page: Page,
    ) -> Result<ItemPage, Error> {
        let prefix = prefix.to_lowercase();
        let (branch, ancestors) = self.branch(&key)?;
        let entries: Vec<Item> = (branch.child_items(&ancestors))
            .filter(|(child, _)| !child.is_branch())
            .filter(|(child, _)| {
                (child
                    .title
                    .split(|character: char| !character.is_alphanumeric()))
                .any(|word| word.to_lowercase().starts_with(&prefix))
            })
            .map(|(_, item)| item)
            .collect();
        let (items, next) = paged(&entries, &page)?;
        Ok(ItemPage { items, next })
    }
}

impl Source for SimulatedSource {
    fn roots(&mut self) -> Result<Vec<Item>, Error> {
        Ok(self
            .roots
            .iter()
            .map(|root| root.item(Vec::new()))
            .collect())
    }

    fn get(&mut self, id: ExternalId) -> Result<Item, Error> {
        self.locate(&id)
            .map(|(node, ancestors)| node.item(ancestors))
    }

    /// The cursor is the index of the first child of the page.
    fn children(&mut self, id: ExternalId, page: Page) -> Result<ItemPage, Error> {
        let (parent, ancestors) = self.locate(&id)?;
        let children: Vec<Item> = parent
            .child_items(&ancestors)
            .map(|(_, item)| item)
            .collect();
        let start = match page.cursor {
            None => 0,
            Some(cursor) => cursor
                .parse::<usize>()
                .ok()
                .filter(|start| *start <= children.len())
                .ok_or_else(|| {
                    Error::Other(format!("'{cursor}' is not a cursor of this source"))
                })?,
        };
        let end = children
            .len()
            .min(start.saturating_add(page.limit as usize));
        Ok(ItemPage {
            items: children[start..end].to_vec(),
            next: (end < children.len()).then(|| end.to_string()),
        })
    }

    fn forms(&mut self, id: ExternalId) -> Result<Vec<PlayableForm>, Error> {
        self.find(&id).map(|node| node.forms.clone())
    }

    fn artwork(&mut self, id: ExternalId) -> Result<Picture, Error> {
        self.find(&id)?.picture.clone().ok_or(Error::NotFound)
    }

    fn tree(&mut self) -> Option<&mut dyn TreeProvider> {
        Some(self)
    }
}
