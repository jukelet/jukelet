# Jukelet – Plan of milestone 0.4

> Working plan, written 2026-12-01. The scope and the exit criteria are those of [`roadmap.md`](roadmap.md),
> section 0.4; this document only orders the work. It is kept current: a pull request that finishes a row marks
> it, and a pull request that changes the order says why.

Milestone 0.4 is done in **stages**, as the earlier ones were ([`plan-0.3.md`](plan-0.3.md)). A stage is worked on
in one session of a coding agent, which starts from this document and from `AGENTS.md` and knows nothing else of
earlier sessions. Whatever a later stage needs to know is therefore written here or in the documents this one
points to, not left in a conversation.

0.4 is the milestone after which the reference household runs on Jukelet and the PoC is switched off. Two of its
criteria are not code: two weeks of use, and runs by hand against a real account.

## 1. Where 0.4 starts

This plan was written two milestones ahead, on 2026-12-01, while 0.2 was being built (`main` at `1e0704b`), from the
plans of 0.2 and 0.3 and not from the code. Its first session read `main` again on 2026-12-04 (at `ecce4d5`) and
corrected this section: the contract (`crates/jukelet-plugin-api/wit/plugin.wit`, version 0.8), the host, the core
and the simulators were read, with `plan-0.1.md`, `plan-0.2.md` and `plan-0.3.md` as they are now. Milestone 0.2 is
closed (row H3 of its plan). Of 0.3 the rows B5 (modes), D4 (what is said), G2 (the run by hand) and the rest of G1,
G3 and G4 were not done on that day; 0.4 starts beside them. The bullets say what is there.

- **From 0.2**: profiles, stations and the PIN; the behaviour cascade, rungs 1 to 9; one owned session per output,
  progress per profile and item, the queue in the core, series; gestures (short, long and double press), action
  sequences, "oops". Favourites are a profile's, kept as listener state (`jukelet_core::favourite`); nothing writes
  one back to a source, and the source contract has no function that could. `core.next` has `none`, `container`,
  `series` and `shuffle`; `artist` and `group` wait for a source that has artists (D32).
- **From 0.3**: rules with restrictions in the command gate (`play: deny`, `volume.max`, `explore: deny`, `unlock`),
  triggers, one-off actions, timers, counters, scenes, HTTP actions and webhooks, the rule templates; the time and
  connectivity services; the persistent cache of descriptions, artwork and listed nodes; the announcement service
  and the speech service; the tree provider port, screens made from nodes, configured trees, letter search;
  exploration governed by rules. Modes and rung 10 of the cascade are not built yet (row B5 of 0.3). Of row D4 of
  0.3 the spoken refusals are built (pull request #185, merged on 2026-12-04); "what's this?" and "what's this
  song?", which S-29 starts from, are not yet.
- **Content-policy flags**: the contract's `item.policy` has one flag, `no-overlap` (contract 0.7), which the
  simulated source can set (`Node::without_overlap`) and the announcement service obeys. "No alarm use", "metadata
  must be shown" and a cache lifetime are not in the contract; ADR 0015 names them, and the draft of `plugin-api.md`
  writes them (`no-alarm`, `metadata-required`, `cache-ttl-s`). Nothing in the core refuses a rule by a flag.
- **The cache's lifetime**: an entry lives 30 days after its last use (D43, D117) and is asked again behind what is
  shown. The contract gives no lifetime, so a source cannot shorten that (rows A3 and E3 of 0.3, "not done").
- **The request limiter** is a budget of the host for each source (`requests-per-second`, 10 unless written, D118):
  it counts the pages that exploration asks of a source's tree and of its containers, and playback is not counted
  and never waits. It has no priorities beyond that, and it counts calls of the plugin, not the requests the plugin
  makes of its service: a call that costs several requests there is one to the host. The contract's error
  `rate-limited(seconds)` exists, and the host does not read it: it is handled as any other failure.
- **The tree provider port** (ADR 0032, contract 0.6): `roots`, `child-nodes`, `entries` and `entries-by-prefix`,
  each paged with a cursor, offered beside `source` (`Source::tree()`, the world `tree-source-plugin`). A search is
  within one node, by the start of a word; a provider that cannot search answers `not-supported`, and the core then
  filters the node's listing, of which it reads at most 500 child nodes and 500 entries (row E4 of 0.3). A node has
  `explicit`, an item has not, and no restriction filters explicit entries (D123).
- **The simulated source** (`sdk/simulators`) has a fixed catalogue of folders and tracks with a kind, a picture,
  ancestors and `no-overlap`, and a tree of its folders. It has no accounts, no sign-in, no failure it can be told
  to give, no artists and no search of its own.
- **Outputs**: Sonos and the node's own output, driven by the node itself. An output declares the services whose
  URIs its device plays (`accepted-forms.services`), and a form may be a `service-uri`; Sonos declares none, and no
  source gives such a form. The core's resolution already matches forms against what a device accepts (ADR 0015);
  nothing shows the matrix of F-OUT-5.
- **Takeover**: a request that its output reports stopped away from its end is taken for a takeover, and the core
  does not take the speaker back (row D3 of 0.2); the simulated output can be told that someone else plays. The
  contract says nothing of what the other plays ("nothing is reported of what the other plays"), so the foreign
  session of F-SES-8 has nothing to show until the contract tells it.
- **Not there**: source accounts in what is built (the contract as built, the configuration that is read, the
  core; the draft of `plugin-api.md` has `accounts` and an account with every call of a source); the state
  "authorisation needed" (the contract's error `authorisation-needed` exists and nothing reads it); any source that
  signs in; any output that is driven through a service's API; foreign sessions; the item menu; pinning; a program
  in `tools/` that reads the PoC's configuration.
- **A long press** is bound per placement (F-ACT-15), and row D4 of 0.3 gives a tile without a binding "what's
  this?" on it (F-ACT-9). F-EXP-6 puts the item menu on a long press in exploration; E2 has to say which of the two
  a long press does there.
- **Open from 0.1**: D3, the right to open a Stream Deck on Linux. The plugin uses hidapi's `hidraw` backend
  written in Rust on Linux; it is built there by CI and has never been run there, and the repository has no udev
  rule (`CONTRIBUTING.md` only says that the right is needed). On 2026-12-01 the deck of the reference household was
  attached to a Linux machine on which the node has no right to the `hidraw` devices.
- **What is known of Spotify** is in `open-questions.md`, section 1.1, and `risks.md`, R-01 to R-05 and R-15, read
  on 2026-11-29 and again by row A1 on 2026-12-04.

What this changes in the rows, which are left as written and read with it:

- **B1** brings accounts to the contract and to the simulated source, which has neither; the error
  `authorisation-needed` is already there to be read.
- **C1** adds three flags and a lifetime to the contract, a new version of it, and makes the cache obey the
  lifetime; "the limiter of 0.3" does not count a service's requests or read `rate-limited`, so the row builds both:
  the plugin counts its own requests, and the host waits as long as `rate-limited` says.
- **C2** and **E1**: a search of the whole catalogue has no place in the port but a node of the plugin's own whose
  `entries-by-prefix` asks the service; "the start of any word" is what the core's filter does, not what a service's
  search promises.
- **D4** needs the contract to say what plays when it is not Jukelet's request.
- **D6** needs the flag "no alarm use" of C1, and S-29's "what's this song?" needs row D4 of 0.3.
- **F3** has no udev rule to start from.

The hardware pipeline is 0.5 (owner, 2026-12-01): 0.4 shows its hardware criteria once by hand, recorded in
section 4. No test in CI reaches Spotify; CI runs the scenarios against the simulated source (roadmap, 0.4).

## 2. Decisions the plan waits for

Only the owner decides these. A stage that depends on an open decision stops at it and asks. A decision number names
one decision in the whole project: a new one takes the number after the highest one in all of `docs/plan-*.md`, as
section 2 of `plan-0.3.md` says. D85 to D94 were numbered D47 to D56 until 2026-12-03, of which D47 to D49 were also
decisions of `plan-0.3.md`; none of them was decided then.

| No. | Decision | Recommendation | Needed by | State |
|---|---|---|---|---|
| D85 | The Spotify app and accounts the project develops and tests against. The PoC's app was made before 2026-02-11 and still has endpoints that a new household's app does not | A new app in development mode, so that the plugin meets what a new household gets, with the owner's Premium account as its owner and one further listed user as the test account, which S-21 needs as the second account. The owner makes both; client identifiers and tokens stay outside the repository, and tests use made-up ones | A2, G2 | open |
| D86 | Where the relay page of the sign-in is served (Q-03): the redirect address must be HTTPS and is fixed in every household's app | A static page under a domain of the project that the owner names, served from the repository's site; it reads the code from its address and hands it to the node the listener names, and keeps nothing. Until the domain exists, B2 builds the paste fallback alone, which needs no page | B3 | open |
| D87 | How a household registers its app, signs in and is told that a sign-in ran out, before the panel exists (0.5): the roadmap's "guided app registration" and S-19's notice name the panel | In 0.4 through the CLI and the API: `jukelet` walks through the registration with the values to paste and checks each step, starts the sign-in, and lists the notices; the panel shows the same in 0.5, as D31 settled for 0.2. Tokens are kept with the identity data (F-CFG-10), as the PINs are | B2 | open |
| D88 | How a Spotify item plays on a Sonos speaker: through the speaker's own Spotify service, started over UPnP, or through Spotify Connect, with the speaker as a Connect device. The roadmap asks for both paths; they differ in what must be set up, in how the position is read, and in what an announcement can restore (R-05, R-06) | A2 tries both on the reference speaker and records start time, position reading, takeover detection and restoring after a pause. The default per output is chosen from that record; the other path stays available by configuration | D2, D3 | open |
| D89 | Spotify on the node's own output through the official headless client (Q-11, R-15): a closed program that may not be redistributed, with a key per user and builds that expire after 90 days | A3 evaluates it as a check in `spikes/` and appends the result to R-15. An output plugin that drives it as an external program is built only if the owner then moves it into [1.0]; it is not part of 0.4's exit criteria | A3 | open |
| D90 | How long Spotify's metadata and artwork stay in the persistent cache: its terms allow "temporary caching" only, and S-16 wants library screens to look the same offline | The plugin states a lifetime with every item, as the content-policy flag asks; its length is proposed in C1 after the terms are read again in A1, and the owner chooses it | C1 | open |
| D91 | The criteria of 0.4's scenarios that name what 0.4 does not have | S-19's notice and "sign in again" through the CLI and the API (D87). S-21's question "this would stop the stream in Mia's room" on the WebUI and the protected session are 0.5; in 0.4 a second stream on a busy account is refused on the device with feedback, and the API says why. S-22's "can still be resumed by its owner" waits for suspended sessions (0.5). The roadmap's exit criteria are reworded so in G3 | G1 | open |
| D92 | Where the migration script for the PoC's configuration lives (C-16): it is used on one household and is not part of the product | A program in `tools/`, outside what is released, that reads the PoC's `config.yaml` and writes files of the `files` layer; its tests use a made-up configuration, never the household's | F1 | open |
| D93 | The node in the reference household: which machine, how it starts, and how the household returns to the PoC during the two weeks | The machine the deck is attached to; D3 of `plan-0.1.md` decided first, since the node must open the deck there; started by the system at boot under an account of its own; the PoC left installed and stopped, with one written command to bring it back. Defects are issues of the repository with a label, and "blocker" is the owner's word | F3, F4 | open |
| D94 | What of the PoC the household may lose on the day of the switch: F2 lists what the PoC does and Jukelet does not, among it what Spotify no longer gives a new app (for example an artist's top tracks) | The owner reads F2's list and marks each row "before the switch", "later" or "never"; only the first kind holds up F4 | F4 | open |

## 3. Stages

A row is one pull request unless the work shows it must be split. "Hardware" says whether the work needs a real
device or a real account; such runs need the owner's permission (`AGENTS.md`).

Order: A comes first, because its findings may change the rows after it. B1 needs nothing of 0.4; B2 needs B1 and
A1; B3 needs D86. C needs B2. D1 needs C1; D2 and D3 need D1 and A2; D4 needs D2 or D3; D5 needs D4 and B1; D6
needs D2 or D3. E1 needs C2; E2 needs E1. F1 and F2 need nothing of 0.4 and may come at any time; F3 needs D93; F4
needs everything the owner marked in D94. G is last.

### A. What is true today

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| A1 | Spotify's developer documentation, policy and terms read again, with the date: what changed since 2026-11-29 in `open-questions.md` 1.1 and in R-01 to R-05, and what that changes in this plan | no | yes (2026-12-04): read again and recorded in `open-questions.md`, section 1.1 ("Read again on 2026-12-04"), and in `risks.md`, R-01 to R-05 and R-15, each fact with its address and the day. Spotify published nothing since the first reading (the newest post is of 2026-08-13, the newest changelog page July 2026; policy and terms v10 still of 2025-05-15), and every fact recorded on 2026-11-29 stands, but one source: the criteria of extended quota are on the page of quota modes, not in the post R-01 named. What the first reading left out changes these rows. **B2**: PKCE without a client secret; the six months count from the sign-in and the token does not say when it was issued, so the plugin keeps that day with the tokens, and `invalid_grant` (400) at a refresh is "authorisation needed"; a refresh may return a new refresh token to keep; `GET /me` gives neither `product` nor `country` any more, so Premium and a place on the app's list show only as a 403 at the first request, which the guided registration must try; accounts are told apart by `account_id`. A loopback address may be registered without a port, which helps the CLI of D87 on the node's own machine only. **C1**: no batch requests, one request an item; the library's writes and checks are `/me/library` and `/me/library/contains` with URIs; a playlist's entries come only for playlists the account owns or collaborates on (403 otherwise), so a followed playlist of someone else is an item without a list; audiobooks exist in six markets, none of them the reference household's; two limits to obey, the rate limit with `Retry-After` and the developer account's quota (`QUOTA_EXCEEDED`, no size and no time of refilling published); policy II.4 and the compliance tips ask for attribution, a link back and artwork that is not cropped or changed, which a tile cannot give as it is drawn today (put to the owner with Q-01, see R-03). **C2**: search gives at most 10 a request up to an offset of 1000, an artist's albums 10 a request, and nothing promises a match on the start of a word, so letter search over the catalogue asks and then filters; a favourite is written back with `PUT /me/library`; "top tracks" is gone for a new app, so `core.next: artist` has the artist's albums to go on with. **D2**: nothing in Spotify's documents describes the speaker's own service; A2 finds it. **D3**: the reference speaker must be listed by `GET /me/player/devices` and not `is_restricted` for the path to exist, device identifiers may change, the order of player commands is not guaranteed, a start at a position is `position_ms` of the start itself, and each reading of the position is a request against the quota. **D90**: the terms give no time: "temporary", not "indefinitely", the newest data shown and older data deleted. Recommended to the owner: a lifetime of 24 hours stated by the plugin for descriptions and artwork, after which an entry is shown only while the service cannot be reached and for no longer than 30 days in all (D43), and is dropped when the account is removed. **A3**: Soloist's local API starts a URI and pushes the position, and has no authentication of its own. Not read: the older posts of the news list, Soloist's command-line, features and licences pages, the branding guidelines, the library's reference pages one by one; the pages were read through a tool that retells them |
| A2 | A check in `spikes/` on the reference speaker with the accounts of D85: a Spotify item started through the speaker's own service and through Connect; how the position is read on each and how exact it is; what the speaker and the Web API report when someone starts playback from the Spotify app; whether a paused item comes back at its position. Recorded in section 4; decides D88 | yes | |
| A3 | The official headless client evaluated (Q-11, R-15): installed by hand on a Linux machine, its local interface driven for play, pause, seek, volume and state; what its licence and its expiry mean for an image. The result appended to R-15; decides D89 | yes | |

### B. Accounts and authorisation (F-SRC-9, F-SRC-10; S-19)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| B1 | Source accounts and the state "authorisation needed": several accounts per source, chosen for a profile through the behaviour cascade; a source reports that an account needs a sign-in; its tiles get the badge, a press gives feedback and plays nothing, everything else works as before, and the tiles recover without a restart. The simulated source gets accounts and a sign-in that runs out, so that S-19 and S-21 run without Spotify | no | |
| B2 | The Spotify plugin's sign-in (R-01, D87): the household's app from the configuration, authorisation code with PKCE, the paste fallback, tokens with the identity data, renewal, the day the sign-in runs out known and told beforehand; several accounts | yes | |
| B3 | The relay page (D86): a static page of the project's site, with a test that it sends nothing anywhere but to the node named | no | |

### C. Spotify as a source (F-SRC-1; R-02 to R-04)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| C1 | The library and items: saved albums, followed artists, playlists, shows, audiobooks where the account has them; an item with its artwork and its content-policy flags (no overlap, no alarm use, metadata must be shown, cache lifetime, D90); requests through the limiter of 0.3, obeying the service's "retry after", playback before exploration; the source suite against recorded answers with made-up identifiers | no | |
| C2 | Search and the tree: the account's library as the source's native tree; `search` within the ten results a request gives, with paging and the cache; `core.next` with `artist` and `group` (D32); favourites written back to the account where the profile wants it | no | |

### D. Spotify playback (F-OUT-3, F-OUT-5, F-OUT-8, F-SES-8; S-21, S-22, S-29)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| D1 | The playable form of a service's item and the compatibility matrix (F-OUT-5): an output declares the forms it accepts, a Spotify item is playable where one matches, and `jukelet` shows the matrix of sources and outputs made from what is declared | no | |
| D2 | Spotify on Sonos through the speaker's own service, as A2 found it | yes | |
| D3 | The Spotify Connect output plugin (F-OUT-3): the account's devices as outputs, transport, volume and a start position through the Web API, the position asked within the request budget | yes | |
| D4 | Position reading and takeover detection on both paths (R-05), and foreign sessions (F-SES-8): the core compares what it started with what the output reports; playback started elsewhere is shown without a profile badge, pause and volume work within the acting profile's limits, nothing is written to progress or counters. S-22 passes as D91 reads it | yes | |
| D5 | Two rooms, two accounts (F-OUT-6, S-21): each profile's account from the cascade; a play that would stop another stream on the same account is refused with feedback, and the API says why | no | |
| D6 | Announcements over flagged content (S-29): over an item flagged "no overlap" the strategy is pause, announce, resume, also on an output that can duck; a rule that would play an item flagged "no alarm use" at a set time is refused when it is applied, with the reason | yes | |

### E. Exploring and pinning on the device (F-EXP-6; S-06)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| E1 | The Spotify library explored on the device with letter search: results narrow after each letter and match the start of any word; labels at once, cover art after; an artist shows albums as the cascade says for dynamic screens | no | |
| E2 | The item menu on a long press, for profiles that may pin, and "pin" (F-EXP-6): the item is placed on the chosen library screen by the placement rule, written as an override to the managed layer (ADR 0005). S-06 passes | no | |

### F. Replacing the PoC (C-16)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| F1 | The migration script (D92), as section 9 of `config-schema.md` describes it; `jukelet config check` accepts what it writes | no | |
| F2 | The parity list: what the PoC does, read from its code and from the household's use, against what Jukelet does, as a table in section 5 for D94 | no | |
| F3 | The node in the household (D93): the right to open the deck on Linux (D3 of `plan-0.1.md`), a build for the machine, start at boot, the state folder, the written way back to the PoC | yes | |
| F4 | Two weeks with the PoC switched off (exit criterion): the dates, the defects found and what became of each, in section 4. It ends when two weeks have passed without an open blocker | yes | |

### G. Closing the milestone

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| G1 | The scenarios as tests in demo mode against the simulated source, each test named after its scenario: S-06, S-19, S-21, S-22, S-29 as D91 reads them | no | |
| G2 | The same scenarios once by hand on the reference speaker and deck against the test account (exit criterion), recorded in section 4 | yes | |
| G3 | The documents: the roadmap (with D91) and `docs/README.md`, section 10 of `config-schema.md`, `plugin-api.md` with the contract as built, `risks.md` with what A1 to A3 found | no | |

## 4. Runs on the project's devices and accounts

Nothing recorded yet. A row marked "yes" under Hardware records here what was run, on which device and account
(named by its role, never by its address), on which date, and what was heard or seen.

## 5. What the PoC does and Jukelet does not

Filled by F2.
