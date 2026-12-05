//! The local-files source over a real folder.

use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::tree_provider::NodeKind;
use jukelet_plugin_api::types::{Encoding, Error, Item, ItemKind, LocalFile, Page, PlayableForm};
use jukelet_plugin_local_files::LocalFiles;
use std::fs;
use std::path::{Path, PathBuf};

/// A fresh folder for one test, below Cargo's directory for test files.
fn folder(test: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("local-files")
        .join(test);
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn touch(root: &Path, files: &[&str]) {
    for file in files {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"").unwrap();
    }
}

/// A small household library.
fn library(test: &str) -> PathBuf {
    let root = folder(test);
    touch(
        &root,
        &[
            "Stories/Strażak Sam/01 Wielki pożar.mp3",
            "Stories/Strażak Sam/02 Cat in a tree.mp3",
            "Stories/Strażak Sam/10 Finał.mp3",
            "Stories/Strażak Sam/cover.jpg",
            "Stories/Mól książkowy.m4a",
            "Stories/.DS_Store",
            "Music/Kind of Blue/1 So What.FLAC",
            "Music/notes.txt",
            "kołysanka.ogg",
            ".hidden/secret.mp3",
        ],
    );
    fs::create_dir_all(root.join("Empty")).unwrap();
    root
}

fn titles(items: &[Item]) -> Vec<&str> {
    items.iter().map(|item| item.title.as_str()).collect()
}

fn all(source: &mut LocalFiles, id: &str) -> Vec<Item> {
    source
        .children(
            id.into(),
            Page {
                cursor: None,
                limit: 100,
            },
            None,
        )
        .unwrap()
        .items
}

#[test]
fn it_passes_the_source_suite() {
    let root = library("suite");
    jukelet_sdk::source::check(&mut LocalFiles::new(&root), "Stories/no such file.mp3");
    jukelet_sdk::source::check(&mut LocalFiles::new(folder("suite-empty")), "anything.mp3");
}

#[test]
fn folders_open_and_audio_files_play() {
    let root = library("listing");
    let mut source = LocalFiles::new(&root);

    let roots = source.roots(None).unwrap();
    assert_eq!(titles(&roots), ["Empty", "kołysanka", "Music", "Stories"]);
    assert_eq!(
        roots[3],
        Item {
            external: "Stories".into(),
            title: "Stories".into(),
            subtitle: None,
            duration_ms: None,
            artwork: None,
            playable: false,
            has_children: true,
            kind: Some(ItemKind::Folder),
            number: None,
            released: None,
            policy: Default::default(),
            cache_for: None,
            ancestors: Vec::new(),
        }
    );
    assert_eq!(
        roots[1],
        Item {
            external: "kołysanka.ogg".into(),
            title: "kołysanka".into(),
            subtitle: None,
            duration_ms: None,
            artwork: None,
            playable: true,
            has_children: false,
            kind: Some(ItemKind::File),
            number: None,
            released: None,
            policy: Default::default(),
            cache_for: None,
            ancestors: Vec::new(),
        }
    );
    assert!(
        !roots[0].has_children,
        "an empty folder has nothing to open"
    );

    // Numbers in names count as numbers, and what is not audio is not offered.
    let episodes = all(&mut source, "Stories/Strażak Sam");
    assert_eq!(
        titles(&episodes),
        ["01 Wielki pożar", "02 Cat in a tree", "10 Finał"]
    );
    assert_eq!(
        episodes[0].external,
        "Stories/Strażak Sam/01 Wielki pożar.mp3"
    );
    // The folders above a file, the nearest first, wherever it is listed or asked for (contract 0.8).
    assert_eq!(episodes[0].ancestors, ["Stories/Strażak Sam", "Stories"]);
    assert_eq!(
        source
            .get("Stories/Strażak Sam".into(), None)
            .unwrap()
            .ancestors,
        ["Stories"]
    );
    assert_eq!(
        titles(&all(&mut source, "Stories")),
        ["Mól książkowy", "Strażak Sam"]
    );
    assert_eq!(titles(&all(&mut source, "Music")), ["Kind of Blue"]);
    assert_eq!(
        titles(&all(&mut source, "Music/Kind of Blue")),
        ["1 So What"],
        "the extension may be upper case"
    );
}

#[test]
fn a_file_is_offered_as_a_local_file_with_its_full_path() {
    let root = library("forms");
    let mut source = LocalFiles::new(&root);
    let forms = source
        .forms("Stories/Mól książkowy.m4a".into(), None)
        .unwrap();
    let [PlayableForm::LocalFile(LocalFile { path, encoding })] = forms.as_slice() else {
        panic!("one local file: {forms:?}")
    };
    // An MP4 file may hold AAC or ALAC, which its extension does not tell.
    assert_eq!(
        encoding,
        &Encoding {
            container: Some("mp4".into()),
            codec: None
        }
    );
    assert!(Path::new(path).is_absolute());
    assert_eq!(
        fs::canonicalize(path).unwrap(),
        fs::canonicalize(root.join("Stories/Mól książkowy.m4a")).unwrap()
    );
    assert_eq!(
        source.forms("Stories".into(), None),
        Ok(vec![]),
        "a folder is opened, not played"
    );
}

#[test]
fn what_is_added_later_appears() {
    let root = library("changes");
    let mut source = LocalFiles::new(&root);
    assert_eq!(source.get("nowa.mp3".into(), None), Err(Error::NotFound));
    touch(&root, &["nowa.mp3", "Empty/pierwsza.mp3"]);
    assert_eq!(source.get("nowa.mp3".into(), None).unwrap().title, "nowa");
    assert!(source.get("Empty".into(), None).unwrap().has_children);
}

#[test]
fn nothing_outside_the_folder_has_an_identifier() {
    let outside = folder("escape-outside");
    touch(&outside, &["private.mp3"]);
    let root = library("escape");
    let mut source = LocalFiles::new(&root);

    let absolute = outside
        .join("private.mp3")
        .into_os_string()
        .into_string()
        .unwrap();
    let attempts = [
        "../escape-outside/private.mp3",
        "Stories/../../escape-outside/private.mp3",
        "Stories/..",
        "",
        ".",
        "/",
        ".hidden/secret.mp3",
        "Stories/.DS_Store",
        "Stories/Strażak Sam/cover.jpg",
        "Music\\Kind of Blue",
        // On a file system that ignores case these open the same files; they are still not their identifiers.
        "stories",
        "STORIES/Mól książkowy.m4a",
        "Stories/mól książkowy.M4A",
        absolute.as_str(),
    ];
    for id in attempts {
        assert_eq!(
            source.get(id.into(), None),
            Err(Error::NotFound),
            "get {id:?}"
        );
        assert_eq!(
            source.forms(id.into(), None),
            Err(Error::NotFound),
            "forms {id:?}"
        );
        let page = Page {
            cursor: None,
            limit: 10,
        };
        assert_eq!(
            source.children(id.into(), page, None),
            Err(Error::NotFound),
            "children {id:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_link_that_leaves_the_folder_is_not_followed() {
    let outside = folder("link-outside");
    touch(&outside, &["private.mp3", "albums/track.mp3"]);
    let root = library("link");
    std::os::unix::fs::symlink(outside.join("private.mp3"), root.join("link.mp3")).unwrap();
    std::os::unix::fs::symlink(outside.join("albums"), root.join("Albums")).unwrap();
    // A link that stays inside is an ordinary way to show one file in two places.
    std::os::unix::fs::symlink(
        root.join("kołysanka.ogg"),
        root.join("Stories/kołysanka.ogg"),
    )
    .unwrap();

    let mut source = LocalFiles::new(&root);
    assert_eq!(source.forms("link.mp3".into(), None), Err(Error::NotFound));
    assert_eq!(source.get("Albums".into(), None), Err(Error::NotFound));
    assert_eq!(
        source.forms("Albums/track.mp3".into(), None),
        Err(Error::NotFound)
    );
    assert!(source.forms("Stories/kołysanka.ogg".into(), None).is_ok());
}

/// A media folder that is not there, as a drive that is not mounted, is out of reach: the node asks again and keeps
/// what it described before, rather than taking every file for removed (found by the review of C5).
#[test]
fn a_folder_that_is_missing_is_reported_not_guessed() {
    let mut source = LocalFiles::new(folder("missing").join("not-there"));
    assert!(matches!(source.roots(None), Err(Error::Unreachable(_))));
    assert!(matches!(
        source.get("story.mp3".into(), None),
        Err(Error::Unreachable(_))
    ));
}

/// A name stored with its accents apart, as macOS stores "ó" as "o" and an accent, is the same name as the one a
/// configuration writes with "ó" as one letter: the identifier is in composed form, and either form finds the file.
#[test]
fn a_name_stored_with_its_accents_apart_is_found_by_its_composed_form() {
    let root = folder("unicode");
    let stored = "Z\u{307}o\u{301}łw i ła\u{328}ka.mp3";
    touch(&root, &[&format!("Bajki z\u{307}aby/{stored}")]);
    let mut source = LocalFiles::new(&root);

    let roots = source.roots(None).unwrap();
    assert_eq!(roots[0].external, "Bajki żaby");
    let composed = "Bajki żaby/Żółw i łąka.mp3";
    let item = source.get(composed.into(), None).unwrap();
    assert_eq!(
        (item.external.as_str(), item.title.as_str()),
        (composed, "Żółw i łąka")
    );
    let forms = source.forms(composed.into(), None).unwrap();
    let Some(PlayableForm::LocalFile(file)) = forms.first() else {
        panic!("{forms:?}");
    };
    assert!(
        file.path.ends_with(stored),
        "the file as stored: {}",
        file.path
    );
    // The form a Mac stores is taken too, and described by the composed identifier.
    let apart = format!("Bajki z\u{307}aby/{stored}");
    assert_eq!(source.get(apart, None).unwrap().external, composed);
    assert_eq!(
        source
            .get("Bajki żaby//Żółw i łąka.mp3".into(), None)
            .unwrap()
            .external,
        composed
    );
    jukelet_sdk::source::check(&mut source, "Bajki żaby/nowhere.mp3");
}

/// Two entries that are one name in composed form, as Linux can store side by side, are one item, the one stored
/// composed, and the listing and `get` take the same one; on a file system that keeps only one of them, as macOS
/// does, there is nothing to choose.
#[test]
fn twins_in_composed_form_are_one_item_and_the_same_file() {
    let root = folder("twins");
    let apart = "Mo\u{301}l.mp3";
    fs::write(root.join(apart), b"apart").unwrap();
    fs::write(root.join("Mól.mp3"), b"composed").unwrap();
    let mut source = LocalFiles::new(&root);
    let roots = source.roots(None).unwrap();
    assert_eq!(roots.len(), 1, "{roots:?}");
    assert_eq!(roots[0].external, "Mól.mp3");
    let forms = source.forms("Mól.mp3".into(), None).unwrap();
    let Some(PlayableForm::LocalFile(file)) = forms.first() else {
        panic!("{forms:?}");
    };
    if fs::read_dir(&root).unwrap().count() == 2 {
        assert_eq!(fs::read(&file.path).unwrap(), b"composed");
    }
    jukelet_sdk::source::check(&mut source, "nowhere.mp3");
}

/// A folder that cannot be read is an error that says so, not an item that is not there.
#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_read_says_why() {
    use std::os::unix::fs::PermissionsExt;
    let root = folder("unreadable");
    touch(&root, &["Locked/story.mp3"]);
    let locked = root.join("Locked");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let answer = LocalFiles::new(&root).get("Locked/story.mp3".into(), None);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    // A user that reads every folder, as root does, finds it.
    if answer.is_ok() {
        return;
    }
    assert!(matches!(answer, Err(Error::Other(_))), "{answer:?}");
}

/// A link inside the root is described by `get` as the listing describes it, by its own name; a folder that holds
/// only a link out of the root says it has nothing to open.
#[cfg(unix)]
#[test]
fn links_are_described_as_listed() {
    let root = folder("links");
    let outside = folder("links-outside");
    touch(&root, &["Music/song.mp3"]);
    touch(&outside, &["far.mp3"]);
    std::os::unix::fs::symlink(root.join("Music/song.mp3"), root.join("Favourite.mp3")).unwrap();
    fs::create_dir(root.join("Shared")).unwrap();
    std::os::unix::fs::symlink(outside.join("far.mp3"), root.join("Shared/far.mp3")).unwrap();
    let mut source = LocalFiles::new(&root);
    let roots = source.roots(None).unwrap();
    let listed = roots
        .iter()
        .find(|item| item.external == "Favourite.mp3")
        .unwrap();
    assert_eq!(listed.title, "Favourite");
    assert_eq!(&source.get("Favourite.mp3".into(), None).unwrap(), listed);
    let shared = roots.iter().find(|item| item.external == "Shared").unwrap();
    assert!(!shared.has_children, "{shared:?}");
    jukelet_sdk::source::check(&mut source, "nowhere.mp3");
}

fn tree_of(source: &mut LocalFiles) -> &mut dyn jukelet_plugin_api::tree_provider::TreeProvider {
    source
        .tree()
        .expect("the source offers its folders as a tree")
}

fn page() -> Page {
    Page {
        cursor: None,
        limit: 100,
    }
}

#[test]
fn it_passes_the_tree_suite() {
    let root = library("tree-suite");
    jukelet_sdk::tree::check(&mut LocalFiles::new(&root), "Stories/no such folder");
    jukelet_sdk::tree::check(&mut LocalFiles::new(folder("tree-suite-empty")), "anything");
}

#[test]
fn folders_are_nodes_and_audio_files_their_entries() {
    let root = library("tree");
    let mut source = LocalFiles::new(&root);
    let tree = tree_of(&mut source);

    // The files at the top have a node of their own, named after the media folder, after the folders.
    let roots = tree.roots(None).unwrap();
    let named: Vec<(&str, &str, NodeKind)> = (roots.iter())
        .map(|node| (node.key.as_str(), node.name.as_str(), node.kind))
        .collect();
    assert_eq!(
        named,
        [
            ("Empty", "Empty", NodeKind::Category),
            ("Music", "Music", NodeKind::Category),
            ("Stories", "Stories", NodeKind::Category),
            (".", "tree", NodeKind::Listing),
        ]
    );
    assert_eq!(
        titles(&tree.entries(".".into(), page(), None).unwrap().items),
        ["kołysanka"]
    );
    assert_eq!(
        tree.child_nodes(".".into(), page(), None).unwrap().nodes,
        []
    );

    let stories = tree.child_nodes("Stories".into(), page(), None).unwrap();
    assert_eq!(stories.nodes.len(), 1);
    assert_eq!(stories.nodes[0].key, "Stories/Strażak Sam");
    assert_eq!(stories.nodes[0].name, "Strażak Sam");
    assert_eq!(
        titles(&tree.entries("Stories".into(), page(), None).unwrap().items),
        ["Mól książkowy"],
        "a folder's entries are its audio files, without its folders"
    );
    let episodes = tree
        .entries("Stories/Strażak Sam".into(), page(), None)
        .unwrap()
        .items;
    assert_eq!(
        episodes[0].external,
        "Stories/Strażak Sam/01 Wielki pożar.mp3"
    );
    assert_eq!(
        episodes[0],
        source.get(episodes[0].external.clone(), None).unwrap()
    );
}

#[test]
fn a_tree_has_no_node_for_a_file_or_for_what_is_outside() {
    let root = library("tree-keys");
    let mut source = LocalFiles::new(&root);
    let tree = tree_of(&mut source);
    for key in ["kołysanka.ogg", "", "..", ".hidden", "Stories/..", "/"] {
        assert_eq!(
            tree.entries(key.into(), page(), None),
            Err(Error::NotFound),
            "'{key}' is no node"
        );
        assert_eq!(
            tree.child_nodes(key.into(), page(), None)
                .map(|page| page.nodes),
            Err(Error::NotFound),
            "'{key}' is no node"
        );
    }
    assert_eq!(
        tree.entries_by_prefix("Stories".into(), "m".into(), page(), None),
        Err(Error::NotSupported),
        "the core filters the entries itself"
    );
}

#[test]
fn a_tree_without_its_media_folder_is_out_of_reach() {
    let mut source = LocalFiles::new(folder("tree-gone").join("not there"));
    let tree = tree_of(&mut source);
    assert!(matches!(tree.roots(None), Err(Error::Unreachable(_))));
    assert!(matches!(
        tree.entries(".".into(), page(), None),
        Err(Error::Unreachable(_))
    ));
}
