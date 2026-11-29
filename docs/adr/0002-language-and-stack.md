# 0002. Language and stack

- Status: proposed (two hardware checks outstanding, see "Evidence still missing")
- Date: 2026-11-29
- Requirements: A-4, NF-PLAT-1, NF-PLAT-4, NF-PERF-1, OSS-1, OSS-4, V-7; decisions Q-04, Q-10

## Context and problem statement

One domain and application core must run on Linux (ARM64 and x86_64), macOS and Windows for 1.0, and after 1.0 on
ESP32-S3 and ESP32-P4 (NF-PLAT-4). The plugin model, data store and libraries must allow that from the first
commit, and CI must check it (OSS-4). The team for the first year is one person with AI agents (Q-04). The licence
is not chosen yet, so linked dependencies must be compatible with both MIT and Apache-2.0; MPL-2.0 is tolerated
and GPL components may run only as separate processes (Q-10).

## Decision drivers

1. The same core source on Linux and on ESP32-S3/P4.
2. Libraries for Stream Deck, Sonos/UPnP, audio, text-to-speech.
3. A plugin model that isolates third-party code (F-PLG-4).
4. Feedback within 100 ms on a Raspberry Pi 4 and months without a restart (NF-PERF-1, NF-REL-1).
5. Ease of contribution and longevity.

## Considered options

| | Rust | Go | Python | TypeScript (Node) | C++ |
|---|---|---|---|---|---|
| Same core on ESP32 | Yes: `no_std` crates build for both; esp-hal 1.x is maintained by Espressif and lists S3 and P4 | No: TinyGo is a different compiler with a reduced library; P4 support was merged after 0.44.0; no USB host | No: MicroPython is a different runtime with a different library | Partly: small JS engines exist for ESP32 (Moddable), but Node code does not run on them | Yes: ESP-IDF is C/C++ |
| Device and service libraries | Stream Deck crate (MPL-2.0, 0.14.0), Sonos crates, hidapi; fewer than Python | Stream Deck libraries stale since 2023 | Best: SoCo, python-elgato-streamdeck, spotipy (all used by the PoC) | Very good Stream Deck library (7.9.0, also WebHID) | hidapi and vendor SDKs; little for Sonos |
| Sandboxed plugins | Wasmtime is a Rust library with the Component Model at its first support tier | Possible through other runtimes; no Component Model host | In-process imports are the norm | In-process or worker threads | Possible with WAMR, which has no Component Model |
| Performance and footprint | Prototype: 0.5–1.2 ms per tile; no runtime, no garbage collector | Good; garbage collector | PoC: 2.7 ms per tile; high memory on small devices | Good; high memory | Best |
| Contribution | Steeper learning curve; strong tooling; safe by default | Easy | Easiest | Easy, largest pool | Hard to review for memory safety |
| Longevity | Stable language with editions; single static binary | Stable | Interpreter and dependency drift on devices | Fast-moving ecosystem | Stable |

Sources (all checked 2026-11-29): esp-hal 1.2.3 of 2026-11-26 and its chip matrix (github.com/esp-rs/esp-hal);
TinyGo 0.44.0 changelog; MicroPython 1.29.0; Wasmtime 51.0.0 stability tiers (docs.wasmtime.dev); WAMR issue 2126;
crates.io, PyPI and npm registries for library versions; the Rust prototypes' README of 2026-11-28.

## Decision outcome

**Rust for the core, the hosts and first-party plugins. TypeScript for the WebUI. WebAssembly components for
third-party plugins, written in any language that can produce one.**

- **Core**: Rust, stable toolchain. The portable crates are `no_std` + `alloc` and free of I/O (ADR 0003).
- **Host for Linux, macOS, Windows**: Rust with the Tokio runtime, an embedded HTTP and WebSocket server, SQLite
  (ADR 0006) and Wasmtime (ADR 0004). One static binary per platform.
- **WebUI**: TypeScript with Svelte, built with Vite into static files that the host binary embeds and serves
  (NF-OFF-7). The framework was chosen for small output (the same pages are served by a Raspberry Pi Zero 2 W and
  later, reduced, by an ESP32) and for component-level accessibility; the tile images come from the core's
  renderer (ADR 0022), so the framework draws no tiles.
- **Plugins**: a contract defined in WIT (ADR 0004). The SDK is Rust first; other guest languages are documented as
  they are verified.
- **Reference of last resort**: where no adequate Rust library exists, the protocol is implemented in the plugin
  from the vendor's documentation (Elgato publishes the Stream Deck HID protocol; UPnP is a public standard)
  instead of binding a library from another language.

### Why not the others

- **Python** is where the PoC and the best device libraries are, and it is the easiest to contribute to. It
  cannot share code with an ESP32 and is the heaviest on a 512 MB device. Rewriting the core for Embedded later
  would mean two cores, which NF-PLAT-4 forbids.
- **Go** has the easiest concurrency and deployment, but TinyGo is not Go for this purpose: different standard
  library coverage, no USB host, and the device libraries are stale.
- **TypeScript on Node** has the best Stream Deck library and one language for core and WebUI. It has no path to
  the ESP32 core and a large memory footprint.
- **C++** reaches every target. Review cost for memory safety with outside contributors and a one-person team is
  the reason against it; the plugin and web tooling are also weaker.

### Consequences

- One language from the domain to the firmware; the compiler enforces layer boundaries through crate
  dependencies (A-1).
- Fewer ready-made device libraries than in Python. Planned own work: a Stream Deck protocol crate that is
  independent of the USB transport (so the same code serves hidapi on a host and USB host on ESP32), and a Sonos
  control layer on top of an existing or own UPnP client.
- A smaller contributor pool for the core. Mitigations: demo mode, plugins in other languages, and a WebUI in a
  mainstream web stack.
- The Stream Deck crate is MPL-2.0 and links the C library hidapi; both are acceptable under Q-10 for the host.
- Local text-to-speech engines are GPL-3.0 (Piper 1.8.0 embeds espeak-ng) and therefore run as a separate,
  optional process (ADR 0021).

## Evidence still missing

The Rust prototypes proved less than the requirements say (`open-questions.md` section 1.2). Before this ADR is
accepted, three throwaway checks are run and their results appended here:

1. Sonos: play a file, a radio stream and a Spotify item on the real speaker and receive transport events.
2. Stream Deck: read keys and upload a full screen of images on a real device; measure the upload time against the
   300 ms screen-transition budget.
3. Portability: build a minimal `no_std` crate containing a domain type, the layout function and the tile
   renderer for `riscv32imafc-unknown-none-elf` and `xtensa-esp32s3-none-elf` in CI.

If check 3 fails for the renderer's dependencies, the Embedded variant gets a reduced renderer behind the same
interface (ADR 0022); if checks 1 or 2 fail in Rust, the affected plugin is the place to change, not the core
language.

## Reversibility

The language of the core is the most expensive decision in the project to reverse. The plugin contract (WIT) and
the application API (HTTP and WebSocket) are language-neutral, which keeps plugins and clients valid if the core
were ever rewritten. The WebUI framework can be replaced without touching the core.
