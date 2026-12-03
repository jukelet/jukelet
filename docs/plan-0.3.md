# Jukelet – Plan of milestone 0.3

> Working plan, written 2026-12-01. The scope and the exit criteria are those of [`roadmap.md`](roadmap.md),
> section 0.3; this document only orders the work. It is kept current: a pull request that finishes a row marks
> it, and a pull request that changes the order says why.

Milestone 0.3 is done in **stages**, as 0.1 and 0.2 were ([`plan-0.1.md`](plan-0.1.md),
[`plan-0.2.md`](plan-0.2.md)). A stage is worked on in one session of a coding agent, which starts from this
document and from `AGENTS.md` and knows nothing else of earlier sessions. Whatever a later stage needs to know is
therefore written here or in the documents this one points to, not left in a conversation.

## 1. Where 0.3 starts

This plan was written while 0.2 was being built (`main` at `1e0704b`), from `plan-0.2.md` and `plan-0.1.md`. The first
session of 0.3, row A1, read `main` again on 2026-12-03 (at `049d780`) and corrected this section: of 0.2 the rows A1 to
A5, B1, B2, C1 to C3, D1 to D3, E1 and G3 were done, and D4, E2, E3, G1, G2 and H were not. 0.3 goes on beside them
(section 3). The rest of 0.2 was finished the same day, and milestone 0.2 was closed with row H3 of its plan (#146,
`main` at `cca939c`). The bullets say what 0.2 leaves.

- **Profiles and stations**: an active profile per station, switching on the device, the PIN, the return after
  inactivity. The return at a set time waits for the clock of 0.3 (row A2 of 0.2).
- **Behaviour cascade**: rungs 1 to 9 with the "why" query. Rung 10 waits for modes.
- **Sessions, progress, queues, series**: one owned session per output with the states of ADR 0014, progress per
  profile and item, the queue in the core (D24), series in the modes *resume* and *next* (row D4 of 0.2). *Unlock* waits
  for rules.
- **Actions**: gestures (short, long, double press; row E1 of 0.2), action sequences on one executor and "oops" (rows
  E2 and E3 of 0.2). Named scenes wait.
- **Favourites and collections**: favourites per profile, kept as listener state (row G1 of 0.2); static and smart
  collections without history, played as a queue (row G2 of 0.2).
- **Volume**: a profile's `volume: { max }` held by the core (row C2 of 0.1). It is not yet a restriction of a rule,
  and the "max" badge of F-RULE-5 is not built.
- **Storage**: the core gives batches of writes as effects and `jukeletd` keeps them in `state.db`; the power-cut
  test of B2. Counters and timers will be further collections of it.
- **Sources**: local files, radio (a directory and ICY metadata) and RSS podcasts. The source contract has
  `roots`, `get`, `children`, `forms` and `artwork`, and since contract 0.4 the kind of an item; no tree provider,
  no search, no content-policy flags. The node asks its sources again every 60 s (D20).
- **Unavailable and offline**: one badge, "unavailable", also marks an item whose source could not be reached
  (D11); the two are told apart by the connectivity service of this milestone.
- **Outputs**: Sonos and the node's own output, with play, stop, pause, resume, a start position, volume, position
  and metadata events. No announcement, no second channel, no fade.
- **HLS**: an HLS station is resolved as not playable (D21); the radio directory, which 0.3 lets a listener browse,
  has such entries.
- **Time**: nothing in the program asked what day it is before row A1 of 0.3, which brings the time service. The
  journal of blocked interactions (row A3 of 0.2) stamps its entries with the system's clock, outside the service.
- **Speech, rules, modes, scenes, HTTP actions, webhooks, exploration, dials**: none.

Hardware as on 2026-12-01: a Stream Deck XL and one Sonos speaker; no Stream Deck Plus, no card reader, and the
owner's Raspberry Pi not free. The hardware pipeline is 0.5, so 0.3 shows its hardware criteria once by hand and
records the run in section 4.

## 2. Decisions the plan waits for

Only the owner decides these. A stage that depends on an open decision stops at it and asks. A decision number names
one decision in the whole project. Since plans are written side by side, a new decision of any plan takes the number
after the highest one in all of `docs/plan-*.md` (D94 on 2026-12-03), not the one after the last of the plan before.
Continuing the plan before gave D35 to D42 twice, in `plan-0.2.md` and here, and D47 to D49 twice, here and in
`plan-0.4.md`; on 2026-12-03 those of the other two plans were renumbered (D77 to D84 and D85 to D94), and these
kept their numbers, which ADRs 0032 and 0033 cite.

While several sessions work on 0.3 at once (section 3, "Work in parallel"), each takes the numbers of its new
decisions from a block of its own, so that two sessions do not give one number twice: the track of rules D95 to
D104, the track of time, counters and voice D105 to D114, the track of exploration D115 to D124. A block that runs
out is extended past the highest block given.

On 2026-12-01 the owner took the Stream Deck Plus out of 0.3: "nie mam sprzętu więc musi wylecieć" (I do not have
the hardware, so it has to go). The State of D39 says what that settles.

On 2026-12-03 the owner took the remaining decisions as recommended and opened 0.3 beside the rest of 0.2:
"realizuj zgodnie z rekomendacją" (carry it out as recommended).

| No. | Decision | Recommendation | Needed by | State |
|---|---|---|---|---|
| D35 | ADRs 0009 (rule engine), 0016 (category tree source), 0018 (time and offline) and 0021 (announcements and speech) are proposed; 0.3 builds them | Accept the four. ADR 0018's status says "source list to be confirmed by the risk analysis"; R-13 of `risks.md` confirms it. What 0.3 leaves out of them (rule simulation, the pack tree provider, cloud speech, overrides by a signed-in user) is postponed by the roadmap, not a deviation | A, B, D, E | decided by the owner on 2026-12-03: as recommended; ADRs 0009, 0016, 0018 and 0021 accepted on 2026-12-03 |
| D36 | The language of what the node says and shows: spoken texts are translatable templates (ADR 0021), ADR 0024 (Fluent) is proposed, and the reference household speaks Polish | Accept ADR 0024 and build in 0.3 only what speech needs: message catalogues in English and Polish for the texts the core speaks, a profile's language and voice. Whether a Fluent crate builds for the core's `no_std` targets is checked in D3; if none does, the stage stops and asks. The WebUI's translations stay in 0.5 | D3 | decided by the owner on 2026-12-03: as recommended; ADR 0024 accepted on 2026-12-03 |
| D37 | How a rule template is written before the panel exists: ADR 0009 says "a template is a rule with holes and a form description" | A rule names `template:` and gives its values; the core expands it into an ordinary rule when the configuration is applied, and `jukelet config show` shows the expanded rule. The templates are data in the `defaults` layer, not code, which is what the exit criterion (V-8) asks. The form description comes with the panel (0.5) | B4 | decided by the owner on 2026-12-03: as recommended |
| D38 | The criteria of 0.3's scenarios that name what 0.3 does not have | S-04's parent raises the volume through the API, as D31 settled for 0.2 (the panel is 0.5). S-16's "Spotify tiles" are tiles of a source that needs the internet: radio on the devices, the simulated source in tests; Spotify joins in 0.4. S-28 passes without its card criterion (cards were taken out on 2026-12-01). S-03's "not recorded in history" is checked as progress and limit counters only, since history is 0.5. The roadmap's exit criteria are reworded so in G4 | G1 | decided by the owner on 2026-12-03: as recommended |
| D39 | Stream Deck Plus dials, touch strip and knob gestures: the project has no Plus, and supported means owned and tested (OSS-7) | Not in 0.3, as the Mini and the card readers: by 1.0 if the project gets a Plus, otherwise after 1.0, which the roadmap's re-tagging table already proposes. Nothing of 0.3 depends on dials | F | not in 0.3: the Stream Deck Plus was taken out by the owner on 2026-12-01, because the project has no such device; to be decided again when the project has one |
| D40 | The native Sonos announcement (`audioClip`): the local interface on port 1443 is not in Sonos's public documentation and is used by others with a key embedded in their library (R-06) | Build `pause-resume` and `when-silent` first; they are needed anyway for content that must not be overlapped. D1 tries `audioClip` on the reference speaker and records what it found; whether the plugin then uses an undocumented interface, and with which key, is the owner's choice after that record | D1, D4 | decided by the owner on 2026-12-03: as recommended; whether the plugin uses `audioClip` is asked again with the record of D1 |
| D41 | The local speech engine (R-07): Piper is GPL-3.0 and looks for maintainers; sherpa-onnx is Apache-2.0 and lists the same Polish voices | An external program in either case (ADR 0021), never linked or bundled. D1 measures both with the Polish voices and listens to English titles read by them; the default engine and voice are chosen from that record | D3 | decided by the owner on 2026-12-03: as recommended |
| D42 | On which boards the Polish voices are measured: the roadmap names the Raspberry Pi 4, 5 and Zero 2 W | The owner names the boards the project has and when one is free. Boards it does not have are recorded as not measured, and the measurement does not hold up the milestone longer than the run by hand (G2) | D1 | decided by the owner on 2026-12-03: as recommended; the boards and when they are free are asked before D1 runs |
| D43 | Where the persistent cache of metadata and artwork lives (NF-OFF-3) and how large it may grow | A folder `cache` in the state folder (ADR 0028), which may be deleted without losing anything a listener did; bounded (256 MiB unless set), oldest unused entries dropped first; an entry lives as long as its source says, or 30 days. The name is recorded against ADR 0028 as `state.db` and `identity.json` are | A3 | decided by the owner on 2026-12-03: as recommended |
| D44 | How the node knows that the system's clock is synchronised (ADR 0018, source 1) | Linux: the kernel's flag (`adjtimex`, not synchronised while `STA_UNSYNC` is set). macOS, a development platform: trusted, with a setting to say otherwise. A time-source plugin and a hardware clock (sources 2 and 3) wait for the integrations of 0.6 and for a device that has one | A1 | decided by the owner on 2026-12-03: as recommended |
| D45 | Incoming webhooks and the secrets of HTTP actions (F-ACT-4): the API listens on the node's own machine only until sign-in exists (0.5) | A narrow listener on the local network, as the media listener of D1: `POST /hooks/{token}` and nothing else, the token unguessable and made by the CLI. Secrets are set with the CLI and kept with the identity data (F-CFG-10), never in a configuration file. Outbound requests keep the limits of threat model 4.11 | C2 | decided by the owner on 2026-12-03: as recommended |
| D46 | HLS entries of the radio directory, now that a listener browses it (D21 left this for "before 0.3") | Not built in 0.3: such an entry is shown as not playable with its reason, as a configured one is. Rewriting playlists for Sonos is taken up when the reference household misses a station it has no plain address for | E1b | decided by the owner on 2026-12-03: as recommended |
| D47 | A clock far ahead. ADR 0018 says the time service never reports a time earlier than one it reported before, and the household date only moves forward. A board whose clock module is set years ahead, and that starts with an empty state folder and no network, therefore reports that future time; when the network comes and the clock is synchronised, the time stands still until the real time catches up, and the household date stays in the future, so daily limits never open a new day (found by the review of A1) | A new ADR that amends 0018: a trusted time replaces an uncertain one that is ahead of it, and moves the household date back to its own once, which opens one day's limits early at worst; a time that was ever trusted, or kept from a trusted one, still never goes back. Until then A1 follows 0018 as written | A1 (done as 0018 says), B3 | decided by the owner on 2026-12-03: as recommended; recorded as ADR 0033, which changes ADR 0018. A1 is changed to it before B3 |
| D48 | The shape of the tree provider port (ADR 0016) in the contract. The ADR names `roots`, `children(node, page)` returning nodes or entries, and `search`; the draft of `plugin-api.md` (section 5) has `roots`, `child-nodes` and `entries` apart, and `entries-by-prefix`. A folder has both subfolders and files, which one `children` returning nodes *or* entries cannot give. A plugin offers the port beside `source`, or the host makes a tree out of `source.children` | The draft's four functions, so that a node has child nodes and entries both; a node's name is text in 0.3 (the message form waits for the Fluent catalogue of ADR 0024). Offered by the source plugin itself: in WIT a world `tree-source-plugin` that exports `source` and `tree-provider`, linked plugins through `Source::tree()`, none by default. Against: a second interface for the radio, files and podcasts plugins, whose `children` already walks part of their tree. For: E2's configured trees and later packs use the same port, and a node key stays stable whatever the source's identifiers | E1a | decided by the owner on 2026-12-03: as recommended; recorded as ADR 0032, which changes ADR 0016's port |
| D49 | How a screen reaches a tree: the documents name exploration roots by `<source>/<node>` (`config-schema.md`, a profile's `exploration.roots`), but no placement opens one | A placement `explore: <source>` or `explore: <source>/<node key>`, as `series:` is one: a press opens a screen made from the node, its child nodes first as tiles that open them, then its entries as items, paged on the list screen of 0.2 and left with Back; behaviours by item type apply to the entries (F-BEH-3). Without a node, the roots. Against: a tree has no screen of its own to name in a profile's `screens`. For: no new kind of screen in the configuration, and any screen can hold a way into a tree | E1a | decided by the owner on 2026-12-03: as recommended |

## 3. Stages

A row is one pull request unless the work shows it must be split. "Hardware" says whether the work needs a real
device; such runs need the owner's permission (`AGENTS.md`).

Order: A1 and B1 need nothing of 0.3 and come first; A2, A3 and A4 follow A1 in any order. B2 needs B1, since its
actions pass the restrictions of B1 and both write the section `rules`; B3 needs A4 and the shape of the section
`rules` that B1 gives, since a counter belongs to a profile and a rule; B4 needs B2 and B3. B5 needs B2, because a
mode is started by a rule and ends on a timer, and its scenarios S-04 and S-23 need B4 too; B6 needs B1. C1 needs
B2 (timers); C2 needs B2. D1 is a measurement and may come at any time; D2 needs nothing of 0.3, but S-03's "not
recorded in limits" is shown only once B3 exists; D3 needs D2; D4 needs D3 and B4. E1a needs nothing of 0.3; E1b
needs E1a; E2 and E3 need E1a and A3; E4 needs E3; E5 needs B1 and E1a. G is last. Stage F, the Stream Deck Plus, is
not in 0.3 (section 2). 0.2 was closed on 2026-12-03, so no row waits for one of 0.2 any more.

Rows that need a device are built without it first, where they can be, and tried on the device later, as rows D2
and D3 of `plan-0.2.md` were: the code and its tests against the simulated output and the simulated speaker in one
pull request, the run on the device recorded in section 4 afterwards. The column Hardware says "later" for the part
that waits for the device. On 2026-12-03 the owner put every run on the Sonos speaker and the Stream Deck XL after
the rest of the work.

#### Work in parallel

From 2026-12-03 three sessions work on 0.3 at once (the owner's plan), each on a track of rows in its order; one of
them, the lead, also keeps this plan, answers the others' questions of order and scope, and says when a row that
another track waits for has landed.

| Track | Rows, in order | Waits for |
|---|---|---|
| Rules (the lead) | this plan's corrections, B1, B2, C1, B4, B5, then G3, G1, G4 | B4 for B3 |
| Time, counters, voice | A4, D2, B3, D3, C2, D4 | B3 for B1's section `rules`; D4 for B4 |
| Exploration | E1a, E1b, E2, E3, E4, E5, B6 | E5 and B6 for B1 |

What the tracks share, and how they keep out of each other's way:

- **The command path** (`jukelet-core/src/lib.rs`): B1 changes the gate every command passes. The other tracks keep
  their changes of it small until B1 has landed, and rebase on it then.
- **The plugin contract**: E1a takes version 0.6 (the tree provider port) and D2 version 0.7 (an output's strategies
  and the content-policy flags). If D2 lands first, it takes 0.6 and E1a 0.7.
- **Generated files** (`schemas/*.json`, the WebUI's `api-types.ts`, the renderer's reference images) are made again
  after every rebase, never merged by hand.
- **This plan**: a pull request changes the row it finishes; new decisions take numbers from the track's block
  (section 2). The collections of the node's state, the API's operations and section 10 of `config-schema.md` are
  added to, each row under its own name.
- **Merging**: by rebase, after the review and a green CI, on the newest `main`; each session says to the lead when
  its pull request has landed.

### A. Time, connectivity and the cache (ADR 0018; S-16, S-27)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| A1 | The time service: time reaches the core as an input with a confidence (*trusted*, *uncertain*), so that tests set the clock; the last known time kept with the journal's write budget and at shutdown; never earlier than a time reported before; the household's time zone; the household date, which only moves forward and under uncertain time advances by measured running time. The host's sources as D44 decides. S-27's first criterion | no |yes: `jukelet_core::time` takes `Input::ClockRead` (the system's time, whether it is synchronised, the zone's offset, the running time), reports the time with its confidence (`Core::now`) and the household date, says `ClockConfidenceChanged` and `HouseholdDateChanged`, and keeps the last known time in the collection `time` every minute of running, at shutdown and on every change; `household.timezone` by its IANA name, checked by the host with `jiff`; `jukelet_host::clock` reads the system's clock, on Linux with the kernel's flag (`adjtimex`, one `unsafe` call, for which the host crate denies `unsafe` instead of forbidding it), and `jukeletd run --untrusted-clock` never trusts it; a node has a clock only when the program gives it one (`Node::use_clock`), so tests of the host stay alike on every machine. S-27's first criterion is a test of the core and of the host over the state database. Not done: a query of the time in the API and the panel's notice (0.5); the journal of blocked interactions still stamps with the system's clock |
| A2 | The connectivity service: the local network, the internet and each source's service, from the outcome of real requests and a slow probe; resolution takes the states, so an item whose source cannot be reached gets the "offline" badge, apart from "unavailable" (F-TILE-3, D11), and feedback at once on a press (NF-OFF-2); when a state returns, the tiles are made again and the sources asked, without a restart (NF-OFF-5) | no | yes: `Form::needs_internet` says which forms need the internet (a service's URI, a stream at a host that is not local by its address or name) and `Form::needs_network` (all but a file on the node); the core takes `Input::Connectivity` (whether the node has a network, whether the internet answers, and the items whose sources said they could not reach them), shows the badge `Offline` (a plug) on the tiles of such items in place of `Unavailable` and on those of items that the station's output would play but not from forms that need nothing away (without a network, not through the file server or the stream proxy either), passes over forms that need what is away when it plays, and refuses a press on them at once with `Refusal::Offline`; `describe` tells a source that said `unreachable` apart from one that has not answered yet, which stays without the badge; `jukelet_host::connectivity` probes on a thread of its own: a route out of the machine (a UDP socket connected to a documentation address, nothing sent) and a TCP connection to at most three hosts of the household's own items that need the internet, which answer by taking or refusing it, from a different host at each look and with a host that failed while another answered tried last, every 5 min while the internet is there, every 30 s while it is not, and within 10 s when a source says it cannot reach its service, an output refuses to start or a start never becomes audible; the node hands changes to the core, says them in the log, and asks the sources at once when the internet is back; `jukeletd run` uses it, the demo and the tests do not (`Node::use_probe`). Tried by hand on macOS on 2026-12-03: a host that answers, a name that does not exist and an address that does not answer gave what they should. Not done: the API and the panel do not show the state (0.5); a source whose plugin keeps a failure for a while is asked again but may answer from that; the stream proxy's failures do not ask the probe, as the proxy runs apart from the node; a household whose only host on the internet is gone sees the internet away, and one whose items needing the internet are all services' URIs has no host to try until the first service's plugin names its own |
| A3 | The persistent cache of metadata and artwork (NF-OFF-3, D43): library screens are drawn from it first and refreshed behind, so they look the same without a network and after a restart; lifetimes from the source. S-16 passes except its limit criterion, which B3 brings | no | yes (2026-12-03): the cache of descriptions. `jukelet_host::cache` keeps what a source said of each item of the configuration (title, forms, type, whether it has entries) in a file of `cache/items` in the state folder, written beside and renamed, again only when it changed or half its life (30 days, D43; the contract gives no lifetime yet) has gone; bounded to 256 MiB, the files used least recently dropped first; a file that cannot be read is removed. `Node::start_cached` takes it: an item whose source answers `unreachable` or `timeout` is shown as the cache kept it from the first image on, offline (A2) while its source says `unreachable` (the core now takes such an item as offline even when it knows it), and is asked for again at once, every 30 s and after a change of the configuration, so that what the source says when it answers replaces it; the minute's sweep never replaces what the node knows with the cache's older description; an item the source does not have is forgotten, and a file not used for 30 days is dropped. `jukeletd run --state` makes the folder, and runs without it, saying why, when it cannot. S-16's first criterion is a test of the host (`tests/cache.rs`). Then the artwork (2026-12-03): an item's tile shows the picture its source has of it where neither the placement nor `core.icon` gives an icon (`ImageRef::Artwork`), and is drawn as without an icon until the picture is had. The node has it as the source says, from its address through the node's HTTP client with that client's limits, on the thread of the image service, or as the source hands it over, asked a few at a time after a screen is drawn; it keeps the bytes beside the description in the cache, under the same bound; while the source cannot give it, and after a restart, the cache does. At most 64 pictures of items are kept decoded, those drawn last. One that could not be had is asked for again a minute later, and then after twice as long each time up to an hour, so that it shows when its source, the network or its server is back; at once when its source gives another address. While the internet is away, an address on the local network is still fetched. S-16's second criterion, labels and cover art from the cache, is a test of the host (`tests/artwork.rs`). Not done: a picture is not looked at again while the node runs: dropped from memory and drawn again, it is taken from the cache, so a new cover shows only after a restart; the now-playing widget shows no artwork yet; a size of the cache set by the household; exploration screens (E3) |
| A4 | ADR 0033 in the time service (D47): a trusted time earlier than the time reported, when every time reported since the last trusted one was uncertain, replaces it once, moves the household date back with it, and says in the log how far; a time that was ever trusted, or kept from a trusted one, still never goes back. The record in the collection `time` therefore says whether the time it keeps came from a trusted one, and a record written before reads as it did. Tests of the core and of the host over the state database; S-27's criteria still hold. Needed before B3, as D47 says | no | yes: the record of the collection `time` says `trusted`, whether the time the household date is counted from (`counted-ms`) is a trusted time moved on by running time; a record without it reads as trusted, so that it never goes back, as before. A trusted reading earlier than the time reported, when the reading before it was not trusted, takes the time back: to the reading, if the service never had a trusted time, and then the household date becomes the reading's date; otherwise no further back than the trusted time moved on by running time, which a system's clock ahead at start had passed, and the date, counted from that time, stays. The core says `TimeWentBack` (by how many milliseconds) before `HouseholdDateChanged`, keeps the time at once, and the host says in the log how far, in days and hours. A record that was never trusted and is restored after a trusted reading is passed over; a trusted record restored after readings that were never trusted gives the time the date is counted from and the date. `TimeWentBack` also says whether the time was counted from a trusted one, so that the log says which of the two happened. Tests of the core (`time.rs`, `tests/time.rs`) and of the host over the state database (`tests/time.rs`). For B3: a `HouseholdDateChanged` to an earlier date drops the counters of the dates after it (ADR 0033) |

### B. Rules and modes (ADR 0009; S-04, S-23, S-28)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| B1 | Rules as documents and restrictions in the command gate: the section `rules` with scope, conditions (`all`, `any`, `not` over typed predicates) and `restrict`; checked when the configuration is applied; for every command the restrictions that apply are computed, the strictest value wins per key, and a refusal names its rule and its feedback. The first keys: `play: deny` with an item filter and `volume.max`, which takes over a profile's ceiling and shows the "max" badge; a sequence is refused as a whole or clamped (S-31's ceiling criterion). The "why" of a refusal in the API. A benchmark keeps the gate inside the command-accept budget | no | |
| B2 | Triggers and one-off actions: time of day, inactivity, playback events, a press, a change of profile or mode; an action runs through the command path with the rule as its origin, so wider restrictions bind it; schedules under uncertain time (`when-uncertain`, `catch-up`; S-27's schedule criterion); timers as state with a deadline. The rule log (F-RULE-6): a journal with the confidence of the time, read through the API and the CLI; the journal of blocked interactions (row A3 of 0.2) stamped with the time service's time and its confidence, which A1 left with the system's clock | no | |
| B3 | Counters (F-RULE-1): named, of a profile and a rule, with a window on the household date; kept through the storage effects, so a restart without a network keeps the count (S-16, S-27); the grace period as an increment taken back when the item is replaced in time; a command of the API and the CLI to reset one | no | |
| B4 | The rule templates (D37): daily count limit and daily time limit with grace, overrun and fade (C-08), quiet hours, a volume ceiling by time of day, the sleep timer with a fade (the core lowers the volume in steps and stops, keeping the position), schedules, the return to the default profile at a set time; a badge for every refusal (F-RULE-5), its spoken message with D4. S-01's limit criterion and S-31's limit criterion pass. The PoC's story limit (grace period, closed category, 🌙 badge) is read from the PoC's code, whose checkout the owner names (the requirements and S-23 describe what it does), and reproduced by a template | no | |
| B5 | Modes (F-PRF-13): named overlays on a station or profile with their screens, behaviours (rung 10 of the cascade) and rules; `mode.start` with an end, started by a rule; the active profile, its counters and progress are unchanged under a mode. S-04 and S-23 pass | no | |
| B6 | Series in *unlock* mode and its pace (F-PRG-3, C-07): a restriction on the series' items for the profile, checked on every play command whatever the path; the series screen shows the entries up to the first unfinished one; "locked" feedback elsewhere. S-28 passes without its card criterion; its search criterion once E4 exists | no | |

### C. Scenes, HTTP actions and webhooks

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| C1 | Scenes (F-ACT-5): the section `scenes`, named sequences on the executor of 0.2; a scene may call a scene, a cycle is an error; the step that stops playback after a time, which is a timer of B2 | no | |
| C2 | HTTP actions and incoming webhooks (F-ACT-4, D45): named requests with method, headers and body, secrets from the identity data, the limits of threat model 4.11; a webhook as a trigger of a rule | no | |

### D. Speech and announcements (ADR 0021; S-03)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| D1 | The measurements (R-06, R-07), as checks in `spikes/` and a record in section 4: on the reference speaker, the latency of an announcement and whether the state comes back, per strategy (pause and resume over a file, over a radio stream; `audioClip` if the speaker answers, D40); the Polish voices of both engines on the boards of D42, with synthesis time for typical utterances and English titles listened to. The result picks the defaults | yes | |
| D2 | The announcement service: an output declares its strategies (the contract's next minor version); the core tries them in ADR 0021's order, limited by the content-policy flags of what plays, which the contract gains here and the simulated source sets; requests queued per output with a priority and a greatest age, a newer one of a kind replacing a waiting one; the session is *interrupted* (no takeover, no limit count, F-PRG-9); the state restored from the core's own record, tried twice, and left paused at the stored position when it fails; "cannot speak now" as feedback. `pause-resume` and `when-silent` in the simulated output, the node's own output and Sonos; `duck` on the node's own output; `native-overlay` as D40 decides | later: the strategies on a Sonos speaker; the rest against the simulated speaker first | |
| D3 | The speech service (F-ACT-11): a template and its values become audio through a provider; the providers *recorded*, *cached* and *local engine* as an external program (D41); utterances cached by provider, voice and text; the fixed ones made ahead at low priority when the configuration changes, so that they exist offline; voice and language from the profile (D36). Both engines of D41 can be built as providers before D1; which is the default waits for D1's record | no | |
| D4 | What is said: "what's this song?" from the stream's metadata, or that the station does not tell (F-ACT-8); "what's this?" on a long press, which speaks the tile's name and does not run its action (F-ACT-9); the spoken message of every refusal (F-RULE-5); and of F-ACT-10's examples those that need nothing new: "what time is it", "how many stories are left today", "who is listening", "random story", "good night" as a scene. "What's the weather" needs an HTTP source of data and "what played last" needs history (0.5); the row says which were built. S-03 passes | later: "what's this song?" heard on the speaker; the rest in tests first | |

### E. Exploration (ADR 0016; S-20)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| E1a | The tree provider port in the contract as ADR 0032 says (roots, child nodes and entries apart, search; a world `tree-source-plugin`, and `Source::tree()` for linked plugins; contract 0.6, section 3), the tree of local files (folders), screens made from nodes on the list screen of 0.2, child nodes first and then entries, paged; default behaviours by item type on them (F-BEH-3); the placement `explore:` (D49). Split from E1 on 2026-12-03, as one pull request would have been too large | no | yes (2026-12-03): contract 0.6 has `interface tree-provider` and the world `tree-source-plugin` as ADR 0032 writes them, with the node's `icon` as an `artwork`, as an item's picture is (`plugin-api.md`, section 14); `Source::tree()` gives a linked source's tree, none by default, and the conformance test passes over it; `jukelet_sdk::tree::check` is the suite every tree passes, and the simulated source has a tree of its folders. The local files source offers its folders: a node per folder keyed by its identifier, its folders as child nodes and its audio files as entries, and a node `.` for the files at the top of the media folder; it answers `not-supported` to a search. A placement `explore: <source>[/<node key>]` (D49, `config-schema.md`, "Trees as built") gives `Target::Explore`; a press asks the host with `Effect::ListNode`, and the host asks the source's tree for at most 500 child nodes and 500 entries, each entry with its forms, again for 10 s while it answers `timeout`, and answers with `Input::NodeListed` or `Input::NodeNotListed`, which marks the key and is said in the log. The core opens `ScreenId::Tree` (`@tree/<source>/<node key>`): "back" unless the template has it, the child nodes, each a key that opens it under its name, then the entries without those hidden for the profile; an entry is pressed as any item is, so the behaviours of its type apply (F-BEH-3), and the entries after it follow as the household's or the profile's `core.next` says. Tests: the core (`tests/trees.rs`), the host with the simulated source and with the local files source over a folder (`tests/trees.rs`, `tests/folders.rs`), the suites. Not done: a node's icon is not drawn (E3, with the artwork of exploration screens), and a node's entries are not sorted by title; nothing checks when the configuration is applied that a source offers a tree, which the press finds; the radio and podcasts trees are E1b |
| E1b | The source-native trees of the radio directory (tags, countries, languages) and of podcasts (feeds); HLS entries as D46 decides | no | yes (2026-12-03): the radio source offers a tree (`plugin-api.md`, section 14; `config-schema.md`, "Trees as built"): `stations`, the configured ones, and with the directory `countries`, `languages` and `tags` (the 1000 with most stations, as the directory's lists order them by `stationcount`), whose nodes `country/<code>`, `language/<name>` and `tag/<name>` list their stations by `bycountrycodeexact`, `bylanguageexact` and `bytagexact`, the most voted first, paged, with the term escaped in the path; the paths and fields were checked against the directory's documentation (server 0.7.51) on 2026-12-03. The lists of countries, languages and tags are kept once read; a placement may name a tag outside the 1000, and a tag with a `/` is left out, as a server need not route one escaped in a path. An HLS station of the tree is offered in the encoding `hls`, as everywhere, and an output that cannot play it refuses it with the reason (D46; `jukelet-host/tests/directory.rs`). The podcast source offers a node per feed, `feed/<key>`, named and pictured as its item, whose entries are its episodes with the cursors of its children. A screen opened from a placement is named as its key is, since a tree names a node only among the child nodes of another, which E1a left to the node key's last part. Tests: the tree suite and the trees by hand for both sources, and the host over the radio source with a made-up directory. Not done: neither tree searches (E4); no test against the real directory, as the radio's other tests make none |
| E2 | Configured trees (F-EXP-3): the section `trees`, with listings as lists of items or as queries the source runs; node keys stable, so that history, behaviours at rung 6 and branch limits can name them | no | |
| E3 | Caching and the request budget (F-EXP-9): nodes and entries in the cache of A3; tiles with their labels at once and artwork after; the next page fetched ahead; every call of a provider through the source's limiter, playback before exploration (A-6). A benchmark keeps a cold transition inside its budget | no | |
| E4 | Letter search (F-EXP-4, F-EXP-5, C-17): a screen of letters from the profile's language, grouped on small grids; after each letter the provider's `search` or a filter of the cached listing; a match on the start of any word | no | |
| E5 | Exploration governed by the profile (F-EXP-7, F-RULE-4): off, limited to named roots, behind the PIN, without explicit entries; these are restrictions of B1, checked when a node is opened. S-20 passes | no | |

### F. Stream Deck Plus (F-CS-1)

Not in 0.3: taken out by the owner on 2026-12-01, because the project has no Stream Deck Plus; by 1.0 if one
arrives, otherwise after 1.0 (`roadmap.md`, the re-tagging table). With it wait the dial and touch events of the
surface contract, the protocol of the Plus in `streamdeck-protocol`, the anchors `dial <n>` in templates (refused
since D10) and the knob gestures (turn, press, turn while pressed) as actions.

### G. Closing the milestone

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| G1 | The scenarios as tests in demo mode, each test named after its scenario: S-03, S-04, S-16, S-20, S-23, S-27, S-28 as D38 reads them; the criteria of S-01 and S-31 that waited for rules | no | |
| G2 | The run by hand on the project's devices: a daily limit reached and spoken, quiet hours, the sleep timer's fade, "what's this song?" over a radio station with the station playing again at its volume, the radio tree browsed to a station, an evening with the network cable out and a restart; recorded in section 4 | yes | |
| G3 | The review of the core crate for V-8 (exit criterion): no code of the core names a limit, a story or a category of the PoC; the PoC's story limit is a template and data. The findings and what became of them are recorded here | no | |
| G4 | The documents: the roadmap (with D38) and `docs/README.md`, section 10 of `config-schema.md` with what is read, `plugin-api.md` with the contract as built, the statuses of the ADRs, `risks.md` with what D1 measured (R-06, R-07) | no | |

## 4. Runs and measurements on the project's devices

Nothing recorded yet. A row marked "yes" under Hardware records here what was run, on which device, on which date,
and what was heard, seen or measured.
