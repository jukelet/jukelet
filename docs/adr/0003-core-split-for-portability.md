# 0003. Core split for portability to ESP32

- Status: accepted (2026-11-29, by the project owner)
- Date: 2026-11-29
- Requirements: A-1, A-2, A-3, A-7, NF-PLAT-4, NF-PLAT-6, OSS-4, NF-TEST-1, F-NODE-3

## Context and problem statement

The Embedded variant must run "the same domain and application core as on Linux" (NF-PLAT-4), and CI must check
from day one that the portable part compiles for an ESP32 target (OSS-4). Layer boundaries must be enforced by
tooling (A-1). Rust on ESP32 offers two routes, as checked on 2026-11-29:

- **esp-hal**, `no_std`, maintained by Espressif, 1.2.3; S3 and P4 (P4 chip revision 3.0 or later) are listed;
  Wi-Fi support (esp-radio) is in beta and needs the `unstable` feature; the P4 has no radio of its own.
- **esp-idf crates**, `std` on top of ESP-IDF, community-maintained ("Espressif puts little to no paid developer
  time"), Tier 3 targets, nightly toolchain with `-Zbuild-std`; their CI currently pins a nightly from 2026-10-19
  because newer ones cannot build `std`.

Neither should be something the core depends on.

## Decision drivers

- The core must not care which async runtime, network stack or storage runs underneath.
- The portability check in CI must be cheap and must not need the Espressif toolchain for the main target.
- Domain tests must run without any dependency (NF-TEST-1).
- Rule simulation, replay and multi-node merging want a deterministic core.

## Considered options

1. A `std` core using Tokio, with ESP-IDF `std` on the device.
2. A `no_std` core written against async traits, run by Tokio on hosts and by Embassy on devices.
3. A `no_std` core without I/O: a state machine that takes commands and events and returns events and *effects*
   for the host to execute.

## Decision outcome

Option 3.

### Crates and their rules

| Crate | Contents | May depend on | `no_std` |
|---|---|---|---|
| `jukelet-domain` | Entities, value types, identifiers, pure functions: cascade resolution, layout resolution, rule evaluation, playback resolution, series derivation, merge rules | `alloc`, serialisation | Yes |
| `jukelet-core` | Application core: command and query handlers, the event bus, session and navigation state machines, service orchestration; defines effects and ports | `jukelet-domain` | Yes |
| `jukelet-render` | Tile description → pixels (ADR 0022) | `jukelet-domain` | Yes |
| `jukelet-api` | Types of the application API: commands, queries, events, errors; the source for OpenAPI, AsyncAPI and JSON Schema | `jukelet-domain` | Yes |
| `jukelet-plugin-api` | The plugin contract in WIT and the Rust traits generated from it (ADR 0004) | `jukelet-api` | Yes |
| `jukelet-host` | Tokio runtime, HTTP and WebSocket server, storage, Wasmtime, plugin supervisor, file server, stream proxy | everything above, `std` | No |
| `jukeletd`, `jukelet` (CLI), `jukelet-mcp` | Binaries | `jukelet-host`, `jukelet-api` | No |
| `jukelet-plugin-*` | First-party plugins; each split into a portable protocol part and a host transport where the device allows | `jukelet-plugin-api` | Per plugin |
| `jukelet-firmware` (after 1.0) | ESP32 host: executor, network, flash storage, linked plugins | portable crates | Yes or ESP-IDF `std` |

### How the core runs

- The core is driven by one loop: `step(input) → outputs`. An input is a command (from the API, a surface or a
  rule) or an event (from a plugin, a timer, the time service). Outputs are domain events, published on the bus
  (A-2), and **effects**: requests such as "output X: play this plan", "store this batch", "render and send these
  tiles to surface Y", "call plugin action Z", "wake me at T".
- The host executes effects, concurrently and with timeouts, and feeds results back as inputs. A slow or hanging
  plugin delays only its own result; the loop never waits (PoC lesson: actions never block the device thread).
- The core reads time only from inputs, so a run is reproducible: the same inputs give the same outputs. Tests,
  the simulators, rule simulation (F-RULE-6) and replay for debugging use this directly.
- Services (A-7) are ports whose calls are effects; plugins and rules reach them through the same handlers as the
  API.

### Enforcement (A-1)

- Crate dependencies express the layers; the compiler rejects a domain crate that imports a host crate.
- Portable crates carry `#![no_std]` and CI runs `cargo check` for them on `riscv32imafc-unknown-none-elf`
  (the ESP32-P4 target of esp-hal) and `xtensa-esp32s3-none-elf` (through the Espressif toolchain action). This
  is the OSS-4 check; it needs no firmware.
- A workspace test reads the dependency graph and fails on forbidden edges (for example a plugin depending on
  `jukelet-host`), and `cargo-deny` rejects licences outside the rule of Q-10.
- In the WebUI, an import-boundary lint keeps views from reaching into the API client's internals.

### Consequences

- The firmware can choose esp-hal or ESP-IDF at the Embedded milestone without touching the core; the more
  fragile `std` route is not a dependency of the project today.
- A deterministic core makes the test pyramid cheap: most scenario tests are core tests with scripted inputs.
- Effects add indirection: every side effect is a value and a later input. Handlers that would be three lines of
  `await` become two steps. This is the main cost and is paid in the core only.
- `no_std` + `alloc` restricts dependencies of the portable crates; each addition is checked by the CI build for
  the two embedded targets.

### Rejected options

- **`std` core with Tokio**: simplest today; ties the Embedded variant to the community-maintained `std` route
  and to nightly toolchains, and leaves the core non-deterministic.
- **Async traits over two executors**: workable, but `Send` bounds, cancellation and timer semantics differ
  between Tokio and Embassy, and those differences would leak into the core.

## Reversibility

Moving code between portable and host crates is cheap. Abandoning the effect model would rewrite the application
core; the domain crate and the API types would survive.
