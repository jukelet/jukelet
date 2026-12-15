# Jukelet – Configuration schema (draft)

> Version 0.1 (draft, 2026-11-29). Schema version `1`. Decisions: ADR 0005 (layers and change sets), ADR 0020
> (keys), ADR 0009 to 0016 (the entities). The normative form is a JSON Schema generated from the types in
> `jukelet-core` that a document is read into, `schemas/config.json` (F-CFG-2), to be published with each release.
> This document is the draft of the whole schema, with examples, and describes features that are not built: where the
> two differ, `config.json` holds. Section 10 says what of the draft is built and what is not, and what the node
> checks beyond the shape that `config.json` gives. A node answers its own build's `config.json` to the query
> `config.schema`, whole or one section, and `jukelet config schema` prints it. `schemas/config-layer.json` is the
> lenient form of it for one document of a layer, and `schemas/pack.json` and `pack-manifest.json` those of a content
> pack, as section 10 says ("Layers as built", "Packs as built").

## 1. Documents and layers

- A configuration **document** is YAML restricted to the JSON data model. Every document starts with
  `schema: <version>`.
- A layer (ADR 0005) is a set of documents. A layer may be one file or many; file names carry no meaning, and
  entities of the same type and key in several documents of one layer are an error.
- All top-level sections are maps from a **configuration key** to an entity. Keys are lower-case slugs, immutable,
  unique per section; pack entities are addressed as `<pack>/<key>`.
- An **item identifier** is `itm_` and 26 characters: the first 128 bits of SHA-256 over the source kind, a
  zero byte and the external identifier, as lower-case digits of Crockford's base 32 (ADR 0020). Only this
  spelling is valid; `jukelet-domain` holds the derivation and its test values.
- Editors get completion and validation by pointing at the published schema of one document of a layer,
  `schemas/config-layer.json`, which a file that says part of an entity or removes one follows too:

```yaml
# yaml-language-server: $schema=https://jukelet.org/schema/config/1.json
schema: 1
```

### Merging between layers

| Value | Rule |
|---|---|
| Map | Merged by key, recursively |
| Scalar, list | Replaced by the higher layer |
| `$remove: true` inside an entity or field | Removes what lower layers defined. With other keys beside it, they are all that is left in that place: the map replaces instead of merging |
| Ordered collections (`placements`, `entries`) | Maps with an `order` number; ties are broken by key |

### Top-level sections

| Section | Entity | ADR |
|---|---|---|
| `household` | Name, language, time zone, defaults, theme | – |
| `sources` | Source plugin instances and their accounts | 0015 |
| `outputs` | Output plugin instances, per-device settings, groups | 0014 |
| `stations` | Stations and their surfaces | 0011, 0013 |
| `integrations` | Integration plugin instances, as MQTT, which follow the node and ask it to act | 0007 |
| `profiles` | Listener profiles | 0013 |
| `modes` | Modes | 0013 |
| `screens` | Library screens | 0011 |
| `templates` | Layout templates | 0011 |
| `series` | Series | 0012 |
| `collections` | Static and smart collections | – |
| `trees` | Configured category trees | 0016 |
| `cards` | Card assignments | – |
| `rules` | Rules | 0009 |
| `behaviours` | Behaviour values at the household and item-type rungs | 0010 |
| `items` | Overrides and behaviour values for individual items | 0010 |
| `scenes` | Named action sequences | – |
| `http-requests` | Named HTTP requests that rules send (F-ACT-4) | – |
| `speech` | Voices as engine commands and recorded utterances | 0021 |
| `plugins` | Installed plugins, granted permissions, settings | 0004 |
| `packs` | The household's source each plugin of a pack plays from; later the packs imported and their versions | 0005 |

Users, tokens and secrets are not configuration (ADR 0006). A secret is referred to as `{ secret: <name> }`.

## 2. Example: a small household

```yaml
schema: 1

household:
  name: Home
  language: pl
  timezone: Europe/Warsaw
  default-profile-for-users: family
  finished-rule: { listened-share: 0.9 }

sources:
  files:
    plugin: local-files
    settings: { roots: [/media/music, /media/stories] }
  radio:
    plugin: radio
  spotify:
    plugin: spotify
    accounts:
      family: { label: Family }
      kids: { label: Kids }
    default-account: family

outputs:
  sonos:
    plugin: sonos
    devices:
      mia-room: { match: { name: "Pokój Mii" }, volume-ceiling: 60 }
      living-room: { match: { name: "Living Room" } }

stations:
  mia:
    surfaces:
      - { plugin: streamdeck, match: { serial: "CL12K1A00001" } }
    output: sonos/mia-room
    default-profile: mia
    selectable-profiles: [mia, family]
  living-room:
    surfaces:
      - { plugin: streamdeck, match: { model: xl } }
      - { plugin: card-reader, match: { path: usb-reader-1 } }
    output: sonos/living-room
    default-profile: family
    selectable-profiles: [family, mia, leo]
    navigation: shared            # shared | per-surface
```

## 3. Profiles

```yaml
profiles:
  mia:
    name: Mia
    icon: { emoji: "🦄" }
    visibility: public            # public | private
    template: child               # the template it was created from; informational
    language: pl
    voice: gosia                  # a key of speech.voices; without it, the household's
    switch:
      pin: { secret: profile-mia-pin }     # optional
      card-replaces-pin: true
    return:                        # F-PRF-8, F-PRF-12
      after-inactivity: 4h
      stay-while-own-session-plays: true
    screens:                       # attached library screens, in home-screen order
      - stories
      - { screen: music, hidden-placements: [explicit-mix] }
      - classic-tales/stories
    home: stories
    layout-template: child
    session-protection: false
    volume: { max: 35 }
    content: { explicit: deny }
    exploration:
      enabled: true
      roots: [radio/children, files/stories]
      pin-items: false
    history: true
    statistics: true
    progress: true
    behaviours:                    # rung 4 and 5 of ADR 0010
      core.gesture.long-press: speak-name
      core.account.spotify: kids   # the account she hears Spotify with (F-SRC-10)
      album: { core.on-enter: play }
    rules: [mia-story-limit]       # rules scoped to this profile may also be defined inline

  dad:
    name: Dad
    visibility: private
    return: { after-inactivity: 30m }      # cannot be disabled for a private profile
    allow-switch-back-on-device: true
    screens: [music, jazz]
    session-protection: true
    history: false
    statistics: false
```

A profile definition in a pack may contain everything except `switch`, the account of a source
(`core.account.<source>`) and references to secrets; those are set on the device.

## 4. Screens, templates and placements

```yaml
templates:
  child:
    slots:
      back: { anchor: top-left, action: nav.back }
      home: { anchor: bottom-left, action: nav.home }
      what: { anchor: bottom-right, action: say.now-playing }
      volume-down: { anchor: "row -1, column -3", action: volume.step, with: { by: -5 } }
      volume-up: { anchor: "row -1, column -2", action: volume.step, with: { by: 5 } }

screens:
  stories:
    name: { message: screens.stories }       # translatable; or plain text
    icon: { emoji: "📖" }
    layout:
      mode: automatic                        # automatic | fixed
      sort: manual                           # manual | alphabetical | recent
      new-placement: end                     # end | alphabetical | first-free
    template: child
    behaviours: { core.next: none }          # rung 6
    placements:
      fireman-sam:
        order: 10
        action: play.continue-series
        with: { series: fireman-sam }
        icon: { emoji: "🚒" }
      bookworm:
        order: 20
        item: { source: files, path: stories/bookworm.mp3 }
        label: "Mól książkowy"
        icon: { file: tiles/bookworm.png }
      lullabies:
        order: 30
        collection: lullabies
        gestures:
          long-press: { action: say.tile-name }

  music:
    layout:
      mode: fixed
      variants:
        "8x4": { beatles: [1, 2], monk: [1, 3] }     # row, column; other placements flow
    placements:
      beatles: { order: 10, item: { source: spotify, uri: "spotify:artist:3WrFJ7ztbogyGnTHbHJFl2" } }
      monk: { order: 20, item: itm_01hq3v8k2m9x7c4t6b5n0d1f2g }
```

- An `item` is given as a Jukelet identifier or as a source reference, which is resolved to an identifier when
  the configuration is applied.
- A placement has either an `item`, a `collection`, a `series`, the `series-entries` of one, a `screen` (jump), a node
  of a tree to `explore` or a bare `action`. The default action for an item comes from the behaviour `core.on-enter`.
- `gestures` binds `press`, `long-press`, `double-press`, `turn`, `turn-press` to actions (C-02).
- A gesture takes one action or an ordered list of steps (F-ACT-15, ADR 0009). The step `tile.default` runs what
  the tile would do without the binding, so the tile keeps its item, artwork and badges:

```yaml
      lullabies-quiet:
        order: 40
        collection: lullabies
        gestures:
          press:
            - { do: volume.set, with: { percent: 20 } }
            - { do: tile.default }
      party:
        order: 50
        icon: { emoji: "🎉" }
        gestures:
          press:
            - { do: volume.set, with: { percent: 45 } }
            - do: play.item
              with: { item: { source: spotify, uri: "spotify:playlist:37i9dQZF1DXa2PvUpywmrr" }, shuffle: true }
            - { do: http.call, with: { request: party-lights }, on-error: continue }
          long-press: { do: scene.run, with: { scene: good-night } }
```

  A list is written with `do:` per step, as in rules and scenes. A single action may be written either as
  `{ action: …, with: … }` or as a one-step list.

## 5. Series, collections, trees, cards, items

```yaml
series:
  fireman-sam:
    name: "Strażak Sam"
    recipe:
      from: { source: spotify, uri: "spotify:artist:…" , kind: albums }
      order: [album-date, track-number]
      title-pattern: null
    mode: next                         # resume | next; also settable through behaviours; in order: restrict: { unlock }
    corrections:                       # applied after every refresh
      - { hide: itm_… }                # intro
      - { rename: itm_…, name: "1. W górach" }
      - { move: itm_…, after: itm_… }

collections:
  lullabies:
    static: [itm_…, itm_…]
  latest-episodes:
    smart: { latest-children-of: itm_…, limit: 10 }
  mia-favourites:
    smart: { favourites-of: profile }

trees:
  kids-radio:
    source: radio
    roots:
      - key: children
        name: { message: trees.children }
        children:
          - { key: lullabies, name: "Kołysanki", query: { tags: [lullaby], language: pl } }
          - { key: stories, name: "Bajki", items: [itm_…, itm_…] }

cards:
  dinosaur:
    uid: "04:A2:3B:1C:9D:5E:80"
    action: play.item
    with: { item: itm_… }
    on-removal: pause                  # only on readers that detect removal
    resume-within: 10m
  mia-card:
    uid: "04:11:22:33:44:55:66"
    action: profile.switch
    with: { profile: mia }

items:                                 # rung 8: applies wherever the item appears
  itm_01hq…:
    core.label: "Sezon 1"
    core.icon: { emoji: "1️⃣" }
  itm_01hr…:
    core.hidden: true
```

## 6. Rules, modes and scenes

```yaml
rules:
  mia-story-limit:
    template: daily-count-limit        # the form the panel shows; the fields below are what runs
    scope: { profile: mia }
    counter: { name: stories-today, window: day, counts: { category: stories, automatic-starts: false } }
    grace: 60s
    if: { counter: stories-today, at-least: 3 }
    then:
      - restrict: { play: deny, category: stories }
        feedback: { badge: limit, say: { pl: "To już wszystkie bajki na dziś." } }   # the household's words (D110)

  quiet-hours-mia-room:
    scope: { output: sonos/mia-room }
    if: { time-between: ["20:00", "07:00"] }
    then:
      - restrict: { volume.max: 25 }
        feedback: { badge: max }
    when-uncertain: keep               # ADR 0018

  evening:
    scope: { station: mia }
    when: { time: "20:00" }
    then:
      - do: volume.set
        with: { percent: 20 }
      - do: mode.start
        with: { mode: evening, until: "07:00" }
    catch-up: 30m

modes:
  evening:
    name: Evening
    screens: [lullabies-screen]
    behaviours: { core.next: collection }
    rules:
      evening-sleep:                   # binds only while the evening is active on a station
        template: sleep-timer
        scope: household
        with: { after: 20m }

scenes:
  good-night:
    steps:
      - { do: http.call, with: { request: dim-lights } }
      - { do: play.collection, with: { collection: lullabies } }
      - { do: timer.stop-playback, with: { after: 20m } }
```

A rule's effect is either `do:` (a one-off action) or `restrict:` (a standing restriction), which is how F-RULE-7
is expressed in data.

The draft wrote the sleep timer as a household's rule with `when: { inactivity: 20m, while: { mode: evening } }` and
a mode's name as `{ message: … }`. As built (row B5, "Modes as built"), a rule that holds only under a mode is one of
the mode's `rules`, a household's rule reads the mode with `if: { mode: evening }`, and the name is text.

## 7. Content packs (F-COL-2, F-COL-3)

A pack is an archive containing a manifest, configuration documents, icons, optional recorded utterances and
translations. It is data only.

```yaml
# pack.yaml
schema: 1
id: classic-tales                  # the namespace of all its entities
name: { en: "Classic fairy tales", pl: "Klasyczne bajki" }
version: 1.2.0
licence: CC0-1.0
authors: ["…"]
requires:
  schema: ">=1"
  plugins:
    - { id: spotify, version: ">=0.4" }
  capabilities: []
provides:
  screens: [stories]
  series: [grimm]
  trees: []
attach-suggestion: { profile-template: child }
content-check:                     # what the import verifies before applying
  availability: true               # every item is asked of its source for the target account
```

Rules for packs:

- Entities are created in the layer `packs/classic-tales` and addressed as `classic-tales/<key>`.
- A pack may contain: screens, templates, series, collections, trees, item overrides, behaviours for its own
  entities, speech recordings, modes and rule *templates*. It may not contain: sources, outputs, stations, users,
  secrets, plugin installations, or rules that are active without the administrator attaching them.
- HTTP actions, remote images and anything that affects volume or schedules are listed for review at import
  (threat model 4.6).
- Import shows: missing plugins, unavailable items per account, the profiles it will be attached to, and elements
  unsupported on this node's capabilities (NF-PLAT-6). Nothing is applied before the administrator confirms.
- An update replaces the pack's layer. Local changes are overrides in the household's documents and stay (ADR 0044);
  the difference of the effective configuration is shown first, including overrides that no longer match.
- Sharing by URL is a download of the archive with a checksum; the community catalogue is [arch].

As built, a pack is read and checked as "Packs as built" in section 10 says, which corrects this draft where it met the
code.

## 8. JSON Schema excerpt

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$id": "https://jukelet.org/schema/config/1.json",
  "type": "object",
  "required": ["schema"],
  "properties": {
    "schema": { "const": 1 },
    "profiles": {
      "type": "object",
      "propertyNames": { "pattern": "^[a-z0-9][a-z0-9-]*(/[a-z0-9][a-z0-9-]*)?$" },
      "additionalProperties": { "$ref": "#/$defs/profile" }
    }
  },
  "$defs": {
    "profile": {
      "type": "object",
      "required": ["name"],
      "properties": {
        "name": { "$ref": "#/$defs/text" },
        "visibility": { "enum": ["public", "private"], "default": "public" },
        "language": { "type": "string" },
        "screens": { "type": "array", "items": { "$ref": "#/$defs/screen-attachment" } },
        "volume": { "type": "object", "properties": { "max": { "type": "integer", "minimum": 0, "maximum": 100 } } },
        "history": { "type": "boolean", "default": true },
        "return": { "$ref": "#/$defs/return-policy" }
      },
      "additionalProperties": false
    },
    "text": {
      "oneOf": [
        { "type": "string" },
        { "type": "object", "required": ["message"], "properties": { "message": { "type": "string" } } }
      ]
    }
  }
}
```

Validation beyond the schema (references between entities, plugin schemas, capability requirements) is done on the
merged configuration and reported with the layer, document and position of the offending value.

What depends on what a source says of its items is not in the documents and is checked by the node when it applies a
change, not by `jukelet config check`, which runs no plugins and so knows no item's content policy. As built (D204 of
`plan-0.4.md`), a change that saves a rule of the clock that would play an item flagged `no-alarm` is refused by the
node as a whole: `jukeletd` says so in its log when a file changed, and `config.change` answers with the kind
`unavailable` and the reason `not-applied`. The problem names the rule, the item's title, and its source and path
(`rule 'wake-up': it would play 'Blue in Green' (shelf/song) at a set time, which its source does not allow
(no-alarm)`), not the layer, the document or the position: the node applies the merged configuration, which keeps
no positions.

## 9. Migration from the PoC (C-16)

The program `jukelet-poc-migration` in `tools/poc-migration` (row F1 of [`plan-0.4.md`](plan-0.4.md), D92) reads the
PoC's `config.yaml` and writes documents of the layer `files`. It is used on the reference household during 0.x and
is not part of the 1.0 product; `CONTRIBUTING.md` says how it is run. It only reads the PoC's file, and it replaces
no file of an earlier run unless it is told to: what it wrote is hand-written from then on (ADR 0005).

Before a file is put in its place, the documents are read as a node reads them, with the code of `jukelet config
check`; documents it would refuse are not written, and nothing of an earlier run is replaced by them. Nothing is
written through a link. Pictures are copied on request, and a file of the PoC is never written, also when both
folders are one.

It writes four files into the folder it is given:

| File | What it holds |
|---|---|
| `household.yaml` | `household`, `sources`, `outputs`, `stations`, `profiles`, `templates`, `behaviours`, `collections`, `speech` and `rules` |
| `screens.yaml` | `screens`: the main screen, one for each genre, one for each collection inside a genre |
| `migration-pending.yaml.txt` | What the PoC's file holds and the two documents do not hold yet, one element each with where it comes from (`from`), where it belongs (`at`), the `reason`, what it waits for (`waits-for`), and what is to be written there (`write`) in this schema's form where the draft fixes one. It is YAML and no document: the layer reads files that end in `.yaml` or `.yml` |
| `migration-report.txt` | What was carried over, by kind and number; every pending element with its reason; and what a person must know or do. The program prints it too |

Nothing of the PoC's file is left out unsaid: a key its loader does not read is an error with its line, what its
loader refuses is refused, and whatever is read is in a document, in the pending file or in a note of the report.

What becomes what:

| The PoC | Jukelet |
|---|---|
| The main screen's fixed keys: previous, play and pause, next, volume down and up, the heart, liked tracks | Placements of the screen `home` with `playback.previous`, `playback.play-pause`, `playback.next`, `volume.step`, `favourite.toggle`, and the collection `favourites` (`favourites-of: profile`), which holds Jukelet's own favourites and not the account's |
| "Back" as the first key of every other screen | The template `main` with the slot `back`, as `household.layout-template` |
| `main.title` | The name of the screen `home` |
| `main.layout` | Nothing: a surface's grid is its device's. Said in the report |
| A genre, with `label`, `icon` and `image` | A screen keyed by the genre's key as a word (`fairy_tales` is `fairy-tales`) and a placement of `home` that opens it, in the file's order |
| An entry with `items` (a collection) | A screen `<screen>-<entry>` and a placement that opens it, to any depth |
| An entry with `file` | A placement with `item: { source: files, path }`; the source `files` is `local-files` with the media folder as its root |
| An entry with `stream` | A station of the source `radio` (`directory: false`) and a placement with `item: { source: radio, path: station/<key> }`; two entries with one address share a station |
| `icon` and `image` | `icon: { emoji, file }`. A picture is named by the path the PoC has it at, and copied on request; an entry's emoji is shown in place of its picture, as in the PoC, and a genre's stands in for it |
| `continue: none`, `group` or `artist` on a genre, a collection or an entry | `behaviours: { core.next: none }`, `group` or `artist` on the screen or the placement; `artist` goes on with the tracks of the first 10 albums of the artist, not with its top tracks, which a new app does not get (D171, D205 of `plan-0.4.md`), and the report says so |
| `daily_limit: true` with the limit and the grace period of the PoC's settings page | One rule `daily-limit` of the template `daily-count-limit`, `scope: household`, whose `items` are the local files and stations of every genre with the limit; the words a refused press hears as its `say`, and their recording in `speech.recorded` |
| The highest volume and the volume step of the PoC's environment | `profiles.<profile>.volume.max` and the `by` of the volume keys |
| The speaker of the PoC's environment | The output `sonos` and the station `jukebox` with one `streamdeck` surface |
| The Spotify Connect device of the PoC's environment, which it plays on when no speaker is set (its `SPOTIFY_PREFERRED_DEVICE`, or the name of its machine; `--spotify-device`) | A commented output `spotify-connect` with `source: spotify` beside the output `sonos`, and a line of explanation: the household confirms that its accounts see the device by the PoC's name, gives `source` the key of its source `spotify` with its app and accounts, and takes the `#` away; a station then plays there with `output: spotify-connect/<the name as a word>`. The report says so (D221 of `plan-0.4.md`) |
| `settings.playlist.autoplay: true` | `behaviours.playlist.core.on-enter: play` |

The PoC has no profiles: the documents have one, which every key is for.

What waits, and for what; each is an element of the pending file:

| The PoC | Why it waits | Waits for |
|---|---|---|
| An entry with `track_id`, `episode_id`, `show_id` or `spotify_id` | The item is `{ source: spotify, uri: "spotify:<kind>:<id>" }`, as section 4 writes it. A node does not start a source `spotify` without the client ID of the household's app and its accounts, which the PoC's file does not have | The household: `--spotify write`, and the source's `client-id` and `accounts` added (`jukelet accounts spotify-app`) |
| An entry with a name only | The PoC searches Spotify for it each time it builds the screen; a placement names its item | The household: the item found once and written as `item`; the migration looks nothing up, and a node's search of the catalogue is row E3 of `plan-0.4.md` |
| `track_icons` and `episodes` | They are overrides of items (`core.icon`, `core.label`, `core.hidden`), keyed by an identifier that is derived from what the source calls the item, which the source says since row C1 | Row F1: the migration does not derive the identifiers yet |
| The artist settings (`autoplay`, `allow_navigation`, `show_albums`, `show_top_tracks`, `top_tracks_limit`) | No behaviour says what an artist's key does or what its screen shows | No row builds it; top tracks are for the parity list (D94) |
| `continue: album` | No value of `core.next` continues a key of a library screen with its album | The parity list (D94) |
| The keys "followed artists" and "my playlists" | They are shelves of the source's tree since row C2, to be explored; the migration does not write such placements yet | Row F1 |
| Favourites kept in the account | The documents have Jukelet's own favourites; a mark reaches the account where the source has the permission `favourites` and the profile the behaviour `core.favourite.to-account` (row C2) | The household |
| The items of Spotify that the limit counts | They are added to the rule's `items` when they are written. A limit whose items all wait is not written, since a limit without items counts everything | As the entries with an identifier |
| A track of Spotify with no `continue`, its own or handed down | The PoC follows it with the rest of its album, or with its artist's tracks when the album has that one track; a placement of a library screen plays alone | The parity list (D94) |
| A picture at an address, an absolute path or of another kind than PNG and JPEG | Section 10: pictures are files of the configuration's folder | The household; remote pictures are in no row |

A screen that has nothing to press until its items are written, and every screen that only leads to such screens,
is left out of `profiles.<profile>.screens`, which hides it and the keys that open it (F-SCR-1), as the PoC hides a
genre of which nothing plays; the report names them.

What the PoC's file says and the PoC never does is not carried over, and the report says so for each place: an
`image` beside an `icon` on an entry, `continue: artist` or `album` on a file or an episode, a key that the PoC does
not read for an entry of its kind, an entry with neither an identifier nor a name. An artist among a rule's `items`
covers the albums and tracks the source keeps under it, those whose first artist it is, and a show its episodes (row
C2), where the PoC counts every tile of such a genre; the pending file and the report say so where it matters.

The PoC's file is read as YAML 1.2, and the PoC reads it as YAML 1.1. A text is taken as it is written: an unquoted
`no`, `012`, `1:30` or a date in a name or a label stays that text, where the PoC would have made a truth value, a
number or a date of it and refused it or shown it otherwise. `daily_limit` is `true` or `false`.

With `--spotify write` the items of Spotify are written into the documents instead, with a source `spotify` that names
its plugin only. `jukelet config check` accepts that; a node starts the source once its `settings.client-id` and its
`accounts` are added, which the report shows and `jukelet accounts spotify-app` walks through. Which of the two is the
default is a decision of `plan-0.4.md`, section 2.

What this section said before the program was written, and what changed (2026-12-04):

- "Artists and `items` become placements and nested screens": collections do; artists wait with the other items of
  Spotify, as the table above says.
- "`continue` becomes `core.next` at the matching rung": only `none` has a value today.
- "The artist settings become `core.on-enter` and related behaviours": `core.on-enter` applies to an artist since
  2026-12-11, and the migration does not write it for one yet; only the playlist setting is written. What an
  artist's screen shows besides its albums (top tracks, a search) waits.
- "`track_icons` and episode labels become item overrides": they will, once the migration derives the identifiers
  that the source says since row C1 (2026-12-07).
- "`daily_limit` becomes a rule from the daily-count template": it does. The number and the grace period are not in
  `config.yaml`, and neither are the speaker, the media folder, the volume ceiling and step, or the words of the
  limit's message; the program takes each as an option, with the PoC's own defaults. An option of the limit without
  its number, or the number without a genre that has the limit, is refused: no half of a limit is written.
- The PoC counts each different story once a day, and the template counts every listening (D106); the report says so.

## 10. Schema 1 as built

The sections above are the draft of the whole schema. What the program reads so far is the part that milestones
M0 to 0.2 and the rows of 0.3 built so far need, in `jukelet-core::config` (the model, its validation, and the merge
of layers in `config::layers`) and
`jukelet-host::config` (YAML and files in front of them):

| Section | Read so far |
|---|---|
| `schema` | Must be 1 |
| `sources`, `outputs` | `plugin` and `settings` per instance, settings that only the plugin understands and of which it refuses one it does not have, each plugin's described by the JSON Schema it declares, which a node puts into its answer to `config.schema` (milestone 0.6, row D5); a source also takes `accounts` and `default-account` (milestone 0.4, row B1, as "Accounts as built" says) and `requests-per-second`, from 1 to 65535, how many requests the calls of exploration make of it a second at most (10 without it; milestone 0.3, row E3, D118, as "Trees as built" says), and `permissions`, a list of what the household lets the source change at its service, of which there is one, `favourites` (none without it; milestone 0.4, row C2, as "Favourites as built" says); an output also takes `accounts`, a map of a source to one of its accounts, the account the output's devices play the source's service with where they hold one of their own (milestone 0.4, row D5, as "Accounts as built" says); the output plugin `local-output` takes `volume`, from 0 to 100 per cent, the volume it starts at (ADR 0030, row C6); the output plugin `sonos` takes `hosts`, a list of addresses of speakers to use besides those a search finds, and names each speaker by its room as a word (ADR 0029, milestone 0.1, row C7), and `spotify`, `true` (without it) or `false`, whether the household's speakers have the Spotify service: with `false` no speaker says that it plays the service's items, so a Spotify item is shown as unavailable there before a press (milestone 0.4, D195); the output plugin `spotify-connect` takes `source`, the key of a source `spotify`, and plays on the Spotify Connect devices that the source's signed-in accounts see, each named by its name as a word, a name that two accounts see being one device and a name one account sees twice numbered, with the account the request names, the one whoever listens hears the item with (`core.account.<source>`), and a request that names none with the source's default account only (D220); a device that the service says is restricted is listed with nothing it accepts, one without a name is not listed, and no device declares an announcement; one output is made over a source, and a second over the same source has no devices; `jukelet config check` does not know plugins and checks neither, which `jukeletd` says in its log (milestone 0.4, row D3, D209 to D215); the source plugin `radio` takes `stations`, a list of `{ key, name, url }` with an `http` or `https` address, each the item `station/<key>`, listed in that order, and `directory`, `true` (without it), `false`, or the address of a radio-browser server; the directory's stations are the items `radio-browser/<uuid>` (row C4); the source plugin `podcasts` takes `feeds`, a list of `{ key, url, name }` with an `http` or `https` address of an RSS feed and an optional name in place of the feed's own title, each the item `feed/<key>` whose children are its episodes `episode/<key>/<guid>`, the newest first, and `every`, how often a feed is read again, a time as `30m` or `2h` of at least five minutes (`1h` without it) (milestone 0.2, row G3); the source plugin `local-files` takes `roots`, a list of exactly one folder, whose files
and folders are its items (open point 6) |
| `stations` | One or more (milestone 0.2, row A5), each read and checked on its own; two stations may not share an `output` (D84 of `plan-0.2.md`). Each has `surfaces` (`plugin` and `settings` each; every device the plugin reports is used, and the API names a surface by its device's name, so that a node says in its log, once while it lasts, a name that devices of two surfaces have: each works in its place, but the API reaches only one by it; `virtual-surface` takes `rows`, `columns`, `size` and `id`, the name of its one device, `deck` without it; row A4), `output` (`<output>/<device>`), `default-profile`, `selectable-profiles` (the profiles that can be chosen on the station, in the order it offers them, each once and the default among them; only the default without it; milestone 0.2, row A1), `brightness` (0 to 100 per cent), `dim: { after-inactivity, to }` (a time as `90s`, `2m` or `1h`, and a brightness no higher than the station's), `hidden-edge` (0 to 20 per cent of a key's side that the station's surfaces do not show at each edge, 0 without it; the tiles are drawn inside it; milestone 0.1, row B5; the station as its source decided by the owner on 2026-12-01, `plan-0.1.md`, section 1, D14) and `shift: { right, down }` (whole device pixels, -8 to 8 each, negative for left and up, each 0 without it and overridable alone; the image every device of the station's surfaces is sent for a key, hidden edge included, is moved by it, what moves out of the key is cut and the strip that opens is the tile's background, so a shift larger than the hidden edge cuts the tile on the side it moves towards; the rendered tile and the copy of a surface that the API serves to the browser are not moved; built at the owner's request for the owner's XL and applied on the device only, as the owner decided on 2026-12-01, `plan-0.1.md`, section 1, D14 and D16). `pin-lockout: { failures, for }` locks the switching to profiles with a PIN after that many wrong PINs in a row, for that long (1 to 20, and a time as `5m`; 3 and `5m` without it; milestone 0.2, row A3). Without `brightness` and `dim` a surface is left as bright as it is. The surface plugin `streamdeck` takes no settings and can be a surface once; `match:` of the draft is not built |
| `household` | `layout-template`: the template of every screen that does not choose its own; `finished-rule` (milestone 0.2, row D2; F-PRG-4): exactly one of `listened-share` (from 0.001 to 1) and `remaining` (a time as `30s`), `{ listened-share: 0.9 }` without it, as "Progress as built" says; `gestures: { long-press-after, double-press-within }` (milestone 0.2, row E1; D59): how long a key is held before its press is a long one, from 300 ms to 2 s, 600 ms without it, and how soon a second press must follow to make a double press, from 150 to 600 ms, 300 ms without it, each written as `600ms` or `1s`; `oops-within` (milestone 0.2, row E3; D71): how long after a press an oops undoes it, from 30 s to 30 min, 5 min without it, written as `90s` or `5m`; `timezone` (milestone 0.3, row A1; ADR 0018): the household's time zone by its name in the IANA time zone database, as `Europe/Warsaw`, whose date and times of day the household's are; the zone of the system the node runs on without it; a name the database of the node's machine does not have is refused; `language` (row E4, D119): a language tag, as `pl` or `en-GB`, the language of each profile that names none, whose letters a search by letters shows, as "Trees as built" says; `profile` (milestone 0.5, row P3; F-SES-9, D254): the key of one of `profiles`, offered on a station or not, the household's profile, which owns what plays when nobody names a profile for it; without it the profile keyed `household`, if the household has one, is the household's profile, as its key says, and without that the node makes one, keyed `household`, which sees no screen, has no volume ceiling and is offered on no station; the two share what the node keeps by the key, such as progress and favourites; a key that is no profile is refused. A press plays for the station's active profile; a rule's `play` plays for the profile it names, the profile the rule is written for, or else the station's active profile where a press set the rule off and the household's profile where none did, as "Rules as built" says |
| `profiles` | `name`, `home`, `icon` (`emoji`, `file`, or both, as a placement's; what the active-profile widget shows beside the name; milestone 0.2, row A1), `return: { after-inactivity, stay-while-own-session-plays }` (a time as `30m` or `4h`: how long nobody touches a surface of a station before it goes back to its default profile from this one; the profile stays without it; row A2; and `true` or `false`, `false` without it: whether the time stops while the profile's own session plays; row D1), `volume: { max }` (0 to 100 per cent, the highest volume the volume keys of a station ask for while the profile is active there; 100 without it; a press that would raise a volume at or above it changes nothing, and the key is marked as refused; row C2) and `behaviours` (ADR 0010, rungs 4 and 5; milestone 0.2, row C1), and `switch: { pin: required }` (a device switches to the profile only with its PIN, four digits set with `jukeletd pin <profile> --state <folder>` and kept as an Argon2id hash in `identity.json` in the state folder, never in the configuration; a switch through the API asks for none; a key of the profile opens the screen of its digits, `@pin/<profile>`, which takes the PIN at its fourth digit; F-PRF-4, F-PRF-10, D26), `screens` (the library screens attached to the profile, each a screen's key or `{ screen, hidden-placements }` with keys of the screen's placements the profile does without; a screen that is not attached is hidden for the profile, and so is every placement that opens it; the profile's `home` is among them; without the list the profile has every screen; their order is kept for the panel and not used yet; the API's query `screen.users` names the profiles that have a screen, among those selectable on a station; F-SCR-1, row A4) and `layout-template` (a template's key, or `false` for none: the template of the screens without one of their own and of the screens the node makes while the profile is active, also the digits of another profile's PIN, between the household's and a screen's own; a fixed layout of such a screen is checked against it as against the household's; F-SCR-3, row A4) and `language` (a language tag: the profile's language, the household's without it; milestone 0.3, row E4, D119) and `exploration: { pin-items }` (`true` or `false`, `false` without it: whether the profile may pin what it finds in exploration; milestone 0.4, row E2, as "The item menu as built" says; the draft's other keys of `exploration` are refused). Every profile is the household's, offered on a station or not; a profile keyed `household` is the household's profile where `household.profile` names none (milestone 0.5, row P3). `visibility` and `allow-switch-back-on-device`, as "Private profiles as built" says (milestone 0.5, row P4) |
| `templates` | `slots`, each with an `anchor` and either an `action` (`nav.back`, `nav.home`, `nav.previous-page`, `nav.next-page` or `profile.switcher`, without `with`, or `volume.step` with `with: { by }`, or `playback.play-pause` with the optional `with: { replay }`, or `playback.next` or `playback.previous`, without `with`, milestone 0.2, row D3, or `favourite.toggle`, without `with`, row G1, or `playback.oops`, without `with`, row E3, or `say.now-playing`, `say.time` or `say.profile`, without `with`, milestone 0.3, row D4) or a `widget` (`now-playing`), `label` and `icon` (`emoji`, `file`, or both) as a placement's, which its key shows in place of its action's and its widget shows while it has nothing to show, refused where a placement refuses them and on a paging slot, as the bullets on templates below say (milestone 0.3, 2026-12-06), and `gestures` (`long-press` and `double-press`, each one `{ action, with }` of the slot's actions; milestone 0.2, row E1) |
| `screens` | `name`, `placements` with `order`, `label`, `icon` (`emoji`, `file`, or both) and at most one of `item`, `collection` (the key of a collection, row G2, as "Collections as built" says), `screen` (the key of a screen a press opens), `explore` (a node of a source's tree, `<source>/<node key>`, or the tree's roots, `<source>`, whose screen a press opens; milestone 0.3, row E1a, as "Trees as built" says), `action` (`nav.back`, `nav.home` or `profile.switcher`, a key that opens the switcher of the station's profiles, milestone 0.2, row A3, without `with`, or `profile.switch` with `with: { profile }`, a key that makes that profile the station's active one, named and drawn as the profile unless the placement gives a `label` or an `icon`, and marked unavailable on a station that does not offer the profile, milestone 0.2, row A2; or `volume.step` with `with: { by }`, from -100 to 100 points and not 0: presses while the output has not answered are summed into one call, and the station's ceiling holds; row C2; or `playback.play-pause`, with the optional `with: { replay: always | after-stop | never }`, row C9 and D19; or `playback.next` or `playback.previous`, without `with`, milestone 0.2, row D3; or `favourite.toggle`, without `with` and without an `icon`, row G1, as "Favourites as built" says; or `playback.oops`, without `with`, row E3, as "Oops as built" says; or `say.now-playing`, `say.tile-name`, `say.time` or `say.profile`, without `with`, or `say.left` with `with: { rule, say }`, milestone 0.3, row D4, as "Speech as built" says) and `widget` (`now-playing`), and `gestures` (`long-press` and `double-press`, each one `{ action, with }` of a placement's actions; milestone 0.2, row E1), `layout` with `mode` (`automatic`, the default, or `fixed`) and the `variants` of a fixed layout, `template` (a template's key, or `false` for none) and `slots` (the slots of the template the screen drops, each with `false`); `behaviours` on a screen and on a placement (ADR 0010, rungs 6 to 9; milestone 0.2, row C1). The layout's `new-placement` takes `end`, which also holds without it (milestone 0.4, row E2, D187). Not read: the layout's `sort`, and the other values of `new-placement` |
| `behaviours` | Behaviour values for the household and by item type (ADR 0010, rungs 2 and 3; milestone 0.2, row C1), as the bullets on behaviours below say |
| `series` | Series made from a source's structure (milestone 0.2, row D4): `name`, `recipe` with `from`, `order` and `title-pattern`, and `corrections`, as "Series as built" says; a placement takes one with `series: <key>`, and its entries with `series-entries: <key>` (row B6) |
| `collections` | Static and smart collections (milestone 0.2, row G2): `name`, exactly one of `static` and `smart`, and `behaviours`, as "Collections as built" says; a placement takes one with `collection: <key>` |
| `trees` | Trees the household writes (milestone 0.3, row E2; F-EXP-3): `roots`, each node with `key`, `name` and at least one of `children`, `items` and `from`, and `order`, as "Trees as built" says; a placement opens one with `explore: <tree>[/<node key>]` (D115) |
| `items` | Behaviour values for single items, by their identifier, wherever they appear (ADR 0010, rungs 8 and 9; milestone 0.2, row C1): so far the overrides `core.label`, `core.icon` and `core.hidden` (F-SRC-6; row C2), as "Behaviours as built" says |
| `rules` | Standing restrictions (milestone 0.3, row B1; ADR 0009): `scope`, `if` and `then` with `restrict` and `feedback` (`play`, `volume.max`, since row E5 `explore`, and since row B6 `unlock`), since row B3 `counter` and `grace`, and since row B2 triggers and actions: `when`, `then` with `do` and `with`, `when-uncertain` and `catch-up`, as "Rules as built" says. Not read: `template` and `say` |
| `modes` | Overlays on a station (milestone 0.3, row B5; ADR 0013): `name`, and the optional `screens`, `behaviours` (rung 10) and `rules`, started by a rule's `mode.start` or the API, as "Modes as built" says |
| `integrations` | `plugin` and `settings` per instance (milestone 0.6, row A1), as "Integrations as built" says; the settings as for `sources` |

Everything else in this document, and every unknown key, is refused with an error. A document never means less
than it says: one that sets a limit must not load without the limit.

What the first meeting with a YAML reader (`serde-saphyr` 2.2.0, 2026-11-29) settled or showed:

- A key that appears twice in one map is an error.
- An item at a source is `{ source: <key>, path: … }` or `{ source: <key>, uri: … }`, exactly one of the two;
  both name the item's identifier at the source.
- A placement's `order` defaults to 0; placements with the same order are sorted by key.
- A mistake in writing (syntax, a wrong type, an unknown key, an invalid configuration key) is reported with
  the document, line and column, one at a time. A contradiction in what the document says (a missing screen, source,
  output or profile) is reported with the keys that lead to the value, all at once, and since milestone 0.1 with
  the line and column too, as S-25 asks. The model is validated after reading and carries no positions, so the
  host goes through the text a second time to find where the value at those keys is written. A map or a list is
  shown at its key, and so is a text in block style; a value under an alias (also one merged in with `<<`), or
  under a key that is not plain text, at what is around it. Columns count characters, as the reader's do.
- Anchors and aliases are accepted by the reader, although ADR 0005 restricts documents to the JSON data model.
- A placement has at most one of `item`, `screen` and `action`; one with several is refused, and so is one whose
  `screen` is not there. Of the actions only `nav.back` and `nav.home` are read (milestone 0.1, row B1); in the
  draft they appear in the slots of templates, and a placement takes them as its bare action. A placement without
  a label is named after its item or the screen it opens; `nav.back` and `nav.home` show ↩ and 🏠 unless the
  placement gives an icon, and are dark where they lead nowhere. What a surface does with them is in
  `plan-0.1.md`, section 6.
- A placement's icon (milestone 0.1, row B4; F-TILE-1) is `{ emoji: … }`, `{ file: … }` or both, as section 4 writes
  `icon: { file: tiles/bookworm.png }`. With both, the file is the icon and the emoji stands in for it while the
  picture cannot be had; without the emoji a muted framed-picture glyph stands in. Both are fields of one map, so a
  higher layer turns an emoji of a file into a picture with one value, `file`, and dropping it brings the emoji back
  (ADR 0005); `icon: {}` is refused. The draft did not say what a file is relative to or what happens when it cannot
  be read. As built, and decided by the owner on 2026-12-01 (`plan-0.1.md`, section 1, D11):
  - A file is named by its path relative to the folder of the configuration: the folder `jukeletd run` reads, or the
    folder of the one file it reads; also when the node writes it into the documents (ADR 0044). Folders are separated
    by `/`. Refused at the line that writes it: an absolute path, `..`, an empty folder name (`tiles//a.png`), `\` and
    `:`, an address such as `https://…` (remote pictures are not read yet), and a name that does not end in `.png`,
    `.jpg` or `.jpeg` (SVG is not read yet). A link inside the folder that leads out of it is not followed; that is
    found when the file is read.
  - A file is PNG or JPEG, which its first bytes tell, whatever its name says; of at most 8 MiB, 4096 pixels a side
    and 16 megapixels; of an animated PNG the first frame is shown, and the orientation a camera writes into a JPEG is
    not applied. A file that is not there, cannot be read, is of another kind, too large or broken does not make the
    configuration invalid and does not keep a node from starting, as a missing item does not: its tiles show what
    stands in for the picture, and the node's log says why, once. `jukelet config check` says the same on standard
    error and ends with 0.
  - While a node runs it looks at the pictures the configuration names again every five seconds, so that a file that
    is replaced, appears or disappears under its name is shown within about five seconds; the watcher of the
    configuration reads documents only. A look goes by a file's size and time of writing, and reads every file once a
    minute, so a file rewritten with the same size and time is shown within a minute. `./tiles/a.png` and
    `tiles/a.png` name one picture.
- A fixed layout (milestone 0.1, row B2) has a variant for at least one grid. An automatic layout may keep variants:
  they are checked as a fixed layout's are and not used, so that one value in a higher layer, `mode: automatic` as
  `config.change` writes it, turns a screen arranged by hand in a file back to the automatic layout, and dropping that
  value brings the variants back (ADR 0005). Until the review of B2 such variants were refused, and an override of the
  mode alone was refused at the file's line. A variant is named after its grid as its columns and rows, `8x4` for a
  Stream Deck XL, `5x3` for a 15-key deck, `3x2` for a Mini; quoting the name, as section 4 does, is allowed and not
  needed. A name is written only one way (no leading zeros), so that a layout cannot have two variants for one grid. A
  variant gives placements of its screen, by their keys, a key of the first page as `[row, column]`, both counted from 1
  from the top left, as the anchors of templates count rows (ADR 0011: `row 1, last`); the draft did not say where
  counting starts. A surface uses the variant for exactly its grid and lays the screen out automatically otherwise.
- The placements a variant does not position flow around the ones it does, in the screen's order, as the comment
  in section 4 says, and on to further pages; nothing is dropped. The draft did not say how a fixed layout pages.
  As built: when the placements do not fit on the first page, the paging keys take the last two keys the variant
  leaves free and keep them on every page; later pages hold flowing placements on every other key, and the ones
  the variant positions are on the first page only. A variant that would leave fewer than two keys free for paging
  keys that its screen needs is refused, on grids of more than two keys. Keys that nothing fills are empty and
  dark. `nav.back` and `nav.home` are placements like any other there. These choices were decided by the
  owner on 2026-12-01 (`plan-0.1.md`, section 1, D9).
- Refused, each with the line of the variant or the position: a variant with a name that is not a grid, a
  placement the screen does not have, a row or a column that is 0 or outside the grid, a key given to two
  placements (shown at the one whose key sorts later, naming the other), and a position that is not a list of two
  numbers.
- Layout templates (milestone 0.1, row B3; ADR 0011, F-SCR-3) are written as section 4 shows, under `templates`, and
  a screen uses the one its `template` names, or else the one `household.layout-template` names, or none. The draft
  did not say where the household's template is written; `household` is read for it alone, and its other fields of
  section 2 are refused until they are built. A profile's `layout-template` comes between the household and the screen,
  as ADR 0011 has it: a screen without a `template` of its own has the active profile's, or else the household's
  (row A4). `template: false` opts a screen out of templates, also of the
  household's; the draft did not say how a screen opts out or drops a slot. A screen drops a slot of its template
  with `slots: { volume-up: false }`; `true` keeps it, as no entry does, so that a higher layer can bring back a slot
  that a lower one drops. These are maps, so that layers merge them slot by slot.
- A slot is at an `anchor` and does one `action`. An anchor is a corner (`top-left`, `top-right`, `bottom-left`,
  `bottom-right`) or `row <line>, column <line>`, where a line is counted from 1 from the top or the left, or from
  the end when negative (`row -1, column -3`), or is `first` or `last`; `row 1, last` writes the column in short, as
  ADR 0011 does. Spaces around the comma do not matter. This answers open point 3 as built; the draft named the
  forms and not the grammar. `dial <n>` is refused, because no surface has dials yet (the Stream Deck Plus is
  milestone 0.3). Of the actions, `nav.back` and `nav.home` do what they do as placements; `nav.previous-page` and
  `nav.next-page` are new names for the paging keys of S-18's "fixed slots for back and paging": they say where the
  paging keys go when the content needs them, and their keys hold content when it does not (ADR 0011: the automatic
  layout adds paging slots only when the content overflows). Without them the paging keys take the last two keys
  that are free, as before; with one of them, the other takes the last key that is free. Neither is read as the
  action of a placement. `volume.step`, with `with: { by: <points> }` (from -100 to 100, not 0), steps the volume of
  the station's output, in a slot as on a placement (row C2 of `plan-0.1.md`). `playback.play-pause` pauses what the
  station's output plays of Jukelet's and goes on with what it paused; its key shows ⏸ while a press would pause and ▶️
  otherwise, and takes no icon of its own. With nothing playing or paused, a press plays again the item last asked for
  on the station's output, as `with: { replay }` says (D19): `always`, the default, however it ended, also when it came
  to its end or someone played something else on the speaker, which the core cannot tell apart; `after-stop`, only if it
  did not play or Jukelet stopped it; `never`, nothing. A press while an item still starts, or before the output said
  what came of the last press, changes nothing and marks the key as refused, and so does a press the output refused or
  did not answer within 5 s, and one with nothing to play again (row C9). `say.now-playing` (milestone 0.3, row D4)
  says what the station's output plays, as "Speech as built" says.
- A slot holds its key on every page of every screen that has its template, on every grid, and the placements flow
  around it. An anchor that counts past the edge of a small grid is not on that grid. Of two slots on one key of a
  small grid, a slot with `nav.back` or `nav.home` has it before a paging slot, which only says where a paging key
  may go and then takes the last free key; between two slots of one kind the one whose key sorts first has it. No
  validation can see this on grids without a variant, because the grids are the devices'. Until the review of B3
  the key order alone decided, so that a paging slot could take "back" off a grid.
  When a screen's content does not fit on one page of a grid and the slots that hold keys leave that grid two keys or
  fewer, too few for the paging keys and a placement beside them, the screen is laid out on that grid without its
  slots, so that nothing is lost. That depends on the content as well as the grid: on 2 × 2 keys with "back" and
  "home", two placements are shown beside both, and a third makes both go, so a surface can lose its way back when a
  placement is added. None of the project's decks is that small for a template of "back" and "home" (a Mini keeps
  four keys); a template that holds four keys, as the `child` template of section 4 does, would do it on a Mini.
  The owner decided on 2026-12-01 to keep this for 0.1; how slots give way is to be decided again when slots beyond
  navigation come (`plan-0.1.md`, section 1, D10).
- A variant of a fixed layout leaves the keys of the screen's slots to them: a position at a key that a slot takes on
  the variant's grid, a paging slot's too, is refused, and the keys the slots hold count against the room for paging
  keys. Two slots that hold their keys at one key of the variant's grid, of which the later would never be shown
  there, are refused at the variant's line, naming both (since the review of B3). The unused variants of an
  automatic layout are checked as before, without the template.
- Refused, each with its line: an anchor that is not one, two slots of a template at one anchor, two slots for the key
  to the same page, a template that is not there (from the household or a screen), `template: true`, and a slot in a
  screen's `slots` that no template has. A slot that another template has and the screen's does not is passed over, so
  that a higher layer can switch a screen's template or opt it out with one value. These choices were decided by the
  owner on 2026-12-01 (`plan-0.1.md`, section 1, D10).
- A slot with an `action` or a `widget` takes the `label` and the `icon` a placement takes, read and checked as a
  placement's are (an `icon` has an `emoji`, a `file`, or both), and its key shows them as a placement's key would: the
  icon stands in for the one its action shows and the label is written under it (`oops: { anchor: "row 1, column -2",
  action: playback.oops, icon: { emoji: "🙊" } }` shows 🙊 in place of ⏪), and a widget shows both while it has nothing to
  show; the active-profile widget always has something to show, the active profile, and shows neither, as on a
  placement. Without them the key is as before. Where a placement refuses an icon, so does a slot: `playback.play-pause`
  and `favourite.toggle` show their state and take none. A slot with `nav.previous-page` or `nav.next-page` takes
  neither, since its key shows an arrow or holds content. The picture of a slot's `file` is read and watched as a
  placement's is. The owner asked for this on 2026-12-06, to give the key of `playback.oops` an icon of the household's.
- The now-playing widget (milestone 0.1, row B5; F-ACT-6) is written `widget: now-playing`: in a slot in the place of
  its `action`, or on a placement in the place of its `item`, `screen` or `action`. The draft had no way of writing a
  widget; its `child` template has a slot `what` with the action `say.now-playing`, which says what plays (row D4 of
  0.3). A slot has exactly one of `action` and `widget`, and one with both or neither is refused at its line; so a
  higher layer that turns a slot of a file into the widget removes the slot's action in the same change (`back: {
  widget: now-playing, action: { $remove: true } }`), as a placement that turns from an item into a screen does, while
  adding a slot with the widget, or dropping it on a screen, is one value. The widget shows what the station's output
  plays of Jukelet's, as the placement whose press started it shows it now (its icon, and its label or else the item's
  title), with its state: the busy indicator while it starts, and the mark of a start that timed out. While nothing
  plays it shows the `label` and `icon` of its slot or its placement, and is dark without them. A press on it does
  nothing. On a station that offers more than one profile it says whose session plays (F-SES-6; milestone 0.2, row D1):
  a badge in its top right corner with the emoji of the profile that was active when the session started, or the first
  letter of its name for a profile without an emoji, and the words "for <name>" for assistive technology; the owner
  stays when another profile pauses it or turns the volume. Of the widgets of F-ACT-6 `now-playing` and `active-profile`
  are read; another name is refused. These choices were decided by the owner on 2026-12-01 (`plan-0.1.md`, section 1,
  D13), apart from the words a key gives assistive technology, which the owner left open, and the badge of row D1.
- The active-profile widget (milestone 0.2, row A1; F-PRF-7) is written `widget: active-profile`, where
  `now-playing` may be written. It shows the name and the icon of the station's active profile, whatever its placement
  or its slot gives, since a station always has a profile; a press on it does nothing. Its words for assistive
  technology are "profile, Mia".
- A station starts with its default profile. Another profile of its `selectable-profiles` is made active with a key
  (`profile.switch`) or through the API (`station.switch-profile`); every surface of the station then goes to the
  first page of that profile's home and forgets its history, and so does every surface that left, for when it comes
  back. A change of the configuration keeps the active profile while it can still be chosen, and otherwise goes back
  to the default in the same way.
  A profile with `return` gives the station back to its default after that long without a press on any of its
  surfaces, a press through the API included, counted from the switch at the latest. With `stay-while-own-session-plays:
  true` (row D1, F-PRF-12) the time does not count while a session that the profile owns starts or plays on the
  station's output, and counts again from when it pauses or ends; a session of another profile does not keep it. A
  return at a set time comes with the clock of 0.3. Private profiles and the screens a profile attaches come with the
  further rows of stage A (`plan-0.2.md`).
- The switcher (milestone 0.2, row A3; F-PRF-2) is a screen the core makes, `@profiles`, which a key or a slot with
  `action: profile.switcher` opens: "back" first, whatever the household's template has, so that a small grid that
  does not show the template's slot can still leave it, then a key for each of the station's `selectable-profiles`, in
  their order, named and drawn as the profile, with the household's template.
- A key of a profile with `switch: { pin: required }` opens `@pin/<profile>` on the surface (F-PRF-4, F-PRF-10, S-09):
  "back", what is entered so far and the digits from 1 to 9 and 0, with the household's template, paged where the grid
  is small. The fourth digit checks the PIN, on a thread of the node's own; the right one switches the station, a
  wrong one is said on the screen and the digits start again, and digits for a profile without a PIN kept leave the
  screen with the reason in the log and count for nothing. It is a dialogue: "back" leaves it for the screen before,
  and a surface that leaves and comes back does not come back to it. The station's `pin-lockout: { failures, for }` (1
  to 20 wrong PINs in a row, and a time as `5m`; three for five minutes without it) locks the switching to every
  profile with a PIN after that many wrong ones: every surface leaves the digits, and a key of such a profile is
  refused and marked until the time has passed. The count and the lock are kept in the state database and outlive a
  restart, the lock with the time it had when it was set; a change of the configuration shortens a lock to the
  lockout's time, and one that leaves no profile with a PIN lifts it. A switch through the API asks for no PIN. Each
  wrong PIN, the lock it sets and a press refused while it holds is journaled with the time of the node's clock, and
  the API's query `station.blocked` gives them.
- Gestures (milestone 0.2, row E1; F-ACT-7, D27, D57 to D60). A key held for `household.gestures.long-press-after`
  is a long press, and a second press within `double-press-within` of a release is a double press. A placement and a
  slot bind `long-press` and `double-press`, each to one `{ action, with }` of the actions it may take itself, checked
  as they are (a slot does not switch to a profile, as it does not for a press either); a slot with `nav.next-page` or
  `nav.previous-page` turns the page and binds none. A key that binds a long press
  does it while it is held, once the time is reached, and its release does nothing more; on any other key a long press
  does what `core.gesture.long-press` says, on the release. Only a key that binds a double press waits after its
  release for a second press: it is drawn at once as pressed, dimmed as a dimmed surface is, and acts as a press when
  the window passes; a second press does the double press at once, and a press on another key ends the wait as a
  press first, and so does a key that went down before the wait and comes up, or makes its long press, during it.
  Every other key acts on its release, as before. A gesture acts only if the surface's keys still stand for what they
  stood for when its key went down: a press that waited and opened another screen leaves the key pressed after it
  with nothing to do, and a key held while the screen, the page, the profile or the configuration changes does nothing
  on its release or for its long press. A wait is then forgotten without its press. The node tells the core the time
  that went by before a key moves, and while a key is down or waits it tells it at every turn of its loop (20 ms)
  rather than in tenths of a second, so that the gestures keep the household's times to within that. While a key is
  down or waits, its surface does not dim and its station does not go back to its default profile, and a release
  counts as someone at the surface as the press did. A device that reports only releases makes a double press with
  two releases within the window.
  The API's `surface.press` takes `gesture` (`press`, the default, `long-press` or `double-press`) and acts at once:
  it is the client that waited; a double press on a key that binds none does what a press does, once, and a key
  chosen while a key of the device waits does nothing if the waiting press changed what the keys stand for. The API's
  `surface.screen` says of each key whether it binds a double press (`double-press`), and gives the household's times
  (`long-press-ms`, `double-press-ms`), so that the WebUI's virtual surface waits only on those keys, dimmed meanwhile,
  and with those times; it sends the primary button held for the time of a long press as a long press, and a click on
  another key while one waits ends the wait as a press and does nothing more. The draft's `turn` and `turn-press` are
  not read.
  Lists of steps as built (row E2, F-ACT-15, ADR 0009): `press`, `long-press` and `double-press` of a placement's or a
  slot's `gestures` each take one `{ action, with }` or a list of 1 to 16 steps `{ do, with }`; a `press` there replaces
  what a press on the key does, and the key still shows its item, series or screen. A step is any action a gesture
  takes, `volume.set` with `{ percent }` from 0 to 100, or `tile.default`, which does what the key does without its
  gestures and is refused on a key that does nothing of its own and as a placement's own `action`. A step that switches
  the profile (`profile.switch`, `profile.switcher`, or `tile.default` of a key that does) is the last of its list,
  since every step of a press acts for one profile. A press first runs its steps on a copy of the core: if a step would
  be refused (the item does not play on the output, the series has nothing left, the volume of the output is unknown,
  nothing to play or pause, no queue to skip in, the profile is locked), the press is refused as a whole with that
  step's feedback and `StepsRefused`, and no step runs. A ceiling is no refusal: `volume.set` above the station's
  ceiling sets the ceiling, marks the key as a volume key at the ceiling is and says `VolumeCapped`, and a `volume.step`
  at the ceiling changes nothing; the steps after them run; a mark of the ceiling is left only on the key pressed, not
  on a screen a step moved the surface to. `volume.set` is asked for at once, also while the output has not answered an
  earlier volume. The steps' effects are carried out in the order written, each when the one before it was handed to its
  device, so a volume set before a play is the output's before the first sound. Since row C1 of 0.3 a gesture of a
  placement also does what a rule does (D126; "Scenes as built" below): `playback.stop`, `play`, `timer.start`,
  `timer.cancel`, `http.request` and `scene.run`, whose scene's steps take its place. Not read yet: `on-error`, which is
  refused (ADR 0035), lists on cards and dials, and `volume.set` as a slot's own action.
- The device in `<output>/<device>` is the identifier the output plugin reports, and it must have the form of a
  configuration key. The draft's `outputs.<key>.devices` with `match`, which gives a device a key of the
  household's choosing, and `match` on surfaces are not read yet.

### Behaviours as built

Since milestone 0.2 (row C1 of [`plan-0.2.md`](plan-0.2.md), 2026-12-01) behaviour values (ADR 0010, F-BEH-1) are
read at these places:

| Rung | Written at |
|---|---|
| 2 | `behaviours.<behaviour>` |
| 3 | `behaviours.<item type>.<behaviour>` |
| 4 | `profiles.<profile>.behaviours.<behaviour>` |
| 5 | `profiles.<profile>.behaviours.<item type>.<behaviour>` |
| 6 | `screens.<screen>.behaviours.<behaviour>` |
| 7 | `screens.<screen>.behaviours.profiles.<profile>.<behaviour>` |
| 8 | `screens.<screen>.placements.<placement>.behaviours.<behaviour>`, `items.<item>.<behaviour>` |
| 9 | the same with `.profiles.<profile>` before the behaviour |

- The draft showed rungs 4 to 6 and 8 and not how a value for one profile is written on a screen, a placement or an
  item (rungs 7 and 9). As built it is under `profiles`, a map from a profile to its values, beside the values for
  everyone: `behaviours: { core.next: none, profiles: { mia: { core.next: series } } }`. The values for one profile
  are maps, so that layers merge them value by value.
- A behaviour's key has a dot (`core.next`, `core.gesture.long-press`). In the household's and a profile's
  `behaviours` a key without a dot is an item type, whose value is a map of behaviours, as the draft's `album: {
  core.on-enter: play }`. The item types are those of the domain model: `artist`, `album`, `track`, `playlist`,
  `podcast`, `episode`, `station`, `file`, `folder`, `collection` and `series`. A source says the type of its items if
  it knows it (contract 0.4; the local files source says `folder` and `file`, the radio source `station`, the podcasts
  source `podcast` and `episode`), so the rungs of item types apply only where the type is known. A behaviour that
  applies to some types only has its default for an item of another type, whatever any place sets.
- Within one layer, a behaviour or an item type of the household's `behaviours` is in one document only, as every
  key of a top-level section is (an entity, in the words of "Layers as built"): two files of the layer `files` that
  both write `behaviours.album` are refused, and the values for albums are written in one of them.
- Every value is checked against the definition of its behaviour, and refused at its line: a behaviour the program
  does not have, a place where the behaviour is not set (the message names the places where it is), an item type it
  does not apply to, a value of another kind, a profile that is not there, a map by item type on a screen, a
  placement or an item, and `profiles` in the household's or a profile's `behaviours`.
- The behaviours the program has are the overrides of an item (F-SRC-6; row C2, 2026-12-01), each set on items only
  (`items.<item>` and `items.<item>.profiles.<profile>`), as the draft's section 5 shows them, and what entering a
  container does (F-BEH-2; row C3), set anywhere. Every other behaviour is refused. Empty maps are allowed.
  - `core.label`: a text, the name the item is shown with in place of its source's;
  - `core.icon`: an icon written as a placement's (`{ emoji: … }`, `{ file: … }` or both, with the same rules for the
    file, and `null` for none), whose picture the node reads as it reads a placement's;
  - `core.hidden`: `true` or `false`; a hidden item's placements are left out of their screens, and the others close
    up in the screen's order, as if it had never been placed there; what a fixed layout's variant says of it is
    passed over.

  They apply to the station's active profile: a switch to another profile shows its labels and icons and hides what
  is hidden for it, and a change of the configuration does at once. A placement's own `label` and `icon` win over the
  item's, so that a household can still name one tile otherwise; the item's are what a placement without them shows
  instead of the source's title, and so does the now-playing widget. The draft does not say whether a placement's
  label is the higher of the two; as built it is, as a placement is above its item at rung 8. "In lists", the entries
  of a container that its list shows, are named, given icons and hidden by the same values, for the active profile.
  `core.next` comes with row D3 (decided by the owner on 2026-12-01). A collection (row G2) is set as an item is, at
  rungs 8 and 9, under `collections.<key>.behaviours`, and by its type `collection` at rungs 3 and 5. Values that a
  collection, or any container, gives the entries of its list, which ADR 0010 puts at rungs 6 and 7, are not built: its
  entries take the values of their own places. Rung 10 is a mode's, as "Modes as built" says.
- A container is an item with entries: an album, a folder, a playlist, a podcast, as its source describes it, or a
  collection (row G2). Two behaviours say what a press on one does (row C3, 2026-12-01). They are set in every place:
  in the household and a profile, by item type for `artist`, `album`, `folder`, `playlist`, `podcast` and `collection`
  (the types they apply to), and on screens, placements and items; for any other type they keep their default.
  - `core.on-enter`: `list` (the default), `play` or `play-and-list`. `list` shows the container's entries on a screen
    of their own, as
    its source lists them; `play` plays the container as a whole, where its source offers it in a form that the
    station's output plays (an album in a service's or a playlist's form), and otherwise plays its entries one after
    another, from the first in the list's order, or from one drawn at the press where `core.next` says `shuffle`, with
    the queue of row D3 (D74, decided by the owner on 2026-12-03): the files of a folder, the items of a collection.
    Playback is so the same whatever the source. A press lists the entries instead while the station's output is away,
    or when none of them plays on it, so that it leads somewhere. `play-and-list` plays as `play` does and then shows
    the entries as `list` does, so that a listener hears the container at once and may still choose from it; where
    the press was refused nothing is shown. An artist's entries are its albums, so an artist that plays is asked for
    tracks, not for all its albums. The press is answered by its first tracks: the albums its source lists for it
    are listed in order until they hold 10 tracks, and the first of them plays, or one drawn at the press where
    `core.next` says `shuffle` for the artist; the key is busy for as long as 30 seconds while the source answers.
    Where `core.next` says `container`, `shuffle` or `artist` for the artist, the tracks of its first 10 albums are
    asked for once a track plays, as `core.next: artist` asks, and follow what played when they come, in that order
    or in one drawn then; a source that does not list them within 30 seconds leaves the queue at the first tracks.
    `group` and `series` keep to the first tracks, and with `none` one track plays. With `play-and-list` the
    artist's albums are listed once a track was asked to play. An artist none of whose first tracks plays on the
    station's output marks the key as refused.
  - `core.sort`: `source` (the default), the entries in the order their source lists them, or `title`, by the names
    they are shown with (their `core.label`, or else their title), ignoring case.
  - `core.next` (row D3, 2026-12-01): what plays after an entry pressed in the container's list comes to its end.
    `container` (the default) plays the next entry, in the order the list shows, then the next, to the last; `none`
    plays nothing more; `shuffle` plays the entry pressed and then the others, each once, in an order drawn at the press
    (the core has no source of chance, so the orders drawn after each start of the node are the same); `series` plays
    the entries that follow the one pressed in the first series, by key, that has it, in the series' order, and is
    `container` for an entry of no series (row D4). Since milestone 0.4, row C2 (D32): `group` plays the entries that
    follow the one pressed in its list, then those before it, as many as 10 after it, each once, as the PoC's
    `continue: group` did; `artist` plays the entry pressed and then the tracks of the albums of its artist, the first
    10 albums the source lists for the artist, in its order, the entry pressed passed over. The artist is the first of
    the entry's ancestors that its source describes as an artist; the source is asked for them once the entry was asked
    to play (not for a press that was refused), for the account the profile hears the entry with under the station's
    mode, for as long as 30 seconds when it answers that its answer is on its way, and an entry of no artist, or one
    whose artist could not be listed, plays alone and the log says why. An item inside nothing, as a radio station or an
    item of the configuration, plays alone without its source being asked. Both are also read for an item pressed on a
    library screen, from the screen's and the placement's own values only: a value for the household, an item type, a
    profile or a mode is meant for lists and is not read there, and any other value leaves the item to play alone;
    `group` there goes through the items of the screen's placements in their order. Descriptions kept before milestone
    0.4's row C2 name no artist among an album's or a track's ancestors until the source describes the item again, so
    meanwhile such an entry plays alone with `artist`, and a rule that names the artist does not reach it. An entry that
    is itself a container, that the station's output cannot play, or, in a series, that the active profile does not see
    (`core.hidden`), is passed over. The queue is the core's (D24): it hands the output one item at a time, and the next
    when the output says the last one ended by itself within 10 s of its end; an item Jukelet stopped, that failed, or
    that the speaker stopped midway, for someone else's playback or at its own stop button, is not followed. An item
    whose length the output does not say is not followed either: its end cannot be told from someone else's playback.
    The next item starts where `core.resume` says.
  - `core.resume` (D234, 2026-12-10): `false` (the default) or `true`. Where it is `true`, an entry of the container
    starts where the listener left it (row D2), when it is pressed, played by next or by the queue going on, or played
    again by play and pause; where it is `false`, from its start. The press decides it for the queue it starts: next,
    previous and the queue going on keep to it. What is paused goes on from where it is whatever it says: play and
    pause, the item that the station's output holds paused or plays pressed again by its owner, and an item the output
    let go of by itself short of its end while it was paused, also when someone else took the output then: play and
    pause plays it again from there for whoever owned it, whatever its `replay` says, and its owner's press on it or on
    "continue series" goes on too. An entry of a list reads the container listed, with the placement and the screen it
    was entered at; where none of them nor a mode sets it, the nearest of the containers that container is kept in that
    has a value of its own (`items.<id>`) decides, so that a folder's value holds for the folders in it, and else the
    container's cascade. It is also set on the type `series`, for the entries pressed on a series' screen and those
    "continue series" goes on to; the entry "continue series" starts with follows `core.series.mode`. An entry of a
    source explored with `explore` reads the mode, the profile and the household, as `core.next` does there. Elsewhere a
    container played as a whole reads its own cascade, and an item of the configuration placed on a screen reads the
    screen's and the placement's values, then the household's and the profile's: `behaviours: { core.resume: true }`
    makes every item resume, as every item did before D234.

  The keys `playback.next` and `playback.previous`, in a slot or on a placement, move through the same queue whatever
  `core.next` says, for the session's owner: next plays the following entry from where `core.resume` says, previous
  plays the item from its start once it has played 5 s since it started, or when it is the first, and otherwise the
  entry before it, from its start. A press with no queue (an item pressed on a library screen where `core.next` is not
  `group` or `artist`, or nothing playing) or past either end changes nothing and marks the key as refused. The keys
  show ⏭ and ⏮ and take no name.

  All three are read for the container where it was pressed: on a placement, its screen's and placement's values count
  as well. The list shows at most 500 entries, each a key that plays it or, for a container, enters it in turn, as the
  same behaviours say for it. The list has the household's layout template, or else "back" as its first key; it is named
  after the container, as its `core.label` says, and the API shows it as the container's identifier (`itm_…`). A change
  of the configuration or a switch of the profile makes a list that a surface shows again, as the new values say. A list
  is the container's: entered again, on any surface, it is made as its source lists it then and as the place it was
  entered from says, and every surface that shows it shows that. A source that does not list the entries marks the key
  that was pressed, and the log says why; one that answers that its answer is on its way is asked again for 10 seconds.
  Entries are not cached: a list is asked of its source each time it is entered. A podcast lists its episodes in the
  order of its source, the newest first.
- `core.gesture.long-press` (row E1, D57) says what a long press does on a key that binds none: `press` (the default)
  does what a press does, on the release, and `none` does nothing, so that holding a key does not start it. It
  is set in every place and for every item type, and read for the key where it was held: the active profile, the screen,
  the placement and its item. Since row D4 of 0.3 (F-ACT-9), `speak-name` says the key's name, as "Speech as built"
  says, on the release of a long press, and does not do what the key does.
- `core.letters.groups` (milestone 0.3, row E4, D121) says what a key of a group of letters does where a screen of a
  search has no room for every letter: `open` (the default) opens the group's letters, and `narrow` narrows the search
  at once to the words whose next letter is any of the group's. It is set for the household and for a profile only:
  the screens of a search are the core's, and have no rungs of screens, placements or items.
- `core.favourite.to-account` (milestone 0.4, row C2) says whether a favourite a profile marks is marked at the
  account it hears the item with as well, as "Favourites as built" says: `false` (the default) or `true`.
- The API's query `behaviour.explain` gives the value of a behaviour for a profile (the station's active profile,
  unless one is given), a screen, a placement, an item and an item type, and every place that sets one there, from the
  highest rung down to the default, each with its rung and the keys that lead to it, as above. Each is what would
  apply if the places above it were cleared. A placement's item is the item unless one is given.

### Accounts as built

Since milestone 0.4 (row B1 of [`plan-0.4.md`](plan-0.4.md), 2026-12-04) a source has accounts (F-SRC-10) and its
tiles say when one of them needs a sign-in (F-SRC-9). The shape is decision D166 of that plan, built as recommended
ahead of the owner's decision, which may still reverse it.

```yaml
sources:
  spotify:
    plugin: spotify
    accounts:
      family: { label: Family }
      kids: {}
    default-account: family
profiles:
  mia:
    behaviours: { core.account.spotify: kids }
```

- `sources.<source>.accounts` is a map from an account's key, a word as a key of the configuration is, to
  `{ label }`, what people call the account; without a label it is called by its key. The key is what the source's
  plugin is told and what it reports the sign-in of (`plugin-api.md`, contract 0.9). No name of the account at its
  service and no secret is written here: the sign-in is the plugin's, and tokens are kept with the identity data
  (F-CFG-10, D87).
- `default-account` names the account of everyone for whom nothing names another. A source with several accounts
  must have it; with one account, that account is the default, and `default-account` may be left out. A source
  without accounts takes neither, and nothing below applies to it.
- Every source with accounts has a behaviour `core.account.<source>` (ADR 0010), whose values are the keys of its
  accounts and whose default is the default account. It is set for the household, for an item type and for an item,
  each for everyone or for one profile (rungs 2 to 5, 8 and 9 of "Behaviours as built"; on rung 8 under
  `items.<item>` only). It is not set on a screen or a placement: the account an item is heard with is the same
  wherever the item is shown, so that a tile, a press on it and a queue that goes on by itself name the same account.
  `behaviour.explain` explains it as any behaviour.
- The draft's `profiles.<profile>.source-accounts: { spotify: kids }` is not read. It could say the account of a
  profile only; F-SRC-10 asks for the cascade, which also gives one playlist the family's account for everyone.
- A source of a pack (a key with a namespace) takes no accounts: an account is the household's. Validation says so,
  as it says an unknown `default-account`, a missing one where there are several accounts, and a value of
  `core.account.<source>` that is none of the source's accounts, each with its place. That a pack's profile sets no
  account, as section 3 says, is not checked yet: packs do not define profiles so far.
- While an account is not signed in, as its source says, the tiles of the source's items show the badge "authorisation
  needed" for the profiles that hear the source with that account, and a press on one is refused at once and plays
  nothing; other profiles, other sources, rules and limits are not touched. An item that is also offline says "offline"
  instead. The account is the one of the session's owner, whoever pressed: a queue that goes on by itself, "next",
  "oops" and the key of play and pause, for an item played again or a paused session that goes on, are refused in the
  same way, and a queue ends at such an entry as it does at one that is offline. The account is read in the station's
  active mode, whose values are above the others, when the session starts: since milestone 0.5 (row P3) a session keeps
  the account of each source that its first request for an item of the source named, and its queue, "next", "previous",
  "oops" and going on with what was paused name that account and wait for its sign-in, whatever a mode that starts or
  ends or the profile's values say by then (ADR 0014). A press on a tile, a series or the key of play and pause that
  plays an item again starts a new session, which reads the account anew. The node asks its sources every 15 s, and at
  once when a source answers any call that it needs a sign-in, so the badge comes and goes within that time, without a
  restart.
- The node knows the source of the items the screens name, of what a source listed while it ran, of the entries a series
  keeps (the source of its recipe) and of a favourite marked since this was built (its record names the source).
  Something else that plays after a restart before its source lists it again waits for no sign-in until then.
- A source is asked for the account of whoever the call is made for (contract 0.11, row C1 of `plan-0.4.md`). What a
  folder or a node of the source's tree lists is what the account of the profile that opened it has there, and what
  the cache keeps of a node's listing is kept for that account. A press on a folder whose account is not signed in is
  refused as a press that plays is, and the source is not asked. What an item is does not depend on the account, so
  an item that a screen names is described once: with the account the configuration gives it for nobody in particular
  (the default account, or what `core.account.<source>` says for the household or under `items`), and while that
  account is not signed in, with another account of the source that is, so that the profiles whose account is signed
  in have their tiles (D182). A series is listed with the account of its container for nobody in particular. An item
  that no account could be asked for yet has no title of its source's until one is signed in; a node with a cache
  shows what it kept. The picture of an entry that a listing showed is asked for with the account it was listed
  for. What the cache kept of an account's tree is not shown while the account needs a sign-in, and is forgotten when
  the account is signed out and when a sign-in for it finishes.
- An item that its source refuses to describe for want of a sign-in, while the listener's account is signed in or the
  source has none, has the badge for everyone, and the source's other items do not. A source of which more than one call
  was refused and none answered, while none of its accounts in the configuration is signed out or it has none there, has
  the badge on all its items for everyone, until it answers a call again; the log says both once. A call that named
  an account which is not signed in does not count: the contract has it refused, and it says nothing of the source.
- A session that was paused does not go on while its owner's account is signed out: the key of play and pause is refused
  as a press on the tile is, and goes on with it once the account is signed in again. A refused press is answered on its
  key and not written to the log; a queue that ended and a rule's action that did not play are.
- An account written for a source that does not name it never plays, and no sign-in mends that: the node's log says so
  once, with the accounts the source does name. It is not a problem of validation, as an account nobody has signed in
  with yet looks the same when the configuration is read.
- The API's `node.overview` lists every source with accounts, and each account with its label, whether it is the
  default, whether it is signed in and whether the source knows it (`known`), and for each source whether it refuses for
  want of a sign-in (`refuses`); a source without accounts is listed while it refuses.
- The source `spotify` (row B2 of `plan-0.4.md`, 2026-12-05) is the first with accounts at a service. Its settings
  are `client-id`, the client ID of the app the household registered with the service; `redirect`, the redirect
  address registered for that app, the project's relay page `https://auth.jukelet.org/callback` without it (D357;
  before row B6 `http://127.0.0.1:8721/jukelet`, D173, which a household that registered it may name); and
  `audiobooks`, `true` where the account's market has audiobooks, `false` without it (D177); it is one setting for
  every account of the source, so a household whose accounts differ in that sees an empty shelf for some. Any other
  setting is refused, a client secret among them: the sign-in needs none. The source needs at least one account. Its
  instance is made again when its plugin, its settings, the keys of its accounts or its default account change, not
  when a label does.

  ```yaml
  sources:
    spotify:
      plugin: spotify
      settings: { client-id: 0123456789abcdef0123456789abcdef }
      accounts: { family: { label: Family }, kids: {} }
      default-account: family
  ```

- What the source keeps of an account's sign-in is in `identity.json` of the node's state folder, beside the PINs,
  under `sign_ins`, by `<source>/<account>` (F-CFG-10, D87): never in a configuration document, an export or a log. A
  source's instance that is given another key starts without sign-ins. The node writes the file when someone signs in
  and when the service renews what it gave, by reading the file, changing that one entry and writing it whole, so that
  a PIN set meanwhile with `jukeletd pin` stays. Every program that changes the file, the node and `jukeletd pin`,
  `secret` and `hook` alike, does so while it holds a lock on `identity.json.lock` beside it, and changes what the
  file says at that moment: a PIN set while the node renews a token undoes nothing, and the other way round. The lock
  file is empty, stays, and is readable by the service's user only. On a file system without locks the programs go
  on without one, as before. A node without a state folder, as the demo, keeps sign-ins in memory, and they end with
  it; when the file cannot be written the sign-in holds in memory likewise. In both cases the node's log says so
  once, and once more when it is kept again, and a notice says so while it lasts.
- Going back to a program older than this row needs a hand: such a program refuses an `identity.json` with a
  `sign_ins` block and does not start. Before starting the older program, stop the node, take the `sign_ins` block
  out of the file (it is JSON; the PINs, secrets and webhooks beside it stay) and keep the file's mode. The accounts
  are signed in again after coming forward.
- `account.sign-out`, and `jukelet accounts sign-out <source> <account>`, sign an account out on the node: the source
  forgets what it keeps, the entry leaves `identity.json`, a sign-in under way for the account is over, and its tiles
  say "authorisation needed". The service is not asked: the agreement the account gave the household's app stays
  until its owner takes it back in the account's settings at the service.
- What is kept of an account that is taken out of the configuration, or of a source that is taken out or given another
  key, stays in `identity.json` and is not used; so does what is kept for an account whose source now runs with
  another app (`client-id`). Nothing removes it by itself (D181 of `plan-0.4.md`, decided 2026-12-05): a slip in a
  hand-written file must not cost a sign-in that needs a person at a browser, and an account or a source written again
  under the same key is signed in as before. So that no kept sign-in stays unseen, `account.notices` and `jukelet
  accounts notices` list each one that no account of the running configuration uses (`sign-in-kept-unused`), with why
  and with the command that removes it. The notice names the keys of the source and the account only: no token, no day
  and no name at the service, since what is kept is the plugin's and the node does not read it. `account.sign-out` and
  `jukelet accounts sign-out <source> <account>` take such keys too: the node removes the entry itself where no source
  runs for it, and an account the configuration names is signed out through its source, which also removes what
  another app left under its key. A node without a state folder lists and removes what it keeps in memory likewise. A
  sign-out of keys nothing is kept under is refused and leaves the state folder as it was: nothing is written, and no
  file is made. While the identity data cannot be read no such notice is given; the node's log says so once, and once
  when it can be read again. Two things are not listed: tokens kept before the app was recorded with them, under a
  changed `client-id`, until the service refuses them; and an entry under keys that an account of another plugin's
  source now has.
- A change of a Spotify source in the configuration makes its instance again, as above. An account that stays, with
  the same app, stays signed in as it is: a sign-in under way is finished with the new instance, and tokens that could
  not be written yet are not lost. An account whose app (`client-id` or `redirect`) changed starts anew. The client
  ID is kept with an account's tokens: under another `client-id` they are not a sign-in, the account is not signed in
  and the service is not asked with them, and they stay in `identity.json` until someone signs the account in or out,
  listed meanwhile as the bullet above says (D181); with the first `client-id` written back, the account is signed in
  as it was. The accounts of a source that is taken out of the configuration, or given another key or plugin, are let go
  of by the running node at its next step; what is kept in the file is as the bullet above says.
- The Spotify source answers a call for the account the call names (contract 0.11): each account has its own
  shelves, read with its own sign-in, and a profile whose account is not signed in is told that it needs a sign-in
  and is shown nothing of another account's. What plays an item is another matter: a network speaker plays a
  service's item with the account the speaker itself holds at the service, whatever account listed it.
- The sign-in of an account goes through the source's plugin (contract 0.10) and is started through the API, the WebUI
  or the CLI (D87, D180): `account.sign-in.begin` names a source and an account and gives the address to open in a
  browser and what to bring back from there. Since row B6 (D354 to D356) the node makes the sign-in's state, which the
  service sends back with its code: a random check of 16 bytes and, when the WebUI's page that begins the sign-in
  gives its origin as `origin`, a dot and that origin in base64url. The origin must be the request's own and local, as
  the relay page takes it (`origin-not-the-page`, `origin-not-local`). The relay page then sends the browser to
  `<origin>/accounts/finish`, which the node serves as the WebUI, and the page completes the sign-in with
  `account.sign-in.complete`, which takes the state and the code, or the service's `error`. Without an origin the
  relay page shows the address to copy, and `account.sign-in.finish` takes it, whole, as it takes an address of the
  household's own that a source's `redirect` names. Both answer `pending` while the source asks its service, and then
  who signed in or a typed refusal (`not-the-answer`, `not-begun`, `answered`, `refused-by-service`, `unreachable`); a
  code without its state is not the answer. A begun sign-in waits ten minutes for its answer, and ten more at most while
  the source asks its service. The first answer that comes for it, by either command, is the only one taken, until the
  source finds it not to be the answer or cannot ask its service about it. The node keeps begun sign-ins in memory only
  and writes nothing that was brought back to its log.
- `node.overview` names for each source with accounts the address its service sends a sign-in back to (`redirect`,
  contract 0.18's `redirect-address`, D358). The WebUI shows it as the Redirect URI to register. Where it is not the
  relay page, and where the WebUI is open at an address that the relay page does not count as local
  (`origin-not-local`), the WebUI begins the sign-in without an origin, opens the service's page in a tab of its own
  and takes the address the browser ended at, pasted back.
  `jukelet accounts sign-in <source> <account>` does both steps and reads the pasted address from the terminal, not
  from the command line, so that it stays out of the shell's history.
- Beginning a sign-in ends the one begun before for the account: what was brought back for the earlier one is refused
  from then on, even if the service was being asked about it, and its tokens are not kept. Once an account is signed
  in, the answer that signed it in, sent again within the ten minutes, is answered `signed-in`, so a client whose
  answer was lost asks again and is told. When the service cannot be asked,
  `jukelet accounts sign-in` sends the same again after ten seconds, six times at most, and does not begin again;
  where it gives up it says that the next run gives a new address.
- `account.notices`, and `jukelet accounts notices`, list what a household should know about its accounts: an account
  that is not signed in (`authorisation-needed`, S-19), a sign-in that runs out within 21 days as far as the source
  knows (`sign-in-ends-soon`, with the days left; for Spotify 180 days after the sign-in, D175), a sign-in that the
  source could not keep or that a node without a state folder keeps in memory (`sign-in-not-kept`), and a sign-in
  whose day the source cannot say (`sign-in-end-unknown`), and a kept sign-in that nothing uses
  (`sign-in-kept-unused`). The second needs a synchronised clock now; a node whose
  clock is not gives the others only.
- The day a Spotify sign-in runs out is counted from the time of the sign-in, read off the node's clock. If the clock
  was not synchronised then (ADR 0018), or the node runs with `--untrusted-clock`, that is kept with the sign-in: no
  day is given for it and no `sign-in-ends-soon`, and `sign-in-end-unknown` says so until someone signs the account
  in again with a synchronised clock. The time is not read again at a later renewal: the six months count from the
  sign-in, and a day counted from a renewal would be later than the service's (D175).
- `jukelet accounts spotify-app` walks through the registration of the household's app: the values for the service's
  dashboard (the redirect address `https://auth.jukelet.org/callback` among them), the client ID, which it checks as it
  is typed, the list of the app's users and the lines for the configuration. It then offers to sign in the first
  account that is not signed in. Only when the person agrees does it begin that sign-in, check on its address that the
  node runs the source with that client ID and redirect address, and carry the sign-in through; it begins none
  otherwise, since beginning ends a sign-in that is under way. It ends with the commands that sign the other accounts
  in.
- A call names the account it is for since contract 0.11 (row C1), and a play request the account whoever listens hears
  the item with since contract 0.14 (row D3, D210), which the Spotify Connect output plays with and an output that plays
  with a sign-in of its own, as a Sonos speaker, ignores.
- An output says, since contract 0.15, which services its devices play with an account they hold themselves
  (`own-accounts`): the Sonos plugin says it of `spotify`, the Spotify Connect output of nothing. Which account that is
  the household writes under the output, by the source (row D5, D208, D243):
  ```yaml
  outputs:
    sonos:
      plugin: sonos
      accounts: { spotify: family }
  ```
  The account is one of the source's `accounts`; a source that is not written, has no accounts or has no such account is
  a problem at `outputs.<output>.accounts.<source>`. It applies to every device of the output. Without it, such a device
  plays the source's items with the account the configuration gives the source for nobody in particular: the household's
  `core.account.<source>`, else `default-account`.
- One account of a service streams in one place at a time (F-OUT-6). A start of a source's item on an output is refused
  while another output plays an item of the same source, by the service, with the same account in a session of Jukelet's
  that is starting, playing or interrupted; a paused session does not hold the account, and going on with it passes the
  same check. The account of a session is the one whoever listens hears the item with, which the session keeps as the
  bullets above say, where the device plays with the request's account, and the output's, as above, where it holds its
  own. The refusal is `account-busy`, with the source, the account and the output that plays: the key is marked as
  refused, and `surface.screen` says why on the key, as `refused` (`because`, with `source`, `account` and `output`),
  while the mark stays; the node's log says it as well, and the rule log of a rule's action (D245). Every play that is
  refused says why on its key the same way. What someone else plays on a device, and a stream of the account outside
  Jukelet, are not known: the service may still stop one stream for another.

### Users as built

Since milestone 0.4, row B4 (2026-12-11), a node has users (F-USR-1, ADR 0023): the people who manage it through the
WebUI, the API and MCP, each with a role of ADR 0013 as ADR 0036 names them. They are identity data, never in a
configuration document, an export or a log (F-CFG-10, D340):

- The users are in `identity.json` of the node's state folder, beside the PINs, secrets, webhooks and sign-ins, under
  `users`, by name. Every program that changes them holds the lock on `identity.json.lock`, changes what the file says
  at that moment and writes it whole, readable by the service's user only, as for sign-ins above. The node reads them
  each time it needs them, so a change made beside a running node holds at once. A node without a state folder, as the
  demo, keeps them in memory, and they end with it. A user is (D341):

  ```json
  {
    "schema": 1,
    "users": {
      "ada": {
        "role": "administrator",
        "password": "$argon2id$v=19$…",
        "acting_profile": "dad",
        "own_profiles": ["dad"],
        "permitted_profiles": ["leo", "mia"]
      }
    }
  }
  ```

  The name, the key, is what the user signs in with and never changes; an audit trail records it. It has 1 to 32
  lower-case ASCII letters, digits and hyphens and starts with a letter. `role` is `administrator`, `member` or `guest`.
  `password` is the Argon2id hash of the password in the PHC string format, made as a PIN's hash is (D342). The other
  fields may be left out: `acting_profile` is the profile that owns what the user plays from the remote, the household's
  without it; `own_profiles` are the user's own private profiles and `permitted_profiles` those it is permitted, both
  empty without them. Nothing sets these three yet. A file with a user whose name breaks the rule, whose password is not
  an Argon2id hash in that format, or with a field not listed here is refused, as anything else in the file that this
  program would not have written.
- A password has 8 to 128 characters, counted as characters, not bytes; any character counts and there are no rules of
  composition (D342). It is checked against the hash by Argon2's verifier, in constant time. It is never written to a
  log, never returned by the API, and nothing the node prints shows it or its hash.
- A node always keeps one administrator at least: removing the last one, or giving it another role, is refused
  (`last-administrator`, D345).
- A node that has no user makes a setup code (D343): when it starts, or, if its users were all taken out of the identity
  data while it runs, at the next call that asks whether it waits. The code is 8 characters of Crockford's base32 (40
  random bits), shown as two groups of four, as `7KQM-2XRB`, kept in memory only, and made anew each time the node is
  without a user. It is said in the node's log and on its console, on standard output after what the program says when
  it runs, as "No one is set up yet. Open Jukelet's web page and enter the setup code 7KQM-2XRB." (D344), and nowhere
  else; `jukeletd demo` says one too, since its users are in memory. It is entered without regard to case, spaces or the
  hyphen, with `I` and `L` read as `1` and `O` as `0`, and compared in constant time. After 5 wrong entries the node
  makes a new code and says it again, and the control surfaces that show the code show the new one. Once the first
  administrator is made, the node makes no code while it has a user. While it has none, `user.create` is refused
  (`setup-needed`), so that its first user is always an administrator made with the code.
- The control surfaces show the code only when the page of the setup asks for it (`setup.show-code`, D344): every
  surface attached then shows, in place of what it shows, a screen of its own (`@notice`) with the words "Setup code"
  on its first key and each group of the code on a row of its own, one character a key, as large as an icon, where
  every surface of the station has 4 columns and 3 rows at least, as a Stream Deck of 15 or 32 keys; on a smaller one,
  each group is one key. A dimmed surface wakes and stays lit. A press on any of its keys leaves it on that surface and
  does nothing else; after two minutes, or when the first administrator is made, every surface shows again what it
  showed before. A surface that attaches meanwhile does not show it.
- The API has these operations (D346); who may call which is decided by row B5, and until then they answer whoever
  reaches the API, which listens on the machine only. `setup.status` says whether the node waits for its first
  administrator (`needed`). `setup.show-code` shows the code on the surfaces, refused with `conflict` once the node has
  a user (`setup-done`). `setup.finish { code, name, password }` makes the first administrator and answers with it;
  refused with `validation` for a name or a password that breaks the rules (`invalid-name`, `invalid-password`), with
  `permission` for a wrong code (`setup-code-wrong`), and with `conflict` once there is a user (`setup-done`).
  `user.list` gives each user's name, role, acting profile and two lists of profiles, never a password or its hash.
  `user.create { name, role, password }` (refused `user-exists`, and `setup-needed` before the first administrator),
  `user.remove { name }`, `user.set-role { name, role }` and `user.set-password { name, password }` (each refused
  `no-such-user` for a name that is no user's) change them, and say so in the log, without the password. A user who
  sets its own password gives the one it has, `current-password` (refused `current-password-needed` without it and
  `current-password-wrong`). A body of `setup.finish`, `user.create` or `user.set-password` that cannot be read is
  refused without what it holds.
- A lost password, the administrator's too, is replaced only on the machine, by whoever can log in to it (D347):
  `jukeletd user password <name> --state <folder>` reads the new one from the first line of standard input, asked
  twice and not shown on a terminal, holds it to the rule above and keeps its hash, under the lock; a running node
  takes it at once. Neither the API nor the WebUI replaces a forgotten password.
- Going back to a program older than this row needs a hand, as for sign-ins: such a program refuses an `identity.json`
  with a `users` block. Stop the node and take the block out of the file, keeping the file's mode; the users are made
  again after coming forward.

### Progress as built

Since milestone 0.2, row D2 (2026-12-01), a node keeps how far each profile got in each item (ADR 0012, F-PRG-1):

- The position is what the output reports about the request it was given, and only that (F-PRG-6). It is kept for
  the profile that owns the session (row D1). It is written to the node's state when the session pauses, ends, is
  replaced by another play or is taken over by someone else, when the node shuts down, and otherwise each time
  the position has moved 30 s since it was last written: a power cut loses at most that. A live stream keeps none.
- A play starts where its owner left the item where `core.resume` says so (D234), and from the start otherwise, as it
  does where the owner finished it or never began it; contract 0.4 hands the output the position (D25). What is
  paused, or plays, goes on from where it is: play and pause, the item pressed again by its owner, and an item the
  output let go of while it was paused, which play and pause plays again from there for whoever owned it.
- An item is finished when its playback ends or is left past the household's `finished-rule`, or when the output stops
  it by itself within 10 s of its end: it came to its end. An item that someone else's playback took over further from
  its end keeps where it was (F-PRG-6). Of an item of unknown length the core cannot tell an end from a failure or a
  takeover, since contract 0.4 does not tell them apart: where it stopped is kept, and it is finished when, played again
  from there, it stops by itself within 10 s. Once finished, it stays finished, also when it is played again from the
  start.
- The item that plays now, pressed again by its owner, goes on from where it is.
- An item's tile shows the active profile's progress in its top left corner: ✔ for finished, a bookmark for begun
  (F-PRG-7). The busy indicator covers it while the item starts.
- Not built: the draft's `progress: false` on a profile, the settable interval, and editing progress (F-PRG-5, with
  series in row D4).

### History as built

Since milestone 0.5 the configuration says whether the node keeps history and statistics, and for how long (F-STAT-1,
F-STAT-5, F-STAT-6, ADR 0017). The node records what each profile listens to and, with statistics, what it does, as
the end of this section says, makes totals of it and trims both.

```yaml
household:
  history: true              # off without it
  statistics: true           # interactions as well; off without it, and off without history
  retention:
    detail: 90d              # what was listened to, and interactions; 90 days without it
    totals: 3y               # the totals made of them; 3 years without it
profiles:
  dad:
    name: Dad
    home: music
    history: false           # nothing of Dad's listening is recorded
  leo:
    name: Leo
    home: stories
    statistics: false        # his listening is recorded, his presses are not
```

- `household.history` switches history on for the whole household; without it nothing is recorded for anyone
  (NF-PRIV-1). Once it is on, every profile's history is kept unless the profile says `history: false`. A private
  profile (`visibility: private`) is the exception: its history is kept only where it says `history: true` (F-STAT-6,
  threat model 4.8).
- `household.statistics` switches on the records of interactions as well (presses, blocked attempts and the like,
  F-STAT-2), for the profiles whose history is kept and that do not say `statistics: false`. Without history there are
  no statistics, whatever `statistics` says; it is not refused, so that one layer can switch history off without
  touching the statistics another one switched on.
- `household.configuration-history` (a boolean, on without it) is another history: the steps of the configuration's
  changes, kept beside the household's documents so that a change can be looked at and taken back (F-CFG-3,
  ADR 0044). `false` keeps none on disk; "Layers as built" says what changes then. It is not switched by `history`.
- A profile without history keeps its progress, the counters of its limits and its favourites all the same (C-06):
  where it left each item, which it finished and where it is in a series. Only the record of what it listened to, and
  the statistics made of it, are not kept.
- Switching history off, for the household or for a profile, records nothing more from then on: what plays for the
  profile at that moment ends in its history then, with the time it was heard until then. What was recorded before
  stays. Switching it on records from the next item on; what plays at that moment is not recorded.
- The node trims each profile's history to `retention.detail` once it knows the household date, and then each time
  that date changes, a bounded step at each tick: it erases the plays that started before the period, and a play
  without a date, or dated after the present date, with the next play that has one. A date more than a day past that
  of the last trim, beyond the days the node ran since, is used only once the node has run for a day with a trusted
  clock after it. A profile the configuration no longer has is trimmed the same way until its history is empty.
- The node folds each profile's history into totals of each day every quarter of an hour (ADR 0017), and a trim erases
  no play before the totals hold it: it waits for the fold, which goes first. It erases the totals of the days before
  `retention.totals`, with their day index. A profile the configuration no longer has keeps its name while totals of it
  are kept.
- `retention.detail` and `retention.totals` are periods: a whole number above 0 and `d` for days or `y` for years, up
  to 100 years. A period of days keeps that many household dates, today among them; a period of years keeps the dates
  since the same date that many years before (the 1st of March for the 29th of February of a year without one).
- `retention.detail: none` keeps the records only until the totals are made of them: the node keeps those of the
  present household date until the next trim, a date later. Totals are kept at least as long as detail; a year counts
  as 365¼ days where one period is in days and the other in years.
- Without `retention.detail`, detail is kept for 90 days on every device: the node does not know whether it runs as
  a full, a lite or an embedded node, for which ADR 0017 gives 90 days, 30 days and none.
- The household's profile that the node makes, where `household.profile` names none, keeps no history and no
  statistics (ADR 0014), also where the household keeps them; what plays for it is not recorded. A profile that
  `household.profile` names, or one keyed `household`, is a profile of the household's and keeps what it says.
- Where a profile's history is kept, the node notes when something it plays for the profile is first heard: the
  item and its title, the speaker, the station, what started it (a press on the device, the remote, a rule, or a
  queue that went on by itself) and the time. When the playing ends, is replaced or the node shuts down, it notes
  how long the item was heard, pauses and announcements left out, and whether the profile finished it. Nothing is
  noted for something that was never heard (only ever paused, too), for announcements, or for what another app plays
  on a speaker.
- Where a profile's statistics are kept too, the node notes, for the profile active on the station: each press on a
  placement of a screen, each press a rule refused with the rule, each time wrong PINs locked the switching to
  profiles with a PIN and each press that asked for one while it was locked (not which profile), and the count of each
  counter of limits when its date ended, with the least count a rule compared it with. A press is noted within two
  seconds, with the presses that came meanwhile; a power cut in those seconds loses them. The fold counts each in the
  totals of its day and erases it, so that the totals keep only counts, and a deletion of a history takes them too.
  At most 500 placements a day are counted by name; presses of more count as *other*.

### Favourites as built

Since milestone 0.2, row G1 (2026-12-03), a profile has favourites (F-ACT-14, decisions D66 to D68 of `plan-0.2.md`):

- The action `favourite.toggle`, on a placement or in a slot, without `with`, marks the item that the station's output
  plays or holds paused as a favourite of the station's active profile, or takes the mark away: the one who presses
  it, also while another profile's session plays. For a queue it is the entry that plays, not its container; for a
  radio station, the station. With nothing there, a press is refused and the key marked. Any item can be a favourite.
- The key shows 🤍 while what plays is not a favourite of the active profile, or nothing plays, and ❤️ while it is, as
  the PoC's key did; it takes no `icon`, as `playback.play-pause` takes none.
- An item's tile shows a heart in its top right corner while the item is a favourite of the active profile, unless
  the item is unavailable or offline, which says why a press does nothing. The now-playing widget shows it in its top
  left corner, beside the owner's badge; the busy indicator covers it while the item starts.
- Favourites are kept in the node's state, the collection `favourites`, under `<profile>/<item>`, and come back after
  a restart; without a state folder, as in demo mode, they last while the node runs.
- Since milestone 0.4, row C2 (decided by the owner on 2026-12-07), a favourite is also marked at a source's account,
  and its mark taken away there, where two things hold: the source has the permission `favourites`
  (`sources.<key>.permissions: [favourites]`), and the behaviour `core.favourite.to-account` is `true` for the profile
  and the item. The behaviour is `false` unless set, and is set for the household, an item type or an item, for everyone
  or for one profile, or by a mode, as `core.account.<source>` is. Both are read under the mode of the station where the
  favourite changed. Through the API they are read under the modes of every station where the profile is active: the
  mark is written only if none of them says no, and nowhere, as the log says, where they name different accounts; for a
  profile active on no station, the household's and the profile's own values count. The account is the one the profile
  hears the item with (`core.account.<source>`): a profile that names no account of its own writes its marks to the
  source's `default-account`, the household's, when the behaviour is `true` for it. The node asks the source's
  `set-favourite` (contract 0.13) when the favourite changes on the deck or through the API, as a press to play asks. A
  mark the source cannot take now is kept by the node, in memory only, as the latest wish for the source, the account
  and the item: a later change of the same favourite takes its place, and the latest is always sent, since a mark asked
  twice is made once and the node cannot know what the account has meanwhile. A source that answers that its answer is
  on its way is asked again at every step of the node, which costs nothing much of a plugin that answers from memory, as
  the Spotify plugin does; one that asks the marks to wait, because of its own count of marks or because its service
  said so, holds back the marks of that account for as long as it said, and nothing else of the source. What is kept is
  sent once the wait is over, the oldest first, and the permission and the behaviour are read again before it is, the
  behaviour under the modes the change was made under and under those of the stations where the profile is active then,
  so that a mode started meanwhile that wants no marks stops it; the account is read again under the same modes, and a
  mark kept for an account the profile no longer hears the item with, or that the configuration no longer has, is given
  up without the source being asked. A kept mark is therefore stricter than the same press sent at once: it is read
  under the press's modes and the modes of every station where the profile is active then, so a press kept on one
  station is given up if another station where the profile is active names another account or wants no marks at the
  account. At most 50 marks are kept, for 5 minutes at most: a source that sends five marks of an account in 30 seconds,
  as the Spotify plugin does, sends 50 in that time. A mark kept longer, one more than 50 (the oldest goes), one whose
  source or account is no longer in the configuration, one whose account is signed out, or found signed in anew or again
  (perhaps by someone else), one the source refuses, and one whose permission or behaviour no longer holds, is given up;
  so is everything kept when the node stops, which the log says; only a crash loses kept marks without a word. A mark
  the source was asked for, and answered that its answer is on its way, may still be made after it is given up, since
  the contract has no way to take a question back: the log says so then, and says once that such a mark is kept. The log
  says at each step whether a mark is kept, written or given up, and where the favourite stays then: on the node only
  for a mark, at the account only for one taken away. Nothing writes a given-up mark later. Taking a mark away with the
  behaviour `true` takes it away at the account too, also when it was made there in the service's own app: the node does
  not know who made it. A favourite marked at the account in the service's app is not read back, and the favourites the
  node had before are not written to the account. The Spotify plugin sends at most five marks of one account in 30
  seconds, counting only those the service may have acted on; one more is answered `rate-limited` by the plugin itself
  until the oldest is 30 seconds old. After a real `429` of the service to a mark the node does not hold the source
  back, but the plugin's client holds every request of the app itself until the wait the service said is over.
- The API's query `profile.favourites` lists a profile's favourites, the one marked last first, with the title of each
  item the node knows; its command `favourite.set` with `{ profile, item, favourite }` marks one or takes the mark
  away. An item the node does not know is not marked (`unknown-item`), unless it is an entry of a series, as for
  `progress.finish`; a mark can be taken away from any. A list of favourites to play is a collection of row G2
  (`favourites-of`).
- The record of a favourite keeps the item as the node knew it when it was marked: its title, the forms it plays in, its
  type and whether it has entries, so that a collection of favourites plays one after a restart before its source
  describes it again, as a series plays the entries it kept (D62). Records written before G2 keep only the mark: such an
  item is passed over while no source describes it. A mark set again with `favourite.set` while the node knows the item
  keeps the item as it is now, if the record keeps none or another, and leaves the favourite where it was in the order;
  the key would take the mark away.

### Collections as built

Row G2 of `docs/plan-0.2.md`, F-COL-1, with D74 to D76 decided by the owner on 2026-12-03.

```yaml
collections:
  lullabies:
    name: "Kołysanki"
    static: [itm_…, { source: files, path: lullabies/moon.mp3 }]
  latest-episodes:
    name: "Najnowsze"
    smart: { latest-children-of: { source: pods, path: feed/stories }, limit: 5 }
  random-stories:
    name: "Losowe bajki"
    smart: { random-of: { source: files, path: stories } }
    behaviours: { core.on-enter: play, core.next: shuffle }
  favourites:
    name: "Ulubione"
    smart: { favourites-of: profile }
screens:
  home:
    placements:
      lullabies: { order: 10, collection: lullabies }
```

- A collection has a `name`, which its key shows unless the placement has a `label`, and either `static`, the items it
  lists in the order written, at least one, or `smart`, one rule (D75):
  - `latest-children-of`: the entries of a container that its source released last, the latest first, and after them
    those it gives no date, in its order; `limit` of them, 10 unless it says, from 1 to 100.
  - `random-of`: `limit` entries of a container, 10 unless it says, drawn at every press, each once. Only the
    container's own entries count, not those of the folders inside it. The core has no source of chance: the draws after
    each start of the node are the same, as for `core.next: shuffle`. F-ACT-10's "random story" (row D4 of 0.3) is a
    key of such a collection with `limit: 1` and `core.on-enter: play`: a press plays one entry drawn from the
    container, and nothing follows it:

    ```yaml
    collections:
      random-story:
        name: "Losowa bajka"
        smart: { random-of: { source: files, path: stories }, limit: 1 }
        behaviours: { core.on-enter: play }
    ```

  - `favourites-of`: the favourites of a profile (F-ACT-14), the one marked last first: `profile` for the active profile
    of the station where it is pressed, or the key of a profile. It takes no `limit`. A profile keyed `profile` cannot
    be named so, and the configuration says it.
- Entries that are themselves containers are passed over by the first two rules; a static collection or one of
  favourites may hold an album or a folder, which its list enters. "Recently played" and "most played" need the history
  of milestone 0.5.
- A collection is an item of the type `collection` with entries and no form of its own (D74): a placement shows it with
  `collection: <key>`, and a press does what it does on any container, as `core.on-enter`, `core.sort` and `core.next`
  say. They are set for one collection in its `behaviours`, for everyone and under `profiles`, as an item's are, or for
  every collection by the type `collection`. Its identifier is derived from its key; `items` does not set it.
- What a smart rule makes is made at every press and kept nowhere (D76): a collection of a container's entries asks the
  container's source to list them, as a press on the container does, and a source that does not answer marks the key. A
  container written as an identifier is one the node must know where it is: one that a placement, a series or a list it
  showed holds. A static collection lists the items its sources describe now, and passes over the others; one of
  favourites lists them as their records keep them. A collection with nothing in it marks its key, and the log says so.

### Oops as built

Since milestone 0.2, row E3 (2026-12-03), a household may undo a press made by mistake (F-ACT-3, decisions D70 to
D73 of `plan-0.2.md`):

- Before a press that starts an item on a station's output (an item's key, "continue series", next, previous, or play
  and pause that plays again) and before every list of steps that runs and starts an item or moves the volume the
  output heads for, the station keeps what its output played of Jukelet's (the item, its queue, its position and its
  owner) and its volume. A list that does neither, such as one that only marks a favourite, pauses, or sets the volume
  the output already has, keeps nothing and leaves the state of the press before it, as a single press that starts
  nothing does (D70, narrowed by the owner on 2026-12-03). A press on a container whose entries play (D74, row G2), a
  collection among them, also through a list of steps, takes the state at the press and keeps it once the first entry
  starts, which may be after the source lists the entries; if none starts, nothing is kept, unless the list moved the
  volume. If another surface of the station kept a press or ran an oops meanwhile, or the station was given another
  output, the waiting press is not kept; its household time runs from the press. A paused item is kept as nothing
  played. One state is kept per station: a later press replaces it, a refused press keeps the one before, and an oops
  keeps none. What another client plays on the output is not kept, and a station given another output keeps nothing.
- The action `playback.oops`, without `with`, on a placement, in a slot or as the last step of a list, plays the
  kept item again from its position, with its queue, for its owner, unless it still plays in the same request: a
  list that only set the volume leaves it as it is. With nothing kept as playing, it stops the output while the
  output still plays what the press started or an entry of its queue, and leaves alone what another client plays
  since. The volume goes back to what it was, within the station's ceiling now. While the output still plays what
  the press started, or an entry of its queue after it, its owner's records of that item and of the entries played
  since are put back as they were before the press, and no more of them is noted; once all of it has ended, the
  records are left, as another station may have changed them since. The key shows ⏪.
- The state is kept for `household.oops-within`, 5 minutes without it. With nothing kept, or after that time, a
  press is refused and marks the key; so is one whose item cannot play again, which changes nothing and keeps the
  state. A list that ends in a refused oops is refused as a whole. A step `playback.oops` that is not the last of
  its list is refused, as a step that switches the profile is. The API has no command of its own for it.

### Series as built

Since milestone 0.2, row D4 (2026-12-03), the section `series` makes series from a source's structure (ADR 0012,
F-PRG-2, F-PRG-8, decisions D61 to D64):

```yaml
series:
  sam:
    name: Strażak Sam
    recipe:
      from: { source: files, path: Strażak Sam }
      order: number                    # source (the default), number, released or title-pattern
      # title-pattern: "S{season}E{episode}"   with order: title-pattern
    corrections:
      - { hide: { source: files, path: Strażak Sam/intro.mp3 } }
      - { rename: itm_…, name: "1. W górach" }
      - { move: itm_…, after: itm_… }  # without after: to the front
```

- The recipe's `from` is a container at a source. Each of its entries that is a container is a season of that entry's
  entries; the entries that are not containers are a season of their own, named after the series and first. A
  container without containers in it is one season (D64). A container within a season, such as the folder of one
  disc, is not an entry, and the log says so; each container gives its first 500 entries, and the log says when it
  has more. Seasons keep their source's order, and the entries of each
  are ordered as `order` says: `source`, as the source lists them; `number`, by disc and track from the files' tags, an
  entry without a disc on the first; `released`, by the moment of release, the earliest first; `title-pattern`, by the
  season and episode numbers that the pattern finds anywhere in a title, without regard to case. The pattern has
  `{episode}` once, `{season}` at most once, and text between two numbers. Entries that an order has nothing for come
  after the others; entries it cannot tell apart keep the source's order. The draft's `order: [album-date,
  track-number]` list and `kind: albums` are not read: a container's own structure says what its seasons are.
- The list a recipe made is kept in the node's state, the collection `series` (D62), with the time it was last
  refreshed. It is listed when the node starts, when the series' recipe changes, and every hour while the node runs
  (D63); the API's `series.refresh` comes with the commands of row D4. A refresh keeps the entries in their order,
  appends new ones in the recipe's order, and keeps an entry that its source no longer lists as lost. A recipe that
  changed makes the list anew. A source that cannot be reached leaves the list as it was kept, and the log says so.
  The list of a series that leaves the configuration goes from the node's state with it.
- Corrections name entries by identifier or at their source and are applied in order to the kept list, each time:
  `hide` leaves an entry out of the series, `rename` shows it with another name, `move` puts it after another entry
  or, without `after`, to the front. One that names an entry the list does not have changes nothing. The draft's
  insert and remove are not built: a hidden entry is removed, and an item that is not at the recipe's source is not an
  entry.
- A placement with `series: <key>` is "continue series" (F-PRG-3; row D4, 2026-12-03). A press plays the entry that
  comes next for the station's active profile, as the behaviour `core.series.mode` says there: `next` (the default), the
  first entry the profile has not finished, from its start; `resume`, the unfinished entry the profile played last,
  where it left it, or else the first unfinished from its start. Which entry was played last is a count in each progress
  record (`played`), which the node raises with every record it changes; the core has no clock. `unlock` is not a mode
  but a rule's restriction (row B6, D155), and as a value of the behaviour it is refused. The mode, like `core.next`, is
  set for everyone or a profile, on the item type `series`, a screen or the placement. After the entry, the series' next
  entries play, also those finished before, unless `core.next` is `none` there; `playback.previous` goes back through
  those before it. An entry its source no longer lists, that the station's output cannot play or that the active profile
  does not see is passed over, by the choice of what plays as by what follows. A press on the key while its entry plays
  goes on from where it is, in either mode, as a press on an item's key does. Records kept before the count read as 0,
  and of those the first begun in the series counts as played last. The list kept has each entry's forms, so that after
  a restart the series plays from it before its source answers (D62). A form that no longer works, such as a URL whose
  signature expired, fails as a start does until the series is listed again, which happens when the node starts; a
  source should not put credentials into its forms, which the node's state keeps. `core.series.mode` is not set on
  items: a series is none.
- A placement with `series-entries: <key>` (row B6, D156) opens the screen of the series' entries, `@series/<key>`,
  which the core makes: a key after "back" for each entry that the station's output plays and the active profile sees,
  in the series' order, named after the series; under a rule's `unlock`, those up to the first not finished (D155). It
  is made again when what it lists changes, as when an entry is finished. An entry pressed there plays, and after it the
  series' next entries that the profile sees and the output plays, as `core.next` says for the profile and the type
  `series`: `none` stops, `shuffle` draws them, `container` and `series` go in the series' order; under `unlock` they go
  in the series' order, passing over what a `play: deny` keeps from the profile, as a draw would mostly meet locked
  entries. While the screen would show no entry, as before the series is first listed, a press is refused with
  `SeriesRefused`, as one of "continue series" is.
- The key is named after the series unless the placement has a label, shows that it plays while an entry of the series
  plays, and has the badge "12/70" in its top right corner: how many of the entries a press chooses from the active
  profile finished, of how many there are (F-PRG-7); an entry the output cannot play or the profile does not see is not
  counted, so the count is full when a press has nothing left to play. A press when every entry is finished, or before
  the series has any, plays nothing, marks the key refused and says `SeriesRefused` (D65); the badge then reads "70/70".
  The draft's gesture `play.continue-series` with `with: { series }` is not built: the placement does what it would.
- The API (row D4): the query `series.entries` gives a series' list after the corrections, with its seasons, the time it
  was last listed and, for a `profile` given, how far that profile got in each entry. `progress.finish` marks an item
  finished for a profile, where it was left staying, also an entry its source no longer lists; `series.step-back` makes
  the last entry, in the order of the series' list, that a profile finished unfinished and from its start. "Continue
  series" plays it next when the entries before it are finished and, in mode `resume`, no other entry was left part-way,
  which it resumes first; the list is the household's, so an entry that a station cannot play or hides from the profile
  is stepped back as any other. `series.restart` starts every entry the profile began from its beginning, unfinished,
  keeping what is known of its length, and raises the reset generation of each such record (ADR 0012), which merging
  between nodes will read; `series.refresh` has the series listed now. A series, a profile that no station offers, or an
  item the node does not know is refused with `no-such-series`, `no-such-profile` or `unknown-item`. Each change of a
  record says `ProgressCorrected`, and the keys show it at once.

### Trees as built

Since milestone 0.3, row E1a (2026-12-03), a placement opens a source's category tree (ADR 0016, ADR 0032, D49):

```yaml
screens:
  home:
    placements:
      stories: { order: 10, explore: files/Bajki }
      everything: { order: 20, explore: files, label: Wszystko }
```

- `explore` names a source of the household's and, after a `/`, the key of a node of its tree: for the local files
  source, a folder's path below the media folder, as an item's identifier is; the files at the top of the media folder
  are the node `.`. For the radio source, `stations` (the stations of the configuration), `countries`, `languages`,
  `tags`, and one of theirs, as `country/PL`, `language/polish` or `tag/jazz`, as the directory names them (row E1b):
  the tree offers the 1000 tags with most stations, a placement may name any other, and a tag with a `/` is none the
  tree knows; for the podcast source, `feed/<key>`. Without a node it opens the tree's roots. A source that is not in
  `sources` is an error; a node the tree does not have, or a source that offers no tree, is found when the key is
  pressed: the key is marked as refused and the log says why.
- Without a `label` the key is named after the node key's last part, or after the source's key for the roots and for a
  node whose key's last part is `.`, as the top of the local files tree is. The screen it opens is named as the key is,
  unless the node is among the child nodes of a screen of the tree already shown on the station, whose name it then
  takes.
- A press opens a screen the node makes, `@tree/<source>/<node key>` (`@tree/<source>` for the roots), paged as the
  list of a container's entries is: "back" first unless the template has it, then the node's child nodes in the tree's
  order, each a key that opens it under its name, then the node's entries in the tree's order, each a key that plays or
  enters its item as the behaviours of its type say (F-BEH-3). An entry hidden for the active profile (`core.hidden`)
  is left out. The node asks the tree for at most 500 child nodes and 500 entries.
- An entry pressed there is followed by the entries after it on the screen, as `core.next` says for the household and
  the profile (`container`, `shuffle`, `series` or `none`); a node is no item, so the rungs of item types and items do
  not apply to it.
- Since row E2 (2026-12-03) the section `trees` holds trees the household writes itself (ADR 0016, F-EXP-3), which a
  placement explores as it explores a source's tree, by the tree's key (D115):

  ```yaml
  trees:
    business:
      roots:
        - key: podcasts
          name: Podcasty biznesowe
          from: [pods/feed/money, pods/feed/markets, radio/tag/business]
          order: newest
        - key: kids
          name: Dla dzieci
          children:
            - { key: sam, name: Strażak Sam, items: [itm_…], from: [files/Bajki/Strażak Sam] }
  screens:
    home:
      placements:
        business: { order: 30, explore: business/podcasts }
  ```

  - A tree has at least one root. Its key is not a source's: a placement names either by its key. A pack's tree has its
    pack's namespace in its key (`classic-tales/tales`), and a placement explores it, or a node of it, as
    `classic-tales/tales` and `classic-tales/tales/grimm`: where the first word names neither a source nor a tree, the
    first two are the tree's key (row B2 of `plan-0.6.md`, D362). A pack whose namespace is also the key of a source or
    a tree of the household's is left out, as both would be named alike (D365).
  - A node has a `key`, unique in its tree (lower-case letters, digits and hyphens), a `name`, and at least one of:
    - `children`: its child nodes, in their order;
    - `items`: items, written as a placement's `item` is;
    - `from`: nodes of sources' trees, written as `explore` is, `<source>/<node key>` (D116).
  - Its screen shows its child nodes first, then its items, then the entries of the nodes `from` in their order, each
    item once. A node's `children` replace the child nodes of the nodes it lists `from`.
  - `order: newest` puts all its entries the newest first by the day their sources released them, and those without
    one last in the order they had; `listed`, the default, keeps the order above.
  - A placement's `explore` is checked against the tree: a node it does not have is an error.
  - The node asks the trees of the sources it lists `from` together when it is opened, at most 500 entries of each. One
    that does not answer is said in the log, and the others are shown. When none answers, a node with children or items
    of its own shows them; one without is refused, as a node of a source's tree is. A node that would show nothing,
    as one whose items the node knows nothing of or whose entries are all hidden for the profile, is refused too.
  - A node without `from` opens without asking any source.
  - Names are text: the message keys of the draft in section 5 wait for the catalogue of ADR 0024.
- What a node lists is kept (milestone 0.3, row E3, F-EXP-9):
  - A node opens once its source has listed a page of it, 100 child nodes or entries; the next page is asked when a
    surface is a page short of the end of what was listed, and a node lists at most 500 of each. A source that answers
    `timeout` to a page is asked again for that page, not from the first.
  - What a node of a source's tree listed is kept in the cache of A3 for 30 days from its last use (D117), or for as
    long as its source lets the entry in it that is kept the shortest be kept, if that is less; a listing with an
    entry that its source does not let be kept is not kept (`cache-for` of contract 0.11, D185 of
    `plan-0.4.md`). A node whose
    source answers `timeout` opens at once as the cache kept it, and is made again when the source answers; one whose
    source is out of reach, or does not answer within 10 s, is shown as kept and said in the log. A first page does not
    replace a longer listing in the cache, and is shown with what the cache kept beyond it.
  - The pages that exploration asks of a source, of trees and of containers, are at most its `requests-per-second`
    (D118); a page over it waits, as for an answer of `timeout`. A container's entries are listed whole once begun, up
    to five pages, and what they took over the rate is paid before the next listing starts. Playback is not counted and
    never waits. A change of the rate alone keeps the source's plugin.
  - Going back to a node is instant: its screen is kept while a surface may come back to it.
- A node is searched by letters (milestone 0.3, row E4, F-EXP-4, C-17):
  - A node's screen that takes more than one page of the surface that opened it has a key 🔍 after "back" (D122). A
    press asks the node's trees for all it has, page after page within each source's budget: up to 500 child nodes and
    500 entries, as when it is listed; what a source does not answer within 10 s is searched as the cache kept it.
  - Its letters open, `@letters/<keys typed>[:<group>]/<source>/<node key>`, as the profile's language writes them
    (D119): the profile's `language`, else the household's, else English. The alphabets are those of
    `crates/jukelet-core/data/alphabets.txt` (D120); a language it does not have searches with English letters, and the
    node says so in its log when it reads the configuration.
  - The keys are every letter of the alphabet where they take one page of the surface that began the search; else its
    base letters, a letter without its diacritics; else the base letters in groups that do, as `ABC`, which open their
    letters or narrow at once as `core.letters.groups` says (D121). Where the search has all the node has, only the
    keys that find something are there.
  - A letter finds the names that have a word starting with it, whichever word (C-17): `M` finds "Thelonious Monk".
    A base letter finds its variants too (`L` finds "Łódź"), and a variant finds only itself (`Ł` does not find "Lis");
    a letter that the alphabet does not list is taken as the letter its Unicode decomposition starts with (`E` finds
    "Émile"). Words are told apart by what is neither a letter nor a digit, and compared in capitals. An entry is
    searched by its name as shown, `core.label` where it is set, and one hidden for the profile is not found.
  - What the letters typed found opens at once, `@found/<keys typed>/<source>/<node key>` (D122): "back", then a key
    🔤 that opens the letters that narrow it further, then the child nodes and the entries found, in the tree's order.
    A letter that finds nothing is refused.
  - Where the node has more than 500 entries, the first letter asks the tree's `entries-by-prefix` for that letter and
    each of its variants, and finds what it answers and what was listed; further letters narrow that. A tree that
    does not search, as none of the sources of 0.3 does, is narrowed from what it listed. One that has not answered
    within 10 s is said in the log, and what it found so far is shown; a letter for which it found nothing asks again
    when it is pressed again.
- Rules govern which nodes a profile may explore (row E5), as "Rules as built" says.
- Not yet: the icons of nodes, and sorting a node's entries by title; a key for
  names that start with a digit, and searching by typing on a phone or through MCP (F-EXP-4). A query that a source
  runs, as `query: { tags, language }` in section 5, is not built (D116).

### The item menu as built

Since milestone 0.4, row E2 (2026-12-05), a profile that may pin has a menu on the items it finds in exploration
(F-EXP-6, D170, D186 to D193):

```yaml
profiles:
  explorer:
    name: Explorer
    home: music
    screens: [music, jazz]
    exploration: { pin-items: true }
```

- A long press on the tile of an item on a node of a tree, on what a search found or on the entries of a container
  opens the item's menu, `@menu/<item id>`, under the item's name, unless the key's placement binds a long press of
  its own. For a profile without `pin-items`, and on every other key and screen, a long press does what
  `core.gesture.long-press` says, as before.
- The menu has two keys after "back": ❔ says the item's name, as `say.tile-name` says a key's (the message
  `tile-name`), and 📌 pins the item. "Back" returns to the list the menu was opened on.
- The item is pinned to a screen of the library that the profile has: its `home` and the screens of its `screens`.
  With one such screen it is pinned there at once; with several, `@pin-to/<item id>` shows them, each a key named
  as its screen, the home first and the others by their keys. A profile without `screens` is offered its home alone.
- A pin is a change of the household's documents (ADR 0044), as one made through the API: the placement
  `screens.<screen>.placements.pinned-<item id without "itm_">` with `order` and `item: { source, path }`, and neither
  a label nor an icon, so the tile shows what the item's source and the overrides of `items` give it. The order is
  that of the screen's last placement and 10 (`new-placement: end`, the one rule of F-SCR-4 that is built), and 10 on
  an empty screen. The placement is written into the document that holds the screen, and is a step of the
  configuration's history of the kind `node`, which `config.revert` takes back, as does dropping the placement with
  `config.change`. There is no undo on the device.
- After the pin the surface is back on the list, and the station says where the item went (the message `pinned`, of
  the kind `pinned`, with the screen's name) in the language and the voice of the profile, if it has a voice.
- A press that would pin is refused, with its key marked, where:
  - the screen already places the item, also in a placement that the profile does not see (one of its
    `hidden-placements`, or of an item hidden for it): a screen has an item once. The order of a new placement is
    likewise counted from every placement of the screen, seen or not;
  - the profile may no longer pin, or no longer has the screen that was chosen, because the configuration changed
    while the menu or the choice was open: both are asked again at the press;
  - the change of the configuration is not made: the node cannot write the configuration's folder or its history, or the
    configuration with the placement is not valid, as on a screen with a fixed layout that has no key left for one more
    placement. The log says why.
- While a pin is being placed, a further press on 📌 or on a screen to pin to is left.
- Not yet: the other placement rules, a menu on the entries of a series, and pinning from the WebUI or through MCP.

### Rules as built

Since milestone 0.3, row B1 (2026-12-03), a household writes standing restrictions, checked on every command that
starts an item or changes the volume (ADR 0009; D95 to D98 of `plan-0.3.md`):

```yaml
rules:
  quiet-hours-hall:
    scope: { output: sonos/hall }
    if: { time-between: ["20:00", "07:00"] }
    then:
      - restrict: { volume.max: 25 }
        feedback: { badge: max }
  mia-no-scary-stories:
    scope: { profile: mia }
    then:
      - restrict: { play: deny, items: [ { source: files, path: Bajki/Straszne } ], types: [episode] }
        feedback: { badge: lock }
```

- `scope` says whom a rule binds and is required: `household`, or exactly one of `profile` (a profile's key: the rule
  binds while that profile acts on a station), `station` (a station's key) and `output` (`<output>/<device>`, as a
  station's `output` writes it; one that no station uses is an error).
- `if` is optional, exactly one of `all` and `any` (lists of conditions; an empty `all` holds, an empty `any` does
  not), `not` (one condition) and `time-between` (two times of day as `HH:MM`, which differ; a window whose start is
  later than its end runs over midnight, and the end is not in it). Conditions nest at most 8 deep. The time of day is
  the household's (its `timezone`), from the time service (ADR 0018): an uncertain time is used as it is, and before
  the node has read any clock a `time-between` does not hold (D98), so its `not` does.
- `then` is a list of at least one effect, each a `restrict` with exactly one of:
  - `play: deny`, with an optional item filter (D95): `items`, references to items as a placement's `item` writes
    them, and `types`, item types (`track`, `album`, `folder`, `episode`, …). An item named selects itself and every
    item inside it, at any depth; a type selects every item of that type; without either the restriction selects
    every item. An item is inside a container that its source says it is in (D99: the folders above a file, the feed
    of an episode, the radio directory for its stations), however the node reaches it: from a list, a key or a
    favourite of its own, a tree, or kept from before a restart. It is also inside what the node listed it through,
    as the episodes of a series are through their season and the series' container, also when they are restored;
  - `volume.max`, from 0 to 100 per cent;
  - since row E5 (2026-12-04), `explore: deny`, with an optional filter of nodes (D123): `nodes`, the nodes of trees it
    denies, and `except`, the only nodes it lets be explored, each written as a placement's `explore` writes it
    (`<source>`, `<source>/<node key>`, or a node of a tree of the configuration). Without `nodes` it denies every
    node. A node is inside another that is itself, that it was reached through, or of the same source whose key
    continues the other's after `/`, as a folder is in the one above it; `<source>` holds the whole tree. A node of a
    tree of the configuration is inside its parents there, whose keys do not say so. `nodes: []` is an error;
  - since row B6 (2026-12-04), `unlock`, the keys of series (D155): of each, the entries after the first one the
    profile has not finished are kept from it, as "Series as built" says. It takes no filter (`items`, `types`, `nodes`
    or `except`); `unlock: []` and a series the configuration does not have are errors.
- `feedback: { badge }` is `limit`, `lock` or `max`; without it `lock` for `play`, `explore` and `unlock` and `max` for
  `volume.max` (D97). `explore` and `unlock` do not take `max`.
- Since row D4 (F-RULE-5, D110), `feedback` may take `say`, the household's own words by language tag, as `say: { pl:
  "To już wszystkie bajki na dziś.", en: "No more stories today." }`. A press that the restriction refuses
  (`Event::PlayRefused` of an item, a folder or a collection, `Event::ScreenRefused`, `Event::ExploreRefused`) hears the
  words in the language of the station's active profile, in its voice, as "Speech as built" says: an announcement of the
  kind `refusal`, with the priority 2, that waits at most 10 s, once a press; the profile is the one that pressed, also
  when a rule of the same moment switches it. Without words in that language, for a refusal of a rule's action, and for
  the next item of a queue that goes on by itself, which no one pressed, nothing is said, and the badge is the feedback.
  `volume.max` takes no `say`: a press at its ceiling is no refusal, and the keys show `max`. A tag's primary subtag is
  `en` or `pl`, the languages of the node's messages; the words are said without the spaces around them and are not
  empty; two tags of one language are an error. The core holds no words of its own for a refusal: they are the
  household's (D110). The words are made ahead of time with the core's messages, so that they are said offline too, and
  a recording of the same text is said instead of them.
- Since row B4 (D145), a `play: deny` whose feedback is `limit` shows before a press: the key of an item it denies to
  the active profile shows 🌙 (the badge `limit`) while it does, and so does the key of a folder or another container it
  denies, of a collection whose items it all denies (or the container whose entries it lists; never one of favourites),
  and of a screen of the library whose keys that play or open something are all items so denied, with at least one. A
  press does not enter such a container, collection or screen: it is refused with the rule and its feedback
  (`Event::PlayRefused`, `Event::ScreenRefused`), and the rule log keeps it (`command: open` with the screen for a
  screen). The 🌙 follows the rule: it comes when a count reaches the limit or a window opens, and goes with another
  profile or the next day. `lock` and `max` of a `play: deny` show only when a press meets them. Where several rules
  deny an item, the first by key order gives its badge, as it gives the refusal.
- Several restrictions on one key: any `play: deny` that selects an item refuses it, and the lowest `volume.max`
  holds; the rule named is the first by key order. A press on a denied item is refused (`Refusal::Restricted` with
  the rule and its feedback), the key is marked as refused and the log names the rule; a list of steps that would
  start a denied item is refused as a whole before any step runs. A denied entry does not start by itself either: a
  queue going on stops there.
- The ceiling of a station's volume keys is the lower of the active profile's `volume.max` and the lowest
  `volume.max` of the rules that apply; it is settled again after every step, so a window that opens changes it
  without a press. A ceiling that falls below the volume does not lower it (F-RULE-3). A volume key that goes no
  higher, and a `volume.set` above the ceiling, show the badge `max`.
- The API's query `rules.explain` says what holds now for a station, a profile and optionally an item (D96).
- Exploration (F-EXP-7, D123, D124). Mia may explore only the radio's branch for children, and nobody rock at night:

  ```yaml
  rules:
    mia-children-only:
      scope: { profile: mia }
      then:
        - restrict: { explore: deny, except: [radio/tag/children] }
    no-rock-at-night:
      scope: household
      if: { time-between: ["19:00", "07:00"] }
      then:
        - restrict: { explore: deny, nodes: [radio/tag/rock] }
  ```

  - Any `explore: deny` that selects a node keeps it from the profile, so several `except` lists intersect.
  - A key of the library into a denied node keeps its place with the badge of the rule's feedback, `lock` without it,
    and a press on it is refused with the rule's name (`Event::ExploreRefused`), in the log and the rule log too
    (`command: explore` with the node). Denied nodes are not shown on the screens of trees, not
    found by a search by letters, and not asked for by a tree of the configuration's `from`.
  - Under `except`, the top of a source's tree, `explore: <source>`, shows the allowed branches of that source.
  - What the rules allow is settled again after every step: a surface on the screen of a node that becomes denied, or
    of a search of it, leaves it for the screen before, a library screen where the whole branch is denied; so does one
    on the top of a tree whose allowed branches changed, and a node whose tree answers after it became denied does not
    open; nor does a node of a tree of the configuration whose `from` the rules changed, which a press asks for again.
    A node of a tree of the configuration whose child nodes the rules all hide and that lists nothing else is refused
    as not listed; one that lists only denied nodes is refused by their rule.
    A screen is one for every surface of a station: it stays while one surface reached it by a way that is allowed,
    as through a branch of `except`; a surface that leaves and comes back keeps its way.
  - `explore` keeps nothing from playing; that is `play: deny`. A profile's `exploration` of section 5 is not read: the
    rules govern exploration instead (D123). Exploration behind the PIN and a filter of explicit entries are not built.
  - The API's query `source.search` (milestone 0.4, row E3, D235 to D239) searches a source's catalogue for a profile
    as it acts on a station, with the account `core.account.<source>` names for it under the station's mode. It is
    refused when an `explore: deny` that binds the profile there selects any node of the source's own tree, one
    branch included, since a search finds what every branch holds; a tree of the configuration over the source's
    nodes is another tree and does not refuse it. What it finds that `play: deny` or `unlock` keeps from the profile is
    found with the rule and its badge, as its key would show it.
  - The API's query `tree.list` (milestone 0.5, row W2, D590 to D596) lists a node of a source's tree or of a tree of
    the configuration for a profile as it acts on a station, as a press that opens it there would: refused by the
    `explore: deny` that keeps the profile from the node, without the child nodes the rules hide and the entries
    `core.hidden` hides, and with the allowed branches for the top of a tree under `except`. A node is inside the nodes
    the query names as its way (`via`, as the answer that listed it gave it in `children-via`), once the node has seen
    each of them list the next; a way through a denied node refuses, and a node asked for without a way it sees is
    taken as opened from the library. What `play: deny` or `unlock` keeps from the profile is listed with the rule and
    its badge.
- Series in order (F-PRG-3, C-07, D155, D156). Mia hears "Fireman Sam" episode by episode:

  ```yaml
  rules:
    sam-in-order:
      scope: { profile: mia }
      then:
        - restrict: { unlock: [fireman-sam] }
  screens:
    home:
      placements:
        sam: { order: 1, series: fireman-sam }             # plays the first episode Mia has not finished
        episodes: { order: 2, series-entries: fireman-sam } # shows episodes up to that one
  ```

  - Of the series' entries that its source still lists, those after the first one the profile has not finished are
    locked; when it finished them all, none is. An entry the station's output cannot play, the profile does not see or
    a `play: deny` keeps from it is passed over and holds back nothing, and "continue series" passes it over too; the
    count of the series' key does not count it, as it does not count one the profile does not see.
  - An entry that a `play: deny` keeps from the profile is refused with that rule, wherever it is in the series.
  - A locked entry is refused wherever a press, a list of steps, `playback.next`, a play again or a queue going on by
    itself would start it, as `play: deny` refuses (`Refusal::Restricted` with the rule); its key anywhere, in a list,
    on a tree's screen or a search, or a placement of its own, has the badge of the rule's feedback. `rules.explain`
    names the rule for such an item and lists the restriction with the series' keys as its value.
  - Under `unlock`, "continue series" plays the first entry not finished, from its start, also where
    `core.series.mode` is `resume`: an entry left part-way after it is locked. `core.series.mode: unlock` is no value.
  - What is locked follows the progress: once an entry is finished, as it ends or by `progress.finish`, the next one
    plays, and a queue of the series goes on into it. The unlock pace of F-PRG-3 (at most so many new entries a day)
    is not built.
- Since row B3 (2026-12-04) a rule may keep a counter, which a condition of any rule reads (F-RULE-1, D105 to D108).
  The PoC's "one story a day, counted after 180 s":

  ```yaml
  rules:
    mia-story-limit:
      scope: { profile: mia }
      counter:
        name: stories-today
        window: day
        counts: { items: [ { source: files, path: Bajki } ], automatic-starts: true }
      grace: 180s
      if: { counter: stories-today, at-least: 1 }
      then:
        - restrict: { play: deny, items: [ { source: files, path: Bajki } ] }
          feedback: { badge: limit }
  ```

  - `counter` has a `name`, unique in the household (lower-case letters, digits and hyphens), `window: day`, the only
    window, and an optional `counts`: `items` and `types` select what it counts as `play: deny` selects (D95; without
    them every item), and `automatic-starts: false` leaves out items that started by themselves, a queue going on
    (they count by default).
  - It counts the items a profile played: each session belongs to the profile that started it. Every listening counts,
    a repeat too (D106).
  - `grace`, a whole number with `ms`, `s` or `m` up to `3600s`, is how long an item must be heard before it counts; time
    paused or interrupted by an announcement is not heard, and an item that ends before that, replaced, stopped or at
    its end, does not count (D107). Without it, an item counts as soon as it is heard. `grace` without `counter` is an
    error.
  - The condition `{ counter: <name>, at-least: <n> }`, `n` from 0, holds while the acting profile has played at
    least `n` items of that counter today, so `0` holds always (a limit of 0, D146); a counter that no rule keeps is
    an error. So a limit is a counter and a `play: deny` of the same items at its count.
  - A count is of the household date (D108). Under an uncertain time the date does not move, so the count does not
    reset (S-27); when a trusted time brings another date, every count of the day before is dropped. Before the node
    has read any clock, nothing counts: an item heard then counts once there is a date. Counts are kept in the state
    database, so a restart keeps them.
  - "Oops", which plays again what a press replaced, goes on with the time that item was heard; one that counted does
    not count again.
  - `rules.explain` lists the profile's counters, those of the rules that do not bind another profile only, with its
    count today and the `at-least` values that read them there; the command `counters.reset` and
    `jukelet counters reset <counter> --profile <profile>` set a count to 0 for today.
- Since row B4b (D132, D133) a counter may count time, and a `play: deny` may stop what plays when it starts to hold.
  The template `daily-time-limit` writes both; forty-five minutes of episodes a day:

  ```yaml
  rules:
    mia-episodes:
      scope: { profile: mia }
      counter:
        name: episode-minutes
        window: day
        counts-time: true
        counts: { types: [episode] }
      if: { counter: episode-minutes, at-least-minutes: 45 }
      then:
        - restrict: { play: deny, types: [episode], overrun: 5m, fade: 30s }
          feedback: { badge: limit }
  ```

  - `counts-time: true` counts the time the items are heard, in the same sessions and with the same filter as a
    counter of items: time paused or interrupted by an announcement is not heard. Its count is the whole minutes, which
    the condition reads with `at-least-minutes` (`at-least` on it, or `at-least-minutes` on a counter of items, is an
    error); `rules.explain` says `minutes: true` of it. It has no grace period: `grace` with it is an error. The time
    is kept in the state database as each minute is full, so a restart loses less than one.
  - `overrun`, a time up to `1h` (`0s` stops at once), is how long what plays when the `play: deny` starts to deny it
    goes on; then it fades out over `fade` (`30s` without it; `5s` to `5m`) and stops. The overrun runs in the time
    service's time, once per station and rule, and is kept through a restart; whatever the rule denies that plays there
    after it, resumed after a pause or played again, fades out at once. It is forgotten when the rule no longer holds
    on the station (another day, `counters.reset`, another active profile). The rule log has an `overrun-over` entry
    when it is over. Without `overrun` a `play: deny` lets what plays go on, as a count limit does (C-08); `overrun` on
    another restriction, or `fade` without `overrun`, is an error.
  - A fade lowers the output's volume every 2 s, from the volume it had towards 0, then stops the output, which keeps
    its position as at any stop, and sets the volume back to what it had once the output no longer plays; one whose
    output stops before its time ends there. A press on the station, refused or not, ends the fade of `playback.stop`
    and sets the volume back, and what plays goes on; it does not end the fade of a limit, which pressing would
    otherwise keep playing. An output whose volume the node does not know stops at once.
- Since row B2 (D100 to D103), a rule may have a trigger, `when`, instead of restrictions: its `then` is then a list
  of one-off actions, each `{ do: <action>, with: { … } }`, and a rule without `when` has only `restrict` effects;
  mixing them is an error.

  ```yaml
  rules:
    evening:
      scope: { station: mia }
      when: { time: "20:00", days: [mon, tue, wed, thu, fri] }
      catch-up: 30m
      then:
        - do: volume.set
          with: { percent: 20 }
    sleep-timer:
      scope: { station: mia }
      when: { inactivity: 20m }
      then:
        - do: playback.stop
  ```

  - `when` is exactly one of: `time: "HH:MM"`, the household's time of day, with an optional `days` (`mon` to `sun`,
    every day without it); `inactivity: <time>` (`90s`, `20m`, `2h`), nobody pressed a key of a station for that long
    while its output played, counted in running time, once until the next press; the count starts again when the output
    stops playing, a call of the API is no press (see "Scenes as built"), and a change of the configuration does not
    fire such a rule again; `playback: started | ended | stopped`, with the optional `items` and `types` of D95: started
    is when the output reports the item audible, ended when it came to its end by itself, stopped when it stopped before
    (stopped, taken over or replaced); `press: <screen>/<placement>`, a placement of a screen of the configuration,
    after the press is handled (a pack's screen as `classic-tales/stories/calm`); `profile: switched`, with an optional
    `to: <profile>`; `timer: <name>`, when a timer that a rule started runs out, its name one lower-case word or, for a
    pack's timer, its namespace and one (`classic-tales/sleep`); and since row C2 `webhook: <name>`, when the incoming
    webhook of that name is called, on every station the rule binds (see "Incoming webhooks as built"). Cards and
    entities of Home Assistant come with their rows; a change of mode is no trigger (row B5): the rule that starts a
    mode does what goes with it, and a mode's own rules bind while it is active.
  - The actions are `volume.set` (`percent`), `volume.step` (`by`), `playback.stop`, `play` (`item`, a reference as a
    placement's `item` writes it, and the optional `profile`), `profile.switch` (`profile`), `timer.start` (`timer`, a
    name, and `after`, a time) and `timer.cancel` (`timer`), and since row C2 `http.request` (`request`, a key of
    `http-requests`; see "HTTP requests as built"). Navigation, the profile switcher, play and pause, next and
    previous, oops and favourites need someone at the keys and are refused.
  - What `play` plays belongs to a profile (F-SES-9, ADR 0014, ADR 0043), whichever profile is active on the station.
    `profile` says which: a profile of the household, offered on a station or not and not a private one but the
    household's own; `active`, the station's active profile when the rule plays; or `household`, the household's profile
    (`household.profile`). A profile keyed `active` or `household` is not named there by its key. Without `profile`, a
    rule written for a profile (`scope: { profile }`) plays for that profile. A rule written for none plays for the
    station's active profile where a person's press on a key of the station set it off, directly or through what the
    press did: a switch of profile it made, also one that waited for its PIN to be checked; what it played or stopped,
    also an entry it waited for and what a queue plays by itself after that; or a rule that such a press set off, and
    what that rule played or stopped. Any other rule written for none plays for the household's profile: one set off by
    the clock, a timer, a webhook, inactivity, a switch of profile through the API, or what plays where no press started
    it, such as what one of those rules, a user of the remote or a scene that the API runs plays.
  - What a rule plays starts where its owner left the item, streams with the owner's account, counts for the owner's
    counters and goes into the owner's history; the station shows whose it is with the owner badge. Where that account
    streams on another output, the play is refused as `account-busy`, as a press of that profile's would be. A rule
    plays for a private profile only while that profile is active on the station: as the profile the rule is written
    for, as the station's active profile where a press set the rule off, or with `profile: active`. So a rule of the
    household that a press sets off while a private profile is active plays for that profile, with its account, its
    progress and its history if it keeps one. `profile` names no private profile but the household's own, which it may
    name as `household` does. A `play` after the rule's own `profile.switch` to another profile is refused, and the
    rule log says `owner-not-active`. The household's own profile is left out of this: a rule that nobody's press set
    off plays for it on every station, active there or not, and where it is private, its session is shown as a private
    profile's is. A press plays for the station's active profile, so a `play` with `profile` is refused where a key
    does it, and so is a scene with one that a key runs.
  - A rule that plays for the household's profile streams with that profile's account on every station it fires on. On
    devices that play with the account a request names (Spotify Connect), the first station, in the order of their keys,
    plays, and every other is refused as `account-busy`; such a rule says `profile: active` to play with each station's
    own. What it plays does not count for the active profile, which still decides whether it starts, and does not go on
    with what the active profile plays. Where the node makes the household's profile, nothing it plays goes into a
    history.
  - A rule fires on each station it binds (every station for `household`, the station, the station of the output, the
    stations where the profile is active) where its `if` holds, and its actions run there in order, for the station's
    active profile, through the same gate as a press: a ceiling holds `volume.set`, a `play: deny` refuses `play`, and
    the node's log says so. The active profile's rules and counts decide whether a `play` starts, also where what it
    plays belongs to another profile, and a limit of the active profile with an overrun holds it as it holds the active
    profile's own session. A rule set off by the clock (`time`, `timer`) does not play an item whose source does not let
    it play by itself at a set time (`no-alarm`, ADR 0015; D204 of `plan-0.4.md`), its scenes' steps included, nor does
    a rule that such a rule set off, through a switch of profile or what its request plays. A change of the
    configuration that saves such a rule, new or changed, is refused when the node applies it, naming the rule and the
    item, if the node knows the item's policy then; a rule the node runs already is said in its log at the start and at
    each change, and the rule log says `no-alarm` each time it fires. A rule set off by a press or a webhook, and a
    chain it begins, plays the item. What the actions set off runs after them: after the first rule, which a press, the
    time or the output set off, four more may follow in a row, and the sixth is cut and said. A chain through what plays
    counts across the steps in which the output reports it.
  - A timer belongs to a station; starting one that runs starts it again. It runs out in the time service's time and
    is kept in the state database, so after a restart it runs out when its time has passed, or at once if that time
    went by while the node was off. A timer started before the node has read any clock does not start.
  - A schedule fires at most once a household day. While the time is uncertain it does not fire, unless the rule says
    `when-uncertain: fire` (`skip` is the default); when the time becomes trusted, a moment missed since the last
    trusted time fires if it is no older than the rule's `catch-up` and is skipped and said otherwise. Without
    `catch-up` nothing is made up. The time the node was off counts as missed, from what the state database kept;
    a rule that is new in the configuration makes up for nothing from before the node first saw it.
    `when-uncertain` and `catch-up` go with `when: { time: … }` only.
- The rule log (F-RULE-6, D104, row B2b): what the rules did is kept in the journal `rules` of the state database,
  each entry with the time service's time and its confidence, none before the node read a clock. It has:
  - each rule that fired, and on which station;
  - each of its actions, with what became of it: done, held to a ceiling and by which rule, or refused, why and by
    which rule;
  - the schedules skipped, and why;
  - the chains of rules cut;
  - the timers that ran out;
  - each press that asked for an item a rule denies, or met a rule's volume ceiling, before the rules the press set
    off;
  - each queue that went on by itself into an item a rule denies, and ended there;
  - what came of each HTTP request a rule sent (row C2): the status of the answer, or why there was none, without the
    secrets the request names. The action itself is logged as done when the request goes out, so an `http.request`
    leaves two entries each time its rule fires, besides the rule's own.

  It keeps what the journal of blocked interactions keeps: every entry of the last 90 days, and older ones only while
  it has no more than a thousand. The API's query `rules.log` reads it, oldest first, a hundred at a time, of a
  station or a rule if asked; one answer reads at most a thousand entries and says where to read on (`more-after`).
  `jukelet rules log [--station <station>] [--rule <rule>]` prints it. The journal of blocked interactions is
  stamped with the time service's time and its confidence too, since 0.3.
- Not yet: other windows of a counter, which are refused with an error. Templates: see "Rule templates as built".

### Rule templates as built

Since row B4 of milestone 0.3 (D37, D131, D146), a rule may be made from a template: a rule with holes, which the
release brings in the layer `defaults` and a household may write too. The PoC's story limit, three stories a day
counted after a minute, with 🌙 on the closed stories and the household's words for a refused press:

```yaml
rules:
  mia-stories:
    scope: { profile: mia }
    template: daily-count-limit
    with:
      limit: 3
      items: [ { source: files, path: Bajki } ]
      say: { pl: "To już wszystkie bajki na dziś." }
```

- A rule made from a template writes `template`, the template's name, `with`, the values of its parameters, and its
  own `scope`; nothing else. When the configuration is read, the rule the template makes takes its place, before
  anything else reads the rules: `jukelet config show` shows that rule, with its values where the rule is written.
  What is wrong with the values is said at `rules.<rule>.with`; what is wrong with the rule made is said at its path,
  "in the rule the template makes". A rule whose template is missing or wrong is not made.
- The built-in templates (D146), in `crates/jukelet-host/src/config/defaults.yaml`:

  | Template | Parameters | What it does |
  |---|---|---|
  | `daily-count-limit` | `limit` (0 to 50), `items`, `types`, `grace` (`60s`; `0s` to `600s`), `automatic-starts` (`true`), `say` | Keeps a counter named after the rule; once the profile has played `limit` of the items today, they are denied with the badge `limit`, and a refused press hears `say`. 0 denies them at once |
  | `quiet-hours` | `from`, `until`, `items`, `types`, `say` | Denies the items (every item without `items` and `types`) between the two times, with the badge `limit`, and a refused press hears `say` |
  | `volume-ceiling-by-time` | `from`, `until`, `percent` (0 to 100) | `volume.max` between the two times |
  | `schedule` | `at`, `days`, `item`, `catch-up` | Plays the item at the time of day |
  | `return-to-default-profile` | `at`, `days`, `profile` | Switches the station to the profile at the time of day |
  | `daily-time-limit` | `minutes` (0 to 1440), `items`, `types`, `overrun` (`5m`; `0s` to `1h`), `fade` (`30s`; `5s` to `5m`), `automatic-starts` (`true`), `say` | Keeps a counter of time named after the rule; once the profile has heard `minutes` of the items today, they are denied with the badge `limit`, a refused press hears `say`, and what plays goes on for `overrun`, then fades out and stops |
  | `sleep-timer` | `after` (`20m`; `1m` to `4h`), `fade` (`30s`; `5s` to `5m`) | Fades out and stops what plays once nobody has pressed a key of the station for `after`; a call of the API is no press |

  `items`, `types`, `days`, `catch-up` and `say` may be left out; the others without a default must be given. `say`
  is the household's words by language, as a feedback's `say` (row D4, D146); left out, a refused press hears nothing.
- A template is written in the section `rule-templates`:

  ```yaml
  rule-templates:
    no-album-after:
      parameters:
        from: { type: time }
        album: { type: item }
      rule:
        if: { time-between: [$from, "06:00"] }
        then:
          - restrict: { play: deny, items: [$album] }
            feedback: { badge: limit }
  ```

  - `parameters` names each parameter (lower-case letters, digits and hyphens, not `rule`) with its `type`: `number`
    (a whole number), `boolean`, `duration` (`90s`, `20m`, `2h`, up to a day), `time` (`HH:MM`), `item` (an
    item as a placement's `item` writes it), `items` (a list of them), `types` (a list of item types), `days` (a list
    of `mon` to `sun`), `profile`, `key` (a key) and, since row D4, `words` (words by language tag, as a feedback's
    `say`). It may have a `default`, or `optional: true`, and a number or a
    duration `min` and `max`. Only the shape of a value is checked against its type; what it means, as whether a
    profile exists, is checked in the rule made, as in any rule.
  - `rule` is a rule without `scope`. A value of it that is a text `$<parameter>` is a hole, which the parameter's value
    fills whole; `$rule` is the name of the rule's key, without a pack's namespace, which names a counter that is the
    rule's own. A hole is a whole value, never part of a text. A hole of an optional parameter that is not given leaves
    out the field or the entry of a list it stands for. Every hole names a parameter, and every parameter is used, but
    for an optional one, which the template then does not have: a household's template that takes the place of a
    built-in one need not use what a later release adds to it, and a rule that gives such a parameter is told the
    template has none.
  - A template of the household with the name of a built-in one merges with it as any value of a lower layer does
    (ADR 0005): it may change a parameter or the rule, and `$remove: true` takes a parameter away.
- Not built: the form description that the panel shows (0.5).

### Modes as built

Since milestone 0.3 (row B5, 2026-12-04; F-PRF-13, ADR 0013, D157, D158) the section `modes` is read:

```yaml
modes:
  evening:
    name: Evening                      # text, as people read it
    screens: [lullabies]               # optional: the only screens shown, the first one home
    behaviours:                        # rung 10 of the cascade, written as the household's are
      core.next: collection
      album: { core.on-enter: play }
    rules:                             # bind only where the mode is active
      evening-sleep: { template: sleep-timer, scope: household, with: { after: 20m } }

rules:
  evening:
    scope: { station: mia-room }
    when: { time: "20:00" }
    then:
      - do: mode.start
        with: { mode: evening, until: "07:00" }   # or `for: 2h`, or neither: until it is stopped
  no-radio-in-the-evening:
    scope: household
    if: { mode: evening }
    then:
      - restrict: { play: deny, items: [ { source: radio, path: trojka } ] }
```

- A mode is active on a station, at most one at a time. The active profile, its counters, its progress and what plays
  stay as they are when a mode starts or ends: a mode resets no count (S-23).
- `screens` names screens of the section `screens`, each once. While the mode is active they are the only screens its
  station shows: the surfaces go to the first when it starts, home leads there, and a key to another screen is dark,
  the keys after it closing up as they do for a screen a profile does not see. Lists, trees and the screens of series
  opened from the mode's screens open as before. When the mode ends, the surfaces go to the active profile's home. A
  mode without `screens` keeps the profile's.
- `behaviours` are rung 10 of the cascade (ADR 0010), above every other place: by item type first, then for every
  item, written and checked as the household's are; `behaviours.explain` names them as
  `modes.<mode>.behaviours[.<type>].<behaviour>`.
- `rules` are rules as the section `rules` has them, templates included, and bind only on a station where the mode is
  active. Their keys are unique among all rules, the household's and every mode's; they keep no `counter` of their own
  and read the household's, whose count a mode does not change. `scope` is written as for any rule. The counts a
  mode's rules compare with are among a profile's counts (`rules.explain`) whether the mode is active or not, since a
  count is the profile's on every station.
- The condition `{ mode: <mode> }` holds where that mode is active, in `if` and inside `all`, `any` and `not`; it
  takes nothing else, as `at-least`.
- The action `mode.start` takes `mode` and at most one of `until` (a time of day, `HH:MM`: the next such time of the
  household's day, as the household reads it then, so that a change of the clocks overnight moves the end with them)
  and `for` (a time, `90s`, `20m`, `2h`). It starts the mode on each station the rule fires on, in place of the one
  before, which ends; started again, the same mode only takes its new end. A mode with an end does not start
  before the node has a time, and the rule log says `no-clock`. `mode.stop` stops the active mode; with `mode` only
  if that one is active, `not-running` otherwise.
- A press does not start or stop a mode: a scene that does either is refused where a key runs it.
- The active mode of each station and its end are kept in the node's state, so a restart keeps it; one whose end
  passed meanwhile ends when the node reads the time. A mode the configuration no longer has ends where it was active.
- A mode that ends while one of its rules lets an item overrun (row B4) forgets that overrun, so what plays goes on; a
  fade that has begun runs to its stop.
- The node logs `ModeStarted`, `ModeNotStarted` and `ModeEnded` (stopped, ran out, replaced or removed). The API has the query
  `station.mode` (the active mode, its end in RFC 3339, and the modes there are) and the commands
  `station.start-mode` (`station`, `mode`, and `until` or `for`; `no-such-mode`, `malformed`, `no-clock`) and
  `station.stop-mode`.
- Not yet: a mode of a profile (D157 chose the station), an event of the stream when a mode starts or ends, and a
  panel of the WebUI.

### Messages as built

Since row D3 of milestone 0.3 (D36, ADR 0024, ADR 0034), what the node says is a message of the core's own catalogues,
which are Fluent files kept with the core, `crates/jukelet-core/messages/en.ftl` and `pl.ftl`:

- The core names a message by its key and gives its values, numbers and texts; it formats nothing. A host formats it
  in the language the profile it speaks to is spoken to in, with the `fluent` crates, without the marks of
  bidirectional isolation that Fluent puts around a value, since the text is spoken. A number chooses the plural form
  of the language (`2 minuty`, `5 minut`). A message that the language has no text of is said in English.
- That language comes from the profile's `language` as D119 resolves it, the profile's own, else the household's, else
  English: the catalogue of the tag's primary subtag, in any case (`pl`, `pl-PL` and `PL` are Polish), and English for
  a tag of any other language. Such a tag is no error: its letters still serve a search by letters (row E4).
- Every catalogue has every message, with the same values; a test of the host says so, and that each is said in
  every language. So far the catalogues hold what plays now and a station that does not say. The core's messages
  assume nothing of what a household plays or counts: how a limit is spoken takes its words from the configuration
  (D110, built in row D4), not from the core.
- Messages of the household, of packs and of plugins, and the WebUI's translations, are not read yet. On the Embedded
  variant, when it is built, only the core's messages are said (ADR 0034).

### Speech as built

Since row D3 of milestone 0.3 (ADR 0021, D41, D109, D135), the node says a message in a **voice** of the
configuration: a speech engine that the household installs and the node runs as an external program, never linked.
Jukelet bundles no engine and no weights, in no image, demo or installer; it reads only the command of the engine:

```yaml
household:
  language: pl
  voice: supertonic                 # the voice of a profile that names none
profiles:
  leo: { name: Leo, home: stories, language: en, voice: lessac }

speech:
  voices:
    # Recommended (D135): Supertonic 3 through sherpa-onnx, which reads English titles best and needs no espeak-ng.
    supertonic:
      command:
        - sherpa-onnx-offline-tts
        - --supertonic-duration-predictor=/opt/supertonic-3/duration_predictor.int8.onnx
        - --supertonic-text-encoder=/opt/supertonic-3/text_encoder.int8.onnx
        - --supertonic-vector-estimator=/opt/supertonic-3/vector_estimator.int8.onnx
        - --supertonic-vocoder=/opt/supertonic-3/vocoder.int8.onnx
        - --supertonic-tts-json=/opt/supertonic-3/tts.json
        - --supertonic-unicode-indexer=/opt/supertonic-3/unicode_indexer.bin
        - --supertonic-voice-style=/opt/supertonic-3/voice.bin
        - --sid=0
        - --lang={language}
        - --output-filename={output}
        - "{text}"
    # Piper with a Polish voice, faster on a slow board; its text comes on the standard input.
    gosia:
      command: [python3, -m, piper_tts, --data-dir, /opt/piper-voices, -m, pl_PL-gosia-medium, -f, "{output}"]
    lessac:
      command: [python3, -m, piper_tts, --data-dir, /opt/piper-voices, -m, en_US-lessac-medium, -f, "{output}"]
  recorded:
    # A sound file of the configuration, said instead of its text in its language, also to a profile without a voice.
    - { language: pl, text: "Ta stacja nie mówi, co gra.", file: sounds/nie-mowi.ogg }
```

- A voice is its `command`: the program, then its arguments, run without a shell. In an argument, `{output}` stands
  for the WAV file the engine writes and must be in one of them; `{text}` for the text, and a command without it is
  given the text on its standard input; `{language}` for the language of the text, the tag of the core's catalogue
  it was formatted from (`pl`, `en`). Each may stand inside a longer argument, as `--output-filename={output}`. A
  text that would begin an argument with `-` is given a space before it, so that the engine does not read it as an
  option; an engine that accepts `--` before its text may have it in its command as well.
- A profile speaks in its own `voice`, else in the household's; a voice that `speech.voices` does not have is a
  problem where it is named. A profile with neither is told only what has a recording (below); anything else the
  node would say to it is "cannot speak now", and the log says that the profile has no voice.
- A **recording** in `speech.recorded` is a sound file said instead of a text: its `language` (a tag whose primary
  subtag is `en` or `pl`, as the catalogues), its `text` as the node formats it, and its `file`, a path relative to
  the configuration's folder, checked as the file of a picture is (no absolute path, no `..`, no `\`, no `:`), with
  the extension `aac`, `flac`, `mp3`, `ogg`, `opus` or `wav`, which says its encoding. The text is compared without
  the spaces around it; two recordings of the same language and text are a problem. When the formatted text of a
  message has a recording in the profile's language, the node announces the file and runs no engine, whether the
  profile has a voice or not. A recording whose file is missing, is not a plain file or leads out of the
  configuration's folder through a link is said in the log, and the voice says the text instead; `jukelet config
  check` names such recordings as well. The output must play the recording's encoding.
- The text is the core's message formatted in the profile's language ("Messages as built"). The node makes its sound
  with the voice's engine, one engine at a time on a thread of its own, and stops one that has not finished within
  60 s, with every process it started; on a board slower than real time a sentence takes several seconds. The time
  the sound takes is time the announcement waited: one whose sound took longer than it may wait is not spoken, and a
  newer one of the same kind on the same output, asked for while the sound was made or waited to be, is said instead;
  an older one whose turn had not come is not made at all. The sound is
  announced on the station's output as any announcement is (ADR 0021): the output must play WAV files of the node,
  itself or through the node's file server.
- A sound is kept in the state folder (`speech/`), named by what makes it (the voice's command, the language and the
  text), with a text file beside it that holds all three, so that a text said again in the same voice and language is
  not made again, also after a restart. A sound is on the disk before it has its name, and a kept one that is no WAV
  file is made again. At most 200 sounds are kept, and the one used longest ago goes first. Without a state folder
  the sounds are kept in a folder of the system's temporary folder that the node makes at its first sound, under a
  random name, which only its user may enter, and which it removes when it ends. A sound is known by the command,
  not by the model it names: after a voice's model is replaced at the same path, empty `speech/` so that the new
  model is heard.
- An engine that cannot be started, ends with an error, does not finish in time or writes no WAV file is said in
  the log with the last line of its error output, and the announcement is not spoken. An engine stopped for its
  timeout is stopped with every process it started; one that ends by itself is trusted to end what it started.
- The licences are those of what the household installs, not Jukelet's: sherpa-onnx is Apache-2.0; the weights of
  Supertonic 3 are under Open RAIL-M (the BigScience template of 2022-08-18, read at
  huggingface.co/Supertone/supertonic-3 on 2026-12-04), whose 13 use restrictions bind the household, whose A(e) asks
  that machine-generated speech be disclosed, and whose §7 reserves remote restriction of use; Piper (`piper-tts`,
  from the `piper1-gpl` project) is GPL-3.0 and runs espeak-ng, which is GPL, for its Polish voices. The commands
  above follow the engines' own documentation as read on 2026-12-04 (sherpa-onnx's page "Supertonic", Piper's
  `docs/CLI.md`); paths and model names are the household's.
- **Made ahead of time** (ADR 0021, NF-OFF-1): when the node starts, when its configuration changes and when it is given
  its state folder, it asks its engines for the sound of every core message that takes no values and of the words of
  every rule's feedback (`say`, "Rules as built") for the profiles the rule may bind, in each voice and language of the
  profiles its stations can be switched to, except the texts whose recording can be played then: a recording's file
  removed later is said by the voice, whose engine makes its sound when it is said. These sounds are made at low
  priority: a sound to be said goes first, and stops the engine of one made ahead, which is made again after it. A newer
  batch replaces the one before, whose sounds not yet begun are not made. The sounds of the last batch are kept beside
  the 200 above and are never the ones that go first. Why a sound made ahead failed is said in the log once in a batch,
  a recording that cannot be played when it is new, and the node goes on.
- What says a message: a press that a rule refuses, with the words of its feedback (row D4), since D4's second part
  "what's this song?" and "what's this?" (F-ACT-8, F-ACT-9), and since its third part the spoken answers of F-ACT-10,
  each in the language and the voice of the station's active
  profile, as an announcement that waits at most 10 s for the output, so that what plays goes on as it was after it:
  - A key of `say.now-playing` says what the station's output plays or holds paused of Jukelet's, of the kind
    `now-playing`. One sound of the library that is not live, as a track, a file or an episode, is said by its title in
    the library, as the household knows it, whatever the file's tags say, with the artist the output names
    (`now-playing-by`, else `now-playing`). Anything else, as a radio station or an album played as one request, is said
    by the title and the artist the output says it plays within the request (`now-playing-by`), as a speaker does of the
    song a radio station names in its stream, else by the title alone (`now-playing`) or the artist alone
    (`now-playing-artist`), else by the item's title; a live stream whose output names neither, or names neither any
    more, is a station that does not say (`station-does-not-say`). A title or an artist of spaces is none. What the
    output said of a request is forgotten when another request takes its place, also when an announcement had the radio
    played again. With nothing there the press says nothing and its key is marked as refused, and a list of steps it is
    in is refused as a whole. It plays nothing: progress, limits and the session's owner are as they were. It names what
    plays when it is pressed: in a list of steps, a step after it that plays something else starts first, and the answer
    is heard over that.
  - `say.tile-name`, bound to a placement's gesture or as a placement's action, and a long press under
    `core.gesture.long-press: speak-name`, say the key's name as it is drawn (`tile-name`, of the kind `tile-name`): its
    label, which for an item is its title where the placement gives none. A key drawn with an icon alone says nothing
    and is marked as refused, and a long press on a key that shows nothing does nothing, as a press on it does. Tile
    names are made when they are said, not ahead of time.
  - A key of `say.time` says the household's time, in the time zone of `household.timezone`, to the minute, of the kind
    `time`: `time-now` with the values `hour` (0 to 23) and `minute` (two digits); `time-about` while the clock is not
    trusted (a clock not synchronised, or the last time known moved on by the node's running time, ADR 0018);
    `time-unknown` before the node read a clock, which is an answer, not a refusal, and is made ahead of time as every
    message without values is.
  - A key of `say.profile` says who is listening, the name of the station's active profile (`listening`, of the kind
    `listening`), whose limits, progress and language the station goes by.
  - A key of `say.left` says how many are left today of a limit's count for the station's active profile (D111), of the
    kind `left`, in the household's words, since the core's catalogues hold no words of what is played or counted
    (D110). `rule` names a rule whose condition compares a counter with a count (`at-least`): its own counter if it
    compares it, else the first it compares, as a mode's rule compares the household's (D157), and the least count
    where it compares that counter more than once. A comparison under `not` is a count still to reach, not one used up,
    and is passed over. The number is that count less what the profile counted today, never below 0, whether the rest of
    the rule's condition holds or not. `say` gives the words by the language tag of the node's messages, each a form for
    every plural category of the language with `{left}` for the number: `one` and `other` in English, `one`, `few` (2
    to 4, but not 12 to 14) and `many` in Polish; `other` stands in for the forms not given, and `zero`, the household's
    own, for nothing left. A form of a category the language does not have, braces other than `{left}`, a rule that is
    not there or compares no count, and a slot of a template, which has no rule of its own, are refused when the
    configuration is read, at the `rule` or the form. A rule that does not bind the active profile on the station (its
    scope, or a mode not active there), words not given in its language, and a node that has not read a clock, whose
    count of today is not known yet, say nothing, and the key is marked as refused; a list of steps it is in is refused
    as a whole, as for "what's this song?". Its words are made when they are said.

    ```yaml
    left:
      action: say.left
      label: Ile jeszcze?
      with:
        rule: stories-a-day
        say:
          pl:
            zero: Na dziś to już wszystko.
            one: Została jeszcze jedna bajka.
            few: Zostały jeszcze {left} bajki.
            many: Zostało jeszcze {left} bajek.
          en: { one: One story is left., other: "{left} stories are left." }
    ```

  - `Node::say` says any message, for the API to come.

### HTTP requests as built

Since row C2 of milestone 0.3 (F-ACT-4, D45), the section `http-requests` names the HTTP requests that rules send with
the action `http.request`:

```yaml
http-requests:
  lights-off:
    method: POST
    url: http://homeassistant.lan:8123/api/services/light/turn_off
    headers:
      Authorization: { secret: ha-token }     # the whole value, as `Bearer …`
      Content-Type: application/json
    body: '{"entity_id": "light.kids_room"}'
rules:
  lights-with-the-lullaby:
    scope: { station: mia }
    when: { playback: started, items: [ { source: files, path: lullabies } ] }
    then:
      - do: http.request
        with: { request: lights-off }
```

- `method` is one of `GET`, `POST`, `PUT`, `PATCH` and `DELETE`; `url` starts with `http://` or `https://` and names a
  host; `headers` and `body` are optional, and a `GET` has no body. A header's name is a token of HTTP, its value one
  line, and a name is written once in any case; `Host`, `Content-Length`, `Transfer-Encoding`, `Connection` and
  `Upgrade` are set by the node and refused.
- `url`, a header's value and `body` may each be `{ secret: <name> }`: the whole value is then the secret of that
  name, which is kept in the identity data of the node's state folder (`identity.json`, beside the PINs), never in a
  configuration file, and set with `jukeletd secret <name> --state <folder>`, which reads it from standard input. A
  node reads the secrets when it starts. A URL that is a secret is checked when the request is sent.
- The node sends a request on a thread of its own, at most eight at a time, and waits at most 10 s for the status of
  the answer; the body of the answer is not read. The request reaches the local network, as local integrations need,
  but no loopback address, where the node's API listens (threat model 4.11). Beyond 4.11,
  a redirect is not followed: its status is the answer, so that a server cannot send the request, and the secrets in
  it, somewhere else.
- A rule sends its request once each time it fires, also when it fires on several stations at once, as a
  `household` rule does; the station the log names is the first of them. The rule's other actions do not wait for the
  answer. What came of the request, the status of the answer or why
  there was none, is said in the node's log and as the event `HttpRequestDone`; a request whose secret is not set is
  not sent. Nothing that is said of a request holds its secrets: for a URL that is a secret, which the client may name
  in a form of its own or by its host or path alone, why there was no answer is said as the kind of failure only, as
  `io: connection refused`.

### Incoming webhooks as built

Since row C2 of milestone 0.3 (F-ACT-4, D45), a rule can fire when something on the local network calls the node:

```yaml
rules:
  bell-stops-the-music:
    scope: household
    when: { webhook: door-bell }
    then:
      - do: playback.stop
```

- `jukeletd hook <name> --state <folder>` makes a token for the webhook of that name (one lower-case word), keeps it
  in the identity data of the state folder (`identity.json`, beside the PINs and secrets) and prints the path to call,
  `/hooks/<token>`. A token is 256 random bits as 64 hexadecimal digits; a new one replaces the old, and `--clear`
  takes the webhook away. A node reads the tokens when it starts. The name is not checked against the configuration:
  a webhook without a rule sets nothing off, and a rule of a webhook without a token never fires.
- `jukeletd run --hooks <address>:<port>` takes webhooks on a listener of its own, which serves `POST /hooks/{token}`
  and nothing else, to senders on loopback, private and link-local addresses only, as the listener of `--media`
  (D1 of `plan-0.1.md`); without it the node takes none. The API stays on the node's own machine.
- The token of a webhook is answered `204` and sets off the rules with `when: { webhook: <name> }`, each once, on every
  station it binds; any other token is answered `404`, as a path the listener does not serve. Tokens are compared
  whole, in a time that does not depend on how much of a guess is right. The body of the request is not read, and it
  carries nothing to the rules. A call is said in the node's log, by the webhook's name, never by its token.

### Scenes as built

Since row C1 of milestone 0.3 (F-ACT-5, D126 to D130, ADR 0009 and ADR 0035), a scene is a named list of steps that a
press and a rule both run. The scene below is F-ACT-10's "good night" (row D4): a key, or the evening's rule, dims the
lights, turns the volume down, plays a song and stops it after 20 minutes:

```yaml
scenes:
  good-night:
    steps:
      - { do: http.request, with: { request: dim-lights } }
      - { do: volume.set, with: { percent: 20 } }
      - { do: play, with: { item: itm_… } }
      - { do: playback.stop, with: { after: 20m } }

screens:
  home:
    placements:
      night:
        order: 4
        label: Good night
        gestures:
          press: { action: scene.run, with: { scene: good-night } }

rules:
  evening:
    scope: household
    when: { time: "20:00" }
    then:
      - { do: scene.run, with: { scene: good-night } }
```

- A step is an action a rule does (D101), written as in a rule's `then`, or `scene.run` with a `scene`, whose steps
  take its place. Navigation, the profile switcher, `tile.default`, "oops" and favourites need a screen or someone at
  it and are refused. A scene has 1 to 16 steps once the scenes it runs are in their places; one that runs itself,
  through others or not, is wrong, and the problem names its path (`a → b → a`). The draft's `play.collection`,
  `play.item` and `http.call` are written `play` with an `item` and `http.request`.
- `playback.stop` with `after` (and `timer`, `sleep` if none is written) starts the station's timer of that name; when
  it runs out, what plays on the station stops, whatever it is, and the rules with `when: { timer: … }` fire. It is a
  timer as any other (D102): kept through a restart, moved when started again, taken away by `timer.cancel`. The latest
  start says whether it stops: `timer.start` of the same name makes it a timer that does not. A rule can write it too.
- Since row B4b (D133, D134) `playback.stop` takes `fade`, a time from `5s` to `5m`: what plays fades out over it
  first, as a limit's overrun does, and stops at once where nothing plays or its volume is not known. With `after`, it
  takes `from`: `start`, the default, counts the time from when the action ran; `last-press` starts the timer again at
  every press on the station, a refused one too, so that it stops once nobody has pressed for that long; the node says
  so as when a rule starts a timer again. `from`
  without `after` is an error. The template `sleep-timer` (`after`, `20m` by default, and `fade`) writes the rule
  `when: { inactivity: <after> }` with `playback.stop` and its `fade`, which stops once nobody has pressed for that
  long while something plays; a stop at a time of day is a rule with `when: { time }`.
- A sleep timer counts the time since someone was at the station's devices. A call of the API that acts on what plays
  there (`playback.set-volume`, `playback.play`, `playback.pause`, `playback.resume`, `playback.next`,
  `playback.previous`, `scene.run`, `surface.press`) is no press: it does not start a `last-press` timer
  again, nor the count of a `when: { inactivity }`. It ends a fade that a press would end, since whoever called wants
  what plays now. If the fade was the stop of a sleep timer, that one counts again from the call: the rule of
  inactivity alone, the station's other rules of inactivity counting on, or the `last-press` timer, started again for
  its `after`. What plays then fades out and stops again after that time. A sleep timer whose stop comes while another
  fade goes on joins that fade, and counts again when a call ends it. A press during such a fade ends it as well: the
  rule of inactivity counts again from the press, but a `last-press` timer that ran out does not start again, and what
  plays goes on until something stops it. A stop at a time of day, or of a timer `from: start`, whose fade a press or a
  call ends does not come back either.
- A press runs a scene as its steps (`scene.run` as a gesture's action or a step of its list): they are checked on a
  copy of the core and the press is refused as a whole if one would be, with `StepsRefused`, as any list of steps is
  (D128). There `play` does what a key of the item does. A press's list has at most 16 steps with those of its scenes,
  and a scene that switches the profile before the last step of the press is refused where it is run. A timer a press
  would start before the node has read a clock refuses the press. A placement does these actions on a gesture only,
  not as its own `action`, and a slot of a template does none of them.
- A rule runs a scene step by step, as it does its own actions (D101): a step that is refused or held does not keep
  the others from running, and a request is sent as often as the steps ask for it. The rule log has one `acted` entry
  with `action: scene.run`, the scene, and its `steps`, each with its action and what became of it (D130); its
  `outcome` is that of the first step if every step was refused, of the first held step if one was held, done otherwise; `jukelet rules log` prints it on one line. A scene a press ran is
  not in the rule log.
- Steps do not wait for the answer of an HTTP request, and one that fails stops nothing (ADR 0035); `on-error` is
  refused. A request of a press is sent with no rule, said in the node's log as "of a press", and not in the rule log.
- The API's `scene.run` (`station`, `scene`) runs a scene on a station as a key of the station would, a pack's scene
  too: its steps are checked on a copy of the core for the station's active profile, and none runs if one would be
  refused (`step-refused`, naming the step). A scene a key would not run is refused before any step
  (`not-for-a-key`): one that starts or stops a mode, switches the profile before its last step, switches to a profile
  that asks for its PIN, switches while the station's active profile keeps its devices from switching, or plays for a
  profile its `play` names. What it plays belongs to the station's active profile, whose limits hold it as they hold
  what a key plays, also for an overrun; it goes to the history as asked from the remote, and it is not in the rule
  log. It acts on a fade and a sleep timer as every call of the API does (above).

### Integrations as built

Since row A1 of milestone 0.6 (F-ACT-12, D299), `integrations` holds instances of integration plugins, each with
its `plugin` and its `settings`, as `outputs` does. A household may have two of one plugin, as two brokers:

```yaml
integrations:
  home-assistant:
    plugin: mqtt
    settings:
      broker: mqtt://broker.example
      user: jukelet
      password: { secret: mqtt-password }
```

- The program links `mqtt` (F-ACT-12), and `simulated-integration`, which has no settings, for tests. The settings of
  `mqtt`:
  - `broker`: `mqtt://<host>` or `mqtt://<host>:<port>`, port 1883 if none; MQTT 3.1.1 over TCP, without TLS.
  - `user` and `password`, only with a user; none for a broker that lets anyone in.
  - `base`: the topic its state begins with, `jukelet` if none. It is also the client's identifier at the broker, so
    two nodes on one broker, or two `mqtt` integrations of one node, need two: with one, the broker turns each away
    for the other in turn.
  - `discovery`: the prefix Home Assistant reads discovery at, `homeassistant` if none; not used yet.
- What `mqtt` keeps on the broker, retained, as JSON:
  - `<base>/status`: `online` while the node is connected, `offline` otherwise.
  - `<base>/station/<station>`: `{"profile":{"key":…,"name":…},"selectable":[…]}`, the active profile and those
    that can be chosen there.
  - `<base>/output/<instance>/<device>`: `{"state":…,"title":…,"item":…,"owner":…}`, the state `starting`,
    `playing` or `paused` and the profile whose session it is, or `{"state":"idle"}` while it plays nothing of the
    node's.

  Each is what the node hands the integration, as it hands it: while a private profile listens, the profile, and the
  title and the owner of what its session plays, are `private`, and the item is `itm_00000000000000000000000000`,
  which names none (NF-PRIV-1, S-08). A message larger than the client sends (256 KiB), as one with a very long
  title, takes away what the broker kept for its topic. A station or an output that the configuration takes away
  stays on the broker with its last message until something takes it away there. Volume and mode are not published
  yet.
- The log says when the client connects to the broker, why a connection broke or could not be made, as a password
  the broker refuses, once for each reason until it changes or a connection is made, and a message too large to
  send.
- The settings are the plugin's. A value `{ secret: <name> }` at any depth is the secret of that name from the
  node's state folder, set with `jukeletd secret <name> --state <folder>`; the plugin gets the secret, never the
  name.
- An integration that cannot be made does not stop the node: a plugin the program does not have, settings the
  plugin refuses, or a secret that is not set or cannot be read without a state folder. The log says why, and the
  node tries again when the configuration changes. A secret set later is read when the node starts again.
- A change of an instance's `plugin` or `settings` makes it again; an unchanged instance is kept.
- What an integration may ask of the node is in `plugin-api.md`, section 14, "Integrations".

### Layers as built

Since milestone 0.1 (2026-11-30) a configuration is read as layers (ADR 0005), since milestone 0.6 (row B2 of
`plan-0.6.md`, 2026-12-12) with `packs` between `defaults` and `files`, as "Packs as built" says. Since ADR 0044
(2026-12-13) the layer `managed` is gone, and the layers are `defaults`, `packs` and `files`; `subscription` is not
built.

- `defaults` is one document inside the program (`crates/jukelet-host/src/config/defaults.yaml`); it says its schema and
  nothing else yet.
- `files` is what `jukeletd run <configuration>` names: one file, or a folder, of which every file ending in `.yaml` or
  `.yml` is a document, also in the folders inside it (the owner's choice, 2026-11-30). Names that start with a dot are
  passed over, files and folders alike, and so is a link to a folder. A folder without a document is an error. A copy of
  a document left in a folder below is therefore read too, and is refused as an entity in two documents.
- `packs` is the folder `packs` in the folder that `jukeletd run --state <folder>` names, or the folder that `jukelet
  config` names with `--packs <folder>`. ADR 0005 writes a layer `packs/<namespace>` for each pack; their keys are in
  their own namespaces and cannot meet, so they are one layer of the merge here, and two documents of two packs never
  define one entity (D364).
- A change through the API (`config.change`), the panel's and an assistant's among them, is written into the
  household's documents in place (ADR 0044): an edit changes the text of the value it names, and every other line,
  comment and blank line stays as it was. A value is changed in the document that says it. An entity that no document
  of the household's has yet goes into the document that holds the other entities of its section, if exactly one does,
  and otherwise into `<section>.yaml` at the top of the configuration's folder, made if it is missing; a configuration
  of one file takes everything. A removal of what only a pack or the defaults say is written as the marker
  `{ $remove: true }`. A new value is written plain where it reads back as the same text, and as JSON otherwise. The
  edits are made, the layers with them are validated as a whole, the node applies the result, and only then are the
  documents written, each whole, in place of the old one with its permissions; a change the node refuses leaves the
  documents as they were.
- Each change is a step of the configuration's history, a journal in the folder `.jukelet` of the configuration's
  folder, or of the folder of its one file, which the reader of the documents passes over as every name with a dot.
  `.jukelet/history/<step>.patch` holds a step: a few lines that say who made it, when, how (`start`, `change`,
  `file`, `node`, `undo`, `revert`, `restore`), in which editing session and why, a blank line, then a unified diff of
  each document it touched, with paths relative to the configuration's folder, which `patch -p1` and `git apply` read.
  `.jukelet/last/` holds the documents as the last step left them. A step is written as begun, then the documents,
  then `last/`, then the step is marked done; a step a power cut cut off is finished or undone when the node starts.
  A person's edit of a document is told from `last/` and recorded as a step of the kind `file` once the node runs it,
  and at the start for an edit made while the node was stopped. The API lists the steps (`config.history`), undoes the
  caller's last step, of an editing session if it names one (`config.undo`), takes one step back (`config.revert`),
  puts the documents back as they were before a step (`config.restore`) and deletes the history
  (`config.history-delete`), as [the API's reference](reference/api.md) says.
- With `household.configuration-history: false` ("History as built") the journal holds a step only while it is
  written, and the node remembers the last 100 steps made since it started, which `config.undo` takes back;
  `config.revert` and `config.restore` are refused. Switching it off is the last step recorded;
  switching it on again starts the history anew, with a step of the kind `start`.
- The node must be able to write the configuration's folder. Where it cannot, it runs what the documents say, says
  so in its log, and refuses changes through the API until it can.
- `jukeletd run --managed <file>`, and without it `managed.yaml` in the state folder, is read only to bring in what an
  earlier version kept in the layer `managed`: at the start, what it says is written into the documents as one step of
  the kind `node`, and the file is removed. Where that cannot be done, the file stays and is brought in at a later
  start, and what it says is not applied until then. `jukelet config` and `jukelet pack import` have no `--managed`.
- Every document says `schema: 1`, also one that only overrides. A document that is empty or is not a map is refused.
- `schemas/config-layer.json` is the JSON Schema of one document of a layer, made from `config.json` by the rules of
  the merge below: where a map is merged by key every field may be left out and every value may be the marker, the
  marker may stand beside other keys of a map, what is inside a list is written whole, and the top of a document says
  its schema and carries no marker. It refuses a misspelt key and a value of the wrong type as `config.json` does;
  that an entity has what it needs once the layers are merged, and that a choice of fields (a scope, a trigger) is
  not made by two layers, only the node checks.
- The merge follows the table in section 1. Free-form `settings` of a plugin instance are a map like any other and merge
  by key; a list in them is replaced.
- The marker is the map `{ $remove: true }` in the place of the entity or the field: `music: { $remove: true }` removes
  a screen, `brightness: { $remove: true }` a field. The draft did not say what a marker with other keys beside it
  means. The owner chose on 2026-11-30: the lower layers' value is removed and the other keys are all that is there,
  which is also the way to replace a map instead of merging into it. A marker with nothing below it removes nothing and
  is no error, because the lower layer may have changed. Refused: a value other than `true`, a marker at the top of a
  document, and a marker anywhere inside a list, where it could remove nothing.
- Within one layer documents add up, and an entity (`screens.stories`) that is in two of them is an error that names
  both. A layer's documents are never merged into each other entity by entity, and their order changes nothing: a marker
  on a section (`screens: { $remove: true, … }`) removes the section of the lower layers and nothing that another
  document of its own layer says. A section that is not a map (`screens:` with nothing after it is null) is in one
  document of a layer.
- Only the merged configuration is read into the model and validated. Each problem names the document that says the
  value, with the line and column there, and the diagnostic carries the layer. For a map that several documents add to
  (a screen with an overridden label), that is the highest of them: the map was right, or another document's problem,
  until that one changed it. What no document says (a configuration without a station) is put to the only document
  outside the defaults, and to none if there are several.
- A value is now typed by how it is written and not by what the model expects (accepted by the owner on 2026-11-30),
  because documents are merged as data before the model reads them. `label: 123` was the text "123" in M0 and is refused
  now ("invalid type: integer `123`, expected a string"); it is written `label: "123"`. This is the JSON data model that
  ADR 0005 restricts documents to, and what an editor with the JSON Schema shows. Of YAML's words for true and false
  only `true` and `false` are booleans (YAML 1.2); `yes`, `no`, `on` and `off` are text.
- A key of a map is always text, so a screen may be called `1`; a reference to it is a value and is written `home: "1"`.
  The message for `home: 1` is the general one about a wrong type and does not say to quote.
- A folder of packs that lies among the documents of the `files` layer is refused, because it would be read as both
  layers.
    A folder below the configuration folder that the program is not allowed to read is passed over, as a volume's own
  `lost+found` is (the owner's choice, 2026-11-30); `jukeletd run` names it when it starts and `jukelet config check`,
  `show` and `diff` when they read, because a document in it is not part of the configuration. Any other failure to read
  a folder is an error, and the configuration folder itself must be readable. A folder that turns unreadable while a
  node runs takes nothing out of the running configuration: the node reports it and keeps what it runs.
- While `jukeletd run` runs, it reads the documents again twice a second and applies a change within
  about a second of the last write, as a whole or not at all (S-25). An edit that does not validate is written to the
  program's log with the document, the line and the reason. One that validates and that the node cannot apply, because
  it names a plugin the program does not have or a device that cannot be opened, is written with the instance and the
  reason, without a line; it is not tried again until a file changes. In both cases the node runs on as it was. A
  document that is saved while it is half written is waited for: a change counts when two looks in a row read the same.
  Documents that appear or disappear are changes like any other, and are noticed later than an edit, within about ten
  seconds: the folder is walked at every twentieth look, because it may hold much besides documents.
- `jukeletd run` says when it starts that changes are written into the documents, and names the folder of their
  history.
- The program `jukelet` reads the same documents without a node: `jukelet config check` validates them, `jukelet config
  show` prints the effective configuration (as JSON, which is a document of this schema; `--origins` gives the layer,
  document and line of each value), and `jukelet config diff` lists what the household's documents override of the packs
  and the defaults; what only the household says is no override and is not listed. An override is one value: where maps
  merge, each value inside them is listed by itself, a list is one value, and a removal marker is listed as what it
  removes.
- A client of the API reads the same with `config.get` (2026-12-14), whole or one section: the merge as the documents
  write it, before templates make their rules, with the layer, document, line and column of each value, a revision
  of the documents of every layer and the step of the history that left the household's so. It is shown the sections
  it may edit, and nothing that can grant access: a header's text, a value in a plugin's settings under a member named
  as a password, a token, a secret or a key, and what the log leaves out of an address. [The API's
  reference](reference/api.md) says more.
- A mistake of shape (an unknown key, a wrong type, a missing field) is found in the merged document, so its text now
  comes from `serde` and carries the keys that lead to it: `home.yaml:21:5: profiles.family.colour: unknown field …`.
  The path is found with `serde_path_to_error` 0.1.20 (MIT OR Apache-2.0, checked on 2026-11-30), which the build
  already had through `axum`. Such a mistake is still reported one at a time and hides the contradictions; mistakes of
  single documents (schema, a marker, an entity twice) are reported together with the contradictions. A marker refused
  inside a list is taken out of the list, so that it is not reported a second time as an unknown key.

### Packs as built

Since milestone 0.6 (row B1 of `plan-0.6.md`, 2026-12-11) a content pack in a folder is read and checked, and `jukelet
pack check <folder>` says whether it could be imported, or what is wrong with it with the file and the line, as `jukelet
config check` does for a household's configuration. Since row B2 (2026-12-12) the packs in the node's folder of packs
are a layer of its configuration, each in its namespace, and since row B3 (2026-12-12) they play from the household's
sources of the plugins they name. Since row B4 (2026-12-12) `jukelet pack import` puts a pack into the folder of packs
(below). The archive of section 7 is not read yet: a pack is a folder.

- The folder has the manifest, `pack.yaml`, at the top, and the pack's documents in and below it: every other file whose
  name ends in `.yaml` or `.yml`, found as the layer `files` finds its documents, with names that start with a dot
  passed over. Unlike in `files`, a folder of the pack that cannot be read is an error, since all of a pack is its
  author's. A pack without a document besides its manifest is refused. Everything of a pack is inside its folder: a
  link, to a file or a folder, and anything that is neither a file nor a folder, as a named pipe or a device, are
  refused wherever they are in it, and nothing is read through one. So is a file with another name too, a hard link,
  whose other name may be outside the pack, where the system says how many names a file has: Unix-like systems do, and
  on Windows the standard library does not, so there it is not checked. A pack unpacked from an archive (row B8) is
  written by the node, each file under one name. A document, the manifest included, has at most 1 MiB, and the files of
  a pack together, its pictures and recordings included, at most 256 MiB in at most 4096 files and folders, an empty
  folder counted too.
- `schemas/pack.json` is the JSON Schema of a pack's documents but its manifest: the sections a pack may have, the
  keys of its entities and of the rules of its modes without a namespace, entities written whole and no marker.
  `schemas/pack-manifest.json` is that of `pack.yaml`. The rest of what is refused below, the node checks.
- The manifest:

  ```yaml
  schema: 1
  id: classic-tales                  # the namespace of the pack: one lower-case word
  name: { en: "Classic fairy tales", pl: "Klasyczne bajki" }
  version: 1.2.0                     # three numbers, as semantic versioning writes them
  licence: CC0-1.0                   # what may be done with the pack, as an SPDX expression
  authors: ["…"]
  requires:
    plugins:
      - { id: podcasts, version: ">=0.4" }   # the versions as Cargo writes them; without them, any
    capabilities: [render.colour-emoji]      # host capabilities (ADR 0008)
  provides:                          # entities the household is meant to use
    screens: [stories]
    trees: [tales]
  ```

  `schema`, `id`, `name` in at least one language (by language tag, as in `pl` or `en-GB`) and `version` are needed;
  the rest may be left out. Each entity that `provides` names is one the pack defines, of a section whose entities have
  keys. A key the manifest does not know is refused. The pack's items and containers name the plugins as their sources
  (below); a node has a plugin for a pack where the household has a source of it, and the versions and the capabilities
  are not compared yet (D475, below).
- A document of a pack is written as a household's is, and has only the sections `screens`, `templates`, `series`,
  `collections`, `trees`, `modes`, `rule-templates` and `scenes`. Every other section is refused, with the reason: the
  household's `sources`, `outputs`, `stations`, `profiles`, `rules`, `http-requests`, `household` and `behaviours`,
  `plugins` and `packs`, and for now `items` and `speech` (D314, below).
- The keys of a pack's entities are written without a namespace (`stories`, not `classic-tales/stories`); a key with
  one is refused, and so is one of the entities inside an entity, as the rules of a mode. The node puts them in the
  pack's namespace when it reads the pack as a layer (D305), below. Within a pack, as within a household's layer, an
  entity is in one document, and every document says `schema: 1`.
- A pack removes nothing: `$remove` is refused wherever it is written in a pack, since the layers below a pack's are not
  its own.
- What a pack defines is read into the model and validated as a household's configuration is, on its own. A reference is
  therefore to what the pack itself defines, or to an item by its identifier; one to what a household defines (a screen,
  a template, a profile, a source) is refused as one to something that is not there (D305, threat model 4.6). A station,
  which every node needs, is not looked for. An item or a container written by where its source has it names the plugin
  in `source`, one the manifest requires, and a source of that plugin stands in for the household's while the pack is
  checked (D368, below). Its `path` or `uri` names a folder or an item of the source, any of them, but one that names
  the whole source, however written (empty, spaces, `/`, `.`, `./`), is refused (D472), and so is a shelf of an
  account's library, whose first part is `library`, as `library/playlists`: all that the account keeps of a kind (D473,
  section 14 of `plugin-api.md`). The core cannot tell which plugins have accounts, as no plugin says so where a pack is
  checked, so the name is refused at every source, a folder `library` of local files too, and the message says that the
  name is the reason. A pack explores only its own trees: a placement's `explore` and an `explore: deny` name nodes of
  the pack's trees, and a node of a pack's tree lists no node of a source's tree (`from`), as a source's tree is the
  household's library (D470).
- A rule template of a pack is checked as a template, whether it is used or not, and its rule is checked as the pack's
  other content is: made into a rule with a value in every hole (the parameter's default, or a made-up value of its
  kind) and validated with the pack, so that what the template names itself is the pack's own. What a hole stands for is
  the household's to give, and is checked in the rule the household makes; a default is written in the pack, so what it
  names is the pack's own, as the rest of the template, and a problem of it is said at the default. A template whose
  rule does not fit the model with those values is refused, with the values said: a pack that cannot be read whole into
  the model is never valid. What does not fit is left out and the rest read again, so that what else is wrong is said
  too. A pack's template may not send an HTTP request (`http.request`), as a pack sends nothing over the network, nor
  switch the profile (`profile.switch`), as the profiles are the household's, whatever values are given. Anywhere in a
  pack, `mode.stop` names the mode it stops, one of the pack's: without it, it stops whatever mode is on. Changes of the
  volume and rules with times are allowed; the import lists them for review (threat model 4.6, row B4).
- A pack's timers are its own: `timer.start`, `timer.cancel`, `playback.stop` with `after` and a rule that listens to a
  timer (`when: { timer }`) name a timer by one lower-case word, and the layer puts it in the pack's namespace, so the
  pack's `sleep` is not the household's. `playback.stop` with `after` and no `timer` runs the pack's `sleep`. Where a
  hole without a default names the timer in a template's rule, the household names it in the rule it makes.
- A pack's template writes the plugin of an item's or a container's source itself: a hole in `source` is refused, as
  the household's rule made from the template would fill it with a source of the household's (D471). The whole item
  may be a hole, which the household fills with an item of its own.
- A pack's rule listens to no webhook (`when: { webhook }`): a webhook is named by the household and called with a
  token the node keeps in its identity data, so a pack has none of its own. Where a hole names it in a template's rule,
  the household names it in the rule it makes, and the hole's parameter has no default.
- A pack names no counter: a counter is kept by the household's rules, and the rules of a mode keep none. A rule of a
  pack's mode reads none, and a pack's template names the counter its rule keeps, and one it reads, by a hole: `$rule`,
  the name of the household's rule made from it, or a parameter without a default (D365).
- A rule of a pack's mode made from a template of the pack is checked as it is made, with the values the pack gives it:
  a value is refused for the field it fills, as one written there is, whatever the kind of its parameter, so a value of
  the kind `profile` that fills `when: { webhook }` is refused (D365).
- The pictures and recordings that a pack's documents name are not looked for in its folder.

The layer `packs`:

- The node reads the folder `packs` of its state folder (`jukeletd run --state <folder>`), and `jukelet config check`,
  `show` and `diff` the folder named with `--packs <folder>`. A folder of packs that is not there holds none. Each
  folder in it whose name does not start with a dot is a pack, read as `jukelet pack check` reads one, and is named
  after the `id` of its manifest; a folder with another name is refused (D360). A name with a dot is passed over, so
  that an import can write a pack beside the folder and put it in place in one step, and keep the version before.
- A node leaves out a pack that fails its checks, whole, and runs the rest of the configuration: one that `jukelet pack
  check` would refuse, one whose folder is misnamed or cannot be read, one with a document that is not valid YAML, and
  one whose namespace is also the key of a source or a tree of the household's (D365). Whatever else is in the folder
  of packs, a file or a link, is passed over too, as no pack. The node says in its log, when it starts and whenever the
  files change, what it left out and why, with the file and the line in the pack (D361). `jukelet config check`
  reports the same as problems, and exits with 1: "a node would leave out the pack 'broken' and run the rest".
- What the household's documents say of an entity in the namespace of a pack that is left out, in any section, is left
  out with the pack: `screens.broken/stories`, which a change of the pack's tile in the panel writes, is not applied,
  and the pack's notice names it with its line. The documents are not touched, and what they say is applied again once
  the pack passes its checks (until ADR 0044 this held for the layer `managed` only). A household's own entity that
  names one of the pack's is not left out.
- A household's document that names what a pack left out defines, as `home: broken/stories`, is a problem as one that
  names what is not there is, and says which pack is left out; it refuses the configuration, so a node does not start
  with it, or runs on as it was when the files change. Leaving out the household's profile, placement or rule instead
  would change what the household wrote in ways the program does not choose for it.
- A pack that ran and is left out on a change leaves as a removed entity does: its screens leave the surfaces, its
  mode, where it was active, ends, and does not start again when the pack is back. A timer it started is the
  station's and runs on: a sleep timer stops playback at its time.
- The layer puts every key the pack defines in its namespace, `stories` as `classic-tales/stories`, and every value
  that names one of them: a placement's `screen`, `series`, `series-entries`, `collection` and `explore`, a screen's
  layout `template`, a mode's `screens` and the keys of its rules, a rule's `template`, the `scene`, `mode`, `rule` and
  `timer` of an action, a condition's `mode`, a `when: { press }` and a `when: { timer }`, and the series of an `unlock`
  and the nodes of an `explore: deny`. A rule of a mode made from a template of the pack is put in the namespace as it
  is made, so a value the pack gives the template takes the namespace for the field it fills. In a template, a hole
  (`$name`) is left as it is, as the household's rule made from it gives it; a parameter's default takes the namespace
  where its hole fills a field that names a key, as it is the pack's (D365). The household refers to a pack's entities
  in the namespace: `home: classic-tales/stories`.
- An item or a container of a pack plays from a source of the household's: where the pack writes a plugin in `source`,
  the layer writes the key of the household's source of that plugin. It is the source the household names in
  `packs.<id>.sources.<plugin>`, or else the household's only source of the plugin (D304, D368). The section `packs` is
  the household's, written in its files, by hand or through the panel (D369):

  ```yaml
  packs:
    classic-tales:
      sources: { podcasts: pods }        # the household's source the pack's podcasts play from
  ```

  A pack is left out, as one that fails its checks, where the household has no source of a plugin the pack plays from,
  several of which it names none, or names one that is not a source of that plugin; the notice says what to set and
  what the pack names at that source. This is read again whenever the files change: a second source of the plugin
  leaves out a pack that played from the only one, until the household names one. Of a source, a pack reaches only the
  items and the containers it writes (D470), which may be any folder of the source. The household's only source of a
  plugin is bound without being named, also when the pack names folders of it (D472), so the node says in its log
  which source each pack plays from and what it names there: the first five of its `path`s and `uri`s and how many
  more, when it starts and, after a change of the files, in the lines that changed. `jukelet config check` gives the
  same lines as notes, and `jukelet pack check` lists every name, by plugin. A
  `packs.<id>` of a pack that is not there, or a `packs.<id>.sources.<plugin>` of a plugin the pack does not require, is
  noted in the same way, and refuses nothing. An item is the same item from every source of its plugin (ADR 0020), so
  where a story was left is kept when the pack plays from another source, and what plays when a pack leaves goes on to
  its end.
- The household's files are above the packs and override what a pack says, value by value, as
  they override the defaults: `screens: { classic-tales/stories: { name: Bajki } }` renames the pack's screen.
- `jukelet config show --origins` names a pack's file and line for what it says, found as the pack writes it, without
  the namespace; so does a problem of the merged configuration that is in a pack's document.
- The node watches the folder of packs as it watches the household's files: a pack's document that changes is read
  within about a second, and a pack that comes or goes within about ten seconds.
- A timer kept by the node through a restart is recorded with its station and name apart by a space, which neither has.
  One recorded before, with a `/` between them, is read as it was and recorded again the new way (D363).

The import (row B4), `jukelet pack import <folder> <configuration> --state <folder>`:

- Before anything is written it shows what the pack is (id, version, name, authors, licence, what it brings); for each
  plugin it requires, the household's source it would play from and every `path` and `uri` it names there; the
  capabilities it asks for; what to look at before importing it; which profiles would show its screens, and what each
  `--attach` adds; and whether a node would run it, read with the household's files and the packs
  there, the pack in its place, as the node reads them, or the problems for which the node would leave it out. A pack
  that a node would leave out is not imported, and one that is in the folder of packs already is not replaced: an update
  is row B6. `--dry-run` shows the preview and writes nothing, and its exit code says whether the pack would be
  imported: whether a node would run it, and whether what refuses an import holds, which is said before the question
  too. A state folder that is not there is refused and not made. Without `--dry-run` the import asks `y` on a terminal,
  and without a terminal it is refused unless `--yes` is given.
- What it lists to look at (threat model 4.6), by the entity it is in: every scene, which a key or a rule runs; and,
  in a rule of a mode, a template, or a gesture of a placement, what acts at a time of day (`when: { time }`), after a
  while without a press (`inactivity`) or when a timer runs out (`timer`), starts a timer, stops playback `after` a
  while, or sets, steps or limits the volume (`volume.set`, `volume.step`, `restrict: { volume.max }`). A pack has no
  HTTP actions, webhooks or pictures by address to list: they are refused or not in the schema. The versions of the
  plugins and the capabilities that the manifest names are listed and not compared: no node says yet which it has.
  Decision D475, put to the owner, built as recommended.
- It never writes the household's documents (D474, put to the owner, built as recommended; since ADR 0044 the node
  writes the change into the documents, as before into its managed file). A node that runs holds the lock of its state
  folder, `state.lock`, which the import tries to take: where it is taken, a node runs, and a source chosen with
  `--source <plugin>=<source>` and the profiles attached with `--attach <profile>` go to it as one `config.change` at
  `--node` (default `127.0.0.1:7878`), which the node takes whole or not at all and writes to `packs.<id>.sources` and
  `profiles.<profile>.screens` in the household's documents, as one step of the configuration's history with the
  description "the pack '<id>' imported", and with the audit trail. It goes once the pack is in place, as the node
  checks a change with the packs on disk and a profile's list may name only screens that are there; where the node
  refuses it, the pack is taken out again the way it came in, through `.import-<id>`; where no answer comes, the pack
  stays, as the node may have taken the change before its answer was lost, and the import says that it cannot tell. Once
  the node took it, the configuration the import names must hold the change: a node at `--node` that runs on other
  documents writes it into its own, and the pack is taken out again, as the API does not say which folder a node runs
  on; that node keeps what it took, so `--node` names the node of the state folder and no other, until a node can say
  which folder it runs on before the change is sent. Until the change comes, a node may read the pack and leave it out
  for want of a source, which its log says, and the node says what the change makes of the pack when it applies it.
  Where the lock is taken and no node answers at `--node` (`node.overview`), the import is refused, as a restore of a
  backup holds the lock too. Where the lock is free, or there is no `state.lock` as no node ran yet, no node runs, and
  `--source` and an `--attach` that changes a profile are refused, as only a node writes the household's documents.
  Whether a node runs is asked before the question and again after it, as a node may have started or stopped meanwhile.
  The import takes no lock of the state folder and makes no `state.lock`: a node that starts while it copies reads the
  pack once it is in place, as no node reads a name in the folder of packs that starts with a dot, `.import.lock` and
  `.import-<id>` among them. Where the system cannot lock the file, the import is refused, as whether a node runs cannot
  be told. A pack in place that is the one imported file for file, as an import stopped before it gave the node the
  change leaves it, is not copied again, and the import goes on to the change; where the node refuses it, that pack
  stays, as this import did not put it there. The other option was for the import to write the file itself under the
  lock, refused while a node runs: two programs would write one file, and the change would not be in the audit trail.
  The folder of packs is written by imports only.
- The copy (D477, put to the owner, built as recommended): the pack is copied into `.import-<id>` in the folder of
  packs, a name with a dot that no node reads, made durable, checked again, and renamed to `<id>` in one step, so a node
  that watches the folder sees the pack whole or not at all. Only what a node reads is copied: files and folders whose
  names start with a dot stay behind. Each file is opened again without following a link as it is copied, and a link, a
  file with a second name, anything that is neither a file nor a folder, more than 4096 files and folders or more than
  256 MiB end the copy; so does a copy that is not, read and checked, the pack that was shown. Nothing is put in place
  then, and the folder is taken away; one that an import left when it was stopped is taken away by the next import, of
  any pack. An import holds `.import.lock` in the folder of packs while it puts a pack in or takes one out, and one that
  finds it held is refused, so that two imports never write one `.import-<id>`. Should the folder of packs not be made
  durable once the pack has its name, the pack is taken out again.
- Which profiles show the pack (S-13, F-COL-3, F-SCR-1): a profile without `screens` has every screen, the pack's among
  them, and one with `screens` has only those it lists; the preview names both. `--attach <profile>` adds every screen
  of the pack to the list of a profile that has one, the screens its screens open included, since a screen that is not
  listed hides every placement that opens it; the list is the profile's as the layers merge it, written whole, so that
  the node keeps the whole list from then on over the list in the household's files, as it keeps a change made in the
  WebUI, which the preview says. A profile without a list is left without one, as a list would hide the screens added to
  the library later, and the preview says so. Nothing adds a key that opens the pack's screens: a placement or a
  profile's `home` of the household's names one, as `classic-tales/stories`. Decision D476, put to the owner, built as
  recommended.
- Not yet: whether each item is available to the household's account (row B5), an update with a difference (row B6),
  an archive or an address (row B8), and the import in the WebUI with an administrator's confirmation.

Where the draft of section 7 met the code:

- Section 7 listed modes, item overrides and rule templates among what a pack may have and left out profiles, scenes and
  HTTP requests, while section 3 says what a profile in a pack may contain. Decision D306, put to the owner and built as
  recommended: profiles and `http-requests` are refused, and scenes are allowed; the import lists them for review
  (threat model 4.6, D475, below).
- "Behaviours for its own entities": the values on the pack's screens, placements and collections and of its modes are
  allowed; the section `behaviours`, the values for the whole household and for item types, is refused, and so, for
  now, are the values on single items (`items`). An item is nobody's: its identifier comes from its source's kind and
  the source's own identifier (ADR 0020), so the item a pack places is the one the household places too, and a value
  on it holds wherever it is shown. `core.hidden` would hide the household's own, `core.favourite.to-account` and
  `core.account.<source>` would reach a service account, and even a label would rename the household's tile. A pack
  sets what it needs on its own screens and placements, where a placement has a label and an icon of its own. Decision
  D314 of `plan-0.6.md`, put to the owner: refused until values can hold for the pack's own placements only. Wherever
  a pack sets behaviours, it sets only `core.on-enter`, `core.sort`, `core.next`, `core.resume`, `core.series.mode`,
  `core.gesture.long-press`, `core.letters.groups`, `core.label`, `core.icon` and `core.hidden`, which spend and
  publish nothing of the household's: a mode's values are the whole household's while it is on, so a mode of a pack
  with `core.favourite.to-account` or `core.account.<source>` would reach the household's accounts, and a plugin's
  behaviour may do anything its plugin does. The core's own rules say where each is taken: a label, an icon and
  `core.hidden` on items only, so in a pack on its own collections. Decision D317, put to the owner.
- "Speech recordings": refused for now, with `speech` as a whole. A recording is said in the place of its text, as the
  node would say it (`speech.recorded`, "Speech as built"), whoever says the text, so a pack's recording of the text of
  a PIN prompt would be said in its place; a pack's own messages cannot be told apart from the node's and the
  household's, since the layer puts a pack's keys in its namespace (row B2) and a message's text has none. A voice
  (`speech.voices`) runs a program, and a pack is data. Decision D314, as above.
- `requires.schema` is not read: the manifest's `schema` and every document's say it already.
- `attach-suggestion` is not read: the profile template that it names is nowhere in the schema. A profile does not yet
  attach screens (F-SCR-1), so the import attaches a pack to none and says so (D476, below).
- `content-check` is not read: an import checks the availability of every item (F-COL-3), whatever a pack says.
- The draft did not say that a pack removes nothing, that its keys are written without the namespace, which fields of
  the manifest are needed, or how a version is written; they are as above.

### Private profiles as built

Since milestone 0.5 (row P4, 2026-12-12) a profile takes `visibility: public | private` (`public` without it) and,
if private, `allow-switch-back-on-device` (F-PRF-3, F-PRF-8, F-PRF-12, ADR 0013).

- No station offers a private profile: it is refused in `selectable-profiles` and as a `default-profile`, and so is a
  `profile.switch` to it in a placement, a gesture, a scene or a rule. Only the API's `station.switch-profile` makes
  it active, for a caller permitted to activate it; any other caller gets the kind `permission` and the reason
  `not-permitted`.
- While a private profile is active, the station shows its screens. Its keys of profiles and the switcher are marked
  unavailable and refused, unless `allow-switch-back-on-device: true` lets a device switch the station back to a
  profile the station offers. Without the key a device may not. A public profile does not take the key, and a
  private one takes no `switch.pin`, which a device would ask for when it switches to the profile.
- The station always goes back from a private profile to its default: after 30 minutes without input, or after the
  time `return.after-inactivity` gives. `return.stay-while-own-session-plays` is refused for a private profile. What
  the profile plays keeps playing, and stays its own (S-17).
- A change of the configuration keeps a private profile active while the household still has it as a private
  profile. Otherwise the station goes back to its default.
- The active profile is not kept across a restart, so a private one is not either.
- No profile is keyed `private` (since 2026-12-12): answers and devices say that word in place of a private profile
  they do not name, and a profile so keyed would read as one. The key is refused before Jukelet's first release, so
  no released configuration has one.
- Nor is a profile keyed `private-` with a number, as `private-2` (since 2026-12-15): where an answer lists entries by
  profile, as a screen's behaviours, several private profiles read `private`, `private-2` and on.

## 11. Open points

1. Whether durations and times are strings (`20m`, `"20:00"`) or structured values; strings are friendlier to
   write and need a strict grammar. Strings, decided by the owner on 2026-12-12: `config.json` gives each field the
   pattern of the grammar the node reads it with.
2. The binary encoding of documents for the Embedded variant.
3. The exact anchor grammar for layout templates. Built in milestone 0.1 as section 10 says, and decided by the
   owner on 2026-12-01 (`plan-0.1.md`, section 1, D10).
4. Whether inline rule definitions inside a profile are worth the second way of writing the same thing.
5. An item's identifier is derived from the *kind* of its source and its external identifier (ADR 0020). Two
   instances of one plugin, for example two `local-files` sources with different folders, then give the same
   identifier to different files with the same relative path. Either the instance has to enter the derivation
   for sources whose identifiers are not global, or such a source has to make its identifiers global itself.
   One instance per plugin is safe until this is decided.
6. How `sources.<key>.settings.roots` with several folders maps to identifiers; the local-files plugin reads one
   folder so far.
7. Whether a node that is started by hand finds a state folder by itself when none is named (ADR 0028 leaves it
   to the first package).
