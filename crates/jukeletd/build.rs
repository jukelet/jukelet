//! Compiles the pages of the WebUI into the program when asked to.
//!
//! A program that is installed carries its pages inside itself: one file to copy, nothing beside it (ADR 0002).
//! During development that would make every Rust build depend on Node.js, so it is asked for:
//!
//! ```sh
//! (cd webui && npm ci && npm run build)
//! JUKELET_EMBED_PAGES=1 cargo build --release --package jukeletd
//! ```
//!
//! Without the variable the program has no pages inside and looks for `webui/dist` in the clone it was built
//! from.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo::rerun-if-env-changed=JUKELET_EMBED_PAGES");
    println!("cargo::rustc-check-cfg=cfg(embedded_pages)");
    let out =
        PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR")).join("pages.rs");
    let mut list = String::from("&[\n");

    if std::env::var_os("JUKELET_EMBED_PAGES")
        .is_some_and(|value| !value.is_empty() && value != "0")
    {
        let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../webui/dist");
        println!("cargo::rerun-if-changed={}", dist.display());
        let mut files = Vec::new();
        collect(&dist, &dist, &mut files);
        files.sort();
        if !files.iter().any(|(name, _)| name == "index.html") {
            println!(
                "cargo::error=JUKELET_EMBED_PAGES is set and {} has no index.html; build the WebUI first: \
                 (cd webui && npm ci && npm run build)",
                dist.display()
            );
            return;
        }
        for (name, path) in &files {
            let _ = writeln!(
                list,
                "    ({name:?}, include_bytes!({:?}) as &[u8]),",
                path.display().to_string()
            );
        }
        println!("cargo::rustc-cfg=embedded_pages");
    }

    list.push(']');
    std::fs::write(out, list).expect("the list of pages can be written");
}

/// Every file below `folder`, with its path below `root` written with `/`.
fn collect(root: &Path, folder: &Path, files: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(root, &path, files);
        } else if let Ok(relative) = path.strip_prefix(root) {
            let parts: Vec<String> = relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            let absolute = path.canonicalize().unwrap_or_else(|_| path.clone());
            files.push((parts.join("/"), absolute));
        }
    }
}
