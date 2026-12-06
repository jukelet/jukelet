# Jukelet – Plan of the demo in the browser

> Working plan, written 2026-12-06. It orders the work of [ADR 0037](adr/0037-demo-node-in-the-browser.md): the
> demo's node compiled to WebAssembly and shown on the project's website. It belongs to no milestone; it runs
> beside them. It is kept current: a pull request that finishes a row marks it, and a pull request that changes
> the order says why.

The work is done in **stages**, as the milestones' is ([`plan-0.4.md`](plan-0.4.md)). A stage is worked on in one
session of a coding agent, which starts from this document and from `AGENTS.md` and knows nothing else of earlier
sessions. Whatever a later stage needs to know is written here, not left in a conversation.

## 1. Where it starts

On 2026-12-06 (`main` at `a49c83d`) a spike on the branch `feat/browser-demo` ran the node in Chromium. What it
changed and what it showed is in the section "What was checked" of ADR 0037; in short:

- `jukelet-host` builds for `wasm32-unknown-unknown` with a feature `native` (default) around axum, tokio,
  rusqlite, ureq, rustls and the stream proxy; `getrandom` (0.3 and 0.4) and `jiff` need their browser backends on
  that target; the node reads the time of day through `web-time`, as `std::time` panics in a browser.
- A crate `crates/jukelet-web` with wasm-bindgen starts the node with a virtual surface, a simulated output and the
  four tunes of `cargo demo` as stations of the `radio` source, played from the page's own address; it answers
  `surface.press`, `playback.stop`, `surface.screen` and `playback.now-playing`, gives tiles by hash and has a tick.
- A page of the spike (not in the repository) showed the six keys, a press played "Twinkle, Twinkle" in the page's
  audio element; no error was in the console.
- The module: 12.4 MB built for release without `wasm-opt`, 3.0 MB with Brotli.

The same day the website's home page got the node behind its panel of 15 keys (repository `jukelet.org`, branch
`feat/live-deck`), at the owner's request. For it `crates/jukelet-web` was changed so that the page gives the
household (YAML) and a catalogue (JSON: a tree of folders and files, radio stations, and an emoji for an entry's
tile), and the page reports how far its player got and when it ended, so that a folder's queue goes on. Its tests
run on the native target, and CI lints it for `wasm32-unknown-unknown`, which also builds `jukelet-host` without
`native`. It still repeats the dispatch of `server.rs` for four operations (`surface.press`, `playback.stop`,
`surface.screen`, `playback.now-playing`).

## 2. Decisions the plan waits for

Only the owner decides these. A stage that depends on an open decision stops at it and asks. The numbers follow
the highest of all `docs/plan-*.md`, as section 2 of `plan-0.3.md` says.

| No. | Decision | Recommendation | Needed by | State |
|---|---|---|---|---|
| D198 | Accept ADR 0037 (the same `Node` in the browser, a feature `native` in `jukelet-host`, a crate `jukelet-web`) | Accept | A1 | decided by the owner on 2026-12-06: as recommended |
| D199 | How the WebUI reaches the node in the page: (1) a transport interface in the WebUI with an HTTP and WebSocket implementation and one that calls the module, chosen by the build; (2) a Service Worker that answers `/api/...` from the module, the WebUI unchanged | (1): a Service Worker cannot answer a WebSocket, so the stream would need a second path anyway, and (1) keeps the module out of the pages a node serves | B1 | decided by the owner on 2026-12-06: as recommended |
| D200 | Where the demo's tunes come from: (1) WAV files on the website, made by the build with the generator of `cargo demo` and offered as stations of the `radio` source, as in the spike; (2) a source of files held in the page's memory, made at start, with the paths of `cargo demo`, played from `blob:` addresses | (1) first: it ran in the spike and keeps the demo's configuration apart from the site only in its source; (2) when the demo has series or progress worth showing, which a station does not have | A2 | decided by the owner on 2026-12-06: (1), as the website built it: WAV files made by the website's build (its `scripts/tunes.mjs`, 22 public-domain melodies), offered by the page's library source rather than as stations |
| D201 | Whether the page's node keeps its state between visits (favourites, progress) in the browser's storage | Not at first: a reload starts the demo afresh, as `cargo demo` does | — | decided by the owner on 2026-12-06: as recommended |
| D202 | Where the website gets the module and the WebUI built with it: (1) the website's build builds them from the checkout of `docs-revision.txt`, with the tools pinned; (2) this repository's CI publishes them as an artifact of a release | (1): the documentation is built that way already, and nothing has to be published from here before a release exists | C1 | decided by the owner on 2026-12-06: as recommended |
| D203 | What the website's demo plays from others: (1) streams and recordings whose publishers allow other players, played by the visitor's browser straight from them: Radio Paradise and KEXP, LibriVox recordings (public domain), Hacker Public Radio (CC BY-SA 4.0), each named and linked under the panel; (2) only what the website synthesises itself | (1), after a line of consent from Radio Paradise and KEXP, whose terms speak of players but not of other websites. Not the BBC without its written permission: its terms (checked 2026-12-06) ask permission for any non-personal use, non-profit included, its podcasts need a licence, and its live stations are HLS, which Firefox does not play in an `<audio>` element. Not SomaFM, whose terms forbid third-party players | C1 | decided by the owner on 2026-12-06: as recommended; the consent of Radio Paradise and KEXP is still to be asked before the site is published |

## 3. Stages

Rows are finished in order inside a stage; B can start when A1 is merged.

### A. The node in the browser

- **A1** `jukelet-host` with the feature `native`; the clock through `web-time`; the HTTPS client's absence said
  without `native`; the dispatch of an operation's name to `Node` moved out of `server.rs` so that the server and
  `jukelet-web` share it; `crates/jukelet-web` with the demo's configuration. Tests: the dispatch's (native, as
  part of `jukelet-host`'s), a test of `jukelet-web` on the native target that starts its node, presses a key and
  reads what plays; CI builds `jukelet-host` without `native` and `jukelet-web` for `wasm32-unknown-unknown`, and
  runs `cargo deny check`. No thread is started on the browser's path: what does (the picture reader, HTTP actions,
  speech, the connectivity probe) is listed with what keeps it off that path. In part, in jukelet#205 (merged
  2026-12-06): the feature `native`, taken by the crates that need it; `web-time`; `crates/jukelet-web` with tests
  on the native target; CI's lint of it for `wasm32-unknown-unknown`, which builds the host without `native`.
  Left: the shared dispatch (`jukelet-web` still repeats four operations), the HTTPS client's absence said, and
  the list of threads.
- **A2** The tunes as D200 decides, and the configuration of the browser's demo shared with `cargo demo` where it can
  be (the screens, the profile, the surface). The tunes are done as D200 decided, in jukelet.org#3 (merged
  2026-12-06). Left: the website's household (`src/assets/node/household.yaml` there) is its own, not shared with
  `cargo demo`.
- **A3** The size of the module: release profile for size (`opt-level`, LTO, `wasm-opt`), measured and recorded here
  with the browser's start time. Open.

### B. The WebUI on the module

- **B1** The transport as D199 decides; a build of the WebUI for the page; its end-to-end tests run once against the
  module as they run against `cargo demo`, for the screens the demo has. Open.
- **B2** What the page's demo does not have (sign-in, HTTP actions, webhooks, the panel's parts that edit files) is
  said where the WebUI would offer it, not left to fail. Open.

### C. On the website

- **C1** The website's build (repository `jukelet.org`) builds the module and the WebUI as D202 decides and serves
  them under one path, with the tunes; its browser tests press a key and see the tune start. The website's
  headers keep working for WebAssembly (a `Content-Security-Policy`, if one is added, needs `'wasm-unsafe-eval'`).
  The module, the tunes and the home page's panel on it: jukelet.org#3 (merged 2026-12-06). Left: the WebUI, after
  stage B.
- **C2** The page "Try the local demo" links to the demo in the page, and says what differs from a node at home.
  Open.

## 4. Runs and measurements

Each is recorded with its date, the browser and its version, and the machine.

- 2026-12-06, spike: Chromium of Playwright on macOS (Apple silicon); module loaded in about 150 ms, node started
  in about 215 ms from the page's start, from `http://127.0.0.1`.
- 2026-12-06, the website's panel: the same browser and machine. The home screen of the website's household (14
  tiles, 60 KB of PNG) taken in Node.js 20 in 143 ms; before the first press the page fetched none of the module;
  at the first press 12.5 MB of module, the node started and handed the press on; a folder's queue went on to the
  next tune when the audio element ended; play and pause, a favourite, a station of Radio Paradise, a LibriVox
  recording and a Hacker Public Radio episode played. Not tried: Firefox, Safari, a phone, a slow network.
