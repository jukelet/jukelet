# Jukelet – Plan of milestone 0.2

> Working plan, written 2026-12-01. The scope and the exit criteria are those of [`roadmap.md`](roadmap.md),
> section 0.2; this document only orders the work. It is kept current: a pull request that finishes a row marks
> it, and a pull request that changes the order says why.

Milestone 0.2 is done in **stages**, as 0.1 was ([`plan-0.1.md`](plan-0.1.md)). A stage is worked on in one
session of a coding agent, which starts from this document and from `AGENTS.md` and knows nothing else of earlier
sessions. Whatever a later stage needs to know is therefore written here or in the documents this one points to,
not left in a conversation.

## 1. Where 0.2 starts

What the code of 0.1 gives 0.2, as found on 2026-12-01 by reading `main` at `91be39b`:

- **Profiles** exist only as `profiles.<key>` with a name, a home screen and a volume ceiling
  (`crates/jukelet-core/src/config.rs`, `ProfileDocument`). A station has one `default-profile` and nothing
  switches it: no active profile, no selectable profiles, no PIN, no return.
- **Playback** keeps one request per output (`crates/jukelet-core/src/playback.rs`, `Playback`): no session, no
  owner, no queue; a new play replaces the old one. The module says so and points at ADR 0014.
- **Storage**: the port (`crates/jukelet-core/src/storage.rs`: records, journals, atomic batches), the in-memory
  store, the SQLite store in the host (write-ahead log, `synchronous = FULL`) and their contract suite exist. The
  core emits no storage effect yet and `jukeletd` opens no store: nothing a listener does is kept.
- **Input** arrives as `key_down` and `key_up` from surface plugins (`host-events`); the API's `surface.press`
  has a `gesture` field whose only value is `press`. No other input kind (card reader, keyboard) exists.
- **Sources**: local files (folders, tags, artwork) and radio. The source contract has `roots`, `get`,
  `children`, `forms` and `artwork`; nothing about release dates, podcasts or series.
- **Outputs**: Sonos and the node's own output, contract 0.3 (`play`, `stop`, `pause`, `resume`, volume, position
  and metadata events). A `play` request starts from the beginning: there is no start position and no seek.
- **Behaviours, collections, favourites, cards**: none.

Open in 0.1 and not needed by 0.2: HLS in the stream proxy (C3b), the Linux HID backend (D3), the Stream Deck Mini
(D-2). The hardware pipeline moved to 0.5 (owner, 2026-12-01); like 0.1, 0.2 shows its hardware criteria once by
hand on the project's devices and records the run in section 4 of this document.

## 2. Decisions the plan waits for

Only the owner decides these. A stage that depends on an open decision stops at it and asks. The numbers continue
those of `plan-0.1.md`, so that a decision number names one decision in the whole project.

On 2026-12-01 the owner took the card readers out of 0.2: "czytniki kart rfid powinny wylecieć do wersji 1.0 lub
później, aktualnie nie mam takiego urządzenia" (the RFID card readers should go to 1.0 or later; I do not have such
a device now); and of the rest: "reszta zgodnie z rekomendacją" (the rest as recommended). The State of each row says
what that settles; the Recommendation is what was recommended before the decision.

| No. | Decision | Recommendation | Needed by | State |
|---|---|---|---|---|
| D23 | ADRs 0010 (behaviour cascade), 0012 (series and progress), 0013 (profiles and users), 0014 (sessions) and the section "Action sequences" of 0009 are proposed; 0.2 builds them | Accept the four ADRs, and 0009 when 0.3 starts; until then E2 follows its section on sequences as a proposal. What 0.2 leaves out of them (private profiles, users, modes and rung 10, takeover with resume, foreign sessions, *unlock*) is postponed by the roadmap, not a deviation | A, C, D, E | decided by the owner on 2026-12-01: as recommended; ADRs 0010, 0012, 0013 and 0014 accepted on 2026-12-01, ADR 0009 stays proposed until 0.3 |
| D24 | Where a session's queue lives: in the core, which gives the output one item at a time, or in the output (the Sonos queue) | In the core: the same for every output, needed for series and "what plays next", and the source of truth for progress. The gap between items on Sonos is measured in D3; a queue handed to the output becomes an optimisation of the plugin if the gap is audible | D3 | decided by the owner on 2026-12-01: as recommended |
| D25 | Starting an item at a stored position | Contract 0.4 adds a start position to the play request; a plugin whose device cannot start at a position starts and seeks by itself, and says in the item's first position event where it really began | D2 | decided by the owner on 2026-12-01: as recommended |
| D26 | Where a PIN is kept. Configuration files are written by hand and never rewritten by the program (ADR 0005) | `pin: required` in the profile's configuration; the PIN itself set with the CLI or the API and kept as an Argon2id hash with the identity data in the state folder (F-CFG-10, ADR 0028). Alternative: a hash written by hand into the file | A3 | decided by the owner on 2026-12-01: as recommended |
| D27 | Gesture timings and the cost of the double press. A tile that has a double press can know a single press only when the window has passed, which the press-feedback budget (100 ms) does not allow | Long press at 600 ms, fired while the key is held; double press within 300 ms; the press feedback is shown at once on every key, and only the action of a key that has a double press waits for the window. Both times settable per household | E1 | decided by the owner on 2026-12-01: as recommended |
| D28 | Which card readers 0.2 supports. Supported means owned and tested (OSS-7) | One keyboard-emulating USB reader and one PC/SC reader (for example an ACR122U) that the owner has or buys; the owner names the devices | F2, F3 | not in 0.2: the card readers were taken out by the owner on 2026-12-01; to be decided again when the project has a reader |
| D29 | A keyboard-emulating reader is a keyboard: its digits must not reach other programs, and on macOS reading a keyboard needs the "Input Monitoring" permission | Linux: evdev with an exclusive grab, a udev rule in the repository. macOS: tried on the device in F2; if exclusive reading is not possible there, macOS supports PC/SC readers only, and the documentation says so | F2 | not in 0.2: the card readers were taken out by the owner on 2026-12-01; to be decided again when the project has a reader |
| D30 | How a card reader meets the plugin contract | A new interface `reader` in contract 0.4 (card tapped with its identifier, card removed, whether the reader reports removal); a station lists its readers beside its surfaces. A reader is not a surface: it has no keys and no images | F1 | not in 0.2: the card readers were taken out by the owner on 2026-12-01; to be decided again when the project has a reader |
| D31 | The criteria of S-09 and S-18 that name the panel, which comes in 0.5 | In 0.2 they are met through API queries and the CLI (blocked attempts, the profiles that use a screen); the panel shows the same queries in 0.5. S-18's Mini criterion runs on a simulated 6-key surface, since the owner took the Mini out on 2026-11-30 | A | decided by the owner on 2026-12-01: as recommended |
| D32 | Which values of "what plays next" (`core.next`, F-BEH-2) 0.2 builds | `none`, `container` (the rest of the album or folder), `series` and `shuffle`. `artist` and `group` wait for a source that has artists (Spotify, 0.4); "custom rule" for the rule engine (0.3) | C3, D3 | decided by the owner on 2026-12-01: as recommended |
| D33 | The XML parser of the RSS source | A pure-Rust parser under MIT or Apache-2.0, chosen in G3 after checking the current versions and licences; to be listed in the decision record of the row | G3 | decided by the owner on 2026-12-01: as recommended |
| D34 | How a power cut is shown before a Raspberry Pi is available. The owner said on 2026-12-01 that B2 cannot be done on a Pi for a few days. SIGKILL alone does not lose what the operating system holds but has not written | In CI, besides SIGKILL, a file system that loses unsynced writes on command (for example LazyFS, a FUSE file system made for this, Linux only; its state and licence checked in B2, run as a separate program); the Pi run by hand later, not part of the exit criterion | B2 | decided by the owner on 2026-12-01: as recommended |
| D35 | The names of the files the node writes into its state folder beside `managed.yaml` (ADR 0028 names only that one) | `state.db`, the state database (B1), and `identity.json`, the hashes of the PINs (A3, D26); recorded here, since an accepted ADR is not edited | B1, A3 | decided by the owner on 2026-12-02: as recommended |
| D36 | How a PIN is entered and how long it is | Four digits, always, so that the screen takes it at its last digit and a surface of six keys needs no key to confirm; `jukeletd pin` reads it from the first line of standard input and does not show it when that is a terminal | A3 Built: `jukeletd pin` hides the PIN on a terminal. | decided by the owner on 2026-12-02: as recommended |
| D37 | The lockout after wrong PINs | Three wrong PINs in a row lock the switching to profiles with a PIN for five minutes, settable per station as `pin-lockout`; the count and the lock outlive a restart, the lock with the time it had left when it was kept, since the time the node is off is not known | A3 | decided by the owner on 2026-12-02: as recommended |
| D38 | The names of the screens the core makes (`Profiles`, the digits of a PIN), which are in English | Left in English until a household or profile language is built; open | A3 | decided by the owner on 2026-12-02: as recommended |
| D39 | "Back" on a screen the core makes, when the household's template has a slot of "back" that a small grid does not show | The navigation adds a key of its own only where the template's slot of "back" is not on the grid, for the lists of C3, the switcher and the digits of a PIN, so that none is without a way back and none has two | A3, C3 | decided by the owner on 2026-12-02: as recommended |
| D40 | The "CLI" of D31: no program asks the API's queries from the command line, so it is `curl` so far | `jukeletd query <name> [key=value …] [--node <address>:<port>]` prints the answer of any query as JSON, which serves `station.blocked` and A4's query alike | A3, A4 Built: `jukeletd query`. | decided by the owner on 2026-12-02: as recommended |
| D41 | How long the journal of blocked interactions (S-09) keeps its entries | Every entry of the last 90 days; older ones only while the journal has no more than 1000 entries in all | A3 | decided by the owner on 2026-12-02 in those words |
| D42 | Two stations that name the same output | Refused: each station's active profile, volume ceiling and play and pause would act on one speaker; two devices in one room are one station with two surfaces. Sharing waits for a case and a decision of whose limit holds | A5 | decided by the owner on 2026-12-02: as recommended |

## 3. Stages

A row is one pull request unless the work shows it must be split. "Hardware" says whether the work needs a real
device; such runs need the owner's permission (`AGENTS.md`).

Order: A, B and C do not depend on one another and may be worked on in any order. D needs B and C. E1 needs nothing;
E2 and E3 need D. G1 and G2 need B and C; G3 needs nothing and may come at any time. H is last. Stage F, the card
readers, is not in 0.2 (section 2).

### A. Profiles and stations (ADR 0013; S-09 without its card criterion, S-18)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| A1 | The station's active profile: a station lists its selectable public profiles (F-PRF-9) and holds the active one, starting with its default; the API's query and command for a station's profile and the event of a change (F-PRF-2, F-PRF-5); the active profile as a widget for template slots (F-PRF-7) | no | yes: `selectable-profiles` on a station, a profile's `icon`, the active profile in the core with its home and volume ceiling, a switch that takes every surface to the new home, `station.profile`, `station.switch-profile` and the stream topic `station`, the widget `active-profile` (#95). Screens attached to profiles (F-SCR-1) moved to A4, which brings the query of the profiles that use a screen |
| A2 | Switching on the device and the automatic return: the action `profile.switch`, a switcher screen made from the station's selectable profiles; the return to the default profile after inactivity, which is no input on any surface of the station (F-PRF-8, F-PRF-12). The option "stay while the profile's own session plays" is added in D1. The return at a set time needs the clock of 0.3 | no | yes: `action: profile.switch` with `with: { profile }` on placements, a key named and drawn as its profile unless it says otherwise, and one for a profile the station does not offer marked unavailable and refused; `return: { after-inactivity }` on a profile, counted from the last press on any surface of the station, a press through the API included, or from the switch. The switcher screen made by the core moved to A3, which builds the first screen the core makes itself (the PIN's digits); until then a household writes its switcher as a screen of `profile.switch` keys |
| A3 | The PIN screen (F-PRF-4, F-PRF-10; S-09 except its card criterion, which waits for card readers): digits laid out for the device's grid (32, 15 and 6 keys), feedback on a wrong PIN, lockout after the configured number of failures for the configured time, the blocked attempt as an event and a journal entry (needs B1); the PIN kept as D26 decides | no | yes, in three pull requests. The first: `switch: { pin: required }` on a profile; the PIN of four digits (so that the screen takes it at its last digit and a surface of six keys needs no key to confirm) set with `jukeletd pin <profile> --state <folder> [--clear]` and kept as an Argon2id hash (RustCrypto `argon2` 0.6.0, MIT OR Apache-2.0, its default parameters) in `identity.json` in the state folder, written whole and readable by its owner only; until the screen of the digits exists, a device's switch to such a profile is refused as `SwitchRefusal::PinNeeded` and the key marked, while the API switches without a PIN as F-PRF-4 allows. The second pull request, on the screens the core makes of C3: the switcher `@profiles` (`action: profile.switcher`) and the digits `@pin/<profile>`, a dialogue that a surface leaves for the screen before and does not come back to, laid out by the household's template and paged on small grids (tried on six keys in a test); the fourth digit asks the host to check the PIN against `identity.json`, which `jukeletd run --state` reads at the start and refuses to start without when it cannot; a wrong PIN is said on the screen and in the log; `pin-lockout: { failures, for }` on the station (3 and 5 minutes without it) locks the switching to profiles with a PIN, every surface leaves the digits, and a key of such a profile is refused until the time has passed; the count and the lock are the first record the core keeps (collection `pin`), so a restart does not lift them; the PIN is checked on a thread, and a profile without one leaves the digits uncounted. The third pull request: the blocked interactions (each wrong PIN, the lock it sets and a press refused while it holds, with the surface where it is known) are journaled by the host in the journal `blocked` of the state database with the time of the node's clock, every entry of the last 90 days kept and older ones only while there are no more than 1000 (D41), and the query `station.blocked` gives them, oldest first, a hundred at a time after a position (D31; on the command line `jukeletd query station.blocked station=<key>`, D40). The core still knows no time of day: the time of an entry is the host's to give, as with every journal it writes, so the clock of 0.3 is not needed here and nothing of it is built. The name `identity.json`, like `state.db`, is for the owner to record against ADR 0028 |
| A4 | Screens attached to profiles, which a profile can hide (F-SCR-1, moved from A1); layout templates per profile: inheritance household → profile → screen (F-SCR-3, ADR 0011), and the query of the profiles that use a screen (D31). S-18 passes, its Mini criterion on a simulated 6-key surface | no | in part, in a first pull request: a profile's `screens` (attached screens, each with the placements it hides; one that is not attached is hidden with every placement that opens it; without the list, every screen) and `layout-template` (between the household's and a screen's own, also for the screens the node makes; a fixed layout is checked against it). In a second: a virtual surface's `id`, the name of its device (`deck` without it), and a line in the log for a name that devices of two surfaces have, which the API reaches only one of; refusing such a device, as first meant, would have turned off a deck that works, and two decks named alike keep their own places since 0.1. To come: the query of the profiles that use a screen, and S-18 |
| A5 | Several stations, each with its surfaces, output, profiles, light and navigation (F-CS-9, ADR 0013): the configuration takes more than one, and the API names them; added on 2026-12-01 with A1, because S-18 needs two devices with two profiles. Comes before A4 | no | yes, in three pull requests (#110, #114 and the third): the configuration takes several stations, each checked on its own, and refuses two that share an output (D42); the core keeps each station's navigation, light, volume ceiling, profiles and their return, PIN and lockout (`pin/lockout/<station>`) and output; the host runs every station, its surfaces attached to it, journals what each blocked under its key, and the queries and commands of every station answer for it (`behaviour.explain` takes an optional `station`; `node.overview` describes each station with its output and surfaces in `station-details`, which the WebUI and `jukelet status` use; its `default-output` is the first station's). Not built: two Stream Decks on one machine, which need `match` of the schema draft (`streamdeck` is every deck of the machine and can be a surface once); virtual surfaces report the device `deck`, so that two of them are listed once by the API and only the first is reached by name (A4 gave a virtual surface its `id`, and says such a name in the log; it does not refuse the surfaces). S-18 on two decks waits for `match`; with one deck and a virtual surface it runs. Not run on devices |

### B. Listener state that survives a power cut (ADR 0006, NF-REL-2)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| B1 | The core's storage effects: the core gives batches of writes as effects; `jukeletd` opens the SQLite store in the state folder (ADR 0028), executes them, and gives the core its records at the start before the first screen; demo mode keeps the in-memory store | no | yes: `Effect::Store` with the writes of a step as one batch, `Input::Restored` with each collection of `jukelet_core::RESTORED` read whole before any surface attaches, and `Input::StoreFailed`, said as `Event::StateNotKept` and in the log; `jukeletd run --state <folder>` keeps it in `state.db` there, created with the folder, and refuses to start on a file that is not a database; without `--state`, and in demo mode, the state is in memory. As the owner chose on 2026-12-01, B1 is the mechanism alone: no collection is kept yet, and the first record (the journal of blocked PIN attempts) comes with A3. ADR 0028 says that it is extended with the names of the state database; the owner decides how that is recorded, since an accepted ADR is not edited |
| B2 | The power-cut test (exit criterion; D34): a test kills `jukeletd` with SIGKILL at random points during playback and writes, starts it again, and checks that the store opens and that at most one sampling interval of position is lost (NF-REL-2); the same test on a file system that drops every write not yet synced to the disk when it is told to, which is what a power cut does and SIGKILL does not. A real power cut on a Raspberry Pi is done by hand when the owner's Pi is free, recorded in section 4, and does not hold up the milestone | no | |

### C. Behaviour cascade (ADR 0010)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| C1 | Behaviour definitions and resolution: rungs 1 to 9 (rung 10 waits for modes, 0.3), values in the household, by item type, by profile, on screens, on items and on placements; validation names the places a value may be set; resolution gives the value with its rung and place; the "why" query in the API (F-BEH-1). A benchmark of a 32-tile screen keeps resolution inside the warm-transition budget | no | yes: `jukelet_core::behaviour`; the places as `config-schema.md`, section 10, "Behaviours as built" says, values for one profile on screens, placements and items under `profiles`; no behaviour of the program yet, so every value is refused until C2 and C3 register theirs; `behaviour.explain`; the benchmark in `performance-budgets.md` |
| C2 | Item overrides (F-SRC-6): `core.label`, `core.icon`, `core.hidden` in the section `items`, for everyone or for one profile, on tiles and in lists | no | yes, on tiles and on the now-playing widget, for the active profile; set on items only, and a placement's own label and icon win; `config-schema.md`, section 10, "Behaviours as built". In lists with the list screen of C3 |
| C3 | The core behaviours of F-BEH-2 that 0.2 needs: `core.on-enter` for albums, folders and podcasts (show the list, or play), `core.next` as D32 decides, sorting and hiding entries in a list | no | yes: `core.on-enter` (`list`, `play`) and `core.sort` (`source`, `title`); a press on a container lists its entries on a screen of their own, with the household's template, and C2's overrides apply in it; `config-schema.md`, section 10, "Behaviours as built". Contract 0.4 says the kind of an item. `core.next` moved to D3, decided by the owner on 2026-12-01: what plays after an entry needs the queue, which does not exist before D3, so a folder without a form of its own shows its list until then |

### D. Sessions, progress, queues and series (ADR 0012, ADR 0014; S-01)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| D1 | Sessions with an owner (F-SES-1, F-SES-9): one session per output, owned by the station's active profile, with its origin and the states of ADR 0014; it replaces `Playback`'s one request per output. A new play replaces the session after writing its progress, without resume (resume is 0.5). The owner as a badge on the now-playing widget (F-SES-6); A2's "stay while playing" | no | yes: `playback::Session` with its owner, the surface whose press started it, and the states starting, playing and paused (`SessionState`); `Core::session`; the owner in the API's `playback.now-playing`; the badge on a station with more than one profile, `config-schema.md`, section 10; `return: { stay-while-own-session-plays }`. Writing progress on replacement comes with D2, which writes progress. When private profiles come (postponed, D23), the owner of a private profile's session must be hidden in three places: the badge, its words and `owner` in `playback.now-playing` (F-SES-6: "another profile") |
| D2 | Progress per profile and item (F-PRG-1, F-PRG-4, F-PRG-6): the position sampled from the output's events, written on pause, stop, change of item, replacement and shutdown, and otherwise every 30 s; "finished" as configured; starting at a stored position (contract 0.4, D25) in the simulated output, the node's own output and Sonos; progress badges on item tiles (F-PRG-7) | yes | built and tried on the speaker (section 4): `jukelet_core::progress` in the collection `progress`, written every 30 s of position, as `config-schema.md`, section 10, "Progress as built" says; `household.finished-rule`; `start-ms` in contract 0.4, which the simulated output and the node's own output honour in tests (a file is moved there, a stream starts from the beginning and says so) and the Sonos plugin with `Seek` against a simulated speaker. On a Sonos speaker a recording asked from 40 s started there (section 4) |
| D3 | The queue and next and previous (F-ACT-3; added by the owner on 2026-12-01): a session's queue made from a container (an album's tracks, a folder's files, a series' entries), what follows decided by `core.next`; the actions `next` and `previous` for placements and template slots, where `previous` restarts the item after its first seconds, as players do. The gap between items on Sonos is measured for D24 | yes | built and measured on the speaker (section 4): the queue is made from the entries of a container's list (C3) in the order it shows, `core.next` with `container`, `none`, `shuffle` and `series` (as `container` until D4), the actions `playback.next` and `playback.previous`, as `config-schema.md`, section 10, says. A queue is made only from an entry pressed in a list; an album placed on a library screen and played as a whole (`core.on-enter: play`) is one item to the core. On Sonos the next item was said to play about half a second after the last one was said to end (section 4) |
| D4 | Series (F-PRG-2, F-PRG-3, F-PRG-8): the section `series` with a recipe (a folder, a podcast feed, a container) and an ordering (track number, title pattern, release date), corrections on top of the generated list, refresh; the position derived from progress; modes *resume* and *next* (*unlock* is 0.3); the "continue series" tile with the badge "12/70"; the API's commands to mark an entry finished, step back and restart a series (F-PRG-5). S-01 passes except its limit criterion | no | |

### E. Gestures, action sequences and "oops" (ADR 0009; S-31)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| E1 | Gestures (F-ACT-7): short, long and double press from `key_down` and `key_up`, with the timings of D27; actions per gesture on placements and template slots, and `core.gesture.long-press` as a behaviour; `long-press` and `double-press` in the API's `surface.press` and on the WebUI's virtual surface. Press feedback stays within its budget, measured by the existing benchmark | yes | |
| E2 | Action sequences (F-ACT-15): a list of steps wherever an action is accepted, checked when the configuration is applied (known actions, at most 16 steps), refused as a whole before any step runs, a ceiling clamps and the sequence goes on, one origin for all steps; the step `tile.default`; the action `volume.set`. Named scenes are 0.3 (F-ACT-5) | no | |
| E3 | "Oops" (F-ACT-3): the state before every play and every sequence (item, position, volume) kept for a set time; the action `oops` restores it. S-31 passes except its limit and card criteria; its ceiling criterion is met with the profile's `volume.max` of 0.1 and passes in full once rules hold the ceiling (0.3) | no | |

### F. Card readers (F-CS-5)

Not in 0.2: taken out by the owner on 2026-12-01, because the project has no card reader; by 1.0 if one arrives,
otherwise after 1.0 (`roadmap.md`, the re-tagging table). With them wait S-02, the card criteria of S-09 and S-31,
the profile card ("it's me", F-PRF-11) and decisions D28 to D30. What 0.2 builds is ready for them: a card's action is
an action or a sequence of E2, and "it's me" is `profile.switch` of A2.

### G. Favourites, collections and podcasts

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| G1 | Favourites per profile (F-ACT-14): the action `favourite.toggle`, kept as listener state, a badge on the tile; writing back to the source account waits for a source that has favourites (0.4) | no | |
| G2 | Static and smart collections without history (F-COL-1): a static list; smart ones from the latest children of a container, random files of a folder, and a profile's favourites. A collection is a placement and plays as a queue. "Recently played" and "most played" need history (0.5) | no | |
| G3 | The RSS podcast source (F-SRC-8): `plugins/podcasts`, feeds in the configuration, episodes newest first with their release dates, the enclosure as the playable form, fetched with the node's HTTPS client (ADR 0031) and read again at an interval; the XML parser of D33; the source suite | no | yes: `plugins/podcasts`, the items `feed/<key>` and `episode/<key>/<guid>` (the address of the file without a guid), newest first by `pubDate` of RFC 822 or ISO 8601, the day as the second line, `itunes:duration`, the episode's picture or the feed's, the enclosure as an HTTP stream that is not live with its encoding by type or by the end of its address; feeds read on threads of the source's own with the node's HTTPS client and read again after `every` (`1h` without it, at least `5m`), what was read kept when a later read fails and the reason shown as the feed's second line, a feed never read asked again after a failure only after five minutes; feeds in the encoding their XML declaration names, a stray byte becoming U+FFFD; feeds fetched and parsed on the source's threads, within 60 s and 16 MiB (`jukelet_host::http::fetch_feed`; chosen, not measured on real feeds or a small board), the newest 1000 episodes kept; pages continued after the guid of the last episode given, or after its release moment when it left the feed; the codec of an MPEG-4 file left out, as local files do; a document type is refused. D33: `roxmltree` 0.21.2, MIT OR Apache-2.0, pure Rust, needing only `memchr`, checked on 2026-12-01 with `cargo info` against `quick-xml` 0.42.0 (MIT only) and `feed-rs` 3.1.0 (MIT only, larger); `cargo deny check` passes. Not verified: a real feed played on a speaker |

### H. Closing the milestone

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| H1 | The scenarios as tests in demo mode: S-01, S-09, S-18 and S-31 without their criteria of 0.3 and of the card readers, each test named after its scenario | no | |
| H2 | The run by hand on the project's devices (the XL and the Sonos speaker): a series resumed at its position, next and previous, a long and a double press, a sequence with its volume before the first sound, the PIN screen; recorded in section 4 | yes | |
| H3 | The documents: the roadmap and `docs/README.md` (identifiers, open work), section 10 of `config-schema.md` with what is read, `plugin-api.md` with contract 0.4, the statuses of the ADRs | no | |

## 4. Runs on the project's devices

A row marked "yes" under Hardware records here what was run, on which device, on which date, and what was heard or
seen.

- **D2, a request that starts later on, 2026-12-02.** A Sonos SYMFONISK Bookshelf, firmware as it was that day, at
  3 % volume with the owner's leave; the test `a_real_speaker_starts_a_request_later_on` of
  `plugins/sonos/tests/speaker.rs`. The recording was a three-minute MP3 served over plain HTTP from the Mac by a server
  that answers ranges. Asked from 40 s, the speaker reported Transitioning and then Playing. The first position the
  plugin reported was 40 s of 180 s, and the positions went on a second at a time to 50 s. No position before the start
  was reported. The speaker asked the server for the file from byte 753664, so it moved within the file rather than
  playing it from its beginning. It was stopped at 51 s, and its volume was put back to 25, where it was.
  Not tried on the speaker: a recording from a server without ranges, and the node end to end, a story pressed again
  after a restart (that path is covered by `crates/jukelet-host/tests/progress.rs` with the simulated output).
- **D3, the gap between two items of a queue, 2026-12-02.** The same speaker at 3 % volume, the test
  `a_real_speaker_plays_one_recording_after_another` of `plugins/sonos/tests/speaker.rs`: two eight-second MP3
  recordings over plain HTTP from the Mac, the second handed to the plugin as soon as it reported the first stopped,
  as the core's queue does (D24), three times. The plugin reported the end of the first 0 to 260 ms after its length,
  and the second playing 440 to 530 ms after that: from the first's end to the second's start, 490, 550 and 790 ms.
  These are the times at which the plugin's polls saw the changes, not what was heard; no gap was measured by ear or
  with a microphone. The core's own step between the two reports adds no wait. The speaker was left stopped at its
  volume of 25.
