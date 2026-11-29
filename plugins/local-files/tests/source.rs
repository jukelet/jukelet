//! The local-files source over a real folder.

use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::types::{Error, Item, LocalFile, Page, PlayableForm};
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
            "Bajki/Strażak Sam/01 Wielki pożar.mp3",
            "Bajki/Strażak Sam/02 Kot na drzewie.mp3",
            "Bajki/Strażak Sam/10 Finał.mp3",
            "Bajki/Strażak Sam/cover.jpg",
            "Bajki/Mól książkowy.m4a",
            "Bajki/.DS_Store",
            "Muzyka/Kind of Blue/1 So What.FLAC",
            "Muzyka/notes.txt",
            "kołysanka.ogg",
            ".hidden/secret.mp3",
        ],
    );
    fs::create_dir_all(root.join("Pusty")).unwrap();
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
        )
        .unwrap()
        .items
}

#[test]
fn it_passes_the_source_suite() {
    let root = library("suite");
    jukelet_sdk::source::check(&mut LocalFiles::new(&root), "Bajki/no such file.mp3");
    jukelet_sdk::source::check(&mut LocalFiles::new(folder("suite-empty")), "anything.mp3");
}

#[test]
fn folders_open_and_audio_files_play() {
    let root = library("listing");
    let mut source = LocalFiles::new(&root);

    let roots = source.roots().unwrap();
    assert_eq!(titles(&roots), ["Bajki", "kołysanka", "Muzyka", "Pusty"]);
    assert_eq!(
        roots[0],
        Item {
            external: "Bajki".into(),
            title: "Bajki".into(),
            playable: false,
            has_children: true
        }
    );
    assert_eq!(
        roots[1],
        Item {
            external: "kołysanka.ogg".into(),
            title: "kołysanka".into(),
            playable: true,
            has_children: false
        }
    );
    assert!(
        !roots[3].has_children,
        "an empty folder has nothing to open"
    );

    // Numbers in names count as numbers, and what is not audio is not offered.
    let episodes = all(&mut source, "Bajki/Strażak Sam");
    assert_eq!(
        titles(&episodes),
        ["01 Wielki pożar", "02 Kot na drzewie", "10 Finał"]
    );
    assert_eq!(
        episodes[0].external,
        "Bajki/Strażak Sam/01 Wielki pożar.mp3"
    );
    assert_eq!(
        titles(&all(&mut source, "Bajki")),
        ["Mól książkowy", "Strażak Sam"]
    );
    assert_eq!(titles(&all(&mut source, "Muzyka")), ["Kind of Blue"]);
    assert_eq!(
        titles(&all(&mut source, "Muzyka/Kind of Blue")),
        ["1 So What"],
        "the extension may be upper case"
    );
}

#[test]
fn a_file_is_offered_as_a_local_file_with_its_full_path() {
    let root = library("forms");
    let mut source = LocalFiles::new(&root);
    let forms = source.forms("Bajki/Mól książkowy.m4a".into()).unwrap();
    let [PlayableForm::LocalFile(LocalFile { path })] = forms.as_slice() else {
        panic!("one local file: {forms:?}")
    };
    assert!(Path::new(path).is_absolute());
    assert_eq!(
        fs::canonicalize(path).unwrap(),
        fs::canonicalize(root.join("Bajki/Mól książkowy.m4a")).unwrap()
    );
    assert_eq!(
        source.forms("Bajki".into()),
        Ok(vec![]),
        "a folder is opened, not played"
    );
}

#[test]
fn what_is_added_later_appears() {
    let root = library("changes");
    let mut source = LocalFiles::new(&root);
    assert_eq!(source.get("nowa.mp3".into()), Err(Error::NotFound));
    touch(&root, &["nowa.mp3", "Pusty/pierwsza.mp3"]);
    assert_eq!(source.get("nowa.mp3".into()).unwrap().title, "nowa");
    assert!(source.get("Pusty".into()).unwrap().has_children);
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
        "Bajki/../../escape-outside/private.mp3",
        "Bajki/..",
        "",
        ".",
        "/",
        ".hidden/secret.mp3",
        "Bajki/.DS_Store",
        "Bajki/Strażak Sam/cover.jpg",
        "Muzyka\\Kind of Blue",
        // On a file system that ignores case these open the same files; they are still not their identifiers.
        "bajki",
        "BAJKI/Mól książkowy.m4a",
        "Bajki/mól książkowy.M4A",
        absolute.as_str(),
    ];
    for id in attempts {
        assert_eq!(source.get(id.into()), Err(Error::NotFound), "get {id:?}");
        assert_eq!(
            source.forms(id.into()),
            Err(Error::NotFound),
            "forms {id:?}"
        );
        let page = Page {
            cursor: None,
            limit: 10,
        };
        assert_eq!(
            source.children(id.into(), page),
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
    std::os::unix::fs::symlink(root.join("kołysanka.ogg"), root.join("Bajki/kołysanka.ogg"))
        .unwrap();

    let mut source = LocalFiles::new(&root);
    assert_eq!(source.forms("link.mp3".into()), Err(Error::NotFound));
    assert_eq!(source.get("Albums".into()), Err(Error::NotFound));
    assert_eq!(
        source.forms("Albums/track.mp3".into()),
        Err(Error::NotFound)
    );
    assert!(source.forms("Bajki/kołysanka.ogg".into()).is_ok());
}

#[test]
fn a_folder_that_is_missing_is_reported_not_guessed() {
    let mut source = LocalFiles::new(folder("missing").join("not-there"));
    assert_eq!(source.roots(), Err(Error::NotFound));
}
