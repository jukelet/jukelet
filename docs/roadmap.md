# Jukelet – Roadmap

> Version 0.1 (draft, 2026-11-29). Order and scope, without dates: the team is assumed to be one person with AI
> agents (Q-04), and no velocity has been measured yet. Each milestone lists its scope, its exit criteria and what
> is deliberately postponed. Scenario identifiers refer to `scenarios.md`; a scenario "passes" when its acceptance
> criteria run as automated tests in demo mode.

## Principles

- **Walking skeleton first (V-5).** Every milestone goes through all layers and leaves something a household can
  use.
- **Contracts before features.** The plugin contract, the application API and the configuration schema exist from
  M0 and are exercised by every later milestone; they are frozen late (0.7 and 0.9).
- **The reference household is the test.** From 0.4 the PoC's family runs on Jukelet; the PoC is switched off
  before 1.0.
- **Never dependent on one service.** Every exit criterion can be shown without Spotify (Q-01).
- **[arch] is designed now and built later**; the portability check for ESP32 runs from the first commit (OSS-4).

## Overview

| Milestone | Theme | A household can… |
|---|---|---|
| M-1 | Bootstrap accepted | – |
| M0 | Public repository and walking skeleton | try the demo in a browser |
| 0.1 | Reference hardware | press a key on a Stream Deck and hear a file or a radio station on a real speaker |
| 0.2 | Listeners | give each listener a profile, series that continue, favourites |
| 0.3 | Rules and voice | set limits, quiet hours, a sleep timer; hear spoken feedback; survive offline evenings |
| 0.4 | Services and exploration | use Spotify, browse and search on the device; replace the PoC |
| 0.5 | Panel and people | manage everything from a phone; private profiles; shared speakers; statistics |
| 0.6 | Agents and integrations | use an AI agent, Home Assistant, packs |
| 0.7 | Ecosystem | install community plugins; write one |
| 0.8 | Distribution | flash an image, install with one command, update with rollback |
| 0.9 | Hardening | – (release candidates) |
| 1.0 | Community release | rely on it |
| E1 | Embedded and remote management | run it on an ESP32; manage the grandparents' device from home |
| Beyond | Multi-node, party mode, catalogues | – |

## M-1 Bootstrap accepted

**Scope**: this document set – open questions, vision, scenarios, domain model, architecture, ADRs, plugin API and
configuration drafts, risk analysis, roadmap.

**Exit criteria**
- The owner has accepted or returned each ADR (all are "proposed").
- The three checks of ADR 0002 have been run and their results appended: Sonos playback and events from Rust on
  the real speaker; Stream Deck input and image upload on a real device; a `no_std` build of a domain type, the
  layout function and the renderer for the two ESP32 targets.
- `requirements.md` is revised to 1.0 of the specification with the decisions of `open-questions.md` and the new
  requirement identifiers.

## M0 Public repository and walking skeleton

**Scope**
- Licence chosen (Q-10, OSS-1 – done, ADR 0026); OSS-2 files; contribution and commit rules; CI on Linux x86_64
  and ARM64 and macOS with formatting, lints, boundary and licence checks, the ESP32 portability build (OSS-4).
- The crate layout of ADR 0003 with the effect loop; storage port with the in-memory and SQLite implementations
  and their contract suite.
- Plugin contract 0.1 with linked hosting; simulators: virtual surface, simulated output, simulated source.
- Thinnest path through every layer: configuration document → library screen → layout → tile renderer → virtual
  surface in the browser → press → command gate → playback resolution → simulated output that plays in the
  browser → now-playing tile.
- Local-files source (folder listing, no tag scanning yet).
- Application API with the first commands, queries and the event stream; generated OpenAPI and AsyncAPI.
- Demo mode started by one command; renderer reference-image tests with differences shown in pull requests.
- Documentation site skeleton with the bootstrap documents.

**Exit criteria**
- S-11 passes: a new contributor starts the demo with one command and no account or device.
- Flow 1 (tile press → sound) runs end to end in CI with the press-feedback benchmark in place.
- The repository is public with a licence, and the first "good first issue" labels exist.

**Postponed**: every real device and service; profiles; rules; the panel (the WebUI is only the virtual surface
and a state view).

## 0.1 Reference hardware

**Scope**
- Stream Deck plugin (MK.2 and XL first; hot-plug and reconnect, F-CS-4); brightness and night dimming
  (F-CS-6, basic).
- Sonos plugin (discovery, transport, volume, events, groups read-only); the node's own audio output (F-OUT-4)
  with a local player for files and radio streams.
- File server and stream proxy (ADR 0015); radio source with a directory and ICY metadata (F-SRC-3); local files
  with tags, embedded artwork and change watching (F-SRC-2).
- Screens, automatic and fixed layouts, templates with fixed slots, navigation with history and paging
  (ADR 0011); icons from all sources (F-TILE-1); badges; live now-playing widget; busy indicator with timeout.
- Configuration layers `defaults`, `files`, `managed` (`managed` replaced by ADR 0044); validation; atomic apply
  without restart (ADR 0005); the CLI for configuration and diagnostics.
- Volume handling as in the PoC (presses summed, one call, a ceiling).
- Play and pause (F-ACT-3) as an action for tiles and template slots, as the PoC has them (added by the owner on
  2026-12-01).

**Exit criteria**
- S-25 and S-26 pass; a file and a radio station play on the reference speaker from a key press, and the node
  survives unplugging the deck, shown once by hand on the project's devices and recorded in the milestone's plan.
- Two output types exist (Sonos and local), and no core code names either (checked by the boundary test).

**Postponed**: Stream Deck Plus dials and touch strip (until the project has a Plus, see 0.3); the Stream Deck Mini,
which speaks an older protocol, until the project has a device to try it on; profiles; Spotify; the hardware pipeline,
its self-hosted runner and the nightly measurement on a Raspberry Pi 4 (0.5; moved by the owner on 2026-12-01, so that
replacing the PoC in 0.4 comes first).

**State**: built; its last row, the run by hand of its exit criterion, was recorded on 2026-12-03 in
[`plan-0.1.md`](plan-0.1.md).

## 0.2 Listeners

**Scope**
- Profiles, stations, selectable profiles, switching on the device, PIN screen with lockout, automatic return
  (ADR 0013); layout template inheritance per profile.
- Behaviour cascade with the core behaviours of F-BEH-2 and "why" queries (ADR 0010); item overrides (F-SRC-6).
- Sessions with an owner; progress per profile and item; series with recipes, corrections, modes *resume* and
  *next*; progress badges; "continue series" (ADR 0012, 0014 basics).
- Next and previous (F-ACT-3) within a session's queue, for example the tracks of an album or the episodes of a
  series, as an action for tiles and template slots, as the PoC has them (added by the owner on 2026-12-01).
- Favourites per profile (F-ACT-14); static and smart collections (F-COL-1) that do not need history.
- Gestures: short, long, double press (F-ACT-7); "oops" (F-ACT-3); action sequences on a gesture, for example
  volume then play (F-ACT-15, S-31).
- RSS podcast source (F-SRC-8).

**Exit criteria**
- S-01, S-09, S-18 pass, S-09 without its card criterion; S-31 passes except for its limit and ceiling criteria,
  which wait for 0.3, and its card criterion.
- State survives a power cut during playback in the fault-injection test, with at most one sampling interval of
  position lost (NF-REL-2).

**Postponed**: limits and unlock mode (need rules); private profiles and users (0.5); takeover between profiles
is "new play replaces" without resume (0.5); card readers (F-CS-5), with S-02, the card criteria of S-09 and
S-31 and the profile card (F-PRF-11), until the project has a reader – in a milestone before 1.0 if one arrives,
otherwise after 1.0 (moved by the owner on 2026-12-01, because the project has no reader; see the re-tagging
table).

**State**: built on 2026-12-03; its scenarios run in CI and its run on the project's devices is recorded in
[`plan-0.2.md`](plan-0.2.md).

## 0.3 Rules and voice

**Scope**
- Rule engine with triggers, predicates, actions, restrictions, counters, timers, the rule log (ADR 0009); rule
  templates: daily count and time limits with grace, quiet hours, volume ceiling by time, sleep timer with fade,
  schedules, return to default profile; feedback for every refusal (F-RULE-5).
- Modes (F-PRF-13); series *unlock* mode and pace.
- Time service with confidence and the offline rules; connectivity service; offline badges; persistent metadata
  and artwork cache (ADR 0018).
- Speech service with cache, pre-synthesis, recorded and local-engine providers; announcement service with the
  strategy chain; "what's this song", "what's this?", and the magic-button examples of F-ACT-10 (ADR 0021).
- Exploration mechanism: tree provider port, source-native trees for radio and files, configured trees, letter
  search, caching, profile governance (ADR 0016).
- Scenes, which are named action sequences on the executor of 0.2 (F-ACT-5); HTTP actions and incoming webhooks
  (F-ACT-4).
- Measurements: Polish voices on Raspberry Pi 4, 5 and Zero 2 W (R-07); announcement latency and restore success
  per strategy on the reference speaker (R-06).

**Exit criteria**
- S-03, S-04, S-16, S-20, S-23, S-27, S-28 pass, read as D38 of [`plan-0.3.md`](plan-0.3.md) reads them (decided by
  the owner on 2026-12-03): S-04's user raises the volume through the API, as for 0.2, since the panel is
  0.5; S-16's Spotify tiles are tiles of a source that needs the internet, the radio on the devices and the
  simulated source in tests, since Spotify joins in 0.4; S-28 passes without its card criterion, since card readers
  were taken out; S-03's "not recorded in history" is checked as the progress and limit counters, since history is
  0.5.
- The PoC's story limit, including grace period, closed category, 🌙 badge and voice message, is reproduced by a
  rule template with no limit-specific code in the core (V-8), verified by review of the core crate.

**Postponed**: rule simulation ([arch]); cloud speech providers (plugins, 0.7); Stream Deck Plus dials, touch strip
and knob gestures, until the project has a Plus – in a milestone before 1.0 if one arrives, otherwise after 1.0
(moved by the owner on 2026-12-01, because the project has no Plus; see the re-tagging table).

## 0.4 Services and exploration

**Scope**
- Spotify source plugin: guided app registration, sign-in in the WebUI through the relay page at
  `auth.jukelet.org`, which returns the browser to the node (the paste fallback stays for the command line), several
  accounts, the "authorisation needed" state, library, search, shows, audiobooks where the account has them,
  content-policy flags, request budget (R-01 to R-04).
- Spotify playback through the Sonos-side service and through Spotify Connect devices (F-OUT-3); evaluation of
  the official headless client as an external program for the local output (Q-11, R-15).
- Position reading and takeover detection on both paths; foreign sessions (F-SES-8).
- Exploration of the Spotify library and letter search; pinning from exploration with placement rules (F-EXP-6);
  the item menu on long press.
- Static relay page, in a public repository of its own (ADR 0039).
- Users, roles, sessions and the setup code (ADR 0023), so that the WebUI serves the local network and a household
  signs in without a terminal (moved from 0.5 by the owner on 2026-12-11).
- Migration script for the PoC configuration (C-16).

**Exit criteria**
- S-06, S-19, S-21, S-22, S-29 pass against the simulated source, and once by hand on the reference speaker and
  deck against a test account, recorded in the milestone's plan; the hardware pipeline that runs them nightly comes
  in 0.5 (changed by the owner on 2026-12-01).
- The reference household runs on Jukelet with the PoC switched off, and its defect list is empty of blockers
  (changed by the owner on 2026-12-11: no fixed time).
- The compatibility matrix (F-OUT-5) is generated from declared forms and shown by the CLI.

**Postponed**: a genre tree for Spotify ([arch], Q-02); other music services.

## 0.5 Panel and people

**Scope**
- Tokens and the first-run wizard (ADR 0023; F-WEB-3); users, roles, sessions and the setup code come in 0.4.
- Admin panel: screen editor with drag and drop and live preview, management of outputs, stations, cards, series,
  rules (template forms), profiles, users; diagnostics and event log in plain language (F-WEB-2, F-WEB-4); change
  sets with history and undo (F-CFG-3); English and Polish; accessibility checks in CI (F-WEB-5).
- Remote and virtual surfaces, including surfaces without sign-in (Q-06); QR code to the WebUI (F-WEB-6).
- Private profiles; acting profiles; session takeover, suspension, "back to mine", protection, output-scoped
  restrictions with overrides; groups (ADR 0014).
- History, statistics rollups, the statistics dashboard, retention, deletion, export (ADR 0017).
- Backups of state and identity (ADR 0006).
- Hardware pipeline with the project's devices; self-hosted runner; nightly measurement on a Raspberry Pi 4
  (moved from 0.1 by the owner on 2026-12-01).

**Exit criteria**
- S-08, S-10, S-14, S-15, S-17, S-30 pass.
- The hardware pipeline plays a file and a radio station on the reference speaker from a key press, survives
  unplugging the deck, and passes the scenarios of 0.4 against a test account, every night.
- Press feedback and warm screen transition meet the Full budget on a Raspberry Pi 4, measured in CI nightly.
- A person who has never seen the project completes the wizard to first sound from radio or files in 10 minutes
  on the reference image candidate (goal 1 of the vision); observed with at least three people.
- The permission matrix test covers every command and query.

**Postponed**: themes beyond the household theme ([arch]); guest role ([arch], C-12).

## 0.6 Agents and integrations

**Scope**
- MCP adapter (Streamable HTTP and stdio bridge) with tools generated from the API, resources, scopes,
  proposals with previews, confirmation outside the conversation (F-MCP-1 to F-MCP-7); the parity test.
  Local network only: no tunnel recipe, and requests from outside the LAN are refused (NF-SEC-8).
- Complete CLI (F-CFG-8).
- MQTT plugin with discovery (entities built from sensors, buttons, numbers and selects, because Home Assistant's
  MQTT discovery has no media-player type – checked 2026-11-29) and the Home Assistant WebSocket plugin: events
  as triggers, services as actions, a time source (C-15).
- Content packs: format, export, import with checks and review flags, update with difference view (F-COL-2,
  F-COL-3); sample packs with public-domain content.

**Exit criteria**
- S-05, S-13, S-24 pass; S-08's external-state criterion ("private" in MQTT and Home Assistant) passes.
- An agent on the LAN completes "add an artist", "make a series", "set a limit", "what did Mia listen to" using
  only published tool descriptions.

**Postponed**: a native Home Assistant integration ([arch]); the community pack catalogue ([arch]).

## 0.7 Ecosystem

**Scope**
- Sandboxed hosting with Wasmtime; manifests, permissions, supervision; install, update and disable from the
  panel without restart (ADR 0004; F-PLG-5).
- Remaining host interfaces; plugin UI contributions; behaviours, rule extensions, MCP tools and widgets from
  plugins.
- SDK: Rust bindings, project templates, contract suites, simulators for authors, example plugins, author
  documentation (F-PLG-6).
- At least two first-party plugins moved to sandboxed hosting to prove the mode on real integrations.
- **Plugin API freeze candidate**: the WASI interface style is decided (R-17); deprecation policy published.

**Exit criteria**
- S-12 passes with a plugin written by someone outside the core team using only the SDK and its documentation.
- A plugin that hangs, traps or exhausts memory in the fault-injection suite leaves the node responsive and is
  reported in the panel.
- The sandbox overhead on the press path is measured on a Raspberry Pi 4 and a Zero 2 W and recorded in the
  budgets.

**Postponed**: the plugin catalogue ([arch]); plugins on Embedded.

## 0.8 Distribution

**Scope**
- Raspberry Pi image (flash and run) with the first-boot setup code; one-command installation and system
  packages; multi-architecture container images with the device and discovery documentation (ADR 0025).
- Stable, beta and nightly channels; signed releases, bill of materials, automated changelog; self-update with
  rollback on the image and the Linux package (NF-PLAT-5, OSS-3).
- macOS and Windows builds at their tiers; the Lite reference device in the nightly performance run.
- Documentation site complete for users, administrators, plugin authors and contributors; recipes; the hardware
  compatibility list (OSS-5, OSS-7).

**Exit criteria**
- A failed update on the reference image rolls back by itself in the fault-injection test.
- Installation on each tier 1 and tier 2 platform is exercised by CI from the published artefacts.

## 0.9 Hardening and 1.0

**Scope**
- Freeze of the plugin API, the application API v1 and configuration schema 1; migrations tested from every 0.x
  schema still in use.
- Security review against the threat model (NF-SEC-7); accessibility review with a screen reader; soak run of
  30 days on reference devices (NF-REL-1); observability and opt-in crash reporting (NF-OBS-1).
- Traceability report: every [1.0] requirement has a test or a recorded exception.

**Exit criteria for 1.0**
- All scenarios except S-07 pass in CI; the hardware pipeline is green on the supported device list.
- The reference household has run without the PoC since 0.4, and two further households unknown to the team have
  run a release candidate for a month.
- Performance budgets hold on Full and are published for Lite.
- No open defect of the highest severity; the risk analysis has been re-read and re-dated.
- Governance, maintainers and security contact are published (OSS-2).

## E1 Embedded variant and remote management (after 1.0)

**Scope**
- Firmware host for ESP32-P4 (then S3, reduced): executor, network through the co-processor, flash store chosen
  by a wear and power-cut test and able to erase a range from the middle of a journal and to erase the sectors that
  hold deleted items, as the storage port asks (F-STAT-5, ADR 0040), linked plugins (radio, files on SD, Sonos or
  generic renderer, I2S output, Stream Deck over USB host, SPI/I2C card readers), reduced API server, remote and
  small settings panel.
- Measurements first (R-10): USB image upload, heap under TLS and artwork decoding, flash wear.
- Remote configuration by URL with verification and rollback (F-CFG-9); the `subscription` layer.
- Simplified mode with large areas (F-CS-7); satellite role of an ESP32 for a Linux node.

**Exit criteria**: S-07 passes on hardware; the Embedded budgets are measured and published; a configuration
moved from Full lists its unsupported elements (NF-PLAT-6).

## Beyond

- Several nodes in one household with synchronisation and conflict resolution (F-NODE-1, F-NODE-2).
- Party mode and the guest role (F-ACT-13).
- Community catalogues for plugins and packs; a genre dictionary pack for Spotify exploration (Q-02).
- Further sources and outputs as plugins (F-SRC-4, F-OUT-2): Jellyfin, Subsonic, Plex; UPnP/DLNA, Chromecast,
  AirPlay, Snapcast.
- A native Home Assistant integration; rule simulation (F-RULE-6); voice search; song recognition; themes per
  profile, screen and tile; offline downloads (NF-OFF-6); automatic new releases (F-SRC-7).

## Proposed re-tagging for the owner's decision (Q-04)

The roadmap above keeps every [1.0] requirement in 1.0 except where a decision already moved it. The following
are proposals to lighten 1.0; each is independent, and none is assumed by the milestones.

| Requirement | Proposal | Reason |
|---|---|---|
| NF-PLAT-1, Windows | Keep the build; label it "community" at 1.0 (already ADR 0025) | No maintainer or hardware runner assumed |
| F-CS-1, Stream Deck Plus | Dials and touch strip after 1.0 unless the project has a Plus before it | Taken out of 0.3 by the owner on 2026-12-01 for want of a device; supported means owned and tested (OSS-7) |
| F-CS-5, card readers | After 1.0 unless the project has a reader before it; S-02 and the card criteria of S-09 and S-31 then leave the exit criteria of 1.0 | Taken out of 0.2 by the owner on 2026-12-01 for want of a device; supported means owned and tested (OSS-7) |
| F-ACT-12, Home Assistant | MQTT discovery in 1.0; the WebSocket plugin after 1.0 | Two integrations for one ecosystem; MQTT covers entities |
| F-STAT-3, statistics | Listening time, most played, limit usage and unused tiles in 1.0; time-of-day distribution and exploration statistics after | The dashboard's long tail |
| F-EXP-4, typing on a phone with results on the device | After 1.0 | Letter search and MCP cover the need |
| NF-PLAT-5, three channels | Stable and nightly in 1.0; beta when there are testers | Each channel is a pipeline to keep green |
| F-TILE-1, generated icons (SVG) | After 1.0 on the device; pre-rendered images in 1.0 | The PoC also renders SVG offline |
| F-PLG-1, panel pages and statistics views from plugins | Settings forms in 1.0; free-form pages after | The riskiest extension point for security and API stability |

Already moved by decisions: RSS podcasts into [1.0] (G-01); the guest role to [arch] (C-12); the PoC importer out
of the product (C-16); full-catalogue Spotify exploration to a later pack (Q-02); a native Home Assistant
integration to [arch] (C-15).
