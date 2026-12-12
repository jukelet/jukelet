# Jukelet – Plan of milestone 0.4

> Working plan, written 2026-12-01 and shortened on 2026-12-11. The scope and the exit criteria are those of
> [`roadmap.md`](roadmap.md), section 0.4; this document only orders the work. It is kept current: a pull request
> that finishes a row marks it in a few lines (what was built, what was not, what was not verified), and one that
> changes the order says why. How a row was built in detail (tests, reviews and their findings, every measurement)
> is in its pull request and in this file as it stood at `99702e31`, before it was shortened.

Milestone 0.4 is done in **stages**, as the earlier ones were ([`plan-0.3.md`](plan-0.3.md)). A stage is worked on
in one session of a coding agent, which starts from this document and from `AGENTS.md` and knows nothing else of
earlier sessions: whatever a later stage needs is written here or in the documents this one points to.

0.4 is the milestone after which the reference household runs on Jukelet and the PoC is switched off. Two of its
criteria are not code: the household's use with the PoC switched off, and runs by hand against a real account.

## 1. Where 0.4 started

Read from `main` at `ecce4d5` on 2026-12-04 (contract 0.8). 0.2 was closed; of 0.3 the rows B5 (modes), D4 (what is
said), G2 and the rest of G1, G3 and G4 were not done, and 0.4 started beside them.

- **From 0.2**: profiles, stations and the PIN; the behaviour cascade, rungs 1 to 9; one owned session per output,
  progress per profile and item, the queue in the core, series; gestures, action sequences, "oops". Favourites are a
  profile's listener state; nothing wrote one back to a source. `core.next` had `none`, `container`, `series` and
  `shuffle`; `artist` and `group` waited for a source with artists (D32).
- **From 0.3**: rules and restrictions in the command gate, triggers, timers, counters, scenes, HTTP actions and
  webhooks, rule templates; the time and connectivity services; the persistent cache (an entry lives 30 days after
  its last use, D43, D117); announcements and speech; the tree provider port (ADR 0032: a search is within one node;
  a provider that cannot search answers `not-supported` and the core filters at most 500 child nodes and 500
  entries); exploration governed by rules. Not yet: modes and rung 10 (B5 of 0.3); of D4 of 0.3 only the spoken
  refusals (#185), not "what's this?" and "what's this song?".
- **Missing then**, and built by the rows below: source accounts and "authorisation needed" (B1, B2); the policy
  flags beyond `no-overlap` and a cache lifetime (C1); a count of a service's requests and a wait on `rate-limited`
  (D172); a source that signs in; an output driven through a service's API (D3); foreign sessions (D4); the item
  menu and pinning (E2); a tool that reads the PoC's configuration (F1).
- **Open from 0.1**: D3 of `plan-0.1.md`, the right to open a Stream Deck on Linux. The plugin uses hidapi's `hidraw`
  backend, built by CI and never run on Linux; the repository has no udev rule. On 2026-12-01 the household's deck
  was attached to a Linux machine on which the node has no right to the `hidraw` devices. F3 starts from there.
- **What is known of Spotify** is in `open-questions.md`, section 1.1, and `risks.md`, R-01 to R-05 and R-15, read
  again by row A1 on 2026-12-04.

The hardware pipeline is 0.5 (owner, 2026-12-01): 0.4 shows its hardware criteria once by hand, recorded in
section 4. No test in CI reaches Spotify; CI runs the scenarios against the simulated source.

## 2. Decisions

Only the owner decides these. A stage that depends on an open decision stops at it and asks. A decision number names one
decision in the whole project: a new one takes the number after the highest in all of `docs/plan-*.md` (the highest in
this plan is D359, but for D438, taken after the highest of `plan-0.6.md`; D340 to D347 are row B4's, D348 to D353
row B5's, and D354 to D359 row B6's; D320 to D329 belong to `plan-documentation.md`; D253 to D315 are those
of `plan-0.5.md` and `plan-0.6.md`, and `plan-0.5.md` takes its numbers from D317 on, skipping these ranges; D198 to
D203 are `plan-browser-demo.md`'s). D85 to D94 were numbered D47 to D56 until 2026-12-03.

Every decision below was taken as recommended unless its State says otherwise, so the Decision column gives what
holds. "Built first" means it was built before the owner decided and confirmed as built.

### Open, or put to the owner and not decided

- **D168**: whether the project's own builds carry the Spotify plugin, decided at the first release; no release is
  made before that.
- **D438**: whether Spotify's items may stand beside other sources' in a queue or a collection (policy III.5).
- **D228**: asked again after F4: a switch of the log's level while the node runs, or the last minutes of detailed
  lines kept in memory and written on demand.
- **D172**: a revision of the WIT in which a `get` says whom it is for, so that a lookup the node makes for a press
  (an artist's albums) does not wait with the descriptions.
- **D230**: (1) a virtual surface of the configuration counts as in sight whether or not a browser shows it; (2) a
  cover that changed at the same address is taken from the cache for up to 30 days rather than fetched at a start;
  (3) whether descriptions' share of the plugin's requests (15 of 30 a window) may grow now that only what is in
  sight is described; (4) showing a long list from its first screen while the rest is asked for (section 4).
- **D231**: whether a service's wait gets a refusal of its own rather than "offline"; whether a press on an item its
  source said it does not have asks again, as built, or honours the time the node asks again (`ask_after`).
- **D232**: after a restart a press does not pass a kept wait either, as built.
- **D233**: the budgets of NF-PERF-2, from the figures of section 4.
- **D3** (a): whether the commands' reserve is counted in plays rather than requests, and whether watching keeps one
  or two requests for the read at an item's expected end; (b) that an accepted command may take a window over 30,
  to 38 and beyond (section 4, "D176 and D3").
- **D4**: the choices made while building (row D4's notes).
- **E1**: what a press on an artist does. The owner, 2026-12-11: as the configuration says, it plays without
  leaving the screen, plays and shows the artist's list, or only shows it, and an album likewise; the list may hold
  albums, top tracks and a search in the combination the configuration names. Built: `core.on-enter`, `core.sort`
  and `core.next` apply to the type `artist`, and `core.on-enter` takes `play-and-list`. Open: the sections of an
  artist's list (P7, P18); a new app does not get an artist's top tracks (A1).
  Tried on the household's node on 2026-12-12 (a virtual surface, the Spotify source, a node started minutes
  before): a press on an artist with hundreds of releases was refused after 30 s. Opening the screen of 29 artists
  had taken about 20 of the plugin's 30 requests of a window to describe them, and the press needed the artist, its
  albums and the tracks of 10 albums before the first sound. Since then a press asks for its albums only until they
  hold ten tracks, and the others follow while it plays. Not tried again on the node yet.
  Measured the same night with the household's app, signed in apart from the node, from one machine: windows of
  30 s with 30, 35 and so on to 90 requests (an artist, its albums, an album's tracks and a search in turn, sent one
  after another, which took 7 to 20 s), then 90 four more times, about 1150 requests in 9 minutes. Every answer was
  200: the service's limit for this app was 90 a window or more that night, and where it is was not found. The
  quota of the developer account, which is counted apart, was not looked at. The owner chose 60 for D176, a third
  under what passed, as the limit may move and a 429 silences every room.
- **ADR 0038** (D224) is proposed, for the owner to accept.
- **ADR 0039** (D241) is proposed, for the owner to accept.
- **D242**: the hosts the relay page returns a browser to: an IP address of a loopback, private or link-local range,
  or a name that public DNS does not give out (one label, `.local`, `.lan`, `.home`, `.home.arpa`, `.internal`,
  `.localhost`); anything else gets the view to copy from.
- **D94**: the owner's marks in section 5 are not made yet.
- **D348 to D353**: sessions, anti-forgery, throttling, listening on the local network, the caller of a request and
  the permission of each operation (row B5), built as recommended and not confirmed.
- **D354 to D359**: the sign-in's state, how the WebUI begins and completes a sign-in, the code alone, Spotify's
  redirect address, the WebUI's views and the made-up service of the demo (row B6), built as recommended and not
  confirmed.

### All decisions

| No. | Question | Decision | Needed by | State |
|---|---|---|---|---|
| D85 | The Spotify app and accounts the project develops and tests against | Not as recommended (a new development-mode app): the PoC's own app and the owner's Premium account, whose credentials are on the household's machine. That app predates 2026-02-11, so the plugin is built to what a new app gets (A1, D171), not to what it answers. There is no second listed account, which S-21 by hand (G2) needs. No credential, account name or address goes into the repository | A2, G2 | owner, 2026-12-04 |
| D86 | Where the relay page of the sign-in is served (Q-03) | A static page under a domain of the project the owner names, served from the repository's site; it hands the code to the node the listener names and keeps nothing. Until then the paste fallback alone | B3 | owner, 2026-12-04; where and from which repository changed by D240 and D241 (2026-12-11) |
| D87 | How a household registers its app, signs in and hears that a sign-in ran out, before the panel (0.5) | Through the CLI and the API: `jukelet accounts` walks through the registration, starts the sign-in and lists the notices; tokens are kept with the identity data (F-CFG-10) | B2 | owner, 2026-12-04; built; changed by D242 (2026-12-11): in the WebUI, the CLI for makers |
| D88 | How a Spotify item plays on Sonos: the speaker's own service over UPnP (path S) or Spotify Connect (path C) | Chosen from A2's record (section 4): on Sonos path S only, with the account the speaker holds (D2). The Web API refuses the speaker as a restricted device, so the Connect output (D3) is for devices the Web API controls, and a Connect session on a Sonos speaker is a foreign session (D4) | D2, D3 | owner, 2026-12-04 and 2026-12-05 |
| D89 | Spotify on the node's own output through the official headless client (Q-11, R-15) | A3 evaluates it and appends to R-15; an output plugin only if the owner moves it into [1.0]; not an exit criterion | A3 | owner, 2026-12-04; asked again with A3's result |
| D90 | How long Spotify's metadata and artwork stay in the persistent cache | The plugin states a lifetime with every item (`item.cache-for`, contract 0.11): 24 hours (owner, 2026-12-05); the cache honours it (D185) | C1 | built |
| D91 | Criteria of 0.4's scenarios that name what 0.4 does not have | S-19's notice and "sign in again" through the CLI and the API (D87). S-21's question on the WebUI and the protected session are 0.5: in 0.4 a second stream on a busy account is refused on the device with feedback, and the API says why. S-22's "can still be resumed by its owner" waits for suspended sessions (0.5). G3 rewords the roadmap so | G1 | owner, 2026-12-04 |
| D92 | Where the migration of the PoC's configuration lives (C-16) | A program in `tools/`, not released, that reads the PoC's `config.yaml` and writes documents of the `files` layer; its tests use a made-up configuration | F1 | owner, 2026-12-04; built |
| D93 | The node in the household: which machine, how it starts, how the household goes back to the PoC | The machine the deck is attached to (D3 of `plan-0.1.md` first); started at boot under an account of its own; the PoC left installed and stopped, with one written command to bring it back. Defects are issues with a label; "blocker" is the owner's word | F3, F4 | owner, 2026-12-04 |
| D94 | What of the PoC the household may lose at the switch | The owner marks each row of section 5 "before the switch", "later" or "never"; only the first kind holds up F4 | F4 | owner, 2026-12-04; marks not made |
| D165 | Whether F1 writes the PoC's Spotify items into the documents before a node has a Spotify source | Not by default: they wait in `migration-pending.yaml.txt`, and `--spotify write` writes them. The default was to turn to `write` once C2 was done; it is still `pending` | F1, F3 | owner, 2026-12-05; built first |
| D166 | How the configuration names a source's accounts and chooses one for a listener (F-SRC-10) | `sources.<source>.accounts: { <key>: { label } }` and `default-account`, required with several; the behaviour `core.account.<source>`, the default account unless set, for the household, an item type or an item, for everyone or a profile (rungs 2 to 5, 8, 9), not on screens or placements. A source of a pack has no accounts | B1 | owner, 2026-12-05; built first |
| D167 | How the host learns that an account needs a sign-in (F-SRC-9) | The host asks `source.accounts()` (contract 0.9) at its start, on a change of the configuration, every 15 s, and at its next tick after any call answered `authorisation-needed`; a source answers without asking its service. An item refused alone waits alone; a source that refuses several calls and answers none, with no account signed out, waits as a whole. So a paused session whose account is signed out goes on only once it is signed in again | B1 | owner, 2026-12-05; built first |
| D168 | Q-01 again: the policy's III.5 (no product integrated with another service's content), III.8 (block children) and the licence "on Approved Devices" (R-03) | Keep "comply by construction" and the plugin in the project's repository, linked into `jukeletd` through a cargo feature `spotify`, on by default, so that a build may leave it out; a node built without it refuses the source `spotify` and the output `spotify-connect` by name. Whether the project's own builds carry it is decided at the first release, and no release is made before that. The plugin's crate names the three clauses and points to R-03. III.5 for queues and collections is D438 | C1, G3 | owner, 2026-12-08; built (`a_build_without_spotify_says_so_of_its_plugins`; CI lints that build and runs its plugin tests) |
| D169 | Spotify's cover art on a tile, against "do not crop or adjust artwork" and the attribution and link back of the policy's II.4 | The flag `artwork-as-given` (contract 0.11): the picture is drawn whole, scaled, in the room the marks leave and never under them, clear of what a station's `shift` cuts; a pressed key shades around it. How small it may get is D206. Link back and attribution where there is a page (0.5) | C1 | owner, 2026-12-05; built but the link back and the attribution. Left: the cover moves while its item starts or fails, as the hourglass takes its corner |
| D170 | What a long press does on an item's tile in exploration | The item menu for a profile that may pin, "what's this?" first; other profiles as D191 says | E2 | owner, 2026-12-05; built |
| D171 | What the plugin does with what only an app made before 2026-02-11 gets (an artist's top tracks, the entries of playlists the account does not own) | Build to what a new app gets and never call the older endpoints; `core.next: artist` goes on with the artist's albums | C1, C2 | owner, 2026-12-05; built first |
| D172 | Who builds the host's wait on `rate-limited` and a count of the requests a plugin makes of its service | Built in the host before C1. An answer `rate-limited(n)` holds the source n seconds (at least one, at most a day): the host answers for it, its accounts are still asked, items show as known, and only the entries of a container pressed to play pass, until the source refuses such a call itself. `node.overview` and `jukelet status` give each source's `requests` and `wait-s`. A source answers `timeout` for its own ceilings and `rate-limited` only for its service's wait (owner, 2026-12-07). The wait outlives a restart (D232) | C1 | owner, 2026-12-05 and 2026-12-07; built. Put to the owner, not decided: a `get` that says whom it is for |
| D173 | The redirect address while there is no relay page (the service takes HTTPS, or HTTP to a loopback address) | `http://127.0.0.1:8721/jukelet` (`sign_in::REDIRECT`): nothing listens there; the listener pastes the address the browser kept | B2 | owner, 2026-12-05; built first |
| D174 | Which scopes a sign-in asks for, once | Playback state read and changed, playback position, library read and changed, follows read and changed, private and collaborative playlists read. Not e-mail, subscription or changing playlists | B2 | owner, 2026-12-05; built first |
| D175 | When a sign-in is said to end (the service says "6 months" and gives no date) | 180 days from the sign-in, said to end soon 21 days before; the tokens are used after that until the service refuses them | B2 | owner, 2026-12-05; built first |
| D176 | How many requests the plugin sends of its own accord (the service publishes no limit, only a window of 30 s) | Ceilings for one app over 30 s: 30 in all, exploration under 20, background (the descriptions the host asks for by itself) under 15, so that five stay for the lists presses open. Over a ceiling a request waits in the plugin, answered `timeout` (D172); the worker asks the most urgent first (marks, then lists and searches, then descriptions, up to 32 waiting). With a Connect output the classes join D3's in one order (section 4, "D176 and D3") | C1 | owner, 2026-12-05 and 2026-12-07; built. The numbers were a first guess, to be set from the household's use: set on 2026-12-12 to 60 in all, exploration under 40 and background under 35, by the owner after the measurement in "Open", E1 |
| D177 | Audiobooks: no kind in the contract, and the account's market is not known | An audiobook is described as an album and a chapter as a numbered track; the shelf "Audiobooks" only when the configuration says so | C1 | owner, 2026-12-05; built first |
| D178 | A playlist that holds a track many times, while the contract lists an item once | The plugin reads the entries before a page again when it forgot them (a request for every 50, `timeout` meanwhile), so a listing never repeats | C1 | owner, 2026-12-05; built first. A playlist edited between two pages may still list a track twice or miss one |
| D179 | What a source's row of the compatibility matrix is made from (F-OUT-5) | The forms of the items the node knows of the source; no declaration in the contract, so a source with no known item has `unknown`. A declaration (`source.offers()`) when the panel needs one (0.5) | D1 | owner, 2026-12-05; built first |
| D180 | Who may begin and finish a sign-in and read the account notices | Whoever reaches the API, which listens on loopback only until users exist; in 0.5 these operations ask for the administrator's role. Until then anyone on the machine can read the service's display name of a signed-in account | B2 | owner, 2026-12-05; built first |
| D181 | What becomes of kept tokens when their account or source leaves the configuration, or the app (`client-id`) changes | Kept and said: `account.notices` lists each kept sign-in that no account uses (`sign-in-kept-unused`) with the command that removes it; `account.sign-out` and `jukelet accounts sign-out` take such keys; nothing is removed by itself | end of 0.4 | owner, 2026-12-05; built. Limits: tokens kept before the app was recorded with them are taken for the current app until the first renewal fails; an entry under keys that another plugin's source now uses is neither used nor listed |
| D182 | Which account a call made for nobody in particular uses (the screens' items, a series, a picture) | The one the configuration gives the item for nobody (the default account, or `core.account.<source>` for the household or the item). While it is out, another signed-in account stands in for descriptions and pictures, not for a series; a stand-in that lacks the item does not make it unavailable | C1 | owner, 2026-12-05; built first |
| D183 | What of a source depends on the account of a call | What there is (roots, a container's list, the tree, whether an item can be read) does; what an item is (title, kind, forms, picture, policy) does not. So one description of an item in the core and the cache, and a tree's listings cached for each account | C1 | owner, 2026-12-05; built first (contract 0.11) |
| D184 | A press on a folder whose account, for the listener, is not signed in | Refused by the core as a play is, with the account; the source is not asked. A tree's node asks the source, which says it needs a sign-in. What the cache kept of an account's tree is forgotten at its sign-out and at a new sign-in | C1 | owner, 2026-12-05; built first |
| D185 | How the cache honours `cache-for` (D90) | A description is kept for its lifetime from when its source last said it, never beyond the cache's 30 days; zero is not written; a picture has its item's lifetime. What the running node holds in memory is not bounded by it. A kept thing dated after the node's clock counts as fresh, so a board without a clock keeps its screens (S-16, the owner's choice) | C1 | owner, 2026-12-05; built. Its minute's pass over every placed item was replaced by D230 |
| D186 | Which library screen an item is pinned to | "Pin" lists the active profile's screens (`profiles.<p>.screens`) and its `home`, `@pin-to/<item>`; a single candidate pins at once | E2 | owner, 2026-12-05; built |
| D187 | Which placement rule of F-SCR-4 a pin uses | `end` only: the screen's highest `order` plus 10, or 10 on an empty screen | E2 | owner, 2026-12-05; built |
| D188 | What says that a profile may pin | `profiles.<p>.exploration.pin-items`, `false` without it; the other keys of `exploration` are refused | E2 | owner, 2026-12-05; built |
| D189 | The item menu's form on a device | A dialogue screen of the core, `@menu/<item>`: "back", "what's this?" (❔) and "pin" (📌) | E2 | owner, 2026-12-05; built |
| D190 | What a pin writes to the managed layer (ADR 0005) | `screens.<screen>.placements.pinned-<item id>: { order, item: { source, path } }`, without label or icon; an item the screen already places is refused | E2 | owner, 2026-12-05; built |
| D191 | A long press in exploration for a profile that may not pin | What `core.gesture.long-press` says, as everywhere; corrects D170 | E2 | owner, 2026-12-05; built |
| D192 | How far "in exploration" reaches | The tiles of items on `@tree/…`, on `@found/…` and among a container's entries; not child nodes, a series' entries or library screens | E2 | owner, 2026-12-05; built |
| D193 | What follows a pin | Back to the list, and "pinned to <screen>" where the profile has a voice; no undo on the device (the override is dropped through `config.change`) | E2 | owner, 2026-12-05; built |
| D194 | The Spotify plugin broke D183: `playable` and forms by account, and a playlist opened only for its owner | Both said from the object alone; what an account may not do is the error of the call that tries it (a playlist's entries, a play) | C1 | owner, 2026-12-06; built. A track the service will not play for an account has no badge before the press (P17) |
| D195 | A Sonos speaker does not say whether its household added the Spotify service | (a) The Sonos output's setting `spotify: false` says no speaker has it; (b) a start refused or never begun is a failed start (`Event::StartFailed`) | D2 | owner, 2026-12-06; built. Not seen on the deck |
| D196 | How an output reports playback the host did not start (F-SES-8) | Contract 0.12: the host event `foreign-changed(device, option<foreign>)` with transport, metadata and position; `pause`, `resume` and `set-volume` act on it | D4 | owner, 2026-12-06; built |
| D197 | Play and pause while a foreign session is paused (D19 would play Jukelet's last item over it) | It goes on with the foreign session; Jukelet never starts a foreign session again after it took the speaker | D4 | owner, 2026-12-06; built |
| D204 | When a rule that would play an item flagged `no-alarm` at a set time is refused | When the configuration is applied, for a new or changed rule whose item's flag is known then, and again whenever a rule of the clock fires: `time`, `timer` and chains the clock began, scenes' steps included. A webhook at a fixed hour is no trigger of the clock | D6 | owner, 2026-12-07; built |
| D205 | Search, writing a favourite to the account, `core.next: artist` and `group` | Search and the write are new calls of the contract (0.13), the write behind a permission; `artist` goes on with the artist's albums; `group` does what the PoC does | C2 | owner, 2026-12-07; built |
| D206 | How small a picture shown as given may get (D169) | Its longer side at least a third of the key's shown side, rounded down: below that the label goes to one line, then away unless the item is `metadata-required`; the marks never give way | D169 | owner, 2026-12-07; built. Left: a wide picture may be lower than a third; a crowded key may show a larger picture than an uncrowded one |
| D207 | Whether the API and the WebUI show what someone else plays | A field of its own beside `playback.now-playing`, built only after D4's run on the reference speaker | D4 | owner, 2026-12-07; not built |
| D208 | Which account a Sonos output plays Spotify with, and when a start is refused for another stream of the same account (F-OUT-6, S-21) | The configuration says which account a Sonos output plays with, one for the household by default; the core refuses a Spotify start on an output while a session of its own plays Spotify on another output with the same account. Only Jukelet's sessions are known, and that a second start stops the first is assumed; S-21 is reworded to match | D5 | owner, 2026-12-07; built (D243 to D245) |
| D209 | How the Connect output names a device | By its name as a word, as a Sonos speaker by its room (ADR 0029), its identifier looked up before each command; the devices the signed-in accounts see, read every 60 s and at a play on an unknown device; a name two accounts see is one device, a name one account sees twice is numbered | D3 | owner, 2026-12-07; built |
| D210 | Which account plays on a Connect device | Contract 0.14: a play request has `account: option<account-id>`, the account the profile hears the item with; Sonos ignores it (D88); a play for an account that does not see the device is refused | D3 | owner, 2026-12-07; built |
| D211 | The account's repeat and shuffle on a Connect device | Switched off only when a read shows them on, and not put back | D3 | owner, 2026-12-07; built |
| D212 | Announcements on a Connect device | None in 0.4: an announcement on such a station is refused | D3 | owner, 2026-12-07; built |
| D213 | How often the Connect output reads the player | For each account: every 5 s while a request plays (less often with several accounts playing, so that all fit in 10 a window), once at the expected end plus 1 s, every 30 s while paused or watching someone else, never otherwise; the position counted on between reads. The reads are the urgency `watching` (section 4) | D3 | owner, 2026-12-07; built |
| D214 | What the service's autoplay starts after the host's item | What begins within about 3 s of the end is the request's tail: paused if the core hands nothing next, not reported as someone else's | D3 | owner, 2026-12-07; built |
| D215 | A restricted device that has an identifier | Listed with no accepted forms, so its tiles say `unavailable` before a press; logged once | D3 | owner, 2026-12-07; built |
| D216 | Whether a rule of `inactivity` is a rule of the clock for `no-alarm` | No: it answers silence, and plays such an item | D6 | owner, 2026-12-07; built |
| D217 | A node that starts with a rule of the clock over a `no-alarm` item | It starts, says so in its log, and refuses the rule when it fires | D6 | owner, 2026-12-07; built |
| D218 | C2's choices (1) to (9) | All as built: the permission `sources.<key>.permissions: [favourites]`; the wish `core.favourite.to-account`; a mark asked as playback, at most five of an account in 30 s; no episodes in a search; `artist` bounded to the first 10 albums; the artist among the ancestors of albums and tracks; `search` called by E3 (D219); a profile without an account of its own marks at `default-account`; an un-mark also removes a like made in the service's app | C2 | owner, 2026-12-07; built |
| D219 | Who calls a source's `search` | An API query for the WebUI and MCP (row E3); the device's letter search (E1) does not use the catalogue | C2, E3 | owner, 2026-12-07; E3 built 2026-12-11 (`source.search`) |
| D220 | The account of a request that names none (a source without accounts, an announcement's clip) | The source's default account if it lists the device unrestricted; otherwise `not-playable`; never another account | D3 | the coordinator's choice of 2026-12-07, put to the owner, who did not object; built |
| D221 | Whether F1 writes an output `spotify-connect` for the PoC's Connect device | A commented block beside the output `sonos`, with the device's name (`--spotify-device`) and the `source` key, for the household to confirm | D3 | owner, 2026-12-07; built |
| D222 | How long the plugin remembers what the service said | A page and the items it lists 15 minutes; a description an hour (`DESCRIBED`) | C1 | owner, 2026-12-07; built; its spread over a second hour went with D230 |
| D223 | Whether a node that starts asks again for what its cache holds | Trust the cache for the first half of a lifetime | C1 | owner, 2026-12-07; **replaced by D230** |
| D224 | What a key shows while the list a press asked for has not come | The busy mark (ADR 0038), from when the list is known not to be there at once until it opens or the press is refused (`Input::ListAwaited`) | C1 | owner, 2026-12-07; built. ADR 0038 is proposed |
| D225 | Several items in one request, where an older app still may | No, for the reason of D171 | C1 | owner, 2026-12-07 |
| D226 | Whether the node speaks when a press cannot be served for a wait or the count | No: the key is marked refused and the log says why | C1 | owner, 2026-12-07; built |
| D227 | How the log's lines carry their time (NF-OBS-2) | Every line starts with the whole local time to the millisecond, with its date and its offset (RFC 3339, `2026-12-08T14:03:07.412+01:00`); none under systemd's journal (`JOURNAL_STREAM`), which keeps its own (`journalctl -o short-iso-precise` shows it with the date); `--log-time on` or `off`. A Sonos or Spotify Connect line still says the time of day at which what it tells of happened, under the line's own stamp, whose date is that time's or, for what happened just before midnight, the day after | F5 | owner, 2026-12-08: the date and the time on every line; built (`log::stamp` of `jukeletd`). Built first: the time of day on every line, the whole time only on the first, the first of a day, after the offset changed and when the clock went back |
| D228 | What the log says at which level (NF-OBS-2) | Always: each press's chain, a step a line, and a position that starts, goes back or jumps. With `--detailed-log`, set at the start only: keys down and up, every position, the media listener's requests, each Sonos or Connect command with its answer, each change polling sees. While the household's use of F4 is watched the node of F3 runs with `--detailed-log` throughout, since a defect seen once cannot be logged after it was seen | F5 | owner, 2026-12-08; built first. The detailed level writes about 3600 lines an hour for an output that plays; at an estimated 100 to 150 bytes a line (not measured) a few hours of playing a day come to about 2 MB, which the journal keeps and rotates |
| D229 | Whether the log names titles, labels, artists and file paths (NF-PRIV-1) | Names them by default; a private profile, when built, leaves them out of its presses. Addresses are shown without what grants access, a PIN's keys never | when private profiles are built | owner, 2026-12-08; built first |
| D230 | Which items the node asks its sources to describe by itself. On 2026-12-08 the service answered 429 with a wait of 18 354 s, likely after a night of describing about a hundred placed items every 15 minutes | The owner: "Spotify is asked only about the items we look at on a given screen". Only the items on the pages surfaces show (a deck, or a virtual surface of the configuration), the item a rule plays and the next of what plays. A known item (this run, or the cache within its source's lifetime) is drawn at once and asked again only after that lifetime, a day for Spotify; a source without a lifetime is asked every minute while in sight (D20). The node looks again only when what is in sight or to be played changes, or a lifetime or wait ends. A group's next items are queued undescribed, and the core asks for an entry before it plays it (`Effect::DescribeNext`). Kept pictures come from the cache. The matrix and the API know only items that have been in sight. Replaces D185's minute's pass, D223, and D222's spread | C1 | owner, 2026-12-08; built. Put to the owner, not decided: see the list above |
| D231 | A press on an item the node has not described, which D230 makes possible | The core asks the host (`Effect::DescribeItem`) and goes on with `Input::ItemDescribed`; the host asks as for a press, past a wait of the service no longer than 10 s; the key is busy up to 10 s; a refusal gives the source's reason (offline, sign in with the account, not known) | C1 | built 2026-12-08 for D230. Put to the owner, not decided: see the list above |
| D232 | Whether a wait the service asked for outlives a restart | Kept in `state.db` (`service-waits`) by the machine's clock, cut to a day; a node that starts within it asks that source nothing, a press neither, and logs until when | C1 | owner, 2026-12-08; built. A board without a real-time clock that starts before its clock is set holds the source up to a day |
| D233 | How large a household's catalogue may grow (the owner: "even hundreds of thousands of items") | NF-PERF-2 `[arch]`: what using the jukebox costs does not grow with the catalogue, up to at least several hundred thousand items. The description path costs what is in sight only (`Node::placed_at`, an index of the configuration's items); what else grows is in section 4 | NF-PERF-2 | requirement added 2026-12-08; **its budgets put to the owner** |
| D234 | Where a play starts in an item its listener left midway (the owner, 2026-12-10: resuming from the last moment everywhere is unintuitive; by default only after a pause, elsewhere configured per container) | F-PRG-10: only what is paused goes on from where it is (play and pause; the paused or playing item pressed again by its owner; an item the output let go of while paused, short of its end). Any other play starts from the beginning unless `core.resume` (`false` by default) is `true` for it, set as `core.next` is (a container's type, a profile, a screen, a container's placement, a container, the type `series`); the press decides it for the queue it starts; an entry reads its container, then the nearest enclosing container with a value. "Continue series" keeps `core.series.mode`. Progress is kept as before | row D2 of 0.2 | owner, 2026-12-10; built |
| D235 | For whom and under which rules a search of a source's catalogue (E3) is made | The query names a station (the node's first without it) and a profile that can be chosen there (the station's active one without it), as `rules.explain` does; the rules and the station's active mode bind it as a press there. The account is `core.account.<source>` for that profile and mode, values set only for an item or a type not counting | E3 | owner, 2026-12-11; built |
| D236 | When `explore: deny` refuses a search | When a rule that binds the profile there selects any node of the source's own tree, one branch included, since a search finds what every branch holds (`restriction`, `explore-denied`). A tree of the configuration over the source's nodes is another tree and does not refuse it | E3 | owner, 2026-12-11; built |
| D237 | What a search does with an item a rule keeps from the profile | Found and marked with the rule and its badge (`denied-by`, `badge`), as its key is on a device: `play: deny` by the item, its type, its ancestors or what the node listed them through, and `unlock` of a series (S-28) | E3 | owner, 2026-12-11; built |
| D238 | A slow service and the request budget for a search | A page counts in the source's `requests-per-second` (D118) as a page of a tree; a source's `timeout` and an empty budget are `pending`, and the client sends the same query again, as for `account.sign-in.finish`; a service's wait (D172) is `unavailable`, `rate-limited`, with its seconds | E3 | owner, 2026-12-11; built |
| D239 | Whether what a search finds becomes known to the node | No (D230, NF-PERF-2): a found item is placed by `config.change` with its `source` and `path`; `favourite.set` and `rules.explain` refuse it (`unknown-item`, `no-such-item`) until a surface shows it | E3 | owner, 2026-12-11; built |
| D240 | Where the relay page is served (D86) | `https://auth.jukelet.org/callback`, exactly there and without a redirect; a household registers this address with its app at the service | B3 | owner, 2026-12-11; `jukelet.org/oauth/callback` first, then a name of its own |
| D241 | Where the relay page's source lives | A public repository of its own, `jukelet/auth.jukelet.org` (MIT OR Apache-2.0), deployed to Cloudflare from there; ADR 0039 (proposed) changes the row of ADR 0019 that put it in the website's repository | B3 | owner, 2026-12-11: "the project should be open source too" |
| D242 | How a household signs in without a terminal (the owner: "I do not want sign-in over SSH; most users do not know what SSH is") | In the WebUI. The node begins the sign-in with the origin the browser reached the WebUI at in `state`; the relay page sends the browser back to the WebUI's page that finishes it, and to no address outside a local network; the WebUI finishes the sign-in. A `state` without an address gets the view that shows the whole address to copy, which `jukelet accounts` keeps for makers. Registering the household's app moves to the WebUI too. Changes D87 | B3, B6 | owner, 2026-12-11 |
| D243 | How the core knows which account a device streams with (D208) | Contract 0.15: `accepted-forms.own-accounts` lists the services a device plays with an account it holds (the Sonos plugin `spotify`, the Spotify Connect output none). Such a device streams with `outputs.<output>.accounts.<source>`, for every device of the output, else the source's household account (`core.account.<source>`, else `default-account`); any other with the account its request names. Kept out of the plugin instance, so that a change does not make the plugin again | D5 | owner, 2026-12-11, as recommended; built |
| D244 | Which sessions hold an account, and where the check runs | A session of Jukelet's that is starting, playing or interrupted by an announcement, and that it was not asked to stop, holds the account it streams with from the service; a paused one does not, and going on with it is checked again. A stream of the same source fetched over HTTP holds none. Checked after the sign-in at every start: a press, play and pause, a rule's play, a queue that goes on (which ends there). `account-busy` names the source, the account and the other output, not its owner (F-SES-6). A stage of ADR 0014, as D91 reads S-21: a refusal where ADR 0014 has a takeover subject to protection, which comes with protected sessions in 0.5; no new ADR | D5 | owner, 2026-12-11, as recommended; built |
| D245 | What a client is told of a refused press (row D1 left "the reason on the key") | `surface.screen` gives the refused key `refused`: `because` in the rule log's words (`account-busy` added there), with `source`, `account`, `rule` or `output`, while the mark stays; said of a refused play only. The device shows the mark alone and says nothing aloud | D1, D5 | owner, 2026-12-11, as recommended; built |
| D246 | Whether the WebUI serves the local network before 0.5 | Yes: users, roles, sessions and the setup code of ADR 0023 move from 0.5 to 0.4 (the owner: "the full scope now"), so that D242's sign-in works from a phone. Recommended: API tokens, confirmations outside a conversation (F-MCP-7), surface credentials, the first-run wizard (F-WEB-3) and the admin panel stay in 0.5 | B4, B5 | owner, 2026-12-11; the part that stays in 0.5 confirmed on 2026-12-11 (B4 to B6 go on, as split in the rows) |
| D247 | How a node is installed on Linux | A system account `jukelet` in `plugdev` and `audio`; the programs in `/usr/local/bin`; the configuration in `/etc/jukelet`, the household's, which the account only reads (ADR 0005); the state in `/var/lib/jukelet`, 0700 (ADR 0028); the media in `/srv/jukelet/media`; `packaging/linux/jukelet.service`, which starts the node at boot and after an error; the log in the journal, kept on the card (`docs/install.md`) | F3 | owner, 2026-12-11; built |
| D248 | How the programs for such a machine are built | `packaging/linux/build.sh`: a container of Debian 12, aarch64 and x86_64, the toolchain of `rust-toolchain.toml`; no build in CI before 0.8, whose minutes are paid | F3 | owner, 2026-12-11; built |
| D249 | The address speakers fetch files by, with `--media 0.0.0.0:<port>` | Found each time a file is handed out, so that a node starts without a network and follows a new address; with none, the file is refused and the log says why | F3 | owner, 2026-12-11; built |
| D250 | The way back to the PoC | The PoC stays installed on its machine, stopped and without its autostart; going back is the node disabled, the deck's cable moved and the PoC started (section 4, F3) | F3, F4 | owner, 2026-12-11; written, not tried |
| D251 | When F4 starts, and how long it runs | On the day the node first runs as a service, 2026-12-11, not with its days by hand since 2026-12-09; it runs until it is done, for no fixed time (the owner, 2026-12-11) | F4 | owner, 2026-12-11 |
| D252 | Whether the Raspberry Pi 4 is measured in 0.4 | Once, in F3: the node at rest, a start at boot, the press benchmark and NF-PERF-2's catalogue (section 4); the nightly measurement stays in 0.5 | F3 | owner, 2026-12-11; measured |
| D340 | Where users are kept | In the identity data (`identity.json`, F-CFG-10, D255), a map `users` by name, read at each call; not in the configuration, which the program never rewrites (ADR 0005) | B4 | owner, 2026-12-11; built |
| D341 | What a user is | A name of 1 to 32 lower-case ASCII letters, digits and hyphens, starting with a letter, which never changes and is what the audit trail records; a role (administrator, member or guest, ADR 0036); the password's hash; an acting profile, if any; own and permitted profiles | B4 | owner, 2026-12-11; built |
| D342 | How passwords are kept | Argon2id in a PHC string with the library's default parameters; 8 to 128 characters of any kind, with no rules of composition; checked in constant time, and an unknown name costs one check too; never logged or returned, and hidden from debug output | B4 | owner, 2026-12-11; built |
| D343 | The setup code | Made in memory when a node starts with no user: 8 characters of Crockford's base32, shown `XXXX-XXXX`; entered without regard to case, spaces and the hyphen, with I and L read as 1 and O as 0; compared in constant time. After 5 wrong entries a new code is made and said again. None is made while the node has a user; a node whose users are all taken away while it runs makes a new one | B4 | owner, 2026-12-11; built; "until a node starts with no user" became "while the node has a user" in the review of the pull request (2026-12-11), as users are read at each call |
| D344 | Where the setup code is shown | The log and the console (standard output) at a start and whenever a new code is made: "No one is set up yet. Open Jukelet's web page and enter the setup code 7KQM-2XRB." The control surfaces show it only when the setup page asks (`setup.show-code`), for 2 minutes or until a key is pressed, then what they showed before | B4 | owner, 2026-12-11; built |
| D345 | The last administrator | Removing it or changing its role is refused (`last-administrator`) | B4 | owner, 2026-12-11; built |
| D346 | The API of users | `setup.status`, `setup.show-code`, `setup.finish`, `user.list`, `user.create`, `user.remove`, `user.set-role`, `user.set-password`; who may call which comes with B5 | B4, B5 | owner, 2026-12-11; built, without the checks of B5 |
| D347 | A lost password | Replaced only on the device, over SSH, with `jukeletd user password <name>`, the administrator's too; no way in the WebUI or the API to replace a forgotten one in 0.4 | B4 | owner, 2026-12-11; built |
| D348 | Sessions | A random token of 32 bytes in the cookie `jukelet-session` (`HttpOnly`, `SameSite=Strict`, `Path=/`, `Secure` over HTTPS); kept in the identity data (`sessions`) as the SHA-256 of the token with its user and last use, written at most once a day; a session ends 30 days after its last use, at sign-out, when its user is taken away, and when the user's role or password changes, except the session in which a user changed its own password; at most 16 for a user, the one used longest ago ending first; `setup.finish` signs the new administrator in; a password is checked off the node's thread; a sign-in ends the session the browser held in the same change of the identity data that opens the new one | B5 | put to the owner 2026-12-11; built as recommended; the old session ended with the new one opened after the third review of #249 (2026-12-12) |
| D349 | Requests another site makes a browser send | A command of a session needs `Origin` naming the node itself (`http(s)://` and the `Host` it was asked under) and the session's anti-forgery token in the header `jukelet-anti-forgery`, made from the session's token (SHA-256 of a fixed label and the token) and answered by `session.sign-in` and `session.status`; a stream of a session needs the node's `Origin`; queries need the cookie only; any request whose `Origin` is another site is refused (`foreign-origin`). `session.sign-in` and `setup.finish` need the node's `Origin` only, also with a session's cookie: a page may sign in while it does not know the session another tab began | B5 | put to the owner 2026-12-11; built as recommended; sign-ins without the token after the third review of #249 (2026-12-12) |
| D350 | Guessing passwords and setup codes | Failed sign-ins are counted in memory: 5 are free, then the next try waits 1 s, twice as long after each further failure, up to 15 minutes, and a count is forgotten when its name or browser signs in, or an hour after its last failure. A browser that a user signed in on keeps a device cookie (OWASP's "device cookie": HTTP-only, same-site, for a year, only for `session.sign-in`), kept hashed with its users in `identity.json`, at most 16 browsers for each user, and dropped when the user is removed or its password changes. A try with that cookie for one of its users is counted for that browser alone, so that failures of others do not lock the user out where it signed in before; any other try is counted for the name and for the sender, by its whole address, also over IPv6, so that guesses at one name from many addresses stay bounded and a household behind one IPv6 network is not one sender. A name no user can have answers `sign-in-failed` at once and is counted for the sender only, so that names that are no user's take no room. One try of a count is checked at a time; another waits until it is, off the node's thread, for a minute at most and with at most 64 waiting, and is answered `too-many-attempts` (429 with `Retry-After`) unchecked and uncounted after that or when it must wait for its count. `setup.finish` is counted for its sender only, as its name is no user's yet. `session.*`, `setup.*` and `user.*` read a body of 4 KiB at most. The log names the sender of a failed sign-in, not the name tried | B5 | put to the owner 2026-12-11; built as recommended, then changed after the review of #249 (2026-12-12): the device cookie, whole addresses, real waiting, names no user can have, the limit of the body |
| D351 | Where the API listens, and whom it answers | `jukeletd run` listens on every interface of both families (`[::]`, or `0.0.0.0` where IPv6 is off) at 7878, or on `127.0.0.1` with `--loopback`; `jukeletd demo` stays on loopback. It answers senders on loopback, link-local or a network of one of the machine's interfaces (read again 10 s after the last reading, or 1 s after an unknown sender; where the system cannot list them, the private ranges), of an interface that is up and not point-to-point, as tunnels and VPNs are (WireGuard, Tailscale, `utun`), with a prefix of /8 or longer for IPv4 and /48 or longer for IPv6; the log names these networks when the API starts on the network; `Host` with the node's port (absent only for 80) and an address of a private, link-local or unique-local range or of the machine, or a local name as D242 lists them, or `localhost` or a loopback address at any port; no forwarding header (the list of ADR 0023 with `x-forwarded`, `forwarded-for`, `fastly-client-ip`, `x-original-forwarded-for`). A refusal is logged at most once a minute for each reason and sender | B5 | put to the owner 2026-12-11; built as recommended; tunnels, VPNs and wide prefixes left out after the second review of #249 (2026-12-12) |
| D352 | The caller of a request | A valid session's cookie makes the caller its user; without one, a sender on loopback that asks under `localhost` or an address of loopback, at any port (as through a tunnel to another port; the port protects nothing here), is the machine's own caller, who may do everything; one under another name, as a reverse proxy on the machine passes on, is nobody, also under the machine's own name, which on Debian and Raspberry Pi OS leads to 127.0.1.1 but which a proxy passing `Host $host` would pass on too (the CLI on the device uses `localhost` or `127.0.0.1`); unless the server has every caller sign in (`jukeletd demo --require-sign-in`); `session.sign-out` says whom the next request is taken for, as the server decides it; anyone else is nobody, who may call `session.*`, and `setup.*` while the node has no user, and is refused anything else (`not-signed-in`, 401). The pages are free; tiles, media on the API's port and the stream need a caller. Outputs fetch media from the media listener; with the API on every interface and no media listener, the node names its loopback address to outputs | B5 | put to the owner 2026-12-11; built as recommended; the name of the machine required after the second review of #249 (2026-12-12). nginx's default (`Host: $proxy_host`, the upstream's address, and no forwarding header) still cannot be told from a program of the machine: 0.4 supports no reverse proxy, as `install.md` says |
| D353 | Who may call each operation | Each operation names its permission in `jukelet-api` (`Operation::PERMISSION`), which the OpenAPI document shows (`x-permission`, the description, `security`) and the node checks for every call, through the server or not; refusals are `<grant>-needed` (403). Where ADR 0013 says nothing: what the devices show (`node.*`, `surface.screen`, `playback.now-playing`, `screen.users`, `station.profile`, `station.mode`, `behaviour.explain`, `source.search`) is open to every signed-in user, a guest too, as is the program's own schema of the configuration (`config.schema`), which names nothing of the household; what a profile did (`series.entries` with a profile, `rules.explain`) follows the permission to view its history; its favourites are read by whoever may mark them (`control-profile`: control playback and act as the profile, also the owner of a private profile); journals of every profile (`rules.log`, `station.blocked`) need it for every profile; modes need the override of restrictions; `series.refresh` edits screens; corrections of progress and counters need the editing of rules, for any profile; `config.change` is checked for each edit by its section, and `config.overrides` needs any permission to edit and shows the caller the overrides of the sections it may edit, none of a profile it may not be told of; a user changes its own password, giving the one it has (`current-password`), checked and counted as a sign-in of its name, so that a session alone, as a browser left signed in, cannot lock the user out; an administrator sets another's without it; `account.*` and `audit.log` need administration. The grants gain the editing of screens, of rules, and managing profiles (a member: those that are no user's private ones) | B5 | put to the owner 2026-12-11; built as recommended; the favourites, the overrides and the current password after the third review of #249 (2026-12-12) |
| D354 | Who makes a sign-in's state, and what it is | The host, since contract 0.18 (`begin-auth(account, state)`): a check of 16 random bytes in base64url, and for a sign-in begun on the WebUI a dot and the page's origin in base64url without padding, as the relay page takes it (ADR 0039). The plugin puts the state into the service's address as it is and takes no answer without it. The node keeps the begun sign-ins in memory, one for each account, for 10 minutes, and 10 more at most while the source asks its service about an answer; it finds the sign-in of an answer by comparing its state with every waiting one in constant time; the first answer it takes for a sign-in, by `account.sign-in.complete` or `account.sign-in.finish`, is the only one (`answered` for another) until the source finds it not to be the answer or cannot ask its service about it; a refusal, a sign-out, a new begin and a source that waits for nothing end it | B6 | put to the owner 2026-12-12; built as recommended; after the review of B6 (2026-12-12) the second 10 minutes, the first answer for `finish` as well, and an answer the service could not be asked about no longer counting |
| D355 | How the WebUI begins and completes a sign-in | `account.sign-in.begin` takes `origin`, which must be the request's own `Origin` (`origin-not-the-page`) and local by the relay page's rule (`origin-not-local`). The new `account.sign-in.complete` takes the `state` and either the `code` or the service's `error`, finds the sign-in by its state and answers its source, account, state and who signed in; administration, as `account.*`. `account.sign-in.finish` stays for `jukelet accounts` and for an address pasted into the WebUI: it needs a sign-in the node waits for, and takes the state and the code or the `error` out of the whole address, as `complete` is given them (`not-the-answer` without a state) | B6 | put to the owner 2026-12-12; built as recommended; `finish` reads the state since the review of B6 (2026-12-12) |
| D356 | Whether a code alone still finishes a sign-in | No: what is brought back is the redirected address, or its query, with the state; a code without its state could be any sign-in's (Spotify's `CodeAlone`) | B6 | put to the owner 2026-12-12; built as recommended |
| D357 | Spotify's redirect address | D240's, `https://auth.jukelet.org/callback`, in the plugin and in `jukelet accounts spotify-app`; the source's `redirect` names another, as D173's `http://127.0.0.1:8721/jukelet` for an app that has only that one. A renewal sends no redirect address, so the tokens kept stay good when the app's addresses change. The source says its address (contract 0.18's `redirect-address`), which `node.overview` names as `redirect` | B6 | put to the owner 2026-12-12; built as recommended; the address said since the review of B6 (2026-12-12) |
| D358 | What the WebUI shows of accounts and people | `/accounts/finish` is served as the WebUI's page, that path only, with `Referrer-Policy: no-referrer`. Views by the address's fragment: Accounts and People for an administrator, "Your password" for anyone else signed in. The Accounts view shows the steps of registering the app for a source of the plugin `spotify` (`node.overview` names each source's plugin): the address the source sends a sign-in back to, as `node.overview` names it, with a copy button, which selects it where the browser copies nothing, and the Client ID, given through `config.change` on a node that keeps changes. Where that address is not the relay page, or the page is open at an address the relay page does not count as local (`origin-not-local`), the sign-in is begun without an origin, the service's page opens in a tab of its own, and the person pastes the address the browser ended at into a field of the account, for `account.sign-in.finish`; the page cannot name the node's local address, which no API knows. A browser that is not signed in at `/accounts/finish` keeps the address and completes the sign-in once an administrator signs in; then the answer is taken out of the address. People: add with a role and a password typed twice, change a role, set a password, remove after a confirmation | B6 | put to the owner 2026-12-12; built as recommended; the source's own address and the pasted address since the review of B6 (2026-12-12) |
| D359 | How the sign-in is tested end to end | `jukeletd demo --made-up-service`: a Spotify source whose service the program answers in itself (the token endpoint and `/v1/me`); the browser test answers the service's sign-in page and stands in for the relay page; nothing reaches Spotify or `auth.jukelet.org` | B6 | put to the owner 2026-12-12; built as recommended |
| D438 | Whether the service's items may stand beside the items of other sources in a queue or a collection. Policy III.5 forbids a product "integrated with streams or content from another service" (D168); a jukebox shows the service's tiles beside radio, files and podcasts, and a queue or a collection may hold items of several sources | Recommended: a content-policy flag of the contract, `no-mix`, that the Spotify plugin sets on every item and the core honours as it honours `no-overlap` (ADR 0015): a queue or a collection does not hold an item flagged so beside items of another source, and a configuration that asks for it is refused with the reason. The owner says first whether the household's collections mix the service with other sources, since the flag would refuse them | G3 | **open**; put to the owner on 2026-12-08 |

## 3. Stages

A row is one pull request unless the work shows it must be split. "Hardware" says whether the work needs a real
device or a real account; such runs need the owner's permission (`AGENTS.md`).

Order: A first; B2 needs B1 and A1; B3 needs D240 to D242; B4 needs ADR 0023; B5 needs B4; B6 needs B3 and B5; C needs
B2; D1 needs C1; D2 and D3 need D1 and A2; D4 needs D2 or D3; D5 needs D4 and B1; D6 needs D2 or D3; E1 needs C2; E2
needs E1; F1 and F2 at any time; F3 needs D93; F4 needs everything the owner marks "before the switch" (D94); F5 comes
before the runs that look for F4's defects. G is last.

**State on 2026-12-12.** Done: A1, A2, B1 to B5, C1, C2, D1 to D4, D6, E1 to E3, F1, F2, F5. Partly: A3, B6 (all but
the first real sign-in), F3, G1. Not done: D5, F4, G2, G3.

### A. What is true today

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| A1 | Spotify's developer documents, policy and terms read again, with the date | no | yes (2026-12-04): `open-questions.md` 1.1 and `risks.md` R-01 to R-05 and R-15, each fact with its address and day |
| A2 | A check in `spikes/` on the reference speaker: a Spotify item through the speaker's own service and through Connect, the position, a takeover, a resume; decides D88 | yes | yes (2026-12-05): `spikes/spotify-on-sonos`, section 4. Path S measured; path C refused by the Web API |
| A3 | The official headless client evaluated (Q-11, R-15); decides D89 | yes | partly (2026-12-04): read from Spotify's pages and appended to R-15 |

- **A1** found, among what shaped the later rows: PKCE without a client secret; `GET /me` gives neither `product`
  nor `country`, so Premium and the app's list of users show only as a 403; no batch requests for a new app; the
  library is written through `/me/library` with URIs; an artist's top tracks are gone for a new app; search gives 10
  results a request up to an offset of 1000 and promises no match on the start of a word; two limits, the rate limit
  with `Retry-After` and the developer account's quota (`QUOTA_EXCEEDED`, of no published size); the policy's II.4
  asks for attribution, a link back and artwork not cropped (D169); the terms give no time for caching (D90). Not
  read: the older news posts, Soloist's command-line, features and licence pages, the branding guidelines.
- **A2** did not run pauses longer than a minute, nor a new development-mode app.
- **A3** remains: the owner makes a key in the dashboard and accepts its terms; the program is installed on a Linux
  machine and its local interface driven (R-15 lists what to try).

### B. Accounts and authorisation (F-SRC-9, F-SRC-10, F-USR-1, NF-SEC-1; S-19)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| B1 | Source accounts and the state "authorisation needed": accounts chosen through the cascade, the badge, a refused press, recovery without a restart; the simulated source with accounts | no | yes (2026-12-05): contract 0.9 `source.accounts()` (D167), `core.account.<source>` (D166), the badge `authorisation-needed`, `node.overview` with the accounts, `SimulatedSource::with_accounts`; S-19's test |
| B2 | The Spotify plugin's sign-in (R-01, D87): PKCE, the paste fallback, tokens with the identity data, renewal, the end told beforehand, several accounts | yes | yes (2026-12-05; the first real sign-in 2026-12-07, section 4): `plugins/spotify`; contract 0.10 `begin-auth`, `continue-auth`, `end-auth`; the API's `account.sign-in.begin`, `account.sign-in.finish`, `account.sign-out`, `account.notices`; `jukelet accounts` with `spotify-app`; tokens in `identity.json` under `sign_ins`; D173 to D175, D180, D181 |
| B3 | The relay page (D86, D240 to D242) in `jukelet/auth.jukelet.org`: it returns the browser to the node named in `state`, to no address outside a local network, and shows the address to copy otherwise; a test in a browser that it keeps nothing and sends nothing anywhere else; a check under the Workers runtime before a deploy and on the live site after one | no | yes (2026-12-11): the page is live at `https://auth.jukelet.org/callback`, merged in jukelet/auth.jukelet.org#1 and deployed on 2026-12-11 |
| B4 | Users and the setup code (ADR 0023, D246): users with the roles of ADR 0036, passwords hashed with a memory-hard function and kept with the identity data (F-CFG-10); a node without users shows a setup code where a person at the device sees it (its log, the console, the control surface) and makes the first administrator with it | no | yes (2026-12-11; D340 to D347): `users` in `identity.json` and `jukelet_host::users`, whose `User::caller` gives what `Caller::user` takes; the setup code (`jukelet_host::setup`), said in the log and on standard output, shown on the surfaces as the core's notice (`@notice`, an icon of one character); the API's `setup.*` and `user.*`, without the checks of B5; `jukeletd user password` |
| B5 | Sessions and the API on the local network (ADR 0023, NF-SEC-3, D246): signing in and out in the WebUI, an HTTP-only same-site cookie, the origin checked and an anti-forgery token on every change; the API and the WebUI listen on the local network with ADR 0023's checks of the sender, of forwarding headers and of `Host`; every command and query checked against the role, with a test of the whole matrix | no | yes (2026-12-12; D348 to D353): `session.sign-in`, `session.sign-out`, `session.status`; sessions in `identity.json`; the API and the WebUI on every interface (`jukeletd run --loopback` keeps them on the machine), with the checks of the sender, of forwarding headers, of `Host` and `Origin`, and the anti-forgery token; each operation's permission in `jukelet-api`, checked by the node, in the OpenAPI document and on the reference page `reference/api.md`; the WebUI's setup, sign-in and sign-out. After the review of #249: failed sign-ins counted by browser, name and whole address (D350); a session whose user can no longer act is taken for none and its cookie cleared; a renewed cookie stays secure; IPv4 alone only where the system has no IPv6; the WebUI sends a command once more after another tab signed in again; a profile the caller may not see, and a private profile it may neither view nor activate, is answered as a key that is no profile, also by `station.switch-profile` and `behaviour.explain`. After its second review: a member may neither edit a profile configured private nor make one private; the counts of users' names and browsers are never forgotten to make room for senders; a request from the machine under another name signs in; tunnels and VPNs are no local network; tiles are cached by the browser only. After its third review: `config.overrides` shows a caller only what it may edit; a page that does not know its browser's session signs in; a sign-out says whom the server takes the caller for next; a sign-in replaces the browser's session in one change; a user gives its current password to set a new one; `profile.favourites` declares `control-profile`, which it checks. Left to row P6 of `plan-0.5.md`: an answer that names a station's active private profile without the call naming it (`station.profile`, `behaviour.explain` and `source.search` without a profile) |
| B6 | The household's sign-in in the WebUI (D242): the app registered there (the redirect address shown to copy), a sign-in begun, finished at `/accounts/finish`, where the relay page returns the browser (ADR 0039), the accounts and their notices; `sign_in::REDIRECT` becomes D240's address once the page is live and the household's app has it; `jukelet accounts` stays for makers; a test end to end in a browser against a made-up service | no (yes for the first real sign-in) | yes but for the first real sign-in (2026-12-12; D354 to D359): contract 0.18, the host makes the state; `account.sign-in.begin` with `origin`, `account.sign-in.complete`; `/accounts/finish`; the WebUI's Accounts (the app's registration, signing in, the notices), People and "Your password"; Spotify's redirect address D240's; `node.overview` names a source's plugin; `jukeletd demo --made-up-service` and a browser test against it; `install.md` says how a household signs in |

- **B1**: every way to a play asks for the sign-in, the key of play and pause and a queue going on too; a queue ends
  at such an entry as at one that is offline. Not gated: the session an announcement interrupted. The demo has no
  account (`jukeletd` links no simulated source), so S-19 is checked by its test only. What plays when a sign-in runs
  out is stopped by the service, not by the node.
- **B2**: the client renews a token a minute before its end and once after a 401, keeps a new refresh token, takes
  `invalid_grant` for a sign-in that ended, waits out a 429 (shared by the accounts of one app) and tells
  `QUOTA_EXCEEDED` apart. `identity.json` is changed under a lock on `identity.json.lock` by the node and by
  `jukeletd pin`, `secret` and `hook`. A program older than B2 does not read an `identity.json` with `sign_ins`; a
  downgrade needs that block taken out by hand. Not verified: the dashboard's words against what the walk of
  `spotify-app` says; a renewal while the file cannot be written; the lock on another file system than APFS. An open
  end of the contract: that kept tokens are "of another app" is known only for a linked plugin; a sandboxed source
  would have to say it in `account-state`.
- **B4**: passwords are hashed on the node's thread, so each `setup.finish`, `user.create` and `user.set-password` holds
  the node for the time of one hash; a request refused for the users there (a name taken, a node set up, no such user)
  is refused before the hash. B5 moves the check of a password at a sign-in off that thread. How long one hash takes on
  the Raspberry Pi is not measured. A name or a password that breaks the rules is refused before the setup code is
  looked at, so a typo does not use up one of the 5 entries. Whether the node waits for its first administrator is
  worked out from its users at each call: a node whose users are all taken out of `identity.json` while it runs makes a
  new code, and refuses `user.create` (`setup-needed`) until the code makes an administrator. The notice is shown only
  on the surfaces attached when it is asked for; a key pressed on one leaves it there only, and the time and the first
  administrator end it everywhere. The demo says a setup code too, its users being in memory; a node whose program gave
  it no users (the tests, the browser's demo) makes its code when first asked.
- **B4, for B5**: the new code after 5 wrong entries limits how many guesses meet one code, not how fast they come: each
  still has one chance in 2^40, and anyone who reaches `setup.finish` can make the node change its code. B5, which
  brings the sender's address, throttles `setup.finish` for each sender; not with a pause for the whole node, which
  would keep its owner out too. Before the first administrator, a caller who can read `surface.screen` reads the code
  shown on the surfaces, so `surface.*` must not be open on the local network while setup is needed. A change of
  password or role does not yet end sessions.
- **B5**: the table of permissions is tested over every operation for the machine's own caller, an administrator, a
  member, a guest and nobody, in the node and over HTTP (`jukelet-host/tests/permissions.rs`); an operation added
  without a rule there fails it. Before the first administrator, nobody may read `surface.*`, so the setup code shown
  on the surfaces is not readable from the network. The setup page's "Show the code on the device" asks
  `setup.show-code`. A session is looked up in `identity.json` for each request that carries one (a read of the file,
  off the node's thread); a stream checks its session again every minute and closes when it ended. The `jukelet`
  command does not sign in: it works on the node's machine, or through `ssh -L`, until API tokens (0.5).
- **B5, for B6**: the WebUI asks `session.status` first (`App.svelte`): a node without users shows `Setup.svelte`,
  nobody `SignIn.svelte`, anyone else `Home.svelte`. `api.ts` keeps the session's anti-forgery token, sends it with
  every command (`command()`), and calls the listener of `onSignedOut` when a call is answered `not-signed-in`, which
  brings the sign-in back. New views go into `webui/src/lib/` and call the node through `api.ts`. `account.*` needs
  administration (D353), so the accounts and their notices are an administrator's.
- **B6, not verified**: a real sign-in through the live relay page, which needs the owner: the household's app at
  Spotify given the Redirect URI `https://auth.jukelet.org/callback`, the Pi's node updated, and a sign-in from the
  WebUI opened under a local address. Not seen either: Spotify's dashboard taking the address; the page on a phone;
  the copy button, which over plain HTTP selects the address instead of copying it (no test presses it); the Client
  ID given on a node with a managed layer, which only the unit tests do. The tokens kept on the Pi stay good after the
  update, as a renewal sends no redirect address (tested with the plugin's made-up exchange, not against Spotify). The
  address pasted into the WebUI, for a source with an address of its own or a page open under an address that is not
  local, is tested by the WebUI's unit tests and by the node's tests of `account.sign-in.finish`, not in a browser:
  the demo keeps no changes of its configuration, so a browser test cannot give its source another address.
- **B5, not verified**: a phone or another computer of a real household network (the tests use loopback and made-up
  addresses); `Secure` cookies behind HTTPS, which the node does not serve itself; the interfaces' networks on other
  systems than macOS and Linux; how long one check of a password takes on the Raspberry Pi.
- **B4, not verified**: the notice on a real Stream Deck (the reference images show the character icon at 72 pixels);
  `jukeletd user password` typed at a real terminal (the test pipes the password).

### C. Spotify as a source (F-SRC-1; R-02 to R-04)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| C1 | The library and items with artwork and the content-policy flags (D90); requests paced within the service's limits, playback before exploration; the source suite against answers with made-up identifiers | no | yes (2026-12-05 to 2026-12-08): `library` reads the shelves (saved albums, followed artists, playlists, shows, audiobooks, liked songs) through what a new app gets (D171), one item a request, pages of at most 50 (an artist's albums 10); the shelves are the nodes of its tree; a library for each account (contract 0.11, D182 to D184, D194); every item `cache-for` 24 h and the flags `no-overlap`, `no-alarm`, `metadata-required`, `artwork-as-given`; pacing D172, D176, D222 to D226, D230 to D232 |
| C2 | Search and the tree; `search` with paging; `core.next` with `artist` and `group` (D32); favourites written back to the account where the profile wants it | no | yes (2026-12-07; D205, D218, D219): contract 0.13 `search` and `set-favourite`; Spotify's search over artists, albums, playlists, tracks and shows; favourites by `PUT` and `DELETE /me/library` behind `sources.<key>.permissions: [favourites]` and `core.favourite.to-account`; `core.next: group` and `artist` |

- **C1**: the suites run against answers written by hand from the reference pages (2026-12-05), not recorded from
  the service. The plugin remembers at most 4000 items (`ITEMS_REMEMBERED`) and forgets them all when that many are
  fresh. Pictures are fetched four at once (`pictures::ARTWORK_FETCHES`), outside the count of requests. A store of
  tokens that cannot be asked is a failure of the source, not a sign-in needed, and its words never reach the API.
  Not verified against the service: whether `GET /episodes/{id}` answers 404 for a chapter; the order of a show's
  episodes; "no such item" is read from 400 and 404. Pacing and its limits: section 4.
- **C2**: `group` plays the entries after the one pressed, then those before it, 10 at most; `artist` plays the
  entry pressed, then the tracks of the first 10 albums of its artist (the first ancestor described as an artist);
  an entry of no artist plays alone; on a library screen only the screen's and the placement's own values count.
  Descriptions and favourites kept before C2 name no artist among their ancestors until described again.
- **C2, marks**: a mark that cannot be sent now is kept as the latest wish for its source, account and item (50 at
  most, 5 minutes at most) and sent oldest first when the wait is over; it is given up, with a line in the log, when
  too old, at a sign-out or a new sign-in, when the source refuses it, or when the permission, the wish or the
  account no longer hold at the send, read under the modes then. A `rate-limited` mark holds back only the marks of
  that source and account. An orderly stop gives them up with a line; a crash loses them. Limits: the contract cannot
  take a question back, so a mark answered `timeout` may still be made after it was given up. For 0.5:
  `favourite.set` needs only a known profile and writes to a service account; it needs the role check when the API
  opens.
- **C2** not verified against the service: whether a search's last page has no `next`, which scopes `PUT
  /me/library` needs for a playlist, its answer for an unknown URI. The API's `source.search` calls `search` (E3).

### D. Spotify playback (F-OUT-3, F-OUT-5, F-OUT-8, F-SES-8; S-21, S-22, S-29)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| D1 | The playable form of a service's item and the compatibility matrix (F-OUT-5) | no | yes (2026-12-05), as D179 reads it: the badge `unavailable` where the station's output plays none of an item's forms (a container is judged by its entries, D74); `node.compatibility` and `jukelet matrix [--node]`, a cell (`all`, `some`, `none`, `unknown`) for each source and output, made by the core's resolution (`Core::plan`) |
| D2 | Spotify on Sonos through the speaker's own service, as A2 found it | yes | yes (2026-12-06; the run on the reference speaker in section 4): every speaker declares `spotify` unless `spotify: false` (D195); `play` takes a `service-uri` of a track, an episode, an album, a playlist or a show: the queue emptied, the item added in the speaker's form (type 2311 on the reference speaker), play mode `NORMAL`, the queue played; a start position by Play and then Seek |
| D3 | The Spotify Connect output (F-OUT-3): the accounts' devices as outputs, transport, volume, a start position through the Web API, the position within the request budget | yes | yes (2026-12-07; its count merged with D176's on 2026-12-08), against made-up accounts, devices and answers; **nothing tried on a real device or account**. Contract 0.14 (D210), `plugins/spotify/src/connect.rs` with the setting `source`, D209 to D215 and D220; wired in `jukeletd`; `config-schema.md` §10 |
| D4 | Position reading and takeover on both paths (R-05), foreign sessions (F-SES-8); S-22 as D91 reads it | yes | yes (2026-12-06), against the simulated output and made-up Sonos speakers; nothing tried on the reference speaker or with the service's app. Contract 0.12 (D196, D197), `check_taken_over` and `check_foreign` in the output suite, `s_22_playback_started_elsewhere` |
| D5 | Two rooms, two accounts (F-OUT-6, S-21), as D208 says | no | yes (2026-12-11), against simulated outputs and a simulated service; nothing tried on real devices or accounts. Contract 0.15 (D243), the refusal `account-busy` (D244), the reason on the key (D245); `s_21_two_rooms_two_accounts` |
| D6 | Announcements over flagged content and alarms over items flagged `no-alarm` (S-29) | yes | yes (2026-12-07): over `no-overlap` the core pauses, announces and resumes, also where the output could duck; a rule of the clock does not play a `no-alarm` item (`NoAlarm` in the rule log), and `apply` refuses a change that saves such a rule (`Core::alarms`; D204, D216, D217) |

- **D1**: a source's row is a sample of the items the node knows, since D230 those that have been in sight. Not
  built: the matrix in the panel and in MCP (0.5), a cell for an output that is not attached, the reason on the key.
- **D2**: an item is handed over once more at most: at once after a refusal, or after 5 s (`worker::OPENING`) when
  the speaker took it and did not begin. A call without an answer within 3 s is not repeated. The speaker is told to
  stop only when the start replaced Jukelet's request or reached its queue; a start that failed before that leaves
  what plays alone. A start is at most seven calls, on the worker that serves every speaker (about 40 s at worst).
  "No Spotify service" is kept for a minute (`worker::NO_SPOTIFY_KEPT`). The household's play mode and queue are
  replaced and not put back, as the PoC does (P38); the account is the speaker's (D88), and nothing tells the
  listener so. The source gives forms for tracks, episodes and chapters only, so albums and playlists play entry by
  entry (D74). Limits: a refused `SetPlayMode` fails the start; a queue refilled by someone else under the same
  transport is not seen as a takeover. Not verified on a speaker: an album, a playlist, a show, a chapter, a
  takeover, a refused start, a play mode other than `NORMAL`.
- **D3**: one thread serves every account of the output's source, apart from the source's exploration; the client
  holds no lock over a request; a second output over the same source gets no accounts, and the log says so. A command
  the count leaves no room for is refused `timeout` at once, never `rate-limited`. A stop pauses (the Web API has no
  stop); a pause the service refuses is asked again up to 5 times, then the device is watched as someone else's. An
  account taken out while it plays pauses its device once. `jukelet config check` cannot see that `source` names a
  Spotify source; `jukeletd` logs it. Not built: a transfer of playback between devices.
- **D3, limits of the count** (section 4): background and watching keep nothing of their own, so under sustained load
  descriptions may wait long, and the read at an item's expected end was seen 5 to 20 s late in a busy window, up to
  about 33 s under heavy load, so the next item of a series starts that much later; a play may be refused for some
  seconds after one or two plays in the window; with plays pressed every 5 s or more often, a lookup to play an item
  not remembered was held 10 to 19 s.
- **D3, limits of reading**: a pause made in the service's app within the last read interval and 1 s of an item's
  end is taken for the end; a stream stalled near its end is taken for the end; an item reported shorter than it
  plays ends early.
- **D3, what the first real run must check**: whether the first read of `/me/player` after a play shows the new item;
  when autoplay begins after an end, against the 3 s; what another account's playback on the device looks like;
  whether a read right after a play shows the item not going yet; whether a player says it plays while its position
  stands at the end. Two ignored tests in `plugins/spotify/tests/connect_device.rs` take a real device from the
  environment; they were not run.
- **D4**: the Sonos plugin watches a speaker taken from a request once for its group, at the coordinator; the core
  keeps what someone else plays per output, shows its title in the now-playing widget without a badge, pauses and
  resumes it, and never writes it to history, progress or counters. **Choices made while building, for the owner to
  confirm**: a stop, of the API or of a rule, leaves someone else's playback alone; going on with it is refused when
  a rule denies the acting profile everything that plays now, while a pause always works; an announcement over it is
  only an overlay (`native-overlay` or `duck`), so it is not spoken on an output with neither, and may sound over a
  track that forbids overlap; `playback.now-playing` says only what Jukelet plays (D207); the core keeps no position
  of it.
- **D4, limits**: after a restart of the node, a speaker still playing Jukelet's stream is reported as someone
  else's; another host hears nothing of a speaker until it calls for it; a speaker that joins a watched group is
  watched from the group's next event; an address without a scheme, path or port is shown as a title, and a title in
  lower case shaped as a host and a path is left out; Jukelet's own stream that begins more than 5 s late is shown as
  someone else's and escapes the counters.
- **D5**: only Jukelet's sessions are known: not what someone else plays on a device, nor a stream of the account
  outside Jukelet; a group of speakers is not considered. That a second stream stops the first is assumed, not measured:
  the reference household has one speaker. S-21 by hand (G2) needs a second listed Spotify account (D85). A device that
  plays with the request's account is checked with the account chosen in the mode of the output's first station, as the
  request's is.
- **D6**: not reached by the refusal: a queue's next entry, a session played again after an announcement, anything a
  person starts afterwards. A rule the node runs already does not hold up other changes. A webhook at a fixed hour
  (D204) and `inactivity` (D216) play such an item; an item whose policy is not known when the change is applied is
  refused only when the rule fires.

### E. Exploring and pinning on the device (F-EXP-6; S-06)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| E1 | The Spotify library explored on the device with letter search; labels at once, covers after; an artist shows its albums | no | yes (2026-12-06), against the simulated source (`Node::listed` makes an artist an entry); `s_06_find_an_artist_without_a_phone` |
| E2 | The item menu on a long press, for profiles that may pin, and "pin" (F-EXP-6); S-06 passes | no | yes (2026-12-06; D170, D186 to D193): `@menu/<item>` and `@pin-to/<item>`, the pin written through the same change as `config.change` (`Effect::Pin`, `Input::Pinned`), each refusal an event `NotPinned` |
| E3 | A search of a source's catalogue through the API, for the WebUI and MCP (D219), for the profile's account and within its rules | no | yes (2026-12-11; D235 to D239): the query `source.search` (`Node::search`, `Core::search_denial`, `Core::found_denial`, `Core::account_on`); `crates/jukelet-host/tests/search.rs` and S-28's search in `scenarios.rs` |

- **E1**, limits: a shelf is searched in its first 500 entries, since the Spotify source answers `not-supported` to
  `entries-by-prefix`; letter search is within one node, so the top of the library has no 🔍; entries come in the
  service's order. Not verified: covers fetched at an address through a tree. **Open, the owner's**: what a press on
  an artist does (section 2).
- **E2**: not built: the other placement rules of F-SCR-4, a pin from the WebUI or MCP, a menu on a series' entries,
  a choice among more screens than one page shows other than by paging. Limits: pinning to a screen of a content pack
  not tried; a pinned entry carries no account; a collection shown as an entry is pinned as the item it is listed as.
  Not verified on a Stream Deck or with the real library.
- **E3**: not built: a screen of the panel (0.5) and MCP's tools (0.6), which are its clients; a search of several
  sources at once; playing a found item through the API, which has no command to play. Limits: a picture is given
  only as an address its source gives; the device's letter search does not use it (D219); items carry no `explicit`
  flag to filter by (D123). Not verified against the Spotify service, nor through a client other than the tests.

### F. Replacing the PoC (C-16)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| F1 | The migration (D92), as section 9 of `config-schema.md` describes it; `jukelet config check` accepts what it writes | no | yes: `tools/poc-migration`; Spotify's items wait in `migration-pending.yaml.txt` unless `--spotify write` (D165); run once on the household's configuration outside the repository, and `jukelet config check` accepted the result either way |
| F2 | The parity list of section 5, for D94 | no | yes (2026-12-04): 61 rows from the PoC's code and configuration, not run |
| F3 | The node in the household (D93): the deck on Linux (D3 of `plan-0.1.md`), a build for the machine, start at boot, the state folder, the written way back to the PoC | yes | partly (2026-12-11): `packaging/linux/`, `docs/install.md`; the household's node runs as a service; section 4 |
| F4 | The household on Jukelet with the PoC switched off: the defects, their dates and what became of each, in section 4; done when none of them is an open blocker | yes | |
| F5 | The node's log for F4's defects (NF-OBS-2, D227 to D229) | no | yes (2026-12-08): `crates/jukeletd/src/log.rs`, `crates/jukelet-host/src/node/trace.rs` (each press a step a line, `Core::acts`), the detailed level for the media listener, Sonos (`plugins/sonos/src/logged.rs`) and Connect (`log_in_detail`) |

- **F1** carries the main screen's keys, genres and collections as screens, local files, radio stations, icons and
  pictures (`--pictures-from`), `continue` as `core.next` (D205), the daily limit as `daily-count-limit` with its
  grace period, the volume ceiling and step, the speaker and the deck. The report lists what waits and why: Spotify's
  items (D165), entries written by name only (P8), overrides of tracks and episodes, the artist settings (E1, D94),
  `continue: album` and the PoC's default continuation (P41, D94), the account's lists and favourites, pictures at an
  address.
- **F2**: the household's habits were read from its configuration, not asked of it; "done" was not tried against it.
- **F3** also lists the decks on Linux from `/sys/class/hidraw` rather than through hidapi, whose listing alone took
  eight times the budget of a node at rest (section 4). The PoC was stopped and its autostart turned off on
  2026-12-11 (D250). Left, by the owner's hand: the way back tried once; a power cut while a story plays (NF-REL-2).
  Not verified: the build on an ARM machine, the page on another machine than the household's, a Raspberry Pi 5.
- **F5**: a key of a PIN's screen is named by its surface only (`Core::keeps_secret`), and every address passes
  through `log::text`. Limits: a token the address rule does not recognise, or a secret written as plain text outside
  an address, stays in its line; commands run by hand write to the terminal without a time; the detailed level writes
  about 3600 lines an hour for an output that plays, and the program rotates no file; the last 2000 lines of presses
  are kept if nobody takes them (`Log::TRACED`); the Sonos lines carry the time of what happened but are written in
  the order they are handed over. Not verified: under systemd, on the real speaker and deck, against the service.

### G. Closing the milestone

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| G1 | The scenarios as tests against the simulated source, each named after its scenario: S-06, S-19, S-21, S-22, S-29 as D91 reads them | no | yes (2026-12-11): in `crates/jukelet-host/tests/scenarios_0_4.rs` S-19 (and the CLI's `accounts_are_signed_in_through_a_running_node`), S-06, S-21, S-29 and S-22 but its last point, which waits for 0.5 (D91) |
| G2 | The same scenarios once by hand on the reference speaker and deck against the test account, recorded in section 4 | yes | |
| G3 | The documents: the roadmap (with D91) and `docs/README.md`, section 10 of `config-schema.md`, `plugin-api.md` with the contract as built, `risks.md` with what A1 to A3 found | no | |

## 4. Runs on the project's devices and accounts

A row marked "yes" under Hardware records here what was run, on which device and account (named by its role, never
by its address), on which date, and what was heard or seen. Measurements against made-up services are here too.

### A2: Spotify on the reference speaker, without playback (2026-12-04)

The owner allowed a night run at 5 % at most, only if the speaker was free. It played an AirPlay session all night,
so nothing was played and no command was sent. The speaker: a SYMFONISK Bookshelf, software 98.0-82170, local API
1.55.0, alone in its group; the account and app of D85, read from a MacBook on the speaker's network. Read without
sound:

- Renewing the PoC's token gave no new refresh token, so the PoC's token stayed valid (so again on 2026-12-05).
- The speaker was never in `GET /me/player/devices` (eight reads): path C cannot name it.
- `MusicServices.ListAvailableServices` lists Spotify as 9, so the service type is 2311 (9 × 256 + 7), with
  `Auth="AppLink"`. The speaker does not say which accounts it holds; the controllers' descriptor
  (`SA_RINCON2311_X_#Svc2311-0-Token`) names no account.
- An AirPlay session: `PLAYING`, a URI `x-sonos-vli:<speaker>:1,airplay:<session>`, a title and no position; events
  carry no position.
- A SOAP call took 15 to 35 ms, a read of the Web API's player 71 to 264 ms; 47 requests, none answered 429.
- What the PoC's older app is answered (a pointer only, D85): 200 for top tracks, batch requests, new releases,
  browse categories, a search of 50, the library and `/me/player/queue`; 404 for related artists, featured playlists
  and recommendations; 403 for audio features.

### A2: Spotify on the reference speaker, with playback (2026-12-05)

The owner was by the speaker; every run played at 3 % for seconds. The speaker was found paused on a broadcaster's
stream at 22 % with an empty queue and left stopped on it, at 22 %, with an empty queue (the place in the stream was
not put back).

**Path S, the speaker's own service over UPnP**:

- No set-up beyond the service the household added; the descriptor names no account, so the speaker's account plays.
- A start (clear the queue, `AddURIToQueue`, `SetAVTransportURI` to the queue, `Seek` to track 1, `Play`) reached
  `PLAYING` 1.0 to 2.7 s after the first command. Straight after a refused `SetAVTransportURI` (fault 402) a start did
  not begin within 20 s; hence D2's deadline and one retry.
- `RelTime` is in whole seconds, read in 14 ms (median); it ran 9 ms off the clock in 24 s. No position in events.
- A seek moved `RelTime` in 111 ms. A start at a position needs `Play` and then `Seek` (`Seek` first leaves the
  speaker stopped), so the beginning sounds for a moment.
- Paused for 60 s, it resumed at the same place, `PLAYING` after 1.5 s. Longer pauses were not tried.
- The speaker keeps no place of an item that left its queue: the host keeps positions.
- A track, an album (17 tracks), a playlist (207) and an episode played from the queue; a track as the transport's
  URI too. The Web API sees nothing of path S, which costs no request.

**Path C cannot be started or controlled.** The speaker is never in the list of devices. While a session from the
app played, `GET /me/player` named it with `"id": null` and `"is_restricted": true`, and seek, volume, play, pause and
a transfer were refused 403 "Restricted device", also with the identifier the speaker gives on the local network.
Spotify's reference says a restricted device accepts no Web API command. Tried with the PoC's app only.

**A session started from the Spotify app** (D4, R-05):

- The speaker reports `x-sonos-vli:<speaker>:2,spotify:<session>` with the track, its duration, title and
  `RelTime`: the prefix tells a foreign session, the part after the comma whose.
- The Web API's `progress_ms` was 0.05 to 1.05 s ahead of `RelTime`; its `timestamp` is no clock (45 to 72 s old).
  The volume read 12 over UPnP and 11 in the Web API.
- UPnP's pause, play and seek control it, and the Web API shows them within 3 s.
- Once path S played over it, it could not be brought back (`SetAVTransportURI` with its URI refused): only the app
  starts it again.
- Not read: the transport's `DirectControl…` fields during the session; a session from the app started while path S
  plays.

### D2: a Spotify item through the Sonos plugin on the reference speaker (2026-12-06)

The speaker was found stopped at 15 %, with an empty queue and the play mode `NORMAL`, and was left so (its transport
now on its own empty queue). `a_real_speaker_plays_an_item_of_the_spotify_service` ran twice at 3 %: a track from
30 s said `playing` after 2.3 s with the positions 30, 31 and 32 s, a pause after 75 ms and going on after 50 ms; an
episode from 60 s said `playing` after 1.2 s. The speaker took `SetPlayMode`. Not run: an album, a playlist or a
show, a takeover, a refused start, a speaker in a group.

### C1: pacing against a made-up service (2026-12-07 and 2026-12-08)

Of the node before D230, which asked for every placed item. The ignored tests of `plugins/spotify/tests/pacing.rs`
ask as the host asks, against a stand-in that takes 200 ms a request and 300 ms a picture; 102 placed artists, the
home screen's 32 among them. "Before" is the plugin at `4d31528`, "after" with D176's background class and the node
asking for the items in sight first.

| | before | after |
|---|---|---|
| A start with nothing remembered: the home screen drawn | 393 s | 62 s |
| The same, all 102 items drawn | 395 s | 213 s |
| Presses opening a list 10, 45 and 100 s after the start | all refused at once | all served in 0.41 to 0.68 s |
| A restart with everything kept a moment ago: requests | 41 | 6 (the presses' lists) |
| Two idle hours: requests, and in the busiest minute | 976 and 20 | 348 and 7 |

The presses served and the idle hours are the plugin's change; the home screen first needs the node's order too. A
node that asked nothing out of sight while an item in sight waited took 240 s for all items, not 212 s, and was not
kept. One run with every press refused, seen by the review, did not come again in 182 runs.

Limits that stay: a list given up after 10 s is still asked of the service later (one request, then remembered 15
minutes); a mark changed while it waits in the plugin costs one request more; a description answered just after the
node asked is drawn when the node asks again, up to 30 s later. An item the cache trusts (D223, since D230 for its
whole lifetime) shows as it was kept and not what its source would say now (the service away, a sign-in revoked at
the service, the item removed) until a press asks the source.

How to repeat: `cargo test -p jukelet-plugin-spotify --test pacing -- --ignored --nocapture --test-threads 1`; the
harness now follows the node of D230.

### D230: what a household's day costs in requests (2026-12-08)

The same harness after D230: 192 placed artists over six screens of 32, the home screen first.

| | before D230 | after |
|---|---|---|
| A start with nothing kept: the screen shown drawn | 62 s | 63 s |
| The same, requests | every placed item, and the presses' 6 | 38: the screen's 32 and the presses' 6 |
| Presses opening a list, at a start and a restart | served in 0.41 to 0.80 s | served in 0.41 to 0.63 s |
| Two hours on one screen | 108 descriptions asked again | none after the first 32 |
| Two days: the home screen all day, five screens ten minutes each evening | every placed item once or twice an hour | 192 a day |
| A restart a minute into a wait of 18 354 s | asked again at once | nothing until the wait is over |

A screen of 32 items is first described in about a minute, as descriptions have 15 of the plugin's 30 requests a
window (D176); whether that share may grow is the owner's (section 2).

**An artist with hundreds of releases**: the host lists a container whole before it shows any of it, in pages of 100
up to 500 (`ENTRIES_AT_ONCE`, `ENTRIES`); the service gives ten releases a request; exploration has 20 requests a
window of 30 s, 13 while a Connect player is in use; `LISTING_WAIT` is 10 s. So a list of more than about 200
releases (about 130 with a Connect player in use) never comes within 10 s, and its press is refused every time; read
from the code, not measured. What came is remembered 15 minutes, and a press again goes on from there. Measured: 60
and 180 releases at once after D230 (22 s before), 300 after 30 s. The fix, showing a list from its first screen
while the rest is asked for, is the owner's to decide, since the core sorts and searches a list as a whole.

NF-PERF-1 with D230: `cargo bench -p jukelet-host --bench press_feedback` keeps every 95th percentile within its
budget; the medians moved within the noise.

### NF-PERF-2: a catalogue of 200 000 items (2026-12-08)

`cargo test --release -p jukelet-host --test catalogue -- --ignored --nocapture`: 200 000 items over 200 screens of
1000, in 201 documents (14.7 MiB), with made-up identifiers; a deck of 3 × 5 keys; the stand-in source of the node's
tests; a real `state.db`. A Mac, release build; the Raspberry Pi 4 was not measured.

| | 200 000 items |
|---|---|
| Reading and checking the configuration | 1.7 to 1.8 s |
| A start with nothing kept | 0.18 to 0.19 s, 12 requests (the page shown) |
| A press that plays | 0.3 to 0.4 ms, no request |
| A screen change to a page never seen | median 62 ms, 12 requests |
| A tick; a minute | 0.1 ms or less; 2.5 to 2.9 ms |
| A change of the configuration | 135 to 177 ms, no request |
| A restart | 82 to 97 ms, 12 requests |
| The process's memory | 1.6 to 1.7 GiB after reading the configuration; the node adds 68 to 104 MiB |
| The cache with an entry for every item | 200 000 files, 781 MiB; 7 to 8 ms to write a file; 1.4 s to open |
| A start over that cache | 0.9 to 1.9 s, no request |

What still grows with the catalogue, the limits to address for NF-PERF-2:

- **The configuration** is read and checked whole at a start and at every change (most of the memory above). A
  document takes at most 250 000 nodes of YAML (`serde-saphyr`'s default), about 25 000 placements; a catalogue this
  size wants a store of its own, which ADR 0005 does not foresee. The core keeps the library's screens for every
  station (`Navigation::new`), stations × items.
- **The sign-ins** (`tell_accounts`, every 15 s and when a list comes) make the set of all placed items of each source
  with accounts; not measured.
- **The matrix** (`node.compatibility`) walks every item of every source at every call.
- **The cache** keeps a file for each item, synced as it is written on the node's thread; opening it and its daily
  trim look at every file.
- Progress, favourites and series are read whole at a start, and `favourites` answers without pages; an API that
  lists or searches the catalogue needs pages and a search on the node; a screen of very many placements is ordered
  and paged whole (not measured).

### D224: the busy key and the screen of a tree's node (2026-12-08)

`cargo bench -q -p jukelet-host --bench press_feedback` on an Apple M3 Pro, release build. CI does not run this
benchmark: a change to what a press draws is run here by hand. The first build of D224 drew the busy picture before
every list and failed it; now only a list that is not there at once gets the busy key. A screen of a tree's node
opens with a 95th percentile of 0.2 to 5.5 ms for 6 to 32 keys, as on `origin/main`; the busy key of an awaited list
is handed to the surface within 0.10 to 0.27 ms. Every 95th percentile is within `performance-budgets.md` on this
machine; the Raspberry Pi 4 was not measured.

### B2: the first sign-in through `jukelet accounts spotify-app` (2026-12-07)

The owner signed in the account that owns the household's app (development mode, an empty list of users) through
the command line, with the paste fallback and the default redirect address. The owning account needs no entry in the
list of users; only the other listeners do, up to five. Step 3 of the walk now says so.

### D176 and D3: one order of the Spotify plugin's requests (2026-12-08)

Without an output `spotify-connect` over the app's accounts the count is D176's: playback under 30 in all,
exploration under 20, background under 15. With one, three urgencies keep requests of their own in each window of
30 s; "the kept and the counted" sums each urgency's requests, or its own if it has fewer, and the token requests; a
player is in use while a read of one or a command to one is in the window.

| Urgency | What it is | Its own | Besides, asked while | With no room |
|---|---|---|---|---|
| Command | A listener's play, pause, going on and volume on a Connect device, and what an accepted one needs | 4 | The window holds fewer than 30; it is promised what it sends at most (a play 9, any other 1), sent whatever the count | Refused `timeout` at once; a play's tiles say it did not play (D18) |
| Playback | A mark, who signed in, an item looked up to play, an account's first list of devices | 3 | The kept and the counted are under 30 | Held as `timeout` in the worker, the most urgent first |
| Watching | The reads of a player, the lists of devices while anything plays or is watched | none | The same, and fewer than 10 of its own | Asked when there is room; the position is counted on |
| Exploration | Lists and searches, an item looked up for a press, a list of devices while nothing plays | 5 | The same, and fewer than 20 of all but watching (13 while a player is in use) | Held as `timeout` |
| Background | The descriptions the node asks for by itself | none | The same, and fewer than 15 of all but watching (8 while a player is in use) | Held as `timeout`, behind the others |

A request within its urgency's own is asked whatever else the window holds; commands may take what playback and
exploration keep and have not used; token requests count with all but in no urgency's own. A window holds 38
requests at most (29 and a play's 9, `limits::HIGHEST`); over that go only requests no acceptance promised: the pause
of a stop and of autoplay's tail, a token's renewal, a request sent again after a 401 or a 429. The owner's open
questions (a) and (b) are in section 2.

### F3: the node as a service on the household's Raspberry Pi 4 (2026-12-11)

The household's Raspberry Pi 4 (4 GB, Raspberry Pi OS on Debian 13, its system on the SD card, Wi-Fi), its Stream
Deck XL and the reference speaker. The node had run there by hand since 2026-12-09; it was moved to the service by
following `docs/install.md` as written, its state folder copied into place with the old node stopped. The programs
were built by `packaging/linux/build.sh aarch64` on an x86_64 machine in 1 min 27 s.

What following the page found, each mended in the page or the unit:

- The owner of `/etc/jukelet` must be in the group `jukelet`; otherwise files copied in lose the folders' group and
  the node cannot read them.
- The journal stays in memory until `journalctl --flush`.
- `ProtectClock=yes` refuses the `adjtimex` call that asks whether the clock is synchronised, and the node took the
  clock for one it cannot trust; the unit leaves it out.

What was seen under the service:

- The journal's lines carry no time of the node's own, `/etc/default/jukelet`'s options are split, and the account
  `jukelet` opens the deck through the rule.
- The reference speaker played a local file, fetched from the node, a radio station and a Spotify track; the daily
  limit's count stayed 0 after a play of a few seconds.
- The deck's USB device unbound and bound again in sysfs: "is gone", then "is in use" and the deck on its screen
  2.2 s after the bind (S-26 asks for 3 s).
- Started with Wi-Fi down: "the node has no network", the deck in use, the speaker not found. Wi-Fi back 45 s later:
  "has a network again", the speaker found, a local file played by the address found then.
- After a restart of the service, the deck could not be used at first ("its serial number cannot be read") and was
  taken a moment later.
- A reboot: `network-online.target` at 24.0 s, the node started then, said where it runs at 24.8 s and found the
  speaker at 26.2 s. The clock came from the last time kept on the card: "not synchronised" at 24.8 s, "synchronised
  again" at 39.9 s, 2.6 s after a time server first answered. The journal of the boot before was kept.
- A defect for F4, not of the installation: "source 'spotify' did not list the entries of '<an artist>': it did not
  answer within 10 s", again and again, also with the unit's hardening switched off.

| The node at rest: one deck, one speaker, nothing playing | |
|---|---|
| Resident memory | 28 MiB |
| Processor, the decks listed by hidapi | 16 % of a core: about 5300 `statx` a second, `/sys/devices` walked four times a second |
| Processor, the decks listed from `/sys/class/hidraw` | 0.8 % of a core (the budget is 2 %) |
| The journal with `--detailed-log` | 9 lines, 542 bytes in 7 minutes |

The press benchmark, `cargo bench -p jukelet-host --bench press_feedback` built for aarch64, beside the node at rest,
the processor's governor `ondemand`. The 95th percentile in ms for 32 keys of 96 px, the largest case; every case is
within the budgets of the Full variant (100 ms feedback, 50 ms accept, 300 ms transition, 500 ms apply):

| | Warm | Cold |
|---|---|---|
| Press feedback; with two steps | 0.93; 1.28 | 3.12 |
| Command accept | 1.02 | 3.19 |
| Screen transition | 0.92 | 25.5 |
| To a node of a tree | 3.43 | 45.0 |
| To a screen of pictures | 0.97 | 70.9 |
| Configuration apply | 1.68 | 2.98 |
| The now-playing widget; the busy key of an awaited list | 0.94; 2.59 | |

Reading the 31 photographs of 640 × 480 that such a screen shows takes 597 ms after a start, which no budget covers.

NF-PERF-2's catalogue, `cargo test --release -p jukelet-host --test catalogue -- --ignored --nocapture` built for
aarch64, with the cache in `/tmp`, which is memory there, so that its times are not the card's:

| 200 000 items | Raspberry Pi 4 | The Mac of 2026-12-08 |
|---|---|---|
| Reading and checking the configuration | 20.6 s | 1.7 to 1.8 s |
| A start with nothing kept | 0.85 s | 0.18 to 0.19 s |
| A press that plays | 1.5 ms | 0.3 to 0.4 ms |
| A screen change to a page never seen | median 39 ms, slowest 56 ms | median 62 ms |
| A minute | 43.5 ms | 2.5 to 2.9 ms |
| A change of the configuration | 1.09 s | 135 to 177 ms |
| A restart | 0.98 s | 82 to 97 ms |
| The process's memory | 1.28 GiB; 1.83 GiB over the full cache | 1.6 to 1.7 GiB |
| A start over the full cache | 2.5 s | 0.9 to 1.9 s |

To repeat the measurements: the benchmark and the test are built for aarch64 with `--no-run` in the container of
`build.sh` and copied to the machine. The benchmark writes its pictures under the build's target folder, a path
compiled into it, which must be made on the machine.

The way back to the PoC (D250), for the owner:

1. On the Pi, `sudo systemctl disable --now jukelet`.
2. The deck's cable to the PoC's machine.
3. On the PoC's machine, its autostart entry back on (`Hidden=false`), and the PoC started by its own restart
   (`scripts/deploy.sh --restart-only` in its repository) or by restarting that machine.

Forward again: the PoC stopped and its autostart entry `Hidden=true`, the cable to the Pi, `sudo systemctl enable
--now jukelet`. The PoC was stopped and its autostart entry set `Hidden=true` on 2026-12-11 at 15:17. A `pkill -f`
run through `ssh` with the pattern in its command line also kills that command's own shell: `[p]ython streambox.py`
does not match itself.

## 5. What the PoC does and Jukelet does not

Row F2, written on 2026-12-04 from the PoC's code and configuration (its `main` at `c7c5177`, read and not run) and
from this repository's `main` at `ecce4d5`. "Jukelet today" is as of that day; where it names a row of this plan,
section 3 says how far it got. "A1" is what row A1 found a new development-mode app does not get. The household's
configuration has nine screens of the kind the PoC calls genres: stories (with the daily limit), children's songs,
several of music by artist, radio stations and podcasts.

The last column is the owner's (D94): "before the switch", "later" or "never". Only rows marked "before the switch"
hold up F4; rows that are done need no mark.

| No. | What the PoC does | Jukelet today | Planned in | The owner's mark (D94) |
|---|---|---|---|---|
| | **Keys and actions** | | | |
| P1 | A press acts when the key goes down; no long or double press | Short, long and double press, bound per placement (F-ACT-7, F-ACT-15) | done | |
| P2 | Fixed keys on the main screen: previous, play and pause, next, volume down and up, the heart, and three lists of the account (liked tracks, followed artists, playlists) | The same actions in template slots or placements, wherever the household puts them; the three lists need Spotify | the keys done; the lists C1, C2 | |
| P3 | Next and previous skip within what was queued on the speaker; nothing while a radio station plays | They move through the core's queue, the same for every source and output | done; for Spotify D2, D3 | |
| P4 | A tile that plays one Spotify track or episode, written by its identifier | No Spotify source | C1 | |
| P5 | A tile that plays a radio station (plain HTTP only) or a local file | Radio stations, HTTPS through the stream proxy; local files with tags and embedded pictures | done | |
| P6 | A tile that opens a collection written in the configuration, which may hold collections (29 entries at most) | Nested screens; static and smart collections; lists paged | done | |
| P7 | An artist tile that plays the artist's top tracks, opens the artist's screen and plays them, or only opens it | `core.on-enter` (`list` or `play`) for containers; no source has artists | C2; top tracks: nothing, a new app does not get them (A1) | |
| P8 | An entry written by name only is searched for on Spotify when its screen is built, the first hit taken | Items are written by their identifiers | F1 does not look them up; at run time nothing | |
| P9 | Presses worked off one at a time; a second press of a waiting key dropped; a play tile ignored while another start waits | A second press on a starting tile is dropped (D15 of 0.1) | done | |
| | **Screens and navigation** | | | |
| P10 | Main screen → genre → artist → album; genre → show → episodes; genre → collection; the account's lists from the main screen | Screens, nested screens, lists of containers, sources' trees explored | the Spotify levels C1, C2, E1 | |
| P11 | Back on the first key of every screen but the main one, ten screens of history; no home key | `nav.back` and `nav.home` with a history | done | |
| P12 | Paging with two arrow keys, 29 entries a page on the 8 × 4 deck | `nav.previous-page`, `nav.next-page`; layouts for any grid | done | |
| P13 | A "loading" tile while a screen is built; the main screen if building fails | A tree's node opens with labels at once and pictures after, from the cache while the source is slow; no loading tile | done otherwise; a loading tile: nothing | |
| P14 | The now-playing key: the cover, a play or pause sign, "artist - track" scrolling; read every 2 s | The now-playing widget fed by the output's events; no artwork yet, no scrolling of long text | artwork and scrolling: nothing in 0.4 | |
| P15 | An hourglass over the pressed tile until the speaker plays, 20 s at most | The busy indicator, 15 s, then feedback that the start did not play | done | |
| P16 | A tile that cannot play is hidden (radio and files without a network speaker, a missing file, a genre with nothing playable) | It stays, with the badge "unavailable" or "offline" | built otherwise; hiding: nothing | |
| P17 | An episode Spotify marks as not playable keeps its tile with a warning badge and does nothing | The badge "unavailable"; no Spotify source | C1 (R-04; D194) | |
| P18 | The artist's screen: up to 10 albums and 10 top tracks under two header tiles, a "play the artist" tile, an emoji for a track's cover where configured | Overrides of label and icon per item; lists of a container's entries | albums C2; top tracks (A1) and header tiles: nothing | |
| P19 | The album's screen: its tracks, one tile each, not paged | Lists of a container's entries, paged | C1 | |
| P20 | A show's screen: its first 30 episodes, each with a label, an emoji or a picture of the household's, or hidden | Overrides per item and `core.hidden`; podcasts from RSS feeds with every episode | Spotify's shows C1; the same show by RSS today, where it has a feed | |
| P21 | Liked tracks as a paged list of text tiles, sorted by artist within a page; a new like shows after a restart | A profile's favourites of any source as a collection (`favourites-of`), at once | done for Jukelet's favourites; the account's liked tracks C1 | |
| P22 | Followed artists by name, paged; the account's playlists, paged, opening their tracks or starting at once | No Spotify source | C1, C2; a playlist followed and not owned has no list for a new app (A1) | |
| | **Limits** | | | |
| P23 | A daily number of stories for the genres marked so (0 to 50; 0 closes the genre all day) | The template `daily-count-limit`, for any items and types | done | |
| P24 | Each different story counts once a day; one played again does not count again | Every listening counts, a repeat too (D106 of 0.3) | decided otherwise | |
| P25 | A story counts after a grace period (60 s unless set, up to 600 s) | `grace` of the counter, 60 s in the template, in audible time | done | |
| P26 | At the limit the genre closes until midnight: a moon on its tiles, a press dims the tile for 2 s and plays nothing | Denied items and screens show 🌙, a press is refused with feedback | done | |
| P27 | The count kept in a file, surviving a restart on the same date | Counters in the node's state, on the household date, also without a network | done | |
| P28 | A page on the local network, without a password: the limit and grace period set, today's stories, one taken out of the count, the count reset, the story in its grace period | `rules.explain` and `counters.reset` through the API and the CLI on the node's machine; the limit changed in the configuration without a restart | the panel 0.5; taking one story out and the pending one: nothing | |
| P29 | No limit by time of day or time listened | `daily-time-limit`, `quiet-hours`, `volume-ceiling-by-time`, `sleep-timer` | done; the PoC has none | |
| | **Sleep, quiet hours, brightness** | | | |
| P30 | None | Rules and templates of 0.3; a station's brightness and dimming | nothing to match | |
| | **Voice** | | | |
| P31 | One recorded "enough stories for today", played on a refused press when the speaker is silent, at most every 10 s | Recorded utterances and voices; announcements; spoken refusals (#185). A guard against repeating not checked | D4 of 0.3 | |
| P32 | Nothing else spoken; episodes labelled by hand | "What's this?" and "what's this song?" | D4 of 0.3 | |
| | **Spotify** | | | |
| P33 | One account for the household, signed in once in a terminal by pasting the redirected address; the token in a file beside the program | No sign-in | B1, B2, B3 | |
| P34 | Six scopes: playback state read and changed, library read and changed, followed artists, playback position | – | B2 (D174) | |
| P35 | An app registered before 2026-02-11, using an artist's top tracks, the old calls for liked tracks and a playlist's `/tracks` | – | C1, C2 use what a new app gets (A1); top tracks: nothing | |
| P36 | Catalogue calls one item a request: an artist, its albums, an album and its tracks, a track, a show and its episodes, an episode | – | C1 | |
| P37 | A market from the program's settings sent with catalogue calls | – | C1; with a user's token the account's country counts (A1) | |
| P38 | On a network speaker every Spotify item is started through the speaker's own service, by a share link put into its queue | Sonos declares no service | D2 (D88, A2) | |
| P39 | Without a network speaker, Spotify Connect on the active device or one named in its settings | The output `spotify-connect` plays on a device a station names; there is no "the active device" | D3 (built 2026-12-07, not tried on a device) | |
| P40 | The heart saves the track that plays to the account's liked tracks, or takes it out; nothing for episodes, files and radio | `favourite.toggle` marks what plays, of any source, for the active profile (D66); nothing written to an account | C2 | |
| | **What plays next** | | | |
| P41 | `none`: the item alone. `album`: the rest of the album. Not set: the rest of the album, or the artist's top tracks for a single | `core.next`: `none`, `container`, `series`, `shuffle` | done but the top tracks (A1) | |
| P42 | `artist`: the artist's top tracks after the track; on an artist entry, a track of an album is followed by the rest of that album | `core.next: artist`: the tracks of the artist's first 10 albums (D205), written by the migration; on an artist's placement a track of an album is followed by its album, as in the PoC | done (C2), with the albums | |
| P43 | `group`: the next tracks, episodes and files of the same genre or collection, going round, 10 at most | `core.next: group`, written by the migration (D205) | done (C2) | |
| | **Network speaker** | | | |
| P44 | One speaker, found by its room or at a fixed address; commands to the group's coordinator; groups never changed | The Sonos plugin finds speakers and reads groups; the coordinator not checked | done; the group in F3 | |
| P45 | The speaker's state asked every 2 s, every 0.5 s while a start waits; the position never read | UPnP events of transport, volume and groups; the position read and progress kept | done | |
| P46 | Whatever plays on the speaker, started by anyone, shows on the now-playing key and obeys play, pause, next and volume; a play tile replaces it | A takeover is detected; what the other plays is not shown or controlled | D4 (F-SES-8) | |
| P47 | A failed call logged and the speaker looked for again at the next call | The connectivity service; tiles back without a restart | done | |
| | **Volume** | | | |
| P48 | Steps of 10, never above a ceiling (70 unless set); presses summed into one call | `volume.step` with `by`, a profile's `volume: { max }`, presses summed; ceilings by rule | done | |
| P49 | A volume set higher elsewhere is brought down to the ceiling by the next press on volume up | A press on volume up at or above the ceiling changes nothing | nothing | |
| | **Tiles** | | | |
| P50 | An emoji, an emoji over a label, text, or a picture (cover, artist, show, a file of the household's) with the label on a bar | Emoji, picture files, labels, the source's artwork | done; Spotify's covers C1 (D169) | |
| P51 | A small emoji in a picture's corner tells the kind (album, track, artist) | Badges exist; no badge of the kind | nothing | |
| P52 | Hand-drawn tiles in black and white, kept beside the configuration | Icons from PNG and JPEG files in the configuration's folder | done; F1 copies them | |
| P53 | Pictures fetched once and kept for ever | The cache, bounded and with a lifetime | done; Spotify's lifetime D90 | |
| | **Local media and radio** | | | |
| P54 | Local files served to the speaker over HTTP; only the title sent | The media listener; tags and embedded pictures | done | |
| P55 | A radio station's now-playing text "station: artist - song" over its picture | What a station says it plays, as the output's metadata | done | |
| | **Browser** | | | |
| P56 | The deck mirrored in a browser on the local network, its keys pressable; without a deck the only surface | The WebUI shows a copy of a surface; the API on the node's machine only until sign-in exists (0.5) | 0.5 (Q-06) | |
| | **Configuration** | | | |
| P57 | One YAML file read at the start; a change needs a restart | Layered YAML, checked with file and line, applied without a restart | done; the household's file F1 | |
| P58 | No profiles: one library, account and limit for everybody | Profiles, stations, the PIN | done; the household's profiles are the owner's to write with F1 | |
| | **Start and upkeep** | | | |
| P59 | Installed by a script that copies program, configuration and media; started in a terminal when the desktop opens; one growing log file | `jukeletd run`; no start at boot or installation in the repository | F3 (D93) | |
| P60 | The deck opened once at the start; unplugged, lost until a restart | The node takes an unplugged deck back | done; on Linux F3 | |
| P61 | Ways of working beside the program: adding a recording with its label and icon, keeping emoji apart, labelling a show's episodes | Outside the program | nothing; F1's documents may say how with Jukelet | |

What nothing plans, in short: an artist's top tracks and the entries of playlists the account follows and does not
own (a new app gets neither; the PoC's app still does, with no date for its end); taking one story out of today's
count and showing the story in its grace period; hiding a tile that cannot play; a loading tile; cover art and
scrolling text on the now-playing key; header tiles; the kind of an item as a mark on its picture; lowering a volume
above the ceiling at the next press; finding an item by its name when a screen is built; the household's ways of
working beside the program (P61). Decided otherwise by the owner: a story heard twice counts twice (D106 of
`plan-0.3.md`).
