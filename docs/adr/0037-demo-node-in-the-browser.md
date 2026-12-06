# 0037. The demo's node runs in the visitor's browser

- Status: accepted (2026-12-06, by the project owner)
- Date: 2026-12-06
- Requirements: NF-DEV-1, NF-DEV-2, NF-SEC-8; ADR 0002, ADR 0003, ADR 0007, ADR 0008, ADR 0019, ADR 0025

## Context and problem statement

The demo (NF-DEV-1) is a real node with a virtual control surface, a simulated output and generated tunes,
started with `cargo demo`. Trying it needs Git, Rust, Node.js and the platform's build tools, and some minutes of
building. The project's website (jukelet.org, a separate repository allowed by ADR 0019) can only say how to build
it. The owner asked on 2026-12-06 that the website show the demo itself: the program compiled to WebAssembly and
running in the page.

NF-SEC-8 rules out the other way to show it: a node of the project on the internet that visitors control. A demo
on the website must therefore run in the visitor's browser, and the website must stay static files.

The portable crates were built for this possibility (ADR 0003): on 2026-12-06 `jukelet-domain`, `jukelet-core`,
`jukelet-api`, `jukelet-render`, `jukelet-plugin-api` and `jukelet-plugin-simulators` passed `cargo check` for
`wasm32-unknown-unknown` unchanged. What is not portable is the host: `jukelet-host` (about 19,500 lines) holds the
node (`Node`, about 9,000 lines of `node.rs` and `node/api.rs`) together with the HTTP and WebSocket server (axum,
tokio), SQLite, the HTTPS client (ureq, rustls) and the stream proxy. The core alone is not a demo: what turns
the core's effects into a screen, a played item and the API's answers is in `Node`.

## Decision drivers

- The demo in the page must behave as the demo that `cargo demo` starts, and must not drift from it as the node
  grows; a second implementation of the node's API would.
- The website stays static files; nothing of the project answers a visitor's requests (NF-SEC-8).
- Hosts on Linux, macOS and Windows must not change behaviour or lose anything for it.
- The size of what a visitor downloads.

## Considered options

1. **The same `Node` in the browser.** The parts of `jukelet-host` that need an operating system go behind a
   feature `native`, on by default. A new host crate, `jukelet-web`, compiles the node without it to WebAssembly
   with wasm-bindgen, gives it the demo's plugins and calls it from the page instead of HTTP. The WebUI gets a
   second transport that calls the module in the page.
2. **A small host of its own for the browser**, on the core and the simulators, with a fixed configuration, that
   implements the operations the WebUI uses.
3. **No node in the page**: recordings of the demo (pictures, a video) on the website.

## Decision outcome

Option 1.

### What was checked

A spike on 2026-12-06 (branch `feat/browser-demo`, not merged) took this way and ran the node in Chromium through
Playwright:

- With axum, tokio, rusqlite, ureq, rustls and the stream proxy behind `native`, and the HTTPS client's functions
  answering "this node has no HTTPS client" without it, `jukelet-host` builds for `wasm32-unknown-unknown`. Two
  crates of the build need their browser backend switched on for that target: `getrandom` 0.3 and 0.4 (`wasm_js`,
  Web Crypto) and `jiff` (`js`).
- A node built so panics at its start: `std::time::SystemTime::now` and `Instant::now` panic on
  `wasm32-unknown-unknown`. Read through `web-time` 1.1 (MIT OR Apache-2.0), which is the standard library's own
  types on other systems and the browser's clock in a browser, the node starts. Where a time is compared with a
  file's (the cache, speech, pictures) the standard library stays, as files exist only on native hosts.
- The page started the node in about 215 ms after the module was loaded (about 150 ms), showed its six keys as the
  renderer drew them, a press of the first key answered 200, the output's state became `playing` and the page's
  audio element played the tune from the website's own address.
- The module is 12.4 MB built for release without `wasm-opt`, 3.0 MB with Brotli; of that, 2.4 MB are the
  renderer's fonts before compression. Smaller builds were not tried.

A second check the same day put the website's own panel of 15 keys on the node: a household and a catalogue
written by the website (a tree of genres, radio stations, podcasts and stories), the website's audio element as the
output, and the home screen taken beforehand by the website's build from the same module run in Node.js, so that
the module is downloaded only at the first press. The queue of a folder, play and pause, favourites and a radio
station worked in Chromium; the details are in the plan's section 4.

Not checked: the WebUI on the module, threads (the picture reader, HTTP actions, speech and the connectivity probe
start threads, which a browser has not; none of them ran in the spike's configuration), Firefox and Safari, phones.

### Shape

- **`jukelet-host`** gets a feature `native`, on by default, for what needs an operating system: the server, the
  stream proxy, SQLite and the HTTPS client. Without it the HTTPS client fails every request at once and says why.
  Nothing changes for a host built with default features. The time of day is read through `web-time`.
- **`jukelet-web`** (`crates/jukelet-web`, ADR 0019) is a host for a web browser: a library compiled to
  WebAssembly that starts a node with the household and the catalogue the page gives it, and the plugins it needs
  (the simulated output, the virtual surface, `radio`, and `demo-library`, a fixed tree of folders and files at
  addresses the catalogue names), and exposes to the page the API's operations by name, with the same JSON as
  ADR 0007, the tiles' images by hash, a tick that lets time pass and gives the messages a stream subscriber would
  get, and what the output was handed, so that the page plays it and says how far it got and when it ended. It
  answers the operations through the same functions of `Node` as the HTTP server does; where the server's dispatch
  of a name to a function is needed by both, it is moved out of `server.rs` so that both use one.
- **The WebUI** reaches the node through a transport: HTTP and WebSocket as now, or the module in the page. The
  build chooses; the pages served by a node never contain the module.
- **The website** serves the WebUI built with the module, the module and the demo's tunes as static files.
- **Capabilities** (ADR 0008): the browser's node declares only what it has: `webui.panel`, no USB, multicast, local
  audio output, local speech, stream proxy, persistent cache or self-update.
- **Support** (ADR 0025): the browser is not a platform of the support tiers. The demo in the page is a showcase;
  a problem that occurs only there does not block a release.

### Consequences

- The demo in the page is the node of the release it was built from, with every rule, gesture and rendering of the
  core and the host; a change to the node reaches it with the next build.
- `jukelet-host` must keep building without `native` for `wasm32-unknown-unknown`; CI checks it, as it checks the
  core for its targets.
- Code of the node that starts a thread or reads the clock directly breaks the browser's node. A thread is started
  only by what the browser's node does not use, or behind a choice of the host; the clock is read through
  `web-time` or the node's `Clock`.
- New dependencies for the browser only: `wasm-bindgen` and what it brings, `web-time` everywhere (on native hosts
  it re-exports the standard library). All are MIT OR Apache-2.0 and pass `cargo deny check` (ADR 0026), to be run
  with the first pull request.
- Nothing of the project listens on the internet: the browser's node has no server, and its requests go to the
  website's own address for the tunes. HTTP actions and webhooks are not available in it.
- The website's build needs Rust, the `wasm32-unknown-unknown` target and the wasm-bindgen command-line tool in the
  version of `Cargo.lock`, besides Node.js and mdBook.

### Rejected options

- **A small host of its own** repeats the node's API (about 1,700 lines of `node/api.rs`) and what is behind it;
  the demo on the website would show something other than Jukelet, and would drift further with every release.
- **Recordings** show the demo but do not let anyone press a key; they also age with every change of the screens.

## Reversibility

The feature `native` and `jukelet-web` can be removed without touching the core or a native host. The WebUI's
transport is an interface with two implementations; the HTTP one is what it is today.
