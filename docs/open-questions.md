# Open questions

> Deliverable 1 of `bootstrap-prompt.md` (version 0.9). Status: **answered** (2026-11-29).
> Based on `requirements.md` 0.9, a read-through of the PoC repository and the Rust prototypes, and the Spotify
> developer documentation as read on 2026-11-29.

**Decision record (2026-11-29).** The project owner accepted every proposal in this document: the proposals of Q-01
to Q-12, the resolutions C-01 to C-18, the new requirements of G-01 to G-12, the added deliverables and the working
assumptions. The other documents refer to these identifiers. `requirements.md` stays at version 0.9; where it
differs from this record, this record wins until the specification is revised.

Four questions asked for information, not for agreement. Until the owner says otherwise, the documents assume:

| Question | Assumption |
|---|---|
| Q-04, team | The owner alone, working with AI agents, for the first year |
| Q-06, tablet without sign-in | Designed for; off by default; an administrator enables it per virtual surface |
| Q-10, who chooses the licence | The owner, as an exit criterion of the "public repository" milestone – chosen on 2026-11-29 (ADR 0026) |
| Q-12, hardware and commits | Hardware checks are planned but not yet run; the documents are uncommitted on a branch |

How to read this document:

- **Section 1** lists facts found during the review that change the premises of `requirements.md`.
- **Section 2** (`Q-nn`) holds decisions only the project owner can make, each with the accepted proposal.
- **Section 3** (`C-nn`) lists contradictions inside `requirements.md` with the accepted resolution.
- **Section 4** (`G-nn`) lists gaps, each with a new requirement and milestone tag.
- **Section 5** lists working assumptions that are recorded in ADRs.

## 1. Findings that change the premises

### 1.1 Spotify Web API (developer.spotify.com, read 2026-11-29 and again 2026-12-04)

Every household must register its own app in development mode: extended quota has been limited to registered
businesses with at least 250k monthly active users since 2025-05-15, so a shared project client ID is not reachable.

| Fact | Source and date | Requirements affected |
|---|---|---|
| Development mode: the app owner needs Premium, at most 5 allowlisted users per app; if Premium lapses the app stops working | Blog 2026-02-06; February 2026 migration guide | V-1, F-WEB-3, F-SRC-1 |
| Refresh tokens expire 6 months after authorisation and cannot be extended; the user must log in again | Blog 2026-06-18 | NF-REL-1, F-CFG-9, scenario 7 |
| Redirect URIs must be HTTPS or a loopback IP literal (`http://127.0.0.1:PORT`); `localhost` and plain-HTTP LAN addresses are rejected; no device authorisation flow is documented | Redirect URI page; blogs 2025-02-12, 2025-10-14 | F-WEB-3, section 11 |
| Removed for new and development-mode apps: browse categories, category and featured playlists, recommendations, related artists, artist top tracks, new releases, all batch GET endpoints, the `popularity` and `available_markets` fields | Blog 2024-11-27; February 2026 changelog | F-EXP-1, F-EXP-2, F-COL-3, F-BEH-2 (`show_top_tracks`) |
| Search returns at most 10 results per request (was 50); artist `genres` is marked deprecated | February 2026 changelog; artist reference page | F-EXP-2, F-EXP-4, F-EXP-5 |
| For apps created before 2026-02-11 the endpoint removals are "postponed" with no new date; the PoC's app is in this group | Blog 2026-02-06, update of 2026-03-09 | PoC parity (section 2) |
| No rate-limit numbers are published; development mode has a lower limit and an additional per-developer quota | Rate limits page | F-EXP-9, A-6 |
| Developer Policy (effective 2025-05-15), section III: no products "targeted to children"; no device may "segue, mix, re-mix, or overlap any Spotify Content with any other audio content"; no voice control of Spotify; no alarm functionality without written approval. Section II: no playback without showing cover art and metadata | developer.spotify.com/policy | V-4, F-OUT-7, F-ACT-8, F-RULE-2, F-EXP-4 (voice), F-CS-5, F-CS-7 |
| Developer Terms v10, section IV: only "temporary caching" of metadata and cover art | developer.spotify.com/terms | NF-OFF-3 |
| Spotify Soloist: an official headless Connect client for Raspberry Pi and Linux with a local WebSocket control API | Blog 2026-08-13 (not yet examined in detail) | F-OUT-4 |

**Read again on 2026-12-04** (row A1 of `plan-0.4.md`). Spotify published nothing between the two readings: the
newest post of the news list is that of 2026-08-13 (developer.spotify.com/community; the address `/blog` itself
answered 404), and the newest page of the Web API's changelog is July 2026. Every row above was read again at its
source and stands; the Developer Policy and the Developer Terms (version 10) still carry the date 2025-05-15. What
follows is what the first reading left out or had wrong. Each line was checked on 2026-12-04 at the address it names,
under developer.spotify.com. The pages were read through a tool that retells them, so a quotation is as that tool
gave it, and the clauses of the policy and the terms were asked for twice.

| Fact | Source, checked 2026-12-04 | Affects |
|---|---|---|
| The February 2026 changes also took from development-mode apps `GET /users/{id}`, `GET /users/{id}/playlists` and `POST /users/{user_id}/playlists`, and replaced every "save", "remove", "follow" and "contains" endpoint by `PUT /me/library`, `DELETE /me/library` and `GET /me/library/contains`, which take URIs (at most 40 in one `PUT`), and `/playlists/{id}/tracks` by `/playlists/{id}/items` | `/documentation/web-api/references/changes/february-2026`; `/documentation/web-api/reference/save-library-items` | F-ACT-14 (writing a favourite back), F-SRC-1 |
| "Playlist contents (`items`) are only returned for playlists the user owns or collaborates on"; for any other playlist only its metadata is returned, and `GET /playlists/{id}/items` answers 403. A playlist someone else made, which the account follows, can be listed by name and cover but not track by track | `/documentation/web-api/tutorials/february-2026-migration-guide`; `/documentation/web-api/reference/get-playlists-items` | F-SRC-1, F-EXP-8, PoC parity |
| `GET /me` no longer gives `country`, `email`, `explicit_content`, `followers` or `product` to a development-mode app: a plugin cannot ask whether an account has Premium, which market it is in, or whether its explicit filter is on. Added in May 2026: `account_id`, "stable for the account's lifetime", to be used in place of `id` to tell accounts apart | changelog of February 2026 and of May 2026; `/documentation/web-api/reference/get-current-users-profile` | F-SRC-10, F-EXP-7, R-04 |
| Further fields removed: an album's `label` and `album_group`, a track's `linked_from`, an artist's `followers`, a show's and an audiobook's `publisher`. `external_ids` of albums and tracks was given back in March 2026. An artist's `genres` is marked deprecated on the reference page, without a date | changelogs of February and March 2026; `/documentation/web-api/reference/get-an-artist` | F-EXP-2, F-PRG-8 |
| Search: `limit` at most 10 and 5 when not given, `offset` up to 1000; an artist's albums: `limit` at most 10 and 5 when not given, as the reference page says today (the changelog does not name this endpoint). Followed artists, saved audiobooks and a playlist's items still come up to 50 at a time; the other lists of the library were not read one by one | `/documentation/web-api/reference/search`, `/reference/get-an-artists-albums`, `/reference/get-followed`, `/reference/get-users-saved-audiobooks` | F-EXP-4, F-EXP-9, A-6 |
| "Audiobooks are only available within the US, UK, Canada, Ireland, New Zealand and Australia markets" | `/documentation/web-api/reference/search` | F-SRC-1, R-04 |
| Quotas of development mode are counted for the developer account, across its (up to 25) client IDs, in buckets of endpoints whose sizes are not published; over a quota the answer is 429 with `"reason": "QUOTA_EXCEEDED"`, which tells it from the rate limit (a rolling window of 30 seconds, 429 "normally" with a `Retry-After` header in seconds) | `/documentation/web-api/concepts/quota-modes`, `/concepts/rate-limits`, changelog of July 2026, `/blog/2026-07-23-web-api-quota-updates` | A-6, F-EXP-9 |
| Refresh tokens: six months "measured from the moment of the user's original authorization", for apps new from 2026-06-18 and existing ones from 2026-07-20; refreshing does not extend it; the token does not say when it was issued, so the app keeps the day of the sign-in itself; when it has run out the token endpoint answers 400 `invalid_grant`. An access token lives one hour; a refresh may return a new refresh token, which then replaces the old one | `/blog/2026-06-18-refresh-token-expiration`; `/documentation/web-api/tutorials/refreshing-tokens` | F-SRC-9, S-19 |
| Authorisation code with PKCE needs no client secret: the verifier has 43 to 128 characters, the challenge is its SHA-256 (`S256`), and a refresh sends `client_id`. The flows are authorisation code, the same with PKCE, and client credentials; the implicit grant is marked deprecated and was announced to end on 2025-11-27; no device flow is named. A loopback redirect address may be registered without a port and the port added in the request ("only supported for loopback IP literals"); `http://[::1]:PORT` is allowed beside `http://127.0.0.1:PORT` | `/documentation/web-api/tutorials/code-pkce-flow`, `/concepts/authorization`, `/concepts/redirect_uri`, `/blog/2025-10-14-reminder-oauth-migration-27-nov-2025` | F-SRC-9, Q-03 |
| The player: `GET /me/player` gives `progress_ms`, the `timestamp` of the last change of state, `is_playing`, the `item`, the `context` and the device; a device with `is_restricted` accepts no command of the Web API; "Some device models are not supported and will not be listed"; a device's `id` is "not guaranteed" to stay. `PUT /me/player/play` takes `device_id`, a `context_uri` or `uris`, an `offset` and `position_ms`; with the other player endpoints "the order of execution is not guaranteed". Starting and transferring playback "only works for users who have Spotify Premium" | `/documentation/web-api/reference/get-information-about-the-users-current-playback`, `/reference/get-a-users-available-devices`, `/reference/start-a-users-playback`, `/reference/transfer-a-users-playback` | F-OUT-3, F-SES-8, R-05 |
| Developer Policy, section III, clauses the first reading did not record: 5, "Do not create any product or service which is integrated with streams or content from another service"; 8 goes on to ask that people known or suspected to be children be blocked from the product; 11, no product that mimics or replaces "a core user experience of Spotify" without written permission. Section II: content shown must be attributed to Spotify (4.1), and metadata and cover art "must be accompanied by a link back" (4.2). The compliance tips add: "do not modify, crop or adjust artwork" | `/policy`; `/compliance-tips` | V-4, V-8, F-TILE-1, F-TILE-3, Q-01 |
| Developer Terms v10: the licence is for SDAs "(i) for private personal use; and (ii) on Approved Devices", which "means only desktop computers, laptops, netbook PCs, tablets, mobile, and such other devices that we approve in writing" (II.1, III.1.a). IV.3.1: "Do not store Spotify Content indefinitely", and "use reasonable efforts to ensure that any data you display to users is the most up to date data available ... and to delete older data"; IV.3.2 allows the "temporary caching" of metadata and cover art "as strictly necessary to enhance the performance". No clause gives a number of hours or days. Spotify Content includes metadata, cover art, playlists and user data (II.8) | `/terms` | NF-OFF-3, F-OUT-4, Q-01 |
| Spotify Soloist, read in detail: builds for Linux (aarch64, armv7l, x86_64), macOS on Apple Silicon and Windows x86_64, which stop 90 days after their build date (exit code 10); started with a key of a Premium account, each user their own, then paired from the Spotify app on the same network, the session kept in its data folder; "once it's running both Free and Premium users can connect". The local WebSocket API is off unless asked for (`--ws ADDR:PORT`), has no authentication of its own, starts a URI (`play` with `uri`: a track, an album, a playlist or an episode), pauses, seeks, sets the volume, and pushes `playback_state`, `position_sync` (position, wall-clock time and speed) and `device_changed`. "Do not redistribute Spotify Soloist archives or binaries directly" | `/blog/2026-08-13-introducing-spotify-soloist`, `/documentation/soloist`, `/documentation/soloist/concepts/authentication`, `/documentation/soloist/reference/websocket-api`, `/documentation/soloist/reference/downloads-and-updates` | F-OUT-4, Q-11 |

Not read on 2026-12-04: the older posts behind "More news" of the news list, the Soloist pages on its command line,
its features and its third-party licences (so its audio back ends were not confirmed again), the design and branding
guidelines, and the reference pages of saved albums, shows and episodes one by one.

Two of these lines are inputs to Q-01 that its proposal did not have: clause III.5 of the policy, since a jukebox
shows Spotify's items beside radio, files and podcasts, and the "Approved Devices" of the terms. Q-01 stays as the
owner decided it on 2026-11-29 until the owner looks at it again; `risks.md`, R-03, says what the project does
meanwhile.

Section 11 of the requirements puts legal questions out of scope. These clauses are listed because they decide what
the Spotify plugin may technically do, which is an architecture input (see Q-01).

### 1.2 Rust prototypes

Section 2 of the requirements says the prototypes "showed that the core can be written in Rust without porting
libraries". The prototypes' own README supports a narrower claim:

- Proven on real hardware: Sonos discovery and read-only status calls.
- Proven offline: tile rendering, compared pixel by pixel with the Python renderer (0.5–1.2 ms per tile against
  2.7 ms; visible edge differences because the Rust rasteriser does not hint).
- Compiled but never run on a device: Sonos playback (Spotify, file, radio) and all Stream Deck code.
- Not attempted: anything for ESP32 (`no_std`, esp-idf, cross-compilation), hot-plug, Sonos event subscriptions.
- Dependencies of note: the Stream Deck crate is MPL-2.0 and links the C library hidapi; the Sonos crates use a
  blocking HTTP client. Neither is likely to carry over to ESP32 unchanged.

The language ADR therefore cannot treat Rust on ESP32 as demonstrated (see Q-12).

### 1.3 PoC

Behaviours that section 2 of the requirements describes differently from what the PoC does:

- **Lost USB connections** are listed as a pitfall; the PoC has no hot-plug or reconnect handling at all.
- **Announcements**: the PoC plays the limit message only when nothing is audible and never restores state. F-OUT-7
  has no PoC experience behind it.
- **Favourites** are Spotify Liked Songs, not local state (see G-06).
- **Spotify on Sonos** is played through the Sonos-side Spotify service (share link added to the Sonos queue), not
  through Spotify Connect. This path needs Spotify linked in the Sonos app and bypasses the Web API player.
- **Playback position** is not read from Sonos; long and double presses are not supported; collection screens are
  not paged. F-PRG-1 and F-ACT-7 are new ground.
- **The daily limit** survives a restart only if the saved date equals the system date, which is the failure
  NF-OFF-4 describes.
- **The limit page** has no authentication.

## 2. Decisions needed from the project owner

### Q-01 How does the project position itself towards the Spotify Developer Policy?

V-4 makes child safety a core principle and the PoC is a children's story jukebox; the policy forbids products
targeted to children. F-OUT-7, F-ACT-8, the alarm in F-RULE-2 and voice search in F-EXP-4 each touch another clause.

Options:

1. **Comply by construction.** A source can attach content-policy flags to its items (no overlap, no alarm, metadata
   must be visible, cache lifetime). The core honours them as a general mechanism (V-8). For Spotify items an
   announcement always uses pause → announce → resume and never ducking; alarms and voice control skip Spotify
   content. Project descriptions say "home jukebox" and present parental controls as one use.
2. **Neutral tool.** The user registers their own app and carries the responsibility; the plugin does whatever the
   API allows; the documentation states the policy.
3. **Spotify outside the project.** The Spotify plugin lives in a separate repository; the project's own releases and
   exit criteria rely on local files, radio and RSS podcasts.

Proposal: option 1, plus one rule from option 3 – every 1.0 exit criterion must be demonstrable without Spotify.
To make that possible, move RSS podcasts from F-SRC-4 **[arch]** to **[1.0]** (see G-01).

### Q-02 What does "exploring the catalogue" mean in 1.0 now that the API cannot supply it?

F-EXP-1 and F-EXP-2 (genre → sub-genre → artists, sorted by popularity) cannot be built from the Web API for a new
app: there are no categories, no popularity and 10 search results per request. Scenario 6 depends on them.

Options:

1. **Genre dictionary as a pack.** A community data pack maps a genre tree to artist identifiers; the device resolves
   artists one by one (batch endpoints are gone). The order comes from the pack. Building and updating the pack is a
   project of its own, and the data licence has to be checked.
2. **Mechanism in 1.0, full Spotify tree later.** 1.0 delivers the shared exploration mechanism (F-EXP-8, A-9) on
   sources that do have a tree: the radio directory (tags, countries), local files, RSS, and for Spotify the user's
   library (followed artists, saved albums, playlists) plus letter search. The genre pack is **[arch]**.
3. Keep F-EXP-1 as written and accept that it may slip 1.0.

Proposal: option 2. Scenario 6 is rewritten to start from the library or search for Spotify, and a second scenario
exercises the full tree on the radio directory. "Sorted by popularity" in F-EXP-2 becomes "in the order the tree
provider supplies".

### Q-03 Does V-2 ("no cloud run by the project") allow static project-hosted pages?

A headless device at `http://jukelet.local` cannot be a Spotify redirect target. The remaining ways to sign in:

1. The user copies the redirected URL from the browser and pastes it into the WebUI (what the PoC does in a
   terminal).
2. A static page on `jukelet.org` receives the redirect over HTTPS and forwards the code to the device on the LAN.
   With PKCE the code is useless without the verifier held by the device. The page stores nothing.
3. The device obtains a real HTTPS certificate – this needs a domain and DNS control, which a non-technical user
   does not have.

Proposal: read V-2 as "no project-run service that stores or processes user data"; allow static pages (documentation,
schema, OAuth relay, later the pack and plugin catalogue indexes); implement option 2 with option 1 as the fallback.

Decided (2026-12-11, D240 to D242 of `plan-0.4.md`, ADR 0039): option 2 at `https://auth.jukelet.org/callback`, a
page of a public repository of its own. A sign-in is begun in the WebUI; the page sends the browser back to the node
named in `state`, only to an address on a local network, and the WebUI finishes it. Option 1 stays for the command
line.

Related: V-1 promises setup "in 10 minutes", but registering a Spotify app needs Premium, a developer dashboard
session and an allowlist entry per family member. Proposal: the 10-minute promise covers first sound from the demo
content, radio or local files; Spotify is a separate guided step with its own time budget.

### Q-04 Is the [1.0] scope fixed, and who builds it?

`requirements.md` carries 149 **[1.0]** tags against 22 **[arch]** tags. 1.0 includes four operating systems, Docker,
a Raspberry Pi system image with automatic updates and rollback, three release channels, a plugin SDK with runtime
installation, MCP parity, a statistics dashboard, WCAG 2.2 AA, Home Assistant and MQTT. V-5 asks for incremental
delivery, and section 11 lists the cost of many platforms for a small team as a risk.

Questions:

1. May the roadmap propose moving requirements from **[1.0]** to **[arch]** (each with a justification), or is the
   tagging final and only the 0.x sequence open?
2. What is the expected team for the first year: you alone with AI agents, or more people? This weighs on the
   language decision (A-4, "ease of community contribution") and on the support tiers.

Proposal: tags stay as the definition of 1.0, the roadmap may propose re-tagging in a clearly marked list for your
decision, and platform support gets tiers from the start (tier 1: Linux ARM64 and x86_64; tier 2: macOS, Docker on
Linux; tier 3 "community": Windows, Raspberry Pi Zero 2 W).

### Q-05 Is a profile "who is listening" or "what is allowed now"?

The glossary says a profile is only ever a listener. Scenario 4 and F-RULE-2 switch the device to an "Evening"
profile at 8 pm, and section 4 lists "Party" as a profile. After such a switch Mia's limits, progress and history
stop applying (F-PRF-11 counts everything towards the surface's profile): the daily story limit can be bypassed by
the schedule, and "continue series" loses its place.

Options:

1. **Profile = who; add a mode.** A new concept, a *mode* (working name), is an overlay activated by a rule on a
   profile or surface: it restricts screens and adds rules ("Evening": lullabies only, lower volume). Identity,
   progress, limits and history stay with the profile.
2. **Profiles inherit.** "Mia – Evening" is a sub-profile of "Mia" that shares her state.
3. Keep the model and accept the consequence.

Proposal: option 1. Scenario 4 becomes "the Evening mode starts on the device". "Party" and "Grandparents" remain
profiles, since they do describe who is listening.

### Q-06 Is the WebUI remote a control surface with a profile, or a user session?

The glossary lists the WebUI as a control surface, F-CS-8 gives every surface an active profile, F-WEB-1 says the
remote "mirrors the control surface", and F-RULE-3 says the volume limit does not restrict users in the WebUI. In
scenario 14 Dad plays "from his private profile (from his phone)".

Proposal – two separate things:

- **Virtual surface**: a browser tab bound to a surface identity (a wall tablet, the demo Stream Deck, a mirror of a
  physical deck). It has an active profile and obeys every restriction of that profile, like a physical surface. It
  may be opened without signing in if an administrator enabled that for the surface.
- **User remote**: a signed-in user who acts with their permissions and an *acting profile* that receives progress
  and history (Dad → "Dad"). Profile limits do not apply; output rules do (C-01).

Question: is a tablet in a bedroom that needs no sign-in a use you want in 1.0? It decides whether
unauthenticated virtual surfaces exist.

### Q-07 One Spotify account per household, or accounts per profile?

F-WEB-3 mentions "Spotify account" in the singular, while F-OUT-6 wants several outputs at once. One Spotify account
plays one stream at a time, so Mia's story in her room and Dad's music in the living room need two accounts. A
private profile with Dad's own library also implies his own account. Development mode allows 5 users per app.

Proposal: a *source account* becomes an entity (several per source); a profile selects the account through the same
cascade as other settings; 1.0 supports several accounts, the wizard sets up one. A second Spotify stream on a busy
account is reported before it interrupts the first.

### Q-08 May first-party plugins be compiled into the binary?

V-3 says Spotify, Sonos and Stream Deck are plugins. F-PLG-4 requires isolation, NF-PLAT-4 requires the same core on
ESP32, where loading third-party code at runtime is unrealistic, and NF-PERF-1 wants feedback within 100 ms.

Proposal: one plugin contract with two hosting modes. *Linked* plugins are built into the firmware or binary and are
trusted; *sandboxed* plugins are loaded at runtime with manifest permissions. First-party plugins use the same
contract and pass the same contract tests, and may ship linked. Embedded has linked plugins only. The plugin-model
ADR compares the sandbox techniques; this question only asks whether "plugin" in V-3 may mean "same contract"
without "same sandbox".

### Q-09 What does MCP parity cover, and how does a user's phone reach the device?

1. **Parity.** F-MCP-1 gives an AI agent everything the panel can do, which includes creating users and tokens,
   installing plugins from a URL and overriding standing restrictions. F-MCP-5 requires confirmation of destructive
   operations, but an agent can confirm its own request. Proposal: parity holds at the API; privilege-changing
   operations (users, tokens, plugin installation, secrets, restriction overrides, history deletion) need a
   confirmation by a human outside the MCP conversation (WebUI prompt or a press on the device), and default token
   scopes exclude them.
2. **Undo.** F-MCP-5 and F-CFG-3 say every change can be undone. Deleting history, rotating a secret or installing
   a plugin cannot. Proposal: undo covers configuration; state edits (progress, counters) are reversible through the
   audit log; irreversible operations are marked as such and always need confirmation.
3. **Reachability.** In scenario 5 a user talks to "an AI assistant on their phone". Phone assistants connect to
   MCP servers from the vendor's cloud, not from the phone on the LAN, so the device would have to be reachable from
   the internet. Proposal: 1.0 supports assistants running on the LAN (desktop apps, local agents) and documents a
   user-operated tunnel as a recipe; the project runs no relay. Scenario 5 is reworded to "an AI assistant
   connected to Jukelet".

   **Owner's decision (2026-11-29), replacing the proposal above:** MCP stays on the local network. Reaching the
   node through a vendor's cloud is an unnecessary security risk, so there is no tunnel recipe and no relay, and
   the node refuses requests that do not come from the local network (**NF-SEC-8**, threat model 4.10,
   ADR 0023). Assistants that connect from a vendor's cloud are not supported; a user on a phone uses the WebUI.
   Agents authenticate with scoped tokens only; there is no built-in OAuth authorisation server.

### Q-10 Which licence family should the stack decision assume?

OSS-1 postpones the licence but forbids dependencies that would force the choice, and the stack ADR has to pick
libraries now. Known pressure points: the Stream Deck crate is MPL-2.0; the usual local TTS (Piper) depends on a
GPL-3.0 phonemiser; FFmpeg builds vary between LGPL and GPL.

Proposal: until the licence is chosen, linked dependencies must be compatible with both MIT and Apache-2.0;
file-level copyleft (MPL-2.0) is allowed and listed; GPL components run only as separate optional processes.
Questions: is that the right working rule, and who decides the licence and when? The repository is private today, and
the roadmap's first milestone ("public repository") waits for it.

**Owner's decision (2026-11-29):** code under MIT or Apache-2.0 at the recipient's option, documentation under
CC BY 4.0; the working rule above becomes permanent (ADR 0026).

### Q-11 Should Spotify on the device's own audio output be in 1.0?

F-OUT-4 puts the Spotify Connect receiver in **[arch]**. Without it, a Raspberry Pi with a DAC and no network
speaker can play files and radio but not Spotify – the most common maker setup, and a direct test of V-6 ("any
hardware"). Spotify Soloist (official, August 2026) may now provide this without an unofficial library.

Proposal: evaluate Soloist in the risk analysis; if it holds up, move "Spotify on the local output through an
official Connect client" to **[1.0]** as an output plugin and leave librespot/cspot in **[arch]**.

### Q-12 Prototypes and process

1. The stack ADR needs evidence the prototypes do not give (section 1.2). I propose three throwaway checks: Sonos
   playback and event subscription on the real speaker, Stream Deck input and image upload on a real device, and a
   compile check of a minimal portable core for an ESP32 target. Is a speaker reachable from this machine, and is a
   Stream Deck available to plug in? No Stream Deck was connected when the prototypes were written.
2. Commits: `bootstrap-prompt.md` section 7 defines the commit rules. Should I commit each deliverable myself on a
   branch and open a pull request per deliverable, or leave commits to you? This file sits uncommitted on the
   branch `docs/open-questions`.
3. Should the answers to this document be folded back into `requirements.md` (version 1.0 of the specification), or
   stay here as a decision record?

## 3. Contradictions in `requirements.md`

| ID | Requirements | Contradiction | Proposed resolution |
|---|---|---|---|
| C-01 | F-RULE-3, F-SES-3, scenarios 4 and 15 | The volume limit "does not restrict users in WebUI/MCP", yet output rules "apply to everyone" | Two kinds of limit. A *profile* limit binds surfaces in that profile only. An *output* restriction binds everyone; an authorised user may override it per F-RULE-7 |
| C-02 | F-ACT-7, F-ACT-9, F-EXP-6 | A long press is a configurable action, speaks the tile's name, and pins an item | Gesture bindings are a behaviour in the cascade (F-BEH-1). Templates set defaults: child → long press speaks the name; adult → long press opens the item menu (pin, favourite). One binding per gesture and tile |
| C-03 | F-SRC-7, F-PRG-8, F-COL-1, F-TILE-3 | New-content detection is **[arch]**, but series append new episodes, "latest episodes" collections and the "new" badge are **[1.0]** | Refreshing known items from the source and the "new" badge are **[1.0]**. F-SRC-7 keeps only the automatic appearance of new albums of followed artists |
| C-04 | F-PRF-3, F-PRF-7, F-SES-6, F-ACT-12, NF-PRIV-1 | A private profile "never appears on physical devices", but it shows its screens there (scenario 8), and the active-profile widget and HA entity would show its name | "Never offered for selection and never named": the device shows the profile's screens; the widget, HA entity and MQTT state show a neutral "private" value |
| C-05 | F-CS-5, F-PRF-4, F-PRF-9, F-PRF-10 | Cards are global, but profiles selectable on a surface are configured per surface, and some need a PIN | A profile card works only on surfaces where that profile is selectable; elsewhere it gives feedback (F-RULE-5). A card counts as possession and replaces the PIN only when the profile allows it |
| C-06 | F-STAT-1, F-STAT-6, F-RULE-1, F-PRG-1 | History can be off, but limits and progress need to know what was played | Progress and limit counters are separate state and stay on when history is off. A profile may also switch progress off |
| C-07 | F-PRG-3 (unlock), F-CS-5, F-EXP-1 | Unlock mode hides episodes on the series screen, but a card, search or the underlying album reach them | Unlock is a restriction on the series' items for the profile, checked on every play command whatever the path |
| C-08 | F-RULE-1, F-ACT-5 | "The current item plays to the end" also for time limits; a 30-minute limit does not stop a 45-minute audiobook | Count limits let the item finish. Time limits have a configurable overrun (default 5 minutes) and then fade out, storing the position |
| C-09 | F-PLG-3, NF-PLAT-6 | The manifest declares "supported platform variants", while variants must follow from capabilities | The manifest declares the host capabilities it requires; the variant list shown to users is derived |
| C-10 | F-TILE-4, NF-TEST-2, NF-PLAT-4, F-WEB-5 | A tile "looks the same" everywhere, but Embedded has no colour emoji or full fonts, and bitmap tiles in the WebUI are not accessible | One renderer and one tile description. Pixel identity holds within a platform variant. The WebUI shows the rendered tile together with its text label and state for assistive technology |
| C-11 | F-WEB-1 (PWA), NF-SEC-1, NF-OFF-7 | An installable PWA needs a secure context; the device is reached over plain HTTP on the LAN | The WebUI works fully as a web page over HTTP. PWA installation is available when the user sets up HTTPS; the threat-model document describes how |
| C-12 | F-USR-1, F-ACT-13 | The guest role is **[1.0]**; the only guest feature, party mode, is **[arch]** | The role model supports guests from the start; the guest role and its screens ship with party mode (**[arch]**) |
| C-13 | Section 1, OSS-1, OSS-2 | Sections 8 and 9 apply "from the first commit", but the licence comes later and the first commit already exists | OSS-2 files other than LICENSE are added before any code; LICENSE and the public switch follow Q-10 |
| C-14 | NF-PLAT-1, NF-PLAT-6 | "Raspberry Pi Zero 2 W as the minimum to verify" has no tag, and the Lite variant is named but never defined | Lite is defined by the Zero 2 W class (512 MB, no local TTS, small cache). It is measured in CI from 1.0 and supported at the community tier |
| C-15 | F-ACT-12, V-3 | "First-class" Home Assistant integration; entities and triggers normally need a custom integration in HA's own ecosystem | 1.0: MQTT discovery plus a plugin that talks to the HA WebSocket API. A native HA integration is **[arch]** |
| C-16 | F-CFG-5, V-7 | An importer for the PoC configuration is a 1.0 feature, though the PoC has one installation | The importer is a migration script used during 0.x on the reference household; it is not part of the 1.0 product |
| C-17 | F-EXP-4, scenario 6 | Picking "M" should find Thelonious Monk; the source has no sort names, so a prefix match gives only names starting with "M" | Letter narrowing matches the start of any word in the name. Letter sets come from the profile's language, not a fixed A–Z plus Polish list |
| C-18 | NF-PLAT-2 | USB and multicast discovery from a container are "documented and tested"; Docker Desktop on macOS and Windows provides neither | The requirement applies to Linux hosts. On macOS and Windows, Docker runs the demo mode only |

## 4. Gaps and proposed requirements

| ID | Gap | Proposed requirement |
|---|---|---|
| G-01 | No 1.0 source of spoken content is independent of Spotify (Q-01) | **F-SRC-8** RSS podcasts as a built-in source plugin **[1.0]** (moved out of F-SRC-4) |
| G-02 | Authorisation that expires (Spotify: every 6 months) has no defined behaviour | **F-SRC-9** A source reports "authorisation needed" as a state: its tiles get a badge, the panel and optional notification say what to do, and everything else keeps working **[1.0]** |
| G-03 | Source accounts are not in the domain model (Q-07) | **F-SRC-10** Several accounts per source, selected through the behaviour cascade **[1.0]** |
| G-04 | Per-source content rules are not modelled (Q-01) | **F-OUT-8** A source may attach content-policy flags to items (overlap, alarm use, metadata display, cache lifetime); outputs, announcements and rules honour them **[1.0]** |
| G-05 | A card reader and a Stream Deck in one room must share an active profile (scenario 14), but only single surfaces are defined; F-PRF-5 mentions "a group of surfaces" once | **F-CS-9** Surfaces can be grouped into a *station* that shares the active profile, default output and optionally navigation **[1.0]** |
| G-06 | Favourites: the PoC writes Spotify Liked Songs; F-COL-1 expects "a profile's favourites" | **F-ACT-14** Favourites are per-profile local state; writing them back to the source account is an option per source **[1.0]** |
| G-07 | Playback started outside Jukelet is out of scope for tracking, but it is audible and the tiles must do something | **F-SES-8** A *foreign session* has no owner: it is shown, pause and volume work within the acting profile's limits, nothing is recorded, and it is never resumed automatically **[1.0]** |
| G-08 | Nobody owns a session started by a rule (alarm, lullabies) or by a user without a profile | **F-SES-9** Every play command carries an owning profile: the surface's profile, the user's acting profile, or the profile named in the rule; a rule without one uses a household profile that keeps no history **[1.0]** |
| G-09 | "Inactivity" in F-PRF-8 is undefined while something is playing | **F-PRF-12** Inactivity means no input on the surface. A public profile may be set to stay while its own session plays; a private profile always returns **[1.0]** |
| G-10 | User accounts, password hashes and tokens are neither configuration, state nor secrets | **F-CFG-10** Identity data is a fourth category with its own backup; it is never part of exports or packs **[1.0]** |
| G-11 | Out-of-band confirmation for privileged MCP and API operations (Q-09) | **F-MCP-7** as described in Q-09 **[1.0]** |
| G-12 | A mode overlay (Q-05) | **F-PRF-13** Modes: named overlays on a profile or surface, activated by rules **[1.0]** |

Deliverables asked for by `requirements.md` but missing from section 4 of `bootstrap-prompt.md`; I will add them
unless you object:

- a threat model (NF-SEC-1) as `docs/architecture/threat-model.md`;
- performance budgets per platform variant and their measurement in CI (NF-PERF-1);
- the split of features between Full, Lite and Embedded (NF-PLAT-4), inside the platform-variants ADR;
- a test strategy (NF-TEST-1, NF-TEST-2, NF-DEV-1);
- additional ADRs: application API style (A-3), authentication and authorisation, announcements, tile rendering,
  internationalisation, platform support tiers.

## 5. Working assumptions

These will be decided in the ADRs named in the bootstrap prompt and are listed so that you can stop any of them now.

- **Behaviour cascade order (F-BEH-1).** A shared screen is attached to several profiles, so "profile → screen →
  item" is ambiguous. The ADR will define two axes (content: global → item type → collection → item; audience:
  global → profile → placement of the item in that profile) and a fixed way to combine them.
- **Protected sessions (F-SES-4)** do not block output rules, announcements requested by the session owner, or
  rules scoped to the output; they block play commands and announcements from other profiles.
- **Output groups (F-SES-7).** The strictest restriction of any member applies to the group; joining groups keeps
  the session of the group being joined and remembers the other; splitting leaves the session with the coordinator.
- **Multi-node (F-NODE-3).** Identifiers are globally unique without coordination, state changes are recorded as
  events, and counters are mergeable; no node is required to be always on.
- **Glossary.** "Provider" is used for sources, category trees, TTS and screen content. The domain glossary will
  keep one English term per concept: source, output, behaviour, tree provider, screen content provider.
- **Sonos and Spotify.** Both paths found in the PoC (Sonos-side Spotify service; Spotify Connect) are playable
  forms under A-10; the risk analysis compares them for position reading, takeover detection and policy flags.
- **Section 2 of the requirements** will be corrected where the PoC behaves differently (section 1.3), so that
  "equivalent of the PoC" is not read as a claim about hot-plug or announcements.
