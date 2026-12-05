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

On 2026-12-04 the owner took D86 to D94 as recommended and decided D85 otherwise; the State of each says what that
settles and what the rows A1, A2 and A3 still have to show.

| No. | Decision | Recommendation | Needed by | State |
|---|---|---|---|---|
| D85 | The Spotify app and accounts the project develops and tests against. The PoC's app was made before 2026-02-11 and still has endpoints that a new household's app does not | A new app in development mode, so that the plugin meets what a new household gets, with the owner's Premium account as its owner and one further listed user as the test account, which S-21 needs as the second account. The owner makes both; client identifiers and tokens stay outside the repository, and tests use made-up ones | A2, G2 | decided by the owner on 2026-12-04, not as recommended: for now the project develops and tests against the PoC's own app and account, whose credentials are on the reference household's machine ("użyj danych z PoC", use the PoC's data), not against a new app. What follows from it: that app was made before 2026-02-11 and still has endpoints that a new household's app does not get, so what a new app gets is known only from the reading of row A1 until a new app exists, and the plugin is built to that reading, not to what the PoC's app answers; there is no second listed account yet, which the run by hand of S-21 (G2) needs. No credential, account name or address goes into the repository |
| D86 | Where the relay page of the sign-in is served (Q-03): the redirect address must be HTTPS and is fixed in every household's app | A static page under a domain of the project that the owner names, served from the repository's site; it reads the code from its address and hands it to the node the listener names, and keeps nothing. Until the domain exists, B2 builds the paste fallback alone, which needs no page | B3 | decided by the owner on 2026-12-04: as recommended |
| D87 | How a household registers its app, signs in and is told that a sign-in ran out, before the panel exists (0.5): the roadmap's "guided app registration" and S-19's notice name the panel | In 0.4 through the CLI and the API: `jukelet` walks through the registration with the values to paste and checks each step, starts the sign-in, and lists the notices; the panel shows the same in 0.5, as D31 settled for 0.2. Tokens are kept with the identity data (F-CFG-10), as the PINs are | B2 | decided by the owner on 2026-12-04: as recommended |
| D88 | How a Spotify item plays on a Sonos speaker: through the speaker's own Spotify service, started over UPnP, or through Spotify Connect, with the speaker as a Connect device. The roadmap asks for both paths; they differ in what must be set up, in how the position is read, and in what an announcement can restore (R-05, R-06) | A2 tries both on the reference speaker and records start time, position reading, takeover detection and restoring after a pause. The default per output is chosen from that record; the other path stays available by configuration | D2, D3 | decided by the owner on 2026-12-04: as recommended; the default per output is chosen from the record of A2 |
| D89 | Spotify on the node's own output through the official headless client (Q-11, R-15): a closed program that may not be redistributed, with a key per user and builds that expire after 90 days | A3 evaluates it as a check in `spikes/` and appends the result to R-15. An output plugin that drives it as an external program is built only if the owner then moves it into [1.0]; it is not part of 0.4's exit criteria | A3 | decided by the owner on 2026-12-04: as recommended; whether the plugin is built is asked again with the result of A3 |
| D90 | How long Spotify's metadata and artwork stay in the persistent cache: its terms allow "temporary caching" only, and S-16 wants library screens to look the same offline | The plugin states a lifetime with every item, as the content-policy flag asks; its length is proposed in C1 after the terms are read again in A1, and the owner chooses it | C1 | decided by the owner on 2026-12-04: as recommended; the length is the owner's to choose from what C1 proposes (row A1 recommends 24 hours) |
| D91 | The criteria of 0.4's scenarios that name what 0.4 does not have | S-19's notice and "sign in again" through the CLI and the API (D87). S-21's question "this would stop the stream in Mia's room" on the WebUI and the protected session are 0.5; in 0.4 a second stream on a busy account is refused on the device with feedback, and the API says why. S-22's "can still be resumed by its owner" waits for suspended sessions (0.5). The roadmap's exit criteria are reworded so in G3 | G1 | decided by the owner on 2026-12-04: as recommended |
| D92 | Where the migration script for the PoC's configuration lives (C-16): it is used on one household and is not part of the product | A program in `tools/`, outside what is released, that reads the PoC's `config.yaml` and writes files of the `files` layer; its tests use a made-up configuration, never the household's | F1 | decided by the owner on 2026-12-04: as recommended |
| D93 | The node in the reference household: which machine, how it starts, and how the household returns to the PoC during the two weeks | The machine the deck is attached to; D3 of `plan-0.1.md` decided first, since the node must open the deck there; started by the system at boot under an account of its own; the PoC left installed and stopped, with one written command to bring it back. Defects are issues of the repository with a label, and "blocker" is the owner's word | F3, F4 | decided by the owner on 2026-12-04: as recommended |
| D94 | What of the PoC the household may lose on the day of the switch: F2 lists what the PoC does and Jukelet does not, among it what Spotify no longer gives a new app (for example an artist's top tracks) | The owner reads F2's list and marks each row "before the switch", "later" or "never"; only the first kind holds up F4 | F4 | decided by the owner on 2026-12-04: as recommended |
| D165 | Whether the migration (F1) writes the PoC's Spotify items into the documents before the program has a Spotify source. `jukelet config check` accepts `{ source: spotify, uri }` and a source `spotify` today, since it does not know a node's plugins; a node refuses the whole configuration for a plugin it does not have | Not yet: the documents hold what a node applies today, so that the household's files, stations and limit can be tried on a node before Spotify is there, and the Spotify items are kept in `migration-pending.yaml.txt` in the form the documents will take. `--spotify write` writes them into the documents instead. When row C2 is done the default turns to `write` and F1's program learns the forms that C1 and C2 fix (item overrides, `core.next`) | F1, F3 | open: built in the night of 2026-12-04/05 as recommended, ahead of the owner's decision, since he asked that the work go on through the night; the owner confirms or reverses it, and reversing changes one default of the tool (`--spotify`) |

The rows below were added on 2026-12-04 and 2026-12-05 by the session of rows A1, B2 and C1.

| No. | Decision | Recommendation | Needed by | State |
|---|---|---|---|---|
| D168 | Q-01 again: row A1 found clauses that were not before the owner on 2026-11-29: the policy's III.5 (no product "integrated with streams or content from another service"), the second sentence of III.8 (people known or suspected to be children are to be blocked), and the terms' licence "on Approved Devices" (`risks.md`, R-03) | Keep Q-01's "comply by construction"; the owner reads the three clauses and says whether the Spotify plugin stays in the project's repository and releases as planned. Nothing of B or C changes meanwhile | C1, G3 | open – awaits the owner |
| D169 | Spotify's cover art on a tile: a tile cuts the cover to the key and draws badges and the label's bar over it, and a key has no link back; the compliance tips say "do not modify, crop or adjust artwork", the policy asks for attribution and a link back (II.4) | A flag of the contract with the others of C1, "artwork as given": the core draws such a picture whole, scaled and not cut, with marks beside it and not over it; the link back and the attribution are shown where there is a page (the WebUI, 0.5) | C1 | open – awaits the owner |
| D170 | What a long press does on an item's tile in exploration: row D4 of 0.3 speaks the tile's name (F-ACT-9), and F-EXP-6 opens the item menu there | The item menu for a profile that may pin, with "what's this?" as its first entry; the spoken name for every other profile | E2 | open – awaits the owner |
| D171 | What the plugin does with what only an app made before 2026-02-11 still gets (an artist's top tracks, the entries of playlists the account does not own), now that the project tests against such an app (D85) | Build to what a new app gets and never call the older endpoints, so that the reference household sees what every household will; `core.next: artist` goes on with the artist's albums | C1, C2 | open – built in the night of 2026-12-04/05 as recommended, ahead of the owner's decision, since he asked that the work go on through the night; the owner confirms or reverses it. Reversing costs the calls of the older endpoints and their fixtures in `library`, which are added; nothing built is taken out |
| D172 | Who builds what C1 found missing under it: the host waiting as long as a source's `rate-limited` says, and a count of the requests a plugin makes of its service (section 1) | A row of its own before C1, since every later source of a service needs both; the Spotify client of B2 already waits out a 429 by itself | C1 | open – awaits the owner |
| D173 | The redirect address a household registers for its app while there is no relay page (D86). The service takes HTTPS, or plain HTTP to `127.0.0.1` or `[::1]`, and nothing else | `http://127.0.0.1:8721/jukelet`, the plugin's default, which the configuration may replace with the relay page's address later. Nothing listens there on the listener's phone or computer: the browser cannot open the page and keeps the address, which the listener pastes to the node. Against: a browser's error page is an odd place to be sent to. For: no domain, no certificate, and the code is worth nothing without the verifier on the node | B2 | open – built in the night of 2026-12-04/05 as recommended, ahead of the owner's decision, since he asked that the work go on through the night; the owner confirms or reverses it. Reversing costs one constant, `sign_in::REDIRECT`, and its tests; a household that registered the address with its app registers the new one (none has yet) |
| D174 | Which scopes a sign-in asks for. A sign-in holds for the scopes it was made with, so a scope added later costs every household a new sign-in | Those the rows C and D need, asked once: playback state read and changed, playback position, library read and changed, follows read and changed, private and collaborative playlists read. Not asked: e-mail and subscription (`GET /me` no longer gives them), changing playlists | B2 | open – built in the night of 2026-12-04/05 as recommended, ahead of the owner's decision, since he asked that the work go on through the night; the owner confirms or reverses it. Reversing costs the list `sign_in::SCOPES` and its test; every account that signed in signs in again (none has yet) |
| D175 | When a sign-in is said to end: the service says "6 months" and gives no date | Counted as 180 days from the sign-in, so that the node never names a later day than the service; said to end soon 21 days before; on and after the day the tokens are still used until the service refuses them | B2 | open – built in the night of 2026-12-04/05 as recommended, ahead of the owner's decision, since he asked that the work go on through the night; the owner confirms or reverses it. Reversing costs two constants in `tokens`, `SIGN_IN_HOLDS` and `SOON`, and the tests that name the days |
| D176 | How many requests the plugin sends of its own accord. The service publishes neither the size of its rate limit nor of a quota, only the window of 30 seconds | Ceilings of the plugin's own for one app, counted over 30 seconds: 30 requests in all, of which 20 for exploration, so that ten are always left for playback; a request over a ceiling is not sent and is answered `rate-limited`. The numbers are a first guess, to be set from what A2 and the reference household show; the configuration may get a key for them in B2's second step | C1 | open – built in the night of 2026-12-04/05 as recommended, ahead of the owner's decision, since he asked that the work go on through the night; the owner confirms or reverses it. Reversing costs the two numbers of `limits::Budget::default` and the tests that count against them |
| D177 | Audiobooks: the contract has no kind for an audiobook or a chapter, and the service does not tell an app which market an account is in, so the plugin cannot know whether the account has audiobooks (six markets, none the reference household's) | Until the contract changes with C1, an audiobook is described as an album and a chapter as a numbered track; the kinds `audiobook` and `chapter` come with that change if the owner wants behaviours of their own for them. The shelf "Audiobooks" is shown only when the household's configuration says so, off unless said | C1 | open – built in the night of 2026-12-04/05 as recommended, ahead of the owner's decision, since he asked that the work go on through the night; the owner confirms or reverses it. Reversing costs the builders of an audiobook and a chapter in `library` and the switch `with_audiobooks`; the items keep their identifiers |
| D178 | A playlist that holds a track many times: the contract lists an item once ("page without gaps or repeats"), and the service gives a page of a playlist without saying what the pages before held. The plugin leaves a repeated track out only while it remembers the entries before (15 minutes after their last use), so a later page asked for alone may list a track that an earlier page listed. The suites pass because they read the pages in order | Read the entries before again when they are forgotten: one request for every 50 entries, a few at each try with `timeout` meanwhile, so the listing never repeats and a page deep in a long playlist, asked for alone, comes after seconds or, beyond the ceilings of D176, after a wait. Not recommended: an identifier with the entry's place for a repeated track, which changes when the playlist is edited, so a favourite or a kept position of that entry is lost, and which still needs the entries before to know which one is repeated; such an identifier for every entry, which makes a track in a playlist another item than the same track in its album, with favourites and progress of its own; changing the contract to allow a listing to repeat an item | C1 | open – the behaviour above was built in the night of 2026-12-04/05 ahead of the owner's decision, since he asked that the work go on through the night, and differs from the recommendation: it costs one request a page. The owner confirms or reverses it. Reversing costs the reading of the entries before in `library::entries` and its tests; the remembered entries and the resuming of a try are there already |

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
| B2 | The Spotify plugin's sign-in (R-01, D87): the household's app from the configuration, authorisation code with PKCE, the paste fallback, tokens with the identity data, renewal, the day the sign-in runs out known and told beforehand; several accounts | yes | partly (2026-12-04), the plugin's side, before B1: the crate `plugins/spotify` with the sign-in by authorisation code and proof key (`pkce`, `sign_in`), the paste fallback as the only way in (the whole redirected address, checked against the sign-in's state, or the code alone; the redirect address of D173), the tokens of an account with the day of its sign-in and how it stands (holds, ends within 21 days, due after 180; D175) behind the port `TokenStore`, which keeps one text for an account as the identity data keeps a secret, and the client of one account (`client`): the code changed for tokens without a client secret, an access token renewed a minute before its end and once after a 401, a new refresh token kept when the service gives one, `invalid_grant` taken as a sign-in that ran out or was taken back and the tokens forgotten, a 429 waited out with `Retry-After` and `QUOTA_EXCEEDED` told apart, a 403 said as the service refusing the account, `GET /me` as the first call with `account_id`. The host's HTTPS client has `exchange`, which gives the status, headers and body of an answer. Tests against stand-ins for the service's two hosts on this machine, through the node's client, with made-up identifiers. Not done, step 2 after B1: accounts from the configuration, the plugin built into `jukeletd`, tokens in `identity.json`, "authorisation needed" through what B1 builds, the registration and the notices of D87 in the CLI and the API. Not verified: nothing was tried against the service; a real sign-in needs the owner at a browser. The words of the service's 403 and where a quota's `reason` stands in the body are not in its documents, so both are read as the client found fit. Reviewed on 2026-12-05, and the nine findings and the smaller ones fixed in further commits: tokens the service gave outlive a store that fails; only `invalid_grant` ends a sign-in, a second 401 does not; a sign-in whose tokens came is finished whatever the question after it meets; a 429 of the token endpoint is a wait, and a wait is shared by the accounts of one app (`limits`), is at most a day and is not ended by a sign-in; kept tokens that cannot be read ask for a sign-in; the pasted address is compared as a browser writes it, and a redirect address with a query of its own is refused; no answer is shown with its body. Reviewed again on 2026-12-05 with the library, and fixed in further commits: a wait with more left than a day, which only a clock set back leaves, is dropped; after the Web API refuses a token just given it is left alone for the account for a minute, for playback too, since every try would cost a renewal: the client says it as a failure of its own (`TokenRefused`, with the seconds left), which the contract carries as `unreachable` and not as `authorisation-needed`, because the refresh token was just taken and a new sign-in would change nothing; and requests to the token endpoint are counted with the app's; a sign-in the service ended is ended also when the store cannot forget its tokens; a redirect address is compared without the port of its scheme, and a host with a misplaced bracket is refused. A client is a handle that can be cloned, one client for an account, and holds no lock across a request. Reviewed a third time on 2026-12-05: a renewal that is under way while someone signs in or out is neither kept nor taken as the end of the new sign-in (the client compares its generation, which changes together with the tokens). For step 2: the source does not say when renewed tokens are in memory only (`Client::not_kept`); the host asks for it and tells the household, with the notices of D87 |
| B3 | The relay page (D86): a static page of the project's site, with a test that it sends nothing anywhere but to the node named | no | |

### C. Spotify as a source (F-SRC-1; R-02 to R-04)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| C1 | The library and items: saved albums, followed artists, playlists, shows, audiobooks where the account has them; an item with its artwork and its content-policy flags (no overlap, no alarm use, metadata must be shown, cache lifetime, D90); requests through the limiter of 0.3, obeying the service's "retry after", playback before exploration; the source suite against recorded answers with made-up identifiers | no | partly (2026-12-05), the plugin's side, against contract 0.8 and before B1: `library` reads the account's shelves (saved albums, followed artists, playlists, shows, audiobooks, liked songs) and the service's items through the endpoints a new development-mode app gets (D171), one request an item, lists in pages of at most 50 (an artist's albums 10), and describes them as the contract's items: an album's tracks and a show's episodes inside their container and with its picture, a track or an episode the service marks as not playable listed without a form, a playlist that the account neither owns nor collaborates on as an item that cannot be opened, a track a playlist holds twice once as far as the entries before it are remembered (a page asked for alone costs one request and may repeat such a track, which the contract's "without repeats" does not allow: D178), artwork by the address of the widest picture, `no-overlap` on every item of the service, a track and an episode played by a service URI. The shelves are the source's roots and the nodes of its tree (ADR 0032). The source asks on one worker thread of its own, one question at a time and at most 32 waiting, and answers `timeout` meanwhile; a panic around a request costs that question only, and a source that is dropped asks nothing after the request under way; it remembers answers in memory for 15 minutes and a failure for a minute, and drops all of it when the account may have changed (a sign-in, a sign-out). The clients of one app count their requests over 30 seconds against ceilings of the plugin's own, exploration below playback (D176), and obey the service's `Retry-After`. The source suite and the tree suite pass against answers written by hand from the reference pages (read 2026-12-05), with made-up identifiers; they are not recorded from the service. The suites pass too through the worker with the default ceilings, asked as the host asks: again after `timeout`, and after the wait of `rate-limited`. A list whose pages hold nothing to show is answered `timeout` after five requests and gone on with at the next try, not cut short. Waits for B1, which changes the contract too: the flags "no alarm use", "metadata must be shown" and "artwork as given" (D169), the cache lifetime (D90), kinds for an audiobook and a chapter (D177), the host waiting as `rate-limited` says (D172), the source linked into `jukeletd` with accounts from the configuration. Not verified: anything against the service; whether `GET /episodes/{id}` answers 404 for a chapter; the order the service lists a show's episodes in; the reference pages name no 404, so "no such item" is read from 400 and 404 |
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
| F1 | The migration script (D92), as section 9 of `config-schema.md` describes it; `jukelet config check` accepts what it writes | no | yes: `tools/poc-migration`, a member of the workspace that is not released, as `tools/boundary-check` is (ADR 0019); what becomes what is in `config-schema.md`, section 9. Carried over: the main screen's keys, genres and collections as screens, local files, radio stations, icons and the household's own pictures (copied with `--pictures-from`), `continue: none`, the daily limit as a rule of `daily-count-limit` with its grace period, its words and their recording, the volume ceiling and step, the speaker and the deck. The limit's number, the speaker and the rest of what the PoC keeps outside `config.yaml` are options of the program. Kept in `migration-pending.yaml.txt` and listed in the report, each with its reason: Spotify's items and the limit's Spotify items (B2 to C2; D165); entries written by name only, which the program does not look up (P8; C2); overrides of tracks and episodes (C1); the artist settings (C1, E1; top tracks D94); `continue: group` and `artist` (C2, D32) and `album` (D94); the album or the artist's tracks that follow a track without `continue` in the PoC (P41; D94); the account's lists and favourites (C2, E1); pictures at an address (no row). The program reads what it wrote with the code of `jukelet config check` before a file is put in its place, and writes no file of the PoC. The tests use a made-up configuration. Run once on the household's own configuration, outside the repository: `jukelet config check` accepted the result with Spotify's items pending and with them written |
| F2 | The parity list: what the PoC does, read from its code and from the household's use, against what Jukelet does, as a table in section 5 for D94 | no | yes (2026-12-04): section 5 has 61 rows, read from the PoC's code and configuration without running it, each with what Jukelet does today and the row that plans the rest, and an empty column for the owner's mark. 12 rows have something that nothing plans; the paragraph under the table names them. Not done: the household's use was read from the configuration, not asked of the household, so a habit that leaves no trace in it is not in the list; "done" was not tried against the household's configuration |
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

Row F2, written on 2026-12-04 from the PoC's code and configuration as they were that day (its `main` at `c7c5177`)
and from `main` of this repository at `ecce4d5`; the PoC was read and not run. It lists what the PoC does for the
household, also where Jukelet already does it, so that the owner sees the whole. "Jukelet today" names the row of
a plan that built it; "done" was read in the plans and not tried against the household's configuration, which F1 and
F3 do. "A1" is what row A1 found a new development-mode app does not get. The household is described by kinds and
numbers only. Its configuration has nine screens of the kind the PoC calls genres: stories (single episodes,
local files, tracks and collections of them, with the daily limit), children's songs, several of music by artist,
radio stations, and podcasts.

The last column is the owner's (D94): "before the switch", "later" or "never". Only rows marked "before the
switch" hold up F4. It is empty until the owner fills it; rows that are done need no mark.

| No. | What the PoC does | Jukelet today | Planned in | The owner's mark (D94) |
|---|---|---|---|---|
| | **Keys and actions** | | | |
| P1 | A press acts when the key goes down; there is no long or double press | Short, long and double press, bound per placement (F-ACT-7, F-ACT-15; row E1 of 0.2) | done | |
| P2 | Fixed keys on the main screen: previous, play and pause, next, volume down and up, the heart, and three keys that open lists of the account (liked tracks, followed artists, playlists) | `playback.previous`, `playback.play-pause`, `playback.next`, `volume.step` and `favourite.toggle` in template slots or on placements, wherever the household puts them (rows C2 and C9 of 0.1, D3 and G1 of 0.2). The three lists need Spotify | the keys done; the lists C1, C2 | |
| P3 | Next and previous skip on the speaker within what was queued there; both do nothing while a radio station plays | They move through the core's queue (row D3 of 0.2), which is the same for every source and output | done; for Spotify items D2, D3 | |
| P4 | A tile that plays one Spotify track or one episode, written by its identifier | No Spotify source | C1 | |
| P5 | A tile that plays a radio station (plain HTTP only) or a local file | Radio stations and a directory of them, HTTPS through the stream proxy; local files with tags and embedded pictures (rows C3 to C5 of 0.1) | done | |
| P6 | A tile that opens a collection of entries written in the configuration, which may hold collections (29 entries at most, the rest dropped) | A placement opens a screen; static and smart collections; lists are paged (rows B1 of 0.1, C3 and G2 of 0.2) | done | |
| P7 | An artist tile: by its settings it plays the artist's top tracks in place, or opens the artist's screen and plays them, or only opens the screen | `core.on-enter` (`list` or `play`) for containers (row C3 of 0.2). No source has artists | C2; the top tracks themselves: nothing plans them, a new app does not get them (A1) | |
| P8 | An entry written by name only is found by a search of Spotify when its screen is built, the first hit taken | Items are written by their identifiers | F1 may look the identifiers up once (to be said in its row); at run time nothing plans it | |
| P9 | Presses are worked off one at a time; a second press of the same key while its action waits is dropped; a play tile is ignored while another start waits for the speaker | A second press on a starting tile is dropped (D15 of 0.1) | done | |
| | **Screens and navigation** | | | |
| P10 | Main screen → genre → artist → album; genre → show → episodes; genre → collection; the account's lists from the main screen | Screens, nested screens and lists of containers; trees of sources explored (0.1 B1, 0.2 C3, 0.3 E1 to E4) | the Spotify levels C1, C2, E1 | |
| P11 | Back on the first key of every screen but the main one, through a history of ten screens; no home key | `nav.back` and `nav.home` with a history (row B1 of 0.1) | done | |
| P12 | Paging with two arrow keys, 29 entries a page on the 8 × 4 deck | `nav.previous-page`, `nav.next-page`; layouts for any grid (rows B2, B3 of 0.1) | done | |
| P13 | While a screen is being built the deck shows a "loading" tile; if building fails, the main screen | A node of a tree opens with its labels at once and its pictures after, from the cache while the source is slow (row E3 of 0.3). No loading tile | done differently; a loading tile: nothing plans it | |
| P14 | The now-playing key on the main screen: the cover, a play or pause sign, and "artist - track" scrolling across; read again every 2 s | The now-playing widget as a slot or a placement (row B5 of 0.1), fed by the output's events; it shows no artwork yet (row A3 of 0.3, "not done"). Scrolling of a long text was not found in what the plans record as built (F-TILE-2 is [1.0]) | artwork and scrolling: nothing of 0.4 plans them | |
| P15 | An hourglass over the pressed tile until the speaker plays, 20 s at most | The busy indicator, 15 s, then feedback that the start did not play (row B5 and D15, D18 of 0.1) | done | |
| P16 | A tile that cannot play is hidden: radio and files without a network speaker, a file that is missing, a genre with nothing playable | Such a tile stays and gets the badge "unavailable" or "offline" (rows B4 of 0.1 and A2 of 0.3) | built otherwise; hiding: nothing plans it | |
| P17 | An episode that Spotify marks as not playable keeps its tile with a warning badge and does nothing | The badge "unavailable" exists; no Spotify source | C1 (R-04) | |
| P18 | The artist's screen: up to 10 albums and up to 10 top tracks under two header tiles, a "play the artist" tile, an emoji in place of a track's cover where the configuration says so | Overrides of label and icon per item (`items`, row C1 of 0.2); lists of a container's entries | albums C2; top tracks: nothing plans them (A1); header tiles: nothing plans them | |
| P19 | The album's screen: its tracks, one tile each, not paged | Lists of a container's entries, paged (row C3 of 0.2) | C1 | |
| P20 | A show's screen: its first 30 episodes, each with a label, an emoji or a picture of the household's own, or hidden | Overrides of label and icon per item and `core.hidden` (row C1 of 0.2); podcasts from RSS feeds with every episode (row G3 of 0.2) | Spotify shows C1; the same show from its RSS feed is there today, where it has one | |
| P21 | Liked tracks as a paged list of text tiles, sorted by artist within a page; a newly liked track shows after a restart | A profile's favourites of any source, as a collection (`favourites-of`, row G2 of 0.2), shown at once | done for Jukelet's favourites; the account's liked tracks C1 | |
| P22 | Followed artists, sorted by name, paged; the account's playlists, paged, a playlist opening its tracks or starting at once | No Spotify source | C1, C2; a playlist the account follows and does not own has no list of tracks for a new app (A1) | |
| | **Limits** | | | |
| P23 | A daily number of stories for the genres marked so (0 to 50; 0 closes the genre all day; none is no limit) | The template `daily-count-limit` (D146 of 0.3, row B4a), for any items and types the household names | done | |
| P24 | Each different story counts once a day; a story played again does not count again | Every listening counts, a repeat too (D106 of 0.3, decided by the owner) | decided otherwise | |
| P25 | A story counts only after a grace period (60 s unless set, up to 600 s); one replaced before that is a slip and does not count | `grace` of the counter, 60 s in the template, measured in audible time (D107 of 0.3, row B3) | done | |
| P26 | At the limit the whole genre closes until midnight: its tile and every tile in it show a moon, a press dims the tile for 2 s and plays nothing | Denied items and screens whose items are all denied show 🌙, and a press is refused with feedback (D145 of 0.3, row B4a) | done | |
| P27 | The count is kept in a file and survives a restart when the saved date is the system's date | Counters in the node's state, on the household date of the time service, also without a network (rows A1, A4, B3 of 0.3; S-16, S-27) | done | |
| P28 | A page for parents on the local network, without a password: the limit and the grace period set, today's stories listed, one taken out of the count, the count reset, the story still in its grace period shown | `rules.explain` and `counters.reset` through the API and the CLI on the node's own machine (D108 of 0.3); the limit is changed in the configuration, applied without a restart. No page, and no taking one story out of the count | the panel is 0.5; taking one story out and showing the pending one: nothing plans them | |
| P29 | No limit by time of day or by time listened | `daily-time-limit`, `quiet-hours`, `volume-ceiling-by-time`, `sleep-timer` (row B4 of 0.3) | done; the PoC has none | |
| | **Sleep, quiet hours, brightness** | | | |
| P30 | None: no sleep timer, schedule, dimming or screen saver | Rules and templates of 0.3; a station's brightness and dimming after inactivity (row D-5 of 0.1) | nothing to match | |
| | **Voice** | | | |
| P31 | One recorded message, "enough stories for today", made ahead with a speech program, played on a refused press when the speaker is silent and not more often than every 10 s; otherwise only the moon | Recorded utterances and voices (row D3 of 0.3); announcements over what plays (row D2 of 0.3). The spoken message of a refusal is row D4 of 0.3 (pull request #185, merged on 2026-12-04). A guard against repeating a message was not checked | D4 of 0.3 | |
| P32 | Nothing else is spoken; labels for episodes are written by hand after listening to them | "What's this?" and "what's this song?" are row D4 of 0.3 | D4 of 0.3 | |
| | **Spotify** | | | |
| P33 | One account for the whole household, signed in once in a terminal: the address printed, the redirected address pasted back; the token kept in a file beside the program | No sign-in | B1, B2 (the paste fallback), B3 | |
| P34 | Six scopes: playback state read and changed, library read and changed, followed artists, playback position | – | B2 chooses the scopes | |
| P35 | The app was registered before 2026-02-11 and uses endpoints a new development-mode app does not get: an artist's top tracks, the old calls that save a liked track, take it out and check it, and, going by the name of its library's call, a playlist's `/tracks`. Its searches ask for 10 results, which is the new maximum | – | C1, C2 use what a new app gets (A1): `/me/library`, a playlist's `/items`; top tracks: nothing | |
| P36 | Catalogue calls, one item a request, none in batches: an artist, an artist's albums, an album and its tracks, a track, a show and its episodes, an episode | – | C1 | |
| P37 | A market set in the program's settings is sent with catalogue calls | – | C1; with a user's token the account's country counts (A1) | |
| P38 | On a network speaker every Spotify item is started through the speaker's own Spotify service, by a share link put into the speaker's queue; the Web API's player is not used | Sonos declares no service | D2 (decision D88, row A2) | |
| P39 | Without a network speaker the program plays through Spotify Connect on the active device or on one named in its settings | No Connect output | D3 | |
| P40 | The heart saves the track that plays to the account's liked tracks, or takes it out; it does nothing for episodes, files and radio | `favourite.toggle` marks what plays, of any source, for the active profile (row G1 of 0.2, D66); nothing is written to an account | C2 ("written back where the profile wants it") | |
| | **What plays next** | | | |
| P41 | `none`: the item plays alone. `album`: the rest of the album from the track. Not set: the rest of the album, or the artist's top tracks for a single | `core.next`: `none`, `container`, `series`, `shuffle` (D32 of 0.2) | done but for the top tracks, which nothing plans (A1) | |
| P42 | `artist`: the artist's top tracks after the pressed track | – | C2 (`artist`), with what a new app gets: the albums | |
| P43 | `group`: the next tracks, episodes and files of the same genre or collection, going round, 10 more at most | – | C2 (`group`, D32) | |
| | **Network speaker** | | | |
| P44 | One speaker, found by its room's name or at a fixed address; commands go to its group's coordinator; groups are never changed | The Sonos plugin finds speakers and reads groups (rows C7, C8 of 0.1). Whether a command goes to the coordinator of a group was not checked | done; the group to be tried in F3 | |
| P45 | The speaker's state is asked for every 2 s on the main screen and every 0.5 s while a start waits; the position is never read | UPnP events of transport, volume and groups; the position read and progress kept (rows C8 of 0.1, B of 0.2) | done | |
| P46 | Whatever plays on the speaker, started by anyone, is shown on the now-playing key and obeys play, pause, next and volume; a play tile replaces it | A request that someone else replaced is taken for a takeover; what the other plays is not shown or controlled | D4 (F-SES-8) | |
| P47 | A failed call is logged and the speaker looked for again at the next call; nothing is tried twice | The connectivity service, sources and outputs asked again, tiles back without a restart (row A2 of 0.3) | done | |
| | **Volume** | | | |
| P48 | Steps of 10, never above a ceiling (70 unless set); presses are summed into one call | `volume.step` with `by`, a profile's `volume: { max }`, presses summed (row C2 of 0.1); ceilings by rule (row B1 of 0.3) | done | |
| P49 | A volume set higher elsewhere is brought down to the ceiling by the next press on volume up | A press on volume up at or above the ceiling changes nothing (row C2 of 0.1) | nothing plans it | |
| | **Tiles** | | | |
| P50 | A tile is an emoji, an emoji over a label, text alone, or a picture (cover, artist's photo, a show's art, or a file of the household's) with the label on a bar at its bottom | Emoji, picture files, labels, the source's artwork (rows B4 of 0.1, A3 of 0.3) | done; Spotify's covers C1, with the tip on artwork to weigh (A1, R-03) | |
| P51 | A small emoji in a corner of a picture tile says what kind of thing it is (album, track, artist) | Badges exist; a badge of the kind was not found | nothing plans it | |
| P52 | Hand-drawn tiles in black and white, kept as pictures beside the configuration | Icons from PNG and JPEG files in the configuration's folder (row B4 of 0.1) | done; F1 copies them | |
| P53 | Pictures fetched once and kept for ever in a folder of the user's | The cache, bounded and with a lifetime (rows A3, E3 of 0.3) | done; Spotify's lifetime D90 | |
| | **Local media and radio** | | | |
| P54 | Local files served to the speaker over HTTP from a media folder; only the title is sent | The media listener (row C3 of 0.1); tags and embedded pictures | done | |
| P55 | A radio station's now-playing text is "station: artist - song" from the stream, over the station's picture from the configuration | What a station says it plays, as metadata of the output (rows C4, C8 of 0.1) | done | |
| | **Browser** | | | |
| P56 | The deck is mirrored in a browser for anyone on the local network, and its keys can be pressed there; without a deck the browser is the only surface | The WebUI shows a copy of a surface and the demo runs in a browser; the API listens on the node's own machine only until sign-in exists (0.5) | 0.5 (remote and virtual surfaces, Q-06) | |
| | **Configuration** | | | |
| P57 | One YAML file read at the start; a change needs a restart; mistakes stop the start with a message | Layered YAML, checked with file and line, applied without a restart (rows A1 to A6 of 0.1) | done; the household's file F1 | |
| P58 | No profiles: one library, one account and one limit for everybody | Profiles, stations, the PIN (0.2) | done; what the household's profiles are is the owner's to write with F1 | |
| | **Start and upkeep** | | | |
| P59 | Installed by a script that copies the program, the configuration and the media to the household's machine and restarts it; started in a terminal window when the desktop session opens; one log file that only grows | `jukeletd run`; no unit to start it at boot and no way to install it is in the repository | F3 (D93) | |
| P60 | The deck is opened once at the start; unplugged, it stays lost until a restart | The node survives the deck being unplugged and takes it back (row F1 of 0.1) | done; on Linux F3 (D3 of `plan-0.1.md`) | |
| P61 | Ways of working the household keeps beside the program: adding a recording with its label and icon, keeping emoji apart, labelling a show's episodes | Outside the program | nothing plans them; F1's documents may say how each is done with Jukelet | |

What nothing plans, in short: an artist's top tracks (Spotify no longer gives them to a new app; the PoC's own app
still has them, with no date for their end); the entries of playlists the account follows and does not own (the
same); taking one story out of today's count and showing the story still in its grace period; hiding a tile that
cannot play instead of marking it; a loading tile; cover art and scrolling text on the now-playing key; header
tiles; the kind of an item as a mark on its picture; lowering a volume above the ceiling at the next press;
finding an item by its name when a screen is built; the household's ways of working beside the program (P61).
Decided otherwise by the owner already: a story heard twice counts twice (D106 of `plan-0.3.md`).
