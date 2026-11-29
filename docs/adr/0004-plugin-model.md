# 0004. Plugin model

- Status: accepted (2026-11-29, by the project owner)
- Date: 2026-11-29
- Requirements: V-3, F-PLG-1 to F-PLG-6, F-BEH-4, F-RULE-0, NF-PLAT-4, NF-SEC-1, A-6, A-7; decisions Q-08, C-09

## Context and problem statement

Everything that depends on an external service or device is a plugin, including the integrations shipped with the
project (V-3). A failing or hanging plugin must not stop the core (F-PLG-4); plugins are installed, updated and
disabled without a restart (F-PLG-5); they declare permissions (F-PLG-3); and the Embedded variant must still be
possible (NF-PLAT-4). The owner agreed (Q-08) that "plugin" means the same contract, not necessarily the same
sandbox.

## Decision drivers

- A malicious or buggy community plugin must not read other plugins' secrets, the history or the file system.
- A plugin author should ship one artefact for all platforms.
- Device plugins need USB or raw network access; service plugins need rate-limited HTTP.
- The contract must be expressible on ESP32 for linked plugins.

## Considered options

| | WebAssembly components | Separate processes with RPC | In-process native libraries | Embedded scripting (Lua, JS) |
|---|---|---|---|---|
| Isolation | Memory-safe sandbox; only granted host interfaces exist | Process boundary; full user rights unless sandboxed by the OS, differently on each OS | None | Sandbox of the interpreter |
| A hang or crash | Trapped or interrupted by the host | Killed by the supervisor | Takes the core down | Interrupted |
| Author's artefact | One `.wasm` for all platforms | One binary per OS and architecture, or an interpreter on the device | One per OS and architecture | Source |
| Languages | Rust, TinyGo, Python (componentize-py), JS (experimental) | Any | C ABI | One |
| Device access | Through host-provided interfaces | Direct | Direct | Through host functions |
| Small devices | Wasmtime on ARM64 Linux is Tier 2; no Component Model runtime for ESP32 today | Heavy on 512 MB; impossible on ESP32 | Fine | Possible |
| Contract definition | WIT, typed, versioned | An IDL of our choice | Headers | Ad hoc |

Sources checked 2026-11-29: Wasmtime 51.0.0 tiers (Component Model Tier 1; aarch64 Linux, `no_std` and the Pulley
interpreter Tier 2); WASI 0.2.0 (2024-04-24) and 0.3.0 (2026-06-11); WAMR 2.4.6 without the Component Model
(issue 2126); componentize-py 0.25.1; ComponentizeJS 0.24.0 "experimental". Precedents: Home Assistant, Music
Assistant, Mopidy and StreamController load plugins in-process; OpenDeck runs them as child processes.

## Decision outcome

**One contract defined in WIT, with two hosting modes.**

- **Linked** plugins are Rust crates that implement the traits generated from the contract and are compiled into
  the binary or firmware. They are trusted. First-party plugins may be linked; the Embedded variant has only
  linked plugins.
- **Sandboxed** plugins are WebAssembly components loaded at runtime by Wasmtime on the Full and Lite variants.
  Community plugins are always sandboxed.

Both pass the same contract tests (NF-TEST-1), so a first-party plugin can be moved between modes.

### Contract

- The package `jukelet:plugin` contains one WIT interface per extension point (F-PLG-1) and one per host service.
  A plugin's world exports the extension points it implements and imports the host interfaces it uses. The draft
  is in `docs/plugin-api.md`.
- Calls into a plugin are requests with a deadline; a plugin delivers events (device input, playback state,
  discovery results) through a host-provided sink. From the core's side every plugin call is an effect
  (ADR 0003), so a slow plugin delays only its own result.
- **Versioning** (F-PLG-2): the package version follows semver. The host supports the current and the previous
  major version. An interface is marked deprecated for at least one minor release before removal in the next
  major. A plugin declares the range it was built against.
- The first interfaces target WASI 0.2 with host-managed concurrency. WASI 0.3's native async is evaluated before
  the 1.0 freeze of the plugin API.

### Manifest (F-PLG-3)

A plugin package is an archive with the component, a manifest, translations, icons and optional WebUI assets. The
manifest declares:

- identity, version, authors, licence, compatible plugin-API range, dependencies on other plugins;
- the extension points provided;
- **permissions**, each mapping to host interfaces that are linked only if granted: outbound network (host
  allowlist), LAN discovery, USB/HID device classes, serial ports, files (named directories), own secrets, history
  access (read, per profile), periodic jobs, speech, announcements;
- **required host capabilities** (C-09), for example `net.multicast`, `usb.hid`, `audio.local-output`; the
  platform variants a plugin runs on are derived from these;
- its configuration schema (JSON Schema), behaviours, rule triggers, predicates and effects it registers.

Permissions are shown before installation; installing or widening permissions needs the administrator permission
and, when requested through MCP, a confirmation outside the conversation (F-MCP-7).

### Host services for plugins (A-6, A-7)

- **HTTP client** with per-plugin and per-host rate limits, retries with back-off, response caching and a circuit
  breaker. Service plugins have no other way to the network, so A-6 is enforced by construction.
- **Sockets** for LAN protocols, limited to private address ranges unless the manifest names a host.
- **Discovery** (mDNS, SSDP), **HID**, **serial**, **key-value storage** scoped to the plugin, **secrets** scoped
  to the plugin, **scheduler**, **logging and metrics**, and the domain services: time, speech, announcements, now
  playing, progress, limits, history, notifications, templates.

### Supervision (F-PLG-4)

Each sandboxed plugin instance has a memory limit and is interrupted when a call exceeds its deadline. A trap or
a timeout marks the call as failed; repeated failures restart the instance with back-off and then disable it with
a notice in the panel. Tiles that depend on a disabled plugin show as unavailable. Linked plugins run on the
host's executor with the same deadlines; a panic in one is caught at the plugin boundary.

### User interface contributions

Plugins contribute settings forms through their JSON Schema. Panel pages, statistics views and widgets beyond
that are declared as a set of built-in components bound to plugin queries; a plugin that needs free-form UI ships
static assets shown in a sandboxed frame with its own origin and no access to the panel's session.

### External engines

Some functions need native programs that cannot be components or linked (GPL text-to-speech engines, a vendor's
headless player). A plugin may declare an **external program** it drives over a local socket or standard streams.
The program is installed by the user or a separate package, never bundled when its licence or terms forbid it.
This is available on Full only.

### Consequences

- One artefact per community plugin; permissions are enforceable, not advisory.
- First-party integrations do not pay sandbox cost on the hot path (key press → tile update) when linked.
- Plugin authors are limited to languages with component tooling; Rust is the only first-class SDK at 1.0.
- Device access goes through host interfaces that the project must design and maintain (HID, serial, sockets).
  A device that needs something else needs a host release.
- Embedded has no runtime-installed plugins until a Component Model runtime exists for microcontrollers. The
  contract does not need to change when one does.

### Rejected options

- **Separate processes as the main model**: per-platform binaries for every author, weak and OS-specific
  sandboxing, heavy on small devices. Kept only as the external-engine escape hatch.
- **Native libraries**: no isolation.
- **Scripting**: one language, weak typing of the contract, and performance limits for device plugins.

## Reversibility

The WIT contract is language- and runtime-neutral. Replacing Wasmtime with another Component Model runtime is a
host change. Changing the contract after 1.0 is governed by semver and the deprecation policy; before 1.0 it is
expected to change.
