# Jukelet – Domain model

> Version 0.1 (draft, 2026-11-29). Refines `requirements.md` section 4 with the decisions in `open-questions.md`.
> The model is conceptual: it names the things the core reasons about and the rules between them. Storage and
> wire formats are decided in the ADRs.

## 1. The six separations

The model keeps six questions apart, as section 4 of the requirements demands. Every concept below answers one.

| Question | Concepts |
|---|---|
| *What* is it? | Item, Series, Collection, Source, Source account |
| *How does it look?* | Screen, Layout, Placement, Tile, Badge, Theme |
| *What does it do?* | Action, Gesture binding, Behaviour, Rule, Service |
| *Where does it play?* | Output, Output group, Playback session |
| *Who is listening?* | Profile, Mode, Station |
| *Who manages?* | User, Role, Token |

## 2. Content and presentation

```mermaid
classDiagram
    direction LR
    class Source { kind; capabilities }
    class SourceAccount { label; authState }
    class Item { id; type; title; contentPolicy }
    class SourceRef { externalId; forms }
    class ItemOverride { name; icon; hidden }
    class Series { mode; finishedRule }
    class SeriesEntry { season; order; hidden }
    class Collection { static or smart }
    class TreeProvider { roots; children }
    class Screen { id; contentProvider }
    class Layout { automatic or fixed; variants }
    class LayoutTemplate { fixedSlots }
    class Placement { position; overrides }
    class Tile { icon; label; badges; liveState }
    class Action { kind; parameters }
    class GestureBinding { gesture }

    Source "1" --> "*" SourceAccount
    Source "1" --> "*" TreeProvider : may provide
    Item "1" --> "1..*" SourceRef : bound to
    SourceRef "*" --> "1" Source
    ItemOverride "*" --> "1" Item
    Series "1" --> "*" SeriesEntry
    SeriesEntry "*" --> "1" Item
    Collection "*" --> "*" Item : selects
    Screen "1" --> "1" Layout
    Screen "*" --> "0..1" LayoutTemplate : inherits slots
    Screen "1" --> "*" Placement : library screens
    Screen "*" --> "0..1" TreeProvider : dynamic screens
    Placement "*" --> "0..1" Item
    Placement "1" --> "1..*" GestureBinding
    GestureBinding "*" --> "1" Action
    Placement ..> Tile : rendered as
```

- **Item** – anything that can be shown or played: artist, album, track, playlist, podcast, episode, station,
  file, folder, collection, series. An item has a Jukelet identifier that never changes (A-8). It is bound to one
  or more **source references**; when a provider changes its identifier, the binding changes and the item does
  not. An item first seen during exploration gets its identifier deterministically from the source kind and
  external identifier, so two nodes that see the same album agree without talking to each other (F-NODE-3).
- **Source reference** – the provider's identifier plus the *playable forms* the source offers for it (provider
  URI, HTTP stream, local file, stream that needs a proxy) (A-10).
- **Content policy** – flags a source attaches to an item: may it be overlapped by other audio, used in an alarm,
  played without visible metadata, cached and for how long (F-OUT-8).
- **Item override** – a changed name, icon or "hidden" mark for an item, stored apart from the item (F-SRC-6).
- **Series** – an ordered list of seasons and entries pointing at items from any source, with a mode (resume, next,
  unlock) and a definition of "finished" (F-PRG-2 to F-PRG-4).
- **Collection** – static (chosen items) or smart (a query: latest episodes, most played by the profile).
- **Tree provider** – supplies a category tree for exploration: from a source's API, from the configuration, or
  from a pack (F-EXP-3).
- **Screen** – a set of tiles with a layout. A *library screen* stores placements; a *dynamic screen* gets its
  content from a provider (a tree node, an item's children, search results). Both use the same layout,
  navigation, behaviours and rendering (A-9).
- **Layout** – automatic (sorted, flowed, paged by the surface's key count) or fixed (a grid, optionally with
  variants per device class). **Layout templates** reserve fixed slots and are inherited global → profile → screen
  (F-SCR-2, F-SCR-3).
- **Placement** – one position on a library screen: an item or a bare action, optional overrides of look and
  behaviour, and gesture bindings.
- **Tile** – the description the renderer draws: icon, label, badges, live state. A tile is computed from the
  placement, the item, the behaviours and the current state; it is never stored. A **widget** is a tile whose
  content changes on its own (clock, now playing, remaining limit).
- **Action** – what a gesture does: navigate, play, control, speak, call HTTP, run a scene. A **gesture binding**
  ties short press, long press, double press, knob turn or card tap to an action or to an **action sequence**
  (F-ACT-7, F-ACT-15, C-02).
- **Action sequence** – an ordered list of actions run by one gesture or one rule, for example "set the volume to
  20, then play the lullabies". A **scene** is an action sequence with a name (F-ACT-5). The semantics are in
  ADR 0009.

## 3. People, places, playback and rules

```mermaid
classDiagram
    direction LR
    class Household
    class Node
    class Station { defaultProfile; selectableProfiles }
    class Surface { kind; capabilities }
    class Card { uid }
    class Profile { public or private; settings }
    class Mode { screens; rules }
    class User { role; actingProfile }
    class Token { scopes }
    class Output { capabilities }
    class OutputGroup
    class PlaybackSession { state; position; queue }
    class Rule { scope; trigger; conditions }
    class Effect { one-off action or standing restriction }
    class Override { until; by }
    class Progress { position; finished }
    class Counter { window; value }

    Household "1" --> "*" Node
    Household "1" --> "*" Profile
    Household "1" --> "*" User
    Node "1" --> "*" Surface
    Node "1" --> "*" Output
    Station "1" --> "1..*" Surface
    Station "*" --> "1" Profile : active
    Station "*" --> "0..1" Mode : active
    Station "*" --> "0..1" Output : default
    Card "*" --> "1" Action : assigned
    User "1" --> "*" Token
    User "*" --> "0..1" Profile : acts as
    OutputGroup "1" --> "1..*" Output
    PlaybackSession "*" --> "1" Output : on output or group
    PlaybackSession "*" --> "0..1" Profile : owner
    Rule "1" --> "1..*" Effect
    Override "*" --> "1" Effect : lifts restriction
    Progress "*" --> "1" Profile
    Progress "*" --> "1" Item
    Counter "*" --> "1" Profile
    Counter "*" --> "1" Rule
```

- **Household** – everything that shares configuration and listener state. One node today; several later (F-NODE).
- **Node** – one Jukelet instance on one device, with its own surfaces and outputs.
- **Surface** – anything that sends input or shows tiles: a Stream Deck, a card reader, a virtual surface in a
  browser, later GPIO buttons or a display. It declares capabilities (keys, display per key, knobs, card removal
  detection) (F-CS-2).
- **Station** – one or more surfaces that act as one place: they share the active profile, the active mode, a
  default output and, if configured, navigation. Every surface belongs to exactly one station; a lone surface is a
  station of one (F-CS-9).
- **Card** – a physical token with an assigned action. Assignments are global (F-CS-5).
- **Profile** – *who is listening*. Holds attached screens, settings in the behaviour cascade, rules, limits,
  the source account to use, and owns progress, counters, favourites and history. Public profiles can be chosen
  on a station; private ones only by an authorised user from the WebUI, API or MCP (F-PRF-3).
- **Mode** – a named overlay on a station or profile that a rule switches on and off: it narrows the visible
  screens and adds rules. A mode never changes who is listening (F-PRF-13).
- **User** – *who manages*: an account with a role (administrator, member, guest). A user may have an **acting
  profile**, which becomes the owner of what the user plays (F-SES-9).
- **Output** – anything that plays sound, with declared capabilities (queue, seek, volume, grouping, accepted
  forms, position reporting, audible-state reporting, announcement strategies) (F-OUT-0). An **output group** is a
  set of outputs that play together.
- **Playback session** – what plays on an output or group. A session started through Jukelet has an owning profile;
  a **foreign session** was started by another app and has none (F-SES-8). States: *starting*, *playing*, *paused*,
  *suspended* (taken over, resumable by the owner), *ended*.
- **Rule** – trigger → conditions → effects, with a scope (global, output, station, profile). An effect is either
  a **one-off action** or a **standing restriction** that holds while its conditions hold. An authorised user can
  lift a restriction with a time-limited **override** (F-RULE-7).
- **Service** – a shared capability for actions, rules and plugins: time, text-to-speech, announcements, now
  playing, progress, limits, history, notifications, templates, HTTP (A-7).
- **Progress**, **counter**, **favourite**, **history entry**, **interaction event** – listener state, always tied to
  a profile.

## 4. Invariants

These hold in every state of the system and are the first domain tests.

1. **Every command has an origin and an owner.** A command comes from a station (acting in its active profile) or
   from a user (acting with their permissions and acting profile) or from a rule. Play commands always name an
   owning profile (F-SES-9).
2. **Restrictions are checked on the acting side; state goes to the owner.** "Louder" is checked against the
   profile of whoever pressed; progress, history and counters go to the session's owner (F-SES-1, F-SES-2).
3. **The stricter restriction wins.** Profile restrictions bind stations in that profile; output restrictions bind
   everyone playing on that output; in a group the strictest member restriction applies (C-01, F-SES-7).
4. **Lowering volume and pausing always work.**
5. **A refusal always produces feedback** on the surface that asked (F-RULE-5).
6. **A private profile is never named or offered on a surface**, in MQTT state or in Home Assistant (C-04).
7. **A mode never changes progress, counters or history ownership** (S-23).
8. **Item restrictions follow the item, not the path**: a locked episode is locked from a tile, a card and search
   alike (C-07).
9. **Interruptions made by Jukelet are not takeovers**: an announcement does not end tracking and is not recorded
   (F-PRG-9).
10. **Nothing started outside Jukelet is recorded** (F-PRG-6, F-SES-8).
11. **The core never branches on a device or service type**, only on declared capabilities (V-6, F-OUT-0).
12. **Time never goes backwards for rules**: counters and schedules use a monotonic household date (NF-OFF-4).

## 5. The behaviour cascade

A behaviour is a named setting with a typed value (for example `on-enter.album = tracklist | play`,
`next = none | album | artist | group | series | shuffle`, `gesture.long-press`). Its effective value is found
along two axes (F-BEH-1; details in the behaviour-cascade ADR):

- **Content axis**: built-in default → item type → collection or screen → item.
- **Audience axis**: household → profile → placement of the item in a screen attached to that profile.

The API returns the effective value together with the level it came from. Plugins register behaviours with a
namespaced key and a schema, and they enter the same cascade (F-BEH-4).

## 6. Data categories

| Category | Contents | Shared between nodes | In exports and packs |
|---|---|---|---|
| Configuration | Sources, outputs, stations, screens, series, collections, cards, profiles, modes, rules, behaviours, plugin settings | Yes | Yes |
| Listener state | Progress, counters, favourites, active profiles and modes, remembered sessions, history, statistics, card reads | Yes (except per-node runtime state) | Own export |
| Identity | Users, credential hashes, tokens | Yes | Never |
| Secrets | Source tokens, API keys, plugin secrets | Per node | Never |
| Cache | Metadata, cover art, rendered tiles, speech | No | No |

## 7. Glossary

Where the requirements use two words for one thing, the first term below is the one used from here on.

| Term | Meaning |
|---|---|
| Acting profile | The profile that owns what a signed-in user plays |
| Action | What a gesture, card or rule does |
| Announcement | A short sound or speech played over or between playback, after which playback returns |
| Badge | A small state mark on a tile (limit, unavailable, offline, new, progress, max, authorisation needed) |
| Behaviour | A named setting resolved through the cascade ("policy" in the requirements) |
| Capability | A declared ability of an output, surface, source or host; the only thing the core may branch on |
| Card | An RFID/NFC token with an assigned action |
| Change set | A validated group of configuration changes applied atomically, recorded and reversible |
| Collection | A static or query-based selection of items |
| Content policy | Flags a source attaches to items that limit how they may be used |
| Control surface, surface | Anything that sends input or shows tiles |
| Foreign session | Playback on an output that Jukelet did not start |
| Household | The scope of shared configuration and listener state |
| Item | Anything that can be shown or played |
| Linked plugin | A plugin built into the binary or firmware |
| Mode | An overlay that narrows screens and adds rules without changing the profile |
| Node | One Jukelet instance on one device |
| Output | Anything that plays sound ("player" in the requirements) |
| Pack | A shareable bundle of configuration: screens, icons, series, behaviours |
| Placement | One tile position on a library screen |
| Platform variant | Full, Lite or Embedded; derived from host capabilities; never called a profile |
| Playable form | One way a source can hand an item to an output |
| Playback session | What plays on an output, with an owner and a state |
| Profile | A listener profile: who is listening |
| Rule | Trigger → conditions → effects, with a scope |
| Sandboxed plugin | A plugin loaded at runtime with manifest permissions |
| Screen | A set of tiles with a layout; library or dynamic |
| Series | An ordered sequence of items with per-profile progress |
| Service | A shared capability offered to actions, rules and plugins |
| Source | Where content comes from ("provider" in the requirements) |
| Source account | One signed-in account at a source |
| Standing restriction | A rule effect that holds while its conditions hold and needs an override to exceed |
| Station | Surfaces that share an active profile, mode and default output |
| Tile | The computed visual of a placement or dynamic entry |
| Tree provider | Supplies a category tree for exploration |
| User | A managing account with a role |
| Virtual surface | A surface shown in a browser |
| Widget | A tile with live content |
