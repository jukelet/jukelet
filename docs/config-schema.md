# Jukelet – Configuration schema (draft)

> Version 0.1 (draft, 2026-11-29). Schema version `1`. Decisions: ADR 0005 (layers and change sets), ADR 0020
> (keys), ADR 0009 to 0016 (the entities). The normative form will be a JSON Schema generated from the types in
> `jukelet-api` and published with each release (F-CFG-2); this document describes its shape with examples.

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
- Editors get completion and validation by pointing at the published schema:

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
| `speech` | Speech providers, voices, recorded utterances | 0021 |
| `plugins` | Installed plugins, granted permissions, settings | 0004 |
| `packs` | Installed packs and their versions (managed by the program) | 0005 |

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

outputs:
  sonos:
    plugin: sonos
    devices:
      mia-room: { match: { name: "Pokój Mii" }, volume-ceiling: 60 }
      living-room: { match: { name: "Salon" } }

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
    voice: { provider: piper, voice: gosia-medium }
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
    source-accounts: { spotify: kids }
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
      album: { core.on-enter: play }
    rules: [mia-story-limit]       # rules scoped to this profile may also be defined inline

  dad:
    name: Dad
    visibility: private
    return: { after-inactivity: 30m }      # cannot be disabled for a private profile
    allow-switch-back-on-device: true
    screens: [music, jazz]
    source-accounts: { spotify: family }
    session-protection: true
    history: false
    statistics: false
```

A profile definition in a pack may contain everything except `switch`, `source-accounts` and references to
secrets; those are set on the device.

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
- A placement has either an `item`, a `collection`, a `series`, a `screen` (jump) or a bare `action`. The default
  action for an item comes from the behaviour `core.on-enter`.
- `gestures` binds `press`, `long-press`, `double-press`, `turn`, `turn-press` to actions (C-02).
- A gesture takes one action or an ordered list of steps (F-ACT-15, ADR 0009). The step `tile.default` runs what
  the tile would do without the binding, so the tile keeps its item, artwork and badges:

```yaml
      lullabies-quiet:
        order: 40
        collection: lullabies
        gestures:
          press:
            - { do: output.set-volume, with: { percent: 20 } }
            - { do: tile.default }
      party:
        order: 50
        icon: { emoji: "🎉" }
        gestures:
          press:
            - { do: output.set-volume, with: { percent: 45 } }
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
    mode: next                         # resume | next | unlock; also settable through behaviours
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
        feedback: { badge: limit, say: core.limit.stories-reached }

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
      - do: output.set-volume
        with: { percent: 20 }
      - do: mode.start
        with: { mode: evening, until: "07:00" }
    catch-up: 30m

  sleep-timer:
    scope: { station: mia }
    when: { inactivity: 20m, while: { mode: evening } }
    then:
      - do: playback.fade-out
        with: { over: 60s }

modes:
  evening:
    name: { message: modes.evening }
    screens: [lullabies-screen]
    behaviours: { core.next: collection }
    rules: []

scenes:
  good-night:
    steps:
      - { do: http.call, with: { request: dim-lights } }
      - { do: play.collection, with: { collection: lullabies } }
      - { do: timer.stop-playback, with: { after: 20m } }
```

A rule's effect is either `do:` (a one-off action) or `restrict:` (a standing restriction), which is how F-RULE-7
is expressed in data.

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
- An update replaces the pack's layer. Local changes are overrides in `managed` and stay; the difference of the
  effective configuration is shown first, including overrides that no longer match.
- Sharing by URL is a download of the archive with a checksum; the community catalogue is [arch].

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
      "if": { "properties": { "visibility": { "const": "private" } }, "required": ["visibility"] },
      "then": { "required": ["return"] },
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

Validation beyond the schema (references between entities, plugin schemas, capability requirements, rule
consistency such as "no alarm on `no-alarm` content") is done on the merged configuration and reported with the
layer, document and position of the offending value.

## 9. Migration from the PoC (C-16)

A script maps the PoC's `config.yaml` to this schema: genres become screens, artists and `items` become
placements and nested screens, `continue` becomes `core.next` at the matching rung, the artist settings become
`core.on-enter` and related behaviours, `track_icons` and episode labels become item overrides, `daily_limit`
becomes a rule from the daily-count template, `file:` and `stream:` entries become items of the local-files and
radio sources. It is used on the reference household during 0.x and is not part of the 1.0 product.

## 10. Schema 1 as built

The sections above are the draft of the whole schema. What the program reads so far is the walking skeleton's
part, in `jukelet-core::config` (the model, its validation, and the merge of layers in `config::layers`) and
`jukelet-host::config` (YAML and files in front of them):

| Section | Read so far |
|---|---|
| `schema` | Must be 1 |
| `sources`, `outputs` | `plugin` and free-form `settings` per instance |
| `stations` | Exactly one station, with `surfaces` (`plugin` and `settings` each; every device the plugin reports is used), `output` (`<output>/<device>`), `default-profile`, `brightness` (0 to 100 per cent) and `dim: { after-inactivity, to }` (a time as `90s`, `2m` or `1h`, and a brightness no higher than the station's). Without the last two a surface is left as bright as it is. The surface plugin `streamdeck` takes no settings and can be a surface once; `match:` of the draft is not built |
| `profiles` | `name` and `home` |
| `screens` | `name`, `placements` with `order`, `label`, `icon: { emoji: … }` and at most one of `item`, `screen` (the key of a screen a press opens) and `action` (`nav.back` or `nav.home`, without `with`), and `layout` with `mode` (`automatic`, the default, or `fixed`) and the `variants` of a fixed layout. Not read: the layout's `sort` and `new-placement`, and the screen's `template` |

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
  dark. `nav.back` and `nav.home` are placements like any other there. These choices wait for the owner's
  confirmation (`plan-0.1.md`, section 1, D9).
- Refused, each with the line of the variant or the position: a variant with a name that is not a grid, a
  placement the screen does not have, a row or a column that is 0 or outside the grid, a key given to two
  placements (shown at the one whose key sorts later, naming the other), and a position that is not a list of two
  numbers.
- The device in `<output>/<device>` is the identifier the output plugin reports, and it must have the form of a
  configuration key. The draft's `outputs.<key>.devices` with `match`, which gives a device a key of the
  household's choosing, and `match` on surfaces are not read yet.

### Layers as built

Since milestone 0.1 (2026-11-30) a configuration is read as the layers `defaults`, `files` and `managed`
(ADR 0005); `packs/<namespace>` and `subscription` are not built.

- `defaults` is one document inside the program (`crates/jukelet-host/src/config/defaults.yaml`); it says its schema and
  nothing else yet.
- `files` is what `jukeletd run <configuration>` names: one file, or a folder, of which every file ending in `.yaml` or
  `.yml` is a document, also in the folders inside it (the owner's choice, 2026-11-30). Names that start with a dot are
  passed over, files and folders alike, and so is a link to a folder. A folder without a document is an error. A copy of
  a document left in a folder below is therefore read too, and is refused as an entity in two documents.
- `managed` is one file: `managed.yaml` in the folder that `jukeletd run --state <folder>` names (ADR 0028),
  or the file that `--managed <file>` names. It need not exist. The node writes it when the configuration is changed
  through the API (`config.change`): the edits are made in the document, the layers with it are validated as a whole,
  the node applies the result, and only then is the document written, whole and in one step. Without a place for it the
  node refuses such changes. The document is YAML with maps in block style and every other value as JSON; it starts with
  a comment that says what it is. A person may edit it, and what they write is kept by the next change, apart from
  comments.
- Every document says `schema: 1`, also one that only overrides. A document that is empty or is not a map is refused.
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
- A managed file that lies among the documents of the `files` layer is refused, because it would be read as both layers.
    A folder below the configuration folder that the program is not allowed to read is passed over, as a volume's own
  `lost+found` is (the owner's choice, 2026-11-30); `jukeletd run` names it when it starts and `jukelet config check`,
  `show` and `diff` when they read, because a document in it is not part of the configuration. Any other failure to read
  a folder is an error, and the configuration folder itself must be readable. A folder that turns unreadable while a
  node runs takes nothing out of the running configuration: the node reports it and keeps what it runs.
- While `jukeletd run` runs, it reads the documents of both layers again twice a second and applies a change within
  about a second of the last write, as a whole or not at all (S-25). An edit that does not validate is written to the
  program's log with the document, the line and the reason. One that validates and that the node cannot apply, because
  it names a plugin the program does not have or a device that cannot be opened, is written with the instance and the
  reason, without a line; it is not tried again until a file changes. In both cases the node runs on as it was. A
  document that is saved while it is half written is waited for: a change counts when two looks in a row read the same.
  Documents that appear or disappear are changes like any other, and are noticed later than an edit, within about ten
  seconds: the folder is walked at every twentieth look, because it may hold much besides documents.
- `jukeletd run` names the managed file when it starts and says when it is not there, so that a mistyped path does not
  pass for a household that changed nothing.
- The program `jukelet` reads the same documents without a node: `jukelet config check` validates them, `jukelet config
  show` prints the effective configuration (as JSON, which is a document of this schema; `--origins` gives the layer,
  document and line of each value), and `jukelet config diff` lists the overrides of the managed file. An override is
  one value: where maps merge, each value inside them is listed by itself, a list is one value, and a removal marker is
  listed as what it removes.
- A mistake of shape (an unknown key, a wrong type, a missing field) is found in the merged document, so its text now
  comes from `serde` and carries the keys that lead to it: `home.yaml:21:5: profiles.family.colour: unknown field …`.
  The path is found with `serde_path_to_error` 0.1.20 (MIT OR Apache-2.0, checked on 2026-11-30), which the build
  already had through `axum`. Such a mistake is still reported one at a time and hides the contradictions; mistakes of
  single documents (schema, a marker, an entity twice) are reported together with the contradictions. A marker refused
  inside a list is taken out of the list, so that it is not reported a second time as an unknown key.

## 11. Open points

1. Whether durations and times are strings (`20m`, `"20:00"`) or structured values; strings are friendlier to
   write and need a strict grammar.
2. The binary encoding of documents for the Embedded variant.
3. The exact anchor grammar for layout templates.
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
