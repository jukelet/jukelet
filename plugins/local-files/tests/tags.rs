//! The tags of local files (F-SRC-2): title, artist, picture, and a file read again when it changes.

use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::types::{Artwork, Error, ItemNumber};
use jukelet_plugin_local_files::LocalFiles;
use std::path::PathBuf;

/// A PNG of one pixel.
const PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 0,
    1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 13, b'I', b'D', b'A', b'T',
    0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0, 5, 0, 1, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0, 0,
    0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82,
];

/// An ID3v2.3 frame.
fn frame(id: &str, body: &[u8]) -> Vec<u8> {
    let mut frame = id.as_bytes().to_vec();
    frame.extend((body.len() as u32).to_be_bytes());
    frame.extend([0, 0]);
    frame.extend(body);
    frame
}

/// A text frame in UTF-16 with a byte-order mark, as taggers write Polish titles.
fn text(id: &str, value: &str) -> Vec<u8> {
    let mut body = vec![1, 0xff, 0xfe];
    for unit in value.encode_utf16() {
        body.extend(unit.to_le_bytes());
    }
    frame(id, &body)
}

/// An MP3 file of silence with an ID3v2.3 tag of these frames.
fn mp3(frames: &[Vec<u8>]) -> Vec<u8> {
    let tag: Vec<u8> = frames.concat();
    let size = tag.len() as u32;
    // The size of the tag is written seven bits a byte.
    let syncsafe = [
        (size >> 21) as u8 & 0x7f,
        (size >> 14) as u8 & 0x7f,
        (size >> 7) as u8 & 0x7f,
        size as u8 & 0x7f,
    ];
    let mut file = b"ID3\x03\x00\x00".to_vec();
    file.extend(syncsafe);
    file.extend(tag);
    // MPEG-1 Layer III frames of 128 kb/s at 44.1 kHz, 417 bytes each, holding nothing.
    for _ in 0..40 {
        let mut audio = vec![0xff, 0xfb, 0x90, 0x64];
        audio.resize(417, 0);
        file.extend(audio);
    }
    file
}

fn library(test: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("jukelet-tags-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn tagged() -> Vec<u8> {
    let mut picture = vec![0];
    picture.extend(b"image/png\0");
    picture.extend([3, 0]);
    picture.extend(PNG);
    mp3(&[
        text("TIT2", "Wielki pożar"),
        text("TPE1", "Strażak Sam"),
        text("TRCK", "3/12"),
        text("TPOS", "2"),
        frame("APIC", &picture),
    ])
}

#[test]
fn a_file_is_described_by_its_tags_and_hands_over_its_picture() {
    let root = library("tagged");
    std::fs::write(root.join("01.mp3"), tagged()).unwrap();
    std::fs::write(root.join("bare.mp3"), mp3(&[])).unwrap();
    let mut source = LocalFiles::new(&root);

    let item = source.get("01.mp3".into(), None).unwrap();
    assert_eq!(item.title, "Wielki pożar");
    assert_eq!(item.subtitle.as_deref(), Some("Strażak Sam"));
    assert_eq!(item.artwork, Some(Artwork::FromSource));
    // The third track of the second disc, as a series orders it (F-PRG-8).
    assert_eq!(
        item.number,
        Some(ItemNumber {
            disc: Some(2),
            track: 3
        })
    );
    // 40 frames of 1152 samples at 44.1 kHz.
    assert!(
        item.duration_ms
            .is_some_and(|ms| (1000..=1100).contains(&ms)),
        "{:?}",
        item.duration_ms
    );
    let picture = source.artwork("01.mp3".into(), None).unwrap();
    assert_eq!(
        (picture.media_type.as_str(), picture.bytes.as_slice()),
        ("image/png", PNG)
    );

    // A file without tags is named by its file name and has no picture.
    let bare = source.get("bare.mp3".into(), None).unwrap();
    assert_eq!(
        (
            bare.title.as_str(),
            bare.subtitle.clone(),
            bare.artwork.clone()
        ),
        ("bare", None, None)
    );
    assert_eq!(bare.number, None);
    assert_eq!(
        source.artwork("bare.mp3".into(), None),
        Err(Error::NotFound)
    );

    // The listing describes the item as `get` does.
    let roots = source.roots(None).unwrap();
    assert_eq!(
        roots.iter().find(|item| item.external == "01.mp3"),
        Some(&item)
    );
}

#[test]
fn a_file_whose_tags_change_is_read_again() {
    let root = library("changed");
    let path = root.join("story.mp3");
    std::fs::write(&path, tagged()).unwrap();
    let mut source = LocalFiles::new(&root);
    assert_eq!(
        source.get("story.mp3".into(), None).unwrap().title,
        "Wielki pożar"
    );
    std::fs::write(&path, mp3(&[text("TIT2", "Kot na drzewie")])).unwrap();
    let item = source.get("story.mp3".into(), None).unwrap();
    assert_eq!(item.title, "Kot na drzewie");
    assert_eq!(item.artwork, None);
}

/// A retag that keeps the file's size, as a tagger that writes into the tag's padding, is seen too.
#[test]
fn a_retag_of_the_same_size_is_read_again() {
    let root = library("same-size");
    let path = root.join("story.mp3");
    std::fs::write(&path, mp3(&[text("TIT2", "Wielki pożar")])).unwrap();
    let mut source = LocalFiles::new(&root);
    assert_eq!(
        source.get("story.mp3".into(), None).unwrap().title,
        "Wielki pożar"
    );
    std::fs::write(&path, mp3(&[text("TIT2", "Wielki poża!")])).unwrap();
    assert_eq!(
        source.get("story.mp3".into(), None).unwrap().title,
        "Wielki poża!"
    );
}

/// A picture larger than a picture file may be is not offered at all, so that no item says it has one it cannot give.
#[test]
fn a_picture_too_large_is_not_offered() {
    let root = library("large-picture");
    let mut picture = vec![0];
    picture.extend(b"image/png\0");
    picture.extend([3, 0]);
    picture.extend(PNG);
    picture.resize(picture.len() + 8 * 1024 * 1024, 0);
    std::fs::write(
        root.join("big.mp3"),
        mp3(&[text("TIT2", "Duży"), frame("APIC", &picture)]),
    )
    .unwrap();
    let mut source = LocalFiles::new(&root);
    let item = source.get("big.mp3".into(), None).unwrap();
    assert_eq!((item.title.as_str(), item.artwork), ("Duży", None));
    assert_eq!(source.artwork("big.mp3".into(), None), Err(Error::NotFound));
}

/// A link that leads out of the folder is not listed, and the file it leads to is not read.
#[cfg(unix)]
#[test]
fn a_link_out_of_the_folder_is_not_listed() {
    let outside = library("outside");
    std::fs::write(outside.join("private.mp3"), tagged()).unwrap();
    let root = library("linked");
    std::os::unix::fs::symlink(outside.join("private.mp3"), root.join("x.mp3")).unwrap();
    std::fs::write(root.join("own.mp3"), mp3(&[])).unwrap();
    let roots = LocalFiles::new(&root).roots(None).unwrap();
    let names: Vec<&str> = roots.iter().map(|item| item.external.as_str()).collect();
    assert_eq!(names, ["own.mp3"]);
}

#[test]
fn the_source_with_tagged_files_passes_the_source_suite() {
    let root = library("suite");
    std::fs::write(root.join("01.mp3"), tagged()).unwrap();
    std::fs::create_dir(root.join("folder")).unwrap();
    std::fs::write(root.join("folder").join("02.mp3"), tagged()).unwrap();
    jukelet_sdk::source::check(&mut LocalFiles::new(&root), "nowhere.mp3");
}
