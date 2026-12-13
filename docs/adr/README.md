# Architecture decision records

Format and rules: [ADR 0001](0001-record-architecture-decisions.md). Records below are **proposed** unless marked otherwise, until the
project owner accepts them.

| No. | Decision | Outcome in one line |
|---|---|---|
| [0001](0001-record-architecture-decisions.md) | Record architecture decisions | MADR files in this directory |
| [0002](0002-language-and-stack.md) | Language and stack | Rust core and hosts, TypeScript WebUI, WebAssembly components for plugins – **accepted** 2026-11-29 |
| [0003](0003-core-split-for-portability.md) | Core split for portability to ESP32 | `no_std` core without I/O that returns effects; hosts execute them – **accepted** 2026-11-29 |
| [0004](0004-plugin-model.md) | Plugin model | One WIT contract; linked or sandboxed hosting – **accepted** 2026-11-29 |
| [0005](0005-configuration-source-of-truth.md) | Configuration source of truth | Layered text documents; the program writes only its own layer – **accepted** 2026-11-29 |
| [0006](0006-data-store.md) | Data store | A narrow storage port; SQLite on Full and Lite, a flash store on Embedded – **accepted** 2026-11-29 |
| [0007](0007-application-api-and-webui-protocol.md) | Application API and WebUI protocol | HTTP commands and queries, WebSocket subscriptions, generated schemas – **accepted** 2026-11-29 |
| [0008](0008-platform-variants.md) | Platform variants | Host capabilities; Full, Lite and Embedded are presets |
| [0009](0009-rule-engine.md) | Rule engine | Declarative triggers, conditions, one-off actions and standing restrictions – **accepted** 2026-12-03, its point "Failure" changed by ADR 0035 |
| [0010](0010-behaviour-cascade.md) | Behaviour cascade | A fixed ladder over content and audience – **accepted** 2026-12-01 |
| [0011](0011-screen-and-layout-model.md) | Screen and layout model | Ordered content plus a layout resolved against surface geometry – **accepted** 2026-11-29 |
| [0012](0012-series-and-progress-model.md) | Series and progress model | Progress per profile and item; series position is derived – **accepted** 2026-12-01 |
| [0013](0013-profile-and-user-model.md) | Profile and user model | Profile, station, mode and user as separate concepts – **accepted** 2026-12-01, its role Parent named Member by ADR 0036 |
| [0014](0014-playback-session-model.md) | Playback session model | One owned session per output, suspended sessions, foreign sessions – **accepted** 2026-12-01 |
| [0015](0015-playback-resolution.md) | Playback resolution and content policy | Playable forms matched to accepted forms, with transformers and policy flags – **accepted** 2026-11-29 |
| [0016](0016-category-tree-source.md) | Category tree source | A tree provider port: source-native, configured, pack – **accepted** 2026-12-03 |
| [0017](0017-history-and-statistics-storage.md) | History and statistics storage | Filtered journal with retention plus daily rollups – **accepted** 2026-12-11 |
| [0018](0018-time-sources-and-offline-operation.md) | Time sources and offline operation | Time with a confidence; a household date that only moves forward – **accepted** 2026-12-03 |
| [0019](0019-repository-structure.md) | Repository structure | Monorepo for what is released together – **accepted** 2026-11-29 |
| [0020](0020-identifiers.md) | Identifiers | Configuration keys, deterministic item identifiers, time-ordered record identifiers – **accepted** 2026-11-29 |
| [0021](0021-announcements-and-speech.md) | Announcements and speech | A strategy chain per output, limited by content policy – **accepted** 2026-12-03 |
| [0022](0022-tile-rendering.md) | Tile rendering | A portable pure-Rust renderer from a tile description – **accepted** 2026-11-29 |
| [0023](0023-authentication-and-authorisation.md) | Authentication and authorisation | Setup code, users, scoped tokens, confirmation outside the conversation – **accepted** 2026-12-11 |
| [0024](0024-internationalisation.md) | Internationalisation | Fluent messages across core, WebUI, plugins and packs – **accepted** 2026-12-03, its portable core changed by ADR 0034 |
| [0025](0025-platform-support-tiers.md) | Platform support tiers | Three tiers; Linux is tier 1 |
| [0026](0026-licence.md) | Licence | MIT or Apache-2.0 for code, CC BY 4.0 for documentation – **accepted** 2026-11-29 |
| [0027](0027-rust-form-of-the-plugin-contract.md) | Rust form of the plugin contract | Traits written by hand next to the WIT, compared with it by a test – **accepted** 2026-11-29 |
| [0028](0028-node-state-folder.md) | The node's state folder | One folder, named with `--state`, for everything the node writes; the managed layer is `managed.yaml` in it – **accepted** 2026-11-30 |
| [0029](0029-sonos-client.md) | An own client for Sonos speakers | SSDP, SOAP and UPnP eventing over the standard library, on threads of the plugin; speakers named by their rooms – **accepted** 2026-12-01 |
| [0030](0030-local-audio-output.md) | The node's own audio output | rodio, cpal and Symphonia in the node's process; one device, files and plain HTTP streams – **accepted** 2026-12-01 |
| [0031](0031-https-client.md) | The node's HTTPS client | ureq 3 with rustls and ring, the system's certificates; the stream proxy and the sources that fetch – **accepted** 2026-12-01 |
| [0032](0032-tree-provider-port.md) | The tree provider port in the plugin contract | Child nodes and entries apart, names as text until ADR 0024, a world of its own beside `source-plugin`; changes ADR 0016's port – **accepted** 2026-12-03 |
| [0033](0033-trusted-time-replaces-uncertain-time-ahead.md) | Trusted time replaces an uncertain time that is ahead of it | Once, with the household date; a time that was ever trusted never goes back; changes ADR 0018 – **accepted** 2026-12-03 |
| [0034](0034-messages-formatted-on-hosts.md) | Messages are formatted on hosts | The core says a message key and its values; hosts format with Fluent; the Embedded variant formats only the core's own messages, without speech; changes ADR 0024 – **accepted** 2026-12-04 |
| [0035](0035-steps-do-not-wait-for-a-failure.md) | Steps of a sequence do not wait for what fails later | A step that fails after it was handed to its device does not stop the steps after it; `on-error` stays unread; changes ADR 0009 – **accepted** 2026-12-04 |
| [0036](0036-member-role.md) | The user role Parent is named Member | Administrator, Member, Guest; the permissions of ADR 0013 stay – **accepted** 2026-12-06 |
| [0037](0037-demo-node-in-the-browser.md) | The demo's node runs in the visitor's browser | The same `Node` compiled to WebAssembly; `native` feature in the host, a host crate `jukelet-web` – **accepted** 2026-12-06 |
| [0038](0038-busy-mark-for-an-awaited-list.md) | A key whose list is awaited shows the busy mark | The busy mark of ADR 0022 means "asked for and not shown yet", a list too; until it opens or the press is refused – **proposed** 2026-12-08 |
| [0039](0039-sign-in-relay-page-of-its-own.md) | The sign-in relay page has a repository and a name of its own | `jukelet/auth.jukelet.org`, served at `auth.jukelet.org/callback`; returns the browser to the node, on a local network only; changes ADR 0019 – **proposed** 2026-12-11 |
| [0040](0040-journal-erasure-and-purge.md) | The storage port erases a range of a journal, reads its last position and purges | A deletion a person asked for is followed by a purge, which SQLite does with `VACUUM` and a truncated log; the file system and the medium are not reached; changes ADR 0006 – **accepted** 2026-12-12 |
| [0041](0041-documentation-site.md) | The documentation site | One mdBook site at `docs.jukelet.org`, built here, in eight sections by reader; reference generated; plans named only at a fixed revision; changes ADR 0019 – **accepted** 2026-12-12 |
| [0042](0042-plugin-calls-with-deadlines.md) | How the host calls a plugin with a deadline | A thread for each linked instance, abandoned at a deadline as after a panic; the watchdog as last resort on the Embedded variant; changes ADR 0027 – **accepted** 2026-12-12 |
| [0043](0043-owner-of-a-rule-s-play.md) | A rule that a person sets off plays for the station's active profile | A rule set off by a press plays for the active profile, other rules without a profile for the household profile; `profile: active` and `profile: household` say either; changes ADR 0014 – **accepted** 2026-12-12 |
| [0044](0044-configuration-files-with-a-history.md) | The configuration is the household's files, with a history of patches | The program edits the documents in place, keeping comments, live from the panel; a journal of patches beside them records and takes back every change or editing session; the layer `managed` goes; changes ADR 0005 and ADR 0028 – **accepted** 2026-12-13 |

ADRs 0002 to 0019 cover the list required by `bootstrap-prompt.md` section 4.6; 0020 to 0026 were added because
other decisions depend on them. ADR 0027 was added during milestone M0, when the plugin contract first met its tools.
ADR 0028 was added during milestone 0.1, when the node first wrote a file, and ADR 0029 with the first network
speaker (D4 of [`plan-0.1.md`][plan-0.1]), ADR 0030 with the node's own audio output (D5) and ADR 0031 with the stream
proxy (D17). ADR 0032 was added during milestone 0.3, when the tree provider port was first built (D48 of
[`plan-0.3.md`][plan-0.3]). ADR 0033 was added then too, for a clock far ahead (D47), ADR 0034 when the `fluent` crates
were found not to build for the core's targets (D125), and ADR 0035 for a step of a sequence that fails after it was
handed over (D129). ADR 0036 renames a role of ADR 0013 before users are built, so that the documents describe
any household or venue. ADR 0037 was added when the owner asked for the demo on the project's website
([`plan-browser-demo.md`][plan-browser-demo]). ADR 0038 was added when a service that counts its requests made
a press wait for its list (D224 of [`plan-0.4.md`][plan-0.4]). ADR 0039 was added when the owner asked that a household
sign in to a service without a terminal (D242 of [`plan-0.4.md`][plan-0.4]). ADR 0040 was added when the deletion
of a period of history needed more of the storage port than ADR 0006 gives (D276 and D288 of [`plan-0.5.md`][plan-0.5]).
ADR 0041 was added when the owner asked which documentation the project keeps from 1.0 on. ADR 0042 was added
when the owner asked for the options of containing a plugin call that hangs (D293 and row M4 of
[`plan-0.5.md`][plan-0.5]). ADR 0043 was added when building ADR 0014's owner of a rule's play showed what it
costs, and the owner chose another. ADR 0044 was added when the owner asked that every part
of the configuration be changed through the panel or MCP while it stays in the household's files.

[plan-0.1]: https://github.com/jukelet/jukelet/blob/2a6a8ceacef1/docs/plan-0.1.md
[plan-0.3]: https://github.com/jukelet/jukelet/blob/2a6a8ceacef1/docs/plan-0.3.md
[plan-0.4]: https://github.com/jukelet/jukelet/blob/2a6a8ceacef1/docs/plan-0.4.md
[plan-0.5]: https://github.com/jukelet/jukelet/blob/2a6a8ceacef1/docs/plan-0.5.md
[plan-browser-demo]: https://github.com/jukelet/jukelet/blob/2a6a8ceacef1/docs/plan-browser-demo.md
