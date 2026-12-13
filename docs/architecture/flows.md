# Jukelet – Reference flows

> Version 0.1 (draft, 2026-11-29). The ten flows required by `bootstrap-prompt.md` section 4.5. Participants are
> the containers and components of the [architecture overview](./). "Core" is the portable core; arrows from it are
> effects executed by the host, and arrows into it are commands or events.

## 1. Tile press → sound

Scenario S-01. Budget: visible feedback within 100 ms of the press.

```mermaid
sequenceDiagram
    participant D as Stream Deck plugin
    participant C as Core
    participant R as Renderer
    participant O as Output plugin
    participant S as Storage

    D->>C: surface.press(position, short)
    C->>C: gate: context = station, profile Mia
    C->>C: restrictions for (Mia, play, item)? none
    C->>C: resolve behaviour and playback plan
    C-->>R: tile with "starting" overlay
    R-->>D: image (feedback, under 100 ms)
    C->>O: play(plan)
    C->>S: session Starting (durable)
    O-->>C: state: transitioning
    O-->>C: state: audible, position 0
    C->>C: session Playing, start counting, limit grace timer
    C-->>R: tile without overlay, now-playing widget
    R-->>D: images
    Note over C: no "audible" before the timeout → session Ended, feedback tile
```

- A second press on a tile whose play command is still starting is dropped.
- If the gate finds a restriction, the flow ends at step 3 with the restriction's feedback tile and optional
  spoken message.

## 2. Continue series

Scenario S-01.

```mermaid
sequenceDiagram
    participant D as Surface
    participant C as Core
    participant S as Storage
    participant O as Output plugin

    D->>C: surface.press("Fireman Sam")
    C->>C: action = play.continue-series(series)
    C->>S: read progress for (Mia, entries of series)
    S-->>C: 11 finished, entry 12 at 0:00
    C->>C: mode "next" → entry 12 from start
    C->>C: gate: unlock restriction? daily limit?
    C->>O: play(plan for entry 12, queue per behaviour "next")
    O-->>C: audible
    loop while playing
        O-->>C: position
        C->>S: progress (batched, at most every 30 s)
    end
    O-->>C: item ended
    C->>C: finished by rule (90 %) → mark finished
    C->>S: progress finished (durable)
    C-->>D: series tile badge "12/70"
```

## 3. "What's this song" – announcement and return

Scenarios S-03 and S-29.

```mermaid
sequenceDiagram
    participant D as Surface
    participant C as Core
    participant SP as Speech provider
    participant O as Output plugin

    D->>C: surface.press("what's this song")
    C->>C: now-playing service → artist, title (or none)
    C->>C: template core.now-playing.say → text in Mia's language
    C->>SP: synthesise(text, voice) unless cached
    SP-->>C: audio reference
    C->>C: pick strategy: output capabilities ∩ content policy
    alt native overlay or duck allowed
        C->>O: announce(audio, overlay)
        O-->>C: done
    else pause and resume
        C->>C: session Interrupted, record item, position, volume
        C->>O: pause
        C->>O: play clip
        O-->>C: clip ended
        C->>O: restore (item or stream, position, volume)
        O-->>C: audible
    end
    C->>C: session Playing, nothing recorded in history or limits
```

Without metadata the template for "the station does not say" is used. Without any allowed strategy the surface
shows "cannot speak now".

## 4. Exploration: category → artist → album

Scenarios S-06 and S-20.

```mermaid
sequenceDiagram
    participant D as Surface
    participant C as Core
    participant T as Tree provider
    participant SRC as Source plugin
    participant K as Cache

    D->>C: press "Radio"
    C->>C: restriction: exploration allowed for profile, branch?
    C->>K: nodes of root
    K-->>C: cached (or miss)
    C-->>D: screen from cache, labels first
    C->>T: children(root, page 1)
    T-->>C: nodes
    C->>K: store
    C-->>D: refreshed tiles
    D->>C: press "Jazz"
    C->>T: children(jazz)
    T-->>C: listing with source query
    C->>SRC: run query (rate-limited, low priority)
    SRC-->>C: entries page 1
    C-->>D: tiles with labels
    C->>SRC: artwork for visible tiles
    SRC-->>C: images
    C-->>D: tiles with artwork
    D->>C: press an artist
    C->>C: behaviour core.on-enter for artist on a dynamic screen
    C->>SRC: children(artist)
    SRC-->>C: albums
    C-->>D: album screen
    D->>C: back
    C-->>D: previous screen from navigation cache, no request
```

## 5. Switching to a private profile from MCP

Scenario S-08.

```mermaid
sequenceDiagram
    participant A as Agent
    participant M as MCP adapter
    participant C as Core
    participant D as Living room station
    participant X as MQTT / Home Assistant plugin

    A->>M: tool station.set-profile(living-room, dad)
    M->>C: command with context = token of user Dad
    C->>C: permission: activate private profile "dad"? own profile → yes
    C->>C: station.profile = dad, return timer 30 min
    C-->>D: Dad's screens
    C-->>X: active profile = "private"
    C-->>M: ok
    M-->>A: done
    Note over C,D: profile switcher on the device still lists only public profiles
    Note over C: 30 min without input → station returns to Family (S-17)
```

If the token belonged to another user without the permission, the command is refused; if it targeted another
user's private profile, the result is "confirmation pending" (ADR 0023).

## 6. "Add the Beatles" via MCP

Scenario S-05.

```mermaid
sequenceDiagram
    participant A as Agent
    participant M as MCP adapter
    participant C as Core
    participant SRC as Source plugin
    participant D as Surfaces

    A->>M: catalogue.search("Beatles", type artist)
    M->>C: query
    C->>SRC: search
    SRC-->>C: 2 candidates
    C-->>A: candidates with identifiers
    A->>A: asks its user which one
    A->>M: config.propose-change(add placement: item, screen "music")
    M->>C: command
    C->>C: placement rule of screen → position; icon from source
    C->>C: merge + validate effective configuration
    C-->>A: change set id, position, preview image, warnings
    A->>A: shows the preview, its user agrees
    A->>M: config.apply-change(id)
    M->>C: command
    C->>C: apply atomically, record change set with author
    C-->>D: affected screens redrawn
    C-->>A: applied
    opt later
        A->>M: config.undo(id)
        M->>C: inverse change set
        C-->>D: redrawn
    end
```

## 7. Configuration change without a restart

Scenario S-25.

```mermaid
sequenceDiagram
    participant F as File watcher
    participant C as Core
    participant S as Storage
    participant P as Plugins
    participant D as Surfaces

    F->>C: layer "files" changed (new document content)
    C->>C: parse, migrate schema version if needed
    C->>C: merge all layers → candidate
    C->>C: validate: schema, references, plugin schemas, capabilities
    alt invalid
        C-->>F: rejected: file, line, reason
        Note over C: running configuration unchanged
    else valid
        C->>C: difference to running configuration
        C->>S: record change (origin "file")
        C->>C: swap configuration in one step
        C->>P: reconfigure affected plugins only
        C-->>D: redraw affected screens
    end
```

Changes from the panel, MCP, API and CLI are edits of the household's documents (ADR 0044): they enter at "merge" with
the documents as edited, and are written into the documents, as one step of the configuration's history, only once the
node has applied them.

## 8. Quiet-hours rule

Scenario S-15.

```mermaid
sequenceDiagram
    participant T as Time service
    participant C as Core
    participant O as Output (Mia's room)
    participant D as Mia's surface
    participant W as WebUI (Dad)

    T->>C: 20:00 (trusted)
    C->>C: rule quiet-hours (scope: output): restriction volume.max = 25 now active
    C->>C: current volume 60 > 25 → enforce
    C->>O: set volume 25
    C-->>D: volume tile shows "max"
    D->>C: press "louder"
    C->>C: gate: strictest of profile max 35 and output max 25 → refuse
    C-->>D: "max" feedback
    W->>C: set volume 40
    C->>C: gate: output restriction applies to users too
    C-->>W: restriction error: rule quiet-hours, override possible
    W->>C: override(quiet-hours, until 21:00) + set volume 40
    C->>C: permission ok → record override in audit trail
    C->>O: set volume 40
    T->>C: 21:00
    C->>C: override ended → enforce 25 again
    C->>O: set volume 25
```

## 9. Taking over a shared speaker and returning

Scenario S-14.

```mermaid
sequenceDiagram
    participant R as Card reader (living room)
    participant C as Core
    participant O as Output (living room)
    participant S as Storage
    participant W as WebUI (Dad)

    Note over C,O: session A: owner Dad (private), playing an album
    R->>C: card "it's me: Mia"
    C->>C: Mia selectable on this station → station.profile = Mia
    R->>C: (Mia presses a story on the station's deck)
    C->>C: gate: Mia's restrictions; session A protected? no
    C->>C: suspend A: item, position, queue, volume
    C->>S: A suspended, progress of A's item (durable)
    C->>O: play(story plan)
    O-->>C: audible
    C->>C: session B: owner Mia, limit counter after grace period
    W->>C: playback.resume-mine(living room)
    C->>C: origin Dad → suspended session A found
    C->>C: suspend B (Mia's story position stored)
    C->>O: play(A: item, position, queue), restore volume
    O-->>C: audible
    C-->>W: now playing: A
```

Variant with protection on Dad's profile: the gate refuses Mia's play command with the "protected" feedback; her
pause and "quieter" pass.

## 10. Working offline

Scenarios S-16 and S-27.

```mermaid
sequenceDiagram
    participant N as Connectivity service
    participant C as Core
    participant D as Surfaces
    participant O as Output (LAN)
    participant S as Storage
    participant T as Time service

    N->>C: internet unreachable
    C->>C: recompute playback plans: service items → no plan (offline)
    C-->>D: offline badge on those tiles
    D->>C: press a Spotify tile
    C-->>D: offline feedback at once (no hourglass)
    D->>C: press a lullaby (local file)
    C->>O: play(file via node's file server)
    O-->>C: audible
    Note over C,S: power cut, restart, still no network
    S-->>C: state: counters, household date, last known time
    T->>C: time uncertain (system clock or last known, whichever is later)
    C->>C: household date unchanged → story limit keeps its count
    D->>C: press a story (limit reached)
    C-->>D: limit feedback
    N->>C: internet back
    T->>C: time trusted, date = next day
    C->>C: daily window rolls over once
    C-->>D: badges cleared, tiles recovered
```
