# Jukelet – Requirements Specification

> Version 0.9 (draft, 2026-11-29).
> This document accompanies `bootstrap-prompt.md` and is its only source of requirements.

## 1. Conventions and glossary

- MUST / SHOULD / MAY are used as defined in RFC 2119.
- Every requirement has a stable identifier (e.g. `F-PRG-3`) referenced by ADRs, issues and tests.
  Identifiers of removed requirements are never reused.
- Every functional and non-functional requirement carries a milestone tag:
  - **[1.0]** – required in the first community release;
  - **[arch]** – after 1.0; the architecture MUST allow it from the start (designed now, built later).
  When parts of a requirement belong to different milestones, each part carries its own tag.
- Architecture requirements (section 8) and open source standards (section 9) apply from the first commit.
- Terms (details in section 4):
  - **Jukelet** – the product name;
  - **control surface** – anything used to control Jukelet (Stream Deck, card reader, WebUI, MCP, CLI, …);
  - **output** – anything that plays sound (network speaker, the device's audio output, a Spotify Connect client, …);
  - **profile** – only ever a listener profile ("who is listening"); **user** – an administering account
    ("who manages");
  - **platform variant** – Full / Lite / Embedded; never called a "profile".

## 2. Context: lessons from the PoC

The PoC ("Fairy Tale Jukebox", Python, Clean Architecture) has been used daily in one household,
on a Raspberry Pi with a Sonos speaker and a Stream Deck XL. It proved the idea and showed what is actually needed.
These behaviours MUST have an equivalent in version 1.0 (in the core or in a plugin shipped with the project):

- Hierarchical navigation: genre → artist → album → tracks, podcast → episodes, custom collections; a fixed "back"
  position, paging, navigation history.
- Configurable "what plays next" (`continue`: `none` / `artist` / `album` / `group`), inherited
  genre → collection → item.
- Artist entry behaviour: `autoplay`, `allow_navigation`, `show_albums`, `show_top_tracks`, `top_tracks_limit`.
- Daily story limit: counting distinct stories per day, a grace period for accidental presses, closing the whole
  category once the limit is reached, a 🌙 badge, a voice message, a web page to change and correct the limit.
- Unavailable items (e.g. paid audiobook episodes) stay visible with a ⚠️ badge but do nothing.
- A "starting" indicator (hourglass) until sound is actually audible, with a timeout.
- Actions never block the device thread; a press of a button whose action is still running is dropped.
- Volume: presses are summed and sent as one call, capped at a maximum volume.
- Local files played on Sonos through a built-in HTTP server; internet radio (Sonos requires `http://`).
- Live "now playing" on a tile (title, progress, cover art, station name + title from ICY metadata).
- Favourites (❤️/🤍) for the current track.
- Icons: emoji, drawn tiles, provider cover art; rendering with Polish diacritics.
- Manual names and icons for episodes with useless titles ("Track 1", "Chapter 3"), hidden intros.
- Pitfalls found in practice: NFC vs NFD file names (macOS vs Linux), propagation delays in the Spotify API,
  transitional player states (`TRANSITIONING`), lost USB device connections.

Rust prototypes (Sonos control, tile rendering, Stream Deck) showed that the core can be written in Rust without
porting libraries. This is input to the language decision, not a decision.

## 3. Vision, principles and non-goals

### 3.1 Principles
- **V-1** One product for many groups: a beginner sets it up in 10 minutes with a wizard, an advanced user has full
  control (configuration file, CLI, API, plugins). Sensible defaults + progressive disclosure.
- **V-2** Local-first, with no cloud run by the project. No telemetry without explicit consent; history and
  statistics stay on the device.
- **V-3** A small, stable core; everything that depends on external services or devices is a plugin
  (including built-in integrations: Spotify, Sonos and Stream Deck are plugins shipped with the project).
- **V-4** Safe by design: limits, locks, content filters and restrictions hold for every profile, whoever
  listens.
- **V-5** No shortcuts in the architecture, but incremental delivery: a "walking skeleton" through all layers first,
  then growth. Perfectionism applies to contracts and boundaries, not to the number of features in the first release.
- **V-6** Any hardware: no device (speaker, controller, host) is special in the core. Sonos, Stream Deck and
  Raspberry Pi are the first reference implementations, not architectural assumptions.
- **V-7** Developed in public on GitHub. Version 1.0 is for the community from day one, so documentation,
  installation, CI and contribution rules are part of the first release, not an afterthought.
- **V-8** General mechanisms instead of special cases: the story limit, schedules, the sleep timer or "what's this
  song" are configurations of shared mechanisms (rule engine, actions, services), not dedicated core code.
- **V-9** The physical device is a first-class interface, not a remote for configuration done elsewhere: browsing
  the catalogue, switching profiles and everyday control work without a phone.

### 3.2 Personas
- **Non-technical user** – wants it to just work; configures from a phone; knows neither YAML nor SSH.
- **Young listener (2–8 years)** – cannot read, presses everything, does not remember which episode was last.
- **Senior** – a few large buttons, no navigation, favourite radio and music.
- **Maker** – Home Assistant, own scripts, ESP32, custom enclosures; configuration as code.
- **Music explorer** – browses the Spotify catalogue on the device by genre and artist, without a phone in hand.
- **Guest / party** – temporary access from a phone, adds songs to the queue.
- **Plugin author** – needs a stable API, SDK, simulators and documentation.
- **Core contributor** – must be able to run the project without hardware and without service accounts.

### 3.3 Non-goals
- Not a music library manager (tagging, deduplication) – that is what Navidrome, Jellyfin or beets are for;
  we can use them as sources.
- No own multi-room system or audio synchronisation – we use existing ones (Sonos, Snapcast, …).
- Not a replacement for a full Spotify client or other services' clients.
- Not a home automation platform – we integrate with them (Home Assistant, MQTT).
- No tracking of playback started outside Jukelet (e.g. in the Spotify app) – progress and history cover only
  what Jukelet started.

## 4. Domain model (starting point, to be refined)

- **Source (Provider)** – where content comes from: Spotify, local files, radio, SoundCloud, RSS podcasts, …
  Provides a browse tree, search, metadata and playable forms of an item (A-10).
- **Item** – anything that can be shown and/or played: artist, album, track, playlist, podcast, episode, station,
  file, folder, collection, series.
- **Series** – an ordered sequence of items (seasons → episodes), possibly built from several albums, playlists
  or files; carries listening progress (section 5.7).
- **Collection** – static (selected items) or smart (a rule, e.g. "latest episodes of podcast X").
- **Screen** – static (from the screen library) or dynamic (generated from a source's browse tree); has a layout
  and inherits fixed slots from a layout template (section 5.6).
- **Output (Player)** – where sound plays: Sonos/IKEA Symfonisk, UPnP/DLNA, Chromecast, AirPlay, Spotify Connect,
  the device's audio output (jack, HDMI, USB DAC, I2S), Snapcast, …; declares its capabilities (section 5.4).
- **Control surface** – Stream Deck (various models), RFID/NFC reader, WebUI, MCP, CLI, later displays, rotary knobs,
  GPIO buttons, ESP32; declares its capabilities (section 5.5).
- **Tile** – the visual representation of an action on a surface: icon, label, badges, live state.
- **Action** – what a press or a card tap does: navigate, play, control, speak, call HTTP, …
- **Widget** – a tile with live content: clock, now playing, remaining limit, series progress, …
- **Service** – shared capabilities available to actions, rules and plugins: text-to-speech, announcements on an
  output, now-playing state, listening progress, history, notifications (A-7).
- **Behaviour (Policy)** – what happens when entering an item, what plays next, autoplay, series mode; set as a
  cascade (section 5.6).
- **Rule** – trigger → conditions → actions, with a scope (section 5.9).
- **Profile** – *who is listening*: attached screens, rules, limits, progress, history and settings (e.g. "Mia",
  "Dad", "Grandparents", "Party"); public or private (section 5.10).
- **User** – *who manages*: a WebUI/API/MCP account with a role (administrator, member, guest). A listener has a
  profile and needs no account.
- **Playback session** – what is currently playing on an output or output group, with an owner (the profile that
  started it), state and the ability to resume after a takeover (section 5.11).
- **Node** – one Jukelet instance on one device; several nodes can form one household (section 5.17).

The model MUST separate: *what* (item), *how it looks* (tile), *what it does* (action + behaviour), *where it plays*
(output), *who is listening* (profile) and *who manages* (user).

## 5. Functional requirements

### 5.1 Content sources
- **F-SRC-1** Spotify: search, library, artists, albums, playlists, podcasts, audiobooks, favourites **[1.0]**.
- **F-SRC-2** Local files and folders: scanning, tags, embedded cover art, watching for changes **[1.0]**.
- **F-SRC-3** Radio streams: HTTP/HTTPS, HLS, ICY metadata, a radio-browser style directory **[1.0]**.
- **F-SRC-4** Further sources as plugins: RSS podcasts, SoundCloud, YouTube Music, Tidal, Jellyfin/Plex/Subsonic;
  assess which are technically feasible (section 11) **[arch]**.
- **F-SRC-5** One browse, search and metadata model independent of the provider **[1.0]**.
- **F-SRC-6** Overriding provider metadata (name, icon, hiding an entry) without copying the whole item **[1.0]**.
- **F-SRC-7** New artist albums and new podcast episodes appear automatically, with a "new" badge **[arch]**.

### 5.2 Collections and content packs
- **F-COL-1** Static and smart collections (rules: latest episodes, random files from a folder, recently played,
  most played by the profile, a profile's favourites) **[1.0]**.
- **F-COL-2** Content packs: screens + icons + series + behaviour settings, for export, sharing by URL and import
  (e.g. "Polish radio", "Classic fairy tales"). A pack is data, not code – it needs no plugin permissions; its plugin
  dependencies are declared and checked before import **[1.0]**. A community pack catalogue **[arch]**.
- **F-COL-3** On import, a pack is checked for content availability (track unavailable in the user's country,
  missing file, dead station), and the import shows which profiles it will be attached to. Packs are versioned;
  an update keeps the user's local changes and shows the differences before applying **[1.0]**.

### 5.3 Exploring the catalogue from the physical device
- **F-EXP-1** Browsing a source's whole catalogue (primarily Spotify) directly on the physical device, without a
  phone: dynamic screens from a category tree, e.g. Music → Rock → Alternative rock → artists in this category →
  the artist's albums → tracks **[1.0]**.
- **F-EXP-2** Artists in a category: a paged list, sorted (popularity, alphabet), with cover art loading in the
  background; from an artist on to albums, tracks and "more like this" if the source provides it **[1.0]**.
- **F-EXP-3** The category tree comes from an exchangeable provider: the source's API, an own definition in the
  configuration, or a pack with a community genre dictionary; it works even when the source does not expose
  categories directly (section 11) **[1.0]**.
- **F-EXP-4** Search on the device without a keyboard: a letter screen (A–Z including Polish letters), narrowing the
  results after each letter, results as tiles; on small devices letters are grouped ("ABC", "DEF"); additionally
  typing on a phone with results on the device, and a command via MCP **[1.0]**; voice search **[arch]**.
- **F-EXP-5** Searching for artists within a chosen category (e.g. "alternative rock" + letter "R") **[1.0]**.
- **F-EXP-6** From anywhere in exploration an item can be pinned to a screen from the library (long press in a
  profile with that permission, WebUI, MCP); the position follows F-SCR-4 **[1.0]**.
- **F-EXP-7** Exploration is governed by the profile: it can be disabled, limited to chosen branches, protected by
  a PIN or filtered for explicit content **[1.0]**.
- **F-EXP-8** The mechanism is shared by every source with a browse tree (Spotify, files, radio, Jellyfin, …)
  **[1.0]**.
- **F-EXP-9** Moving between exploration screens shows tiles with labels immediately, cover art follows in the
  background; previous screens are cached and going back is instant **[1.0]**.

### 5.4 Audio outputs
- **F-OUT-0** An output is an abstraction with declared capabilities (queue, seek, volume, grouping, accepted item
  forms, now-playing metadata, audible state, announcements). The core and UI use only capabilities, never the
  device type **[1.0]**.
- **F-OUT-1** Sonos / IKEA Symfonisk as the first reference network speaker implementation **[1.0]**.
- **F-OUT-2** UPnP/DLNA renderer, Chromecast, AirPlay, Snapcast as plugins **[arch]**.
- **F-OUT-3** Controlling any Spotify Connect device through the Web API **[1.0]**.
- **F-OUT-4** The device's own audio output (jack, HDMI, USB DAC, I2S) **[1.0]**; the device as a Spotify Connect
  receiver (e.g. librespot, cspot on ESP32) **[arch]**.
- **F-OUT-5** The source × output compatibility matrix follows from A-10 and is explicit (e.g. a local file on
  Spotify Connect is impossible); UI and MCP hide or mark impossible combinations instead of failing on press
  **[1.0]**.
- **F-OUT-6** Several outputs at once; a profile, screen or surface can have a default output **[1.0]**.
- **F-OUT-7** Announcements (a short sound or speech over playback) with a chain of strategies: native announcement →
  ducking → pause, announce, resume with state restore → only when silent. After an announcement playback returns
  to the previous state (track, position, queue, volume; radio – reconnecting to the stream) **[1.0]**.

### 5.5 Control surfaces
- **F-CS-1** Stream Deck: Mini, MK.2, XL, Plus (knobs, touch strip) **[1.0]**; Neo, Pedal **[arch]**. The layout
  adapts to the number and kind of controls (F-SCR-2).
- **F-CS-2** A surface abstraction with declared capabilities (number of keys, display per key, knobs, card removal
  detection) **[1.0]**; further devices: displays, e-ink, touch panels, GPIO buttons (e.g. arcade buttons), rotary
  encoders, ESP32 **[arch]**.
- **F-CS-3** Several surfaces at once, each with its own screen and navigation or synchronised (configurable)
  **[1.0]**.
- **F-CS-4** Hot-plug: connecting/disconnecting a device without a restart; automatic recovery after a lost
  connection **[1.0]**.
- **F-CS-5** RFID/NFC cards and figures: tapping a card triggers any action (item, series, scene, screen, switching
  to a public profile, "it's me" – F-PRF-11); in the panel "assign card" = tap the card and choose an action.
  Removing a card pauses only on readers that detect removal; tapping the same card again within N minutes resumes;
  an unknown card gives feedback, and the panel lists recently read cards for assignment. Card assignments are
  configuration and are global: a card means the same on every device and in every profile, and the profile's
  restrictions still apply (a story card does not bypass the limit) **[1.0]**.
- **F-CS-6** Night mode for surfaces: dimming on a schedule, screen saver after inactivity, waking on touch without
  triggering the action **[1.0]**.
- **F-CS-7** Simplified mode (for seniors and for listeners who cannot read): a few large tiles (keys merged into
  larger areas), no navigation, no accidental leaving of the screen **[arch]**.
- **F-CS-8** Every surface has an active profile (section 5.10) that determines its screens, limits and permissions
  **[1.0]**.

### 5.6 Tiles, screens and behaviours
- **F-TILE-1** Icon sources: provider (cover art, artist photo), emoji/UTF-8, local image, remote image (URL, cached
  with TTL), built-in set, generated icons (e.g. SVG) **[1.0]**.
- **F-TILE-2** Labels with full Unicode support (Polish diacritics, multi-codepoint emoji), automatic truncation and
  scrolling **[1.0]**.
- **F-TILE-3** State badges (limit, unavailable, favourite, loading, offline, new, series progress, max) as one shared
  mechanism, available to plugins **[1.0]**.
- **F-TILE-4** One renderer for all surfaces; a tile looks the same on a Stream Deck and in the WebUI **[1.0]**.
- **F-TILE-5** Themes (colours, fonts, frame style): a global theme **[1.0]**; per-profile, per-screen and per-tile
  themes **[arch]**.
- **F-SCR-1** Screens and collections are defined once (a library) and attached to many profiles; a profile can hide
  or override a screen. A change to a shared screen applies everywhere it is used, and the panel shows where that is
  **[1.0]**.
- **F-SCR-2** Screen layout: automatic (a sorted list, flowed and paged by the device's number of keys) or fixed
  (a grid); a fixed layout can have variants for device classes (e.g. 6 / 15 / 32 keys), and without a variant for a
  given device it falls back to automatic. The same screen works on a Mini and an XL **[1.0]**.
- **F-SCR-3** Fixed slots: layout templates inherited global → profile → screen reserve positions for tiles shown on
  every screen (back, home, "what's this song", volume, active profile); a screen can opt out **[1.0]**.
- **F-SCR-4** Placement rules for a new tile (at the end, alphabetically, first free slot, a given position), shared
  by the panel, MCP and pinning from exploration **[1.0]**.
- **F-BEH-1** Behaviours are set as a cascade: global → item type → profile → screen/collection → specific item.
  The panel, API and MCP show the effective value and the level it comes from **[1.0]**.
- **F-BEH-2** Behaviours cover at least: what happens when entering an album (track list or playback), an artist
  (autoplay / navigation / both, album and top-track sections), a playlist and a podcast; what plays next (`none` /
  `album` / `artist` / `group` / next series episode / shuffle / custom rule); sorting and filtering lists; hiding
  entries (e.g. intros); overriding provider names and icons **[1.0]**.
- **F-BEH-3** The same cascade applies to dynamic screens (exploration): default behaviours by item type **[1.0]**.
- **F-BEH-4** Plugins register their own behaviours in the same cascade **[1.0]**.

### 5.7 Series and listening progress
- **F-PRG-1** Listening progress (position within an item, finished items) stored locally per item and profile,
  regardless of the source: audiobooks, podcast episodes, ordinary Spotify tracks, local files **[1.0]**.
- **F-PRG-2** Series: an ordered list of seasons and episodes built from any items (e.g. 70 episodes of a children's
  show spread over several Spotify albums as ordinary tracks), with manual correction of order, names and hidden
  entries **[1.0]**.
- **F-PRG-3** A "continue series" tile: the listener presses one button and hears the right episode. Modes, chosen per
  series or globally **[1.0]**:
  - *resume* – from the last position of the interrupted episode;
  - *next* – from the start of the first unfinished episode;
  - *unlock* – only episodes up to the first unfinished one are visible and playable (no skipping ahead, no
    spoilers); optionally an unlock pace (e.g. at most 1 new episode per day).
- **F-PRG-4** Configurable definition of "finished" (e.g. 90 % listened, or all but the last N seconds) **[1.0]**.
- **F-PRG-5** A member or an administrator sees and edits progress (mark as finished, step back, restart a series)
  **[1.0]**.
- **F-PRG-6** Progress covers only playback started by Jukelet. When another client takes over (e.g. someone changes
  the track in the Spotify app), Jukelet stops tracking progress for that item and stores the last known position
  **[1.0]**.
- **F-PRG-7** A progress badge on the series tile (e.g. "12/70") and on episode tiles (finished / in progress)
  **[1.0]**.
- **F-PRG-8** A series is created automatically from the source's structure (an artist's albums, a playlist, a
  podcast, a folder), ordered by album and track number or by a title pattern ("S01E03", "Episode 12"), then
  corrected manually; also via MCP ("make a series from show X"). New episodes at the source are appended
  **[1.0]**.
- **F-PRG-9** Interruptions caused by Jukelet itself (an announcement, a block message) are not takeovers: they do not
  stop progress tracking and are not recorded in history or limits **[1.0]**.
- **F-PRG-10** Only what was paused goes on from where it was left: play/pause, or the paused item pressed again,
  also after the output let go of it while it was paused. Any other play starts from the beginning, unless the
  container it was listed from (a folder, an album, a playlist, a podcast or a collection), a container that one is
  kept in, the type series, or the screen it was pressed on, is set to resume where the listener left it. Next and the
  queue going on keep to what the press decided. Progress is kept either way **[1.0]**.

### 5.8 Actions, widgets and services
- **F-ACT-1** Navigation: enter an item, back, home, paging, jump to a screen **[1.0]**.
- **F-ACT-2** Playback: item, queue, shuffle, continue series (section 5.7) **[1.0]**.
- **F-ACT-3** Control: play/pause, next/previous, volume (capped – F-RULE-3), mute, seek, favourite, output selection,
  "oops" (return to the previous track and position after an accidental press) **[1.0]**.
- **F-ACT-4** HTTP actions (method, headers, body, secrets from the secret store), incoming webhooks **[1.0]**.
- **F-ACT-5** Scenes / macros: a sequence of actions (e.g. "good night": dim the light, play lullabies, stop in
  20 min) **[1.0]**.
- **F-ACT-6** Live widgets: clock, timer, now playing, remaining limit, series progress, active profile, player state;
  widgets from plugins **[1.0]**.
- **F-ACT-7** Different actions for short, long and double press and for knob rotation **[1.0]**.
- **F-ACT-8** "What's this song?": text-to-speech says the artist and title of the current track through an
  announcement (F-OUT-7), also for radio (ICY metadata / station API; when missing – a message) **[1.0]**; a song
  recognition plugin **[arch]**.
- **F-ACT-9** "What's this?": a long press on a tile speaks its name (for listeners who cannot read and for people
  with low vision) without triggering the action **[1.0]**.
- **F-ACT-10** "Magic button" architecture: speaking and informational actions are composed from services (A-7)
  without core changes. Examples to validate the API: "what time is it", "how many stories are left today",
  "what's the weather", "random story", "what played last", "who is listening", "good night". Spoken texts are
  translatable templates **[1.0]**.
- **F-ACT-11** Text-to-speech as an exchangeable provider: local (e.g. Piper), system voice, cloud, pre-generated
  recordings; cached utterances; voice and language per profile **[1.0]**.
- **F-ACT-12** Home Assistant and MQTT as first-class integrations: Jukelet exposed as entities (player, buttons,
  active profile, limits, progress), Jukelet events as HA triggers, HA actions as tile actions; MQTT discovery
  **[1.0]**.
- **F-ACT-13** Party mode: guests scan a QR code and add songs to the queue from their phones, with limits (songs per
  guest, explicit filter, host approval) **[arch]**.

### 5.9 Rules, limits and restrictions
- **F-RULE-0** One rule engine: trigger (time, press, card, playback event, profile change, webhook, HA/MQTT entity) →
  conditions (profile, time of day, state, counters) → actions. A rule has a scope: global, output, surface or
  profile (F-SES-3). Limits, schedules, scenes, quiet hours, the sleep timer and series unlocking are rules or ready
  rule templates; plugins add triggers, conditions and actions **[1.0]**.
- **F-RULE-1** Limits: number of stories/tracks, listening time, per category, per profile, with a grace period
  (the PoC story limit as a rule template). A limit rule defines whether automatically started items count ("what
  plays next", next series episode); once the limit is reached the current item plays to the end and the next one
  does not start. An item taken over by someone within the grace period is not counted **[1.0]**.
- **F-RULE-2** Sleep timer with fade-out (counted from start, from the last press, or from a time set in a rule),
  quiet hours, schedules (alarm, lullabies at 8 pm), lower volume in the evening, automatic switch to a public
  profile at a given time **[1.0]**.
- **F-RULE-3** The volume limit applies to physical control surfaces and their profiles; it does not restrict users
  in WebUI/MCP or other apps controlling the speaker. The limit can depend on the time of day. Optionally, as an
  explicit choice, enforcing the limit on the output (restoring it after an external change) **[1.0]**.
- **F-RULE-4** Locks: explicit content filter; screens and exploration requiring a PIN (F-PRF-10) **[1.0]**.
- **F-RULE-5** Every lock and every reached limit (volume, number of stories, time) gives feedback, visual and
  optionally spoken, understandable without reading – never no reaction at all (e.g. a "max" badge on the
  volume tile, 🌙 on a closed category) **[1.0]**.
- **F-RULE-6** Rule execution log **[1.0]**; rule preview and simulation ("what would happen at 8:05 pm for profile
  Mia") **[arch]**.
- **F-RULE-7** Rules distinguish a one-off action (at 8 pm set volume to 20 %) from a standing restriction (from 8 pm
  to 7 am at most 25 %). Anyone can later change a one-off action within their own limits; a standing restriction can
  be overridden only by an authorised user, who is asked in WebUI/MCP "override until …?", and the override is
  recorded in the audit log **[1.0]**.

### 5.10 Profiles and users
- **F-PRF-1** Profiles are created, edited and deleted in the WebUI (and via API/MCP per F-MCP-1); a profile can be
  cloned and created from a template (child, adult, senior, party) **[1.0]**.
- **F-PRF-2** Switching the active profile from every interface: the physical device (profile tile/screen, RFID card),
  WebUI, API, MCP; also by a rule (F-RULE-2) **[1.0]**.
- **F-PRF-3** A **private** profile never appears on physical devices and cannot be enabled from a device (tile,
  card) or by a rule; only a signed-in user with the permission enables it, from WebUI, API or MCP. Switching from a
  private profile back to a public one is possible on the device if the private profile allows it **[1.0]**.
- **F-PRF-4** A public profile can require a PIN when switched to from a device (e.g. from "Mia" to "Leo")
  **[1.0]**.
- **F-PRF-5** The active profile is assigned to a surface (or a group of surfaces) – "Mia" in her room,
  "Family" in the living room; WebUI/API/MCP switches the profile of a chosen surface. Shared outputs: section 5.11
  **[1.0]**.
- **F-PRF-6** Profile scope: attached screens (F-SCR-1), theme, default output, rules and limits, volume limit,
  content filter, exploration permissions, TTS voice, progress, history, statistics settings, session protection
  (F-SES-4) **[1.0]**.
- **F-PRF-7** The active profile is visible (device widget, WebUI, HA entity) and available as a rule condition
  **[1.0]**.
- **F-PRF-8** Every surface has a default profile and returns to it after inactivity or at a set time. For private
  profiles the return is mandatory and on by default (e.g. after 30 min) – otherwise a listener would get a device
  with no limits whenever a user forgets to switch back **[1.0]**.
- **F-PRF-9** For every surface, the public profiles selectable on it are configured **[1.0]**.
- **F-PRF-10** PIN on the device: a digit screen adapted to the number of keys, lockout after several failed attempts;
  the RFID card of a member or an administrator can replace the PIN **[1.0]**.
- **F-PRF-11** Jukelet knows the surface's profile, not the person. On a shared device a listener identifies themselves
  with an "it's me" card or a profile tile; otherwise they listen in the surface's profile (e.g. "Family"), and
  limits and progress count towards it **[1.0]**.
- **F-USR-1** Users (WebUI/API/MCP accounts) with roles: administrator, member, guest (ADR 0036);
  permissions define, among others, who changes limits, who sees which profiles' history, who enables private
  profiles, who overrides standing restrictions, who installs plugins **[1.0]**.
- **F-USR-2** API/MCP tokens bound to a user and a permission scope; revocable **[1.0]**.

### 5.11 Shared outputs and playback sessions (initial model – to be validated)

Problem: several surfaces with different profiles control the same output (Mia from her Stream Deck, Dad from his
phone, a rule at 8 pm). Below is the proposed default model; it must be checked against the scenarios (section 10,
plus own edge cases) and improved or replaced in an ADR.

- **F-SES-1** Playback session: all playback on an output (or output group) belongs to a session owned by the profile
  that started it. Progress, history and limit counters go to the session owner, not to a profile that only paused or
  changed the volume **[1.0]**.
- **F-SES-2** Restrictions are evaluated on the side of whoever acts: every command (play, louder, next) checks the
  profile of the surface or the permissions of the user it came from. Mia cannot start content blocked for her even
  while Dad's music is playing; her "louder" stops at her limit, "quieter" and "pause" always work **[1.0]**.
- **F-SES-3** Output rules (e.g. quiet hours in a bedroom, the speaker's maximum volume) apply to everyone
  playing on that output, including private profiles. When restrictions conflict, the stricter one wins; a standing
  restriction can be overridden only per F-RULE-7 **[1.0]**.
- **F-SES-4** Takeover: by default a new playback action takes over the output. A profile can have a protected
  session – others can then only lower the volume or pause, and a takeover attempt gives feedback (F-RULE-5)
  **[1.0]**.
- **F-SES-5** A taken-over session is remembered; its owner can resume it ("back to mine"), and the progress of the
  interrupted item is stored as on an ordinary pause **[1.0]**.
- **F-SES-6** A surface shows whose session is playing on its output (e.g. a profile badge on the now-playing tile).
  For a private profile it shows "another profile" instead of the name; track metadata is visible, since the track
  can be heard anyway **[1.0]**.
- **F-SES-7** Output groups (e.g. grouped Sonos speakers): decide how output rules combine within a group (proposal:
  the strictest applies) and what happens to sessions when groups are joined and split **[1.0]**.

### 5.12 Statistics and history
- **F-STAT-1** Collecting history and statistics is an option enabled globally and per profile; the data stays on
  the device **[1.0]**.
- **F-STAT-2** Listening history: what, when, for how long, in which profile, from which surface (tile, card, WebUI,
  MCP, rule), finished or not. With statistics enabled, interaction events are recorded too (presses, blocked
  attempts, card reads, browsed categories) – F-STAT-3 is impossible without them **[1.0]**.
- **F-STAT-3** Statistics: daily/weekly listening time, most played items, artists and series, time-of-day
  distribution, limit usage and blocked attempts, unused tiles and cards, most browsed exploration categories. From
  the statistics dashboard one can go straight to editing or removing a given tile **[1.0]**.
- **F-STAT-4** Statistics and history are viewed only in the WebUI (a dashboard) and retrieved via API and MCP
  ("what did Mia listen to this week?"); they are not shown on physical devices **[1.0]**. The history service and its
  access permission (F-PLG-3) let the community add tiles or HA entities with this data as plugins **[arch]**.
  History-based collections ("recently played") are navigation, not statistics – they work on the device.
- **F-STAT-5** Configurable retention (e.g. details for 90 days, aggregates afterwards), manual deletion of a profile's
  history or a period, export (CSV/JSON) **[1.0]**.
- **F-STAT-6** A "no history" mode for a profile (e.g. a private profile). Features that depend on history
  ("recently played", "most played" collections, the "what played last" button) then show a clear state instead of
  an error **[1.0]**.
- **F-STAT-7** History and statistics are user state (F-CFG-7), not configuration; access is controlled by user
  permissions (F-USR-1) **[1.0]**.

### 5.13 WebUI and admin panel
- **F-WEB-1** A browser remote (also on phones, PWA) mirroring the control surface **[1.0]**.
- **F-WEB-2** Admin panel: drag-and-drop screen editor, search and exploration of items, live tile preview,
  management of outputs, surfaces, cards, series, plugins, packs, rules, profiles, users, statistics **[1.0]**.
- **F-WEB-3** First-run wizard: Spotify account, output, device, first profiles, a sample screen or pack **[1.0]**.
- **F-WEB-4** Event log and diagnostics (device and connection state, recent errors) understandable to a
  non-technical user **[1.0]**.
- **F-WEB-5** Multilingual interface (at least EN and PL from the start), accessible (WCAG 2.2 AA) **[1.0]**.
- **F-WEB-6** A QR code on the control surface opening the WebUI (remote, panel) **[1.0]**; party mode via QR
  (F-ACT-13) **[arch]**.

### 5.14 MCP server
- **F-MCP-1** Parity with the admin panel: everything doable in the panel is doable via MCP (both use the same
  application API – A-3), within the permissions of the token's user **[1.0]**.
- **F-MCP-2** Control: pressing a tile, playback, volume, profile switching, reading the state and what is on screen
  **[1.0]**.
- **F-MCP-3** Natural-language commands decomposed into tools, e.g. "add the Beatles to music": search → resolve
  ambiguity → propose screen, position (F-SCR-4) and look → show a preview → apply → allow undo. Also: "make a series
  from show X", "Mia may listen to at most 3 stories a day", "what did Mia listen to this week?", "switch the living
  room to my profile" **[1.0]**.
- **F-MCP-4** MCP resources: configuration, configuration schema, source catalogue, playback state, profiles,
  progress, statistics – subject to permissions **[1.0]**.
- **F-MCP-5** Security: authentication, permission scopes (read / control / administration), destructive operations
  require confirmation, every change goes to the audit log and can be undone **[1.0]**.
- **F-MCP-6** Local (stdio) and network (Streamable HTTP) transports; compliance with the current MCP specification
  **[1.0]**.

### 5.15 Configuration and state
- **F-CFG-1** Configuration changes without a restart (panel, MCP, API, CLI, file edit) – applied atomically,
  validated before applying, screens redrawn immediately **[1.0]**.
- **F-CFG-2** A versioned, published configuration schema (JSON Schema) with migrations between versions; completion
  and validation in editors (e.g. VS Code) **[1.0]**.
- **F-CFG-3** Change history with undo; export/import; backups **[1.0]**.
- **F-CFG-4** Configuration as code for advanced users (a readable text file) – decide in an ADR how this coexists
  with editing from the panel and MCP (single source of truth, conflicts, comments in the file) **[1.0]**.
- **F-CFG-5** Importer for the PoC configuration (`config.yaml`) **[1.0]**.
- **F-CFG-6** Secrets (tokens, passwords) kept apart from configuration, never included in exports, packs or logs
  **[1.0]**.
- **F-CFG-7** User state (progress, limit counters, history, statistics, active profiles, card reads, remembered
  sessions) kept apart from configuration, with its own backup and export **[1.0]**.
- **F-CFG-8** CLI for advanced users: all API operations, scripting, export/import, diagnostics **[1.0]**.
- **F-CFG-9** Remote management without a project cloud: a device subscribes to a configuration (or pack) at a given
  URL (own server, repository, a file in the family's cloud storage), checks it periodically, verifies it (checksum
  or signature), validates and applies it without a restart; on error it keeps the previous version. Same format and
  update mechanism as packs (F-COL-3), so local changes are kept. Secrets never come from the URL – they are set on the
  device. Use case: the grandparents' Jukelet configured from another home **[arch]**.

### 5.16 Plugins
- **F-PLG-1** Extension points for at least: sources, category tree providers, outputs, control surfaces, actions,
  widgets, services (e.g. TTS), behaviours, rule triggers/conditions/actions, icon sources, MCP tools, panel
  pages/sections, statistics views in the WebUI **[1.0]**.
- **F-PLG-2** A stable, versioned plugin API (semver), compatibility declarations, a deprecation policy **[1.0]**.
- **F-PLG-3** Plugin manifest: permissions (network, files, devices, history access, access to its own secrets in the
  secret store, periodic jobs), own configuration schema, translations, dependencies, supported platform variants
  **[1.0]**.
- **F-PLG-4** Isolation: a failing or hanging plugin does not stop the core; consider WASM (e.g. Component Model /
  WIT, WAMR on ESP32) and/or separate processes with RPC – compare in an ADR (performance, security, author
  ergonomics, ARM, ESP32) **[1.0]**.
- **F-PLG-5** Installing, updating and disabling plugins from the panel without a restart (from a file or URL)
  **[1.0]**; a community plugin catalogue **[arch]**.
- **F-PLG-6** SDK, plugin project template, example plugins, contract tests and simulators that authors run locally
  **[1.0]**.

### 5.17 Multiple nodes
- **F-NODE-1** Several nodes in one home (e.g. an ESP32 in a bedroom, a Raspberry Pi in the living room) form
  one system: shared profiles, progress, limits, history and packs; each node has its own surfaces and outputs
  **[arch]**.
- **F-NODE-2** A node keeps working when others are unavailable; synchronisation on reconnect with conflict
  resolution (e.g. a daily limit counted jointly) **[arch]**.
- **F-NODE-3** The data model, identifiers and events are designed so that F-NODE-1 and F-NODE-2 need no rework
  **[1.0]**.

## 6. Platforms and deployment

- **NF-PLAT-1** Linux x86_64 and ARM64 (Raspberry Pi 4/5), Windows, macOS **[1.0]**; Raspberry Pi Zero 2 W as the
  minimum to verify.
- **NF-PLAT-2** Multi-architecture Docker images; access to USB (Stream Deck, RFID readers) and mDNS/SSDP (output
  discovery) from a container documented and tested **[1.0]**.
- **NF-PLAT-3** A ready Raspberry Pi system image (flash and run) for non-technical users **[1.0]**.
- **NF-PLAT-4** ESP32-S3 and ESP32-P4 after version 1.0 **[arch]**; the core split, language, libraries, data store
  and plugin model MUST allow it from day one (A-4, OSS-4). Two target roles:
  - **standalone Jukelet** (Embedded variant): the same domain and application core as on Linux with a reduced
    capability set (e.g. Stream Deck over USB host, Spotify Web API, Sonos/UPnP, radio, files from an SD card, I2S
    output, RFID, a light WebUI and MCP); P4 as the main target, S3 with fewer capabilities;
  - **satellite** of a Linux node: button panel, display, RFID/NFC reader, audio receiver.
  Propose which features belong to the Embedded variant and which only to Full (e.g. installing plugins at runtime,
  a large image cache, colour emoji from a full font, local TTS, long history and statistics).
- **NF-PLAT-5** One-command installation or a system package; optional automatic updates with rollback; stable /
  beta / nightly release channels **[1.0]**.
- **NF-PLAT-6** Platform variants (Full / Lite / Embedded) follow from the device's declared capabilities, not from
  separate code branches. Configuration can be moved between them; elements unsupported on the target platform are
  listed on import, not silently dropped **[1.0]**.

## 7. Non-functional requirements

- **NF-PERF-1** Feedback after a press < 100 ms; screen transition < 300 ms with a warm cache on a Raspberry Pi 4.
  Propose budgets for each platform variant and how to measure them in CI **[1.0]**.
- **NF-PERF-2** A household may build a very large catalogue of its own: hundreds of thousands of items placed on
  screens, in collections and in series. What using the jukebox costs (requests to services, a start, a press, a
  screen change, memory) does not grow with the size of that catalogue, up to at least several hundred thousand
  items. The owner on 2026-12-08: "Docelowo chcemy pozwolić użytkownikowi stworzyć sobie bardzo duży katalog
  utworów, nawet liczący setki tysięcy pozycji" (eventually we want to let the user build a very large catalogue of
  tracks, even of hundreds of thousands of items). The budgets are the owner's to set **[arch]**.
- **NF-OFF-1** Without internet everything that does not need it keeps working: local files, navigation and library
  screens, rules, limits, the clock, voice messages (cached, pre-recorded or from local TTS), controlling outputs on
  the local network, WebUI, MCP on the LAN **[1.0]**.
- **NF-OFF-2** Tiles that need the network get an "offline" badge and give feedback on press (F-RULE-5) instead of
  staying silent or showing the hourglass until the timeout **[1.0]**.
- **NF-OFF-3** Metadata and cover art of library screens are kept in a persistent cache, so they look the same
  offline; exploration screens show what is cached, marked as such **[1.0]**.
- **NF-OFF-4** Time without internet: a Raspberry Pi has no RTC, while daily limits and schedules depend on the date.
  Time sources in order (LAN NTP, Home Assistant, RTC module, last known time) and rule behaviour when the time is
  uncertain must be defined – a limit must not "reset" after a restart without network **[1.0]**.
- **NF-OFF-5** Network recovery is detected automatically; tiles and playback come back without a restart **[1.0]**.
- **NF-OFF-6** Downloading content that may be stored (RSS podcast episodes, own files from other sources) for
  offline listening **[arch]**.
- **NF-OFF-7** The WebUI loads nothing from the internet (fonts, scripts, icons from a CDN); everything is served by
  the device **[1.0]**.
- **NF-REL-1** Runs for months without a restart; self-healing connections to devices, outputs and APIs **[1.0]**.
- **NF-REL-2** User state survives power loss (Raspberry Pis and ESP32s get unplugged); interruption-safe writes,
  limited SD card / flash wear **[1.0]**.
- **NF-SEC-1** Threat model (home network, guests on the LAN, children, a malicious plugin or pack, viewing another
  profile's history, a subscribed configuration URL). Authentication for the panel and API, roles, a practical
  approach to HTTPS on the LAN, CSRF protection, security updates **[1.0]**.
- **NF-PRIV-1** Privacy by default: history and statistics are local, can be disabled and deleted, visible only to
  authorised users; a private profile leaves no traces on physical devices **[1.0]**.
- **NF-OBS-1** Structured logs, metrics, event tracing; diagnostics available in the panel without SSH; crash
  reporting only with consent (opt-in) **[1.0]**.
- **NF-OBS-2** The node's log follows each press, a line a step, each line with its date and time: the gesture, the key
  and what it showed, or that the press did nothing because the key no longer stood for what it showed; what the node
  decided; what the output was handed and what it answered; and every change the output reported of the request,
  including reports it set aside and why. A detailed level, switched on when the node starts, adds each key going down
  and up, each position, each request of the media listener, and each command sent to a network speaker or a service's
  player with each change seen in its state; a line of a speaker or a player names the output's device and says when
  what it tells of happened, which may be earlier than the time it is written with. No line holds the sign-in data of an
  address (F-CFG-6): the name and password before its host, its query, and a segment of its path shaped as a token are
  left out or cut, in every address of a line. A token of another shape, or a secret written as plain text outside an
  address (a `Bearer` header, a `token=` in a sentence), is not recognised; the limits are listed in row F5 of
  `docs/plan-0.4.md`. No line says which keys of a PIN's screen were pressed. The commands run by hand (`pin`, `hook`,
  `secret`, `query` and a usage error) tell the terminal at once, without a time and outside the node's log, and show an
  address in a problem as the log does **[1.0]**.
- **NF-I18N-1** All user-facing texts (including TTS utterances and category names) are translatable; documentation
  and code are in English **[1.0]**.
- **NF-TEST-1** Test pyramid: dependency-free domain tests, contract tests for every plugin type, simulators of
  devices, outputs and sources (tests without hardware and accounts), WebUI E2E tests, real-hardware tests in a
  separate pipeline **[1.0]**.
- **NF-TEST-2** Visual tests of the tile renderer: comparison with reference images (Polish diacritics, emoji, badges,
  long labels) on every platform variant, with a diff preview in PRs **[1.0]**.
- **NF-DEV-1** Demo mode without accounts or hardware: a virtual Stream Deck in the browser, a simulated output,
  public-domain content, a sample category tree. A contributor runs the project with one command and can fix a bug in
  any layer **[1.0]**.

## 8. Architecture expectations

- **A-1** Layer boundaries (domain, application, ports, adapters/plugins) enforced by tooling, not only by convention.
- **A-2** An event-driven core: one event and state bus used by all surfaces (Stream Deck, readers, WebUI, MCP, HA),
  so they are always in sync; the same bus feeds history and statistics.
- **A-3** One application API (commands + queries + event subscriptions); the panel, MCP, CLI, HA and the public API
  are its clients. The public API is documented (OpenAPI/AsyncAPI) and versioned. Every call carries its context:
  the user or the surface, and the active profile.
- **A-4** The choice of language and stack for the core, plugins and WebUI is justified in an ADR comparing at least
  2–3 options (e.g. Rust, Go, Python, TypeScript) on: portability of the core to ESP32-S3/P4, ARM, availability of
  libraries (Stream Deck, Sonos, UPnP, audio, TTS), plugin model, ease of community contribution, longevity.
- **A-5** Data persistence (configuration, user state, history, statistics, cache) – the choice of store is
  justified, with migrations, and works in the Embedded variant too.
- **A-6** Every external API integration sits behind a port with rate limiting, retries, caching and handling of API
  changes.
- **A-7** Services (TTS, announcements, progress, limits, history, now playing, time) are ports available to actions,
  rules and plugins through the same API – a new "magic button" is configuration or a small plugin, not a core change.
- **A-8** Stable, provider-independent identifiers for items (an item may change its ID at the provider, a series may
  span several providers) and for tiles, screens, cards, profiles and sessions – progress, history, statistics,
  packs, the audit log and undo refer to them.
- **A-9** Dynamic (exploration) and library screens share one model of screen, layout, navigation, behaviours and
  rendering; they differ only in their content provider.
- **A-10** Playback resolution: a source offers an item in one or more forms (provider URI, HTTP stream URL, local
  file, a stream needing a proxy), an output declares what it accepts, and the core picks a matching pair or uses a
  proxy service (a media server as in the PoC, possibly transcoding). A new source needs no change in any output and
  vice versa.

## 9. Open source standards

- **OSS-1** The licence is chosen later, but before the repository becomes public (without a licence the code is not
  open source). Until then, no dependencies are added that would force the licence choice or conflict with each other.
- **OSS-2** README, CONTRIBUTING, CODE_OF_CONDUCT, SECURITY (vulnerability reporting), GOVERNANCE, MAINTAINERS,
  issue/PR templates, CHANGELOG.
- **OSS-3** Semver, Conventional Commits, automated releases with a changelog generated from commits, signed releases,
  SBOM, dependency and secret scanning; OpenSSF Scorecard / Best Practices Badge as a goal.
- **OSS-4** CI on all target architectures, reproducible builds, multi-architecture images. From day one CI checks
  that the portable part of the core compiles for the ESP32 target (without firmware), so portability does not
  silently erode before the Embedded variant; the full firmware build from its introduction.
- **OSS-5** Documentation as a website (user, administrator, plugin author, core contributor), recipes ("how to …"),
  ADRs in the repository, a "first contribution" guide, labelled "good first issue"s.
- **OSS-6** Repository structure decided in an ADR (monorepo vs several repositories: core, SDK, official plugins,
  firmware, packs, documentation).
- **OSS-7** A hardware compatibility list (outputs, surfaces, RFID readers, ESP32 boards, hosts) maintained by the
  community, with levels "supported" / "reported by the community" / "does not work".

## 10. Reference scenarios

They are used to check that the domain model and the API support the requirements. Scenarios that rely on [arch]
requirements check the model only, not the scope of version 1.0.

1. Mia presses "Fireman Sam" and hears exactly the episode (out of 70) that comes next.
2. Mia taps a dinosaur card; her favourite song plays; removing the card pauses it.
3. During radio Mia presses "what's this song?"; the speaker says the artist and title and returns to the radio.
4. At 8 pm the volume drops (a one-off action), the device's profile switches to "Evening" with lullabies only,
   20 minutes after the last press the music fades out; a member in the WebUI can still turn it up.
5. A user tells an AI assistant on their phone "add the Beatles to music" and soon sees a new tile.
6. A music explorer on a Stream Deck goes Music → Jazz → Bebop, picks the letter "M", finds Thelonious Monk, listens to
   an album and pins it to a screen – without a phone.
7. Grandparents have 4 large buttons with their favourite radio stations on an ESP32-P4 with no server; a user
   changes the stations from another home by publishing the configuration at a URL ([arch]).
8. Dad enables his private profile from his phone on the living room Stream Deck (his screens, no limits, no
   history); the profile cannot be selected on the device; when leaving, he switches the device back to "Family".
9. Mia tries to switch to her brother's profile on her Stream Deck – she cannot, because it requires a PIN.
10. On Sunday a member checks in the WebUI how long Mia and Leo listened this week and removes three unused tiles
    pointed out by the statistics.
11. A contributor with no Spotify account and no hardware clones the repository, starts demo mode and fixes a bug in
    the renderer.
12. A plugin author adds a new source (e.g. Jellyfin) and a new "magic button" ("what's the weather") without core
    changes.
13. A user imports the "Classic fairy tales" pack; a missing plugin and unavailable tracks are reported before the
    import.
14. Dad is listening to music from his private profile in the living room (from his phone). Mia taps her "it's me"
    card on the living room reader and starts a story: the story takes over the speaker and counts towards Mia's
    limit; Dad picks "back to mine" on his phone, and Mia's story is saved where it stopped. Variant: Dad's session is
    protected – Mia can only turn it down.
15. Dad turned the music up to 60 % from his phone; Mia presses "louder" on her device (limit 35 %) – the volume does
    not change and the tile shows "max"; "quieter" works; at 8 pm the quiet-hours rule of Mia's room turns the
    speaker down regardless of the profile.
16. There is no internet in the evening: lullabies from files play, Spotify tiles show an offline badge, and after a
    Raspberry Pi restart without network the daily story limit still remembers how many stories were played.
17. Dad enabled his private profile on the living room Stream Deck and left; after 30 minutes of inactivity the
    device returns to "Family" with its limits by itself.
18. The same "Stories" screen (34 entries) is attached to Mia's and Leo's profiles and displays correctly on Mia's
    Stream Deck XL and on Leo's Stream Deck Mini; a user adds a new story once and both see it.

## 11. Known technical risks

Legal and licensing questions are out of scope at this stage.

- Spotify Web API: OAuth on a headless device and on ESP32 (redirect URI requirements), rate limits, Premium
  required for playback control; how to make registering one's own app easy for a non-technical user.
- Exploring the Spotify catalogue: which endpoints are available to new apps and in development mode (categories,
  category playlists, recommendations, related artists, artist genres, search with a genre filter, popularity);
  whether a "category → artists" tree can be built from the API or an own genre dictionary is needed; how rate limits
  affect fast browsing from the device.
- Country-dependent availability of Spotify content (packs, series, cards).
- Reading the playback position and detecting a takeover by another client (Spotify Connect, Sonos).
- Announcements on different outputs (Sonos, UPnP, Chromecast, Spotify Connect): what is native, what must be emulated
  (pause and state restore), latency and reliability of restoring.
- Polish TTS: quality and performance of local engines on a Raspberry Pi; mixed-language texts (a Polish voice
  reading English titles); a strategy for ESP32 (TTS on another node, in the cloud, or pre-generated recordings).
- Radio metadata (ICY, station APIs) – how often it is missing.
- Availability of the SoundCloud API and other services to new apps.
- ESP32-S3/P4 resources: memory for JSON responses, TLS, cover art decoding, fonts with Polish diacritics and emoji,
  USB host throughput for a Stream Deck (S3: full-speed, P4: high-speed), connectivity (P4 has no built-in Wi-Fi),
  space for history and statistics.
- RFID/NFC readers: USB (keyboard-like HID), SPI/I2C on ESP32; card types; which readers detect card removal.
- Access to USB/HID and network discovery in Docker and on Windows.
- Time sources without internet and behaviour after a restart without an RTC.
- The cost of maintaining many platforms with a small team – what is "supported" and what is "community".
