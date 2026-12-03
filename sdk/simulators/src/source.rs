use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::types::{
    Artwork, Error, ExternalId, Item, ItemKind, ItemPage, Page, Picture, PlayableForm,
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
        }
    }

    /// The same entry as another kind of item, or as one whose kind the source does not know.
    pub fn with_kind(self, kind: Option<ItemKind>) -> Self {
        Self { kind, ..self }
    }

    /// The same entry, with this picture as its artwork.
    pub fn with_picture(self, picture: Picture) -> Self {
        Self {
            picture: Some(picture),
            ..self
        }
    }

    fn item(&self) -> Item {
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
        }
    }

    fn find(&self, id: &str) -> Option<&Node> {
        if self.id == id {
            return Some(self);
        }
        self.children.iter().find_map(|child| child.find(id))
    }
}

/// A source with a fixed catalogue.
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
        self.roots
            .iter()
            .find_map(|root| root.find(id))
            .ok_or(Error::NotFound)
    }
}

impl Source for SimulatedSource {
    fn roots(&mut self) -> Result<Vec<Item>, Error> {
        Ok(self.roots.iter().map(Node::item).collect())
    }

    fn get(&mut self, id: ExternalId) -> Result<Item, Error> {
        self.find(&id).map(Node::item)
    }

    /// The cursor is the index of the first child of the page.
    fn children(&mut self, id: ExternalId, page: Page) -> Result<ItemPage, Error> {
        let children = &self.find(&id)?.children;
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
            items: children[start..end].iter().map(Node::item).collect(),
            next: (end < children.len()).then(|| end.to_string()),
        })
    }

    fn forms(&mut self, id: ExternalId) -> Result<Vec<PlayableForm>, Error> {
        self.find(&id).map(|node| node.forms.clone())
    }

    fn artwork(&mut self, id: ExternalId) -> Result<Picture, Error> {
        self.find(&id)?.picture.clone().ok_or(Error::NotFound)
    }
}
