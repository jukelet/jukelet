# Jukelet – Plan of milestone 0.5

> Working plan, written 2026-12-11. The scope and the exit criteria are those of [`roadmap.md`](roadmap.md),
> section 0.5; this document only orders the work. It is kept current: a pull request that finishes a row marks it
> in a few lines (what was built, what was not, what was not verified), and one that changes the order says why.

Milestone 0.5 is done in **stages**, as the earlier ones were ([`plan-0.4.md`](plan-0.4.md)). A stage is worked on
in one session of a coding agent, which starts from this document and from `AGENTS.md` and knows nothing else of
earlier sessions: whatever a later stage needs is written here or in the documents this one points to.

This plan covers what of 0.5 lives in the core, the host and the API: people and sessions (stage P), history and
statistics (stage H), backups (stage J). It also orders three debts of M0 (stage M), which wait for no milestone.
It does not cover:

- **users, roles, sign-in sessions and the setup code** (ADR 0023): another session builds them as rows of
  [`plan-0.4.md`](plan-0.4.md), stage B, and they are called "the users rows" below. Tokens that a program carries
  are not among them: ADR 0023 puts tokens and confirmations in 0.5, and they are row P22 of this plan;
- **the panel** in the WebUI, the remote and virtual surfaces and the QR code, which start once the users rows are
  merged and get their stages then;
- **the hardware pipeline**, its runner and the nightly measurement, which need the project's devices.

## 1. Where 0.5 started

Read from `main` at `c97f3fd6` on 2026-12-11 (contract 0.14), while 0.4 was still open: its rows D5 (two rooms and
two accounts; contract 0.15), F3 (the node in the household) and the users rows were being built by other sessions.
Rows that touch what those change say so. Paths are relative to the repository; line numbers are those of that
commit.

### People and sessions

| Fact | Where |
|---|---|
| **What a session is.** One session per output. It records the owner (the profile active on the station when it started), the surface that started it (none for a rule), the queue, the position and a state: Starting, Playing, Paused or Interrupted. The code says "Suspended is not built". | `crates/jukelet-core/src/playback.rs:320-396` |
| **The account is not recorded.** It is worked out again for every request, from the owner and the station's current mode. | `crates/jukelet-core/src/lib.rs:2721-2728`, `7811-7823` |
| **"New play replaces".** A new play writes the old session's progress and then drops it. The module comment says resuming comes in 0.5. | `playback.rs:4-10`, `906-918` |
| **Takeover from another app ends the session.** Progress is written; only a session that was paused stays in `last` (D234). | `playback.rs:1112-1160` |
| **"Oops" can already play a session again** with its item, position, queue and owner. "Back to mine" can reuse this. | `lib.rs:3273-3318` |
| **A rule's `play` is owned by the station's active profile.** | `lib.rs:8203-8209` |
| **No user and no acting profile.** The API has only `playback.now-playing` and `playback.stop`. A play from the WebUI goes through `surface.press`. The server listens on loopback only and has no users. | `crates/jukelet-api/src/playback.rs`, `crates/jukelet-host/src/server.rs:18-21` |
| **What rules know.** A rule sees the profile, the station and the output, nothing more. Output scope exists. There are no overrides and no `takeover` restriction key. | `crates/jukelet-core/src/rules.rs:342-352`, `534-548`, `578-585` |
| **"Private" does not exist.** `Profile` and `ProfileDocument` have no visibility, protection or history setting, and unknown keys are refused. A switch to a profile the station does not offer is refused. The core knows only the profiles each station offers. | `crates/jukelet-core/src/profile.rs:27-57`, `config.rs:1287-1327`, `lib.rs:2863-2875`, `113-123` |
| **Where a private profile's name would leak once one can be active.** | |
| – the active-profile widget shows the name | `navigation.rs:1202-1207` |
| – the owner badge shows the name and mark; screen readers hear "for <name>" | `navigation.rs:1284-1318`, `crates/jukelet-host/src/node/api.rs:1705-1711` |
| – the `say.profile` key speaks the name aloud | `lib.rs:2501-2512` |
| – the `owner` field of `playback.now-playing` | `node/api.rs:1587` |
| – `station.profile` and the stream event `ProfileChanged` | `node/api.rs:1570-1575` |
| – the node's log names the profile's key | `crates/jukelet-host/src/node.rs:4191-4220` |
| **When the owner badge is missing.** It is not shown on a station that offers only one profile, nor for an owner the station does not offer. | `navigation.rs:1288-1292` |
| **Output groups do not exist in the core or in contract 0.14.** The Sonos plugin reads groups only to send commands to the group's coordinator. The simulated output has no groups. The draft contract had `group`, `is-coordinator`, `join` and `leave`. | `crates/jukelet-plugin-api/wit/plugin.wit:16`, `381-389`, `plugins/sonos/src/topology.rs:1-2`, `docs/plugin-api.md:285-372` |
| **Two stations may not share an output (D84).** | `lib.rs:83`, `122` |
| **Adding one field to `Setup` touches about 45 test files.** D5 did exactly that for one field. | D5 diff, `crates/jukelet-core/tests/*.rs` |

**What is missing from ADR 0014**, piece by piece:
- the Suspended state, with its 12-hour memory;
- "back to mine";
- session protection;
- a session recording the user or the rule that started it, and its account;
- the household profile;
- ownership of what a rule plays;
- suspending a session that another app takes over;
- the "another profile" badge;
- output groups;
- turning a busy account into a takeover, and asking first when the play comes from the remote;
- Paused → Ended after an idle time.

### History, statistics and backups

**Which scenarios are the acceptance criteria:**
- **S-08:** only its history criterion (`docs/scenarios.md:103`).
- **S-10:** all of it (255-259). Stage H builds the queries, the panel draws them, and the users rows
  supplies the member role.
- **S-15:** only its audit-log criterion (138-139), together with stage P.
- **S-14, S-17 and S-30:** they have no history criterion.

**S-03 now needs a real check.** D38 (`docs/plan-0.3.md:77`) checked "not recorded in history" as counters only, and the
test still says history comes in 0.5 (`crates/jukelet-host/tests/scenarios_0_3.rs:1007`). S-22's "Nothing is written to
history" (`scenarios.md:79`) is in the same state (`scenarios_0_4.rs:1945`). Row H5 checks both.

**What the code has today:**
- **Storage port:** writes are `Put`, `Delete`, `Append` and `Truncate`; reads are `get`, `scan` and `read`
  (`crates/jukelet-core/src/storage.rs:27-40, 80-95`). There is a contract suite (`storage/contract.rs:50-56`) and
  SQLite tables at schema 1 (`crates/jukelet-host/src/storage.rs:14-35`). Journal names are free text, so one journal
  per profile fits. Deleting a period from the middle of a journal does not.
- **What the core keeps:** a fixed list of collections read whole at start (`crates/jukelet-core/src/lib.rs:8701-8714`).
  It also writes the rule log as the journal `rules` inside the step's batch (`rule_log.rs:22, 172-187`). The host keeps
  the journal `blocked` (`node.rs:6741`), and both journals keep 90 days, or older entries while there are at most 1000
  (`node.rs:6747-6752`).
- **Existing listener state (history must not duplicate it):** today's count per counter (`counter.rs:53-61`), progress,
  and favourites with item descriptions (`favourite.rs:47`).
- **Event bus:** the core's events `PlayRequested` and `PlaybackChanged` carry only the output and the item
  (`lib.rs:608-636`). Owner, surface, session number and "started by itself" exist only inside the core's sessions
  (`playback.rs:320-366`).
- **Missing for ADR 0017's records:**
  - a session number that survives a restart (it restarts at 1, `playback.rs:494, 887`);
  - a node identifier and logical clock;
  - the kind of origin (only `KeyChosen`, sent by the API at `node/api.rs:64`, marks a remote press);
  - a profile on the entries of `blocked` and of the rule log (`rule_log.rs:75`).
- **Where the recorder lives:** the core is `no_std` (`lib.rs:13`) but already writes JSON journals, so the recorder can
  live there.
- **Backups:** nothing exists. There is no integrity check at start, no snapshot and no lock on the state folder.
  `identity.json` holds PINs, secrets, webhook tokens and sign-ins (`identity.rs:1-7`).

## 2. Decisions

Only the owner decides these. On 2026-12-11 the owner accepted ADRs 0017 and 0023, handed over the merging of this
plan's pull requests once their review is answered and CI is green, and said of the decisions below and of those a
row meets later: build as recommended ("realizuj wg rekomendacji"). So each is **taken as recommended**, as 0.4's
were, and a row says in its pull request which ones it built; the owner confirms or changes them afterwards. A row
that would have to go against a recommendation or an accepted ADR still stops and asks.

A decision number names one decision in the whole project. D235 to D252 belong to rows of [`plan-0.4.md`](plan-0.4.md)
that were open on 2026-12-11. This plan has D253 to D297, D311 to D313, D315, D316, D318, D370 to D374, D380 to D389,
D391, D400, D410 and D450 to D455; [`plan-0.6.md`](plan-0.6.md) has D298 to D310. A new one takes the number after
the highest in all of `docs/plan-*.md`.

### Stage P

| No. | Open question | Recommended | Reason |
|---|---|---|---|
| D253 | Who owns what a rule plays | The profile in `with` or the rule's profile scope, otherwise the household profile; the restriction check stays with the active profile | ADR 0014 is accepted, and D101 speaks only of the check |
| D254 | What the "household profile" is | A profile the core makes, with no history, screens or limits, unless `household.profile` names another. It also owns plays of users without an acting profile | It needs no configuration and cannot be confused with Family; put to the owner, built as recommended in P3 |
| D255 | Where a user's acting profile and own private profiles are kept | In the user's identity record, not in the configuration | F-CFG-10 keeps identity data apart, and configuration can be shared |
| D256 | Whether an owner's own new play suspends their session | No; it replaces it as today | "Back to mine" is for takeovers by others; "oops" covers one's own mistakes |
| D257 | Whether suspended sessions survive a restart | Yes: a kept collection storing the remaining time, as timers do | 12 hours spans a power cut (NF-REL-2) |
| D258 | Which output the remote's "back to mine" resumes | The output named in the command, otherwise the one suspended most recently | Flow 9 names the output |
| D259 | Whether resuming restores the kept volume | Yes, held to the ceiling, as "oops" does | Flow 9 says "restore volume" |
| D260 | What protection blocks for other profiles | Everything except pause and quieter; their stop pauses | F-SES-4 and S-14 say so |
| D261 | Whether `takeover: deny` from ADR 0009 is built | Not in 0.5 | Protection belongs to the owner, while restrictions bind whoever acts |
| D262 | When the owner badge shows | Whenever the owner differs from the station's active profile, also on a station with one profile; none for the household profile | The remote, rules and groups bring owners from outside the station; put to the owner, built as recommended in P5. For the owner, what changes on the devices: the active profile's own session loses its badge, and a station with one profile and a public owner the station does not offer gain one |
| D263 | What a caller without permission sees of a private profile | `private` everywhere | Threat model 4.8; put to the owner, built as recommended on devices in P5, the API waits for P6 |
| D264 | Whether the log names a private profile | No | Members read the panel's event log (F-WEB-4) |
| D265 | Who stops the other room's stream in an account takeover | The core, before the start | It is testable and does not rely on D208's assumption |
| D266 | How the remote asks before taking over a stream | `account-busy`, then the same command with `take-over: true` | The API holds no pending question |
| D267 | Whom an override frees | Everyone the rule binds, until the chosen time | ADR 0009 "lifts a restriction"; there is no user in the rules' facts |
| D268 | When an output ceiling lowers the volume | Always when it starts to hold; after a change made elsewhere only with `enforce` | Flow 8 lowers the volume; F-RULE-3 makes enforcement optional |
| D269 | What a play from a member station of a group does | It takes over the whole group | ADR 0014: a group is an output |
| D270 | How the core learns of groups, and whether they are configured | Through `devices-changed`; at runtime only | It is the smallest contract change, and the program never rewrites files (ADR 0005). Put to the owner, built as recommended (P16) |
| D271 | D84 (no two stations on one output) | Keep it | Groups and the remote cover the shared speaker |
| D272 | F-OUT-6, default output | Only a profile's `default-output`, preselected by the remote | No scenario of 0.5 needs more |
| D273 | S-14's card | Read it with a profile key in place of the card | Card readers are postponed |
| D311 | What a guest may do before parties exist | Nothing: the role grants none of the four | ADR 0013 lets a guest play "within party limits", and parties (F-ACT-13) are [arch]; put to the owner, built as recommended in P2 |
| D312 | Whether a member also views the history of its own private profiles | Yes: its own and those permitted to it | ADR 0013 says "permitted profiles", and a member activates its own private profile; put to the owner, not built: P2 follows the ADR's cell |
| D313 | Whether the grant to view a profile's history also decides whether a caller is shown the name of a private profile, which otherwise reads `private` (C-04, D263, P6) | Yes, one grant | ADR 0013's table has no row for names, and threat model 4.8 hides a private profile "below their own permission"; put to the owner, not built |
| D318 | When a session fixes the account of a source (ADR 0014: "a session records the source account it uses") | At its first request for an item of that source, for each source on its own; its queue, next, previous, oops, going on with what was paused and an announcement's restore name that account; a change of the configuration that takes the account away drops it, and the next request takes the account anew | A session's start names no account for a source it has not played yet, and a queue may mix sources, as a collection of a radio station and the service's tracks; so a mode that starts before the queue's first entry of the service still decides that entry's account. Put to the owner, built as recommended in P3 |
| D370 | Whether a device may switch a station away from a private profile whose configuration says nothing (`allow-switch-back-on-device`, F-PRF-3) | No | F-PRF-3 makes it a permission the profile gives, and the return bounds how long the station stays in the profile; put to the owner, built as recommended in P4 |
| D371 | What a private profile that does not allow it keeps from switching away | Only the station's devices: its keys of profiles and its switcher are marked unavailable, and a press on one is refused before a PIN is asked for; a rule and the API still switch away | F-PRF-3 speaks of the device, and a rule that switches to a public profile makes nothing less strict; put to the owner, built as recommended in P4 |
| D372 | What a device shows and says of a private profile | The active-profile widget shows the word `private`, the same in every language, and 👤; the owner badge reads "another profile" with 👤; "who is listening?" has a message of its own that takes no name | C-04 names the neutral value `private`; the core does not format text (ADR 0034), and a tile's label is no message of the catalogues; 👤 is in the renderer's emoji font, so the domain and the renderer stay as they are; put to the owner, built as recommended in P5 |
| D373 | Whether a public profile takes `allow-switch-back-on-device` | No: refused | It would mean nothing, as a device always switches away from a public profile, so writing it is more likely a mistake; put to the owner, built as recommended in P4 |
| D374 | Whether `visibility: private` means "no history" for the recorder (F-STAT-6, threat model 4.8) | Yes by default: a private profile keeps no history unless it writes `history: true` | F-STAT-6 names a private profile as its example, and the threat model counts on "no history" profiles recording nothing; a profile that wants its history still has it, behind the grant to view it. Put to the owner; not built: the recorder keeps a private profile's history as any other's until it is |

### Stages H and J

| No. | decision | recommended | reason |
|---|---|---|---|
| D274 | Where the recorder runs | In the core, beside the rule log; the host only reads, folds and trims | Only the core's state knows owner, origin and heard time; D104 is the precedent |
| D275 | How detail is laid out | One journal per profile; the host's fold builds the day index | Deleting a profile becomes a truncation, and the core does not know a position until the store answers. Checked in H1 (2026-12-11): a truncation and an erasure both leave copies in SQLite's file and log, so either is followed by a purge (D288) |
| D276 | How a period is deleted | Add an erase of a position range to the port, and to the criteria for choosing the Embedded store | ADR 0006's journal operations cannot remove a period from the middle. Built in H1, the criterion in `roadmap.md` E1; **put to the owner, built as recommended** |
| D277 | Shape of a listening record | An entry at the start and one at the end, versioned, paired by the fold | A power cut must not erase a whole chapter from "recently played" |
| D278 | Statistics without history | Not possible: history off writes nothing at all | S-08 says nothing appears in history or statistics |
| D279 | Defaults | The household switch is off until enabled; profiles are on once it is | NF-PRIV-1 and F-STAT-1's "enabled", against the draft's `default: true` |
| D280 | Heard time | Counted as counters of time count it (D132); a play counts to the household date it started on | One meaning of "heard"; splitting at midnight waits for H20 |
| D281 | Origin values | `device`, `remote`, `rule`, `queue`; `card` and `mcp` when those exist | F-STAT-2 names the surfaces |
| D282 | Keys for artist and series | The series that lists the item; the first ancestor described as an artist, else none | Totals need stable keys |
| D283 | Limit usage | A total per counter per day | ADR 0017 lists none, and counters keep only one date |
| D284 | Write policy for interaction records | A host buffer of two seconds, as ADR 0006 asks | A transaction per press risks the write budget |
| D285 | Recently and most played | Answered by the host at the press; most played over 30 days | ADR 0017 says "through the history service"; history is not among the collections restored at start |
| D286 | Delete and export permission | Delete needs view plus confirmation of a privileged operation; export needs view | ADR 0013's table has neither row |
| D287 | Retention | 90 days of detail and 3 years of totals on every host; the audit trail as D83 | The node does not know its variant |
| D288 | Unrecoverable deletion | `secure_delete` on, and J4 | SQLite keeps deleted rows in free pages. Changed by H1 (2026-12-11), because `secure_delete` was not enough: the write-ahead log keeps copies of old pages, and page splits leave second copies of rows in pages in use. `secure_delete` stays on, and the port gains a purge (`VACUUM` and a truncated log) that follows a deletion a person asked for; proposed as ADR 0040; **put to the owner, built with that change** |
| D289 | Backup mechanism | `VACUUM INTO`; restore only while the node is stopped; new names `backups/` and `state.lock`, recorded as D77 recorded the others | Readers already share the file (`jukelet-host/tests/storage.rs:118-134`). **Put to the owner, built as recommended** in J1 (`VACUUM INTO`, `state.lock`); `backups/` comes with J2 |
| D290 | Identity backup | CLI only, owner-readable, never in an export | F-CFG-6, but a restore without it loses every sign-in. **Put to the owner, built as recommended** in J1; J3's export never opens `identity.json` |
| D291 | CSV | Made by clients from JSON pages | Every operation returns JSON |
| D292 | Dashboard budget | The owner sets one, for example 200 ms for a week of four profiles on a Zero 2 W | `performance-budgets.md` has none |
| D316 | Who may read the audit trail | A caller that may administer the node: ADR 0013's administrator, and with a token only its administration scope. One grant, `administer`, stands for the table's last row (users, tokens, plugins, sources, secrets, updates) and reading the trail | ADR 0013's table has no row for the trail, which says who did what with those things; built as recommended in H8 |
| D380 | Which time a record identifier takes | The time service's time, uncertain or trusted; when a trusted time replaces an uncertain one ahead of it, identifiers keep their time and count on until the time is after them again | ADR 0020 asks for identifiers in order, and the time service goes back only at that replacement (ADR 0033); a record keeps its own time and confidence beside its identifier. Put to the owner, built as recommended in H3 |
| D381 | How record identifiers stay in order across a restart and a power cut | The store keeps a time 60 s past the first identifier beyond the time kept before, in the batch of the record that carries it; after a start, identifiers begin after it. A batch that is not kept makes the next identifier keep the time again | One write a minute at most, and none apart from a record's batch. Put to the owner, built as recommended in H3 |
| D382 | How a history entry names its session | By a `ses_` record identifier that the session gets when it starts | Session numbers start at 1 again after a restart. Put to the owner; H4 builds it as recommended |
| D383 | Whether a node put back from a backup keeps its identifier | It keeps it, and its first record identifier after its clock is read begins 60 s past that time, past what the node made after the backup while its clock ran on (after a restart with a clock behind, as after a power cut with no network, its identifiers can be about two minutes ahead, which this does not cover). A copy put back on a second machine while the first runs gives two nodes one identifier (F-NODE-3); a restore that gives the node a new identifier is the other option | A restore puts back the node it was taken of, and a new identifier would make its history that of another node. Put to the owner, built as recommended in H3 (`jukeletd restore` marks the copy) |
| D384 | Whether statistics have a household switch of their own, and how it starts | Yes, `household.statistics`, off until switched on, as history's is (D279) | ADR 0017 gives history and statistics a household switch each; NF-PRIV-1. Put to the owner, built as recommended in H2 |
| D385 | What a switch of statistics does without history | Nothing: statistics are off, and the configuration is not refused | D278; one layer may switch history off without touching the statistics of another (ADR 0005). Put to the owner, built as recommended in H2 |
| D386 | How the periods of retention are written | `household.retention.detail` and `household.retention.totals`, each a whole number and `d` for days or `y` for years, from one day to 100 years; a year counts to the same date | `m` is minutes in the configuration's times, and years keep D287's "3 years" exact. Put to the owner, built as recommended in H2 |
| D387 | Detail's default where the node does not know its edition | 90 days on every device, and `detail: none` may be written; ADR 0017 gives 30 days on Lite and none on Embedded | The core and the host have no notion of the edition (section 5, D287). Put to the owner, built as recommended in H2 |
| D388 | When a session gets its `ses_` identifier | When its start is written to history, not when the session starts | A session that never becomes audible, or whose owner keeps no history, then uses no identifier and writes no reservation of identifiers. Put to the owner, built as recommended in H4 |
| D389 | What becomes of a session that plays when its owner's history is switched off | It ends in the history at that step, with the time heard until then, and nothing after it is recorded; what was recorded before stays until its period runs out or it is deleted | ADR 0017 and NF-PRIV-1: switched off, nothing more is recorded, and the start already written keeps its end. Put to the owner, built as recommended in H4 |
| D391 | Whether a setup code made in place of one entered wrong too often is written to the audit trail | Yes: one entry per replacement, `setup-code-replaced` with the number of wrong codes, by the node itself, and traced as every code is: while the trail cannot record it there is no new code, and the guessed one stays void | Without it, codes that someone makes the node replace by guessing leave no trace; it is at most one entry per five wrong codes. **Put to the owner, built as recommended** in H8 |
| D400 | Whether the node's identifier is in the export, which holds "no identity data" | Yes: J3 gives every collection whatever it is named, and its documentation says that the identifier names the node and grants nothing | An import needs it to be the same node, and it is no secret (F-CFG-6 lists the identity data); **put to the owner, built as recommended** in J3 |
| D450 | What becomes of a session that plays when its owner's history is switched on | It is not recorded, also once it is heard again; recording starts with the next item | A start written mid-play would count the item twice, or from a point that was never its start. The other option, reopening the play the switch-off ended, needs the end taken back. Put to the owner, built as recommended in H4 |
| D451 | What `history.list` answers: the journal's entries, or plays | Plays: a start with its end, paired by their session, a hundred to an answer. An answer reads at most 1,000 entries for starts; past a full page or that bound it reads at most 500 more, only for the ends of the plays it gives. `more-after` is the position to read on after: the last play's start, or the last entry read for starts, so an answer may give fewer plays or none. A start whose end a later start on the same output shows lost, or whose end comes past those 500 entries, is a play without an end; an end without its start is passed over; an entry that cannot be read is said in the log, once | D277 writes a play as two entries, and every client (the CLI, the dashboard, an export, D291) wants the play. One session plays on an output at a time, so a later start there ends the search for a lost end. An answer runs on the node's thread, where a press waits for it: the bounds keep the most an answer reads to 1.7 to 3.4 ms (95th percentile) on an Apple M3 Pro over a year of 20 plays a day (benchmark `history`, 2026-12-12; a Raspberry Pi not measured), whatever the history and the period. Put to the owner, built as recommended in H5; the bounds were added after the review of H5 (2026-12-12) |
| D452 | What the period of `history.list` is | Two household dates, `from` and `to`, both in it, of the play's start; `from` after `to` is refused (`not-a-period`). A play from before the node read a clock has no date: it is left out of every period, and the answer counts those it left out (`undated`); an answer without a period lists them | The household date is what the recorder writes (H4) and what totals will be kept by (ADR 0017). A count, not the plays themselves, keeps a period's answer to the period, while the person learns that something was left out and how to see it. Put to the owner, built as recommended in H5; the refusal and the count were added after the review of H5 (2026-12-12) |
| D453 | What a caller who may not view a profile is answered when it asks for that profile's history | `no-such-profile`, as for a profile the household does not have; a profile whose history is not kept answers `not-recorded`, with what was recorded before | The answer must not tell that a private profile exists (F-PRF-3, NF-PRIV-1), and one answer for both keeps it from telling any profile apart. Put to the owner, built as recommended in H5 |
| D454 | Whether an AI assistant may read history | Not yet: `history.list` is among the operations the MCP bridge does not offer. Offering it to an assistant waits for P6, which offers it with P6's rule that the bridge names no private profile or its history to an assistant; the page of the assistant will then say that what it reads goes to its model | F-STAT-4 names MCP for questions such as "what did Mia listen to this week?". The bridge asks as `Caller::local`, which views every profile, so since private profiles exist (#245) it would give an assistant a private profile's history, and with it that the profile exists. Put to the owner, built as recommended in H5; changed by the review of H5 (2026-12-12), which took the query out of the bridge |
| D455 | The form of `jukelet history export` | JSON: the plays as `history.list` writes them, in one array. CSV (RFC 4180, lines ended by CRLF): a header and a row a play, of position, session, started, confidence, date, item, title, output, station, origin, rule, ended, heard-ms and finished, those of a play without an end left empty; a field that starts with `=`, `+`, `-` or `@`, also after spaces, tabs or line breaks, or with a tab or a carriage return, gets a `'` before it | Both are made from the pages of `history.list` (D291), so the CLI and the dashboard export alike, and a spreadsheet opens the CSV. Put to the owner, built as recommended in H13 |

**How the per-profile permission is built before users exist.** P2 built the host value `Access`
(`jukelet_host::caller`), either every profile or a given set; the profiles a caller may see are one,
`caller.grants().see_profiles`, and every history function takes it.
- Today the API listens on loopback only (`jukelet-host/src/server.rs`), and `Caller::local()` sees every profile.
- Tests pass Mia and Leo and expect `permission` (`jukelet-api/src/error.rs`) for Dad. That covers S-10's third
  criterion without users.

From the users rows, these rows need three things for each request:
- the profiles its user may view: ADR 0013, line 70, narrowed by a token's profiles in ADR 0023, lines 57-58;
- who made it, for the audit trail;
- whether it came with a token, so that `history.delete` answers `confirmation-pending` (ADR 0023, lines 59-63).

These operations also go into the permission matrix test.

### Stage M

The decisions of stage M are the numbered points under its table in section 3.

## 3. Stages

Rules for every row:

- **One pull request and one worktree for a row**, from `origin/main`; related rows may share a pull request that
  stays reviewable, with one commit for each logical change (the owner, 2026-12-11). Stages P, H, J and M are worked
  on at the same time by different agents; within a stage the tables say what may run side by side.
- **The API's generated files change in one pull request at a time.** A row that adds or changes an operation of
  `jukelet-api` regenerates `schemas/openapi.json`, `schemas/asyncapi.json` and `webui/src/lib/api-types.ts`: it
  rebases on `origin/main` and regenerates them again just before it is merged. The coordinator of the stages says
  whose turn it is.
- **The contract's version is given at the merge.** A row that changes `crates/jukelet-plugin-api/wit/` takes the
  minor version after the one on `main` when it is rebased for the last time, not the one it started with. D5 of
  0.4 takes 0.15.
- **`docs/config-schema.md` gets a section of its own for each row** ("History as built"), so that two rows do not
  edit the same paragraph.
- **No row waits for users.** What needs a signed-in user is built behind the seam of row P2 (a `Caller` with its
  grants) and of row H5 (an `Access` to profiles), and tested with callers the tests make. The loopback API passes
  a caller that may do everything until the users rows land.
- **Code and comments name no plan, row or decision number**: a comment says what the code does and why. What a
  trial showed goes into this plan or the pull request (`AGENTS.md`).
- **CI costs the project nothing since the repository is public** (2026-12-04): the Actions API reported no billed
  time for the three runs before `806ec879`. A pull request is still pushed when it is ready, not to try things.

### P. People and sessions in the core (F-SES-1 to F-SES-9, F-PRF-3, F-PRF-8, F-PRF-12, F-RULE-7; S-08, S-14, S-15,
S-17, S-21)

| id | what is built | needs hardware | state |
|---|---|---|---|
| P1 | `Setup` gets `Default` and `StationSetup` a constructor, `StationSetup::new(key, profiles, output)`, and the core's tests build them with `..Default::default()` and the constructor. A new field then no longer touches about 45 test files. This helps every lane of 0.5 | no | yes (2026-12-11). `Setup` derives `Default`: a household with nothing set up, from which a core starts and refuses every surface (a new test). `StationSetup` has no `Default`, as no key, profile or output stands for none; a station with a light sets it by a struct update. The core's tests and its bench name only what differs from the default; no test changed what it asserts. The host's tests build no `Setup`, and the host still names every field. Left as they are: the domain's `Item` and `Placement`, built in full in 41 and 21 test files, which have no default either |
| P2 | The caller seam of the host's API: `Caller { user, acting profile, grants }`. The grants are: control playback; activate private profiles (which ones); override standing restrictions; see profiles (which ones). Every API method of the node takes a caller. `Caller::local()` (the household profile, every grant) serves the loopback API until sign-in exists | no | yes (2026-12-11): `jukelet_host::caller` with `Caller` (user, acting profile, grants), `Grants::of`, the four grants of ADR 0013's table worked out from a role of ADR 0036 in one function, cell by cell as the ADR has them except D311, and `Access` (every profile or a set). A caller does not answer as its role, so operations decide from its grants. `Caller::user` refuses an acting profile the user may neither view nor activate. `Caller::within` only narrows, for a token's scopes, and drops an acting profile the narrower caller may not view or activate. Every operation of `node/api.rs`, the tile and the stream's snapshot included, takes a caller; none checks it yet. The server's guard passes `Caller::local()` (the administrator's role without a user, permitted every profile) to a request from a loopback address without a forwarding header (ADR 0023) whose `Host` and `Origin` name this machine, and refuses any other; the browser's node passes it too. Not built: D312, D313, the other rows of ADR 0013 as grants, a token's "confirmation pending", the stream's events per caller (P6) |
| P3 | All the household's profiles in the core, and a fuller session record (F-SES-1, F-SES-9). `Setup.profiles` holds every profile, offered on a station or not. The household profile is the owner when nobody is named. A session records its origin (station and surface, user, or rule) and the account it streams with at its start; D244's check and the request read that record | no | yes (2026-12-11). `Setup.profiles` holds every profile of the configuration, offered on a station or not, and `Setup.household_profile` the one `household.profile` names; without it the core makes `Profile::household()`, keyed `household`, which sees no screen and has no volume ceiling (D254). A profile of the household's own keyed `household` is the household's profile where `household.profile` names none, so a configuration that had one still loads; a `household.profile` that is no profile is refused. `Core::profile` and `Core::household_profile` read them. A session holds its owner, its origin (`SessionOrigin`: a station and its surface, a user, or a rule) and the account of each source that its first request for an item of the source named (D318), which a change of the configuration that takes the account away drops; its queue, next, previous, oops, going on with what the output let go of while paused (D234) and an announcement's restore carry it, and the request, the sign-in check and D244's busy check read the account from it. `SessionInfo` says the origin and the accounts. Only presses and rules start sessions so far, so nothing is owned by the household profile yet (P7, P13), and a rule's session belongs to the station's active profile until P13 (D253). Sessions are not kept in the store, so a node started after this change finds nothing of the older code's to read; the power-cut test is unchanged. For a household of presses the one change is that the account no longer moves during a session when a mode starts or ends or a profile's value changes. Not built: D254's "no history", for the history rows |
| P4 | Private profiles (F-PRF-3, F-PRF-8, F-PRF-12; S-08 bullets 1, 2 and 4; S-17). New keys `visibility: private` and `allow-switch-back-on-device`. A private profile is refused in `selectable-profiles`, as a default profile, in `profile.switch` and in rules. Only `station.switch-profile` with the grant activates one (`not-permitted` otherwise). The return to the default profile is on by default after 30 minutes and only its delay can change; `stay-while-own-session-plays` is refused for a private profile. The device's profile switcher works while a private profile is active only if that profile allows it. To decide here: whether a private profile keeps history by default; F-STAT-6's example, a private profile, suggests not, and today every profile keeps history once the household does unless it says `history: false` | no | yes (2026-12-12). A profile takes `visibility: private` and `allow-switch-back-on-device`, without which a device may not switch away (D370). A private profile is refused in `selectable-profiles`, as `default-profile`, and in a `profile.switch` of a placement, a gesture, a scene or a rule; `stay-while-own-session-plays` is refused for one, and `allow-switch-back-on-device` on a public one (D373). The core holds a private profile as a station's active one beside those the station offers: only `Input::SwitchProfile` makes one active, and `station.switch-profile` does so only for a caller whose grant to activate private profiles covers it (`permission`, `not-permitted` otherwise). While one is active that does not let devices switch, its keys of profiles and its switcher are marked unavailable and refused, with the event `SwitchHeld`; so is a key whose press runs a list of steps with a switch, a scene's, which is refused as a whole (ADR 0009); a rule and the API still switch away (D371). `switch.pin` is refused for a private profile, as no device switches to it. A private profile returns after 30 minutes or after its own `return`, and never stays while its session plays; that session keeps playing and stays its own (S-17, a core test). A change keeps a private profile active while the household still has it as private, and the station goes back to its default otherwise. The JSON Schema excerpt of `config-schema.md` no longer requires `return` of a private profile. Not built: which private profiles are a user's own comes with the users rows (D255); until then the tests make callers. The API still names a private profile (`station.profile`, `ProfileChanged`, the node's log): that is P6, and the only caller now, the loopback one, may see every profile. Whether a private profile keeps history by default is D374, put to the owner and not built. Not refused: `household.profile` naming a private profile, which the review of #245 left as it is. Not tried on a device |
| P5 | No trace of a private profile on devices (F-SES-6, C-04, NF-PRIV-1; S-08, S-14 bullet 5). The active-profile widget says "private" with a neutral mark. The owner badge shows "another profile" for a private owner. A public owner the station does not offer gets its own badge. `say.profile` speaks no name | no | yes (2026-12-12). While a private profile is active, the active-profile widget shows `private` and 👤, and "who is listening?" says `listening-private` (D372). The owner badge reads "another profile" with 👤 for a private owner and keeps the title of what plays (S-14 bullet 5). The badge follows D262: whenever the owner is not the active profile, also on a station with one profile and for a public owner the station does not offer; none for the household's profile. The tests of the badge in `sessions.rs` changed with D262: the active profile's own session has no badge now. The reference images did not change, nor did the domain's tile types: 👤 is an emoji of the renderer's font. Not built: the MQTT state and the Home Assistant entity, which have no row in this plan. Not verified: whether the mark and the word can be read on the Mini and the XL (section 4) |
| P6 | No trace in the API and the log. The `owner` of `playback.now-playing`, `station.profile` and `ProfileChanged` read `private` for a caller who may not see the profile. The log says "a private profile". This covers the stream's live events, which `follow` in `server.rs` sends to every subscriber alike, and not only its snapshot. It also covers two leaks found in the review of #245. The local MCP bridge runs as `Caller::local` and offers `station.profile` and `playback.now-playing` (`crates/jukelet/src/mcp/catalogue.rs`), so it names a private profile to an assistant: hiding a profile only from a caller who may not see it leaves that open. `station.switch-profile` answers `permission` for the key of a private profile and `not-selectable` for an unknown key (`node/api.rs`), which tells any caller that a key is a private profile (threat model 4.8). `history.list` belongs to this row too (D454): the bridge does not offer it, and this row offers it with the rule that the bridge names no private profile or its history to an assistant (`OFFERED_QUERIES` and `REFUSED` in `catalogue.rs`, the generated `docs/reference/mcp-tools.md`, `run/assistant.md`) | no | |
| P7 | Acting profiles in the core (F-SES-9, F-SES-2). Each playback input says who acts: a station, a user (with acting profile and grants) or a rule. A user is bound only by output and household restrictions. The owner is the user's acting profile, otherwise the household profile | no | |
| P8 | The remote's commands: `playback.play {output, item}`, `playback.pause`, `playback.resume`, `playback.set-volume`, each made by a caller | no | |
| P9 | Suspension (F-SES-4, F-SES-5; S-14, S-22 bullet 4). A play from another owner suspends the current session: item, position, queue, volume and account are kept, and progress is written as on a pause. One suspended session per owner and output, kept for `household.sessions.keep-suspended` (12 h by default), and across a restart. A takeover from another app suspends the session instead of ending it | no | |
| P10 | "Back to mine" (S-14 bullet 3). A key and slot action `playback.back-to-mine` for the station's active profile. An API command `playback.resume-mine {output?}` for the caller's acting profile. Resuming is itself a takeover and restores the kept volume within the ceiling. A query `playback.sessions` returns the current session, the suspended ones the caller may see, and what someone else plays (D207, after D4's run on the reference speaker) | no | |
| P11 | Session protection (S-14 variant). New profile key `session-protection`. Another profile's play, next, previous and louder are refused with the feedback `protected`; its stop pauses instead. Pause and quieter always work. The owner, output-scoped rules and callers with the override grant pass | no | |
| P12 | A busy account becomes a takeover (F-SRC-10; S-21 in full). From a station, the start takes over the other output's session: the core stops that output and suspends its session, unless it is protected. From the remote, the answer is `account-busy`, which the client confirms by sending the command again with `take-over: true` | no | |
| P13 | Rules own what they play (F-SES-9). `play` takes `with: { profile }`. A play of a profile-scoped rule belongs to that profile, otherwise to the household profile. The check of restrictions still uses the station's active profile (D101) | no | |
| P14 | An output-scoped `volume.max` lowers the volume when it starts to hold and when an override of it ends (`docs/architecture/flows.md:234-263`). `enforce` also brings the volume back down after a change made elsewhere (F-RULE-3). The `volume-ceiling-by-time` template takes both (S-15 bullet 3) | no | |
| P15 | Overrides (F-RULE-7, C-01; S-15 bullet 4). A user's command refused by a standing restriction says `overridable` when the caller has the grant. `rules.override {rule, until}` lifts the rule until that time; the override is kept across a restart, ends by itself and is appended to the journal `audit`. `rules.explain` shows it. Devices cannot override | no | |
| P16 | The contract's next minor version, with groups. The device record gets `coordinator: option<string>` and `grouping`; new calls `join(device, coordinator)` and `leave(device)`. A change of groups is reported as `devices-changed`. While grouped, only the coordinator reports transport. The simulated output gets groups and the output suite gets `check_grouping`. The local output and Spotify Connect answer `not-supported` | no | built (2026-12-11), against the simulated output only; nothing tried on a device. Contract 0.16 (D270): `grouping` and `coordinator` on the device, `join` and `leave`, a change of groups as `devices-changed` before what follows from it. A group is one device to the host: a call made for a member acts on the group, and only the coordinator reports. Not decided by the documents, chosen here: the coordinator names none; `leave` of a coordinator splits its group up and it plays on (ADR 0014's "splitting"); a coordinator that joins brings its members along. The refusals come before a call that changes nothing. A coordinator that leaves outside the host while a member takes the group over hands its request to that member, which reports it at once under its own identifier; the old coordinator does not report it `stopped`, and a host that hears of a request from another device takes it for moved there (from the review of the pull request). `check_grouping` checks `devices-changed` after every join and leave, and, where the harness can, a group made outside the host, a hand-over and a coordinator that goes away; the output suite checks a member's own volume and a group made outside the host; thirteen broken outputs show what they catch. The Sonos plugin declares no grouping and names no coordinator until P17, and does not conform to 0.16 until then (P17 says why no suite catches it). Once it reports groups, a play the core of today makes for a member is reported by the coordinator, which that core does not expect, and a request handed over is reported by a device the host of today does not follow it to: P17 lands with or after P19 |
| P17 | Groups in the Sonos plugin. It reports each speaker's coordinator; `join` as an `x-rincon:` address on the member; `leave` as `BecomeCoordinatorOfStandaloneGroup`. Both actions are from memory and must be checked on a speaker, with the date. Until this row the plugin does not conform to contract 0.16: of speakers grouped in the Sonos app it reports the group's playback under the member it was asked for and names no coordinator, which is the suite's broken output `HidesItsGroups`. No suite catches it yet: the plugin's harness does not group speakers outside the host, so the output suite meets each speaker alone, and no speaker declares `grouping`, so `check_grouping` does not apply. This row gives the harness `regroup_elsewhere`, `hand_over` and `remove` over the simulated topology and passes both suites. It lands with or after P19, which comes after P18: before P18 the core does not expect a play made for a member to be reported by the coordinator, and before P19 the host does not follow a request reported by another device, so after a hand-over the old coordinator's session stays playing for ever and a stop from its station goes to a speaker that plays nothing (the core ignores the new coordinator's report). To check on a speaker, with the date: the topology event when a speaker joins and leaves, in the Sonos app and through `join` and `leave`; that only the coordinator's transport and position follow a group's stream; a member's own volume in a group; and what happens when the coordinator leaves in the app while the group plays: whether another speaker takes the group over and plays on, which the contract reports as a hand-over (the plugin's tests assume it does), or the group stops | yes, to verify | |
| P18 | Groups in the core (F-SES-7). A group is one output with one session. Joining suspends the joining speaker's session and extends the group's. Splitting leaves the session with the coordinator; speakers that leave have none and may resume their own. Every member's restrictions apply, the strictest per key wins, and volume ceilings apply per member. A play from a member's station takes over the whole group | no | |
| P19 | Groups in the host and the API: groups followed from `devices-changed`; commands `output.join {output, to}` and `output.leave`; groups shown in `node.overview` and `playback.sessions`. The host follows a request reported by a device other than the one it made the request for as moved there, with its session (contract 0.16: a member that takes its group over outside the host), so that the session goes on under the new coordinator and a stop from its station reaches the speaker that plays; a host test hands a group over in the simulated output and checks both. A member that names a coordinator the output does not list is taken as in no group. P17 lands with or after this row. To check on a speaker with P17's trial: a group taken over in the Sonos app plays on under the new coordinator's session, and the old coordinator's station shows nothing | no | |
| P20 | The scenarios as tests in a file of this stage: S-08 without MQTT, Home Assistant and history; S-14 with a profile key in place of the card; S-15; S-17; S-21; S-22's last bullet | no | |
| P21 | S-14, S-15 and S-21 once by hand on the reference speaker and deck (S-21 needs a second listed account, D85). Groups only if a second speaker is available | yes | |
| P22 | Tokens that a program carries (ADR 0023, F-USR-2): a user makes a token with a name, an expiry and scopes (`read`, `control`, `administration`, each optionally limited to profiles and stations), never more than the user's own grants, and revokes it; the API takes it as a bearer token and narrows the user's caller with `Caller::within`. Making a token refuses one whose narrower grants drop the user's acting profile, which `Caller::within` would otherwise drop silently (the review of #222). Row C4 of [`plan-0.6.md`](plan-0.6.md), the local MCP bridge moving from the loopback caller to a token, depends on this row | no | |

| id | main files | shared or generated files it changes | depends on |
|---|---|---|---|
| P1 | core `lib.rs` (`Setup`), `crates/jukelet-core/tests/*` | none | D5 |
| P2 | `crates/jukelet-host/src/node/api.rs`, `server.rs`, `tests/api.rs` | none, but agree the shape with the users rows | – |
| P3 | core `lib.rs`, `playback.rs`, `profile.rs`, `config.rs` | none | P1, D5 |
| P4 | core `config.rs`, `profile.rs`, `lib.rs`; `jukelet-api/src/station.rs`; host `api.rs` | `config-schema.md`, `schemas/*.json`, `api-types.ts` | P2, P3 |
| P5 | core `navigation.rs`, `messages/*.ftl`; domain `tile.rs`; render `tile.rs` | the renderer's reference images | P4 |
| P6 | api `playback.rs`, `station.rs`; host `api.rs`, `node.rs` | schemas, api-types | P2, P4 |
| P7 | core `lib.rs` (checks, inputs), `rules.rs` (`Facts`), `playback.rs` | none | P3 |
| P8 | api `playback.rs`; host `api.rs` | schemas, api-types | P2, P7 |
| P9 | core `playback.rs`, `lib.rs` (`RESTORED`), `config.rs` | config-schema | P3 |
| P10 | core `navigation.rs`, `config.rs`, `lib.rs`; api `playback.rs`; host `api.rs` | config-schema, schemas, api-types | P6, P8, P9 |
| P11 | core `profile.rs`, `config.rs`, `lib.rs`, `rule_log.rs`; api `surface.rs` | config-schema, schemas, api-types | P7, P9 |
| P12 | core `lib.rs`, `playback.rs`; api `surface.rs`, `playback.rs` | schemas, api-types | P8, P11, D5 |
| P13 | core `rules.rs`, `config.rs`, `lib.rs` (`rule_act`) | config-schema | P3 |
| P14 | core `volume.rs`, `rules.rs`, `config/templates.rs`, `lib.rs` (`settle_ceilings`) | config-schema | P1 |
| P15 | core `rules.rs`, `lib.rs`; api `rules.rs`; host `api.rs` | schemas, api-types | P8, P14 |
| P16 | `wit/plugin.wit`, `plugin-api/src/output.rs`, `sdk/simulators`, `sdk/contract`, `plugins/local-output`, `plugins/spotify/src/connect.rs`, `docs/plugin-api.md` | the WIT contract version | D5 (0.15) |
| P17 | `plugins/sonos/src/*` | none | P16 |
| P18 | core `playback.rs`, `lib.rs`, `rules.rs`, `volume.rs` | none | P9, P16 |
| P19 | host `node.rs`, `api.rs`; api `node.rs`, `playback.rs` | schemas, api-types | P8, P18 |
| P20 | `crates/jukelet-host/tests/scenarios_0_5_sessions.rs` (a file of its own) | none | the rows of each scenario |
| P21 | this plan, section 4 | none | P20 |
| P22 | host `caller.rs`, `node/api.rs`, `server.rs`, the identity data; api: a new module for tokens | schemas, api-types | P2, rows B4 and B5 of 0.4 |

**What can run in parallel:**
- P1, P2, P14 and P16 share no files and can start together.
- P17 runs beside everything once P16 is in.
- After P3: P4, P9 and P13 can run together. P7 can run beside P9, but P7 and P13 both change `rules.rs`, so they go one
  after the other.
- P5 and P6 can run together.
- P18 can run beside P10 and P12.
- The rows that regenerate `schemas/*.json` and `api-types.ts` (P4, P6, P8, P10, P11, P12, P15, P19, P22) merge one at a
  time and regenerate those files after each rebase.
- Almost every core row touches `lib.rs`, but each in different functions.

**What rows need from the users rows** (ADR 0023; rows B4 to B6 of 0.4):
- **P2** needs the signed-in user's acting profile, kept in the user's identity record, and the permissions to control
  playback, activate private profiles (own or permitted), override restrictions and see a profile.
- **P4** needs to know which private profiles are a user's own.
- **P15** needs the override permission and, for calls made with a token, "confirmation pending" (F-MCP-7).

Until those rows land, every row is built and tested with callers that the tests construct with and without each grant.
The loopback server uses `Caller::local()`.

**Where S-17, S-30 and S-10 belong:**
- **S-17 is this stage's** (P4): the owner of a session is already fixed when it starts.
- **S-30 belongs to the remote and virtual surfaces, which have no stage yet.** It needs the surface credential from ADR 0023. The tablet
  obeying Leo's limits is existing station behaviour.
- **S-10 belongs to stage H.** Its last bullet also needs P4's private flag and the users rows' per-profile
  permission.

### H. History and statistics (F-STAT-1 to F-STAT-7, F-COL-1, NF-PRIV-1; S-08, S-10, S-15's audit criterion)

| id | what is built | needs hardware | state |
|---|---|---|---|
| H1 | The storage port can erase a range of a journal's positions and read a journal's last position. Both go into the contract suite, `MemoryStore` and `SqliteStore`; `SqliteStore` also turns on `secure_delete`. F-STAT-5, NF-PRIV-1. Files: `jukelet-core/src/storage.rs`, `storage/contract.rs`, `storage/memory.rs`, `jukelet-host/src/storage.rs`. Shared files: none. Needs: none | no | yes (2026-12-11): `Write::Erase { journal, from, before }` drops the entries in `from..before`, and `Store::last` gives the position of the last entry ever appended (0 for none; truncation and erasure keep it). `Store::purge` removes the copies of what earlier batches deleted, answers `Done` or `Held`, and changes nothing the store holds. All three are in the contract suite, `MemoryStore` and `SqliteStore`; ADR 0040 (proposed) records them. Checked that day in tests against the bundled SQLite 3.54.1: `secure_delete` zeroes free space, but the write-ahead log keeps copies of old pages until it is truncated, and with journals that grow side by side page splits leave second copies of entries in pages in use, which stay after the erasure and a truncated log. `SqliteStore::purge` writes one page into the log and truncates it, which finds a reader that is reading, then runs `VACUUM` with its copy in memory and `wal_checkpoint(TRUNCATE)`, none of them waiting; a reader or another writer makes it `Held`. A reader that begins during the `VACUUM` holds it after the rewrite, with a log as large as the database. Measured on an Apple M3 Pro: 10 ms for a 3 MB database, 148 ms for 21 MB, 352 ms for 62 MB; it writes the database once more into the log. Not measured on a Raspberry Pi; not measured: the extra writes of `secure_delete`. Not covered: copies that the file system or the SD card's controller keep, and backups (J4) |
| H2 | The configuration gets switches and periods: `history` and `statistics` on a profile, and the household's switch and retention periods. Documented in `config-schema.md` as "History as built". F-STAT-1, F-STAT-6, C-06. Files: `jukelet-core/src/config.rs` (`ProfileDocument`, `HouseholdDocument`), `profile.rs`. Shared files: `docs/config-schema.md`; `ProfileDocument` is also changed by stage P (`visibility`). Needs: none | no | yes (2026-12-11): `household.history` and `household.statistics` are off without them (D279, D384); once the household keeps history, every profile keeps its own unless it says `history: false`, and its statistics unless it says `statistics: false`. Statistics are off without history, and that is not refused (D385). `household.retention.detail` and `household.retention.totals` take `90d` or `3y` (D386), 90 days and 3 years without them (D287, D387); `detail: none` keeps detail only until totals are made of it, and totals shorter than detail are refused (ADR 0017). `Profile::history` and `Profile::statistics` are the switches that apply to each profile, and `Config::history` (`HistorySettings`) the household's switches and periods; the core's `Setup` does not carry the household's switches yet, so the household's profile that the node makes, where `household.profile` names none, keeps no history until H4 gives it them. Documented in `config-schema.md`, "History as built" |
| H3 | A node identifier, made by the host at first start and kept in `state.db`. Record identifiers as ADR 0020 describes them (time-service time, a logical counter and the node), made by the core. F-NODE-3. Files: `jukelet-domain/src/id/`, `jukelet-core/src/lib.rs`, `jukelet-host/src/node.rs`, `jukeletd/src/run.rs`. Shared files: none. Needs: none | no | yes (2026-12-11): `NodeId` (`nod_` and 13 base-32 digits) and `RecordId` (`ses_`, `his_`, `chg_`, `aud_` or `evt_` and 26 digits: 48 bits of milliseconds, a 16-bit counter and the 64-bit node) in `jukelet-domain/src/id/`; their texts sort as they do. The host draws the node's identifier at random at the first start and keeps it in `state.db` (collection `node`, key `identifier`); one that cannot be read is replaced, and the log says so. `Input::NodeIdentified` gives it to the core before the collections are restored; until then identifiers carry node 0. `Core::record_id(kind)` (`jukelet-core/src/identifiers.rs`) makes an identifier and gives the write that keeps how far identifiers may go, which goes into the batch of the record that carries it. Built as recommended in D380: an identifier takes the time service's time, uncertain or trusted, and its time is not the record's, which the record keeps beside it with its confidence. Built as recommended in D381: identifiers stay ordered across a restart, also after a power cut and after a batch that is not kept (`identifiers/reserved`, at most one write a minute), up to 60 s ahead of the clock after a restart; a kept time that cannot be read, or that no identifier could follow, is passed over and said. Built as recommended in D383: `jukeletd restore` marks the database it puts back, and the node's first identifier after its clock is read begins 60 s past that time; `jukeletd/src/backup.rs` says what a copy put back on a second machine means. A node identifier of zero, which identifiers carry before the node is named, is never drawn and a kept one is replaced; without random bytes the clock's time serves, and the log says so. The counter carries into the next millisecond after 65536 identifiers in one. Sessions get record identifiers in H4 (D382). `jukeletd/src/run.rs` is unchanged: `Node::start_with` identifies the node for every program. Nothing asks for a record identifier yet |
| H4 | The recorder, as `jukelet-core/src/history.rs` beside `rule_log.rs`. It follows sessions the way `settle_counters` does (`lib.rs:1982`). It appends to `history/<profile>`, in the step's batch, one entry when an item first becomes audible and one when it ends or the node shuts down. Each entry holds: item, title, owner, session, output, station, origin, times with their confidence, heard time, finished, and started by itself. It writes nothing when history is off, and nothing for announcements or for playback started outside Jukelet. Core tests cover radio with an announcement and a foreign playlist. F-STAT-1, F-STAT-2, F-STAT-6. Files: `history.rs` (new), `lib.rs`, `playback.rs` (the session keeps the kind of press that started it). Shared files: none, but `playback.rs` and `lib.rs` are also changed by stage P. Needs: H2, H3. Each session gets a `ses_` record identifier (`Core::record_id`) when it starts, and history entries name the session by it, not by the session number, which starts at 1 again after a restart (D382, built as recommended and put to the owner) | no | yes (2026-12-12): `history::Recorder` follows the sessions after the rules of each step and writes to `history/<profile>` in the step's batch, an entry `started` (item, title, owner, output, station, origin, date) when a session's item is first heard (playing, not only paused) for a profile that keeps history, and `ended` (heard time, finished) when the session is gone, is replaced or the node shuts down. Every entry has `version`, `session`, and `at` and `confidence` from the time service. `started by itself` is the origin `queue` (D281). A session's `ses_` identifier (D382) is made when its start is written, not when it starts (D388). Heard time leaves out pauses and announcements, as the counters do (D280). `finished` is what progress decides for the note of the session's end. `playback.rs` is unchanged: a session already keeps what started it, and its state says whether it is heard. The household's profile that the node makes keeps what the household keeps, a change built before the recorder: `Setup::history` carries the household's switches. A session whose owner's history is switched off while it plays ends in the history then, with the time heard until then (D389); one that plays when it is switched on is not recorded (D450). A start whose batch the store did not keep (`StoreFailed`) is written again at the next step, so that no end is written without it; its end, had it one in that batch, is lost as to a power cut. Left open: `finished` is matched by owner and item only, so two speakers that end the same item of one profile in one step share it. Core tests: radio with an announcement and a foreign playlist, a story played to its end, a press that replaces a session, shutting down, history off, a start never audible and one only ever paused, history switched off while a story plays (the story plays on) and switched on while one plays, a start the store did not keep, a rule's play and what a queue plays next; the household's profile in `tests/profiles.rs`. The origin `remote` is not tested: nothing starts a session from the remote yet. Nor is a play of the household's own profile: no session belongs to it yet (rules play for a station's active profile); it records into `history/household` as any owner records into its journal. Documented in `config-schema.md`, "History as built", `run/configuration.md` and `use/everyday.md` |
| H5 | The host reads history through the port (no SQL, so the browser demo has it in memory), behind `Access` (see below). New query `history.list`: profile, period, `after`, a hundred entries per page, and a `not-recorded` state. New CLI command `jukelet history list`. Tests: the history criteria of S-03, S-22 and S-08. F-STAT-4, F-STAT-7. Files: `jukelet-host/src/history/read.rs` (new), `node/api.rs`, `server.rs`, `jukelet-api/src/history.rs` (new), `crates/jukelet/src/`, `tests/scenarios_0_3.rs`, `scenarios_0_4.rs`, `scenarios_0_5.rs` (new). Shared files: `jukelet-api/src/document.rs`, `schemas/openapi.json`, `webui/src/lib/api-types.ts`. The reader pairs a start with its end by their session and takes entries that have no pair: a start whose end a power cut or a failed batch lost is a play without an end, and an end without its start is passed over. Needs: H4 | no |yes (2026-12-12): `history.list` (profile; `from`, `to`; `after`) answers the plays of a profile's journal, read through the storage port by `history/read.rs`, a start paired with its end (D451), of the household dates of their start (D452), and the state `recorded` or `not-recorded`. A profile the caller's `Access` does not let it view is refused as one the household does not have (D453). An answer reads at most 1,000 entries for starts and 500 for ends (D451), refuses a reversed period and counts the undated plays it left out (D452), and says an unreadable entry in the log once. The MCP bridge does not offer the query until P6 (D454). `jukelet history list --profile <p> [--from] [--to]` prints a line a play. The criteria of history: S-03 (the radio is one play across two announcements, and they are not in it), S-22 (the story twice, the other's playlist not at all) and S-08 (a profile with history off records nothing, `scenarios_0_5.rs`; the private profile itself is stage P's). Host tests: pages of a hundred with ends after other starts, the bound for starts and the one for ends, entries without their pair and one that cannot be read, a period, a reversed one and the undated count, access, the household's profile, and `not-recorded`. The benchmark `crates/jukelet-host/benches/history.rs` (in CI) reads a year of 20 plays a day: see D451 for one answer. A `from` still reads from the journal's first entry, in bounded answers: reaching the last day of that year took 15 answers and 11 to 18 ms in all on an Apple M3 Pro, the node taking presses between them. Starting a period where it begins needs an index of positions by day, which H6's day index can give; a search by date over positions was not built, as the dates of starts need not grow with their positions (a clock corrected backwards, plays without a date) and a search could skip plays of the period. The review also found that the host told the core a store failure for its own journals (the audit trail, blocked interactions), so the recorder could write a kept start again and a play came twice: the host now gives the core the writes the store did not take, and the recorder writes again only lost starts; switching history off and on mid-play writes no second start (D450), which a core test now shows. Documented in `run/history.md` (new) and `use/everyday.md` |
| H6 | Totals (ADR 0017's rollups) and a day index. The core has a pure fold function. The host runs it every minute and at shutdown, and at start from a cursor record written in the same batch as the totals. Per profile and household date it keeps heard time, and plays and heard time per item, artist and series, with a cap and an "other" row. New command `jukeletd history rebuild`. The power-cut test also checks the cursor. Changed by H5 (2026-12-12): the day index also gives `history.list` the position where a period's first day begins, so that an answer with `from` does not read from the journal's first entry (see H5 for what that costs until then). F-STAT-3, NF-REL-2. Files: core `history.rs`, host `history/fold.rs`, `node.rs`, `jukeletd/src/main.rs`, `jukeletd/tests/power_cut.rs`. Shared files: none. Needs: H5 | no | |
| H7 | First statistics queries: `statistics.listening` (per profile and day), `statistics.top` (items, artists, series) and `history.status` (switches, oldest day kept). A host test covers S-10's first and third criteria, using an `Access` for Mia and Leo. F-STAT-3, F-STAT-7; S-10. Files: `history/read.rs`, `jukelet-api/src/history.rs`, `node/api.rs`, `server.rs`. Shared files: the generated API files. Needs: H6 | no | |
| H8 | The audit trail: a journal `audit`, kept as D83 keeps `blocked`. Each entry says who (`local` until users exist), what and its target, never the content. New query `audit.log` and CLI command `jukelet audit log`. Other lanes add entries to it: the overrides of S-15, change sets and sign-ins. Files: `jukelet-host/src/audit.rs`, `jukelet-api/src/audit.rs` (both new), `node/api.rs`, `server.rs`. Shared files: the generated API files. Needs: none | no | yes (2026-12-11): the journal `audit` of the state database, kept as `blocked` is. An entry has the time service's time and its confidence, who (`local`, or the user's name) and what to what: `config-changed` with the path of each edit and not its value, `signed-in` and `signed-out` with the source and the account, not who the service knows it as. `Node::audit(caller, what)` writes one and says whether it did; an entry the store does not take is said in the log and told as `state-not-kept`. The first entries: `config.change` that changes something, written once the change is found valid and before the node runs it, so that a change the trail cannot record is not made (`not-audited`), and one the node then does not run or keep gets a second entry `config-not-changed`; `account.sign-in.finish` that signed in and `account.sign-out` that signed out, written after the source did it, since an entry for each try would write one for every answer a pending sign-in is asked for: one the trail cannot record stands and is answered `not-audited`. What stays possible: a power cut between the entry of a change and the managed document taking its place leaves an entry for a change that was not made, without `config-not-changed`; one between a source keeping a sign-in or a sign-out and its entry leaves that without an entry. While no clock has been read (a time before 2020) the trail keeps only its newest thousand entries, as `blocked` does, so a thousand changes made before the time is known push the older entries out. No cheap bound was built: the store's journals drop entries only from their start, so the entries of a known time cannot be kept out of the count without keeping every entry after them, and an entry that repeats the one before it may be another change, of other values at the same paths. The paths of `config-changed` may name a profile by its key, often a child's name, and stay past 90 days while the trail has fewer than a thousand entries, also for a profile deleted since: H9 deals with it. Left: the pin of an item from a device (F-EXP-6), which no caller asks for, and the PIN that `jukeletd pin` writes outside the node; the overrides, change sets, sign-ins of users and history deletions add theirs with the same call. `audit.log` takes `after`, gives a hundred at a time with `more-after`, and answers `permission` (`administration-needed`) to a caller without the new grant `administer` (D316). `jukelet audit log [--node]` prints it, each entry with its position. Then (2026-12-12) `setup.finish`, `user.create`, `user.remove`, `user.set-role` and `user.set-password` write `setup-finished`, `user-created`, `user-removed`, `user-role-set` and `user-password-set`: the user's name and its role, never a password or the setup code, and nothing for a wrong code, a refused change or a role the user has already. As for `config.change`, the entry is written once the change is found possible and before `identity.json` is written (`Users`' trace), so a change the trail cannot record is not made (`not-audited`), and one whose file then cannot be written gets `users-not-changed`. Who may do these is B5's; `docs/run/audit.md` describes the trail. Then (2026-12-12) these leave an entry too, by this machine (`local`): `jukeletd user password` writes `user-password-set` to the trail in the state folder's `state.db` before the identity data (`jukelet_host::audit::write_local`, the store's busy timeout beside a running node), changes nothing when the trail cannot have it, and follows a change it cannot keep with `users-not-changed`; the node writes `setup-code-made` before it makes a code as it begins to wait for its first administrator, at a start without users and when they are all gone, and makes none the trail cannot record. A code made in place of one entered wrong five times is written as `setup-code-replaced` (D391), and the guessed code is void at once, also when no new one can be made; a failure is said in the log once until the trail takes an entry again. `jukeletd run` reads its clock before it takes its users, so that the start's entry has the clock's time |
| H9 | Retention and deletion. At start and daily the host drops detail and totals older than their periods. New command `history.delete` (a profile, optionally a period) removes detail, index and totals in one batch. Changed by H1 (2026-12-11), see D288 and ADR 0040: the deletion's batch also keeps a record that a purge is owed; after the batch the host calls `Store::purge`, again at start while the record is there and after a while (this row fixes how long; never at once or in a loop, as a held purge may have written the whole database again) while it answers `Held`, and logs an error once for each kind; a purge that is done deletes the record. Retention does not purge. This row also decides and measures, on a Raspberry Pi, where and when the purge runs: on the node's own connection while the node is idle, never on the path of a press (a purge holds the write lock, so on a second connection the node's batches wait and fail once it outlasts the busy timeout); its time and memory (about the database's size); and the size beyond which a database is purged another way (ADR 0040). The power-cut test cuts the power between a deletion and its purge and checks that the purge comes after the restart; it has not exercised an erasure before. It answers `permission` outside `Access` and is written to the audit trail without content. The audit trail's entries `config-changed` name profiles by their key in their paths (often a child's name), its entries of users name users, and both stay past 90 days while the trail has fewer than a thousand entries, also for a profile or a user deleted since: the deletion of a person's history reaches those paths and user names, or this row says why not. Changed by J3 (2026-12-11): a backup (J1) or an export (J3) made before a deletion still holds what it deleted, and no purge reaches it; while one is being taken the purge answers `Held`. The documentation of `history.delete` and of `jukelet history delete`, and the answer of the latter, say that whoever deletes a history deletes the older backups and exports too. New CLI command `jukelet history delete`. F-STAT-5, NF-PRIV-1. Files: `history/trim.rs`, `node/api.rs`, `server.rs`, `jukelet-api/src/history.rs`. Shared files: the generated API files. This row lands before 0.5 ships: until it does nothing trims history, and the recorder writes about 60 KB a day for a household that plays music 8 hours a day (some 140 songs at about 450 bytes of history each, an estimate). Needs: H1, H6, H8 | no | |
| H10 | Interaction records, written only with statistics on, to `interactions/<profile>`: presses on placements (`Occurrence::Pressed`, `lib.rs:1059`), blocked attempts with the refusing rule, locked switching, and each counter's count at the end of the day. They go through a host buffer and are folded into totals. F-STAT-2, F-STAT-3. Files: core `history.rs`, `lib.rs`, host `history/fold.rs`, `node.rs`. Shared files: none. Needs: H6 | no | |
| H11 | Second statistics queries: `statistics.blocked`, `statistics.limits` and `statistics.unused`. `statistics.unused` lists placements with no press in the period, counting only profiles with statistics on, and names those profiles; the existing `screen.users` query says where a screen is used. A host test covers S-10's second criterion. F-STAT-3; S-10. Files: as H7. Shared files: the generated API files. Needs: H7, H10 | no | |
| H12 | Navigation from history. New smart collection rules `recently-played-of` and `most-played-of` (a profile, or `profile` for the active one, and `limit`), which the host answers the way a source answers `ListEntries`. With history off, the key shows a "no history" state and a press says so. New action `say.played-last` (F-ACT-10). F-COL-1, F-STAT-6. Files: `jukelet-core/src/collection.rs`, `config.rs` (`SmartDocument`), `lib.rs`, `message.rs`, host `history/answer.rs`, `messages.rs`. Shared files: `docs/config-schema.md`. Needs: H6 | no | |
| H13 | Export: `jukelet history export --format csv\|json` for a profile and period, built from the pages of `history.list`; the dashboard downloads from the same pages. F-STAT-5. Files: `crates/jukelet/src/history.rs`, `tests/cli.rs`. Shared files: none. Needs: H5 | no |yes (2026-12-12): `jukelet history export --profile <p> --format csv\|json [--from] [--to]` reads every page of `history.list` and writes the plays as CSV or JSON (D455). A field a spreadsheet would take for a formula gets a `'` before it; the query's values are encoded; the undated plays a period left out are said on standard error. The dashboard's download waits for the dashboard. CLI tests in `tests/cli.rs` and `history.rs`. Documented in `run/history.md` |
| H14 | Measurements on a Raspberry Pi 4 with its SD card and on a Zero 2 W: bytes written per hour while playing, press feedback with interaction records on, the daily snapshot, and the dashboard's queries over 90 days of a made-up household. Recorded in section 4 of the plan. Needs: H11, J2 | yes | |
| H20 | Later: heard time per hour of day, split at the hour and at midnight; new query `statistics.hours`. Needs: H6 | no | |
| H21 | Later: exploration statistics. Opened nodes and searches (the fact that one happened, not the text) become interaction records, with totals per node (ADR 0017's "category"); new query `statistics.explored`. Needs: H10 | no | |
| H22 | Later: card reads per card and unused cards, once card readers exist (F-CS-5) | yes | |
| H23 | Later: import of the JSON state export (ADR 0006's reversibility; needed by E1) | no | |
| H24 | Later: plugins read history with a per-profile permission (`svc-history`, F-PLG-3) [arch] | no | |

### J. Backups of state and identity (F-CFG-7, F-CFG-10, NF-REL-2; ADR 0006, 0028)

| id | what is built | needs hardware | state |
|---|---|---|---|
| J1 | `jukeletd backup --state <folder> --to <file>` takes a consistent copy of `state.db` with `VACUUM INTO` while the node runs. `--identity <file>` copies `identity.json`, readable by its owner only. `jukeletd restore` is refused while a node holds the folder's lock. Files: `jukeletd/src/main.rs`, `backup.rs` (new), `run.rs`, `jukelet-host/src/storage.rs`, `jukeletd/tests/backup.rs`. Shared files: none. Needs: none | no | yes (2026-12-11): `backup --state <folder>` takes `--to <file>`, `--identity <file>` or both, writes each beside its target and renames it into place, and never replaces a file. Nothing else of the folder is copied: `managed.yaml` is configuration and is copied as a file, the cache and `speech` are made again. `restore` takes `--from` and `--identity`, checks both first (SQLite's integrity check, a schema this program knows with the tables and columns it reads, identity data a node would read), moves the old database's log into its file, takes away `state.db-wal`, `-shm` and `-journal`, renames a synced copy into place, and writes the identity data owner-readable without reading the old file; an old database whose log cannot be moved is left alone. A node holds `state.lock` (`flock` on Linux and macOS, `LockFileEx` on Windows) while it runs, so a second node on the same folder is refused too; where the file cannot be locked (ENOLCK, unsupported) a node runs without the lock and says so, and a restore is refused. A backup takes no lock: during a restore it copies the old database or the new one; `jukelet-host/src/identity.rs` gained `read_copy` and `put_back`. Checked with the bundled SQLite 3.54.1 (libsqlite3-sys 0.40.0) and its documentation: copies taken while another connection commits are whole and of one moment, and a log left beside the database is played into a restored copy unless it is taken away. The lock was let go after `SIGKILL` on macOS; Linux is checked by CI. Not verified: Windows beyond a `cargo check` of `jukeletd` for `x86_64-pc-windows-gnu`, since CI builds no Windows; a power cut during a backup or a restore; the time and size of a copy on a Pi |
| J2 | Automatic snapshots: daily, when the state changed, kept in `backups/` with the last seven kept. `quick_check` runs when the database opens; on failure the node starts from the newest snapshot that passes and says so in the log and in `node.overview`. A schema migration takes a snapshot first. Files: host `storage.rs`, `jukeletd/src/run.rs`, `jukelet-api/src/node.rs`, `node/api.rs`. Shared files: the generated API files. Needs: J1 | no | |
| J3 | `jukeletd export --state <folder>`: every collection and journal as JSON with the schema version, and no identity data or secret, checked with planted secrets (threat model 4.9). F-CFG-6. Files: `jukeletd/src/export.rs` (new), `main.rs`. Shared files: none. Needs: J1 (both change the usage text) | no | yes (2026-12-11): `export --state <folder> --to <file>` writes every collection and journal of `state.db` as JSON (format `jukelet-state`, version 1, with the schema's version; written and described in `jukelet-host/src/export.rs`) into a new file readable by its owner only, written beside it and renamed. It reads in one read transaction (`Snapshot`, new in `jukelet-host/src/storage.rs`), takes no lock and runs beside a node. Meanwhile a purge answers `Held`, as during a backup; a restore that starts meanwhile waits for it up to SQLite's busy timeout only when it reads from the write-ahead log, and otherwise puts the database back while the export gives the one it began with (a test shows both); an export that starts during a restore gives the database before or after it. A value is given as the JSON text it is stored as, as text, or in hexadecimal, and a journal with the last position it gave, so an import gets the port's contents back; the port has no operation that sets a journal's positions, so H23 writes through the implementation or adds one. It names no collection or journal and gives whatever the database holds, also what later versions add. It never opens `identity.json`; the node's identifier stays in it (D400). Every string of a rule-log entry, in whatever shape it was written, has its addresses shown as the log shows them, the rest character for character; a rule-log entry that is not JSON is given as `left-out` and counted in the answer. An export or a backup made before a deletion keeps what it deleted (H9 says so). Checked with planted secrets (PIN, secret, webhook, an address with a password and a key, also in a rule-log entry of another version and in one that is not JSON), with a collection and a journal this version never writes, and while another connection commits. Measured on macOS (Apple silicon, release build): 1,000,000 rule-log entries and 100,000 records (a 282 MB database) took 7.7 s and at most 15 MB of memory, as 10,000 entries did; the file is 276 MB. Once every string of every rule-log entry was looked at, 1,000,000 entries, half with an address to cut, and 100,000 records (258 MB) took 3.8 to 5.0 s, 3.2 s of it user time against 2.3 s before, and at most 14.4 MB; the file is 235 MB. Also fixed from J1: two Unicode spellings of a backup's name are taken for one. Not verified: a Pi; Windows beyond a `cargo check` of `jukeletd` and `jukelet-host` for `x86_64-pc-windows-gnu`; an import |
| J4 | A history deletion replaces the automatic snapshots taken before it with a new one. NF-PRIV-1. Needs: H9, J2 | no | |

**Which rows can run at the same time.** Split the host's history code by concern (`read.rs`, `fold.rs`, `trim.rs`,
`answer.rs`). Then:
- H1, H2, H3, J1 and H8 can start together.
- J3 can run beside any row of stage H.
- H7 and H10 can run beside each other, and so can H9 and H12.

Two limits:
- **Rows that add an API operation go one at a time.** H5, H7, H8, H9, H11, J2 and the other stages' API rows all change
  `document.rs`, `server.rs`, `schemas/openapi.json` and `api-types.ts`.
- **H4 must be ordered against stage P's work on `playback.rs`.**

None of these rows changes the WIT contract version.

### M. Debts of M0 (F-PLG-4; open work of `README.md`)

**(1) Containment.**
- The node is single-threaded (`crates/jukelet-host/src/node.rs:7-10`) and runs on one thread behind a channel
  (`crates/jukelet-host/src/server.rs:14-16,298-306`).
- A panic ends that thread; a hang blocks it, and clients time out after `PATIENCE` = 5 s (`server.rs:74`).
- Source calls already pass through one wrapper, `Watched` (`node.rs:352,485`). Outputs and surfaces have no wrapper
  (`node.rs:786-806`).
- The plugin traits have no `Send` bound, and `crates/jukeletd/src/plugins.rs` shares instances through `Rc<RefCell>`.
- ADR 0004 asks for "the same deadlines" and for panics caught at the boundary (`docs/adr/0004-plugin-model.md:91-97`).

**(2) Validators.** The tools found today: `@redocly/cli` 2.90.0 (MIT, published 2026-12-10) and `@asyncapi/cli` 6.3.1
(Apache-2.0, needs Node ≥ 24.11). `openapi.json` fails Redocly's recommended rules (`docs/README.md:67-70`).

**(3) References in code, by kind:**

| Kind | Count | Rewrite |
|---|---|---|
| Plan files and "the plan of 0.x" | 65 lines | Say the rule or the reason in the comment itself |
| Rows ("row E4") | 149 lines | Delete them; history is in git |
| D-number tags (131 distinct) | 1020 lines | Keep the requirement or ADR ID; where a D-number stood alone, add the reason in one clause |
| "found by the review of D3" | 136 lines | Delete the provenance; the evidence goes to the pull request (`AGENTS.md:73-76`) |
| Text that is not a comment | 2 assertion messages; `tools/poc-migration/src/migrate.rs:24-35,1237-1261` and its fixtures | Plain words; regenerate the fixtures |
| Outside `crates/` and `plugins/` | `Cargo.toml` (4), `ci.yml:81` | Same as above |

There is one false positive: "D5" in a melody at `crates/jukelet-web/tests/deck.rs:45`.

| id | what is built | needs hardware | state |
|---|---|---|---|
| M1 | `catch_unwind` in `Watched` and new output and surface wrappers; a failed instance gets unavailable tiles and a notice. Fault injection: plugins in `sdk/simulators` that panic or hang on a chosen call; a test that another surface still answers. **Serves** F-PLG-4. **Files** `node.rs`, `sdk/simulators/src/faulty.rs`, `crates/jukelet-host/tests/containment.rs`. **Shared** –. **Needs** – | no | built (2026-12-11): every call of a source, an output and a surface, making and dropping one, and the calls `jukeletd` makes itself as it polls decks, speakers and outputs (through the instance's `Fuse`) run under `catch_unwind` (`node/contain.rs`); an instance that panicked is dropped and said once in the log, its placed items are unavailable and its devices detached. Entries of its lists keep their tiles: they play from what their list gave. `Faulty` in `sdk/simulators` panics or stalls on a chosen call. The notice is the log line; `node.overview` shows nothing until M2. Not done: what a failed output's devices were playing is not stopped and may go on, a stream until the output is made anew (M2); a panic while an instance is made still stops the start (D315). Not contained: the node in a web browser (`wasm32-unknown-unknown` aborts on a panic). Not verified: a real plugin that panics |
| M2 | Restart with back-off, then disable; shown in `node.overview`. First of all, an output that failed is made anew and stops what its devices were left playing: until then a stream plays on while the node, its tiles, limits and sleep timers take the speaker for silent (M1's test `an_output_that_fails_while_it_plays_is_said_to_leave_its_device_playing`). **Shared** `schemas` if the overview changes. **Needs** M1 | no | built (2026-12-11): the node makes anew a source, an output or a surface that failed (`Node::make_anew`, which `jukeletd` calls at each step): after 1 s, twice as long after each failure within 10 minutes, up to 5 min; at the fifth failure within 10 minutes it is given up until the node starts again or the configuration changes it (D294). A panic while an instance is made fails that instance, and the node starts, or takes the change, without it (D315); a reason the program gives still stops the start. `node.overview` lists each instance that waits or was given up (`failed`: kind, name, station, plugin, what happened, failures, seconds until it is made anew). The devices that a failed output was playing on, as the node knew them when the call that failed answered, are stopped by the instance made anew when it lists them within 10 minutes of the output's last failure; an output given up forgets them, and a node that shuts down makes nothing anew. What the program keeps of sign-ins (`KeptSignIns`) is called behind the boundary, and a panic as the configuration lets an instance go is said in the log. Not done: the WebUI does not show `failed`, and an instance given up comes back only with a restart or a change of its own settings (M8). Not verified: a real plugin that panics; whether a real output made anew stops what its earlier instance started: by their code, Sonos tells the speaker to stop, the local audio output's player ends with its instance, and a Spotify Connect instance made anew knows no session and stops nothing |
| M3 | A watchdog names the plugin call that stalls the loop; test: the API still answers within `PATIENCE`. **Files** `server.rs`, `node.rs`. **Needs** M1 | no | built (2026-12-12): the node's thread notes each plugin call it is in (`crates/jukelet-host/src/watch.rs`: the instance as the log names it, and the call by its name in the contract, or `making`); the server runs a watchdog thread that logs a call that has held the node for 1 s (D410), and once more when it returns, and a request the node does not answer within `PATIENCE` is told which call holds it. `jukeletd` and its demo write those lines to their own log. Test: `a_plugin_call_that_holds_the_node_is_named_and_the_api_still_answers` (a 6-s stall: 503 within 5 s naming the call, both lines, the node answers after). Dropping an instance is noted as its call `drop`, and what the program keeps of sign-ins under its own calls. Not verified: a real plugin that hangs. Open work: the log has no limit on these lines, two for each call, when a plugin's calls each take 1 to 3 s for a long time; and the cost of noting each call (a mutex taken twice per plugin call) is to be measured with the press-feedback benchmark on a Raspberry Pi, run through a watched thread |
| M4 | Sources and outputs each on their own thread, called with deadlines; a hung instance is abandoned and made again; the press-feedback benchmark is run again. **Files** `node.rs`, `crates/jukeletd/src/plugins.rs`. **Needs** M3 and your choice | no | not started |
| M5 | `schemas.yml`, run only when `schemas/**` changes; both CLIs pinned; a `redocly.yaml` that turns off `security-defined` and the 4XX rule until sign-in exists. **Needs** – | no | built (2026-12-11): `.github/workflows/schemas.yml` runs on pull requests that change `schemas/**`, `tools/schemas/**` or the workflow, and lints both documents with `@redocly/cli` 2.90.0 and `@asyncapi/cli` 6.3.1, pinned in `tools/schemas/package.json` and by its lockfile. `tools/schemas/redocly.yaml` turns off `security-defined` and `operation-4xx-response` until sign-in exists, and `no-empty-servers` too: each node's address is its own, and OpenAPI reads a missing `servers` as `/`; that was chosen over adding `servers`, so that this row changes no generated file while other rows regenerate them. Known warnings, which stay: 18 of `no-unused-components`, 16 of them the inputs of queries, whose fields the document spells out as parameters of the address, and `Message` and `Subscribe`, the event stream's, kept so that a client generated from the document has their types; one of `no-illogical-composition-keywords`, the `oneOf` of `BringBack`, whose enum has one way to finish a sign-in so far. AsyncAPI notes that version 3.1.0 exists. |
| M6a–f | Remove the references by area: core (749), host (256), plugins (140), the small crates (≈100), `jukelet-api` (36; regenerates `schemas/*.json` and `api-types.ts`), tools, `Cargo.toml` and `ci.yml` | no | not started |
| M7 | A seconds-long grep in the `check` job that fails on new references | no | not started |
| M8 | The WebUI shows the plugin instances that failed (`failed` of `node.overview`: what happened, how often, when the instance is made anew) and gives a way back from a browser. Open work left by M2: an instance given up comes back only when the node starts again or its own settings change; reloading an unchanged configuration makes nothing anew, and no page shows `failed`. Open work beside it, left by D361 of `plan-0.6.md`: the packs a node leaves out because they fail their checks, each with what is wrong with it, are said only in the log and by `jukelet config check`; no page shows them, and `node.overview` has no place for them. **Serves** F-PLG-4. **Files** `webui/src/`, `crates/jukelet-host/src/node/contain.rs`. **Needs** M2 | no | not started |

**Can run in parallel:** M5 with everything. The M6 rows with each other.

**Contention with the users rows:** M1–M4 edit `node.rs` and `server.rs`, which that session will also change
(`server.rs:18-21`). M6's `jukelet-api` row regenerates the same files it does.

**Open decisions:**
- **D293**, **How a hang is contained:** use threads with deadlines (M4). Reason: ADR 0004 asks for deadlines;
  restarting the whole process is the fallback.
- **D294**, **Back-off:** start at 1 s, double up to 5 min, disable after 5 failures in 10 min. These numbers are not
  measured. Built as recommended in M2.
- **D295**, **Validator cost:**
  - inside the `webui` job it adds about 0–1 rounded minute to every PR;
  - a path-filtered workflow costs about 1 minute only when schemas change, so use that.
- **D296**, **Open work named in comments:** write it as a plain "not done: …" sentence; open an issue only where you
  want it tracked.
- **D297**, **The M7 grep:** match only `(D<n>`, `, D<n>`, `D<n> of`, `row X<n>` and `plan-*.md`.
- **D315**, **A plugin that panics while it is made:** M1 takes the panic for the reason the plugin is not available,
  as an error the program gives: the node does not start, and a change of the configuration is refused. F-PLG-4 asks
  that a failing plugin not stop the core. Recommended: from M2 on, treat a panic while an instance is made as a
  failure of the instance, which starts without it and is made again with the back-off of D294; an error the
  program gives (an unknown plugin, settings it refuses) still stops the start, as it is a mistake in the
  configuration. Reason: a panic is the plugin's fault, which the household cannot correct in its configuration.
  Built as recommended in M2.
- **D410**, **When the watchdog names a call that holds the node:** after 1 s, once per call, and once more when it
  returns. Reason: ten times the press-feedback budget (100 ms), so that a call that holds presses back is named and
  an ordinary one is not. Not measured on a Raspberry Pi. Built in M3.

**Cannot be verified without real devices:**
- a real Stream Deck or Sonos call that hangs;
- whether a re-made deck instance can open the HID device while the abandoned thread still holds it;
- what threads per instance cost on a Raspberry Pi 4.

## 4. Runs on the project's devices

Nothing of 0.5 has been run on a device. What each stage cannot show without one:

### Stage P

- Sonos join, leave and topology events. This needs two speakers, and the D5 notes say the reference household has one.
- Whether a second stream on one Spotify account stops the first one (D208 assumes it), and how the stopped room reports
  it.
- Resuming a suspended Spotify or radio session hours later at its position, and in what order volume and position come
  back. Takeover by the Spotify app was never tried on the speaker (D4).
- Whether the "another profile" mark and the "private" widget can be read on the Mini and the XL.
- Enforcing the ceiling after the speaker's own buttons or app raise the volume.

### Stages H and J

- **Write volume.** The budget is 1 MB an hour (`performance-budgets.md:40`), and nobody has measured it as built.
  - Every batch is one transaction with `synchronous=FULL` (`jukelet-host/src/storage.rs:60-62`).
  - One append changes two pages (`storage.rs:202-221`). My estimate, from SQLite's default page size and not measured,
    is about 8 KiB into the write-ahead log, written again at checkpoint.
  - Progress already writes every 30 s while something plays (`progress.rs:35`).
- **Press path.** The stored batch is handed over after the tiles (`lib.rs:7825`), but the node loop waits for the disk
  to confirm the write before the next input. How long that takes on an SD card is unknown.
- **Other claims to measure:**
  - ADR 0017's "fast on a Raspberry Pi Zero" (line 76);
  - the size of the daily `VACUUM INTO` copy after 90 days;
  - catch-up folding at start against the 5 s start-up budget.
- **Only by hand on devices:**
  - a real power cut on a Pi (in CI, LazyFS covers the cursor);
  - heard time on the reference Sonos speaker, including pauses made in its app;
  - S-22 with the real Spotify app.

## 5. Where the documents and the code disagree

Read on 2026-12-11. A row that meets one of these either builds what the document says or records why not.

### Sessions

- **Rule plays.** A rule's play is owned by the active profile (`lib.rs:8203-8209`). ADR 0014 "Ownership" and F-SES-9
  say otherwise.
- **The account.** It is worked out again for every request (`lib.rs:7811-7823`). ADR 0014 says "a session records the
  source account it uses". A mode change mid-queue can change the account.
- **Takeover by another app.** It ends the session (`playback.rs:1112-1160`). ADR 0014 "Foreign sessions" says the
  session is suspended.
- **What protection blocks.**
  - F-SES-4 lets others only lower the volume or pause; ADR 0014 refuses only a play.
  - `lib.rs:230` says "Stopping always works (invariant 4)"; `docs/domain-model.md:180` says invariant 4 is "Lowering
    volume and pausing always work".
- **Volume ceilings.**
  - `volume.rs:8-10` says a ceiling binds only the station's surfaces and never lowers a volume. C-01 and F-SES-3 make
    output restrictions bind users, and flow 8 lowers the volume from 60 to 25.
  - S-15's "quiet-hours rule" lowers the volume, but the built `quiet-hours` template denies play
    (`config-schema.md:1864-1865`).
- **The owner badge.** Hiding it (`navigation.rs:1288-1292`) conflicts with F-SES-6 once owners come from outside the
  station.
- **Paused → Ended after an idle time** (ADR 0014) is not built.
- **Stale comment.** `playback.rs:21` calls ADR 0014 proposed; it was accepted on 2026-12-01.
- **D84** says sharing an output "waits for a case"; groups are that case.
- **Naming.** `flows.md:153` says `station.set-profile`; the API has `station.switch-profile`.

### History and the store

- ADR 0006 says writes are coalesced for 2 s, and `performance-budgets.md:135` says the same. In the code, every step's
  batch is applied at once with a full sync (`lib.rs:7825-7830`, `node.rs:4371, 5399`). ADR 0017's "never block the bus"
  is therefore not met either.
- ADR 0006's journal operations cannot delete the period that F-STAT-5 and ADR 0017 ask to delete (`storage.rs:27-40`).
  H1 added an erasure, a read of the last position and a purge to the port (D276, D288); ADR 0040, proposed, records
  them.
- ADR 0006 asks for a check at start, automatic backups and a snapshot before each migration. None of these exists
  (`jukelet-host/src/storage.rs:49-87`).
- ADR 0020 says every event and record carries a node identifier and a logical clock. Nothing does, and session numbers
  restart at 1 after each start. H3 added the node identifier and record identifiers; H4 gives them to sessions and
  history entries.
- ADR 0017 and `docs/architecture/README.md:156-157` say the recorder subscribes to the bus. The bus's events lack
  owner, origin and heard time, and the API stream is built from the host's state (`node/api.rs:1544`), not from the
  bus.
- Blocked attempts are already journaled twice without a profile: in `blocked` (`node.rs:6755`) and as `Restricted` in
  the rule log.
- F-STAT-3 asks for limit usage, but ADR 0017 lists no rollup for it.
- ADR 0017 sets retention defaults by variant (Full, Lite, Embedded), and the code has no notion of variant.
- ADR 0017 says "a user with the permission" may delete. ADR 0023 makes deletion a privileged operation, and ADR 0013
  has no permission for it.
- The configuration draft's `history` and `statistics` keys (`config-schema.md:140-141, 156-157, 422`) are refused today
  by `deny_unknown_fields` (`config.rs:1286-1328`).
- The threat model, section 4.9, names backups as a way tokens leak, but its mitigation covers only exports, packs and
  logs (`threat-model.md:118-122`). J1 added backups to it.
- F-CFG-10 is defined only in `docs/README.md:51`, not in `requirements.md`.

## 6. What the reading of 2026-12-11 did not check

Of people and sessions:

- the code of the D5 branch;
- the WebUI and `jukelet-web`;
- the Spotify Connect plugin's behaviour;
- how the Sonos plugin routes commands for a group member;
- whether "oops" or the play-and-pause replay (D19) leaves a trace of a private profile after the return to the default
  profile;
- the records of stage H;
- anything on real devices.

Of history and backups:

- The WebUI.
- The behaviour of `VACUUM INTO` and `secure_delete` in rusqlite 0.43 with its bundled SQLite, taken from memory of
  SQLite's documentation and not checked that day. J1 checked `VACUUM INTO`, and H1 `secure_delete` and `VACUUM`,
  later that day (see their rows).
- The full texts of `plan-0.3.md` and `plan-0.4.md`, the Embedded store, and MCP.
- Nothing was built or run.
