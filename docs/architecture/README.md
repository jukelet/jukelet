# Jukelet – Architecture overview

> Version 0.1 (draft, 2026-11-29). Decisions are in `../adr/`; this document shows how they fit together, in three
> C4 levels. Flows are in [`flows.md`](flows.md).

Related documents: [`threat-model.md`](threat-model.md), [`performance-budgets.md`](performance-budgets.md),
[`test-strategy.md`](test-strategy.md), [`../plugin-api.md`](../plugin-api.md),
[`../config-schema.md`](../config-schema.md).

## Level 1 – System context

```mermaid
flowchart TB
    listener["Listener<br/>(profile on a station)"]
    user["User<br/>(administrator, member, maker)"]
    agent["AI agent"]
    author["Plugin or pack author"]

    subgraph home["Home network"]
        jukelet["Jukelet node<br/>(Raspberry Pi, PC, later ESP32)"]
        surfaces["Control surfaces<br/>Stream Deck, card reader, buttons"]
        outputs["Outputs<br/>network speakers, local audio"]
        ha["Home Assistant / MQTT broker"]
        browser["Browser<br/>panel, remote, virtual surface"]
    end

    services["Content services<br/>Spotify, radio directory, RSS feeds"]
    static["Static project pages<br/>docs, schemas, sign-in relay"]

    listener -->|presses, taps cards| surfaces
    surfaces <-->|input, tile images| jukelet
    jukelet -->|play, pause, volume, announce| outputs
    outputs -->|state, position| jukelet
    user --> browser
    browser <-->|application API| jukelet
    agent <-->|MCP| jukelet
    jukelet <-->|entities, events, actions| ha
    jukelet -->|catalogue, playback control| services
    outputs -->|stream audio| services
    author -->|plugins, packs| jukelet
    browser -.->|sign-in redirect only| static
```

- Audio does not usually pass through the node: a network speaker fetches the stream itself. The node serves
  audio only for local files, proxied streams and speech (ADR 0015).
- Nothing operated by the project receives user data. The static pages are documentation, published schemas and
  a page that forwards a sign-in code to the node (Q-03).

## Level 2 – Containers

```mermaid
flowchart TB
    subgraph node["Jukelet node (one process: jukeletd)"]
        api["API server<br/>HTTP + WebSocket"]
        mcp["MCP adapter<br/>Streamable HTTP"]
        core["Portable core<br/>domain + application, no I/O"]
        sup["Plugin supervisor"]
        linked["Linked plugins<br/>(first-party)"]
        sandbox["Sandboxed plugins<br/>(WebAssembly components)"]
        svc["Host services<br/>file server, stream proxy, image service,<br/>speech cache, HTTP client, discovery, scheduler"]
        render["Tile renderer"]
        store["Storage<br/>state DB, cache, config documents, secrets"]
    end

    webui["WebUI<br/>static TypeScript app"]
    cli["jukelet CLI"]
    bridge["jukelet-mcp<br/>stdio bridge"]
    ext["External programs<br/>speech engine, vendor player"]
    dev["Devices and services"]

    webui <--> api
    cli --> api
    bridge --> mcp
    mcp --> core
    api <--> core
    core <-->|effects and results| sup
    core -->|effects| svc
    core -->|tile descriptions| render
    core <-->|effects| store
    sup --- linked
    sup --- sandbox
    linked <--> dev
    sandbox <-->|through host interfaces| svc
    svc <--> dev
    sup -.-> ext
```

| Container | Technology | Responsibility |
|---|---|---|
| `jukeletd` | Rust, Tokio | The node. Hosts everything below in one process |
| Portable core | Rust, `no_std` | All decisions: commands, rules, sessions, navigation, cascade, resolution (ADR 0003) |
| API server | HTTP, WebSocket | The one application API; serves the WebUI's static files (ADR 0007) |
| MCP adapter | MCP 2026-07-28 | Maps tools and resources to commands and queries |
| Plugin supervisor | Wasmtime for sandboxed plugins | Loads, limits, restarts plugins; routes calls and events (ADR 0004) |
| Host services | Rust | Everything with I/O that is not device-specific |
| Tile renderer | Rust, portable | Tile description → pixels, cached by hash (ADR 0022) |
| Storage | SQLite, files | Behind the storage port (ADR 0006); configuration layers (ADR 0005) |
| WebUI | TypeScript, Svelte | Panel, remote, virtual surfaces; no logic that the API does not have |
| CLI, MCP bridge | Rust | Thin API clients |

On the Embedded variant the same portable core and renderer are hosted by the firmware with linked plugins, a
flash store and a reduced API server.

## Level 3 – Components of the core

```mermaid
flowchart LR
    subgraph inputs["Inputs"]
        cmd["Commands<br/>(API, surfaces, rules)"]
        ev["Events<br/>(plugins, timers, time)"]
    end

    subgraph core["Portable core"]
        gate["Command gate<br/>context, permissions, restrictions"]
        nav["Navigation and screens<br/>layout, content providers"]
        play["Playback<br/>resolution, sessions, queue, progress"]
        rules["Rule engine<br/>triggers, counters, timers, modes"]
        prof["Profiles and stations"]
        beh["Behaviour cascade"]
        cfg["Configuration<br/>layers, validation, change sets"]
        ann["Announcements and speech"]
        tiles["Tile composer<br/>badges, widgets, live state"]
        rec["Recorder<br/>history, statistics, audit, rule log"]
        bus(("Event bus"))
    end

    out["Effects<br/>to outputs, surfaces, plugins,<br/>storage, services"]

    cmd --> gate
    gate --> nav & play & prof & cfg & ann
    ev --> bus
    nav & play & prof & cfg & ann & rules --> bus
    bus --> rules & tiles & rec & play
    rules -->|actions as commands| gate
    rules -->|restrictions| gate
    beh --- nav & play & tiles
    nav --> tiles
    tiles --> out
    play --> out
    ann --> out
    cfg --> out
    rec --> out
```

| Component | Responsibility | Key decisions |
|---|---|---|
| Command gate | Builds the command context (origin, station, acting profile, permissions), asks the rule engine for applicable restrictions, refuses with feedback or passes on | ADR 0007, 0009, 0013 |
| Navigation and screens | Navigation stacks per station, screen resolution against surface geometry, dynamic content from providers, caching | ADR 0011, 0016 |
| Playback | Playback resolution, session state machines, takeover, queue and "what plays next", progress sampling | ADR 0012, 0014, 0015 |
| Rule engine | Evaluates triggers and conditions, fires actions as commands, computes restrictions, keeps counters, timers and active modes | ADR 0009, 0018 |
| Profiles and stations | Active profile and mode per station, switching, PIN and card checks, automatic return | ADR 0013 |
| Behaviour cascade | Resolves behaviours for an item in a context and reports the source rung | ADR 0010 |
| Configuration | Merges layers, validates, applies atomically, records change sets, emits differences | ADR 0005 |
| Announcements and speech | Chooses a strategy, drives the interruption and the restore, manages the utterance cache | ADR 0021 |
| Tile composer | Turns placements, items, behaviours and live state into tile descriptions; decides which tiles changed | ADR 0022 |
| Recorder | Subscribes to the bus; writes history, statistics rollups, the audit trail and the rule log | ADR 0017 |
| Event bus | The single stream of domain events inside the core; every surface, the API subscriptions and the recorder read from it (A-2) | ADR 0003 |

### Ports

The core talks to the outside only through ports, all expressed as effects with results (ADR 0003):

- **Extension points** implemented by plugins: source, tree provider, output, control surface, action, widget,
  service provider (speech, time, notifications), behaviour definitions, rule triggers, predicates and effects,
  icon source, MCP tools, panel contributions (`../plugin-api.md`).
- **Host ports**: storage, clock and timers, HTTP client, file server, stream proxy, image service, discovery,
  secrets, logging and metrics.

### Cross-cutting rules

- The core branches on capabilities only, never on a device or service type (invariant 11).
- Every command passes the gate; rules and plugins have no side door.
- Every refusal carries the feedback to show and the rule to name (F-RULE-5).
- Every external call goes through the host's HTTP client with rate limits, retries and caching (A-6).
- Observability (NF-OBS-1): structured logs, metrics and traces are emitted by the host around every effect, with
  the command's correlation identifier; the panel's diagnostics page reads them through queries.
