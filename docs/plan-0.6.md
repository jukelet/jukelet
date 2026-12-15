# Jukelet – Plan of milestone 0.6

> Working plan, begun 2026-12-11 with two of the milestone's pieces. The scope and the exit criteria are those of
> [`roadmap.md`](roadmap.md), section 0.6; this document only orders the work, and is kept current as
> [`plan-0.5.md`](plan-0.5.md) is.

Three pieces of 0.6 do not wait for users, roles and tokens (ADR 0023) and are planned here: the MQTT plugin with
Home Assistant's discovery (stage A), content packs (stage B), and an MCP bridge for an assistant on the node's own
machine (stage C, first row). The rest of the MCP adapter needs a token and its scopes for every call over the
network; its rows are in stage C and wait for the users rows of [`plan-0.4.md`](plan-0.4.md). The complete CLI gets
its stage once those are merged.

The rules of [`plan-0.5.md`](plan-0.5.md), section 3, hold for these rows too: one row a pull request, the API's
generated files changed by one pull request at a time, the contract's version given at the merge, no plan or
decision number in code.

## 1. Where these stages started

Read from `main` at `c97f3fd6` on 2026-12-11 (contract 0.14). Paths are relative to the repository; line numbers
are those of that commit. Three things found then:

- **A pack cannot yet refer to content in a way another household can use**: `explore:` names the household's own
  source key (`docs/config-schema.md:1391-1397`), and a podcast item is `feed/<household key>`
  (`plugins/podcasts/src/lib.rs:6-9`). Row B3 answers it.
- **No world of the contract fits an integration** that watches the core and sends commands. Row A1 adds one.
- Versions and licences of the crates named below were read on 2026-12-11 from crates.io and the crates'
  repositories.

## 2. Decisions

Taken as recommended, as section 2 of [`plan-0.5.md`](plan-0.5.md) says (the owner, 2026-12-11): a row builds what
is recommended and says so in its pull request, and the owner confirms or changes it afterwards. They are the
numbered points under each stage's table, D298 to D310 and D430 to D437, and those rows added later (D420 to D424 in
A1; D425 to D427 for what an integration is shown; D428, D429, D505 and D506 in A2; D551 to D559 in C2; D560 to D569
in C4; D570 to D579 in C3; D580 to D589 in C5; D590 to D599 in C6; D605 to D609 in D2; D610 to D619 in C7; D650 to D655
in D5; D660 to D669 in C8; D670 to D679 in C6's second stage).

## 3. Stages

### A. MQTT and Home Assistant (F-ACT-12, C-15; S-08's criterion of external state)

**What kind of plugin it is.** None of the four worlds of contract 0.14 fits
(`crates/jukelet-plugin-api/wit/plugin.wit:563-581`). The draft has no world that watches the core and sends commands
either (`docs/plugin-api.md:642-690`). It names `svc-commands`, `svc-now-playing`, `svc-limits` and `svc-progress`
(`docs/plugin-api.md:54-60`) but leaves them unspecified until 0.7 (`:639-640`). It would be a linked first-party plugin
(ADR 0004).

**What the host would have to offer it:**
- **The event stream.** It has only surface, playback and profile events (`crates/jukelet-api/src/stream.rs:30-72`).
  There is no volume, mode or limit event.
- **Commands.** The API has no volume command, and `scene.run` "waits for MCP" (`docs/config-schema.md:2276`).
- **Rule triggers.** They are a closed enum (`crates/jukelet-core/src/rules.rs:75-93`).

**What 0.3 gives already:**
- HTTP actions already call Home Assistant's REST services (`docs/config-schema.md:2150-2156`).
- Webhooks let Home Assistant fire rules, without a payload (`:2188-2212`).
- Scenes run from presses and rules.

**Scenarios.** None of S-05, S-13 or S-24 belongs here. S-13 belongs to B. S-05 and S-24 belong to the MCP adapter and
depend on tokens. A's acceptance is S-08's MQTT criterion (`docs/roadmap.md:231`).

**Dependence on ADR 0023 — independent except at three points:**
- A6 needs a command context. Every handler will check the permission from it
  (`docs/adr/0023-authentication-and-authorisation.md:52`), so MQTT needs a plugin principal.
- S-08 needs private profiles, which only a signed-in user enables (`docs/requirements.md:331-333`).
- A2's new commands need rows in the permission matrix (`docs/roadmap.md:213`).

| id | what is built | needs hardware | state |
|---|---|---|---|
| A1 | The contract's next minor version: the world `integration-plugin`. It exports `integration` (`changed`: the API's stream message as JSON; `answered`) and imports `host-api` (`command` and `query` by the API's names; they return at once and are answered later). Rust module, conformance test, `Plugins::integration`, the node hands every change to each instance. **Serves** F-ACT-12, F-PLG-1. **Files** `plugin.wit`, `crates/jukelet-plugin-api/src/integration.rs`, `crates/jukelet-host/src/node.rs`, `crates/jukeletd/src/plugins.rs`. **Shared** WIT version, `docs/plugin-api.md` §14, `docs/config-schema.md`. **Needs** – | no | built (2026-12-11), against the simulated integration only; no broker or service tried. Contract 0.17 (D298): the world `integration-plugin` exports `integration` (`changed`, `answered`, `poll`) and imports `host-api` (`command`, `query`). The section `integrations.<key>` (D299) gives each instance its `settings`, a `{ secret }` filled in by the host (D423). The node hands each instance the last state of every surface, output and station first, then every change (D422); it performs at its next step only the requests of an allowlist (a press, a stop, a switch to a profile neither private nor behind a PIN, no press on a PIN pad, four queries of a station's state; a private profile, which the configuration makes so, is not shown: its key answers as an unknown one, and a station in one or an output playing its session answers `not-shown`), as a caller that may only control playback and that the audit trail names by the integration's key (D421), at most 16 a step and 64 waiting (D424); `poll` gives each instance a turn on the node's thread at every step (D420). `integration::check` in `jukelet-sdk`, `SimulatedIntegration` in the simulators and `simulated-integration` in `jukeletd`; the boundary check lists the kind with its suite and requires it of every integration but `plugins/mqtt`, which implements no `Integration` yet (A4). Changed on 2026-12-12: an integration that panics, in a call or while it is made, is made anew after a wait and given up as a source, an output or a surface is (row M2 of 0.5), starts again from the state the node last reported (D422), and `node.overview` lists it under `failed` with the kind `integration` meanwhile (D411); the WebUI does not show `failed` yet (M8 of 0.5). What happened to a failed instance is said in `failed` as the log says it, for an integration also without the secrets of its settings, and cut to 500 characters; an integration that asks `node.overview` is told `not shown to an integration` in its place, as a plugin's panic may say what it was handed or saw, as a private profile's key in an event. A2 and A7 change other seams (the API, the core's rules) and stay their own rows. A3 (#229, merged before A1) is the client only; the plugin builds on this world from A4: it implements `Integration` over its `Link`, takes its password from the settings as the host filled it in, runs `integration::check` in a test and is linked in `jukeletd`'s `Plugins::integration` |
| A2 | What the entities need from the API: `volume` in `Playing`, a volume command, `scene.run`, a `mode-changed` event. **Serves** F-ACT-12, F-ACT-5. **Files** `crates/jukelet-api/src/{playback,station,stream,rules}.rs`, `node/api.rs`, `server.rs`. **Shared** `schemas/*.json`, `api-types.ts`. **Needs** –; serialise with every other row that changes the API | no | built, reviewed and merged (2026-12-12, #267: `afd09ca7` to `144f5c28` on `main`), against the simulators only. **What:** `Playing.volume`, the volume the output last reported, also in the stream, where a change of it alone is a `playback-changed` (a fade adds at most one per output every 2 s); `playback.set-volume` as a `volume.set` key of the output's station, answering the volume set (D428), after what a press did first, which a call no longer does to a sleep timer since the owner's decision in D428 (D520 to D523); `scene.run` as a key of the station, a pack's scene too, refused as a whole (D429); the topic `mode` with `mode-changed`, `station.mode`'s answer (D505); integrations and the MCP bridge may ask both commands, refused where a press would be, and are handed the volume and the mode as they are (D506). Both commands are checked against the station's active profile, as a press is. The core keeps the scenes (`Setup.scenes`); its inputs `SetVolume` and `RunScene` are apart from the play path. Permissions: both `control-playback`, guest refused. **First review** ("merge", five findings): (1) a scene's play is a `SessionOrigin::User` session, which #259 holds only by the output's and the household's rules, so a scene run on a child's station would escape the overrun of that profile's limit: left for whichever of A2 and #259 lands second, which holds it by the station's active profile's rules, as a press's play is (#259 does, D504 of [`plan-0.5.md`](plan-0.5.md)); (2) the integration guard checked only the active profile, while a press is also refused while the output plays a private profile's session: fixed with `playback_shown` and a new `station_shown`, tested after the station returns from the private profile; (3) the API ended a fade that yields to a press but did not start again the timers a press starts again: fixed (`Core::pressing_at`, also on a scene's trial copy), tested with a `from: last-press` sleep timer, and since replaced by the owner's decision in D428; (4) `playback.set-volume` answered nothing when capped: it answers `{ percent }`; (5) the `RunScene` doc named one case of `not-for-a-key` (now all four), and a plan number in a doc comment (gone). **Second review** of the fixes at `62d0a0e9`, with a re-check: "merge", no further finding. **Checks** at `62d0a0e9`: fmt; clippy with and without all features, of `jukeletd` without default features, of `jukelet-web` for wasm32 and of each commit; the workspace's tests with all features (one failure of `storage::lock::tests::a_held_folder_is_not_held_twice`, which A2 does not touch, passed three times after) and without (2470 passed); riscv32, xtensa; `mdbook build docs` and `tools/check-docs-site.py`; the WebUI's `api:check`, `check` and tests. After the rebase on #260 (`10db9255`; the schemas and `api-types.ts` regenerated unchanged, `history.delete` added to the examples of `tests/permissions.rs`): fmt, clippy with all features and of `jukelet-web` for wasm32, the tests of `jukelet-api`, `jukelet-core` and `jukelet-host` with all features (1695 passed), the MCP tests of `jukelet`, `mdbook build docs` and `tools/check-docs-site.py`; CI ran the rest. **Owed:** when the tokens reach `main`, whichever of them and A2 lands second sets `BY_TOKEN` to `Allowed` for both commands and gives `scene.run` the press's guard (`may_play_as` for the station's active profile, and for a switch step's target, refused with `token-cannot-act`); the volume cap needs nothing more, as the core applies it. Next, agreed by the owner: a guest's view of `node.overview` (D507, D508 kept for it): a caller with a guest's grants, decided by grant and not by role, is told that something needs attention and who can act, not the host's texts (`failed[].failure`, `state-replaced` and its `undone`, `snapshots-failed[].reason`, `purge-owed.waiting`), as an integration is told them, through the rules #261 made; the WebUI's box says it in the household's words, and `docs/reference/api.md` says it; then A7. Whether a call that is not made at the device counts as the last press for a sleep timer: decided by the owner on 2026-12-12 (D428), a call does not put off a sleep timer and during its fade ends the fade, the timer counting again from the call; built on `fix/sleep-timer-remote-calls` (D520 to D523). Not built: a WebUI control of the volume, and showing the mode in the WebUI |
| A3 | `plugins/mqtt`: rumqttc without TLS, settings (broker, user, password as `{ secret }`, base topic, discovery prefix), last will, reconnect with back-off, a made-up broker for the tests. **Serves** F-ACT-12. **Files** `plugins/mqtt/**`, `Cargo.toml`, `Cargo.lock`. **Shared** `config-schema.md`. **Needs** – (A1 for the trait) | no | built: the client, `jukelet-plugin-mqtt`, behind its own `Link` (publish plain and retained, subscribe, events); settings checked (`mqtt://` broker, user, password as a value the host reads from a secret, base topic, which is also the client's identifier, discovery prefix); `<base>/status` `online`/`offline` retained, the last will `offline`; clean sessions, at most once, a publish while not connected refused; `online` and the subscriptions sent first on every connection, a subscription the client could not take not kept; a message over 256 KiB neither sent nor passed on (said instead), one over 1 MiB ending the connection; at most 1024 events and 4 MiB of messages waiting for the node, the oldest messages dropped and said; a drop holding the node's thread 50 ms at most; reconnection after 1 s doubling to 60 s, from 1 s again after a minute connected; rumqttc 0.25.1 without TLS on a thread of its own; a made-up broker on the loopback in the tests. The boundary check knows the kind `integration`, without a suite until A1 adds one. Not built: wiring into the node and `jukeletd`, the section `integrations` (D299, A1). Not verified: against Mosquitto (A8) |
| A4 | Retained state per output and station (transport, title, volume, profile, mode); a private profile is published as `private`. `plugins/mqtt` implements `Integration` and runs `integration::check`, and leaves `NOT_IMPLEMENTED_YET` of the boundary check. What A1 owed here is built in the host (D425, D426): an integration is handed `private` in place of a private profile, of what its session plays and of its station's screen, also in the state a new instance is handed first, so the plugin publishes what it is handed and keeps a test that it publishes `private`. Owed from the review of the integration made anew: the old MQTT client's thread can outlive its instance and, sharing the client id, kick the instance made anew off the broker once. Owed from the review of the host's filter (#261), not built: after a station returns to its default while a private session still plays on its output, the whole public screen is handed `private` and a press on it is refused until the session ends, though `profile-changed` already names the default; only the keys that show what plays need masking. And the queries answer `not-shown` where the events hand the masked value (`station.profile`, `playback.now-playing`); they become one answer with the rule of P6 of `plan-0.5.md` ("three answers"), which #249 makes possible. **Serves** F-ACT-12, NF-PRIV-1, S-08. **Files** `plugins/mqtt/src/state.rs`. **Needs** A1, A2, A3; the private flag from the people work for the S-08 test | no | built in part: `plugins/mqtt` implements `Integration` over its `Link` and runs `integration::check` in a test; `jukeletd` links it as `mqtt`, with its settings read from the instance's (`broker`, `user`, the `password` the host filled in from a secret, `base`, `discovery`). It keeps on the broker, retained, one JSON message for each station (the active profile and those that can be chosen) and each output (transport state, title, item, owner) (D367), from the stream's events as the node hands them, and leaves nothing out of its own (D366): a private profile, and the title and owner of what its session plays, arrive as `private` and are published so, which a test of the plugin holds it to, with the events in the form the host's filter gives them. It asks the node nothing. All of it again on every connection; a message larger than the client sends takes away what the broker kept for its topic. The log says, through the connection `jukeletd` hands the plugin, when it connects, why a connection broke or could not be made (once for each reason), and a message too large to send; a broker's text with a `@` in it, which may hold a password, is never quoted, and the host leaves the secrets an integration was handed out of why it cannot be made. The boundary check no longer exempts any plugin from its suite. Not built: volume and mode, which wait for A2 (`volume` in `Playing`, a `mode-changed` event); a station or an output that the configuration takes away is not taken off the broker, which A5's discovery, which follows the configuration, is the place for; the old client's thread, which can outlive an instance made anew and kick it off the broker once (above); what the review of the host's filter owes (above), which is the host's. Not verified: against a broker (A8); S-08 with a real private profile, end to end through the host's filter and the plugin, which are tested apart |
| A5 | Device discovery (`homeassistant/device/<node>/config`, with `origin`): sensors, select (public selectable profiles, mode), number (volume), button (scene, stop), Jukelet events as `device_trigger`. Sent again on `homeassistant/status` = `online`; entities that went are cleared. Snapshot tests. **Serves** F-ACT-12, C-15. **Needs** A4 | no | not started |
| A6 | Command topics to API commands through `host-api`, with an allowlist; refusals logged. **Serves** F-ACT-12. **Needs** A5 | no | not started |
| A7 | Trigger `when: { integration: <key>, event: <name> }`, fired as the draft's `rule-trigger` (`docs/plugin-api.md:539`). **Serves** F-RULE-0. **Files** `crates/jukelet-core/src/rules.rs`, `crates/jukelet-core/src/config.rs`. **Shared** `config-schema.md`. **Needs** A1, A3 | no | not started |
| A8 | By hand against Mosquitto and Home Assistant, including restarts of both; recorded in the plan. The broker's `message_size_limit` (payload bytes, applied globally, 0 and so no limit by default; mosquitto.conf(5), checked 2026-12-11) is set to at most 1 MiB, so that no retained message the client cannot read, which would end each of its connections, is kept on a topic it subscribes to; `max_packet_size`, 2,000,000 bytes by default since Mosquitto 2.1, does not keep it out | yes | not started |
| A9 | Later: the Home Assistant WebSocket plugin, signed in with a long-lived token from the secrets. **Serves** C-15 | no | not started |
| A10 | Later: Home Assistant events as Jukelet triggers, through A7 | no | not started |
| A11 | Later: Home Assistant services as tile and rule actions. **Shared** WIT (an action extension point) | no | not started |
| A12 | Later: Home Assistant as a time source (ADR 0018). **Shared** WIT | no | not started |
| A13 | Later: the WebSocket rows by hand | yes | not started |

**Can run in parallel:** A1, A2 and A3 (they touch different files and different sections of `config-schema.md`). A7
alongside A4–A6.

**Open decisions:**
- **D298**, **Contract shape:** mirror the API (JSON commands, queries and stream) rather than the draft's typed
  `svc-*`. Reason: one surface for the WebUI, MCP and integrations, with the same scopes later. Put to the owner,
  built as recommended in A1.
- **D299**, **Configuration:** a new section `integrations.<key>` with `plugin` and `settings`. Reason: it is built as
  `sources` and `outputs` are, and allows two brokers. Put to the owner, built as recommended in A1.
- **D300**, **Client:** rumqttc 0.25.1 (Apache-2.0, released 2025-11-21, last commit 2026-05-01). Reason: most widely
  used, and its packet types (re-exported `mqttbytes::v4`) can build the test broker. Keep rust-mqtt 0.6.0 (no_std, MIT
  OR Apache-2.0 on crates.io; GitHub says Apache-2.0) for the Embedded variant. Put to the owner, built as recommended
  in A3; checked 2026-12-11: 0.25.1 is still the latest release and 2026-05-01 the last commit, and without its default
  features it adds flume, fixedbitset, spin 0.9, lock_api and tokio-stream, MIT or Apache-2.0, to the tokio the node's
  server links. Excluded:
  - paho-mqtt 0.14.0 (EPL-2.0), which is not in `deny.toml:13-30`;
  - minimq 0.13.6 (MIT), which speaks MQTT v5 only;
  - ntex-mqtt 10.0.2, which brings its own runtime.
- **D301**, **Testing:** a made-up broker in the tests, not rumqttd 0.20.0 (Apache-2.0). Reason: rumqttd pulls in axum
  0.7, clap and Prometheus, compiled on two test runners. Mosquitto runs by hand, as a separate program. Put to the
  owner, built as recommended in A3.
- **D302**, **Which commands MQTT may send:** only control commands from the allowlist, never private profiles, and
  broker credentials by default. Reason: anyone with broker access gets these commands.
- **D303**, **Actor of MQTT's commands under ADR 0023:** a plugin principal with its granted `commands: [names]`. The
  users rows are told. Not built: until that principal exists, A1 performs an integration's requests as D421 says.
- **D420**, **Whose thread an integration waits on:** `poll` in the contract, called by the node on its own thread at
  every step, rather than a program polling its plugins outside the contract. Reason: it serves a linked and a
  sandboxed plugin alike, and an integration's requests and answers stay on the node's thread. Put to the owner,
  built as recommended in A1.
- **D421**, **What an integration may ask until D303:** an allowlist, as the household's profile (ADR 0013):
  `surface.press` on a surface that does not show a PIN pad (ADR 0023: a confirmation by the caller itself does not
  count), `playback.stop`, `station.switch-profile` between public profiles that ask for no PIN, and the queries
  `node.overview`, `station.mode`, `station.profile` and `playback.now-playing`. Every other name, an operation of the
  API or not, also a new one, is refused with `permission` until it is added. A private profile (`visibility: private`;
  a user's own profiles are what the user may make active, not what is private) is not shown: a switch to one is
  answered as one to a profile the household does not have, and a station in one, an output with such a station or
  playing a private profile's session, and a switch of such a station are answered one fixed way, `permission`,
  `not-shown`. A station is not switched out of a private profile, which its devices may not leave either unless the
  profile allows it. Reason: anyone who reaches the broker reaches these requests (D302), and the handlers of the API do
  not check the caller's grants yet. No other press reaches a private profile, as the configuration lets no key, gesture
  or scene switch to one and no station offers one; the station's profiles are therefore not refused, as the local MCP
  bridge does not refuse them either. Put to the owner, built as recommended in A1 (after the review of #239 and its
  re-check).
- **D424**, **How much an integration may ask:** the node performs at most 16 of an instance's requests a step and
  keeps at most 64 waiting; one asked beyond them is answered `unavailable`, `too-many-requests`. Reason: a plugin
  that asks without end must not hold the node's thread. Put to the owner, built as recommended in A1.
- **D422**, **What a new instance starts from:** the event the node last reported of each surface, output and
  station, before any change. Reason: an instance made after the start, or made again, knows the state as a client
  that subscribes now does. What the configuration removes is not taken out of it. Put to the owner, built as
  recommended in A1.
- **D366**, **Where MQTT leaves out a private profile:** nowhere of its own. The plugin publishes the stream's events as
  the node hands them, from which the host has left out what an integration is not shown (D425), also in the state a new
  instance is handed first (D422), and asks the node nothing. Reason: a filter in the plugin would copy the node's rule
  of what is private into each plugin, and one rule in the host serves them all. Built first while the host handed the
  stream unfiltered, as answers the plugin asked the node for after each change; rebuilt on the host's filter. Put to
  the owner, built as recommended in A4.
- **D367**, **The topics of the state:** one retained JSON message for each station and each output, rather than a topic
  for each value. Reason: a change of a station is one message, never half of one, and a station that becomes private
  leaves no value of before on the broker. Home Assistant's MQTT entities read a field of a JSON message with a
  `value_template`, which A5's discovery gives each. Put to the owner, built as recommended in A4.
- **D423**, **Secrets in an integration's settings:** each `{ secret: <name> }` is filled in by the host before the
  instance is made; one not set means no instance and a line in the log. Reason: as HTTP requests have them, and a
  plugin never reads the identity data. Put to the owner, built as recommended in A1.
- **D411**, **An integration that fails:** made anew with the back-off of D294 and given up as a source, an output or
  a surface is, and listed in `node.overview` under `failed` with a kind of its own, `integration`, added within
  `/api/v1`. Reason: the household's link to the other systems of its house is a plugin as the others are, and one
  that is down unseen leaves them following a node that no longer tells them anything. Put to the owner, built as
  recommended in A1.
- **D425**, **What an integration is shown of a private profile:** the host leaves it out of every event it hands, the
  state a new instance starts from included, by a rule for each kind of event of the stream, so that the host does not
  build with a kind the stream adds until it has one. `profile-changed` names a private profile `private`, also when it
  becomes active, and the return names only the default. `playback-changed` of an output with a station in a private
  profile, or that plays a private profile's session also after its station left it, says how it plays, with the item
  `itm_00000000000000000000000000` (all zeros), the title and the owner `private` and no stream. `surface-changed` of
  such a station's surface, or of one that asks for a private profile's PIN, shows the screen `private` with as many
  keys, each without image, label or state; a press on it is answered `not-shown`. Reason: C-04 and threat model 4.8
  want "private" shown, not silence; the events keep their form, which no client must learn anew; one rule in the host
  serves every integration, where each plugin would need its own; and a press on a screen the integration is not shown
  would act for the private profile, or blindly. Rejected: withholding the events, which leaves an integration with a
  state that is no longer so; the title left as the devices show it, which a broker would keep. The queries keep D421's
  `not-shown`. Put to the owner, built as recommended.
- **D426**, **When an integration is handed an event:** whenever what it is shown of a surface, output or station
  changes, judged by the node as it is at the end of a step, and not for each event of the stream. Reason: a change it
  is not shown, as another title in a private session or a page turned on the deck, would reach it as an event like the
  last, which says that something happened; and an event made before the station left or entered a private profile is
  not judged by a state that has passed. An integration is handed no positions, so this is what is left of the gaps a
  client of the stream could count. Two changes of one thing in one step reach it as the second, so it cannot rely on a
  state that lasted less than a step (a key that lit and cleared, a play paused at once). Put to the owner, built as
  recommended.
- **D427**, **What `node.overview` tells an integration of the host's state:** of a damaged state database the node
  replaced, that it did and whether from a snapshot, and of a snapshot it could not take, its kind and since when, with
  `not shown to an integration` in place of each text (what SQLite found, the names of files in the state folder, why
  the snapshot failed). Reason: an integration has no use for them, and whoever reaches its service reads what it is
  told; the kind stays, so that it can still say that something needs looking after. A test walks every field of the
  overview's schema, so that a field the API adds fails until it has a rule. Put to the owner, built as recommended.

- **D428**, **`playback.set-volume` and the volume in `Playing`:** `{ output, percent }`, set as a `volume.set` key of
  the station that plays on the output sets it, after what every call that acts on the station does first (D520): a
  fade that yields to a press ends, and a sleep timer whose stop it was counts again from the call. Within the
  ceiling of the station's active profile and of a rule that binds the station (`VolumeCapped` when held); the answer,
  `percent`, is the volume the output was asked for, the ceiling where one held it back, so that a caller sees the cap
  without the stream. An output that is not attached is refused with `no-such-output`, one on which no station plays
  with `no-station` (it has no ceiling), above 100 with `malformed`. `Playing.volume` is what the output last reported,
  whoever set it, none before it reported one. Permission `control-playback`, as `playback.stop`: a guest, who has no
  grant to control playback, uses the device itself. Whose ceiling: today the station's active profile, as for a press,
  since the API has no acting user on `main`; once #259 is merged a user of the API is bound by its own and the
  household's rules, as for its other commands. Whether a call that is not made at the device counts as the last press
  for a sleep timer and ends the fade of one: decided by the owner on 2026-12-12. A call of the API does not put off a
  sleep timer that counts: it neither starts a `from: last-press` timer again nor the count of inactivity, since the
  timer measures activity at the device. A call during the fade of a sleep timer ends the fade, because someone wants
  the music now, and the count starts again from that moment, so that the timer can stop the music again after its
  time; the two written forms behave alike as far as the earlier decisions allow. Built as D520 to D523 say, on the
  branch `fix/sleep-timer-remote-calls`. Before, the call was built as a press (`pressing_at`): it started a
  `last-press` timer again, and during the fade of the template `sleep-timer` it ended the fade but left the rule
  fired, so that nothing stopped the music again until someone pressed a key at the device.
- **D429**, **`scene.run`:** `{ station, scene }` runs a scene of the configuration, a pack's (`<ns>/<scene>`) the same
  way, as a key of the station that runs it would: its steps, with those of the scenes it runs in their places, are
  first run on a copy of the core for the station's active profile, and if one would be refused none runs and the call
  is answered with the step's kind of error (`restriction`, `not-playable`, `unavailable`) and the reason
  `step-refused`, naming the step. A scene that no key runs is refused before any step with `validation` and
  `not-for-a-key`: one that starts or stops a mode, switches the profile before its last step, switches to a profile
  that asks for its PIN (nobody enters it for the remote), or switches while a private profile keeps the station's
  devices. What every call does first (D520) is done first, on the copy too, so a refused scene leaves a fade going
  and the sleep timers as they were. A station or a scene the configuration does not have is
  `no-such-station`, `no-such-scene`. What it plays starts a session of the user's (`SessionOrigin::User`, history's
  `remote`) for the active profile; it is not in the rule log, as a press's scene is not. Permission `control-playback`,
  as `surface.press`, guest refused as in D428. Reason: a scene is what a key of the household runs, and the key's
  checks are the household's own. Rejected: running it as a rule does, step by step, which lets half a scene happen for
  a caller who is then not told. Put to the owner, built as recommended.
- **D505**, **`mode-changed`:** a topic of its own, `{ topic: mode, station }`, and the event `mode-changed` with
  `station.mode`'s answer (the active mode, its end, the modes there are), published per station whenever that answer
  changes; a client that subscribes is handed it first. Reason: a mode is the station's, whichever profile listens,
  and an event of its own keeps the profiles' event as it is for every client that follows it. Rejected: the mode in
  `profile-changed`, which would tell a client of every mode change as one of the profile. Put to the owner, built as
  recommended.
- **D506**, **What integrations and an assistant get of the volume, modes and scenes:** an integration is handed the
  volume as it is, also while a private profile listens or its session plays (it is heard in the room, and its changes
  tell little beyond the play state D425 hands), and `mode-changed` as it is (a mode names no profile). The allowlist of
  D421 takes `playback.set-volume` and `scene.run`, each answered `not-shown` where a press would be: the volume of an
  output it is not shown, and a scene on a station whose active profile is private or whose output plays a private
  profile's session, also after the station left the profile; a volume above a private profile's ceiling would be set to
  that ceiling, and tell it, and a scene acts for the active profile. The MCP bridge offers both (D432: a key does them,
  and another volume or a stop undoes them) under a rule that refuses them on a station whose active profile no station
  offers. Which commands an integration may ask is the owner's kind of choice. Other option: neither command for an
  integration or an assistant until a principal is granted them (D303), since a scene may send a request that no stop
  undoes; a key with that scene sends it too. Decided by the owner on 2026-12-12: as built.
- **D520**, **Which calls act on a sleep timer as D428 decided:** `playback.set-volume`, `scene.run` and
  `surface.press`, the commands of the API that act on what plays at a station as a key does; all three first do what
  `Core::called` does. A fade that yields to a press ends; if it was the stop of a sleep timer that counts from the last
  press, or one's stop joined it (D521, D522), that timer counts again from the call; the `last-press` timers that count
  and the count of inactivity are left as they are. Found on `main` at `144f5c28`: the first two did what a press does
  first (`pressing_at`: every `last-press` timer of the station started again, a fade ended); `surface.press`, the
  core's `KeyChosen`, which only the API sends, started the count of inactivity again as a press does
  (`Station::touched`), but ended no fade and started no `last-press` timer again, so the two forms of a sleep timer
  differed for it. It no longer starts the count again, and it ends a fade as the other two calls do, a stop's at a time
  of day too, which then does not come back, as after a press at the device or `playback.set-volume`; the station's time
  for the return to its default profile and the waking of its surfaces still start again at it, as before, being no
  sleep timer. `KeyChosen` is how the WebUI's copy of a surface, an assistant and an integration press a key, and also
  how a tile is pressed in `cargo demo` and in the browser's demo (`jukelet-web`), where the surface in the browser is
  the station's only one: there no press puts off a sleep timer or any rule of `inactivity` (the demo's household has
  none). Checked and left: `playback.stop` stops what plays, after which the count of inactivity starts again because
  nothing plays (D100), as at any stop, and a `last-press` timer runs on; `station.start-mode` lets a new mode's rules
  count from its start (D158), which is the start of the mode and puts off nothing that counted under it;
  `station.switch-profile`, `station.stop-mode`, `counters.reset`, `favourite.set` and `config.change` touch neither
  timers nor fades; an incoming webhook fires rules, whose actions are no press. The fade of a limit's overrun (D132)
  does not yield, so a call leaves it, as before. Reason for `surface.press`: it is a call made from wherever the caller
  is, an assistant's too, and the decision counts activity at the device. Other options: (a) `surface.press` as a press
  at the device in every respect (starting the `last-press` timers and the count again, and ending the fade, as
  `pressing` does), so that a browser in another room puts off the sleep timer; (b) as on `main`, ending no fade, which
  leaves a fade going under a key pressed in the browser, but without starting the count again; (c) ending only the fade
  of a sleep timer, so that a stop at a time of day goes on under it, unlike under a press at the device or the other
  two calls. Put to the owner, built as recommended.
- **D521**, **What "the count starts again" is for a rule of inactivity:** only the count of the rule whose stop was
  fading. The fade keeps whose stops it is (`volume::Fade::sleeps`): a rule's `playback.stop` without `after` is a sleep
  timer when the rule's trigger is `inactivity`. The call takes that rule's mark of having fired (`quiet_fired`) away
  and gives the station a count for that rule alone (`Station::quiet_since_call`), from 0 at the call, which grows while
  the output plays and which the rule reads in place of `quiet` or `mode_quiet` until the next press or until the output
  stops playing; a new mode's start drops the counts of the modes' rules, as it drops their marks (D158). The station's
  `quiet` and `mode_quiet` and the other rules' marks are not touched. Reason: setting the station's `quiet` to 0 would
  put off every other rule of inactivity of the station that has not fired yet, a longer one, which a call is not to do;
  `mode_quiet` needs no change either, since the rule's own count replaces whichever it reads, so that a mode's sleep
  timer (S-04's) counts again from the call and not from the start of the mode. Other option: the station's `quiet`, and
  `mode_quiet` for a mode's rule, set to 0 with the rule's mark taken away: simpler, but a call during the fade then
  puts off the station's other rules of inactivity. Put to the owner, built as recommended.
- **D522**, **A `from: last-press` timer that ran out and whose stop fades:** a call during that fade ends it and starts
  the timer again for its `after` from the call (`TimerStarted`); the fade keeps the timer's name and how it stops,
  since `Timers::pressed` no longer has a timer that ran out. A timer of that name started again meanwhile counts as it
  was started. A timer `from: start` and a stop at a time of day measure no activity: a call ends their fade as a press
  does (D133), and nothing stops what plays later. Remaining difference, put to the owner: a press at the device during
  the fade of a `last-press` timer that ran out ends the fade and starts nothing again (D133, not changed), so that the
  music plays on with nothing to stop it, while a call starts the timer again, and a press during the fade of the
  template's rule lets the rule count again from the press. The two forms are alike for a call, and differ for a press
  as they did before. Options: leave it (built); or let a press during that fade start the `last-press` timer again as
  well, so that both forms are alike for a press too, which changes what a press does (D133) and is not built.
- **D523**, **A sleep timer's stop that comes while another fade goes on:** it joins that fade, which goes on as it was
  (D133: a fade already going is not begun again), and the fade keeps it beside the sleep timer that began it, if one
  did (`Fade::sleeps`), so that a call that ends the fade lets every sleep timer whose stop it carries count again.
  Before, the joining stop's sleep timer was lost: under a stop at a time of day, a timer `from: start` or the other
  form of a sleep timer, a call ended the fade, the rule of inactivity stayed fired or the `last-press` timer stayed
  gone, and the music played on with nothing to stop it (found by the independent review of this branch; a press at the
  device was not affected, as it starts the rule's count again and a `last-press` timer that ran out is not started
  again by a press either way). Reason: the sleep timer measures activity at the device whichever fade carries its stop.
  No other option was weighed.

**Cannot be verified without real devices or services:**
- that Home Assistant accepts, groups and removes the entities;
- what happens after Home Assistant or the broker restarts;
- the broker's access rules;
- S-08 with a real private profile.

### B. Content packs (F-COL-2, F-COL-3; S-13)

**What is already fixed:**
- ADR 0005 fixes the layer `packs/<namespace>` between `defaults` and `files`. An update replaces the layer, the
  difference including stale overrides is shown first, and local changes stay in `managed`
  (`docs/adr/0005-configuration-source-of-truth.md:40,70-75`).
- ADR 0016 makes a pack's tree a configured tree shipped in a layer, so no new port is needed
  (`docs/adr/0016-category-tree-source.md:51`).

**What the code offers:**
- `Layer` has only `Defaults`, `Files` and `Managed`, and it is `Copy`
  (`crates/jukelet-core/src/config/layers.rs:29-39`).
- `ConfigKey::in_pack` exists (`crates/jukelet-domain/src/id/key.rs:50-82`).
- `overrides()` is at `layers.rs:422`.
- `config.change` edits only `managed`.

**Dependence on ADR 0023:** independent except two points. The import must be confirmed by an administrator
(`docs/config-schema.md:390`), and a change set records its author. Doing the CLI first avoids both.

| id | what is built | needs hardware | state |
|---|---|---|---|
| B1 | `pack.yaml` read and checked (`docs/config-schema.md:361-394`): only permitted kinds, entities only in the pack's namespace; `jukelet pack check`. **Serves** F-COL-2. **Files** `crates/jukelet-core/src/config/pack.rs`, `crates/jukelet/src/pack.rs`. **Shared** `config-schema.md`. **Needs** – | no | built: the manifest (namespace, name, version, plugins with Cargo-style requirements, capabilities, `provides`) and the documents checked in the core, `semver` added; only the permitted sections; keys without a namespace; `$remove`, `items` and `speech` refused (D314); references outside the pack refused by validating the pack on its own, a rule template's with its holes filled and its defaults held to the pack's own, and a pack that cannot be read whole never valid; timers refused until B2; behaviours only from a list (D317); a link, a hard link, a special file and files above the size limits refused; `jukelet pack check`; "Packs as built" in `config-schema.md` with the draft's corrections. Not built: the namespace prefix (B2), sources (B3). Not verified: the Xtensa build with `semver` (CI does it); a pack's pictures and recordings are not looked for. For B2: `explore` ends the tree's key at the first `/`, so a namespaced tree needs a written form |
| B2 | The pack layer read from the state folder, merged, watched and shown in `--origins`. The pack's keys put in its namespace, and its timers too: a timer's name, now one lower-case word, takes the namespace, and B1's refusal of timers in a pack is lifted. **Files** `layers.rs`, `crates/jukelet-host/src/config.rs`, `config/watch.rs`. **Shared** `config-schema.md`. **Needs** B1 | no | built: `Layer::Packs` between `defaults` and `files`, one layer for all packs (D364); the node reads `<state>/packs/<ns>/` (D307) and watches it, `jukelet config check`, `show` and `diff` read `--packs <folder>`, and the managed layer edits over it; each pack read as `jukelet pack check` reads one, in a folder named after its namespace (D360), and one that fails, or whatever else is in the folder of packs, left out whole while the rest runs, said in the log and reported by `jukelet config check` (D361, decided by the owner); a pack whose namespace is also the key of a household's source or tree left out (D365); a rule of a pack's mode made from the pack's template checked and put in the namespace as made, and a template's default by the field its hole fills; a pack names no counter (D365); keys and every value that names the pack's own entities put in the namespace (`config/pack/namespace.rs`), holes left; `--origins` and problems name the pack's file and line as the pack writes it; a folder of packs among the household's documents refused; timers named as keys, `ns/name`, a pack's timers in its namespace and `playback.stop` with `after` running the pack's `sleep`, B1's refusal lifted; a timer record's key `station name` with older `station/name` records moved (D363); `explore: <ns>/<tree>[/<node>]` (D362); a rule's press on a pack's screen, `<ns>/<screen>/<placement>`; a pack's rule that listens to a webhook refused, as the household's webhooks have tokens in its identity data; the API's `Place.layer` says `packs`. Not built: a pack's pictures and recordings, sources (B3), what the import and the update write (B4, B6). Not verified: the Xtensa build (CI does it); a node on real hardware with a pack. For B3: a pack's source reference is to be bound before the namespacing, which passes over what is not the pack's |
| B3 | Source binding: a pack names a plugin, and the import binds it to one of the household's instances. **Needs** B2 | no | built: an item or a container at a source in a pack names in `source` a plugin its manifest requires (D368), and one it does not require is refused; `jukelet pack check` and the layer check the pack with a stand-in source of each required plugin, keyed `plugin/<id>`, which no `explore` reaches; the layer binds each plugin the pack names to the household's source named in the new section `packs.<ns>.sources.<plugin>`, in any layer with `managed` winning, or else to its only source of the plugin, after the namespace so that the rules a pack's mode makes from its templates are bound too (D304, D369); a pack that cannot be bound (no source, several and none named, a named one that is missing or of another plugin) left out with a notice that names the setting and what the pack names there, read again on every change; an empty `path` or `uri`, the whole source, refused in a pack, and the household's only source bound also when a pack names folders of it, with the node's log, `jukelet config check` and `jukelet pack check` saying, for each plugin, the source a pack plays from and every `path` and `uri` it names there (D472); a `packs.<ns>` of a pack that is not there, or a `packs.<ns>.sources.<plugin>` of a plugin the pack does not require, noted and not refused; a pack explores no source's tree: `explore` and `explore: deny` name only the pack's trees, and a tree's `from` is refused (D470); a hole in `source` in a pack's template refused (D471); `schemas/config.json` regenerated; tests of the check, of the binding and its notices and notes, of what a pack reaches, and of a node whose pack leaves and comes back bound to another source while a story plays. Not built: what the import writes into `packs` (B4); the binding shown in the WebUI. Not verified: a real plugin's items through a bound pack; the node's log lines of a bound pack outside the tests of what it is given to say; the Xtensa build (CI does it). For B4: the import writes `packs.<ns>.sources` into `managed` for a plugin of which the household has several sources, lists a required plugin the household has no source of, and shows before it asks, for each plugin, the source the pack will play from and what the pack names there, folders among them (D472). After the re-check of 2026-12-12: the node's notes and the notice of a pack left out for want of a source say the first five names a pack names at a source and how many more, and the node says its notes when it starts and after a change of the files only those that changed; every spelling of the whole of a source (`/`, `.`, `./`, a path of spaces) refused as the empty one is; a shelf of an account's library (`library/…`) refused in a pack, with the contract naming shelves so (D473) |
| B4 | `jukelet pack import`: missing plugins, capabilities, review flags (threat model 4.6), attachment to profiles through `config.change`, terminal confirmation; owed from B3: a preview, before the confirmation, of the household's source each plugin of the pack will play from and of every folder and item the pack names there (D472). **Serves** F-COL-3, S-13. **Needs** B3 | no | built: `jukelet pack import <folder> <configuration> --state <folder> [--managed <file>] [--source <plugin>=<source>]... [--dry-run \| --yes] [--node <host:port>]`; a preview before anything is written: the pack (id, version, name, authors, licence, what it brings), for each required plugin the household's source it plays from and every `path` and `uri` it names there, the capabilities it asks for, what to look at (D475), the profiles that would show its screens and what each `--attach <profile>` adds to which (D476), and whether a node would run it, read as the node reads its layers with the pack in its place and the sources chosen, or the problems for which it would be left out; a pack that would be left out, or that is there already and not the same file for file, not imported, and one that is the same not copied again and the import going on to the change; `--dry-run` writes nothing and its exit code says whether a node would run the pack; `y` asked on a terminal, refused without one unless `--yes`; the managed file never written by the import, a chosen source and the profiles attached given to the running node as one `config.change` once the pack is in place, the pack taken out again where the node refuses it, refused where no node runs, the pack left in place and the outcome said to be unknown where the change gets no answer, a profile without `screens` left without one and one with a list kept whole by the node from then on, which the preview says (D474, D476); what refuses an import said before the question and by a dry run: a state folder that is not there, which is not made, a choice of a source or a profile where no node runs, and a held state lock where no node answers at `--node`, as a restore of a backup holds it; the lock of the state folder moved to the host, probed by the import and never taken or made by it; the copy through `.import-<id>` renamed into place, checked again, at most 4096 files and folders, a copy that a stopped import left taken away by the next, two imports kept apart by `.import.lock` in the folder of packs, and a pack whose folder of packs cannot be made durable after the rename taken out again (D477); a walk of the layers takes a pack from another folder, and the configuration that runs says the source each pack is bound to; tests of the preview, the confirmation, the refusals, what `--attach` adds and leaves, the one change sent to a node (a stand-in that answers as one, refuses, or gives no answer), a held lock where no node answers, a state folder that is not there, two imports at once, a pack in place, a pack whose text steers a terminal, and the copy, and of a running `jukeletd` that reads the copied pack within its watch, leaves it out until it takes the choice and a profile's screens of the pack with `config.change`, and then says once what the pack plays from; the node now says after a change through the API what it says of its packs after a change of the files, the lines that changed, as the watcher, told what the node wrote, finds nothing new in the files. The review found that a failed sync after the rename, or a change without an answer, could leave a pack that the import said it had not imported or take out one whose change the node had kept; that a mistyped `--state` became a new folder; that a dry run with a choice did not say that no node ran; that two imports could write one `.import-<id>`; and that a restore's lock was taken for a node: all fixed as above. That `--attach` writes the profile's whole list stays, said in the preview, as the managed layer cannot add to a list; that a folder `library` of a source without accounts is refused stays (D473). A second review found that the node at `--node` may run on another state folder, as the API does not say which: the managed file of the state folder must now hold a change the node took, and the pack is taken out again where it does not; that a lock taken while the import asked was taken for a node: the node is asked again; and that a repeated `--yes` was refused and a plugin chosen twice was not: both fixed. A third review found that CI's lint for WebAssembly failed, as the copy was built where the host is not native; that the preview, `pack check`, the problems of a pack and the node's notes printed what a pack writes as written, so that a name could conceal the question or clear the screen: every character that steers a terminal or the direction of text is now shown escaped, as `\u{1b}`, and the preview and `pack check` say so; that a folder `library` of local files was refused as a shelf: the message now says that the name is the reason (D473); that an import made the node's lock file and held it while it copied, so that a node could not start, that an import stopped before the change could not be finished, that a copy a stopped import left was taken away only by an import of the same pack, and that empty folders were not counted: all fixed as above; and that the change may reach another node before anything shows which folder it runs on, which stays, said in the docs (D474). Not built: a node that says which state folder it runs on, so that the import can ask before it sends the change; two small points of the re-check after the third review: the import's page (`docs/run/packs.md`, "What the import does not do") suggests naming the folders inside a folder `library`, though every `path` or `uri` that begins with `library/` is refused, so only renaming the folder helps; and the import's look at whether a node runs takes the lock of the state folder for an instant, so that a node starting at that instant refuses to start and must be started again; availability (B5), update (B6), archives and addresses (B8), the WebUI with an administrator's confirmation; a key that opens the pack's screens. Not verified: the prompt on a real terminal (its answers are tested on their own); a node that starts or stops between the question and the copy; `jukelet pack import` against a running `jukeletd` end to end, which its parts are tested for apart; Windows, where a folder is not synced and a pack's hard links are not seen |
| B5 | An availability query on the node (each item asked of its source for the account); unavailable items imported with ⚠️. **Serves** F-COL-3, S-13. **Files** `crates/jukelet-api/src/pack.rs`, `node/api.rs`, `server.rs`. **Shared** `schemas/*.json`, `api-types.ts`. **Needs** B4 | no | not started |
| B6 | Update with a difference view; a renamed tile is kept. **Serves** F-COL-3, S-13. **Needs** B2; can run beside B4 | no | not started |
| B7 | Export to a pack folder without secrets, accounts or sources. **Serves** F-COL-2, F-CFG-6. **Needs** B1 | no | not started |
| B8 | Archive (tar.gz) and import from a URL with a checksum. The node unpacks an archive itself, each file under one name: an entry that is a link, hard or symbolic, or neither a file nor a folder, or whose path leaves the folder, is refused. **Serves** F-COL-2. **Needs** B4 | no | not started |
| B9 | Sample packs in `packs/` (ADR 0019:40): fairy tales as LibriVox feeds, Polish radio as directory stations; CI runs B1's check on them. **Serves** NF-DEV-1. **Needs** B1, B3 | internet by hand | not started |
| B10 | The demo offers B9's pack (README open work 4). **Needs** B9 | no | not started |

**Can run in parallel:** B4, B6 and B7 after B3. B9's curation alongside everything after B1.

**Open decisions:**
- **D304**, **Binding sources:** bind by plugin at import, automatically where the household has one instance. Reason:
  source keys are the household's own. Built as recommended in B3, where the node binds whenever it reads the pack and
  the import is to write a choice among several instances into `packs` (D369).
- **D305**, **Namespacing:** authors write plain keys and the loader prefixes them; references to household entities are
  refused. Reason: matches threat model 4.6. Put to the owner, built as recommended in B1 for the check; the prefix
  comes with B2.
- **D306**, **Permitted kinds:** §7 omits profiles, while §3 allows them (`docs/config-schema.md:160`). Allow scenes
  with a review flag; refuse `http-requests` and profiles in the first version. Reason: S-13 needs neither. Put to the
  owner, built as recommended in B1; the review flag comes with B4.
- **D307**, **Where packs live:** `<state>/packs/<ns>/`, keeping the previous version for rollback. Reason: like
  `managed`, it is written by the program. Built as recommended in B2 for reading: a folder whose name starts with a
  dot is passed over, so an import can write a pack beside it and keep the version before (B4, B6).
- **D308**, **Archive format:** tar.gz. Reason: `tar` 0.4.46 is MIT OR Apache-2.0 and `flate2` is already in
  `Cargo.lock`.
- **D309**, **Import through the API:** wait for the administration scope. Reason: importing is an administrator's act.
- **D310**, **The demo pack:** it is the same format and the same `packs/` content as the sample packs, but not the same
  deliverable. `cargo demo` needs no network (`crates/jukeletd/src/demo.rs:1-3`) and S-11 runs in CI. So keep the
  generated tunes offline, or commit small public-domain files (owner's choice; check the licence of each file).
- **D314**, **Values on items and recorded speech in a pack:** §7 lists item overrides and speech recordings, but an
  item is nobody's (ADR 0020), so a value a pack sets on one holds wherever the household shows it (`core.hidden`,
  `core.favourite.to-account`, even `core.label`), and a recording is said in the place of its text whoever says it,
  the node's PIN prompts included. Refuse `items` and `speech` in a pack until a value can hold for the pack's own
  placements only and a recording for the pack's own messages; a pack sets labels, icons and behaviours on its own
  screens and placements meanwhile. The other choice is an allowlist of behaviours on items the pack's entities place,
  which still renames or reorders the household's tiles of the same items. Reason: threat model 4.6, a pack cannot
  modify entities outside its namespace. A question put to the owner; built as recommended in B1.
- **D317**, **Behaviours a pack sets:** a mode's values are those of the whole household while it is on, so a pack's
  mode could send the household's favourites to its service accounts (`core.favourite.to-account`) or have its items
  heard with another account (`core.account.<source>`); a pack's collection could do the latter for its items. A pack
  sets, wherever it sets behaviours, only those of a list that spend and publish nothing of the household's:
  `core.on-enter`, `core.sort`, `core.next`, `core.resume`, `core.series.mode`, `core.gesture.long-press`,
  `core.letters.groups`, and on its collections `core.label`, `core.icon` and `core.hidden`; a plugin's behaviour is
  refused, as it may do anything the plugin does. The other choice is to refuse only the two of accounts, which lets a
  plugin's behaviour through. Reason: as D314, threat model 4.6. A question put to the owner; built as recommended in
  B1.
- **D360**, **A pack's folder is named after its namespace:** the folder of a pack in `<state>/packs/` has the `id` of
  its manifest as its name, and one with another name is refused. The other choice is to take the namespace from the
  manifest whatever the folder is called. Reason: two folders could then hold one pack, whose entities would be defined
  twice, and an import or an update finds the pack by its namespace without reading every manifest. Put to the owner,
  built as recommended in B2.
- **D361**, **A pack that fails its checks:** decided by the owner on 2026-12-12. A node leaves the pack out, whole, and
  runs the rest: it starts, and it applies a change of the files, without the pack. A pack fails its checks when
  `jukelet pack check` would refuse it, when its folder is misnamed or cannot be read, when a document of it is not
  valid YAML, and when its namespace is the key of a household's source or tree (D365); a file or a link in the folder
  of packs is passed over too, as no pack. What the managed layer says of an entity in the pack's namespace, as the
  panel's change of one of its tiles, is left out with it, the file as it is, and named in the pack's notice; it is
  applied again once the pack passes its checks (found by the review's re-check). The log says what is left out and why,
  with the file and the line in the pack, when the node starts and whenever the files change; `jukelet config check` and
  `jukelet pack check` report it as a problem and exit with 1, so only a running node is lenient. A household's document
  that names what a pack left out defines is a problem that names the pack, by its message or the keys that lead to it,
  and it still refuses the configuration: at the start the node does not start, and on a change it runs on as it was.
  Leaving out the household's profile, placement or rule instead would change what the household wrote, and a profile
  without its home screen takes its stations with it. Built first, and recommended then: a pack that fails refuses the
  configuration, as a broken document of the household's does, so that a configuration is applied whole or not at all
  (S-25); a node that starts again with such a pack did not start, as it keeps no last good configuration. Not built: a
  WebUI panel that lists the packs left out, open work beside row M8 of `plan-0.5.md`; `node.overview` has no place for
  what is wrong with the configuration.
- **D362**, **Exploring a pack's tree:** a placement explores a pack's tree as `<ns>/<tree>` and a node of it as
  `<ns>/<tree>/<node>`; where the first word names neither a source nor a tree, the first two are the tree's key. The
  other choice is a map, `explore: { tree, node }`. Reason: `explore` stays one text as the household writes it, and a
  source's or a household's tree's key has no `/`, so the forms cannot be taken for each other, once a pack's namespace
  is not also such a key (D365). Put to the owner, built as recommended in B2.
- **D363**, **The key of a kept timer:** a running timer is kept under its station and its name apart by a space, as an
  overrun already is, since a pack's timer has a `/` in its name; a record kept before under `station/name` is read and
  kept again under the new key, so that the timer's later writes replace and delete it. Reason: `/` no longer tells the
  station from the name. An older release does not read the new key: going back to it loses the timers that were
  running, as `docs/run/backups.md` says. Put to the owner, built as recommended in B2.
- **D364**, **One layer for all packs:** ADR 0005 writes a layer `packs/<namespace>` for each pack; the packs are one
  layer, `packs`, of the merge, between `defaults` and `files`. The other choice is a layer for each, which makes the
  layer a value with a namespace instead of one of four words. Reason: each pack's keys are in its own namespace, so
  two packs never meet and their order changes nothing, and `--origins` names the pack's file, whose folder is the
  namespace. Put to the owner, built as recommended in B2.
- **D365**, **What a pack's names reach** (from the review of B2): a rule of a pack's mode made from the pack's own
  template is checked, and put in the namespace, as it is made: a value the pack gives the template is refused, or
  takes the namespace, for the field it fills, whatever the kind of its parameter; a template's default takes the
  namespace where its hole fills a field that names a key. A pack names no counter: a rule of its mode reads none, and
  its template names the counter its rule keeps or reads only by a hole (`$rule`, or a parameter without a default),
  which the household's rule made from it fills; a hole that names a webhook has no default either. A pack whose
  namespace is also the key of a source or a tree of the household's fails its checks (D361). The other choices: to
  put a counter's name in the namespace, as the review suggested, which makes counters keys with a `/`, needs a new key
  for the counts the node keeps, and leaves a pack's mode reading a counter that only a household's rule made from the
  pack's template keeps, so the configuration fails when the household made none; and to read a pack's `explore` in
  its namespace only, which leaves the household's own `explore: files/music` naming two things. Reason: a counter and
  a webhook are the household's, kept by its rules and called with its tokens, as a profile is; a pack names only what
  it defines. Put to the owner, built as recommended in B2.

- **D368**, **A pack names the plugin of a source:** in a pack, the `source` of an item or a container is the id of a
  plugin the manifest requires, as `podcasts`, and the node puts the key of one of the household's sources of it in its
  place when it reads the pack. A plugin the pack does not require is refused. The other choice is for the pack to name
  a source key of its own, which the import maps to the household's. Reason: the plugin is what a pack's author knows,
  and `requires.plugins` already lists it, so a pack names nothing but what it says it needs. Put to the owner, built as
  recommended in B3.
- **D369**, **Where a pack's binding is kept:** in the household's section `packs`, as `packs.<ns>.sources.<plugin>:
  <source key>`, written by hand in the files or by the program in `managed`, which wins value by value as everywhere;
  without it, a pack plays from the household's only source of the plugin (D304). A pack that cannot be bound, as when
  a second source of the plugin comes and none is named, is left out with a notice that names the setting (D361), and
  is bound again on every change. The other choices are to keep the binding beside the pack in the state folder, which
  the household's files cannot then set, and to refuse the household's configuration where a binding is missing. Reason:
  ADR 0005 has the section `packs` for what the program keeps of packs, and a household that adds a second source of a
  plugin keeps a node that runs, without the pack until it names one. Put to the owner, built as recommended in B3.
- **D470**, **What a pack reaches of a source** (from the coordination of B3): a pack reaches of a household's source
  only the items and the containers it writes. It explores only its own trees: a placement's `explore` and an
  `explore: deny` name nodes of the pack's trees, which the namespace already made sure of at run time, and a pack's
  tree lists no node of a source's tree (`from`), which the namespace does not touch. While a pack is checked, the
  source that stands in for the household's is keyed `plugin/<id>`, which no `explore` can name, as its first word is
  a source's key. The other choice is to let a pack explore a node it names of the source it plays from, which shows a
  household's folder of `files` or its account's playlists on the pack's screens. Reason: a source's tree is the
  household's library, and threat model 4.6 keeps a pack inside its own. A series made from a container lists what the
  source has in that container, which for `files` is a folder of the household's that the pack names. Put to the
  owner, built as recommended in B3.
- **D471**, **A hole in `source`:** a pack's template writes the plugin of an item's source itself; a hole in `source`
  is refused, as the household's rule made from the template would fill it with one of the household's sources, and a
  default would be a plugin that the binding of D368 does not reach. A hole may stand for the whole item, which the
  household gives. Put to the owner, built as recommended in B3.
- **D472**, **A pack that names folders of the only source** (from the review of B3): decided by the owner on
  2026-12-12, as built, together with D473. A pack's series, collections and items may name any folder of the source
  they play from, the root excepted, and the household's only source of a plugin is bound without being named, also
  when the pack names folders of it; a pack may not name a whole shelf of an account's library, which is refused
  (D473). An empty `path` or `uri`, the whole source, is refused in a pack. What a pack names at each source is said: by
  `jukelet pack check`, for each plugin; by the node in its log, when it starts and whenever the files change, with the
  source the pack plays from; and by `jukelet config check` as notes. The import shows it before it asks (B4). The
  other choices were that a pack naming folders always needs `packs.<ns>.sources.<plugin>` written by the household,
  even with one source of the plugin, and, for a shelf, that it is allowed and shown in the node's notes and the
  import's preview (D473). Reason: a folder a pack names is no more than its author wrote, which the household sees
  before it puts the pack in place and again in the log, and an explicit binding for every pack with series of a
  folder would leave out a pack that the household meant to play until it writes what it has only one choice of; a
  shelf is as much of an account as the whole of a source is of a library.
- **D473**, **A shelf of an account's library in a pack** (from the re-check of B3): `uri: library/playlists` at the
  household's Spotify source plays every playlist the household's account follows, as much of the account as the whole
  of a source is of a library. Built: the contract with plugins (section 14 of `plugin-api.md`) names a shelf of an
  account's library `library/<shelf>`, as the Spotify source already does, and the core refuses in a pack a `path` or a
  `uri` whose first part is `library`, both fields so that `path:` does not get around it. The core cannot ask a plugin
  which of its roots stand for all of an account, as a pack is checked where no plugin runs, so the words are the
  contract's. Cost: a pack cannot name a folder called `library` at the top of a source without accounts. The other
  choice: allow a shelf, and show it in the node's notes and the import's preview. Decided by the owner on 2026-12-12
  with D472, as built. The review of B4 found that refusal to read, for a folder of local files, as if the folder were
  a shelf: the core still cannot tell which plugins have accounts, as no plugin says so where a pack is checked, so the
  refusal stays for every source, and its message, the configuration page and the import's page say that the name
  `library` is the reason.
- **D474**, **Who writes the managed file during an import**: the import never does. A source chosen with `--source` and
  the profiles attached with `--attach` go to the node that runs on the state folder as one `config.change`, which
  writes them with the audit trail, once the pack is in place, as the node checks a change with the packs on disk; where
  the node refuses, the pack is taken out again, and where no answer comes it stays, as the node may have kept the
  change, and where the managed file of the state folder does not hold a change the node took, the node at `--node` runs
  on another folder and the pack is taken out again; where no node runs (the lock of the state folder is free, or there
  is none), they are refused, asked before the question and again after it; the import takes no lock of the state folder
  and makes no lock file there, as a node reads no name of the folder of packs that starts with a dot; where the lock is
  held and no node answers, as while a restore puts files back, the import is refused. The node at `--node` is the node
  of the state folder, as the docs say: the API does not say which folder a node runs on, so another node is noticed
  only once it has taken the change, which it keeps. The folder of packs is written by imports only. The other choice:
  the import writes the managed file itself under the lock and is refused while a node runs. Reason: one writer of a
  file, and every change of the managed layer in the audit trail. Put to the owner, built as recommended.
- **D475**, **What the import lists to look at** (threat model 4.6): every scene; and in rules of modes, templates and
  gestures, what acts at a time of day, after a while without a press or when a timer runs out, starts a timer, stops
  playback after a while, or sets, steps or limits the volume. HTTP actions, webhooks and pictures by address cannot be
  in a pack. The versions of required plugins and the capabilities are listed, not compared: no node reports either.
  The other choice: refuse a pack that names capabilities until nodes report theirs. Put to the owner, built as
  recommended.
- **D476**, **Which profiles show an imported pack** (F-SCR-1): the preview names the profiles that would show the
  pack's screens (those without `screens`, which have every screen, and those that list them) and those that list
  their own without them. `--attach <profile>` adds every screen of the pack to such a list, the screens its screens
  open included, through the running node's `config.change`, in the same change as `--source`, and the preview says
  before the question what it adds to which profile. A profile without a list is left without one: a list would hide
  the screens added to the library later. Nothing adds a key that opens the pack: the household's placement or a
  profile's home does. The other choice: write a profile's `home` to the pack's screen, which would take the
  household's own home away. Put to the owner, built as recommended.
- **D477**, **How a pack is put in place**: copied into `.import-<id>` in the folder of packs, which no node reads, each
  file opened again without following a link, at most 4096 files and folders and 256 MiB, then read and checked again
  and compared with what the preview showed, and renamed to `<id>` in one step; on any failure the folder is taken away,
  and one left by an import that was stopped is taken away by the next import, of any pack. A pack in place that is the
  one imported, file for file, is not copied again, and the import goes on to the change. An import holds `.import.lock`
  in the folder of packs meanwhile, so that two never write one copy, and takes the pack out again should the folder not
  be made durable after the rename. Put to the owner, built as recommended.

**Cannot be verified without real services:**
- availability of Spotify items in other countries;
- dead stations and feeds;
- whether the reference speaker plays LibriVox or Archive.org addresses, which redirect.

### C. MCP adapter (F-MCP-1 to F-MCP-7, NF-SEC-8; S-05, S-24)

**Why now.** On 2026-12-11 the owner asked for a local MCP as soon as possible, to use it from an assistant on the
machine where the node runs. So the stage is split. C1 needs no users. The rows after it wait for them.

**What is fixed already:**
- **ADR 0007.** One API serves the WebUI, the CLI and MCP. The MCP server is an adapter in the daemon with Streamable
  HTTP, "plus a small stdio bridge binary for local agents". The adapter is the only place that knows the MCP
  revision. A test lists every operation without an MCP mapping.
- **ADR 0023.** The stdio bridge runs as the local user, with a token from its configuration. Privileged operations
  wait for a confirmation outside the conversation (F-MCP-7). Tool descriptions mark destructive operations. The
  privileged list starts wide.
- **NF-SEC-8 and Q-09.** MCP serves the local network only, with tokens and no OAuth.

**What the code offers** (`main` at `49b5a913`, 2026-12-11):
- **The operations.** There are 31: 15 commands and 16 queries, each with a JSON Schema
  (`jukelet_api::document::operations`). The users rows of `plan-0.4.md`, merged later that day, added
  `setup.status`, `setup.show-code`, `setup.finish`, `user.list`, `user.create`, `user.remove`, `user.set-role` and
  `user.set-password`, and the audit trail added `audit.log`.
- **Who asks.** `server.rs`'s guard takes every request from the machine itself as `Caller::local()`, an
  administrator without a user (`caller.rs`). The CLI asks the node that way. So until tokens exist, whatever asks
  over loopback may do everything, and a bridge must limit what it offers by itself.
- **What F-MCP-2 lacks.** The API cannot play an item, pause and resume, or skip; A2 added `playback.set-volume` and
  `scene.run` (D428, D429). Today an assistant plays and pauses only by pressing a key or running a scene.

**MCP**, read on modelcontextprotocol.io on 2026-12-11:
- **The current revision is 2026-07-28.** It has no `initialize`. Every request names its revision and the
  client's capabilities in `_meta`, `server/discover` is required, and results carry `resultType` and caching hints.
- **Earlier revisions** (2025-11-25, 2025-06-18) open with `initialize`. Clients built on an SDK of before
  2026-07-28 still do; a client that speaks both asks `server/discover` first.
- **A server may speak both.** Each request says which.

```mermaid
flowchart LR
  A["Assistant on the node's machine"] -- "MCP on stdin and stdout" --> M["jukelet mcp"]
  M -- "HTTP on 127.0.0.1: the local caller" --> N["jukeletd"]
  L["Assistant on the LAN, C3"] -. "Streamable HTTP with a token" .-> N
```

| id | what is built | needs hardware | state |
|---|---|---|---|
| C1 | `jukelet mcp [--node <host:port>]`: the stdio bridge, as a subcommand of the CLI. JSON-RPC written by hand, both eras. A tool for each query and command D432 offers, generated from the API's operations and schemas; a test fails for an operation that is neither offered nor refused with a reason. Each offered query is also a resource. What the node refuses comes back as the tool's error in the API's own words; a refused tool is refused without asking the node. No key of the PIN screen is pressed. What the node says is framed as data and bounded. The pages are `docs/run/assistant.md` and the generated `docs/reference/mcp-tools.md`. **Serves** F-MCP-2 and F-MCP-4 in part, F-MCP-6 (stdio). **Files** `crates/jukelet/src/mcp.rs`, `crates/jukelet/src/mcp/catalogue.rs`, `crates/jukelet/tests/mcp.rs`, `docs/run/assistant.md`, `docs/reference/mcp-tools.md`. **Needs** – | no | built (2026-12-12): 18 tools, 15 queries and three commands; 5 resources, for the queries that need no field, and 12 templates, for those that take fields. The methods are `server/discover`, `initialize`, `ping` (also before `initialize`), `tools/list`, `tools/call`, `resources/list`, `resources/templates/list` and `resources/read`. A query that answers `pending` is asked again for up to ten seconds. A line from the assistant is at most 1 MiB; a text of an answer at most 1000 characters, an answer at most 100 kB. Tests: the protocol against a made-up node (each method, both eras, malformed and over-long requests, the PIN screen, the bounds), the built program as a subprocess against a made-up node, against a node over the simulators (a press, a stop, a refusal, a profile with a PIN whose screen is not pressed) and with no node running. By hand on 2026-12-11: Claude Code 2.1.346 with Haiku against `jukeletd demo` probed with `server/discover`, spoke 2026-07-28, listed the tools, read the screen, pressed a key, read what played and stopped it. Not verified: a client that opens with `initialize`; an assistant on the Raspberry Pi. Then (2026-12-12) the test of tool descriptions also refuses a row named on its own ("row B6"), as the review of the bridge's pull request asked |
| C2 | The operations F-MCP-2 lacks: play an item on an output for a profile, pause and resume, next and previous; the volume comes with A2. Each goes through the checks a press goes through, and is then offered to the local assistant (D432). **Serves** F-MCP-2. **Files** `crates/jukelet-api/src/playback.rs`, `node/api.rs`, `server.rs`, `crates/jukelet/src/mcp/catalogue.rs`. **Shared** `schemas/*.json`, `api-types.ts`. **Needs** –; serialise with every other row that changes the API | no | built (2026-12-14), against the simulators only. **What:** five commands (D551), each by its output and for the station that plays there, under `control-playback` with a token allowed and held as its press is (D558): `playback.play` plays an item a key of the station stands for, as its active profile sees the screens (D553), for that profile (D552), alone and from where it left it (D554); `playback.pause` and `playback.resume` pause and go on as the key of play and pause does, without its toggle, a going on never playing again what ended (D555); `playback.next` and `playback.previous` move through the list a press started, as their keys do. The core has an input for each (`Play`, `Pause`, `Resume`, `Skip`); play and pause and next and previous run one path for a press and a call, their refusals taking an optional surface, so that a call meets the rules and limits of the active profile, the sign-in, an account streaming elsewhere and an answer the output owes exactly where the key does; a call's play starts a session of its own origin, `Call`, held by the active profile's rules (D557); each call first does what a call does to a fade and a sleep timer, on a copy, and a refused one changes nothing and ends with `CallRefused` (D556). Answers: `no-such-output`, `no-station`, `token-cannot-act`, a refused play's kind and reason (`restricted`, `unknown-item`, `offline`, …), `nothing-to-pause`, `nothing-to-resume`, `nothing-to-skip`, `waiting-for-output` while the output owes the answer to a pause or a going on; next and previous answer `waiting` where the entry's source answers later (D559). Integrations may ask all five, `not-shown` where a station on the output or the output is not shown to them; the MCP bridge offers all five with `Rule::OnPlayback`, not on a private profile's session (D559). A2's owed part was found settled on `main`: `BY_TOKEN` is `Allowed` for `playback.set-volume` and `scene.run` (`0a4229cc`), and `scene.run` has the press's guard (`5bc8e456`); the volume keeps no guard of a profile, as `docs/reference/api.md` says. **Tests:** the core (`tests/calls.rs`: a play for the active profile in a `Call` session, an item no key stands for, a rule that denies it, a container, an output without a station, pause and going on where it is so and where nothing is, a going on that a rule denies since the pause, next and previous without a list and through a list a press started, an entry of a list the deck shows); the host (`tests/api.rs` through the simulated household; `tests/tokens.rs`: a token that may not act as the active profile is refused each of the five; `tests/permissions.rs` and the reference table; the integration allowlist and `not-shown` in `node/tests.rs`); the API's JSON; the MCP catalogue and the bridge's rule for a private profile's session; after the review, a pause waited for, a call on an output two stations share, and next whose entry is refused once known (`tests/calls.rs`, `tests/queue.rs`); after the third review, a token refused the keys of a session whose owner it may not act as (`tests/tokens.rs`), the bridge leaving a token's key to the node and a token of `control` alone refused by the node (`mcp.rs`, `tests/mcp.rs`), a call pausing what someone else plays (`tests/play_pause.rs`), only the waiting call answered `waiting` (`tests/next.rs`), a waited entry going on only on its call's station and a call waiting for another station's owed answer (`tests/calls.rs`); after the fourth review, a going on refused to a token and over `/mcp` where the output let go of a session of a profile it may not act as or no station offers (`tests/tokens.rs`, `tests/mcp.rs`, `mcp/private.rs`); after the fifth review, an integration's morning after such a session, where only a going on is refused (`tests/private_profiles.rs`). **Not built:** a WebUI control of any of them; a `profile` field (D552); playing a search's result unplaced, and a queue for a call's play (D553, D554); `PlayRequested`'s semantics of a user of the remote as an operation (D557); writing a call's refusal into the rule log, which a scene's is not written into either. **Not verified:** with a real assistant, on a real output or a Sonos or Spotify Connect device; a refused call under load, where the copy of the core it is tried on costs what a scene's does, which no measurement covers |
| C3 | The adapter in `jukeletd`: Streamable HTTP at `/mcp` on the LAN, a bearer token on every request, `Origin` checked. C1's protocol moves to a crate both use, or the bridge relays (D430). **Serves** F-MCP-6, NF-SEC-8. **Needs** the users and tokens rows of `plan-0.4.md` | no | built (2026-12-14), on `feat/mcp-daemon-adapter`, not reviewed: C1's protocol moved into `jukelet-host` as its module `mcp` (the server, the catalogue, the guards of private profiles and of the PIN screen, the framing and the bounds), which the bridge carries on standard input and output and the node's HTTP server at `POST /mcp` (D570). The node asks itself in process through the API's own routes, as the request's caller (D576). `/mcp` takes a token alone: a program of the node's machine and a browser's session are refused with 401 and `WWW-Authenticate: Bearer`, a secret that is no token's as the API refuses it (D571). The server's guard stands in front of it unchanged: a sender off the local network, a forwarding header, a `Host` that is not of the local network at the API's port, an `Origin` that is not the node's own page are refused, the last two with 403 (D572). Each POST is one JSON-RPC message of at most 1 MiB, answered with one JSON object, never an event stream; a notification or a response is taken with 202; `GET` and `DELETE` are 405 with `Allow: POST`; no session is made and one sent is ignored (D573, D575). A request of 2026-07-28 mirrors its revision, method and name in `MCP-Protocol-Version`, `Mcp-Method` and `Mcp-Name` (Base64 taken), or is refused with 400 and `-32020`; a client of 2025-11-25 or 2025-06-18 is answered at `initialize` without a session and served by the revision its header names on each later request; a request with no header after `initialize` is taken for 2025-03-26 and refused with 400 and `-32022`; `initialize` itself is taken whatever its header names (D574). With a token, the tools are those of the catalogue the node says the token may call, as C4's bridge offers them. The refusal of a tool the token may not call and the error of a list the node did not answer no longer name "this program" (D577). The page of the tools is generated by `jukelet-host`'s tests and names both transports (D578); `docs/run/assistant.md` says how to connect an assistant over the local network. MCP is still written by hand (D579). Tests: `jukelet-host/tests/mcp.rs`, against a node over the simulators with real tokens made by `token.make`: a token of `read` and `control` discovers, lists (no `config_change`, no `audit_log`), reads the overview and a resource, presses a key, reads what plays, stops it, has a refusal as the tool's error, and each command is in the audit trail under the token; a token of `read` alone and a guest's token are offered no press, and a press is refused before the node is asked; no token from the node's own machine (401, `token-needed`, `WWW-Authenticate`), a secret that is no token's (401), a signed-in browser without a token (401) and a revoked token (401); a foreign `Origin`, a foreign `Host` and another port (403), the node's own `Origin` taken; each mirrored header missing or different (400, `-32020`), a name in Base64 taken, a revision not spoken (400, `-32022`, with those spoken), a method not here (404, `-32601`); a client of 2025-06-18 through `initialize` (no session), `notifications/initialized` (202), a list and a call by its header, a session sent ignored, no header (400, `-32022`, `2025-03-26`), the header of 2026-07-28 with a body without `_meta` (400, `-32020`), `initialize` with a header of 2025-03-26, 2024-11-05 or 2026-07-28 answered with 2025-11-25, a ping before `initialize`; `GET` and `DELETE` (405); a message over 1 MiB (413), not JSON (400, `-32700`), a batch (400), `text/plain` (415), an `Accept` without JSON (406). Unit tests of the header's Base64 and of the media types. The protocol's tests moved with it and pass unchanged but for D577's words; the bridge's own tests and `crates/jukelet/tests/mcp.rs` pass. **Review** (code-review skill, 2026-12-14), one finding, fixed in a further commit: `initialize` that carried an `MCP-Protocol-Version` header of a revision not spoken here, or of 2026-07-28, was refused, so such a client could not connect over HTTP while it could on standard input (D574). **Not built:** event streams, `subscriptions/listen` and `listChanged` (C7); cancelling a request by closing its connection, as each is answered whole; the mirrored headers of tool parameters (`x-mcp-header`), which no tool declares; a screen of the WebUI to make a token. **Not verified:** a real assistant over the network, by hand (Claude Code with `--transport http`); a client that speaks only 2025-06-18 over HTTP; a node on the Raspberry Pi |
| C4 | The bridge with a token from its configuration (ADR 0023) in place of the local caller, ending D431's interim state. The tools are listed by the token's scopes, and D432's lists give way to them. **Serves** F-MCP-5. **Needs** row B5 of `plan-0.4.md` on `main` (every command and query checked against a role) and a token a program can carry | no | built (2026-12-14), on `feat/mcp-bridge-token`, not reviewed: `jukelet mcp --token-file <file>` reads the secret of a token from a file of its owner alone, refuses one that others may read or change and one that holds anything but a secret, and sends it as `Authorization: Bearer` with every request (D560); without the flag it is the machine's local caller as before (D561). With a token it offers the tools of its catalogue whose operations the node says the token may call, from a new field `operations` of `session.status`, which the node fills with `permissions::callable`, each operation `permissions::permit` lets the caller call, for every caller but one who has not signed in (D562, D563): an additive change of the API, so `schemas/openapi.json` and `api-types.ts` changed and C2 is to regenerate them after it, or it after C2. The catalogue's lists stay the most an assistant is offered (D564); a tool of them that the token may not call is not listed, and its call is refused as an error of the request without asking its operation (D565). `session.status` is asked for each list and each call, and a list with a token is not kept (`cacheScope` `private`, `ttlMs` 0; D566); a token the node refuses, or no node, offers nothing, and says why in the node's words (D567). The guards of the PIN screen and of private profiles hold with a token too (D568), and so do the framing and the bounds of C1. The page of the tools has a column of the scope each tool needs, by the node's own check (D569), and `docs/run/assistant.md` says how to give the bridge a token. Tests: `jukelet-host/tests/tokens.rs` (the operations of a token of each scope, of a guest's token, and of a signed-in user), `tests/permissions.rs` (a session's status names its operations); unit tests of the bridge (a list by the token's operations and not kept, a call and a resource the token may not have refused without asking them, a token the node refuses, a node that does not name the operations, which addresses leave the machine), of the file (its secret shown nowhere, a file others may read refused, a secret with a line end or a space refused); and the built program against a node over the simulators that takes no program of its machine without signing in, with real tokens made by `token.make`: one of `read` and `control` that is offered the press and not `account_notices`, presses, reads what plays and stops it; one of `read` alone that is offered no command and whose press is refused before the node is asked; the program without a token refused by that node (`not-signed-in`); a token's file of mode 0644 refused before the program speaks; neither secret on standard output or standard error; a token with a node off this machine warned of on standard error. **Review** (code-review skill, 2026-12-14), three findings, each fixed in a further commit: `operations` named the queries of a profile to a token that may view none (D563); an answer without `operations` was taken for a token that may call nothing (D567); a secret sent off the machine in plain HTTP went unsaid (D560). **Not built:** `destructiveHint` (C5); a notice to the client when what the token may call changes (`listChanged`); a screen of the WebUI or a command to make a token, so a user makes one with the API while signed in. **Not verified:** a real assistant with a token, by hand; a node on another machine of the local network; Windows, where the file's mode is not checked |
| C5 | Confirmation outside the conversation: a privileged tool answers "confirmation pending", and a person confirms in the WebUI. Destructive tools are marked in their descriptions and with `destructiveHint`. **Serves** F-MCP-7, F-MCP-5, S-24. **Needs** C4 | no | built (2026-12-14), on `feat/mcp-confirmations`: a token's command that a person confirms first, by its `BY_TOKEN` or by what it reaches (a press or a scene that would start or end a mode, an edit of a section a person confirms first), is kept in the node's memory and answered `202` `confirmation-pending` with its identifier, and nothing is done (D580, D582, D585). A new `ByToken::Never` refuses outright what carries a password or signs in at a service, and the answers to a confirmation (`person-needed`); a token asks for a token only with `administration`, and for none that gives more than it does (D581). `confirmation.list`, `confirmation.approve` and `confirmation.deny` are new operations of the API: a signed-in person who sees the call and may make the operation approves it, and the node makes it once, exactly as sent, as the token now within what the person may do (D583, D584); four entries of the audit trail (D586). MCP offers `station_start-mode`, `station_stop-mode`, `counters_reset` and `confirmation_list` with a token; a call that waits is no tool error and says plainly where a person confirms it and how to learn the outcome (D587). Every offered command carries `destructiveHint`, `idempotentHint` and `openWorldHint` from the catalogue's `EFFECTS`, and its description says when it is destructive or waits for a person; the page of the tools has a column of marks (D588). The WebUI has a view **To confirm**, and `docs/use/confirm.md` says how to use it (D589); `docs/run/assistant.md` and `docs/reference/api.md` say what waits. Tests: `jukelet-host/tests/confirmations.rs`, against a node over the simulators with real tokens and sessions: a token's start of a mode waits and does nothing, its own token, another token of its user, a program of the machine without a session and another member cannot approve it, its user approves it and the mode starts exactly as asked, once (`not-pending` after), with the audit entries; a token's press whose rule would start a mode waits, plays nothing, and once denied is never made; a call nobody answers expires after 15 minutes by a held clock and is not made; a token made by a token waits and its secret goes to that token alone; a token revoked meanwhile makes nothing when approved (`failed`, `token-not-valid`); `user.create` with a token is refused (`person-needed`) and a call the token's scopes do not allow is refused, not kept; a member approves its own token's call; a token of `read` and `control` asking for a token is refused at once, and a token of `administration` asking for one of more scopes fails when approved (`token-gives-more`). `tests/mcp.rs` (over HTTP) and `crates/jukelet/tests/mcp.rs` (the bridge with a token): the tool is listed with its marks and its call answers that it waits, not as an error, with an identifier that `confirmation_list` and the API find pending. Unit tests of the store (a call ends unanswered and is forgotten later; only the asking token is given the answer), of the catalogue (every offered command has an effect; annotations and marks as `EFFECTS` and `BY_TOKEN` say), of the permission tables (a new column value `n`), and the WebUI's `Confirmations.test.ts` (each call in the household's words, approve and deny by the identifier, a refusal said, what ended said). **Review** (an independent review, 2026-12-14), three findings, each fixed in a further commit with a test that fails without the fix: a token made later under a revoked token's name was taken for it, saw its calls and was given their answers, as a new token's secret; the token is now known by its secret's hash (D585); a full table gave way to an approved call still being made, whose answer was then lost; only a call that is over gives way (D582); `confirmation_list` gave an assistant what a call answered unfiltered, and a call approved later was not held to MCP's guard of private profiles; the answer is now given by the call's own rule, and an assistant's call (`jukelet-via: mcp`) is not made where its station listens as a private profile by then (D584, D587). **Second review** (2026-12-14), four findings, each fixed in a further commit with a test that fails without the fix: an approval whose request was dropped midway left the call approved for ever; the call is now made in a task the request does not cancel (D584; unit test `an_approval_dropped_midway_still_ends_the_call`); an approved press was made against what the surface showed at the approval; it is now made only while its key reaches what it reached when held, else `press-changed` (D584; `an_approved_press_is_made_only_while_its_key_reaches_the_same`); a large deletion of a history waited for a person at each part; the approval now makes it whole (D584; `an_approved_deletion_of_a_history_is_made_whole`); a token could make a token that outlived it, and the person saw only its name; such a token is refused (`token-gives-more`) and the WebUI shows its scopes, profiles and days (D581, D589; `a_token_cannot_have_a_person_make_a_token_that_outlives_it`, `Confirmations.test.ts`). **Third review** (2026-12-14), two findings, each fixed in a further commit with a test that fails without the fix: `jukelet mcp` without a token offered `confirmation_list`, and the list gave a call's arguments as sent, private profiles included; the list is now offered only with a token, and the arguments name no private profile (D587; `without_a_token_nothing_that_waits_is_offered_nor_listed`, `what_a_call_that_waited_answered_is_given_as_its_own_rule_gives_it`); one user's tokens could fill the table with waiting calls; a user's tokens have 16 waiting at most (D582; `one_user_s_tokens_do_not_keep_another_s_calls_from_waiting`). **Fourth review** (2026-12-14), two findings, each fixed in a further commit with a test that fails without the fix: an approved scene ran whatever the scene did at the approval, without the checks of modes and requests; every call whose effect hangs on what can change (a press, a scene, a start or an end of a mode, an undo) is now made only while it would do what it did when it was kept, else `changed` (D584; `an_approved_scene_runs_only_while_it_does_the_same`, and the press's test, whose reason is now `changed`); the WebUI described a revocation of another user's token without the user, and other calls without what they act on; it now names them (D589; `Confirmations.test.ts`). **Fifth review** (2026-12-14), two findings, each fixed in a further commit with a test that fails without the fix: a token's `config.change` that set a plugin's password or a request's header was kept as sent and shown so in the WebUI and the list; such a change is now refused as `person-needed` and never kept (D581; `a_change_that_sets_what_grants_access_is_never_kept_to_be_shown`); an expiry was audited only when next seen, with that time as its end, and lost at a restart; it is now written by a sweep every five seconds with the end of its time, and what still waits as the server stops is written as expired (D586; `a_call_nobody_answers_is_audited_as_expired_while_nobody_asks`, `a_call_that_waits_as_the_node_stops_is_audited_as_expired`, unit test `a_call_ends_when_its_time_is_up_however_late_that_is_seen`). After it, a token's token asked for without `days` was refused nearly always, as it would outlive the asking token by the time it was made; it now ends with the asking token at the latest, explicit `days` that would outlive it are still refused, and the WebUI shows the day it ends (D581; `a_token_cannot_have_a_person_make_a_token_that_outlives_it`, `Confirmations.test.ts`). **Sixth review** (2026-12-14), three findings, each fixed in a further commit with a test that fails without the fix: a full table gave way to the oldest finished call whoever asked it, so other users' calls could drop a made call's answer, as a new token's secret, before its token read it; what a made or failed call came to now stays until its token lists it or its hour ends, and a table full of it takes no more calls (D582; unit test `what_a_token_has_not_learned_does_not_give_way`); a call was kept once its body was JSON, so a body with a wrong field waited, was shown and counted, and failed only when approved; it is now read as its command reads it and answered `malformed` at once (D580; `a_call_the_command_cannot_read_is_refused_and_not_kept`, unit test `every_command_that_waits_by_its_name_is_read_before_it_is_kept`); what a press reached included its key's words as drawn, so an approved press on a key that shows what plays failed as `changed` once the title changed; the key is now described by its placement or slot as set up (D584; `an_approved_press_on_a_key_that_shows_what_plays_is_made_after_the_title_changed`). **Not built:** a confirmation shown or answered on a station's device (S-24 "on a station if configured"); a configurable time to wait; keeping what waits across a restart; an event on the stream when a call waits or is answered; a notice in the WebUI outside the view (a count in its link). **Not verified:** a real assistant calling a tool that waits, by hand; the WebUI's view in a browser (its unit tests ran under jsdom, the end-to-end tests were not extended); the Svelte autofixer could not be fetched (network refused), `svelte-check` passed |
| C6 | Commands that change the device one thing at a time, in place of a change of the configuration that an assistant writes (D550): add a key to a screen, take it away or move it; bind an action to a key's gesture; change a behaviour; and the like, each named in the household's terms and checked as `config.change` is. Each is one step of the configuration's history, so `config.undo` takes it back, and each is offered to the assistant as its own tool; `config.change` stays refused to it (D432). The WebUI's panel uses the same commands. **Serves** F-MCP-3, F-MCP-5, S-05. **Needs** C5 for the commands that wait for a confirmation; the list of commands is to be put to the owner | no | stage 1 built (2026-12-14), on `feat/config-commands-tiles`, not reviewed: the commands of screens, tiles and behaviours with `dry-run`, which S-05 needs. `screen.create`, `screen.update`, `screen.remove`, `tile.add`, `tile.update`, `tile.move`, `tile.remove`, `tile.bind`, `tile.unbind`, `tile.hide-for`, `tile.show-for`, `behaviour.set` and `behaviour.clear` in `jukelet-api` (`tile.rs` new; `screen.rs`, `behaviour.rs`), each with `dry-run`, `session` and `description`, answering `config::Edited` (D591). Each is made into the edits of `config.change` by `jukelet-host`'s `config::commands`, from the household's written configuration (D590), and goes its path in `node/edits.rs`: the operation's permission, the sections' (`may_edit`), the audit trail, the history and the whole configuration's validation. The queries `screen.list` and `screen.get` read the written screens. Keys, positions, contents, bindings, profiles' lists and behaviours' places as D592 to D597 say. The API serves them by name (D599). MCP offers one tool per command, the two queries, and `config.undo`; `config.change` stays refused (D598). Docs: `docs/run/assistant.md`, `docs/reference/api.md` (permissions and a paragraph), the generated tools page. Tests: `jukelet-host/tests/config_commands.rs` against a node with its configuration in a folder: S-05 end to end (a search, `tile.add` with `dry-run` that writes nothing and answers only the lines added, `tile.add`, the tile on the deck in its place, `config.undo` of the session gives back the file byte for byte, comments kept); positions (alphabetical, before, after, renumbering, a move, `key-taken`, `no-such-tile`); a fixed layout (first free, `cell-taken`, a move to a cell); `tile.update`, `tile.bind` and `tile.unbind` (unbinding what is not bound is no step), `tile.hide-for` and `tile.show-for`, a profile without a list, `tile.remove` of a hidden tile; screens made, renamed, refused while a tile opens them or a profile's home, removed; a behaviour set at a tile's profile rung, read back by `behaviour.explain`, a value refused, a place `malformed`, cleared; a guest refused, a member's token of `administration` that adds a tile, is held with `confirmation-needed` for a profile's list, and takes back its own step; the answer's JSON read back. `jukelet-host/tests/mcp.rs`: S-05 over HTTP with a real token (`screen_get`, `tile_add` with and without `dry-run`, `config_undo`). `crates/jukelet/tests/mcp.rs`: the same over standard input and output against a running node. Unit tests of keys and of behaviours' paths. **Review** (independent, 2026-12-14), four findings, each fixed in a further commit with a test that fails without it: an answer's patch carried whole lines naming a private profile, which now read `private` (D598); `tile.update` of a pack's tile left the pack's keys of a map beside the new ones (D594); a key that a pack has and the household took away was given to something new, which merged with the pack's (D592); the guard of MCP checked only a top-level `profile`, now every profile the arguments name, and the node refuses a behaviour without a namespace (D597, D598). **Second review** (2026-12-14), three findings, each fixed in a further commit with a test that fails without it: `screen.get` and an answer's patch showed a tile's key and label where the tile names a private profile, and only an assistant was spared the patch's lines, so the node now withholds the tile and the patch from any caller who may not be told of the profile and MCP does the same by what is offered (D598); a screen made fixed was written without a variant, which the configuration refuses, and is now given one for each grid the node has (D593); a token's edit of a profile, a behaviour for a profile, a removal and a key bound to `profile.switch`, `mode.start`, `mode.stop` or `http.request` need a person's confirmation (D599). **With C5** (rebased on it after #287 was merged): those calls wait for a person (`confirmation-pending`), are made once approved only while they would change the same (`changed` otherwise), and the WebUI's **To confirm** says each in the household's words; the tools carry C5's effects and marks (D599). Tests: `jukelet-host/tests/confirmations.rs` (a token's `tile.remove`, `tile.bind` of `profile.switch` and `tile.hide-for` wait and change nothing; approved, each is made; one whose tile a person changed meanwhile fails as `changed`; another action is bound at once), `Confirmations.test.ts`, the catalogue's and the permission tables' tests. **Third review** (2026-12-14), four findings, each fixed in a further commit with a test that fails without it: `tile.update` that set a tile's `action` field to `profile.switch`, or changed the `with` of a key that switches the profile, was not held; what each tile the edits reach would do is now compared with what it does (D599; `a_token_s_update_that_makes_a_key_switch_the_profile_waits`); `tile.remove` of a tile a private profile hides was refused to a member who manages public profiles, telling of the profile; taking it out of the profile's list is now part of the step without the profile's permission, and the answer leaves it out (D596; `a_tile_a_private_profile_hides_is_removed_without_telling_of_it`); a token's dry run of a change that waits was held instead of answered; it is now answered, by the node and the server (D599; `the_commands_are_checked_as_config_change_is`, `a_token_s_change_of_a_tile_that_a_person_confirms_waits_for_the_person`); `cell` found its variant by the text it was given, and wrote one on an automatic layout; the grid is compared and written as it writes itself, which is the only spelling it reads, and `cell` on an automatic layout is refused (D593; `a_tile_takes_a_key_of_a_fixed_layout`). **Fourth review** (2026-12-14), three findings, each fixed in a further commit with a test that fails without it: an answer's `edits` named a tile `screen.get` shows as `private`, by the renumbering of `tile.move` and the variants of a screen made fixed; such edits are now left out and counted in `edits-withheld`, and MCP withholds the edits with the patch (D598; `the_edits_of_a_change_do_not_tell_of_a_private_tile`, `mcp::private::tests::a_patch_that_names_a_private_profile_is_withheld`); a command was made into edits before the profiles it names were checked, so a private profile was answered otherwise than a missing one (`screen-not-attached`, a refusal of the permission, or a change made); a profile hidden from the caller is now refused first as `no-such-profile` with the same text (D598; `a_private_profile_is_answered_as_one_there_is_not`); `screen.update` with a template and `layout: fixed` made the first variants around the old template's slots; the two together are refused with `template-and-layout` (D593; `a_screen_made_fixed_is_given_a_variant_for_each_grid`). **Fifth review** (2026-12-14), three findings, each fixed in a further commit with a test that fails without it: MCP's guard of a change read a profile only in `profile` and the keys of `profiles`, so one named in `default-profile`, `selectable-profiles` or `favourites-of` reached the node; it now reads them with `withheld::profiles_named`, the node's own reading (D598; `mcp::private::tests::a_change_that_names_a_private_profile_anywhere_is_not_asked`); `first-free` on a fixed layout whose tiles flow to a second page took one of its two paging keys; it now leaves them, and the tile flows (D593; `a_tile_put_first_free_leaves_the_paging_keys`); `behaviour.set` wrote a map as given, merged with a pack's or the defaults'; it is now put over theirs with the marker (D597; unit test `a_behaviour_set_replaces_what_is_below_it`). **Sixth review** (2026-12-14), three findings, each fixed in a further commit with a test that fails without it: a refusal named a private tile (`cell-taken`) or told it from a tile there is not (`no-such-tile` for `before` and `after`, `key-taken`); the commands' context now knows the caller's private tiles, a cell is taken by "a tile", a place by one is answered as by one there is not, and its key is in use without saying whose, a small leak recorded in D592 (D592, D593; `a_refusal_does_not_tell_of_a_private_tile`, with a member's token); `config.undo` checked every path of a removal's step, so a token could not take back the removal of a tile a private profile hides; the paths of what only took a reference away are kept with the step, and the undo asks for the others only (D596; `a_removal_of_a_tile_a_private_profile_hides_is_undone`); the middle of two orders far apart overflowed an i32; orders are reckoned in i64, and renumbered where the place falls outside one (D593; unit test `an_order_far_out_is_reckoned_without_overflow`). **Seventh review** (2026-12-14), two findings, each fixed in a further commit with a test that fails without it: `screen.get` and a command's `patch` showed a name and password in an address, as a radio tile's path, which `config.get` leaves out; `screen.get` reads the documents as `config.get` shows them, a patch with a line the log's scrubbing would change is withheld, and an edit that sets what can grant access is left out of `edits` (D591; `a_password_in_an_address_is_not_shown`, with `tile.remove`'s dry run); `behaviour.set` on a screen or a tile there is not made a blank one; it and `behaviour.clear` now look both up and refuse with `no-such-screen` or `no-such-tile`, a private tile answered as missing (D597; in `a_refusal_does_not_tell_of_a_private_tile`). **Eighth review** (2026-12-14), two findings, each fixed in a further commit with a test that fails without it: `tile.hide-for` for a profile without a list of screens wrote a list of every screen there was, which kept it from screens made later; the configuration has no other place for the tiles a profile hides, so it is refused with `screens-list-needed` (D596; `a_tile_is_changed_bound_hidden_and_removed`); `screen.remove` of a screen a profile or a mode lists failed the configuration's check and no command could detach it; the lists give it up as cleanup kept with the step, so `config.undo` puts them back, and a profile's home, a mode's only screen, a tile that opens it and a rule pressed on it refuse it with `screen-in-use`; a jump is refused rather than removed (D596; `a_listed_screen_is_removed_and_undone_and_a_home_screen_is_refused`). **Ninth review** (2026-12-15), two findings, each fixed in a further commit with a test that fails without it: `active`, `household` (for whom a step `play` plays), `profile` (of `favourites-of`) and a parameter as `$profile` were read as profiles' keys, so a command writing one was refused as `no-such-profile` and the words were withheld where a profile of that key was private; one rule, `withheld::names_a_profile`, now reads profiles for both, with C7's `reserved()` (D598; `a_word_for_a_profile_names_none`, in `config_commands.rs` and as a unit test of `withheld`); `tile.remove` of a tile a rule's `when.press` names, the household's or a mode's, failed the configuration's check as `invalid-configuration`; it is refused with `tile-in-use`, naming the rule (D596; `a_tile_a_rule_is_pressed_on_is_refused`). **Rebased on C7** (2026-12-15, after #291 was merged): the branch's copy of `reserved()` is dropped for C7's, and C7's withholding reads profiles through `names_a_profile`, as `profiles_named` does; `config.get`'s and the commands' hidden profiles are one function, C7's `hidden_in`. C7's rule that no step made for a caller changes what is withheld from it holds for every command, which goes through `config_traced`, and for `config.undo` of one; the cleanup of `tile.remove` and `screen.remove` and the `References` paths needed no exemption from it, as they take away keys of tiles and screens from lists and change no value that reads `private` (checked by making the rule refuse every step: the five tests of a private profile's lists and their undo then fail, and pass with the rule as it is). `screen.get` shows as `private` a tile whose behaviours are written for a hidden profile (`behaviours.profiles.<key>`), while `config.get` shows that key, as C7 withholds a profile's key where it is a value, not where it keys a map; `screen.get` withholds more there, and tells nothing `config.get` does not. **Tenth review** (2026-12-15), two findings, each fixed in a further commit with a test that fails without it: `behaviour.set` took any dotted key, so `profiles.dad` on a screen wrote into the screen's values for a hidden profile, which the check of a command's profiles did not see; a behaviour the node does not have is now refused with `no-such-behaviour` before anything is made, as `behaviour.explain` refuses it, and the profiles an edit's path writes under are checked as the arguments' (D597; `a_behaviour_that_reaches_a_profile_s_values_is_none`, unit test `an_edit_names_the_profiles_its_path_goes_through`); a tile that names a hidden profile was answered as one there is not by `before`, `after`, a behaviour's place and `key-taken`, and taken as it was by the other tile commands, which told of it; following the owner's model of 2026-12-14 (D610), every command takes it as the tile it is, `screen.get` and MCP's `screen_get` list it under its key with only the profile's key read `private`, as `config.get` does, which also ends the difference between the two that the rebase found, and a change's patch and edits are withheld only where they name such a profile (D592, D593, D598; `a_tile_that_names_a_hidden_profile_is_the_tile_it_is`, `the_edits_of_a_change_name_a_tile_of_a_hidden_profile_by_its_key`, `a_tile_of_a_private_profile_is_listed_with_the_profile_private`, `mcp::private::tests::a_tile_or_a_change_names_no_private_profile`). A hidden profile's key where it keys a map, as `behaviours.profiles.dad`, is shown by `config.get` and is left to a change of C7's after this one. **Eleventh review** (2026-12-15), three findings, each fixed in a further commit with a test that fails without it: a token's key bound to `scene.run` was made at once, though the scene, or one it runs, switches the profile or starts a mode; the steps of the scenes a step runs are read at any depth, each scene once, as `requests_on_keys` reads them, and such a key waits for a person (D599; `a_token_s_key_that_runs_a_guarded_scene_waits`); a dry run's preview did not judge what is withheld from the caller, so it could answer a patch where the call is refused `withheld`; the editor's preview now unmasks the edits and keeps what is withheld as the change does, the dry run traced for its caller, so it is refused with the same words (D591; unit test `node::tests::a_preview_withholds_as_the_change_does`, as no command of the screens and tiles reaches such a refusal by itself today); `screen.remove`'s edits of `modes.*.screens` and `profiles.*.screens` skipped the permissions, and `config.undo` skipped them as references; they are now checked as `config.change`'s, a refusal naming the list, and are no references (D596; `a_listed_screen_is_removed_and_undone_and_a_home_screen_is_refused`, `the_undo_of_a_removal_edits_the_lists_as_config_change_does`). **Twelfth review** (2026-12-15), three findings, each fixed in a further commit with a test that fails without it: `tile.hide-for` replaced a profile's entry of the screen with `{ screen, hidden-placements }`, dropping what else it said; it now keeps the entry and sets only `hidden-placements`, as `tile.show-for` does (D596; unit test `a_hidden_tile_keeps_the_rest_of_the_entry`, as the configuration takes no other field of an entry today); the refusal of `screen.remove`'s edit of a hidden profile's list said the profile was private through the permission's text; it now says only that the screen is in the screens of a profile the caller may not edit, the residue accepted (D596; in `a_listed_screen_is_removed_and_undone_and_a_home_screen_is_refused`); `screen.remove` could leave a profile's list empty, which the configuration refuses, as the home must be among it; it is refused with `screen-in-use` as a profile's only screen, which no valid configuration reaches (D596; unit test `a_profile_s_only_screen_is_not_removed`). **Thirteenth review** (2026-12-15), two findings, each fixed in a further commit with a test that fails without it: a change was taken to name a hidden profile where a word of a line of its patch was its key, so a label `ola` withheld the patch where `zzz` did not, which told of the profile; a change now names a profile only where the configuration takes a profile's key, in its edits and in what they replace or take away, and the answer's `profiles`, which MCP reads, come from the same (D598; `a_label_that_is_a_hidden_profile_s_key_tells_nothing`, `mcp::a_label_that_is_a_private_profile_s_key_tells_nothing_over_http`); a token's `tile.unbind` of a press bound to `nav.back`, or its binding to `tile.default`, let the press reach the tile's own `profile.switch` without a person's confirmation, as only the steps written were compared; what each gesture runs is now compared (D599; `a_token_s_call_that_lets_a_gesture_reach_a_guarded_action_waits`). After it, as the owner's coordinator asked, a patch's headers write `[withheld]` for a document whose name names a profile hidden from the caller, as `config.get`'s origins do (D598; `a_document_named_after_a_hidden_profile_is_withheld_in_the_patch`). A command asked for an assistant (`jukelet-via: mcp`) is then judged as `config.get` judges one, every profile no station offers hidden, and says `judged-for-assistant` (D598; `mcp::a_command_for_an_assistant_is_judged_as_config_get_judges_one`). **Not built:** `dry-run`'s images of the tiles; a screen's icon, which the configuration does not have; a layout's `sort` and `new-placement`; the gestures `turn` and `turn-press`; behaviours of a collection or a station; the groups of the proposal stage 2 does not build (templates, series, modes, scenes); the WebUI's panel on these commands. **Not verified:** a real assistant using the tools (S-05 with a model); a node whose packs or defaults say a tile, which is removed with the marker and tested only through the editor's own tests; a node on the Raspberry Pi. **Stage 2 built** (2026-12-15), on `feat/config-commands-profiles`, not reviewed: the commands of profiles, items, static collections and rules made from a template, made, checked and answered as stage 1's are. `profile.create`, `profile.update`, `profile.remove`, `profile.attach-screen`, `profile.detach-screen`, `profile.set-home`, `item.update`, `collection.create`, `collection.add`, `collection.remove-item`, `collection.move-item`, `collection.remove`, `rule.add`, `rule.update` and `rule.remove` in `jukelet-api` (`profile.rs`, `item.rs`, `collection.rs`, `rule.rs` new), each with `dry-run`, `session` and `description`, answering `config::Edited`; made into edits in `jukelet-host`'s `config/commands/` (`profiles.rs`, `items.rs`, `collections.rs`, `rules.rs`), on stage 1's path in `node/edits.rs`, served by name, held for a person as D677 says, and offered to an assistant one tool each (D670 to D679). A profile hidden from the caller, named by the arguments, by a rule's scope or its values, or where the edits write, is answered as one there is not; a key a new profile asks for is refused alike whoever has it (D670). A rule made from a template is read as written, before the template makes it (`Layered::as_written`, D676). Docs: `docs/reference/api.md` (permissions and a paragraph), `docs/run/assistant.md`, the generated tools page; the WebUI's **To confirm** says each in the household's words. Tests: `jukelet-host/tests/config_entities.rs` (each command made after a dry run that answers the same edits and writes nothing, then taken back by `config.undo` byte for byte; the refusals of a call and of its dry run alike; a hidden profile answered as an unknown one by every command that names one, and a rule scoped to it kept from the member as `withheld`; `key-taken` alike for a hidden and a visible profile; a token's change of a profile or a rule waiting, its dry run answered, a collection made at once; a profile a station or a rule names kept, its values on a screen taken away with it; collections' positions, `not-static`, `collection-in-use`, `no-items`, `last-item`; a mode's own rule; an item's values and `unknown-item`), `mcp::a_profile_no_station_offers_is_one_there_is_not_to_the_commands_over_http`, the permission tables, the catalogue's lists and `Confirmations.test.ts`. **Not built** in stage 2: a profile's visibility, PIN, layout template and exploration, and its explicit content and progress, which the configuration does not have (D671); smart collections; templates of the household's own and rules written by hand, which stay a person's (D676); the WebUI's panel, which edits none of these today (D679). **Not verified** in stage 2: a real assistant using the tools; a pack's rule or collection changed by a command |
| C7 | The resources of F-MCP-4 that no query gives yet (the configuration, its schema, profiles, statistics), and subscriptions to what plays, from the event stream. **Serves** F-MCP-4. **Needs** C3 | no | built (2026-12-14), PR #291, reviewed once, the review's findings fixed (below). **What:** `config.get` is offered as a tool, a resource and a template `{?section}`, under a rule of its own for private profiles that leaves out of the section `profiles`, of `origins` and of `withheld` every profile no station offers and has the node's own rule of what names a profile write `private` for every profile but those offered, in a read of any section (`mcp/private.rs`, D610); what grants access is left out by the node, as for the API. The schema was a resource already (D611). The profiles are the resource `jukelet://queries/config.get?section=profiles`, listed without a token only, as the node shows a token's `config.get` the screens alone (D612). Statistics were not built here, as no query of them existed; H7 has since offered them as tools and resource templates (D613). What an output plays is watched as `jukelet://queries/playback.now-playing?output=<output>` (`mcp/subscriptions.rs`, D614): with `resources/subscribe` and `resources/unsubscribe` of the revisions with `initialize` on standard input and output, and with `subscriptions/listen` of 2026-07-28 on both transports, acknowledged with the resources taken and no other kind of notice, ended by `notifications/cancelled` (D615); a notice is `notifications/resources/updated` with the address alone, so it names no profile and nothing that plays, and is sent only where a read of the resource, under every guard of a read, shows other than the read the client was last told against (D614). Each resource watched is first read as the caller, and refused as a read would be; that read is what the first change is told against (D619). `jukelet mcp` follows the node's WebSocket `/api/v1/stream` as the same caller while something is watched, and writes a notice between the answers, never before a listen's acknowledgement (D617). `/mcp` answers a listen with an event stream: the acknowledgement, a notice for each change of a read of the resources watched, followed from the node's changes subscribed to before the listen's first reads, a comment every 25 s, and the listen's answer when its token ends, is revoked or makes another caller, as the API's stream is closed then; 406 for an `Accept` without `text/event-stream`; still no `GET` stream and no session, so the revisions with `initialize` watch nothing over HTTP (D616). The tools' page names the configuration, the resource of the profiles and what is watched; `docs/run/assistant.md` says what an assistant reads of the configuration and how it is told what plays. **Tests:** unit tests of what is watched and told (`mcp/subscriptions.rs`), of the server (a client of 2025-11-25 subscribes, is refused an output the node does not have and a resource not watched, unsubscribes; a listen is acknowledged with only what it may watch and cancelled; a transport that notifies nothing takes no subscription; a token that may not read what plays watches nothing and the node is not asked; the configuration without a profile no station offers, its rule naming it `private`, its origins and its withheld paths, and a read of the rules alone naming it `private` too; another item of a private profile's session is not told and its pause is, while each item of the family's is; a change after the first read is told, the first read itself is not); `jukelet-host/tests/mcp.rs` against a node over the simulators with its documents in a folder: an administrator's token is listed the configuration and is given its screens alone, without Dad's private profile or the request's secret, and refused the section of the profiles; a token of `read` and a guest's token are not listed it and are refused it as a resource not there; the schema is listed to each; the protocol without a token, asking the node over HTTP as the local caller as `jukelet mcp` does, is given the configuration and its profiles without Dad and without the secret, the rule naming `private`, and the rules and the stations read alone without Dad; a listen over HTTP answered as an event stream with its acknowledgement, then a notice, by the address alone, when the family's radio starts, when it stops and when Dad's starts, after which a read says `private`; a listen refused 406, and `resources/subscribe` of 2025-11-25 refused over HTTP; `jukelet/tests/mcp.rs`, the built program against a node over the simulators: a client of 2026-07-28 and one of 2025-11-25 at once, each told of a press, a stop and Dad's play in its revision's words and never with Dad's name or the title, a read saying `private`, nothing told after a cancel and an unsubscribe. **Review** (2026-12-14, independent): three findings, each fixed in a commit of its own with a test that fails without it. (1) A read of one section, as the rules, named a profile no station offers, as the rule took the profiles to hide from the answer's section `profiles` (D610). (2) Each change of the playback was told, and `jukelet mcp` compared the whole playback, so a client could count and time a private session's items (D614). (3) Over HTTP the node's changes were subscribed to after the listen's reads, and the bridge took the first state its stream gave as no change, so a change made while a client began to watch could be lost (D616, D617); that race has no test of its own, only the unit test of what is compared. The simulators give no change of a private session that a read does not show (the browser's output stays starting), so (2) is tested in the unit tests only. **Third review** (2026-12-14, after the rebase): two findings, each fixed in a commit of its own with tests that fail without it. (1) Words in place of a profile's key (`active`, `household`, `favourites-of: profile`) read `private` and were listed in `withheld`; a text is now untold only where it is a real profile's key not offered. (2) What belongs to an untold profile alone (a rule scoped to it, a screen only it has) showed under its own key with its items, and `origins` named its document; such entries are left out and listed by section, and a document named after it reads `[withheld]`, in the node's `config.get` too (D610). **Fourth review** (2026-12-14): three findings, each fixed in a commit of its own with tests that fail without it. (1) With a token, or where the whole configuration could not be read, a screen only a profile no station offers has was shown with its items; the node now judges it for an assistant, and a section is not given without the whole (D610). (2) A document was hidden wherever its path held an untold key, so a short key hid nearly every document; whole words of the path are matched now (D610). (3) Only a change of the playback led to a read, so a session whose owner stopped being offered was not told; a change of a station's profiles now reads every output watched again, over HTTP and on standard input and output (D614, D617). **Fifth review** (2026-12-14): three findings, each fixed in a commit of its own with tests that fail without it. (1) A document's path was split on `/ . - _` alone, so `Dad screens.yaml` or `dad's.yaml` kept their names; every character but a letter or digit separates words now (D610). (2) `jukelet mcp` did not say on its queries that it asks for an assistant, so with a token it still showed a screen of a profile no station offers; its queries and stream carry `jukelet-via: mcp` now (D610, D617). (3) A rule scoped to `private` vanished for an administrator where documents not valid yet keyed a profile so; `private` stands for a hidden profile only in answers the node masked (D610). **Sixth review** (2026-12-14): three findings, each fixed in a commit of its own with tests that fail without it. (1) A screen opened only by a key of an untold profile's own screen was shown; such a screen is that profile's now, however deep, and a key shown that opens it reads `private` (D610). (2) `config.change` could set or drop at an entry left out for the caller; that is refused as at a key in use, `taken` (D610). (3) A token or a client could keep any number of listens open; four at most now, one more refused with `too-many-listens` (D616, D617). **Seventh review** (2026-12-14): the check of (2) missed a whole section set or dropped, `config.undo`, and a screen saved as shown with `private` over a hidden screen's key; one rule replaces it, checked by the editor for every step made for a caller: no edit made for a caller changes anything withheld from it, and a `private` written back where it was shown keeps the key it stands for (D610). **Eighth review** (2026-12-14): a document's name was matched by every word of its absolute path, so a hidden key `home` withheld nearly every origin; only its path within the household's folder, or a file stem elsewhere, is matched now (D610). **Ninth review** (2026-12-14): (1) a `private` value within a list froze the whole list for the caller; the element that holds it is kept by what it is, the others change freely, and its refusal says `withheld` (D610). (2) `jukelet mcp` did not follow a station added while it listened; the stations are read again after each change of a station's profiles and every 45 s (D617). **Tenth review** (2026-12-14): a caller's step could show what was withheld, as a told profile given a hidden profile's screen; what was withheld before a step must stay withheld after it (D610). **Eleventh review** (2026-12-14): a told profile left without a list of its screens is refused as `screens-needed`; a document outside the household's folder, or of an unknown one, is judged by its whole path, in the bridge too (D610); a station that goes tells every remaining station's profiles again, so a listen reads again (D617). **Twelfth review** (2026-12-14): the owner decided that entries of a hidden profile stay listed, with its key read `private`; the leaving-out of whole entries, `taken`, `screens-needed` and the check that what was withheld stays withheld are gone (D610); the node says `judged-for-assistant`, so the bridge judges whole paths only where the node did not; a failed read of the stations keeps those followed; a refused watch is `-32602`; a listen of nothing watched is answered at once (D616, D617). **Thirteenth review** (2026-12-14): a step for a caller shown every profile no longer merges the documents first, so a broken document can be mended; a hidden profile's key written by a caller is refused as an unknown one, word for word (D610). **Fourteenth review** (2026-12-15): where the configuration takes any key as a profile's, as a plugin's setting `profile`, a hidden profile's key was refused `withheld` while a key no profile has was written; every key written there that names no profile told to the caller is judged alike now, so both are refused `withheld` (D610). **Review of the map keys** (2026-12-15): a hidden profile's key as the key of a map by profile (a screen's, a tile's, a collection's or an item's behaviours for it) was shown; it reads `private` now, `private-2` and on for more in one map, kept by every step for the caller, and the patch of a step that writes where such an entry is, or rewrites a line it is written on, is withheld, judged by paths and where the entry is written and never by its words; no profile is keyed `private` or `private-` with a number (D610). **Not built:** notices of other resources (a screen, a station's profile or mode) and of a changed list (`listChanged`, D618); `resources/subscribe` over HTTP, which needs the stream of `GET` (D616). **Not verified:** a real assistant that subscribes or listens, over either transport; a token revoked while a listen is open, which follows the API stream's own check but has no test here; the event stream through a proxy; the Raspberry Pi |
| C8 | F-MCP-1's parity test: every operation is a tool under the scope that allows it, and every action of the panel is an operation. **Serves** F-MCP-1. **Needs** C4, C5 | no | built (2026-12-15), on `test/mcp-parity`: three checks, each failing where parity breaks; none found a break, and the code is unchanged but for the WebUI's types of its calls. **Every operation a tool or refused:** C1's test in `mcp/catalogue.rs` now also holds that the catalogue is made from the API's one list of operations (`document::names`) and that no operation a token never makes is offered, and its failure for a new operation says which list of which file to add it to, with `EFFECTS` for a command, and how to write the tools' page again (D660). **The tools of each scope:** `tests/mcp.rs` makes, on a node over the simulators, a token of each of the seven sets of scopes for an administrator, a member and a guest, lists the tools over `/mcp`, and compares them with the catalogue's tools whose operations `permissions::callable` gives a caller built from the role and the scopes; each tool is then held to `permit` and `BY_TOKEN`: one listed is permitted or a command a person confirms first, one permitted and not listed names a profile the token may view or act as none of, one a token never makes is never listed, and a call of one not listed is refused before the node is asked (D661). **Every action of the panel an operation:** `query` and `command` of `webui/src/lib/api.ts` take only the names `api-types.ts` lists, so `npm run check` fails for another, and `webui/src/lib/operations.test.ts` reads the page's source: nothing but `api.ts` fetches, nothing but `stream.ts` opens a socket, no other file names an address of the API, and each name `api.ts` calls is an operation of `schemas/openapi.json` (D662, D663). Each check was seen to fail by a change made for it and taken back: an operation taken off `REFUSED`, `callable` leaving out what waits for a person, a call of `playback.jump`, a name made by `+`, and a `fetch` in a file of its own. **Found:** the panel calls 26 operations; MCP refuses 19 of them, each with a reason: seven a token never makes, five of the page's own session and setup, and seven the node would let a token call: an open point (D664). **Not tested:** the bridge on standard input and output with a token (it lists by the same `Server::offered` as `/mcp`), a token limited to some profiles, a member with profiles of its own, and pages of the panel that are not on `main` (PR #296's are checked when it is rebased, D662) |
| C9 | S-05 and S-24 by hand, with a real assistant on the LAN and the published tool descriptions; recorded here | a real assistant | not started |

**Can run in parallel:** C2 beside C1, serialised with the other rows that change the API. C7's queries beside C3.

**Open decisions:**
- **D430**, **Shape of the local bridge:** a subcommand, `jukelet mcp`, of the CLI that is already installed, that
  speaks MCP itself. ADR 0007 asks for "an adapter inside the daemon that exposes selected commands and queries as
  tools and state as resources, over Streamable HTTP, plus a small stdio bridge binary for local agents (F-MCP-6)".
  Here there is no adapter in the daemon yet, and the bridge is not a relay to one: the protocol is in the CLI's
  module, the only place that knows the revision. Agreed by the owner 2026-12-12 as an interim state, until C3 builds
  the adapter in the daemon; then the module moves to a crate both use, or the bridge relays to the daemon's `/mcp`.
  **Ended by C3** (2026-12-14): the module moved into `jukelet-host`, which the CLI and the daemon both use, and the
  node serves it at `/mcp` over Streamable HTTP; the bridge carries the same protocol on standard input and output and
  does not relay (D570).
- **D431**, **Who the bridge is to the node:** the local caller, `Caller::local()`, as every command of the CLI is.
  ADR 0023 says "stdio transport: the bridge runs as the local user and uses a token from its configuration."; here
  the bridge carries no token and the node takes it for an administrator. Agreed by the owner 2026-12-12 as an
  interim state. C4 moves the bridge to a token from its configuration once row B5 of `plan-0.4.md` is on `main`.
  Reason: nothing can sign a request today, and the guard admits only the machine itself. **Ended by C4**
  (2026-12-14): with `--token-file` the bridge is the token's user within its scopes (D560); without it, it keeps the
  local caller, as the owner decided on 2026-12-12 (D561).
- **D432**, **What a local assistant may call:** the queries `OFFERED_QUERIES` names, those of the household's
  state. Of the commands, `surface.press`, `playback.stop` and `favourite.set`, which do what a key does and can be
  undone. The rest are refused, each with a reason the assistant is told. An operation added to the API is offered
  to no assistant until it is put on one of the lists, and a test fails until then. These lists guide an assistant
  that keeps to the protocol and stop nothing that can run programs on the node's machine, which can ask the node
  for anything as the local caller; `docs/run/assistant.md` says so. Reasons:
  - as the local caller the bridge could do everything, and ADR 0023 says the privileged list starts wide;
  - rules and limits refuse a press as they refuse a key. A PIN that the caller enters itself confirms nothing
    (ADR 0023), and the keys of the PIN screen are its digits, so the bridge asks `surface.screen` before a press
    and presses nothing while the screen's name begins with `@pin/`, or when the node does not name the screen. A
    person who opens the PIN screen between the two requests is not seen;
  - `station.switch-profile` asks for no PIN. Pressing the profile's key switches to a profile without a PIN and
    opens the PIN screen for one with a PIN, where a person enters it;
  - `config.overrides` answers with values of the configuration as they are written, which can hold an address with
    a password;
  - a mode changes which rules bind, and `counters.reset` lifts a limit;
  - `config.change` is not for an assistant: C6 gives it commands of one change each (D550), and sign-ins are a
    person's;
  - setting the node up and managing users are privileged (ADR 0023), and the list of users is identity data
    (F-CFG-10), so `setup.*` and `user.*` are refused, their queries too;
  - `audit.log` is for an administrator to read, as its documentation says;
  - editing progress and `series.restart` cannot be undone from the device.

  **Changed by C4** (2026-12-14): with a token the lists no longer stand in for the node's permissions. They are the
  most an assistant is offered, and the node's answer of what the token may call decides within them (D564); the
  reasons above stay those of what is offered to no assistant until a confirmation outside the conversation exists.
  Without a token they decide alone, as before.
- **D433**, **Tool names:** the operation's name with `.` as `_` (`playback_now-playing`). Reason: MCP allows dots,
  but the Claude API takes `^[a-zA-Z0-9_-]{1,128}$` (platform.claude.com, read 2026-12-11), and Claude Code replaces
  other characters with `_`. No operation's name has an `_`, so the mapping goes both ways.
- **D434**, **Revisions:**
  - 2026-07-28, request by request;
  - 2025-11-25 and 2025-06-18 after `initialize`, for the rest of the process. An `initialize` that names another
    revision is answered with 2025-11-25;
  - 2025-03-26 is left out, since it requires JSON-RPC batches.

  Reason: clients on older SDKs still open with `initialize`, and F-MCP-6 asks for the current revision.
- **D435**, **Library:** JSON-RPC written by hand with `serde_json`, no MCP crate. Reasons:
  - rmcp 3.13.0 (Apache-2.0, released 2026-12-09) would add `futures`, `tracing`, `async-trait`, its macros and
    `unicode-general-category`, and a tokio runtime to a CLI that is synchronous;
  - the bridge needs seven methods.

  What it adds to the build: nothing new; `schemars` and `serde_urlencoded` are in `Cargo.lock` already. Look again
  with C3, where Streamable HTTP is more to write.
- **D436**, **Schemas and answers:**
  - a tool's input schema is the API's, whole: JSON Schema 2020-12, with no `$ref` unless a type contains itself;
  - its description is the API's documentation of the operation;
  - only `readOnlyHint` is given;
  - an answer goes back as the API's JSON in a text content, without `outputSchema` or `structuredContent`.

  Reason: there is one schema, the API's. Structured output waits for a client that uses it.
- **D437**, **Resources:** a query that needs no field is a resource, `jukelet://queries/<name>`. One that takes
  fields is a template, `jukelet://queries/<name>{?fields}`. Reading one asks the query. Reason: F-MCP-4 names the
  state an assistant reads before it acts, and the resources are made as the tools are.
- **D550**, **How an assistant changes the configuration:** with commands that each do one thing the household would
  name, such as adding a key to a screen, binding an action to a key, or changing a behaviour, and not by writing the
  configuration's documents (YAML, or `config.change`'s paths and values) and proposing them as a change set. Decided by
  the owner on 2026-12-14. Reasons:
  - a model that writes documents must know the whole schema and the layers, and a mistake shows only when the whole
    is validated; a command takes only what it needs, and its refusal names what is wrong;
  - a command is checked, confirmed and taken back on its own, and its tool says what it does;
  - the panel needs the same commands (F-MCP-1: every action of the panel is an operation).

  Open: the list of commands; whether a command can be asked for a preview without applying it (F-MCP-3 asks for
  one); which of them wait for a confirmation (C5). Proposed below.
- **D551**, **Names and shape of C2's commands:** `playback.play` (`output`, `item`), `playback.pause`,
  `playback.resume`, `playback.next` and `playback.previous` (`output`), each naming the output as `playback.stop` and
  `playback.set-volume` do, the station being the one that plays there. A pause and a going on apart rather than the
  key's toggle. Taken as recommended, to be put to the owner. Reason: a caller says what it wants, which a toggle leaves
  to a state it may not have read; asking for what is so already succeeds and changes nothing, so a call can be
  repeated.
- **D552**, **For which profile `playback.play` plays:** the station's active profile, as a key of the station plays for
  it, with no `profile` field; to play for another, the station is switched to it first (`station.switch-profile`, or a
  key). Taken as recommended, to be put to the owner. Reason: a press plays for the active profile only, and a scene
  whose `play` names a profile is refused as `not-for-a-key`; a field naming another profile would put the item into a
  history from a station where that profile is not active, and one that must equal the active profile would only guard a
  race. The row's "for a profile" is met by the profile being the one `station.profile` names.
- **D553**, **Which items a call may play:** only an item a key of the station stands for now, as its active profile
  sees the screens under the station's mode: a placement of a screen of the library the station shows the profile, or of
  a screen the core made that one of its surfaces shows or may come back to (a container's entries, a tree, a series'
  entries, a search by letters); and not hidden from the profile by `core.hidden`. Every other item is refused alike,
  `not-playable` and `unknown-item`, as one the household does not have. Taken as recommended, to be put to the owner.
  Reason: the row asks that a call be refused where the press would be, the profile's content included; an item's
  identifier read from a history, a favourite of another profile or a search would otherwise reach what the profile's
  attached screens leave out. Consequences: what a search finds plays once a person places it (the node does not know it
  before, D432 keeps `config.change` from an assistant); an entry of a series whose screen no surface has open is not
  offered, while "continue series" on its key still is.
- **D554**, **How a call's play plays:** alone, without the queue of the list its key is on, from where the active
  profile left it or where `core.resume` says, as a scene's `play` does. Taken as recommended, to be put to the owner.
  Reason: a queue is the list of the screen a key was pressed on, which a call has not; next and previous then refuse it
  (`nothing-to-skip`).
- **D555**, **What `playback.resume` goes on with:** what is paused, Jukelet's or someone else's (D197), and what the
  output let go of while it was paused (D234); never an item that ended, whatever the `replay` of the station's key
  says. A pause works on what someone else plays too, as the key's does. Taken as recommended, to be put to the owner.
  Reason: an assistant that asks to go on means what was paused; playing again what ended is a play, which
  `playback.play` does with its own check.
- **D556**, **A call is not a press of a key:** each first does what a call does to a fade and a sleep timer (D428), on
  a copy of the core as a scene does, so that a refused call changes nothing; it marks no key as refused, is not kept
  for "oops", and its answer comes once the output was asked, without waiting for the output's answer (the stream tells
  what the output did). A pause or a going on still owed is waited for as D559 says. Taken as recommended, to be put to
  the owner. Reason: a key's marks and "oops" are the device's; a caller
  learns what happened from the answer and the stream.
- **D557**, **Whose session a call's play starts:** a session of the station's active profile with an origin of its own,
  `Call` (the station and the user), held by that profile's rules as a scene's session is, and written into the history
  as from the remote; not the `User` origin of ADR 0013's user of the remote, which only the output's and the
  household's rules hold. Taken as recommended, to be put to the owner. Reason: the row asks for the checks a press goes
  through, and a press's session is held by the active profile's limits while it plays; the core's `PlayRequested`,
  which no operation uses, keeps the user's semantics for a later row if the owner wants both.
- **D558**, **Who may call them:** `control-playback`, so a guest is refused, as `surface.press` and
  `playback.set-volume`; with a token, allowed (`BY_TOKEN`), held as the token's press is (`may_play_as` for the
  station's active profile, else `token-cannot-act`); an integration may ask all five, answered `not-shown` where the
  station or the output is not shown to it (D421); the MCP bridge offers all five (D432), not made while the station's
  active profile is private, nor, by D559, while the output plays a private profile's session. Taken as recommended,
  to be put to the owner. Reason: each is a key of the station, and A2 gave the volume and scenes the same answers.
- **D559**, **What the review of C2's pull request changed:** four findings, each taken as recommended, to be put to the
  owner. (1) A call's pause or going on waits for the output's answer as a press's does (`toggled` without a key): the
  same asked again succeeds and changes nothing, the other is refused with `conflict` and `waiting-for-output` until the
  output answers or `TOGGLE_ANSWER` (5 s) runs out; before, a going on right after a pause answered success and did
  nothing. (2) The station a call acts on is the only one on the output or, where a setup has several, the one whose
  press, scene or call started what plays; otherwise the call is refused (`several-stations`); the integration's guard
  asks that every station on the output be shown. The configuration gives an output one station at most, so only the
  core's own setups meet this. (3) Next or previous whose entry the source answers for later is not waited for, as the
  node does not hold its loop for a source: the call answers at once with `waiting: true` (the output `SkipAsked` of
  `playback.next` and `playback.previous`), and a refusal that comes later is a call's refusal in the node's log
  (`CallRefused`). (4) The MCP bridge has a rule of its own for the five, `OnPlayback`: not made while a station on the
  output listens as a profile no station offers, nor while the output plays the session of such a profile, read with
  `playback.now-playing` just before, the moment between accepted as for a press. Reason: each made a call act where the
  station's key would not, or answer what did not happen.
  The second review (2026-12-14) found four more, each taken as recommended, to be put to the owner: (5) the bridge's
  guard of the keys of playback withholds the command where `playback.now-playing` gives no answer, one still `pending`
  after it is asked again for a while, or a session without an owner; only an answer that nothing of Jukelet's plays, or
  a session of an offered profile, lets it through. (6) `waiting` of next and previous is whether this call waits for
  its entry (`Core::call_skip_awaited`), not whether the node waits for any entry of the output, as the queue going on
  by itself does. (7) What a call may play is checked against `core.hidden` also for an item not described yet, by the
  item without its type. (8) A call's wait for the output's answer is kept across a switch of the profile and a change
  of the keys, which end a press's wait; a change of the station's output ends it.
  The third review (2026-12-14) found seven more, each taken as recommended, to be put to the owner. (9) Pause, going
  on, next and previous act on the session the output plays, for its owner, who may no longer be the station's active
  profile: a token that may not act as the owner is refused them (`token-cannot-act`), as one that may not act as the
  active profile is; what someone else plays has no owner to check, and an integration keeps its rule that what plays
  is shown, which already looks at the session's owner. (10) With that check in the node, the bridge with a token whose
  question of what plays the node refuses (`permission`) asks the command and lets the node judge; without a token, and
  for any other answer, it withholds as (5) says. A token of `control` alone may act as no profile but its user's own
  private ones, so the node refuses it the keys of playback. (11) What someone else plays is not reported by
  `playback.now-playing` (`now` is none), so the bridge lets a key of playback through to it; no field was added, and a
  session of Jukelet's always has an owner. (12) A call's answer is taken from the events of its own step, not from
  those of the node's going on after it, which may be another call's. (13) `waiting` comes from the core's answer to the
  call (`CallWaits`), not from what the core waits for after the step; `Core::call_skip_awaited` is gone. (14) A call's
  next that waited goes on, once its entry is known, on the station the call acted on, while it still plays on the
  output; otherwise the call's refusal is told for the log. (15) A pause or a going on counts what any station on the
  output asked the output for and it has not answered, not only the station the call acts on.
  The fourth review (2026-12-14) found one more, taken as recommended, to be put to the owner. (16) What the output let
  go of while it held it paused goes on, with `playback.resume` or the key, for the session's owner, though nothing
  plays: its owner is a session's owner to every guard. The node refuses a token that may not act as it
  (`Core::left_owner`), an integration is not shown it, and `playback.now-playing` names it, while nothing of Jukelet's
  plays, in a new optional field `left-owner` (`private` for a caller that may not see it), which the bridge withholds
  a key of playback for as for a session that plays. The stream does not carry it. An additive change of the API.
  The fifth review (2026-12-14) found that (16) went too far for an integration, taken as recommended, to be put to
  the owner. (17) What the output let go of plays nothing and shows nothing, so it is not counted as what plays: an
  integration is shown the station, its surfaces and the output, and presses, runs scenes, plays and sets the volume
  there as before. Only `playback.resume`, which would bring that session back, is refused it (`not-shown`) while the
  owner may be private, and `left-owner` is not named to it then.
- **D560**, **Where the bridge's token comes from:** a file, named with `--token-file <file>`, that holds the secret
  alone, on a line. On Unix a file whose mode lets its group or others read or write it is refused, as SSH refuses a
  key, and so is a file of more than 4 KiB or one that holds anything but `jukelet-` and letters and digits, which also
  keeps a line end out of the request's header. Nothing said of a refused file quotes it, and the secret is shown
  nowhere (`Secret`'s `Debug` hides it). Taken as recommended, to be put to the owner. Reasons: an argument holding the
  secret would be seen by every account of the machine in the list of processes; an assistant's file of MCP servers,
  which also holds the environment it gives a server, is often kept in a project's repository, while a path names no
  secret; and a file of the owner alone is how the API's page already tells a program to keep a secret. The other
  option was an environment variable, `JUKELET_TOKEN`, which the files of MCP clients also take; it is left out so
  that there is one way. The secret goes in plain HTTP, so with a `--node` that is not a loopback address the program
  says on standard error when it starts that the secret crosses the network unencrypted, and serves on: MCP is meant
  for the local network (NF-SEC-8), and C3 serves it there (the review of C4, 2026-12-14).
- **D561**, **The bridge without a token:** the machine's local caller and the catalogue's lists, as C1 built them,
  as the owner decided on 2026-12-12 ("`jukelet mcp` without a token keeps the loopback caller"). Nothing is written to
  standard error about it; `docs/run/assistant.md` says what each way is to the node. Taken as recommended, to be put
  to the owner.
- **D562**, **How the bridge learns what a token may call:** the node says it. `session.status` answers a new field,
  `operations`: the names of the operations the caller may call, each that `permissions::permit` lets it call, given to
  every caller but one who has not signed in (who is told only that, and keeps its answer as before). It is a change
  of the API, additive and optional, and the one C4 makes; it changes `schemas/openapi.json` and `api-types.ts`, so it
  is serialised with C2. Taken as recommended, to be put to the owner. Reasons: the node alone knows the token's
  scopes, its user's role now and what a person confirms first, and the bridge holds only the secret. The other
  options were the token's scopes in `session.status`, from which the bridge would work the permissions out again with
  `jukelet-host`'s code and could drift from the node, and a query of its own, which would need its permission, its
  `BY_TOKEN`, a place in the catalogue and its documentation for the same answer.
- **D563**, **How far `operations` goes:** as far as an operation's permission says before the call is read, as
  `permit` decides, and of the operations about a profile only those the caller can call for some profile: one of
  `view-profile` for a caller that may view a profile, one of `control-profile` for one that may view or activate a
  profile (`permissions::callable`). One may still be refused for the profile, the station or the section of the
  configuration it names, in the node's words. Taken as recommended, to be put to the owner. Reasons: what a call
  names is the node's to judge when it reads the call; but a token without `read` would otherwise be offered
  `history_list` and refused it for every profile. Changed by the review of C4 (2026-12-14), which found that: before,
  `operations` went only as far as `permit`. A token without `read` is not offered `series_entries`, which answers a
  series' list without a profile.
- **D564**, **The catalogue with a token:** the most an assistant is offered. A tool is offered when its operation is
  on `OFFERED_QUERIES` or `OFFERED_COMMANDS` and the node says the token may call it; `REFUSED` keeps its reasons for
  every token. Taken as recommended, to be put to the owner. Reasons: each offered operation needs a rule for private
  profiles (D375 to D377 of `plan-0.5.md`) and C1's framing, which only the catalogue's operations have; what
  `REFUSED` names that a token could call (`config.change`, `config.overrides`, `station.switch-profile`, `audit.log`,
  `user.list`, `token.list`, the progress of series) waits for C5's confirmation and C6's proposals, or holds values
  and identity data that would go to a model; and C8 is the row that makes every operation a tool under its scope.
- **D565**, **A tool the token may not call:** not listed; a call of it is an error of the request, "Tool not offered:
  `<tool>`: the token this program calls the node with may not call it", and a resource of it is not found, as for a
  tool the catalogue refuses, without asking its operation. Taken as recommended, to be put to the owner. Reason: one
  answer for what is not offered, and a client that kept an older list learns at once.
- **D566**, **When the bridge asks what the token may call:** for each list and each call, one `session.status` more
  on the loopback. A list made with a token is not kept (`cacheScope` `private`, `ttlMs` 0), and no `listChanged`
  notice is sent. Taken as recommended, to be put to the owner. Reasons: a token is revoked, ends or loses what its
  user loses at any time, and a request to the node on the same machine costs little next to a model's turn.
- **D567**, **A token the node refuses, or no node:** a list is an error of the request (`-32603`) that says the node
  did not say what the token may call, with the node's words; a call is the tool's error with the node's refusal, as any
  refusal of C1 is; a resource's read is an error of the request. An answer of `session.status` without `operations`, as
  an older node gives, is such a case too, and says that the node did not say, not that the token may call nothing (the
  review of C4, 2026-12-14). The token is not checked when the program starts. Taken as recommended, to be put to the
  owner. Reasons: an assistant often starts before the node, and C1 already answers a node that does not answer request
  by request.
- **D568**, **The guards with a token:** those of the PIN screen and of private profiles stay, although the node hides
  from a token the profiles it may not view. Taken as recommended, to be put to the owner. Reasons: a token's user may
  view private profiles, an administrator every one; an assistant is not in the room; and a PIN that the caller enters
  itself confirms nothing (ADR 0023), whoever the caller is.
- **D569**, **The scope each tool needs, on the page of the tools:** a column worked out by the node's own
  `permissions::permit` for an administrator's token of each scope alone, `any` where every scope does. Taken as
  recommended, to be put to the owner. Reason: F-MCP-5 asks for scopes an administrator chooses, and a column made
  from the check cannot differ from it.
- **D570**, **Where the protocol lives:** in `jukelet-host`, as its module `mcp`, which the bridge carries on standard
  input and output and the node's HTTP server at `/mcp`; the bridge does not relay to `/mcp`. Taken as recommended, to
  be put to the owner. Reasons: ADR 0003 lets the CLI and `jukeletd` depend on `jukelet-host` and the host only on the
  portable crates, so the host is the crate both already use, and a crate of its own between them would need a new
  layer and so a new ADR (ADR 0003's table names `jukelet-mcp` as a binary, the bridge's earlier shape); a relay would
  need `/mcp` to take the local caller for the bridge without a token (D561), an MCP client in the CLI and a second
  hop for each request. `jukelet-mcp` stays unbuilt. The other option was the relay of D430.
- **D571**, **Who may call `/mcp`:** a token alone, on every request. A request without one, from the node's own
  machine (which the API takes for its local caller) or from a browser signed in with its cookie, is refused with 401,
  the API's error `token-needed` and `WWW-Authenticate: Bearer`, without a pointer to an authorisation server (ADR
  0023, Q-09: no OAuth); a secret that is no token's is refused by the guard as for the API, and counted. Taken as
  recommended, to be put to the owner. Reasons: the local caller is an administrator, and an assistant on the node's
  machine has `jukelet mcp`, whose lists then guide it (D561); a session's cookie would let a page that a person opens
  make requests in the person's name, while a page of another site cannot add a bearer header without the browser
  asking the node first, which the guard refuses for another `Origin`. Claude Code, read on code.claude.com on
  2026-12-14, reports a server that refuses a configured `Authorization` as failed and does not turn to OAuth.
- **D572**, **`Origin` and `Host`:** the guard of the API stands in front of `/mcp` unchanged: senders off the local
  network, requests with a forwarding header, a `Host` that is not a local name or address at the API's port, and an
  `Origin` that is not the node's own page are refused, the last two with 403, as MCP asks of an invalid `Origin`. A
  request without `Origin`, as a program sends, is taken. Taken as recommended, to be put to the owner. Reason: one
  check for the API, the WebUI and MCP, as ADR 0023 says the HTTP server makes it; it is the protection against DNS
  rebinding that MCP asks for (2026-07-28, "Security & Endpoint").
- **D573**, **Sessions and streams:** none. No `Mcp-Session-Id` is made or echoed, and one a client sends is ignored;
  `GET` and `DELETE` are answered 405 with `Allow: POST`; every request is answered with one `application/json`
  object, never `text/event-stream`. A client of 2025-11-25 or 2025-06-18 is served by the revision its
  `MCP-Protocol-Version` header names on each request after `initialize`, as those revisions require it to send.
  Taken as recommended, to be put to the owner. Reasons, read on modelcontextprotocol.io on 2026-12-14: 2026-07-28
  removed sessions and the stream of `GET`, and asks exactly this of traffic from older clients; 2025-11-25 makes a
  session a server's choice and lets it answer `GET` and `DELETE` with 405; the server sends nothing of its own accord
  until C7's subscriptions, which would bring a stream; and a node that keeps nothing between requests has no table of
  sessions to bound, expire or guess. **Changed by C7** (2026-12-14): `subscriptions/listen` is answered with an event
  stream (D616); there is still no session and no stream of `GET`.
- **D574**, **Headers and status codes:** a request of 2026-07-28 carries `MCP-Protocol-Version`, `Mcp-Method` and, for
  `tools/call`, `resources/read` and `prompts/get`, `Mcp-Name`, each once and equal to the body (`Mcp-Name` decoded
  where it is `=?base64?…?=`), or is refused with 400 and `HeaderMismatch` (`-32020`), as that revision requires. A
  later request of the earlier revisions without the header is taken for 2025-03-26, as they say, and refused with 400
  and `-32022` naming the revisions spoken, since D434 leaves 2025-03-26 out; a ping before `initialize` needs none, and
  `initialize` is taken whatever its header says and negotiates in its body, as over standard input (the review of C3,
  2026-12-14: a client that sends the header with `initialize` too, naming a revision not spoken here, could not
  connect). A malformed message, a batch and a revision not spoken are 400; a method not here is 404 with `-32601` for a
  request of 2026-07-28, which tells it from an endpoint that is not MCP; every other answer, a tool's error and an
  error of the request among them, is 200. A body that is not `application/json` is 415, and an `Accept` that leaves
  JSON out 406. Taken as recommended, to be put to the owner. Reason: what the revisions say, and the bridge's answers
  otherwise unchanged.
- **D575**, **The size of a message:** at most 1 MiB, as a line of the bridge; a longer body is not read further and is
  answered 413 with `-32600`. A notification and a client's response are taken with 202 and an empty body. Taken as
  recommended, to be put to the owner. Reason: the same bound for both transports; the largest message a client sends
  is a command's arguments, which the API bounds at 2 MiB itself.
- **D576**, **How the node asks itself:** in the process, on a blocking thread of the server, each operation through
  the API's own routes (`query`, `command` of `server.rs`) with the request's caller, so that the permission, the
  bound of a body, the answer and the count `token-used` of the audit trail are those of `/api/v1`. What the token may
  call is `session.status`'s `operations`, `permissions::callable` in the node, as for the bridge. A server is made for
  each request; the tools are made from the API's schemas once a process. Taken as recommended, to be put to the
  owner. Reasons: one path for every check; an HTTP request to itself would need the token's secret on loopback and a
  second connection for each call.
- **D577**, **Words that named the program:** the refusal of a tool a token may not call reads "the token the
  assistant is served with may not call it: its scopes, or its user's role, leave it out", in place of D565's "the
  token this program calls the node with", and the error of a list says "the assistant's token" for "this program's
  token". Taken as recommended, to be put to the owner. Reason: one server answers on both transports, and over HTTP
  "this program" is the node.
- **D578**, **The page of the tools:** generated by `jukelet-host`'s tests (`cargo test -p jukelet-host --lib
  page_of_the_tools`), as `CONTRIBUTING.md` now says, and it names both transports and that `/mcp` always needs a token.
  Taken as recommended, to be put to the owner. Reason: the catalogue it is made from moved with the protocol.
- **D579**, **Library, looked at again (D435):** still written by hand, no MCP crate. Taken as recommended, to be put
  to the owner. Reasons: Streamable HTTP here is one handler on the server's own router, with no stream and no session
  (D573); rmcp 3.13.0 (Apache-2.0, released 2026-12-09, read on crates.io on 2026-12-14) would bring its own transport
  and session manager beside the API's guard, and its dependencies to the CLI as well, since both use the host.
- **D580**, **What waits for a person:** a command that a token calls and that the node would refuse it as one a person
  confirms first (`confirmation-needed`): each operation whose `BY_TOKEN` is `Confirmed` (ADR 0023's privileged list:
  `token.make`, `token.revoke`, `user.remove`, `user.set-role`, `account.sign-out`, `counters.reset`, `history.delete`,
  `station.start-mode`, `station.stop-mode`, `plugin.restart`, `node.clear-state-replaced`, `config.revert`,
  `config.restore`, `config.history-delete`), and the checks of what a call reaches: a press or a scene that would start
  or end a mode (the owner's decision), a scene that would send a request no key sends, an edit of a section a person
  confirms first, and the undo of such a step. The command is kept and answered `202` `confirmation-pending` in place of
  the refusal, once it is read as the command reads it: a body it cannot read is answered `malformed` at once and
  nothing is kept, so that no person is shown, and no limit counts, a call that would only fail when approved (the sixth
  review of C5, 2026-12-14); a query a person confirms first (`config.history`) stays refused, as nothing is kept for a
  query. The property is the operation's `BY_TOKEN`, so C6's commands opt in by declaring it, as D550's proposal for C5
  lists. C2's `playback.play`, `.pause`, `.resume`, `.next` and `.previous` are ordinary commands of control
  (`Allowed`): none starts or ends a mode or sends a request by itself, so none waits. Taken as recommended, to be put
  to the owner. Reasons: one place decides, the same `permit` and the same checks that refused before; nothing that was
  refused becomes allowed without a person.
- **D581**, **What a token never makes:** a new `ByToken::Never`, refused with `person-needed` and never kept:
  `user.create` and `user.set-password`, whose body holds a password, `account.sign-in.begin`, `.finish` and
  `.complete`, which a person makes at the service, and `confirmation.approve` and `confirmation.deny`. A
  `config.change` that sets what `config.get` withholds as granting access (a password, token or key in a plugin's
  settings, a header of a request, an address with a password in it), by the same rules, is refused to a token as
  `person-needed` and never kept, since a kept call is shown as sent in the WebUI and to whoever lists what waits (the
  fifth review of C5, 2026-12-14). A token asks for another token only with the scope `administration`, else it is
  refused at once (S-24: "a token with the default scopes is refused outright"); the token it asks for gives no more
  than it does itself and ends no later, which the node checks when the approved call is made (`token-gives-more`); a
  longer one is refused, not cut to the asking token's end, so that what is made is what the person was shown (the
  second review of C5, 2026-12-14). One asked for without `days` ends after the default 90 days or when the asking token
  ends, whichever is sooner, so that an assistant that names no days is not refused for a token that would outlive it by
  a moment; explicit `days` that would outlive it are still refused (2026-12-14, after the fifth review of C5; taken as
  recommended, to be put to the owner). The WebUI shows the new token's scopes in words, its profiles and the day it
  ends (`token-ends` of the confirmation, as the node worked it out when the call was kept). Taken as recommended, to be
  put to the owner. Reasons: a kept body with a password would be shown in the WebUI and kept in memory; a token that
  could have a person grant it a token of more scopes would grant itself rights through a person who approves in a
  hurry.
- **D582**, **Where a call waits:** in the node's memory only, not across a restart, which drops what waits. 15 minutes
  to wait, an answered call kept an hour, 64 kept at most, 8 waiting of a token at most (`too-many-pending`), a body of
  64 KiB at most (`too-large-to-keep`), 16 waiting of all tokens of one user at most (`too-many-pending`), so that one
  user's tokens cannot fill the table and keep every other user's calls from waiting (the third review of C5,
  2026-12-14); none of it configurable. Only a call that is over (done, failed, denied, expired) gives way to a new one
  when the table is full; one that waits or is being made does not, and one being made is not forgotten however long it
  takes (the review of C5, 2026-12-14). What a made or failed call came to does not give way either before the token
  that asked listed it, within the hour it is kept: other users' calls could otherwise drop a new token's secret before
  its token read it; a table full of what does not give way takes no more calls (`too-many-pending`) (the sixth review
  of C5, 2026-12-14). Identifiers are 64 random bits in hexadecimal. What expired is swept every five seconds and
  whenever the list is read or a call is kept, approved or denied, and audited with the end of its time (D586). Taken as
  recommended, to be put to the owner; S-24's "the configured time" is left open. Reasons: a call kept across a restart
  would be made against a household that may have changed meanwhile, and a token's caller is worked out again at
  approval anyway; bounds keep a token from filling the node's memory.
- **D583**, **Who answers:** a person signed in to the WebUI's session, never a token (not even another of the same
  user), never a program of the node's own machine without a session, never over MCP. The person sees the call: its
  token's user, or one who may administer the node; to anyone else it is not there (`no-such-confirmation`). To approve,
  the person must be permitted the operation itself by `permit`; denying needs no more. No PIN or password typed in a
  conversation confirms anything. Taken as recommended, to be put to the owner. Reasons: F-MCP-7 asks for a
  confirmation outside the conversation; a person approves only what the person could do.
- **D584**, **How an approved call is made:** once, with the body as it was sent, as the token now (found again by its
  hash), within what the person who approves may do (`Caller::confirmed_by`), so that the checks a person confirms first
  are passed and every other check holds. A token revoked or expired meanwhile, or one that may no longer call it, makes
  the call fail, and the confirmation says why (`failed` with the error). The approval is audited before the call is
  made; an approval the trail cannot record is refused and the call waits on. A call an assistant's MCP server sent (the
  header `jukelet-via: mcp`, which both transports send) is held to MCP's guard of private profiles again when it is
  approved: where its station listens as a private profile by then, it is not made, and fails with `private-profile`,
  which the person and the token see (the review of C5, 2026-12-14). Once approved, the call is made in a task of its
  own that the person's request does not cancel, so a page closed midway leaves no call approved for ever. A press is
  kept with what its key reached when it was held (where the surface is, the key's cell, its placement or slot as the
  screen sets it up, and what the press and its rules reach; not its words as drawn, which a widget's key changes with
  what plays or the active profile while it does the same: the sixth review of C5, 2026-12-14); the approved press is
  made only while the key reaches the same, and fails as `changed` otherwise (named `press-changed` until the fourth
  review). The same holds for every call whose effect hangs on what can change while it waits (the fourth review of C5,
  2026-12-14): a scene (its steps, what they and the scenes they run reach, and the requests among it as written), a
  start of a mode (the mode and the rules), an end of one (the active mode and the rules) and an undo (the step it takes
  back); each is kept with what it would do and made only while it would do the same, else `changed`, which the person
  and the token see. The other operations of D580 act on what their arguments name whole. A deletion of a history is
  made whole by its approval, part after part, and answers what all parts deleted: no part waits for the person again;
  the other option, letting a token's further parts of the same profile and period through for a while, was not taken,
  as it would let a token's calls through that no person saw (the second review of C5, 2026-12-14). Taken as
  recommended, to be put to the owner.
- **D585**, **What the caller is told:** `202` with the kind `confirmation-pending`, a message that says a person
  confirms it in the WebUI within 15 minutes, and the identifier as the `reason`. `confirmation.list` (with `id` for
  one) says what became of it: `pending`, `approved`, `done`, `failed`, `denied`, `expired`; the call's own answer (as a
  new token's secret) is given to the token that asked alone, never to the person. The token that asked is known by the
  hash of its secret, not by its name: a token made later under a revoked one's name sees none of its calls (the
  review of C5, 2026-12-14). No event is sent on the stream. Taken as
  recommended, to be put to the owner. Reasons: the API's error shape carries the identifier without a new kind of
  answer; a stream event waits for C7.
- **D586**, **The audit trail:** four entries, `confirmation-asked` by the token, `confirmation-approved` and
  `confirmation-denied` by the person, `confirmation-expired` by the node, each with the identifier and the operation
  and without the arguments; an expiry is written within five seconds of the end of the call's time, by a sweep of the
  server, and the confirmation's `decided` is that end, however late it is seen; the calls that still wait as the server
  stops are written as expired then, and only a node that did not stop as it should (its power cut) leaves a call asked
  for without an end. Chosen over writing them at the next start, which would need what waits kept across a restart
  (D582) (the fifth review of C5, 2026-12-14); the call made is traced as any command of the token. Taken as
  recommended, to be put to the owner. Reason: the arguments may name what the trail does not keep elsewhere.
- **D587**, **What MCP offers:** `station.start-mode`, `station.stop-mode` and `counters.reset` leave `REFUSED` for
  `OFFERED_COMMANDS`, and `confirmation.list` joins the queries, each with a rule for private profiles; they are offered
  only with a token, since `jukelet mcp` without one is the local caller, for whom nothing waits. `confirmation.approve`
  and `.deny` are refused with a reason. `confirmation_list` gives what a call answered as the call's own tool would
  give it, by that tool's rule for private profiles, and withholds it where that rule would or where the operation is no
  tool (as `token.make`'s secret); an error names no private profile (the review of C5, 2026-12-14). What a listed call
  was sent reads `private` for a profile no station offers, and is not given where the operation is no tool; the list
  holds the token's own calls alone, so it names no other user or token. `jukelet mcp` without a token offers no
  `confirmation_list`, as nothing of its own waits and its caller, the machine's administrator, would see every token's
  calls (the third review of C5, 2026-12-14). A call that waits is no tool error (`isError` false): its text says
  plainly that nothing changed, that a person approves it in the WebUI on **To confirm** within 15 minutes, that no PIN
  or password in the conversation confirms it, and to call `confirmation_list` with the identifier. `session.status`'s
  `operations` (D562) now lists a command a token may call once a person confirms it, so the bridge offers it. Taken as
  recommended, to be put to the owner. Reasons: S-24 and F-MCP-7 ask for the pending answer; a tool error would have an
  assistant retry.
- **D588**, **Annotations and marks:** each offered command declares its effect in the catalogue's `EFFECTS`;
  `destructiveHint` is true only for `counters.reset`, which lifts a limit and cannot be undone, and false for the rest,
  which a key can do again or undo; `idempotentHint` true for `playback.stop`, `favourite.set`, `playback.set-volume`,
  `playback.pause`, `playback.resume`, `station.start-mode`, `station.stop-mode` and `counters.reset`, and false for
  `playback.play`, `playback.next` and `playback.previous` (C2's commands, given their effects on the rebase onto it);
  `openWorldHint` false; a query is `readOnlyHint` alone. A destructive command's description says "Destructive: what it
  changes cannot be undone.", and one a person confirms first says so and how to learn the outcome; the page of the
  tools has a column of marks. Checked against MCP's schema of 2026-07-28 (`ToolAnnotations`, read on GitHub on
  2026-12-14): `destructiveHint` defaults to true and means "may perform destructive updates" only where `readOnlyHint`
  is false, so it is given for every command. Taken as recommended, to be put to the owner.
- **D589**, **The WebUI and the page:** a view **To confirm** for every signed-in person (not for the machine's local
  caller, who cannot answer), listing what waits in the household's words (a deletion with its period, a new token with
  what it may do, as which profiles and for how many days, whose token a revocation ends, which plugin of which station
  a restart makes anew, the gesture of a press, and which change of the settings is taken back), with exactly what was
  sent under it, **Approve** and **Deny**, and what was answered lately; it reads the list again every 5 seconds.
  `docs/use/confirm.md` says how, in plain words. Taken as recommended, to be put to the owner. Reason: the smallest
  screen that S-24 needs; a notice on a station (S-24: "on a station if configured") is not built.
- **D610**, **The configuration to an assistant:** `config.get` is offered: the tool `config_get`, the resource
  `jukelet://queries/config.get` and the template `{?section}`, under a rule of its own for private profiles
  (`Rule::Configuration`). The node gives the caller what it may edit, without what grants access and with `private` for
  a profile the caller may not be told of (`config::withheld`); the rule then removes from the section `profiles`, from
  `origins` and from `withheld` every profile no station offers, and runs the node's own withholding again with the
  profiles offered as those that may be named, so that a rule, a station or a collection that names any other reads
  `private`, in a read of one section too. **Changed by the review** (2026-12-14): the rule first took the keys to hide
  from the answer's own section `profiles`, so a read of the rules or the stations alone named a profile no station
  offers as written; it now takes the profiles offered, which do not depend on the section read. `config.overrides` and
  `config.history` stay refused, as their values are as written. Taken as recommended, to be put to the owner. Reasons:
  one answer of the API, filtered as the API filters it (D437), and the same rule as every other answer for what the
  assistant is not told (D568): a token's user, or the machine's local caller, may see private profiles that an
  assistant is not told of. Consequences: a token is shown the screens alone, as the node lets a token change only those
  without a person's confirmation; the answer names the files the values are written in, by their paths on the node's
  machine, as the API does; an answer over 100 kB, most of it `origins`, is cut, with the note that names `section`; how
  large a real household's answer is was not measured.
  **Changed by the third review** (2026-12-14): the rule wrote `private` for every text not offered under a member
  that names a profile, words in place of a key too: a rule's `play` for `active` or `household`, a smart collection's
  `favourites-of: profile`; a text now reads `private` only where it is a profile's key in the configuration (the
  whole one, also for a read of one section) and is not offered, as a `$…` parameter of a template is left as written.
  And an entry that belongs to a profile not offered alone still named it by its key and items, as a rule
  `dad-bedtime` scoped to it or a screen `dad-audiobooks` that only it has as `home` or among `screens` (a profile
  without `screens` has every screen), and so did a document `dad.yaml` in `origins`. Such an entry is now left out
  whole, keys and contents, and `withheld` lists its section alone (`["rules"]`), judged by the whole configuration
  also for a read of one section; its origins are left out; an origin whose document's path has an untold profile's
  key in it, or whose value is withheld, reads `[withheld]` in place of the document, without line and column. The
  node's own `config.get` had the same gap for a caller hidden from a profile, and leaves such entries out and such
  documents unnamed too; there a withheld value's document stays named, as a person edits it there. **What still names
  someone:** a key or a document the household chose that names a person otherwise, on an entry other profiles share,
  as a rule `switch-to-dad` that any profile runs: it is that entry's name, and leaving it out would hide what others
  use. With a token the profiles are not known to the rule (a token is shown the screens alone), so no screen is
  judged a profile's own and every text not offered under a member that names a profile reads `private`.
  **Changed by the fourth review** (2026-12-14): with a token the bridge is shown the screens alone, so it saw no
  profiles and showed a screen that only a profile no station offers has, with its items; without a token, a failed
  read of the whole configuration let one section be judged the same way. The node now judges it: `config.get` asked
  for an assistant (`jukelet-via: mcp`, as both transports send it) counts a profile no station offers as one the
  caller may not be told of (`Node::config_get_as`), so its own entries are left out and a value that names it reads
  `private`, for a token too; a section is not given where the whole configuration cannot be read. A document is now
  taken to name a profile only where the profile's key is words of its path, between `/`, `.`, `-` and `_`, in any
  case: a key `ana` left out `/home/jana/…`, and with it nearly every document. The plain API asked without that
  header shows a profile no station offers as before, as it is not private.
  **Changed by the fifth review** (2026-12-14): a word of a document's path is now a run of letters and digits, in any
  case, and every other character lies between two, so `Dad screens.yaml`, `dad's.yaml`, `dad+mum.yaml` and `Ola
  (private).yaml` are taken to name the profile too; a key's words are split the same way. `jukelet mcp` sent
  `jukelet-via: mcp` with its commands alone, so with a token its `config.get` was answered as any program's and showed
  a screen only a profile no station offers has; its queries and the stream it follows now say it too. And a rule scoped
  to `private` was taken for a hidden profile's in the household's own documents, so it vanished even for an
  administrator; validation already refuses a profile keyed `private` (the word is the mask's), but `config.get` reads
  documents not valid yet as a person wrote them. The household's documents are now judged by the untold profiles alone,
  and only an answer the node masked already takes `private` for one (`withheld::masked`). Reserving the word in
  validation, which the review offered, was there already, so nothing changes in the configuration's rules.
  **Changed by the sixth review** (2026-12-14): a screen that a key of an untold profile's own screen opened, as
  `dad-audiobooks` opening `dad-crime-novels`, was no profile's and was shown with its items, and a shared screen's key
  named it. An untold profile now has, however deep, the screens its own screens open; a told profile has only the
  screens it sees, its home and its `screens` or every screen where it lists none, as the core hides a key that opens a
  screen the profile does not see. A screen is the untold profiles' own where one of them has it and no told profile
  does; a key shown that opens it reads `private` and its path is listed in `withheld`. And `config.change` let a caller
  set or drop at the path of an entry left out for it, or within one, overwriting or deleting what it could not see;
  this was first refused by a check of the edits' paths, which the seventh review replaced.
  **Changed by the seventh review** (2026-12-14): the check of the paths missed a section set or dropped as a whole
  (`["rules"]`, `[]`), `config.undo`, and a screen saved as it was shown, whose `private` in place of a hidden screen's
  key was written over it. One rule replaces the checks of paths: **no edit made for a caller changes anything withheld
  from that caller.** The editor asks it of every step made for a caller before it writes it (`Editor::change` and
  `Editor::take_back`, which `config.change`, `config.undo`, `config.revert` and `config.restore` all reach, while the
  node traces the caller's step), with the profiles the caller may not be told of (`Node::withholding`, as `config.get`
  judges them): what is withheld of the documents before and after the step, the entries left out, the values that read
  `private` and the keys that open a screen left out, must have the same values, written in the same document of the
  same layer (`withheld::Withholding::keeps`). A step that changes any is refused as at a key in use (`conflict`, reason
  `taken`, "this key is in use; choose another"), the same for a rule, a screen and a value in something shared. A
  `private` a change writes where the caller is shown `private` for a profile's key is put back to that key first
  (`Withholding::unmasked`), so saving a screen as it was shown changes what the caller changed and nothing hidden. C6's
  commands get the rule without a check of their own, as they edit the documents through the same steps. What grants
  access is not judged so: it is withheld of every caller, and one that may edit it sets it anew. Consequences: a caller
  may not drop a shared rule or screen that names a profile it is not told of, or a section that holds what is such a
  profile's, and may not make an entry such a profile's own. Taken as recommended, to be put to the owner. Trade-off:
  the refusal tells the caller that something it is not shown is there, which an unrefused edit would not; that is less
  than letting it overwrite or delete that unseen.
  **Changed by the eighth review** (2026-12-14): a document's name was matched against every word of its absolute path,
  so a hidden profile keyed `home`, `etc`, `jukelet` or `yaml` withheld nearly every origin, and so told that the key
  exists. A document's name is now its path within the folder of the household's documents, without the extension
  (`withheld::withhold_documents` with the folder, which the node learns from `Configuration::folder`); of a document
  outside it, as a pack's, its file stem; the folders above are never read. The MCP bridge does not know the folder and
  judges file stems; the node judged the paths within the folder already, asked for an assistant. Taken as recommended,
  to be put to the owner.
  **Changed by the ninth review** (2026-12-14): a value shown as `private` within a list, as the profile the first step
  of a rule's `then` plays for (the household's own profile may be private and named there), was withheld by the list's
  path, as `config.get` lists it, so every step made for the caller had to keep the whole list. What is withheld is now
  judged where it is: an entry left out, a value outside a list, and an element of a list that holds such a value, which
  is known by what it is, as a multiset of the list's such elements. The caller may add, change, move and take away the
  other elements; an element written back as it was shown is put back to what it stands for wherever it now stands. A
  step that would change or take away such a value or element is refused with the reason `withheld`, "this value holds
  something you are not shown; it cannot be changed or removed here", which says what is so; `taken` stays for an entry
  left out. Taken as recommended, to be put to the owner.
  **Changed by the tenth review** (2026-12-14): the rule kept what is withheld from a caller as it was, but not
  withheld: dropping `profiles.family.screens`, so that the family has every screen, or adding `dad-audiobooks` to a
  told profile's `screens`, made that screen no hidden profile's own, and the caller was shown it. The rule now also
  asks that everything withheld before a step, each entry left out and each value that reads `private`, is withheld
  after it, judged with the same profiles on the documents the step leaves; a step that would show it is refused as
  `withheld`. A change of a told profile's screens that shows nothing hidden is made. Taken as recommended, to be put to
  the owner.
  **Changed by the eleventh review** (2026-12-14): a step that left a profile the caller is told of without a list of
  its screens, added so or with its list dropped, while a screen was withheld from the caller, was refused as
  `withheld`, which said nothing of what to do. It is still refused, as a profile without the list sees every screen,
  now as `screens-needed`: "give this profile a list of its screens: without one it would see every screen, also screens
  you are not shown"; it tells no more than the refusal did, that something withheld is there. A document outside the
  folder of the household's documents, or one whose folder is not known, was judged by its file name alone, and the
  bridge never knows the folder, so against a node that does not judge documents for `jukelet-via`
  `.../profiles/dad/home.yaml` was named in full. Such a document is now judged by its whole path, in the node and in
  the bridge, and is withheld more often than it need be, as which folders are the machine's is not known; within the
  known folder its path within it is judged as before. Taken as recommended, to be put to the owner.
  **Decided by the owner on 2026-12-14:** entries of a hidden profile stay listed under their keys, with its name read
  `private`; a key the household chose that names someone shows (known limitation). The twelfth review found that a
  caller could hide a screen it sees by taking it out of a told profile's list, which showed that a hidden profile lists
  it: leaving out a hidden profile's entries whole made what is withheld depend on every profile's screens. So nothing
  is left out whole any more: a rule written for a hidden profile and a screen only such profiles have are listed, with
  the profile's key read `private` where a value names it. Gone with it: the screens a hidden profile's own screens
  open, the `private` in place of a key that opens such a screen, the refusals `taken` and `screens-needed`, and the
  check that what was withheld before a step stays withheld after it. Kept: a value read `private`, and the element of a
  list that holds one, is not changed by an edit made for the caller (`withheld`), with what is written back as shown
  put back first; a document named after such a profile reads `[withheld]`, judged within the folder of the household's
  documents where the node knows it, and the node says so in `judged-for-assistant`, so that the bridge judges whole
  paths only where the node did not.
  **Changed by the thirteenth review** (2026-12-14): every step made for a caller merged the documents to judge what is
  withheld from it, so a change, an undo, a revert or a restore failed as `unreadable-configuration` wherever a document
  could not be read, also for an administrator taking back a person's edit that broke one. A caller that may see every
  profile has nothing withheld, and its steps no longer merge the documents for this; for any other caller such
  documents refuse the step on purpose, as `unreadable-configuration`, with words that say why and not what the
  documents say. A caller that wrote the key of a hidden profile was refused as `withheld`, and one that wrote a key no
  profile has by validation, which told which hidden profiles there are. A value a step writes anew that names a hidden
  profile is now judged with a key that is nowhere in the documents in its place, and the caller's key is put back into
  the refusal: the same kind, reason, words, document, line and path. Validation's words name the document a value is
  written in, also one named after a hidden profile; they did so before, for both answers alike. Taken as recommended,
  to be put to the owner.
  **Changed by the fourteenth review** (2026-12-15): where the configuration takes any key as a profile's, as a
  plugin's setting `profile` (which only an administrator, or a token its person confirms, may write), the hidden key
  in its place made a valid configuration and was refused `withheld`, while a key no profile has was written. Every
  key written anew where a profile is named that names no profile told to the caller is judged so now, a key no
  profile has too: where validation takes it, both are refused `withheld`. A caller from whom nothing is withheld
  writes any key there, so the answer still tells that some profile is hidden, not which.
  **Changed by the review of the map keys** (2026-12-15): a hidden profile's key was masked where it is a value, but not
  where it is the key of a map keyed by profiles, so `config.get` showed `behaviours: { profiles: { dad: … } }` on a
  screen or a tile and told that `dad` is there. Such maps are those of the behaviours' rungs by profile:
  `behaviours.profiles` of a screen, a placement and a collection, and `items.<item>.profiles`
  (`withheld::keyed_by_profiles`, which C6's `profiles_on_path` now asks too); the section `profiles` stays left out as
  before, and no other map of the configuration is keyed by a profile (an output's `accounts` is keyed by source). Under
  the owner's model of 2026-12-14 the entry stays listed, and its key reads `private`; several in one map read
  `private`, `private-2`, `private-3` and on, in the map's order, never a key the map has already, and a `$…` parameter
  is kept, and no profile is keyed `private` or `private-` with a number (the core refuses it, and the schema's
  `propertyNames`), so a key that reads so is a stand-in. `withheld` lists the entry by the key shown, and the origins
  within it are said by that path (`withheld::rename_origins`), in the node and in the MCP bridge. The rule that no step
  for a caller changes what is withheld covers such an entry by its key as written: a map, or an edit's path, written
  back with the key shown is put back to the key it stands for (`Withholding::unmasked`), and a step that changes, drops
  or adds such an entry is refused `withheld`; a new entry under a hidden profile's key, or a key no profile has, is
  judged with a key nowhere in the documents in its place, as a value is, with each such key within it swapped too, a
  list's as much as a value's, so both are refused `invalid-configuration` word for word. The patch of a command is
  withheld also where an edit writes at, above or within such a map that holds a hidden profile's entry, before or after
  the step, and where a line it makes or takes away is one such an entry is written on, from its key's line to its
  value's last, as the documents' reader finds them before and after the step (`config::entry_lines`), as a line in flow
  style that holds the entry beside a tile, an item or a screen the step changes; it is judged by paths and by where
  entries are written, never by the patch's words, so that a label that is a hidden profile's key is answered as any
  other, and a tile in block style beside one is given its patch. MCP's `Rule::Configuration` masks the keys of a
  profile no station offers the same way, and the arguments of a confirmation read `private` for such a key where the
  configuration keys a map by profiles, followed from an edit's `path` beside its `value`, and in an edit's path through
  one; another map `profiles`, as a screen so keyed, is shown as written. Both `config.get` and the editor number the
  stand-ins from the layers merged as written (`Withholding::show`), with the hidden profiles of one function
  (`Node::hidden_as`), an assistant's (`jukelet-via: mcp`) carried to `config.change`, undo, revert and restore over the
  API as to `config.get`; a step's paths are kept as written, not as shown; no lower layer holds such an entry, as a
  pack names no household's profile. **Known limitation**, as for a value: an edit through the hidden key itself,
  guessed, of an entry that is there is refused `withheld`, while one of a key no profile has is refused by validation,
  as writing a value back unchanged is made while another is refused; the caller learns that the entry it is shown as
  `private` is that profile's, not which profiles are hidden. Taken as recommended, to be put to the owner.
- **D611**, **The schema:** nothing added: `config.schema` has been a resource and a template since D487. The schemas of
  a layer and of a pack wait for D608. Taken as recommended, to be put to the owner. Reason: the row's "schema" is met.
- **D612**, **The profiles:** the resource `jukelet://queries/config.get?section=profiles`, a part of `config.get`'s
  answer named in the catalogue (`NAMED_RESOURCES`), listed only without a token. With a token the node refuses the
  section, as it shows a token only the screens, and a token's assistant reads the profiles a station offers with
  `station.profile`. No resource of a shape of its own, as a list made of `node.overview` and each station's
  `station.profile`. Taken as recommended, to be put to the owner. Reasons: D437 makes resources of the API's queries; a
  resource that every token is refused would only mislead; the profiles a token may read are already there by station.
  When C5's confirmation lets a token read more, the listing follows the node.
- **D613**, **Statistics:** not built. On `main` no query answers F-STAT-3's statistics (listening time, the items,
  artists and series most played, times of day): the interaction records (ADR 0017) are folded into totals that only the
  node reads. What an assistant reads of them today is `rules.explain`, offered already, which gives a profile's
  counters of its limits. A query of the statistics is a change of the API's generated files, which one pull request
  changes at a time while #287 and #290 change them, and needs its permission, its `BY_TOKEN`, its rule for private
  profiles and its documentation; it is left to a row of its own, which the WebUI's dashboard (F-STAT-4) needs as much.
  Taken as recommended, to be put to the owner. Reason: the resource follows the query, as D437 makes them.
  **Overtaken** (2026-12-14): H7 brought `statistics.listening` and `statistics.top` to `main` and offers them to an
  assistant under the rule of a query about a profile, so they are tools and resource templates
  (`jukelet://queries/statistics.listening{?from,profile,to}`, `statistics.top{?by,from,limit,profile,to}`); C7 adds
  nothing to them.
- **D614**, **What is watched:** what an output plays, the resource
  `jukelet://queries/playback.now-playing?output=<output>` with that field alone, from the node's `PlaybackChanged`. A
  notice is `notifications/resources/updated` with the address the client gave, and nothing else: whose session it is,
  what plays and its state are read with the resource, under every guard of a read (`Rule::Owner`). A notice is sent
  only where such a read, made when the node says the output's playback changed, shows other than the read the client
  was last told against, or began to watch with. **Changed by the review** (2026-12-14): each change of the playback was
  told, and `jukelet mcp` compared the node's whole playback, so a client could count and time the items of a private
  profile's session whose read shows only its state; now of that session only a start, a pause, a going on or a stop is
  told. Taken as recommended, to be put to the owner. Reasons: the row asks for what plays; a notice that named nothing
  cannot name a private profile, and one about a private profile's session tells no more than a read, which says that
  something plays for `private`. Other topics of the stream (a surface's screen, a station's profile and mode) could
  follow the same way, and are left out until an assistant needs them.
  **Changed by the fourth review** (2026-12-14): a read names whose session it is only where a station offers that
  profile, so it changes with the profiles the stations offer while the playback does not; each change of a station's
  profiles (`ProfileChanged`, which the node sends when the active profile or the configuration it applies changes them)
  now reads every output watched again, on both transports. The stream has no event of the configuration as such, and
  needs none: what a read names depends on the stations' profiles alone, as a profile a user owns is named only where a
  station offers it.
- **D615**, **Subscriptions by revision:** 2025-11-25 and 2025-06-18: `resources/subscribe` and `resources/unsubscribe`,
  `subscribe: true` in the capabilities, on standard input and output only. 2026-07-28: `subscriptions/listen` with
  `resourceSubscriptions`; the acknowledgement names the resources taken, and leaves out those refused and every other
  kind of notice (`toolsListChanged`, `resourcesListChanged`, `promptsListChanged`), as that revision says a server does
  with what it does not honour; `notifications/cancelled` with the listen's id ends it, on standard input; a listen of
  the same id replaces the earlier. At most 64 resources by `resources/subscribe` and 64 by one listen. Read on
  modelcontextprotocol.io on 2026-12-14 (resources, subscriptions and Streamable HTTP of 2026-07-28; resources of
  2025-11-25). Taken as recommended, to be put to the owner. Reason: each revision as it says it, within D434.
- **D616**, **Over HTTP:** a listen is answered with `text/event-stream`: the acknowledgement, a notice for each change
  of an output it watches, taken from the node's changes as the API's stream takes them, an SSE comment every 25 s,
  `X-Accel-Buffering: no`; closing it cancels the listen; the node ends it with the listen's answer, as MCP's graceful
  closure, when its token ends, is revoked or makes another caller, checked as the API's stream checks it, and when the
  node stops; the node's changes are followed from before the listen's first reads, so a change between them and the
  stream is not lost (changed by the review, 2026-12-14, from after them); where the node's changes fell behind, every
  output watched is told. A listen whose `Accept` leaves out `text/event-stream` is refused with 406. The revisions with
  `initialize` are not offered `subscribe` over HTTP, as their notices went to the stream of `GET`, which stays 405.
  This changes D573, which answered every request with one JSON object. Taken as recommended, to be put to the owner.
  Reasons: 2026-07-28 delivers notices on the listen's own stream, so no session and no stream of `GET` is needed; the
  stream is the caller's as the API's WebSocket is, with the same end.
  **Changed by the sixth review** (2026-12-14): a token could keep any number of listens open, each a stream the node
  holds and a guarded read on each change of playback. A token now keeps at most four open at once
  (`subscriptions::LISTENS_AT_MOST`), counted by the hash of its secret and given back when a stream ends; one more is
  answered with a JSON-RPC error (`-32001`, data `{ "reason": "too-many-listens", "at-most": 4 }`) before anything is
  read for it. Reads are not coalesced across streams: the limit bounds them to four for each change and token, and
  sharing a read between the streams of one caller would need a cache that the tasks share. Taken as recommended, to be
  put to the owner.
  **Changed by the twelfth review** (2026-12-14): a listen whose resources were all refused or unknown was acknowledged
  with none and held its stream and one of its token's four places. It is now answered at once as complete (`resultType:
  complete`), without a stream, and its place is given back. A watch the node refused, for a permission the caller lacks
  too, was answered with `-32603`; any refusal the node gave is now `-32602` with the node's words, and only a node that
  did not answer is `-32603`.
- **D617**, **Over standard input and output:** `jukelet mcp` follows the node's WebSocket `/api/v1/stream`, as the same
  caller as its requests (the token, or the local caller), subscribed to the outputs watched, only while something is;
  one that breaks is opened again two seconds later. The state the stream gives when subscribed, at first and after a
  reconnect, is read like a change, against the read the client began with, so a change before the stream was open, or
  while it was broken, is told late rather than lost (changed by the review, 2026-12-14: the stream's first state was
  taken as the first state, which lost a change made before it). A request is answered while standard output is held,
  and notices are written while it is held, so that a listen's notices never come before its acknowledgement.
  `tungstenite` 0.29 becomes a dependency of the command line; it was in the build already through axum. Taken as
  recommended, to be put to the owner. Reasons: the stream is the API's, with its own checks; a poll of
  `playback.now-playing` would cost a request a second for each output.
  **Changed by the fourth review** (2026-12-14): it follows the topic of each station too, as `node.overview` lists them
  when the stream is opened or what is watched changes, and reads every output watched again on a change of a station's
  profiles (D614); a station added later was followed only from the next reconnect or change of what is watched, which
  the ninth review changed (below).
  **Changed by the fifth review** (2026-12-14): every request it makes for the assistant, its queries and the stream as
  well as its commands, says so in `jukelet-via: mcp`, so that the node answers it as it answers an assistant over HTTP
  (D610).
  **Changed by the sixth review** (2026-12-14): a client holds at most four listens at once too, refused as over HTTP; a
  listen of an id that is open replaces it and is not counted again.
  **Changed by the ninth review** (2026-12-14): a station added after the stream was opened was not followed, so when
  it, the last to offer the owner of a session, stopped offering that profile, the assistant was not told. The stations
  are now read again after each change of a station's profiles (the change of the configuration that adds a station may
  change another's) and every 45 s while something is watched, as no event of a station followed says that another was
  added; the stream is subscribed to again when they changed, and the state it gives of a new station is read like a
  change. Over HTTP a listen follows every change of the node, of every station, so it had no such gap.
  **Changed by the eleventh review** (2026-12-14): a station removed, the last to offer the owner of a session, changed
  no other station's profiles, so the node sent no change of a station's profiles and neither transport read the outputs
  watched again; the session went on being named. The node now tells every remaining station's profiles again when a
  station goes, as which profiles the household offers may have changed with it, so a listen over HTTP and `jukelet mcp`
  read again as on any change of a station's profiles (D614). No event for every change of the configuration was added:
  the API's stream has none, and one would need a topic of its own and a change to every client of the stream; a
  periodic read of every output watched was not needed either.
  **Changed by the twelfth review** (2026-12-14): a read of the stations that failed was taken as no station, so the
  stream was subscribed to again without them until the next read, up to 45 s later. A read that fails now keeps the
  stations followed, and is tried again two seconds later.
- **D618**, **Changed lists:** not built: no `listChanged`, in the capabilities or as a kind of notice of a listen. With
  a token the lists are asked anew for each request and not kept (D566), so a client that asks again learns what
  changed. Taken as recommended, to be put to the owner. Reason: telling it would take a poll of `session.status` while
  something listens, for a change that is rare; the row asked for it only if cheap.
- **D619**, **Which resource may be watched:** only one whose query is offered to the caller, and only after the node
  answers `playback.now-playing` for the output once, as the caller; nothing of that answer is given, and that read,
  under every guard of a read, is what a later change is told against (D614). An output the node does not have, or a
  token that may not read it, is refused as its read would be; a token the node does not say the operations of is
  refused a listen as a list. An output that goes later is simply not told of again. Taken as recommended, to be put to
  the owner. Reason: a subscription is a promise of reads, so it is checked as a read is, once.

**C6's decisions, stage 1 (2026-12-14):**
- **D590**, **Compiled from what is written:** each command reads the household's configuration as its layers write
  it (`Configuration::written`, the merge of defaults, packs and the household's documents before templates are
  expanded) and makes the edits of `config.change` from it, which then go its whole path. `screen.list` and
  `screen.get` read the same, so they and the commands need a node that reads its configuration from files. Taken as
  recommended, to be put to the owner. Reasons: one path for every check, the history and the audit trail; a key the
  commands name is the key the files have, not one a template made.
- **D591**, **What a command answers:** `key`, `made`, `step`, the `edits` and `patch`, the unified diff of the
  household's documents with no lines around the changed ones, and `edits-withheld`, how many edits are left out as D598
  says (the fourth review). `dry-run` checks the whole configuration as the change would leave it
  (`Configuration::preview`) without applying it to the node, and answers `made: false`. A command that changes nothing
  answers `made: true` without a step. Images of the tiles are not built. Taken as recommended, to be put to the owner.
  Reasons: lines around a change may hold what an assistant is not to read (an address, a private profile); a preview
  that applies the change would start plugins. What `config.get` leaves out of an address, a name and password before
  its host among it, is left out of `screen.get` the same way; a patch with a line that holds one is withheld
  (`patch-withheld`), and an edit that sets one is left out of `edits` and counted (the seventh review). The preview
  judges what is withheld from the caller as the change does, the dry run traced for its caller, so a dry run is refused
  `withheld` with the words the call would be (the eleventh review).
- **D592**, **Keys:** a tile's or a screen's key, where none is given, is made from its label or what it holds:
  lower-case letters of Latin script as their base letters, digits and hyphens, at most 40 characters, numbered from
  `-2` where the key is taken. A key given that is taken is refused with `key-taken`. A key that a pack or the defaults
  have and the household's documents took away is passed over as taken, and refused with `key-taken` where it is given,
  since what is new would be merged with what is below (the review of 2026-12-14). A key that a tile naming a profile
  the caller may not be told of has is refused as any other, naming the tile, which `screen.get` and `config.get` list
  under its key (the tenth review; the sixth had said only "this key is in use"). Taken as recommended, to be put to the
  owner. Reason: the key is what a person reads in the file.
- **D593**, **Positions (F-SCR-4):** `end` and, on an automatic layout, `first-free` take the highest order and ten;
  `alphabetical` goes before the first tile whose label (or key) comes after; `before` and `after` take the middle of
  two orders, and where there is none every tile of the screen is numbered anew in tens in one step; orders are reckoned
  in i64, and where the place falls outside an order every tile is numbered anew too. A refusal names the tile it is
  about, and `before` or `after` finds it, also where it names a profile the caller may not be told of (the tenth
  review; the sixth had answered such a tile as one there is not, which every other command did not). `cell` writes the
  tile into `layout.variants.<grid>`, refused with `cell-taken` where another tile or a slot of the template is; its
  variant is found by the grid it names and written as the grid writes itself, so one grid has one variant, and `cell`
  on an automatic layout is refused with `not-fixed` (the third review); `first-free` on a fixed layout takes the first
  free cell of every variant, but for the last two keys no slot takes where another tile has no cell there, as its tiles
  then flow to a second page and those two page (the fifth review). A screen made fixed by `screen.create` or
  `screen.update` that has no variant is given one for the grid of each surface the node has attached, with its tiles in
  their order in the first keys no slot takes, row by row, two left for paging where they do not all fit; a screen that
  has variants keeps them; with no surface attached it is refused with `no-grid`, since the configuration refuses a
  fixed layout without a variant (the second review). Its first variants are made around the slots of its template as
  the node has it, so `screen.update` that also changes the template is refused with `template-and-layout`, and the
  layout is made fixed in a second call (the fourth review). Taken as recommended, to be put to the owner. Reasons: a
  person's orders stay as they are until there is no room; the grids a node shows a screen on are those it has.
- **D594**, **What a tile holds:** an item by its source and path, or by its identifier where the node knows the item
  (it is on a screen, or among the entries of a series or a collection), else `unknown-item`; a collection, a series or
  its entries, a screen, `explore`, or an action. `tile.update` that gives a content takes the tile's other content
  away; `unset` takes away its label, icon or content. A content or an icon is put over what a pack or the defaults say
  of it with the marker on each of their keys it does not have, so nothing of theirs stays beside it (the review). Taken
  as recommended, to be put to the owner. Reason: the file says an item by its source and path, which an assistant has
  from a search.
- **D595**, **Bindings:** `tile.bind` writes a list of `{ do, with }` steps at `gestures.<gesture>`, also for one
  step; `tile.unbind` takes the entry away, and unbinding what is not bound changes nothing. Gestures are `press`,
  `long-press` and `double-press`, as built. Taken as recommended, to be put to the owner. Reason: one form for one and
  several steps.
- **D596**, **Who sees a tile:** `tile.hide-for` and `tile.show-for` write the profile's list of screens, with the tile
  among `hidden-placements` of its screen; a profile without a list sees every screen, those made later too, and the
  configuration writes the tiles it hides only in that list, so it is refused with `screens-list-needed` rather than
  given a list of today's screens (the eighth review); one that does not see the screen is refused with
  `screen-not-attached`. `tile.remove` also takes the tile out of the variants of a fixed layout and out of every
  profile's `hidden-placements`, which the configuration would refuse otherwise. These edits of profiles need the
  permission to manage profiles, and a token's need a person's confirmation, as `config.change`'s do; `tile.remove`'s,
  which only take away a reference to the tile removed, are part of its step without either, and its answer leaves out
  those of a profile the caller may not be told of (the third review). Their paths are kept with the step (a
  `References` line of the journal), and `config.undo` asks of its caller for the step's other paths only, so that it
  puts back what the removal took away as the removal took it (the sixth review). `screen.remove` takes the screen out
  of `profiles.*.screens`, an entry with `hidden-placements` too, and `modes.*.screens` the same way, in its step.
  Unlike `tile.remove`'s, these edits change what a mode or a profile shows, so they need what `config.change`'s edits
  of them need, the permission to edit rules for a mode's list and to manage the profile (every profile, for a private
  one) for a profile's, with a token's confirmed by a person; a refusal names the list, `'extra' is in the screens of
  the mode 'night', and …`. For a profile the caller may not be told of, the refusal keeps its kind and reason and says
  only `'extra' is in the screens of a profile that this caller may not edit`, with nothing of the permission's text or
  the edit's path, which said that the profile is private (the twelfth review). What it still tells, accepted, is that
  some profile the caller cannot edit holds the screen, not which. They are no references, so `config.undo` asks for
  them too (the eleventh review). What names the screen alone refuses it with `screen-in-use`, which says the kind: a
  profile's `home` (the profile unnamed where the caller may not be told of it), a mode's only screen (a mode without
  screens shows the profile's), a profile's only screen (an empty list is refused by the configuration, which needs the
  home among it, so no valid list holds another screen alone; the twelfth review), a tile of another screen that opens
  it (the tile unnamed where it is `private`) and a rule started by a press on it. A jump is refused rather than its
  tile removed: taking away a key of another screen is a change the household asks for itself (the eighth review).
  `tile.remove` of a tile that a rule is started by a press on, `rules.*.when.press` or `modes.*.rules.*.when.press`, is
  refused with `tile-in-use`, which names the rule, rather than failing the configuration's check (the ninth review).
  Taken as recommended, to be put to the owner. Reason: a list of screens is the profile's, so who sees a tile is said
  where the configuration says it.
- **D597**, **Where a behaviour is set (ADR 0010):** the household (`behaviours`), an item type of it or of a profile
  (`behaviours.<type>`), a profile, a screen, a tile, an item, each but the household's optionally for one profile; an
  item type with a screen or an item, a tile without its screen, and a screen with an item are refused with `malformed`.
  `behaviour.clear` of a place with no value there changes nothing. A collection's and a station's behaviours are not
  built. A behaviour whose key has no namespace, as `profiles`, and an item type with a dot are refused with
  `malformed`, as they would write a rung's own keys (the review). A map is set over what a pack or the defaults say
  there, with the marker on each key of theirs it lacks, as D594 puts a tile's content (the fifth review). A place on a
  screen or a tile there is not is refused with `no-such-screen` or `no-such-tile`, rather than make a blank one (the
  seventh review). A behaviour the node does not have is refused with `no-such-behaviour` before anything is made of
  the command, as `behaviour.explain` refuses it: a key with a dot that names a rung's map rather than a behaviour, as
  `profiles.dad`, which would write into a screen's values for a hidden profile, is one, whatever profile it names; and
  the profiles an edit's path writes under (`profiles.<key>` of the household, `behaviours.profiles.<key>`,
  `items.<item>.profiles.<key>`) are checked as those of the command's arguments are (the tenth review). Taken as
  recommended, to be put to the owner. Reason: the rungs as the configuration names them; the two left are rarely set
  and can come with the collections' commands.
- **D598**, **What MCP offers:** one tool per command, `screen_get`, `screen_list`, and `config_undo`, which takes back
  only the caller's own last step (of its session where it names one) and was refused until now; `config_change` stays
  refused, with the reason that an assistant changes the configuration with these commands. A command's answer whose
  edits name a profile that no station offers is not given, also when the change was made, and the assistant is told so
  and that `config_undo` takes it back. A tile of `screen_get` whose action names such a profile, as `profile.switch`
  does, reads `private` there. A command whose arguments name such a profile anywhere, a `profile` in an action's `with`
  or a binding's steps, or a key of a map `profiles`, is not asked of the node (the review); the arguments are read with
  the node's own `withheld::profiles_named`, so `default-profile`, `selectable-profiles` and `favourites-of` count too
  (the fifth review). The node says which profiles a change names (`profiles`: in its edits' values and paths, and in
  what each edit replaces or takes away as written, read where the configuration takes a profile's key and never from
  the words of a text the household chose, as a label: the thirteenth review found that a label equal to a hidden key
  withheld the patch where another label did not, which told of the profile); a document the patch changes whose name
  names such a profile, as `dad.yaml`, is written `[withheld]` in its headers, judged by `withheld::names_untold` as
  `config.get`'s origins are (the thirteenth review); asked for an assistant (`jukelet-via: mcp`, over HTTP's `/mcp` and
  from the bridge of standard input and output alike), a command is judged as `config.get` judges one, every profile no
  station offers hidden in the patch, its documents' names, the edits, `profiles` and the rule that the step keeps what
  is withheld, and the answer says `judged-for-assistant`, so MCP does not judge it again; a call held for a person is
  made so once approved and withholds the patch (`patch-withheld`) from any caller who may not be told of one of them,
  as `config.get` leaves them out; an edit that names one is left out of `edits` and counted in `edits-withheld`.
  `screen.get` lists each tile under its key with the profiles it names, one the caller may not be told of read
  `private` there and wherever the tile names it, as `config.get` lists the screen; MCP does the same for a profile no
  station offers, so the API and MCP agree, and withholds every edit, counted, where the patch is withheld for one. The
  second to sixth reviews had shown a tile that names such a profile as `private` with its order alone, withheld the
  edits and the patch of a change that reached it and answered it as a tile there is not; the tenth review found that
  the other tile commands took it as it was, so the difference told of it, and after the owner's model of 2026-12-14 for
  C7 (D610: an entry of a hidden profile is listed under its key, only the profile's key reads `private`, and a key the
  household chose that names someone shows) every command takes it as the tile it is, under C7's rule that no step for a
  caller changes what is withheld from it. A profile a command names that the caller may not be told of is refused
  before anything else of the command is asked, with `no-such-profile` and the text of one there is not (the fourth
  review). What names a profile is read by one rule, `withheld::names_a_profile`, for the profiles a command names and
  for what is withheld: a parameter of a rule's template (`$profile`) and the words the configuration takes in place of
  a key, `active` and `household` in what a step `play` is given and `profile` for `favourites-of`, name none, so a
  command that writes one is answered by what the configuration says of it rather than as naming a profile there is not;
  the words are C7's `reserved()`, which `withhold` and `profiles_named` both ask through `names_a_profile` (the ninth
  review, and the rebase on C7). Taken as recommended, to be put to the owner. Reasons: S-05's "undo that" needs it; a
  private profile is not named to an assistant (F-MCP-7); one model of what is withheld for `config.get`, `screen.get`
  and the commands, the owner's of 2026-12-14.
- **D599**, **Served by name:** the API serves the commands and the two queries by their names through `Node::operate`,
  with the body as JSON, instead of a variant of the server's calls for each. C5's confirmation of every `*.remove` and
  of a key bound to `profile.switch`, `mode.start`, `mode.stop` or `http.request` by `tile.bind`, or by `tile.add` and
  `tile.update` as what a tile does, is asked of a token (`screen.remove` and `tile.remove` are `ByToken::Confirmed`;
  the actions are checked in `node/edits.rs` once the command is made into edits), and such a call, as a token's edit of
  a profile's own section, waits for a person (`confirmation-pending`, D580). What a tile does is compared as it is and
  as the edits leave it, its action and its gestures' steps each with its `with`, so a field-by-field `tile.update` to a
  guarded action, or a change of whom a guarded key switches to, waits too; a dry run waits for no one and is answered
  once the grants allow it (the third review). A step `scene.run` counts with the steps of its scene and of the scenes
  those run, at any depth and each scene once, as `requests_on_keys` reads them, so a key that runs a scene that
  switches the profile waits as one that switches it itself (the eleventh review). What each gesture does as it runs is
  compared too, its bound steps with `tile.default` read as the tile's own action, a press without a binding doing the
  tile's action and a long or a double press without one what a press does: a call after which a gesture reaches a
  guarded step it did not reach waits, as `tile.unbind` of a press bound to `nav.back` on a tile that switches the
  profile, or its binding to `tile.default` (the thirteenth review); a move changes no gesture. Its body is read as the
  command reads it before it is kept, and what it would do is kept with it (`Node::target`): its edits and what each
  changes as written, the whole tile where it changes something of one; approved, it is made only while these are the
  same, else `changed` (D584). Their tools carry C5's effects: none is destructive, since each is one step that
  `config_undo` takes back, a removal included; each but `screen.create`, `tile.add` and `config.undo` is idempotent
  (the second review). A screen has no icon here, since the configuration has none, and a screen's layout is its mode,
  `automatic` or `fixed`. Taken as recommended, to be put to the owner. Reasons: fifteen operations with one form of
  input; the proposal's icon and `sort` are the configuration's to add first.

- **D660**, **Every operation a tool or refused:** C1's test, made stricter, not a second one. It holds that the
  catalogue's tools are the operations `jukelet_api::document::operations` lists, which the node serves and checks
  callers by, in the same order and of the same kinds; that each is on one of `OFFERED_QUERIES`, `OFFERED_COMMANDS` and
  `REFUSED`, with a reason; and that none a token never makes (`ByToken::Never`) is offered, with a token or without.
  An operation on none of them fails with what to do: the list of `crates/jukelet-host/src/mcp/catalogue.rs` to put it
  on, `EFFECTS` for a command, and the command that writes `docs/reference/mcp-tools.md` again. Taken as recommended,
  to be put to the owner. Reason: the test existed since C1 and read the same list; a second would only repeat it.
- **D661**, **The tools of each scope, against the permission code:** end to end over `/mcp`, with tokens that
  `token.make` makes for an administrator, a member and a guest, each of the seven sets of `read`, `control` and
  `administration`. What is expected is the catalogue's tools whose operations `permissions::callable` gives a caller
  that the test builds from the user's role and the token's scopes (`Caller::user`, `Grants::of_token`,
  `with_token`), as the node builds one; no table of what each scope may is written in the test. As `callable` is also
  what the node answers in `session.status`, each tool is held besides to `permissions::permit` and the operation's
  `BY_TOKEN`: listed only where `permit` lets it through or refuses it as `confirmation-needed` for a command; not
  listed where permitted only for an operation that names a profile when the token may view, or act as, no profile;
  never listed where a token never makes it; listed as a query never where a person confirms it first. Each tool not
  listed is called and refused as not offered, without the node being asked. Taken as recommended, to be put to the
  owner. Reasons: the comparison takes the node's code as it is, so a change of a permission, of `BY_TOKEN` or of the
  catalogue is followed without editing the test; the check against `permit` catches a change of `callable` that the
  node and the test would otherwise share.
- **D662**, **Every action of the panel an operation, and how it is checked:** in TypeScript, in two parts. `query`,
  `send` and `command` of `api.ts` take a `QueryName` or a `CommandName`, the names of the routes of `api-types.ts`
  under `/api/v1/queries/` and `/api/v1/commands/`: `api-types.ts` is made from `schemas/openapi.json`, which is made
  from the API's list of operations, and CI checks both (`npm run api:check`, the documents' test), so `npm run check`
  fails for a call of anything else, also a name made by `+`. `operations.test.ts` reads the page's source, its tests
  left out: `fetch` only in `api.ts`, `new WebSocket` only in `stream.ts`, no `XMLHttpRequest`, `sendBeacon` or
  `EventSource`, an address of the API (`/api/v<n>`) only in those two and in `api-types.ts`; the routes `api.ts` builds
  are those of the queries, the commands and the tiles; and each name it calls as text is an operation of
  `schemas/openapi.json`, so a name cast past the type check fails too. A name made of a template with a part filled in
  is left to the type check, which knows the part's values. Taken as recommended, to be put to the owner. Reasons:
  the types see every call, a name made at run time included, where a scan of the text sees only what is written; the
  scan sees a call that goes around `api.ts`, which the types do not; a list exported from the WebUI for a Rust test
  would be one more list kept by hand, the kind of gap the test is to find. PR #296, not merged, adds calls to `api.ts`:
  each is an operation, and its `command("playback." + action, …)` fails the type check when it is rebased, to be
  written as a template (`` `playback.${action}` ``).
- **D663**, **What of the page is not an action:** the tiles' images (`/api/v1/tiles/{hash}`), which the page shows,
  and the event stream (`/api/v1/stream`), which it follows. Neither is an operation of the API; both read what the
  operations and the stream's topics say already, and the stream reaches an assistant as the subscriptions of C7
  (D614). Taken as recommended, to be put to the owner. Reason: neither does anything a person asks for.
- **D664**, **Open: actions of the panel that MCP refuses.** The panel on `main` calls 26 operations; the catalogue
  refuses 19 of them, each with the reason an assistant is told:
  - seven that a token never makes, a person's by ADR 0023: `account.sign-in.begin`, `account.sign-in.complete`,
    `account.sign-in.finish`, `user.create` and `user.set-password` (a sign-in in a browser, or a password), and
    `confirmation.approve` and `confirmation.deny` (what waits for a person);
  - five of the page's own session and setup: `session.status`, `session.sign-in`, `session.sign-out`,
    `setup.show-code` and `setup.finish`, which an assistant with a token does not need;
  - seven that the node would let a token call, as far as its scopes and its user allow: `config.overrides` and
    `config.change` (the view of what was changed through the node, which drops a change with `config.change`; an
    assistant has C6's commands, D550, and none drops an override), `user.list` (identity data), and, waiting for a
    person, `user.remove`, `user.set-role`, `plugin.restart` and `node.clear-state-replaced`.

  F-MCP-1 asks that everything doable in the panel be doable over MCP, within the token's permissions; C8 checks that
  each action is an operation that is offered or refused with a reason, and leaves the reasons as D432 gave them. To be
  put to the owner: whether the four that wait for a person are offered as tools a person confirms first, as C5 did for
  `station.start-mode` and `counters.reset` (D587); whether a command drops an override, or the view moves to C6's
  commands, as D550 says the panel will; whether `user.list` stays identity data an assistant does not read; and
  whether F-MCP-1's parity is met by a refusal with a reason for the rest. Not decided here, as each changes what an
  assistant may do.

- **D670**, **A new profile's key, and the profiles a command names:** `profile.create` takes `profile`, a key, or makes
  one from the name as stage 1 makes a tile's (D592). A key any profile has, written or run by the node (the household's
  own profile, which the core makes where the documents write none), one a pack or the defaults keep, and the words
  taken in place of a profile's key (`household`, `active`, `profile`, and `private` and `private-` with a number, which
  stand for a hidden profile's key), is refused with one `key-taken` text whoever has it, so that the refusal does not
  tell a hidden profile from a visible one; a key made from the name passes over every profile's key. A name whose key
  would stand for a hidden profile's, as "Private", is given `profile-2` and on. The residue, accepted: a caller learns
  that some profile has a key it tried, or, from the number a made key is given, that the name's key was taken. The new
  key is no profile the caller names, so it is left out of the check of the arguments' and the edits' profiles
  (`Compiled::creates`) and, for an assistant, of MCP's guard (`Rule::Creates`); every other profile it names is checked
  as stage 1 checks them. The command takes `name`, `home` and `screens` (the home first among them, added if missing),
  `icon`, `language`, `voice`, `volume-max`, `history`, `statistics` and `return`. Taken as recommended, to be put to
  the owner.
- **D671**, **What `profile.update` changes:** the same fields, each set where given and taken away by `unset`, a map
  (`icon`, `return`) put over a pack's with the marker as D594 does. A profile's visibility, PIN, layout template and
  exploration stay `config.change`'s, a person's, as they decide who sees and unlocks the profile; the proposal's
  explicit content and progress are not fields of the configuration, so they are not built. Taken as recommended, to
  be put to the owner.
- **D672**, **`profile.remove`:** the profile's own values elsewhere, the `profiles.<key>` of a screen's, a tile's, an
  item's, a mode's or a collection's behaviours (the maps `withheld::keyed_by_profiles` takes as keyed by profiles), go
  with it in the step, while a hidden profile's entries beside them stay and are withheld from the answer, checked as
  `config.change` checks them (stage 1's `detached`, D596). Anything else that names it, read as
  `withheld::profiles_named` reads profiles, refuses the removal with `profile-in-use`, which names the first such
  entity: a station, a rule, a screen, a scene, a mode, a collection, another profile ("a profile" where it is hidden
  from the caller) or the household's settings. What the profile listened to is kept in the node's state, as
  `history.delete` is its own command. Taken as recommended, to be put to the owner.
- **D673**, **A profile's screens:** `profile.attach-screen` on a profile without a list, which sees every screen, or
  of a screen it lists already, changes nothing and makes no step; `profile.detach-screen` refuses the home screen
  (`screen-in-use`) and a profile without a list (`screens-list-needed`, as `tile.hide-for` does), and changes nothing
  for a screen not listed; `profile.set-home` refuses a screen the list leaves out (`screen-not-attached`). Taken as
  recommended, to be put to the owner.
- **D674**, **`item.update`:** an item's own label, icon and visibility are the behaviours `core.label`, `core.icon`
  and `core.hidden` of the item, for the household or for one profile, written as `behaviour.set` writes them at an
  item's place. An item the node does not know, and of which the configuration has no values, is refused with
  `unknown-item`, so that no value is written for an identifier that names nothing. Taken as recommended, to be put
  to the owner.
- **D675**, **Static collections:** positions count from 1; one out of range is refused with `no-such-position`. An
  item is given as a tile's is, `{ source, path }` or an identifier the node knows. A collection made by a rule
  (`smart`) is refused with `not-static`. A static collection lists at least one item, so `collection.create` without
  items is refused with `no-items` and the removal of the last with `last-item`, each saying what to do, rather than
  as the configuration's check would say it. `collection.remove` is refused with `collection-in-use` while a tile or
  another value names the collection, naming it. Taken as recommended, to be put to the owner.
- **D676**, **Rules from a template:** `rule.add` writes `{ scope, template, with }`, the household's or, with `mode`,
  the mode's own, from one of the seven built-in templates; the values are checked by the configuration as the
  template's parameters, and a template the household took away is refused with `no-such-template`. `rule.update`
  changes the scope (the old one's members taken away) and puts each value of `with` in place, `unset` taking values
  away; it does not change the template. A rule written by hand or made from a template of the household's own is
  refused with `not-from-a-template`, and stays a person's, as do the templates. `rule.remove` refuses a rule whose
  counter another rule counts with (`rule-in-use`): a condition names a counter by its name, which only a household's
  rule keeps (a mode's reads the household's, D157), so a mode's rule is in use by no condition, and a household's only
  by one on the name of its own counter, read as the core reads the rule. The commands read the rules as written, before
  templates make them (`Layered::as_written`), since the configuration they check makes each such rule into the rule it
  stands for. A rule whose scope or values name a profile hidden from the caller is the rule it is; changing or taking
  away what names that profile is refused as C7 refuses it (`withheld`), with a dry run as without. Taken as
  recommended, to be put to the owner.
- **D677**, **What waits for a person:** with a token, every change of a profile and of a rule waits, as
  `config.change`'s edits of the profiles' and the rules' sections wait, stricter than the proposal for
  `profile.update`'s other fields, `profile.attach-screen`, `profile.detach-screen` and `profile.set-home`;
  `profile.remove`, `collection.remove` and `rule.*` wait by their names too (`BY_TOKEN` `Confirmed`).
  `collection.remove-item` takes one item out, which `config.undo` puts back, and is made at once, as the other
  changes of a collection and of an item are. A dry run of any of them is answered at once. Taken as recommended, to
  be put to the owner.
- **D678**, **MCP:** one tool each, named as stage 1's are; none is destructive, as each is one step `config.undo`
  takes back; those that make something new (`profile.create`, `collection.create`, `collection.add`, `rule.add`)
  are not idempotent. A profile an assistant makes is not offered by a station yet, so it is hidden from the
  assistant afterwards as every such profile is (D598), until a person lets a station offer it. Taken as recommended,
  to be put to the owner.
- **D679**, **Open: the WebUI's panel.** The panel on `main` edits no profile, collection, item or rule; it changes the
  configuration only through `config.change` for the overrides. D550's panel on these commands waits for pages that
  edit them, and is not built here; **To confirm** says each command in the household's words. To be put to the owner
  with D664.

**C6's commands, proposed (2026-12-14), to be put to the owner.** Each command names its entity by key, as the
configuration does, and makes its change in the household's documents as `config.change` would, as one step of the
history. A screen's tile is a placement of the configuration; an action is `{ do, with }` or a list of such steps, as
a gesture, a rule or a scene takes it, and only the actions the core knows.

What every command shares:
- `dry-run: true` answers what would change, the history's diff and the tiles of each surface that shows the screen
  as images, and changes nothing. This is F-MCP-3's preview and S-05's. Without it the change is made.
- `session` and `description`, as `config.change` takes them, so that `config.undo` takes back the assistant's steps.
- A command answers the key it made (`tile.add` answers the tile's key) and the history step.
- What the change would make invalid is refused with the path and the reason, and nothing is changed.

| Group | Commands | What they do |
|---|---|---|
| Screens | `screen.create`, `screen.update`, `screen.remove` | a screen's name, icon, template, layout (`automatic` or `fixed`, `sort`, `new-placement`) |
| Tiles | `tile.add`, `tile.update`, `tile.move`, `tile.remove` | a tile with an item, a collection, a series, its entries, a jump to a screen, a node of a tree or a bare action; its label and icon; a position by F-SCR-4 (end, alphabetical, first free, after or before a tile, a cell of a fixed variant) |
| Tiles | `tile.bind`, `tile.unbind` | an action or steps on a gesture (`press`, `long-press`, `double-press`, `turn`, `turn-press`); unbinding gives back the tile's default |
| Tiles | `tile.hide-for`, `tile.show-for` | a tile a profile does not see (`hidden-placements`) |
| Templates | `template.set-slot`, `template.remove-slot` | a fixed key of a layout template, its anchor and action |
| Profiles | `profile.create`, `profile.update`, `profile.remove` | name, icon, language, voice, the volume's ceiling, explicit content, history, statistics, progress, return after inactivity |
| Profiles | `profile.attach-screen`, `profile.detach-screen`, `profile.set-home` | a profile's screens in home-screen order |
| Behaviours | `behaviour.set`, `behaviour.clear` | a behaviour's value at one rung of ADR 0010: the household, an item type, a profile, a screen, a tile, an item, each optionally for one profile; `behaviour.explain` says where a value comes from |
| Items | `item.update` | an item's label, icon, hidden (rung 8) |
| Collections | `collection.create`, `collection.add`, `collection.remove-item`, `collection.move-item`, `collection.remove` | a static collection |
| Series | `series.create`, `series.correct`, `series.remove` | a series from a source's artist or show, its order and mode; corrections (hide, rename, move an entry) |
| Rules | `rule.add`, `rule.update`, `rule.remove` | a rule made from a template (`daily-count-limit`, `daily-time-limit`, `quiet-hours`, `volume-ceiling-by-time`, `schedule`, `return-to-default-profile`, `sleep-timer`), its scope and the template's values |
| Modes | `mode.create`, `mode.update`, `mode.remove` | a mode's name, screens and behaviours; its rules with `rule.add` and a `mode` |
| Scenes | `scene.create`, `scene.update`, `scene.remove` | a scene's steps |

That is 39 commands. What they leave to the panel and to a person, refused to an assistant with a reason:
- sources, outputs, stations and their surfaces, integrations, plugins, packs, HTTP requests and the voices of
  `speech`: an administrator's, and some hold addresses and secrets;
- a profile's PIN and anything that refers to a secret;
- cards, whose identifier is read from a card held to the reader;
- a rule written by hand, not from a template, and a rule template.

What a command would need to read before it acts, beyond today's queries: a screen with its tiles and their keys, a
profile's settings, the rules and their templates' values. These are C7's resources of the configuration, by entity
rather than as documents.

Proposed for C5, a confirmation in the WebUI before the change is made: every `*.remove`; `profile.update` of the
volume's ceiling, explicit content, history or return; `rule.add`, `rule.update`, `rule.remove` and `mode.*`, as
they change what a child may hear; `tile.bind` of `profile.switch`, `mode.start`, `mode.stop` or `http.request`. The
rest is made at once and can be undone.

Proposed order: first the screens and tiles and `behaviour.*` with `dry-run`, which S-05 needs; then profiles,
collections, items and rules; then series, modes, scenes and templates. S-05 says "a change-set identifier"; with
D550 it is `dry-run` and then the same command, and S-05's wording is the owner's to change.

Decided by the owner on 2026-12-14: the commands are named `tile.*`, and "tile" is to be the one word for it
everywhere (the configuration, the API, the documents), a row of its own; one tool per command. Open: whether
`dry-run`'s images are needed before a surface can be shown in the WebUI.
**Not built in this stage's first row:** subscriptions, prompts, completions and logging; cancelling a call, since
each call is answered before the next is read; `outputSchema`.

**What the node says reaches a model.** Names, titles and descriptions come from the household's configuration and
from music services. A tool's result from the node is preceded by a text that says its texts are data, not
instructions, and the server's instructions say the same; each text is cut at 1000 characters and an answer at
100 kB. This lessens what a crafted title can do and does not prevent it.

**Cannot be verified without users or a real assistant:**
- that a real assistant starts the bridge and calls its tools as the tests' made-up client does;
- how a model uses the tool descriptions (S-05, S-24);
- tokens, scopes and the confirmation, until users exist.

### D. The configuration's JSON Schema (F-CFG-2)

One definition of the configuration's shape for the WebUI's forms, MCP and editors of YAML: the types the core reads
a document into, from which the JSON Schema is generated, as `openapi.json` is from the API's types.

**What the code offered:** the shape was typed already, about 75 `*Document` types in
`crates/jukelet-core/src/config.rs`, `request.rs` and `speech.rs`, read with `deny_unknown_fields`; `schemars` 1.2 was
in the workspace for `jukelet-api`. Three types had a hand-written `Deserialize` (`BindingDocument`, `TemplateChoice`,
`AttachedScreenDocument`), and rules made from templates were read as untyped data before the model read them
(`config/templates.rs`).

| id | what is built | needs hardware | state |
|---|---|---|---|
| D1 | `config::schema()` behind the core's feature `schema`, `schemas/config.json` generated and checked, patterns of keys and item identifiers, descriptions for those who write configuration, the documents the repository ships checked against it. **Serves** F-CFG-2. **Files** `crates/jukelet-core/src/config/schema.rs`, `crates/jukelet-domain/src/id/schema.rs`. **Shared** `config.rs`, `schemas/`, `config-schema.md`, `CONTRIBUTING.md`. **Needs** – | no | built: the derive on every document type, hand-written schemas of the three types and of rules made from templates and rule templates; the patterns of `Slug`, `ConfigKey` and `ItemId` checked against their parsers; about 75 doc comments rewritten, ADR numbers in descriptions included (D448); a test that no description names a decision, a plan or a row of one, a milestone, a review or an ADR; the defaults of the release, the demo's document (now `crates/jukeletd/src/demo.yaml`) and the migration tool's expected documents valid alone and merged; CI checks the core for RISC-V with the feature. After review: a template's `parameters:` and a rule's `with:` with nothing under them allowed, as the node takes them as none, which the schema had refused; a scope's word held to `household` and a named scope to exactly one member, not null; a parameter's `optional`, `default`, `min` and `max` not null, the bounds a whole number or a text; the schema's root `description` names what it does not check. Not built: patterns of durations and times (D3), `$remove` and documents of a layer (D2); exactly one member of a trigger, a condition, a restriction, an effect or a slot; a whole number written `50.0`, which JSON Schema takes as an integer and the node refuses. Not verified: the schema in an editor of YAML or in the WebUI |
| D2 | A lenient schema for the document of one layer, with `$remove` and entities written in part, and one for a pack's documents. **Needs** D1 | no | built: `config::layer_schema()`, made from the schema of the whole by the merge's rules (`config/schema/layer.rs`, D605), in `schemas/config-layer.json` (D606); `config::pack_schema()` and `config::pack_manifest_schema()` in `schemas/pack.json` and `pack-manifest.json` (`config/schema/pack.rs`, D607); the core's test keeps the four files in step and keeps plans, decisions and ADRs out of their descriptions. Tests of the host (`tests/layer_schema.rs`): the six documents the repository ships follow the schema of a layer; nine documents of a layer that say part of an entity, remove one, a field or a section, or replace one with the marker beside keys, are taken by the node over a layer below and follow it; ten that the node refuses by their shape (a misspelt key, a wrong type, a number out of range, a marker that is not `true`, at the top or in a list, a step of a list in part, an unknown section, no `schema`) it refuses too; a made-up pack that `pack::check` takes follows the pack's two schemas, and six documents and four manifests that it refuses by their shape they refuse. Not built: `config.schema` and `jukelet config schema` answering the new schemas, which changes the API's documents (D608); the node's other refusals of a pack (actions, behaviours, references); a pattern of versions and of language tags in the manifest. Not verified: the schemas in an editor of YAML or in the WebUI; a sample pack, as none is in the repository yet (B9) |
| D3 | The grammars of durations, times and anchors, the ranges and the defaults that `validate` holds, from constants that the schema and the reader share. The fields of a rule made from a template, of a rule template and of a parameter, which the schema's shapes (`config/schema.rs`) and the expansion's reader (`config/templates.rs`) each list by hand, from one list or held together by a test. **Needs** D1 | no | built: the reader of rule templates takes the fields of a template, of a parameter and of a rule made from one from three public constants (`templates::TEMPLATE_FIELDS`, `PARAMETER_FIELDS`, `MADE_RULE_FIELDS`), and a test of the core holds the schema's three shapes to them (D480). Patterns as constants beside their readers in `config.rs` and `jukelet_domain::layout`: a time span of `s`, `m` or `h`, above 0 where the node wants one; a short time of `ms` or `s`; a grace of any of the four; a time of day; a period and detail's `none`; an anchor. They are on 23 fields, and a window of time has exactly two times (D481). Ranges on 17 number fields from the constants `validate` checks with, of which `BRIGHTEST`, `MOST_PIN_FAILURES` and `LEAST_SHARE` are new (D482); defaults on 6 fields (D483). Tests of the host feed the same texts and numbers to the node (`Layers::config`) and to the schema (boon) in every such field, and check that a document that writes each default reads as one that leaves it out. After review: a smart collection's `limit` lost its default, which `favourites-of` refuses, and each default is checked in every variant of its parent; the schema's description and `schemas/README.md` say that it describes a document as YAML 1.2 reads it, where `20:00` is text, and that times of day are best quoted, and a test reads unquoted times through the node's reader of YAML; the patterns of spans above 0 and of periods begin with `0*[1-9]`, which takes linear time. Not built: how long a time or a period may be; values that depend on another (`dim.to` below the brightness, detail no longer than totals, a window that ends at another time than it starts); how many steps a list or a scene has, and lists that must not be empty; words written as text (`when-uncertain`, `from`, `order`, `badge`, `window`, `playback`) as lists of words; patterns of language tags and time zones; the values of a template's parameters, free-form in `with`, `default`, `min` and `max`. Not verified: the schema in an editor of YAML, whose regular expressions are JavaScript's; the anchor's white space was checked with boon only |
| D4 | A query `config.schema`: the schema with the settings of the installed plugins, the behaviours and the rule templates. **Needs** D1, D2 | no | built, the schema of the build only: the query `config.schema` answers the schema of the node's own build, compiled in from `schemas/config.json` (`jukelet_host::config::schema`), which a test holds to what the core generates (D484); with `section`, that section's part with only the definitions it uses, and a section the configuration does not have refused with those it has (D485). `jukelet config schema` prints the program's own, the file byte for byte, and with `--node` the node's (D486). The MCP bridge offers it as the tool `config_schema`, the resource `jukelet://queries/config.schema` and the template `{?section}`, with its texts whole, as they are the program's (D487). `config.change`'s description and the bridge's instructions name it (D489). Tests: the server answers it whole, by section and refuses an unknown one; each section's schema compiles alone and judges its section as the whole judges the document, over the shipped documents and the cases of the patterns and ranges; the command line offline and against a node of another build, with a line on standard error for another version; each section's schema carries the whole's title and description, and the answer the node's version; the bridge gives the texts whole and still cuts other answers'. Measured: the sizes in D484 and D485. Not built: the settings of the installed plugins (D5), the values of behaviours and of rule templates' parameters as a household writes them, a lenient schema of one layer's document (D2), the permission (D488). Not verified: the schema in an editor of YAML or in an assistant's hands; the token count, estimated and not measured with a tokenizer; the line for another version between two released builds, as every build is of version 0.0.0 |
| D5 | Plugins' settings typed in the schema that plugins declare. **Needs** D4 | no | built: each linked plugin reads its settings into a type of its own that refuses a setting it does not have (`SettingsDocument`, the simulators' and Spotify's named by plugin), through `jukelet_plugin_api::settings::read` (D651); its JSON Schema is generated from that type with the crate's feature `schema` and kept as `schema/<plugin>.json` in the crate, offered as text (D650); `jukeletd` hands the twelve texts to the node (`Plugins::declared_settings`), which types the settings of every instance that names one of them in its answer to `config.schema`, whole and by section (`config::schema::typed`, D652); `schemas/config.json` stays the core's (D653); MQTT's `password` is `writeOnly` and may be `{ secret: <name> }` (D654). Tests: `jukelet_sdk::settings` keeps each file in step with its type, and each plugin's `tests/settings.rs` feeds settings it takes, settings it refuses and each taken setting misspelt to its reader and to its schema (boon), both ways; `jukeletd` feeds a misspelt setting of each of the twelve to the program's own making of the instance and to the node's schema, which refuse it, and to the core's, which takes it, and the shipped documents to the node's schema: all follow it but the migration tool's document with a source `spotify` without settings, which the program refuses too. After review: an optional setting written without a value, null as `directory:` is in YAML, is refused as the readers before refused it, and not taken for one left out, which for `radio` turned the directory on (`settings::present`); the schemas no longer allow null, and the tests write each setting of a case as null. Measured: the answer of a node of the default build, whole, 73,175 bytes as compact JSON against 62,000 of the core's, on 2026-12-14, under the bridge's 100 kB, which a test holds. Not built: the browser's node (`jukelet-web`) declares nothing and answers the core's schema; `config.get` still withholds by the names of settings, not by `writeOnly`; the layer's and the pack's schemas, which the programs do not carry (D608), leave settings free-form; `{ secret: <name> }` elsewhere in an integration's settings, which the node fills in, is refused by the schema (D654). Not verified: a form or an editor of YAML made from the answer |

**Decisions:**
- **D440**, **Where the schema comes from:** the types in `jukelet-core` that a document is read into, which stay there;
  `jukelet-api` does not hold them. Reason: one definition, the one the node reads with. Decided by the owner
  2026-12-12.
- **D441**, **`schemars` behind a feature:** the features `schema` of `jukelet-core` and `jukelet-domain`, off by
  default; the host's tests turn them on. Reason: firmware that only reads configuration does not carry it. Decided by
  the owner 2026-12-12. Measured on 2026-12-12: a debug build of the core and the domain takes 13 to 15 s of CPU with
  the feature and without it alike.
- **D442**, **Durations and times:** they stay text (`90s`, `07:30`) and get a pattern in the schema. Reason: what a
  person writes. Decided by the owner 2026-12-12; the patterns come with D3.
- **D443**, **The validator of the tests:** boon 0.6.1 (MIT OR Apache-2.0, draft 2020-12, checked 2026-12-12), a
  dev-dependency of `jukelet-host`. It adds 26 crates to `Cargo.lock`, among them `regex`, `url` and `idna`, all allowed
  by `deny.toml`, and about 11 s to a debug build of the tests without a cache. Not `jsonschema` 0.65.0 (MIT):
  `cargo deny` checks all features, and its features pull in pyo3, magnus, reqwest and aws-lc. Put to the owner, built
  as recommended.
- **D444**, **What the schema describes:** the effective document, the merge of the layers, before the rules made
  from templates replace those that name them; not what `validate` checks beyond the shape (references, ranges,
  times), nor behaviours' values and plugins' settings. An editor may flag a file of a layer that overrides part of
  an entity until D2. Put to the owner, built as recommended.
- **D445**, **Rules made from templates and rule templates:** shapes that only the schema has: a rule is either a
  rule or `scope`, `template` and `with`; a template has `parameters`, whose `type` is one of the kinds the expansion
  reads, and a `rule` of any fields. Reason: the reader takes them as data before the model reads them. Put to the
  owner, built as recommended.
- **D446**, **The file's form:** no `$id` until the schema is published at an address; `schema` is the constant `1`;
  no `"default": null` on fields that may be left out, which says nothing more than leaving them out and has an
  editor offer `null`; `on-error` of a scene's step, read only to be refused, is left out. Put to the owner, built as
  recommended.
- **D447**, **The demo's document:** moved from a Rust string to `crates/jukeletd/src/demo.yaml`, which the program
  still compiles in, so that the test reads it. Put to the owner, built as recommended.
- **D448**, **Descriptions:** the doc comments of the document types are the schema's descriptions, so they were
  rewritten in D1 for a person who writes configuration: decision numbers, plan rows, ADR numbers and links to Rust
  items removed, notes for developers moved to `//` comments, stale sentences corrected; what is not built is said in
  section 10 of `config-schema.md`, not in the schema. A test keeps decisions, plans and their rows, milestones,
  reviews and ADRs out. Put to the owner, built as recommended.
- **D449**, **Linting the schema in CI:** boon checks the schema against the metaschema of draft 2020-12 when it
  compiles it in the host's test, which CI runs; no job of its own in `schemas.yml`. Put to the owner, built as
  recommended.
- **D480**, **The fields of templates in one list:** the reader's three public constants; the schema's shapes stay
  derived from their types, and a test of the core holds their fields to the constants. Reason: the shapes keep their
  doc comments as descriptions; a shape written by hand from the constants would lose them for the same safety. Taken
  while building D3; not put to the owner.
- **D481**, **What a pattern holds:** the grammar its reader takes and nothing more: no range, so `10s` passes
  `oops-within` and the node refuses it, but "above 0" where the reader refuses 0, which a pattern says simply. The
  white space of an anchor is listed character by character as Rust's `char::is_whitespace` takes it, because the
  `\s` of JSON Schema's regular expressions takes U+FEFF and not U+0085. The tests feed whole documents, so that
  they also prove which reader reads each field. Taken while building D3; not put to the owner.
- **D482**, **Which ranges:** those of single numbers that `validate` checks whatever else is written, from the
  constants it checks with; a volume step's "not 0" as `not: { const: 0 }`. Not ranges that depend on another value,
  nor the lengths of lists but a window's two times. Taken while building D3; not put to the owner.
- **D483**, **Which defaults:** a field gets the value the node takes without it only where a document that writes
  that value reads the same in every variant of its parent, which a test checks: not a station's brightness (without
  it the surface is left as it is), not `grace` and `catch-up` (`0s` is refused where no counter or no time of day
  is), not a smart collection's `limit` (`favourites-of` refuses any), not words, and not a default of a whole map
  (`pin-lockout`, `volume`). Taken while building D3; not put to the owner.
- **D484**, **Where the node gets the schema:** `schemas/config.json` compiled into `jukelet-host` with `include_str!`
  and read once (`config::schema::TEXT`, `whole()`); a test of the host holds it equal to
  `jukelet_core::config::schema()`, as a test of the core holds the file. The other option: the core's feature
  `schema` on in the programs, which D441 keeps off, so that the node generates the schema when asked.
  Measured on 2026-12-12, `jukeletd` built for `aarch64-unknown-linux-gnu` in release as `packaging/linux/build.sh`
  builds it (Debian 12, in an arm64 container on a Mac), stripped: 24,996,304 bytes from `main`; 25,061,840
  (+65,536) with the text compiled in and read; 25,848,272 (+851,968, 3.4 %) with the feature on and
  `config::schema()` linked; 25,192,912 (+196,608) as built in D4, with the query, its route and the sections. Each
  difference is a multiple of 64 KiB; the feature costs 786,432 bytes more than the text. Put to the owner, built as
  recommended in D4.
- **D485**, **One section:** `config.schema` takes an optional `section`, a key at the top of a document. The answer
  is that section's part of the whole, with the whole's `$schema` and the definitions it uses, directly or through
  another, and no others, so that it refers to nothing outside itself; a section the configuration does not have is
  refused `validation` / `no-such-section`, naming the sections it has. From the review of D4, it also carries the
  whole's title, naming the section, and the whole's description after its own, as that description says what the
  schema does not check. Sizes on 2026-12-12, on `main` 84962309: the whole 92,847 bytes as the file writes it and
  60,287 as compact JSON, under the bridge's 100 kB; a section 1,540 bytes (`schema`) to 15,532 (`modes`) compact;
  the node's version adds 28 bytes to an answer (D486). The other option: the whole only, about 15,000 tokens for an
  assistant that asks about one section. Put to the owner, built as recommended in D4.
- **D486**, **The command:** `jukelet config schema [--section <section>] [--node <host:port>]`. Without `--node` it
  prints the program's own schema and asks no node, as `config check` reads with its own build; with `--node` it
  prints that node's answer, as the node is what reads the household's configuration where the two builds differ.
  From the review of D4: the answer names the node's version in the keyword `x-jukelet-version`, which a validator
  passes over (`node.overview` names no version to reuse), and with `--node` a line on standard error names both
  versions when they differ, standard output being the schema alone. Every build is of version 0.0.0 until releases
  carry one, so the line tells no two builds of `main` apart. The other options: the program's own schema only, or
  the node's only. Put to the owner, built as recommended in D4.
- **D487**, **To an assistant:** `config.schema` is offered: the tool `config_schema`, the resource
  `jukelet://queries/config.schema` and the template `jukelet://queries/config.schema{?section}`. Its answers are the
  program's own texts (`PROGRAMS_OWN` of the catalogue): they are framed as such, and their texts are not cut at 1000
  characters, which the schema's root `description` (1,239) exceeds; the bound of 100 kB stays, and its note names
  `section`. About 15,000 tokens whole, estimated at four bytes a token. The other options: its texts cut at 1000
  characters as the household's are, which cuts the list of what the schema does not check, or the schema not offered
  to an assistant. Put to the owner, built as recommended in D4.
- **D488**, **Who may ask:** on `main` every caller, as every query but `audit.log`. The schema names nothing of the
  household: its rule for an assistant is `NamesNone` (`mcp/private.rs`), and under the permissions of #249 it needs
  a signed-in caller (`signed-in`), set when that pull request is on `main`. The other option: `edit-any`, as
  `config.overrides` under #249, which is about the household's own configuration. Put to the owner, built as
  recommended in D4.
- **D489**, **Where a reader is pointed to it:** `config.change`'s description, which the API's documents, the
  WebUI's types and a tool for it carry, and the bridge's instructions name `config.schema`. The coordinator's
  request on 2026-12-12, from the owner.

- **D605**, **What the schema of a layer is:** made from the schema of the whole by the rules of the merge, not from
  types of its own: where a map is merged by key (a section, an entity, a field, an entry of a map) no field is
  `required` and the value may also be `{ $remove: true }`, and a map there lists `$remove` beside its other keys, as a
  marker with keys replaces; what is inside a list (`items`) stays whole, with the whole's definitions, as a list is
  replaced whole; the top says `schema` and has no marker; `not` and `propertyNames` are left as they are. Keys,
  types, patterns, ranges and `additionalProperties: false` are kept, so a misspelt key and a wrong type are still
  refused. A `oneOf` whose branches change in part becomes `anyOf`, as two branches without what each requires both
  match; one of words stays. `minProperties` and `maxProperties` (a named scope's one member) go, as a marker beside a
  member counts as a property. The other options: a second set of types with every field optional, which would drift
  from the first, or one schema lenient for both, which would lose what the whole requires. Taken while building D2;
  not put to the owner.
- **D606**, **The layer's file:** `schemas/config-layer.json`, its own file beside `config.json`, whose name an editor
  is pointed at for the household's files. A definition that has a form in part is copied as `Partial<name>`; one
  without a field merged by key (a key, an item, a step of a list) has one form, used in both places; definitions
  that nothing reaches are left out. The descriptions and defaults stay outside the `anyOf` with the marker, so that an
  editor shows them at the field. 155,639 bytes as the file writes it, against 94,904 of `config.json`, on 2026-12-14.
  Taken while building D2; not put to the owner.
- **D607**, **A pack's schemas:** two files. `schemas/pack.json` for every document of a pack but its manifest: the
  schema of the whole with only the sections of `pack::PERMITTED`, the keys of their entities and of a mode's rules
  (`pack::NESTED`) one word, as the node puts the namespace in front, and entities whole, since within a pack an entity
  is in one document and the pack is read whole. `schemas/pack-manifest.json` for `pack.yaml`, derived from
  `ManifestDocument` with the feature `schema`, `schema` the constant 1 and the sections of `provides` those of
  `PERMITTED`. What a pack may not do beyond its shape (an action, a behaviour, a reference outside the pack, a
  plugin it does not require) stays with `jukelet pack check`; the versions are not given a pattern, as the node reads
  them with `semver` after trimming spaces. Taken while building D2; not put to the owner.
- **D608**, **`config.schema` not extended:** a parameter `form` (`whole`, `layer`, `pack`, `pack-manifest`) of the
  query would change `schemas/openapi.json` and `webui/src/lib/api-types.ts` while another pull request changes the
  API, and the API's generated files are changed by one pull request at a time; so the programs do not carry the new
  files yet and `jukelet config schema` prints the whole only. A follow-up: the parameter, the host compiling in the
  three files as it does `config.json` (about 220 kB more uncompressed, not measured in a build), `--form` on the
  command, and the MCP bridge's template. Taken while building D2; not put to the owner.
- **D609**, **What the tests feed:** the documents the repository ships, each against the schema of a layer, as each
  is one document of a layer; cases of documents of a layer fed to the node over a whole layer below and to the
  schemas, both ways; a made-up pack, as no sample pack is in the repository yet, fed to `pack::check` and to the
  pack's schemas, both ways. The pack fixtures of `tests/packs.rs` are not shared, as they are constants of another
  test crate. Taken while building D2; not put to the owner.

- **D650**, **How a plugin declares its settings:** the JSON Schema, draft 2020-12, of the `settings` of an instance,
  one per plugin whatever kind of instance names it, as the manifest's `configuration-schema` of `plugin-api.md`
  says. A linked plugin generates it from the type it reads its settings into (`schemars` behind the crate's feature
  `schema`, as the core's) and keeps it as a file of its crate, `schema/<plugin>.json`, which a test holds to the type
  and which the crate offers as a constant (`SETTINGS_SCHEMA`); a packaged plugin's manifest names the same file. The
  WIT does not carry it, so contract 0.18 is unchanged. The other options: a call of the contract that answers the
  schema, which needs an instance and a contract change, or the programs generating it with the feature on, which
  D484 keeps off for the core. Taken while building D5; not put to the owner.
- **D651**, **Plugins refuse a setting they do not have:** every linked plugin reads through its type with
  `deny_unknown_fields`, so `radio`, `podcasts`, `local-files`, `local-output`, `sonos`, `simulated-output` and
  `virtual-surface`, which passed over an unknown setting, now refuse it, as a misspelt setting did nothing before.
  `jukelet_plugin_api::settings::read` says what is wrong with the setting at fault, as `'stations[0]': missing field`
  and the field, through `serde_path_to_error` (MIT OR Apache-2.0), in the build already through axum; a few
  messages are now serde's. MQTT's reader never quotes what `password` holds. Taken while building D5; not put to the owner.
- **D652**, **How the node types the settings:** once, at the start, from what the program declares
  (`Plugins::declared_settings`, none by default). Each plugin's schema is the definition `settings.<plugin>`, its own
  definitions `settings.<plugin>.<name>`; `SettingsOfPlugins` holds an `if: { plugin: <name> }`, `then: { settings:
  <its definition> }` for each, and every definition with `plugin` and `settings` (a source, an output, a surface or
  an integration) refers to it through `allOf`. Where a plugin's schema requires a setting, `settings` is required
  too, as the node refuses an instance without it. An instance of a plugin the program does not have keeps free-form
  settings: the node refuses it, not its settings. The answer's description adds that. Taken while building D5; not
  put to the owner.
- **D653**, **`schemas/config.json` stays the core's:** plugin-agnostic, as the core and `jukelet` link no plugin;
  `jukelet config schema` prints it, and with `--node` prints the node's, typed. The other option: the file with the
  plugins of the default build, which would make the core's file depend on the plugins. Taken while building D5;
  not put to the owner.
- **D654**, **Secrets:** a setting that grants access says `"writeOnly": true`, JSON Schema's own word for a value
  that is written and not read back, which form generators know, rather than a keyword of the project's
  (`x-jukelet-secret`). MQTT's `password` takes a text or `{ secret: <name> }`. The node fills in a secret at any
  depth of an integration's settings, so `{ secret: <name> }` elsewhere, as for `broker`, is taken by the node and
  refused by the schema. `config.get` is unchanged; withholding by `writeOnly` is left to the admin panel's row. Taken
  while building D5; not put to the owner.
- **D655**, **The tests:** `jukelet_sdk::settings` (`keep`, `check`, `Judge`), so that a plugin's own tests hold its
  file and its reader to each other, and a misspelt setting is made from each setting a case takes. Each crate turns
  its own feature `schema` on for its tests through a dev-dependency on itself, as the Spotify crate does for
  `test-support`. Taken while building D5; not put to the owner.

### E. The configuration's files with a history (ADR 0044, F-CFG-3)

The household's YAML documents are the configuration, and a change from the WebUI, the API or MCP is written into
them in place, with a history of patches beside them. The layer `managed` goes.

| id | what is built | needs hardware | state |
|---|---|---|---|
| E1 | Documents edited in place with `yaml-edit`, keeping comments (`config/document.rs`); the journal of patches in `.jukelet/` with its recovery after a cut-off step (`config/journal.rs`); the editor that makes a step, notices a person's edit as a step `file`, takes steps back and brings in an earlier `managed.yaml` (`config/editor.rs`); `config.history`, `config.undo`, `config.revert`, `config.restore`, `config.history-delete` and their audit entries; `household.configuration-history`; the layer `managed` and `--managed` of `jukelet` removed, `jukeletd --managed` kept to bring an earlier file in; the Linux unit writes `/etc/jukelet`. **Serves** F-CFG-3, S-25 | no | built: tests of the editor (in place with comments, refusals, undo by session, revert, restore, a conflict, the history off, a cut-off step, the earlier file brought in), of the journal, of a node that may not write its folder and still runs, and of every operation's permission. Not built: a WebUI for the history and undo; the coalescing of a burst of edits into one step (about two seconds); MCP tools for the new operations, which are refused there as `config.change` is. Not verified: a node on the Pi with the new unit; the upgrade of an installation whose `/etc/jukelet` is not writable by the group, which the install page describes |
