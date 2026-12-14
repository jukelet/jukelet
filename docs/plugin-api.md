# Jukelet – Plugin API specification (draft)

> Version 0.1 (draft, 2026-11-29). Package `jukelet:plugin@0.1.0`. Decisions: ADR 0004 (plugin model), ADR 0015
> (playback resolution), ADR 0016 (tree providers), ADR 0021 (announcements), ADR 0022 (tiles). The interfaces
> below are a design draft in WIT; they have not been compiled. Names and shapes will change until the freeze
> before 1.0.

## 1. Concepts

- A **plugin** is a package: a manifest, a WebAssembly component (or a linked Rust crate implementing the same
  traits), translations and assets.
- A plugin **exports** the extension points it provides and **imports** the host services it uses. Imports exist
  only if the manifest's permissions were granted.
- A plugin is configured through **instances**: the administrator may create several instances of a source or
  output plugin (two Spotify accounts, three speakers found by one Sonos plugin are reported by one instance).
- Calls into a plugin have a deadline: 5 s for every call of a linked plugin so far (ADR 0042). Long work is reported
  through events to the host sink. The core never waits for a plugin (ADR 0003).
- Errors are values of one shared type, so the core can turn them into feedback.

## 2. Extension points and services at a glance

| Extension point (exported by plugins) | Interface | Requirement |
|---|---|---|
| Content source | `source` | F-SRC-1 to F-SRC-5 |
| Category tree provider | `tree-provider` | F-EXP-3 |
| Audio output | `output` | F-OUT-0 |
| Control surface | `surface` | F-CS-2 |
| Action | `action` | F-ACT-1 to F-ACT-10 |
| Widget | `widget` | F-ACT-6 |
| Icon source | `icon-source` | F-TILE-1 |
| Service provider: speech | `speech-provider` | F-ACT-11 |
| Service provider: time | `time-source` | NF-OFF-4 |
| Service provider: notifications | `notifier` | A-7 |
| Rule triggers, predicates, effects | `rule-extension` | F-RULE-0 |
| Behaviour definitions | declared in the manifest | F-BEH-4 |
| MCP tools | `mcp-tools` | F-PLG-1 |
| Panel pages, sections, statistics views | declared in the manifest, data through `panel-data` | F-PLG-1 |

| Host service (imported by plugins) | Interface | Permission |
|---|---|---|
| Events to the core | `host-events` | always |
| Logging and metrics | `host-log` | always |
| Own configuration and key-value storage | `host-store` | always |
| Own secrets | `host-secrets` | `secrets` |
| HTTP client (rate-limited, cached) | `host-http` | `network: [hosts]` |
| Sockets on the LAN | `host-sockets` | `lan` |
| Discovery (mDNS, SSDP) | `host-discovery` | `lan-discovery` |
| HID devices | `host-hid` | `hid: [vendor, product]` |
| Serial ports | `host-serial` | `serial` |
| Files in named directories | `host-files` | `files: [names]` |
| Scheduler | `host-jobs` | `jobs` |
| File server and stream proxy | `host-media` | `media-serving` |
| Time | `svc-time` | always |
| Now playing | `svc-now-playing` | `playback-state` |
| Speech and announcements | `svc-speech`, `svc-announce` | `announce` |
| Progress and limits (read) | `svc-progress`, `svc-limits` | `listener-state: [profiles]` |
| History (read) | `svc-history` | `history: [profiles]` |
| Notifications | `svc-notify` | `notify` |
| Templates and translations | `svc-text` | always |
| Commands to the core | `svc-commands` | `commands: [names]` |

## 3. Shared types

```wit
package jukelet:plugin@0.1.0;

interface types {
    /// Stable Jukelet item identifier (ADR 0020).
    type item-id = string;
    /// Identifier at the provider, opaque to the core.
    type external-id = string;
    type instance-id = string;
    type account-id = string;
    type message-key = string;

    enum item-kind {
        artist, album, track, playlist, podcast, episode, audiobook, chapter,
        station, file, folder, collection, series,
    }

    record image-ref {
        /// A URL, a blob hash from the host cache, or a plugin-local asset name.
        uri: string,
        width: option<u32>,
        height: option<u32>,
    }

    /// Flags a source attaches to content (ADR 0015).
    flags content-policy {
        no-overlap,
        no-alarm,
        metadata-required,
        no-transform,
    }

    record item {
        external: external-id,
        kind: item-kind,
        title: string,
        subtitle: option<string>,
        sort-title: option<string>,
        language: option<string>,
        duration-ms: option<u64>,
        artwork: list<image-ref>,
        explicit: option<bool>,
        playable: bool,
        unplayable-reason: option<message-key>,
        has-children: bool,
        track-number: option<u32>,
        disc-number: option<u32>,
        release-date: option<string>,
        policy: content-policy,
        cache-ttl-s: option<u32>,
    }

    record page {
        cursor: option<string>,
        limit: u32,
    }

    record item-page {
        items: list<item>,
        next: option<string>,
        total: option<u32>,
    }

    /// One way a source can hand an item to an output (ADR 0015).
    variant playable-form {
        service-uri(service-uri),
        http-stream(http-stream),
        local-file(local-file),
    }

    record service-uri {
        service: string,
        uri: string,
        account: option<account-id>,
    }

    record http-stream {
        url: string,
        container: option<string>,
        codec: option<string>,
        bitrate: option<u32>,
        live: bool,
        seekable: bool,
        has-inline-metadata: bool,
    }

    record local-file {
        path: string,
        container: option<string>,
        codec: option<string>,
    }

    variant error {
        /// Shown as "offline"; retried when connectivity returns.
        unreachable(string),
        /// Shown as "authorisation needed" (F-SRC-9).
        authorisation-needed,
        /// The service asks to wait this many seconds (as with HTTP 429 or a spent quota), and the host holds the
        /// source back for that long. Not for a ceiling of the plugin's own, which answers `timeout` and asks when
        /// its count has room (D172, D176 of `plan-0.4.md`).
        rate-limited(u32),
        not-found,
        not-supported,
        not-playable(message-key),
        invalid-configuration(string),
        device-gone,
        timeout,
        other(string),
    }
}
```

## 4. Sources

```wit
interface source {
    use types.{item, item-page, page, external-id, playable-form, account-id, error, item-kind};

    flags source-capabilities {
        browse, search, prefix-search, library, favourites-write,
        change-notifications, per-account-availability, offline,
    }

    record account-state {
        account: account-id,
        label: string,
        authorised: bool,
        expires-at: option<u64>,
        /// Why the source cannot say when the sign-in runs out, though it does; without `expires-at` only.
        expires-unknown: option<string>,
        can-play: bool,
    }

    /// A sign-in that was begun: the address to open, and what to bring back from there.
    record auth-begun {
        open: string,
        bring-back: bring-back,
    }

    enum bring-back {
        redirected-address,
    }

    record signed-in {
        who: option<string>,
    }

    variant auth-error {
        not-begun,
        not-the-answer(string),
        refused(string),
        failed(error),
    }

    capabilities: func() -> source-capabilities;
    accounts: func() -> result<list<account-state>, error>;
    /// The address the service sends a browser back to after a sign-in, as the household registers it.
    redirect-address: func() -> result<option<string>, error>;
    /// `state` is the host's: the answer carries it, and the source takes an answer only with it.
    begin-auth: func(account: account-id, state: string) -> result<auth-begun, error>;
    continue-auth: func(account: account-id, input: string) -> result<signed-in, auth-error>;
    /// Signs the account out on the node; the service is not asked.
    end-auth: func(account: account-id) -> result<_, error>;

    get: func(id: external-id, account: option<account-id>) -> result<item, error>;
    children: func(id: external-id, account: option<account-id>, page: page) -> result<item-page, error>;
    library-roots: func(account: account-id) -> result<list<item>, error>;
    search: func(query: string, kinds: list<item-kind>, page: page, account: option<account-id>)
        -> result<item-page, error>;

    /// Forms in the source's order of preference.
    forms: func(id: external-id, account: option<account-id>) -> result<list<playable-form>, error>;

    /// Current metadata of a live stream, if the source knows it out of band.
    live-metadata: func(id: external-id) -> result<option<item>, error>;

    set-favourite: func(id: external-id, favourite: bool, account: option<account-id>) -> result<_, error>;

    /// Ask for changes since a token: new children, renumbered identifiers, removed items.
    record change {
        id: external-id,
        replaced-by: option<external-id>,
        removed: bool,
        new-children: bool,
    }
    changes-since: func(token: option<string>) -> result<tuple<list<change>, string>, error>;
}
```

## 5. Tree providers

The shape of ADR 0032, as contract 0.6 builds it (section 14): a node has child nodes and entries, each paged on its
own. A source offers a tree by being built for the world `tree-source-plugin` (section 11); a linked source hands it
over with `Source::tree()`, which gives none by default (ADR 0027).

```wit
interface tree-provider {
    use types.{item-page, page, artwork, error};

    enum node-kind { category, listing }

    record node {
        key: string,
        name: string,
        icon: option<artwork>,
        kind: node-kind,
        explicit: option<bool>,
    }

    record node-page { nodes: list<node>, next: option<string> }

    roots: func() -> result<list<node>, error>;
    child-nodes: func(key: string, page: page) -> result<node-page, error>;
    /// Entries of a node, in the provider's order.
    entries: func(key: string, page: page) -> result<item-page, error>;
    /// Entries whose name has a word starting with the prefix; not-supported lets the core filter its cache.
    entries-by-prefix: func(key: string, prefix: string, page: page) -> result<item-page, error>;
}
```

A node's name is text in the household's language or in its source's until the message catalogue of ADR 0024
exists; the draft's `node-name` with a message key returns with it.

## 6. Outputs

```wit
interface output {
    use types.{playable-form, item, error};

    flags output-capabilities {
        queue, seek, volume, mute, grouping, position, position-events,
        audible-state, external-change-events, now-playing-metadata, gapless,
    }

    flags announce-strategies { native-overlay, duck, pause-resume, when-silent }

    /// What the output accepts, matched against playable forms (ADR 0015).
    record accepted-forms {
        services: list<accepted-service>,
        http-schemes: list<string>,
        http-live: bool,
        hls: bool,
        containers: list<string>,
        codecs: list<string>,
        local-files: bool,
    }

    record accepted-service {
        service: string,
        /// True when the account is linked on the device itself.
        account-on-device: bool,
    }

    record device {
        id: string,
        name: string,
        model: option<string>,
        capabilities: output-capabilities,
        accepts: accepted-forms,
        announce: announce-strategies,
        volume-max: u8,
        /// The coordinator of the device's group; none alone and for the coordinator (corrected with 0.16).
        coordinator: option<string>,
    }

    enum transport { stopped, starting, playing, paused, buffering, unknown }

    record state {
        transport: transport,
        audible: bool,
        position-ms: option<u64>,
        volume: option<u8>,
        muted: option<bool>,
        current: option<item>,
        /// The form the device reports, used to detect foreign playback.
        current-form: option<playable-form>,
        queue-index: option<u32>,
    }

    record play-request {
        forms: list<playable-form>,
        start-index: u32,
        position-ms: u64,
        metadata: list<item>,
        shuffle: bool,
    }

    record clip {
        form: playable-form,
        duration-ms: u32,
        volume: option<u8>,
        priority-high: bool,
    }

    devices: func() -> result<list<device>, error>;
    get-state: func(device: string) -> result<state, error>;
    play: func(device: string, request: play-request) -> result<_, error>;
    enqueue: func(device: string, forms: list<playable-form>, metadata: list<item>) -> result<_, error>;
    pause: func(device: string) -> result<_, error>;
    resume: func(device: string) -> result<_, error>;
    stop: func(device: string) -> result<_, error>;
    next: func(device: string) -> result<_, error>;
    previous: func(device: string) -> result<_, error>;
    seek: func(device: string, position-ms: u64) -> result<_, error>;
    set-volume: func(device: string, volume: u8) -> result<_, error>;
    set-mute: func(device: string, muted: bool) -> result<_, error>;
    /// Only called with a strategy the device declared.
    announce: func(device: string, clip: clip, strategy: announce-strategies) -> result<_, error>;
    join: func(device: string, coordinator: string) -> result<_, error>;
    leave: func(device: string) -> result<_, error>;
}
```

State changes, device arrival and removal, and group topology changes are reported through `host-events`; a change
of the groups is a `devices-changed` (section 14, 0.16).

## 7. Control surfaces

```wit
interface surface {
    use types.{error};

    record key-grid { rows: u8, columns: u8, image-width: u16, image-height: u16, has-display: bool }

    record dial { index: u8, has-press: bool }

    record strip { width: u16, height: u16, touch: bool }

    flags surface-capabilities {
        hot-plug, brightness, card-reader, card-removal, key-release,
        large-areas, sleep,
    }

    record device {
        id: string,
        name: string,
        model: option<string>,
        keys: option<key-grid>,
        dials: list<dial>,
        strip: option<strip>,
        capabilities: surface-capabilities,
    }

    /// Pixels come from the core's renderer in the format the device asked for.
    record image { width: u16, height: u16, rgb: list<u8> }

    devices: func() -> result<list<device>, error>;
    set-key-image: func(device: string, row: u8, column: u8, image: image) -> result<_, error>;
    set-strip-image: func(device: string, x: u16, image: image) -> result<_, error>;
    set-brightness: func(device: string, percent: u8) -> result<_, error>;
    clear: func(device: string) -> result<_, error>;
}
```

Raw input is reported through `host-events` as key down and up, dial turn, strip touch, card present and card
removed. The core derives short, long and double presses (F-ACT-7), so every surface behaves the same.

## 8. Actions, widgets, icons

```wit
interface action {
    use types.{error, message-key};

    record action-def {
        name: string,
        title: message-key,
        /// JSON Schema of the parameters, used by the panel, validation and MCP.
        parameters-schema: string,
        required-capabilities: list<string>,
    }

    record invocation-context {
        station: option<string>,
        profile: string,
        output: option<string>,
        language: string,
        /// Present when invoked by a rule.
        rule: option<string>,
    }

    variant outcome {
        done,
        /// Feedback tile and optional spoken message.
        feedback(message-key),
        /// Commands for the core to run on the plugin's behalf, through the command gate.
        commands(list<string>),
    }

    actions: func() -> list<action-def>;
    invoke: func(name: string, parameters: string, context: invocation-context) -> result<outcome, error>;
}

interface widget {
    use types.{error, message-key, image-ref};

    record widget-def { name: string, title: message-key, parameters-schema: string }

    /// A subset of the core's tile description (ADR 0022).
    record tile-content {
        icon: option<image-ref>,
        emoji: option<string>,
        lines: list<string>,
        badge: option<string>,
        progress: option<f32>,
        /// Ask to be called again after this many milliseconds; none means "only on events".
        refresh-ms: option<u32>,
    }

    widgets: func() -> list<widget-def>;
    render: func(name: string, parameters: string, profile: string, language: string)
        -> result<tile-content, error>;
}

interface icon-source {
    use types.{error};
    /// Returns encoded image bytes (PNG, JPEG or SVG) for an icon name in this source's namespace.
    resolve: func(name: string, size: u16) -> result<list<u8>, error>;
}
```

A "magic button" (F-ACT-10) is an action that reads services and returns a spoken template, for example
`weather.say` using `host-http`, `svc-text` and `svc-announce`.

## 9. Service providers and rule extensions

```wit
interface speech-provider {
    use types.{error};

    record voice { id: string, name: string, languages: list<string>, supports-language-tags: bool }

    record audio { mime: string, data: list<u8>, duration-ms: u32 }

    voices: func() -> result<list<voice>, error>;
    synthesise: func(text: string, voice: string, language: string) -> result<audio, error>;
}

interface time-source {
    use types.{error};
    /// Milliseconds since the Unix epoch, and whether this source considers itself synchronised.
    now: func() -> result<tuple<u64, bool>, error>;
}

interface notifier {
    use types.{error, message-key};
    notify: func(title: message-key, body: message-key, values: string, severity: string) -> result<_, error>;
}

interface rule-extension {
    use types.{error, message-key};

    record definition { name: string, title: message-key, parameters-schema: string }

    triggers: func() -> list<definition>;
    predicates: func() -> list<definition>;
    effects: func() -> list<definition>;

    /// Predicates must be pure functions of their inputs and the evaluation context (JSON).
    evaluate: func(predicate: string, parameters: string, context: string) -> result<bool, error>;
    apply: func(effect: string, parameters: string, context: string) -> result<_, error>;
}

interface mcp-tools {
    use types.{error, message-key};

    record tool { name: string, description: message-key, input-schema: string, destructive: bool }

    tools: func() -> list<tool>;
    /// The caller's permissions were already checked against the tool's declared command scopes.
    call: func(name: string, input: string, user: string) -> result<string, error>;
}

interface panel-data {
    use types.{error};
    /// Data for a declarative panel page or statistics view declared in the manifest.
    query: func(view: string, parameters: string, user: string) -> result<string, error>;
}
```

Triggers fire by the plugin emitting a `rule-trigger` event through `host-events`.

## 10. Host interfaces (selection)

```wit
interface host-events {
    use types.{item};

    variant event {
        device-added(string),
        device-removed(string),
        output-state(tuple<string, string>),        // device, state as JSON of output.state
        topology-changed,
        key-down(tuple<string, u8, u8>),
        key-up(tuple<string, u8, u8>),
        dial-turned(tuple<string, u8, s16>),
        dial-pressed(tuple<string, u8, bool>),
        strip-touched(tuple<string, u16, u16>),
        card-present(tuple<string, string>),        // reader, card uid
        card-removed(tuple<string, string>),
        source-changed(string),                     // instance; core then calls changes-since
        account-state-changed(string),
        widget-invalidated(string),
        rule-trigger(tuple<string, string>),        // trigger name, payload as JSON
    }

    emit: func(event: event);
}

interface host-http {
    use types.{error};

    record request {
        method: string,
        url: string,
        headers: list<tuple<string, string>>,
        body: option<list<u8>>,
        /// Seconds a successful GET may be served from the host cache.
        cache-s: option<u32>,
        /// Lower numbers are sent first; exploration uses a lower priority than playback.
        priority: u8,
        timeout-ms: u32,
    }

    record response { status: u16, headers: list<tuple<string, string>>, body: list<u8>, from-cache: bool }

    /// Rate limits, retries with back-off and the circuit breaker are applied by the host (A-6).
    send: func(request: request) -> result<response, error>;
    /// Declares the limits the plugin wants for a host name; the host may apply stricter ones.
    set-budget: func(host: string, requests-per-minute: u32, burst: u32);
}

interface host-hid {
    use types.{error};

    record device-info { path: string, vendor: u16, product: u16, serial: option<string> }

    resource connection {
        write: func(data: list<u8>) -> result<_, error>;
        send-feature-report: func(data: list<u8>) -> result<_, error>;
        get-feature-report: func(report-id: u8, length: u16) -> result<list<u8>, error>;
        /// Input reports arrive as events on the plugin's input callback.
        close: func();
    }

    enumerate: func() -> result<list<device-info>, error>;
    open: func(path: string) -> result<connection, error>;
}

interface host-store {
    use types.{error};
    configuration: func(instance: string) -> result<string, error>;
    get: func(key: string) -> result<option<list<u8>>, error>;
    set: func(key: string, value: list<u8>) -> result<_, error>;
    delete: func(key: string) -> result<_, error>;
}

interface host-secrets {
    use types.{error};
    get: func(name: string) -> result<option<string>, error>;
    set: func(name: string, value: string) -> result<_, error>;
}

interface host-media {
    use types.{error, playable-form};
    /// Returns an HTTP form for a local file, served by the node on the LAN.
    serve-file: func(path: string) -> result<playable-form, error>;
    /// Returns a plain-HTTP form for a stream that the output cannot fetch itself.
    proxy-stream: func(url: string) -> result<playable-form, error>;
}

interface svc-announce {
    use types.{error, message-key};
    /// Speaks a translated template on an output; the core picks the strategy (ADR 0021).
    say: func(output: string, template: message-key, values: string, profile: string) -> result<_, error>;
    play-clip: func(output: string, asset: string) -> result<_, error>;
}
```

The remaining host interfaces (`host-log`, `host-sockets`, `host-discovery`, `host-serial`, `host-files`,
`host-jobs`, `svc-time`, `svc-now-playing`, `svc-speech`, `svc-progress`, `svc-limits`, `svc-history`,
`svc-notify`, `svc-text`, `svc-commands`) follow the same pattern and are specified with the SDK in milestone 0.7.

## 11. Worlds

```wit
world source-plugin {
    import host-events;
    import host-log;
    import host-store;
    import host-secrets;
    import host-http;
    export source;
}

world tree-source-plugin {
    include source-plugin;
    export tree-provider;
}

world output-plugin {
    import host-events;
    import host-log;
    import host-store;
    import host-sockets;
    import host-discovery;
    import host-media;
    export output;
}

world surface-plugin {
    import host-events;
    import host-log;
    import host-store;
    import host-hid;
    export surface;
}

world action-plugin {
    import host-log;
    import host-store;
    import host-http;
    import svc-text;
    import svc-announce;
    export action;
    export widget;
}
```

A plugin may define its own world combining any exports; these five are the SDK's templates. A source that offers a
category tree is built for `tree-source-plugin` (ADR 0032).

## 12. Manifest

```yaml
# plugin.yaml
schema: 1
id: jellyfin                      # namespace for its behaviours, actions, messages
name: Jellyfin
version: 0.3.0
licence: Apache-2.0
authors: ["…"]
api: "^0.1"                       # compatible jukelet:plugin range
provides: [source, tree-provider]
instances: multiple               # single | multiple
requires-capabilities: []         # host capabilities (ADR 0008)
permissions:
  network: ["{instance.server-host}"]   # may refer to instance configuration
  secrets: true
  jobs: true
configuration-schema: schema/instance.json
behaviours:
  - key: jellyfin.prefer-original-audio
    schema: { type: boolean }
    default: false
    applies-to: [album, track]
translations: i18n/                # Fluent files per language
panel:
  settings: generated              # form from the configuration schema
external-programs: []
```

`configuration-schema` is the JSON Schema, draft 2020-12, of the `settings` of an instance, one for the plugin whatever
kind of instance names it. As built with milestone 0.6 (row D5 of [`plan-0.6.md`](plan-0.6.md)), no plugin is packaged
yet, and each linked plugin carries that file in its crate, `schema/<plugin>.json`, generated from the type it reads
its settings into, which refuses a setting it does not have (`jukelet_plugin_api::settings::read`); the program hands
the texts to the node, which types the settings of each instance that names one of them in its answer to
`config.schema`. A setting that grants access says `"writeOnly": true`. The WIT does not carry the schema, so the
contract's version is unchanged.

## 13. Compatibility, testing and tooling (F-PLG-2, F-PLG-6)

- **Versioning**: semver on the `jukelet:plugin` package. The host loads plugins built against the current and the
  previous major version. Deprecated functions stay for at least one minor release and are reported at
  installation.
- **Contract tests**: the SDK ships one suite per extension point. A source must, for example, return stable
  identifiers across calls, page without duplicates, report `authorisation-needed` instead of failing, and never
  block past the deadline. A plugin passes its suites against the SDK's host simulator before it can be listed.
- **Simulators**: the virtual surface, simulated output and simulated source of `architecture/test-strategy.md`
  are available to authors, so an output plugin can be exercised by a scripted source and the other way round.
- **Template and examples**: a project template per world; example plugins: a folder-of-files source, a
  null output, a "what time is it" action, a clock widget.
- **Linked plugins** implement Rust traits that a test keeps in step with the same WIT (ADR 0027) and run the
  same suites. The native program makes each instance on a thread of its own and calls it there (ADR 0042). The
  instance need not be `Send`; what the host hands it, its `HostEvents` and an integration's `HostApi`, is, so that
  it may be called from another thread than the one that made it. A call, or the making of an instance, that is not
  answered within 5 s fails the instance as a panic does: the node stops waiting, says so once, and makes the instance
  anew after a wait. Its thread is left to end by itself: what the call does still happens, and what it answers later
  is dropped. A host without threads, as the node in a web browser, makes its instances in place and waits as long as
  a call takes.

## 14. Contract 0.18 as built

The WIT in this document is a draft of the whole contract. The part that exists is
`crates/jukelet-plugin-api/wit/plugin.wit`, version 0.18.0: the interfaces `types`, `source`, `tree-provider`, `output`,
`surface`, `host-events`, `integration` and `host-api`, each cut down to what milestones 0.1 to 0.6 use so far. When
the draft first met `wasm-tools` 1.252.0 on 2026-11-29 it did not parse as one package: the worlds import host
interfaces (`host-log`, `host-store` and others) that section 10 shows only as a selection. The contract therefore
imports only the host interfaces it defines: `host-events`, and since 0.17 `host-api` for integrations.

What the contract changed with respect to the draft above, in 0.1 (the walking skeleton), in 0.2 (row C1 of
[`plan-0.1.md`](plan-0.1.md), 2026-12-01), in 0.3 (row C9, the same day) and in 0.4 (milestone 0.2: row C3 of
[`plan-0.2.md`](plan-0.2.md), the item's kind; and row D2, the start position of D25) and in 0.5 (row D4, the numbers
and dates that series order by, D61), in 0.6 (milestone 0.3: row E1a of [`plan-0.3.md`](plan-0.3.md), the tree provider
port of ADR 0032), in 0.7 (row D2 of the same plan: announcements and the content policy), in 0.8 (D99 of the same plan:
the containers an item is in) and in 0.9 (milestone 0.4: row B1 of [`plan-0.4.md`](plan-0.4.md), the accounts of a
source, D167), in 0.10 (row B2 of the same plan: the sign-in of an account, D87), in 0.11 (row C1 of the same plan: the
account of a call, D182 to D184; what a service's terms ask of an item, D90, D169 and D185), in 0.12 (row D4 of the same
plan: what someone else plays on an output, D196 and D197), in 0.13 (row C2 of the same plan: a search of a source's
catalogue and a favourite marked at an account, decided by the owner on 2026-12-07), in 0.14 (row D3 of the same plan:
the account of a play request, D210), in 0.15 (row D5 of the same plan: the services a device plays with an account
of its own, D208), in 0.16 (milestone 0.5: row P16 of [`plan-0.5.md`](plan-0.5.md), groups of an output's devices,
D270), in 0.17 (milestone 0.6: row A1 of [`plan-0.6.md`](plan-0.6.md), a world for integrations, D298 and D420 to
D423) and in 0.18 (milestone 0.4 again: row B6 of [`plan-0.4.md`](plan-0.4.md), the state of a sign-in and the
address a service sends a browser back to, D354, D356 to D358):

| Draft | Contract as built | Why |
|---|---|---|
| `output.transport`: stopped, starting, playing, paused, buffering, unknown | transitioning, playing, paused, stopped (0.1) | The states the core tells apart today; "starting" and "buffering" are one state to it |
| `output.play-request` with a list of forms, queue index, position, metadata | `play` (the core's request number) and one `form` (0.1); the item's `title` (0.2); `start-ms` (0.4) | The core resolves the plan and hands over one form (ADR 0015); the number ties the device's reports to the request; a device that shows what it plays, as a Sonos speaker does in its app, has the title the household gave the item. `start-ms` is where the listener left the item (F-PRG-1, D25), 0 for the beginning and for a live stream: a device that cannot start there starts at the beginning and moves there itself, and its first position event for the request says where it really began. The Sonos plugin moves a speaker with `Seek` once it plays, as a speaker refuses it while it opens a stream; the node's own output moves the decoder of a file, and reads a stream from its beginning, which its first position says; the simulated output begins where it is asked |
| Events described in prose | `host-events` with `devices-changed`, `key-down`, `key-up`, `transport-changed(device, play, state)` (0.1); `position-changed(device, play, position)`, `metadata-changed(device, play, now-playing)` and `volume-changed(device, percent)` (0.2) | The draft had no WIT for them. Position and metadata name the request, as the transport does, so that a report about an item that was replaced is not taken for its replacement; a volume belongs to the device, not to a request. A report names a request's number only for the request the device was handed: when someone else plays on the device, the request is reported `stopped` and nothing of what the other plays, because the core stops what it takes for a request it gave up (stated in 0.3 with row E2 of `plan-0.1.md`, which the output suite checks; the plugins already did so). In 0.3 a takeover therefore looks like the end of the item or a stop; F-RULE-1 ("taken over … is not counted"), S-14 and the `Suspended` state of the proposed ADR 0014 need to tell them apart, so the contract that builds them adds a report of a takeover. 0.12 adds it: `foreign-changed`, below |
| `output.get-state` with position, volume, metadata | Reported by the device as events; `volume(device)` asks for the volume once (0.2) | The core never waits for a plugin (ADR 0003); a host can ask for the volume when a device attaches and learns of every change from the device |
| `output.set-volume(device, volume)`, `volume-max` | `set-volume(device, percent)`, in per cent of the device's loudest, and `device.volume: bool` (0.2) | One scale for every device; the ceiling of F-RULE-3 is the core's, not the device's |
| `output.pause(device)` and `output.resume(device)` | The same (0.3); a device with nothing to pause or resume answers `not-playable`, and reports `paused` or `playing` for the request | The key of play and pause (F-ACT-3), which the PoC has; whether a device can pause at all is not declared, as every output so far can |
| `output.announce-strategies` as `flags`, `device.announce`, `clip { form, duration-ms, volume, priority-high }`, `announce(device, clip, strategy)` with any strategy | `announce-strategies` as a record of four booleans in ADR 0021's order, `device.announce` (0.7); `clip { play, form, title }`; `announce(device, clip, overlay)`, where `overlay` is `native-overlay` or `duck` (0.7) | A record of booleans says what the flags say, and the Rust form of ADR 0027 and its check know records; flags are taken up when a second set of them comes. The core plays a clip as a request with `play` for `pause-resume` and `when-silent`, because it records and restores the session itself, so the device is asked to announce only in the ways it plays the clip over what it plays by itself. The clip has a request number, as a play request has, so that its reports (`playing`, then `stopped`) name it and what played goes on under its own number; its title is for a device that shows what it plays. `stop` ends the clip too, so that a stop leaves the device silent. Its length, volume and priority are the core's: it queues requests per output by priority, and a clip is as loud as the device. A device that declares neither overlay answers `not-supported`, as the output suite checks, and the Rust trait answers so by default. The simulated output declares what a test asks and plays an overlay until the test ends it; the node's own output, the simulated output of the demo and the Sonos plugin declare `pause-resume` and `when-silent` |
| `output-capabilities` flags | `device.volume` only (0.2) | The one capability the core acts on in 0.1; queue, seek, grouping and the others come with the plugin that has them |
| `source.library-roots(account)` | `source.roots()` (0.1) | No accounts yet |
| `item` with kind, sort title, language, explicit, numbers, policy, cache time | `subtitle`, `duration-ms` and `artwork` added (0.2); `kind: option<item-kind>` (0.4); `number: option<item-number>`, the disc and the track, and `released: option<s64>`, in seconds since 1970 in UTC (0.5) | What a tile and the now-playing widget show (F-TILE-1, requirements section 2: "title, progress, cover art"). The kind is what behaviours are set by (ADR 0010, rungs 3 and 5), so that "entering an album shows its tracks" needs no setting on every album. Its words are the domain model's kinds of items that a source offers: `artist`, `album`, `track`, `playlist`, `podcast`, `episode`, `station`, `file` and `folder`; collections and series are Jukelet's own. A source that does not know leaves it out, as the radio source does for the categories of its directory; the local files source says `folder` and `file`, the radio source `station`, the podcasts source `podcast` and `episode`. The number and the moment of release are what a series orders its entries by (F-PRG-8, D61): the local files source reads the number from a file's tags, as the track and disc keys of symphonia's standard tags (tested with ID3's `TRCK` and `TPOS`; other formats untested), with 0 as unknown and a missing disc as the first, the podcasts source the moment from an episode's `pubDate`; the draft's `release-date` as text would need parsing to be ordered, and its two numbers belong together |
| `image-ref { uri, width, height }` | `artwork`: `url(string)` or `from-source`, and `source.artwork(id)` returning a `picture` (media type and bytes) (0.2) | A URL is fetched by the host with the limits of threat model 4.11 (D12); a picture embedded in a file has no address, so the source hands it over when asked |
| `http-stream` with container, codec, bitrate, live, seekable, inline metadata; `local-file` with container, codec | `encoding { container, codec }` on both, and `live` on `http-stream` (0.2) | What resolution matches (ADR 0015); a speaker plays a live stream as radio and a stream with an end as a track; bitrate and seekable are added with the first part of the core that acts on them |
| `accepted-forms` with `http-live`, `hls`, containers, codecs, services with accounts | `containers` and `codecs` (0.2); HLS is the container `hls` | One way to say what a device plays; accounts come with the first service |
| `tree-provider` with `node-name` (text or a message key) and `icon: option<image-ref>`; exported by every source plugin | `name: string` and `icon: option<artwork>`; the world `tree-source-plugin`, and `Source::tree()` for a linked source (0.6) | ADR 0032 (D48). A node's name is text until the message catalogue exists (ADR 0024). Its icon is an `artwork` as an item's is; the host fetches one at an address and does not ask for one `from-source`, which no function of the interface hands over yet. A source without a tree is not made to have one. The local files source offers its folders: each folder is a node keyed by its identifier as an item, its folders its child nodes and its audio files its entries; the files at the top of the media folder are a node of their own, keyed `.` and named after the media folder. A folder is a `category` and the node `.` a `listing`, so that no folder is read for a hint. It does not search, so `entries-by-prefix` answers `not-supported`. The radio source (row E1b) offers `stations`, the stations of the configuration, and, with the directory, `countries`, `languages` and `tags` (the 1000 with most stations), whose child nodes `country/<code>`, `language/<name>` and `tag/<name>` list their stations, the most voted first, as items of the source; an HLS station is offered as it is elsewhere, in the encoding `hls`, so that an output that cannot play it refuses it with the reason (D46). The podcast source offers a node per feed, `feed/<key>`, named and pictured as the feed's item, whose entries are its episodes, the newest first. Neither searches. The host asks `entries-by-prefix` only when a search by letters types its first letter on a node whose listing stopped at 500 entries, once for the letter and once for each of its variants (row E4); a tree that answers `not-supported` is narrowed by the core from what it listed |
| `surface.device.keys` optional, with `has-display` | `keys` required (0.1) | Only key grids with displays exist so far |
| `surface.set-brightness(device, percent)` | The same, added on 2026-11-30 within 0.1 | The first contract change after M0 |
| `types.content-policy` flags `no-overlap`, `no-alarm`, `metadata-required`, `no-transform`, and `item.policy` | `item.policy: content-policy`, a record with `no-overlap` only (0.7) | `no-overlap` is the one the core acts on: over such content an announcement plays alone, by `pause-resume` (ADR 0021, S-29). The others come with the rule or the transformer that honours them. The simulated source sets it on an entry that asks; no source of the project offers a service's content yet |
| `item` without its place in the source | `ancestors: list<external-id>`, the identifiers of the containers the source keeps the item in, the nearest first (0.8) | A rule on a folder selects what is inside it (D95), and the core knows items only by identifiers derived from the source's, so it cannot tell from them what is inside what; listing gave it the containers only along the way it listed, not for a key, a favourite or an item kept from before a restart (D99). They are the same wherever the item is listed, and the source suite checks that each is an item of the source that can be opened, named once and not the item itself. The local files source names the folders above a file (`Stories/Strażak Sam`, then `Stories`); the podcasts source an episode's feed; the radio source the directory (`directory`) for its stations and countries, whichever category lists them, and nothing for a configured station; the simulated source the entries above. An item in many containers that none of them owns, as a station in its country, its languages and its tags, names none of them |
| `source.account-state { account, label, authorised, expires-at, can-play }`, `accounts`, `begin-auth` and `continue-auth`; an `account` in `get`, `children`, `search`, `forms` and in `service-uri`; `host-events.account-state-changed` | `types.account-id`, `source.account-state { account, authorised }` and `source.accounts()` (0.9) | What the state "authorisation needed" needs (F-SRC-9, row B1 of `plan-0.4.md`, D167). An account is named by its key in the household's configuration (`sources.<key>.accounts`), a lower-case word; its label is the configuration's. The host asks `accounts` when the node starts, when the configuration changes, every 15 s, and at its next tick when the source answers `authorisation-needed` to any call, of `source` or of its tree (the host passes every call through one place that heeds the answer); a source answers from what it knows, without asking its service. An account of the configuration that the source does not name counts as not signed in, so that an account written before its first sign-in shows what is missing; since no sign-in mends an account the source will never have, the host's log says once which accounts the source does not know and which it names, and `node.overview` marks them. The answer is of the call: an item refused while other calls are answered waits alone. A source of which more than one call was refused and none answered since, while none of its configured accounts is signed out or it has none in the configuration, asks for a sign-in as a whole: every item waits, and the host asks it for one item in each round of asking again, not for each, until it answers a call. A source reports to the host through no events (its world imports none), which is why the state is asked and not told; `account-state-changed` comes if asking proves too slow. The calls name no account yet: what the source's items are does not depend on it so far, and a call that no signed-in account can answer is answered `authorisation-needed`; the host keeps what it knew of the item and asks again, as for a source out of reach. The account a play uses, the sign-in (`begin-auth`, `continue-auth`), the day a sign-in runs out and `can-play` come with the Spotify plugin (rows B2, C1 and D1). The Rust trait answers no accounts by default, as a source without a sign-in does. The simulated source has the accounts a test gives it, signed in or not, and a hand on them that signs one in and out while the node runs; with accounts of which none is signed in it answers every other call `authorisation-needed` |
| `source.auth-step`: `open-url`, `enter-code`, `paste-redirect`, `done(account-state)`; `begin-auth(redirect-base)` and `continue-auth(input)`, without an account | `account-state` gets `expires-at: option<u64>` and `not-kept: option<string>`; `begin-auth(account) -> auth-begun { open, bring-back }`, where `bring-back` is `redirected-address`; `continue-auth(account, input) -> result<signed-in { who }, auth-error>` with `not-begun`, `not-the-answer`, `refused` and `failed(error)` (0.10) | Row B2 of `plan-0.4.md` (D87): a sign-in through the CLI and the API before the panel exists. The draft corrected here in section 4 too, by what the first service showed: a sign-in is of one account, so both calls name it; a source knows its own redirect address, and a node has no page to be redirected to (D86), so `redirect-base` is gone and the one way back is the address the person's browser ends at, pasted whole, or the code in it; a step that opens an address and a step that brings something back are one answer, since the person does both before the host hears again; a refusal has a type, so that a client tells "begin again" from "paste again" from "try later" without reading words; `enter-code` (a device code) comes with the first service that has one. A source that must ask its service answers `failed(timeout)` and is called again with the same input, as the core never waits for a plugin (ADR 0003). `expires-at` lets the host say beforehand that a sign-in runs out (S-19, D175), `not-kept` that it would not outlive the node; `label` stays the configuration's and `can-play` waits for the first source that tells it apart. After the review of row B2 (2026-12-05), still 0.10, which no released plugin has: `end-auth(account) -> result<_, error>` signs an account out on the node without asking the service; the draft had no such call, and this is the smallest form, since without it nothing took a sign-in away but the service's refusal. `account-state` gets `expires-unknown: option<string>`, why a source cannot say when a sign-in runs out though it does, given without `expires-at` only, so that the host says "the day is not known" where it would otherwise say nothing, as for a sign-in that never ends. `continue-auth` answers `signed-in` to every call for an account that the sign-in begun last signed in, whatever the input, while the account stays signed in and until the next `begin-auth`: "an outcome is given once" lost a success whenever the answer did not reach the client. `begin-auth` ends an earlier sign-in even while the source asks its service about it. `open` is `https`, and the suite refuses any other; it brings the same input again to a source that answers `timeout`, and fails one that never answers otherwise |
| `source.library-roots(account)`, and an `account` in `get`, `children`, `search`, `forms` and in `service-uri` | `account: option<account-id>`, the last parameter of `source.roots`, `get`, `children`, `forms` and `artwork` and of the tree's `roots`, `child-nodes`, `entries` and `entries-by-prefix` (0.11) | Row C1 of `plan-0.4.md`: several accounts of one service in a household (F-SRC-10). The host names the account that `core.account.<source>` gives whoever the call is made for: the profile that is active at the station of the surface a folder or a node is opened on; nobody in particular for the items the screens name, for a series and for a picture (D182). It is none exactly when the configuration gives the source no accounts; a source without accounts ignores it. What there is depends on the account: the roots, the children and the tree are the account's, and an item it cannot read is `not-found` for it. What an item is does not: an account that can read it is told the same as every other, so the core and the cache keep one description of an item and the cache keeps a listing for each account (D183). A call for an account that is not signed in, or that the source does not name, is `authorisation-needed`, as 0.9 says of such an account. Every call that may ask the service names the account, `artwork` too, so that a plugin has one rule; `accounts` and the calls of a sign-in are not about a library. `service-uri` names no account: what plays it is the output's own sign-in at the service, and no output of the project takes an account yet. The source and tree suites check that a source without accounts answers the same whatever account is named. What a source with accounts does is a suite of its own, `check_account_of_a_call` in `jukelet_sdk::source` and `jukelet_sdk::tree`, which the tests of such a source run beside the others: it refuses a call for an account that is not signed in or not named, lists the roots of one that is, and describes an item the same for every account that can read it. The simulated source has a library for each account (`Node::only_for`) and passes it. The Spotify source has a library for each account and passes it too (since 2026-12-05) |
| `types.content-policy` flags `no-overlap`, `no-alarm`, `metadata-required`, `no-transform` | `content-policy` gets `no-alarm`, `metadata-required` and `artwork-as-given`, each a boolean that is false unless the source says (0.11) | Row C1 of `plan-0.4.md`. `no-alarm`: nothing plays the item by itself at a set time. `metadata-required`: what plays is named where it is shown, with what the source says of it. `artwork-as-given` is not in the draft (D169): the item's picture is shown whole, not cut to a shape and with nothing drawn over it. The host carries all three to the core's item and its cache keeps them, so that they hold while the source is away. Nothing acted on them when 0.11 was made: since then a rule of the clock does not play a `no-alarm` item and a change that saves such a rule is refused (row D6 of the plan, D204), a tile draws a picture as given (D169), and the label of a `metadata-required` item keeps a line beside such a picture where any other label gives way to it (D206). `no-transform` stays out until a transformer exists. Still a record of booleans, as 0.7 says |
| `item.cache-ttl-s: option<u32>` | `item.cache-for: option<u32>`, in seconds (0.11) | D90: a service whose terms allow temporary caching only says for how long. None is the host's own rule and zero is not at all. It binds what a host keeps where it outlives the program, the description and the picture; what a running host holds in memory is not a cache in that sense, and it asks its sources again as it goes. The host may keep an item for less, and does: never longer than its own 30 days. How the host's cache honours it is D185 of `plan-0.4.md`. The suite checks, as for every field of an item, that `get` says what a listing said. The simulated source has `Node::kept_for` and `Node::with_policy`; no plugin of the project says a lifetime yet, and the length the Spotify source is to say is the owner's (D90) |
| `tree-provider.node` with a name and an icon | No `cache-for` on a node (0.11) | A node is a name and a key, not content of the service; what the host keeps of a node's listing lives as long as the entry in it that is kept the shortest (D185), and the child nodes with it. A tree whose node names are themselves under a service's terms would need the field, and none of the project's is |
| A takeover seen only as the request's `stopped` (0.3) | `host-events.foreign-changed(device, playing: option<foreign>)`, where `output.foreign` is `{ state, metadata, position }`; `pause`, `resume` and `set-volume` act on what someone else plays as on a request, and `stop` leaves it alone (0.12) | Row D4 of `plan-0.4.md`, D196 and D197: S-22, F-SES-8 and the foreign session of ADR 0014. A device that plays something no request of the host's started says so when it begins, when its state or what it is changes, and where it is at most once a second, and says none when it is over; a state `stopped` is not sent, as that is none. It says nothing of it while a request of the host's plays or is paused there, and after the request's `stopped` when it took the device from one. A request the host starts takes the device from it, and the host takes what the other played for over whether or not none comes; the host never starts it again (D197). `pause` and `resume` answer `not-playable` only when there is nothing of either kind to pause or to go on with; what came of them is the next report in `foreign-changed`, the state asked for or the one it had when the device did not do it, as a request's is in `transport-changed`, so an output does not send after them a report it made before them. `stop` ends the host's request and the clip over it and leaves what someone else plays alone, saying nothing of it: a stop is the host's of its own requests, and ADR 0014 lets a station pause what someone else plays and turn it down, not end it (found by the review of row D4, where the simulated output ended it and the Sonos plugin did not). An output that cannot tell what plays on it says nothing, and the host then sees only a request's end, as in 0.3. The output suite checks, where its harness can have someone else take the device, that nothing of the other is said while a request plays, that what is said comes after the request's `stopped`, and, when the output said something, that it pauses, goes on, takes the volume, is left alone by a stop and is ended by a request of the host's; an output that says nothing passes. The simulated output has `play_elsewhere`, `pause_elsewhere` and `end_elsewhere`. The Sonos plugin watches a speaker that was taken from a request, or whose event says it began to play while it played nothing of the host's, once for its group at the coordinator, and only on speakers the host has called for; it asks the coordinator once a second while it plays or while a pause settles, and once paused only when its events say it changed, or once a minute while it has no subscription to them; it names the track from `GetPositionInfo`, never by an address; a speaker that sends no events is not watched until it is taken from a request. Nobody else plays on the local output, which says nothing |
| `source.search(query, kinds, account, page)` and `set-favourite(id, account, value)` with a required account; `source-capabilities` with `search` and `favourites-write` | `search(query, kinds, page, account: option<account-id>) -> result<item-page, error>` and `set-favourite(id, favourite: bool, account: option<account-id>) -> result<_, error>`, each answered `not-supported` by a source that does neither, as the Rust trait does by default; no capabilities (0.13) | Row C2 of `plan-0.4.md` (F-SRC-1): the owner decided on 2026-12-07 that a search is a call of its own and not a node of a source's tree, and that marking a favourite at an account is a call behind a permission of its own. The account is the last parameter and optional, as in every call of 0.11, so that a source has one rule; a source without accounts marks for nobody in particular. A search finds what the service finds for words as a person types them, in the source's order, and describes each item as `get` does, so that what it found can be played, pinned and kept as any item; `kinds` narrows it, empty for every kind. A page may hold fewer than `limit` items though more follow, because a service may give a few results a request (Spotify gives 10 at most: `open-questions.md`, section 1.1); the cursor is the source's own. A query of spaces finds nothing, so that a client need not tell an empty answer from a refusal. `set-favourite` is what a service's apps show as liked, saved or followed; asking for what is so already succeeds, so that a host that lost an answer asks again without harm, and a source that asks its service answers `timeout` until it has, as `continue-auth` does. The permission is the household's: the host calls `set-favourite` only for a source whose configuration lists `favourites` under `permissions`, so a plugin that is not given it changes nothing on an account whatever it implements. The capabilities of the draft stay out: whether a source searches or marks is its answer `not-supported`, which a host learns at the first call. The source suite checks a search for a word of the title of an item the source lists (`check_search`): pages without repeats, no more than asked for, the same in pages of another size and when asked again, each item as `get` describes it, the kinds asked for only, nothing for spaces; and that an identifier the source does not have is not marked. It marks nothing else, as a mark changes an account; `check_favourite` marks an item and takes the mark away, for the tests of a source that marks. The suite of the account of a call refuses both for an account that is not signed in. The simulated source searches its catalogue at any depth for titles in which every word of the query starts a word, and keeps what it is told to mark for each account (`Favourites`) |
| `rate-limited(u32)`: "retry after this many seconds" | The service's own wait only, as with HTTP 429 or a spent quota, and the host holds the source back for it; a plugin that paces itself answers `timeout` and asks when its count has room (stated on 2026-12-08, still 0.13: a meaning written down, no type changed) | Row C1 of `plan-0.4.md`, D172 and D176: the Spotify plugin answered its own ceiling with `rate-limited`, so the host held the whole source back and logged that the service asked to wait, which it had not, and a press waited behind it. The host takes `rate-limited` as the service's word: it holds the source, or the marks of an account, for that long and says so in the log |
| `output.play-request` without an account (0.1 to 0.13): what plays a service's item is the output's own sign-in at the service | `play-request.account: option<account-id>` (0.14) | Row D3 of `plan-0.4.md`, D210: a Spotify Connect device plays with an account of the service, and the household wants it to be the account of whoever listens, as the listing and the marks already are (F-SRC-10). The host names the account at the item's source that the owner of the session hears the item with, under the mode of the station whose output it is (`core.account.<source>`, as for a favourite's mark), whichever part of the core asked for the request; none for a source without accounts and for an announcement's clip. An output that plays with a sign-in of its own ignores it: a Sonos speaker plays a Spotify item with the account the speaker holds (D88), whoever listens, as before. The Spotify Connect output plays with it and refuses a request for an account that does not see the device. The output suite names the account its harness gives (`Harness::account`, none by default) |
| `timeout` without a meaning for an output | An output's `timeout` to `play` is "not now": it cannot take the request at this moment, and it is no sign of the network (stated on 2026-12-08, 0.14: a meaning written down, no type changed) | Row D3 of `plan-0.4.md`: the Spotify Connect output paces the app's requests and refuses a listener's command it has no room for at once, with `timeout`, never `rate-limited`, which is the service's wait (the row above). The host plays nothing, says in its log that the output could not take the request now and that this is no sign of the network, asks no probe of the network as it does for a start that failed otherwise (ADR 0018), and the item's tiles say for a while that it did not play, as after any start that failed (D18). How long until the output can is the output's to say: the Spotify Connect output says it in its own log line, from its count |
| `accepted-service.account-on-device`, a flag on each service a device plays | `accepted-forms.own-accounts: list<string>` (0.15): of `services`, those the device plays with an account it holds itself, whatever account a request names | Row D5 of `plan-0.4.md`, D208: one account of a service streams in one place at a time, so the host must know which account each of its sessions streams with. A Sonos speaker plays Spotify with the account its household added to it and ignores the request's account (D88), while a Spotify Connect device plays with the account the request names (D210); the core could not tell them apart from `services`, and it may not tell them apart by the device's type (F-OUT-0). The household's configuration says which of a source's accounts a device that lists the service plays with (`outputs.<output>.accounts`), the source's account for nobody in particular without it. The Sonos plugin lists `spotify` where it lists the service, the Spotify Connect output and the local output list nothing. The output suite checks that a service listed here is one of `services`. The draft's list of `accepted-service` records is not taken: the services stay a list of words, as before |
| `device.group: option<string>` and `is-coordinator: bool`, `output-capabilities.grouping`, `join(device, coordinator)` and `leave(device)`; topology changes reported through `host-events` | `device.grouping: bool` and `device.coordinator: option<string>`, `join(device, coordinator)` and `leave(device)`; a change of the groups is reported as `devices-changed` (0.16) | Row P16 of `plan-0.5.md` (F-SES-7, ADR 0014, D270): the core learns of groups through `devices-changed`, at runtime only, as the smallest change of the contract, and the program never writes them into the configuration (ADR 0005). A group is a coordinator and the devices of the same output that name it; the coordinator names none, so a group has one name and no device can be told two ways. A device may be in a group made outside the host though it does not declare `grouping`, which says only that `join` and `leave` work. To the host a group is one device, its coordinator, as ADR 0014 makes a group one output: `play`, `stop`, `pause`, `resume` and `announce` made for a member act on the whole group as if made for the coordinator, and the coordinator alone reports a request's transport, position and metadata and what someone else plays, also of a request made for a member; a volume stays each device's own, as a ceiling applies per member. The output reports `devices-changed` whenever the groups change, through the host or outside it, before what follows from the change, so that a host that reads `devices` at the report knows the group when it hears of the request's end. `join` takes the device into the group of the coordinator named, or of the group a named member is in, or makes a new group of the two; a coordinator brings its members along, as a group is one output, and a member of another group leaves it; what the joining device played is over, its request and a clip over it are reported `stopped` and what someone else played on it as none. `leave` takes a member out, which then plays nothing, and splits up the group of a coordinator, which plays on alone, so that what the group played stays with the coordinator (ADR 0014: "splitting leaves the session with the group's coordinator"); the draft did not say which, and a coordinator that left while the rest played on would move a request from one device to another. The refusals come first: a device or coordinator the output does not have is `device-gone`, and then one that does not declare `grouping`, or the coordinator of a named member's group that does not, `not-supported`, also where the call would change nothing; an output none of whose devices groups answers `not-supported` to both, as the Rust trait does by default. Otherwise a join to the group a device is in, or to itself, and a leave of a device in no group change nothing and succeed, so that a host that lost an answer asks again without harm. A change made outside the host is reported as the same change through `join` or `leave` is, with one case more that the contract allows for and the host cannot ask for: a coordinator leaves its group and a member takes the group over and plays on. Whether a speaker's own app ever does this is not known yet: the Sonos plugin's tests assume it, and row P17 checks it on a speaker. Then what the group plays goes over to the new coordinator, which reports at once, under its own identifier, the state of the request and of a clip over it, with their numbers, and reports them from then on; the old coordinator says nothing more of them, not even `stopped`, and reports what someone else played as none while the new one reports it begun. A host that hears of a request from a device other than the one it made it for takes it for moved to that device; a `stopped` from the old coordinator would end the session there and leave the group playing with nobody to follow it. If nothing of the group plays on, the old coordinator reports the request `stopped`. When a coordinator goes away, its members name another coordinator or none, so no device names one the output does not list. The draft's `output-capabilities` flags stay out, as for 0.2: `grouping` is a boolean of the device, as `volume` is. The output suite checks of every output that a coordinator named is another of its devices, which names none, that a device that does not declare `grouping` refuses `join` and `leave`, also a join to itself, and, where a device declares it, that both refuse a device the output does not have; it plays on no member of a group, only on its coordinator, and checks that a member's volume is its own. Where the harness can group devices outside the host (`Harness::regroup_elsewhere`, a hand of the harness that a simulator has and a test of a real speaker without a person at hand has not), it groups two devices in no group and checks that the change is reported and named in `devices`, also of devices that do not declare `grouping`. `check_grouping` in `jukelet_sdk::output`, for the tests of an output whose devices group, needs two such devices in no group and uses a third: it checks a join with the reports in their order, a pause, going on and a play made for a member and reported for the coordinator only, a member's own volume, a join that changes nothing, a member that leaves, a coordinator that splits its group up, a join to a member's group and a coordinator that brings its members along, each change with its `devices-changed`; and where the harness can, a group made and left outside the host, a member that takes its group over (`Harness::hand_over`: the request reported by the new coordinator at once, nothing more of it by the old one) and a coordinator that goes away (`Harness::remove`: no member names it). It regroups devices, so it is not for a household's speakers without their owner's leave. Thirteen broken outputs show what the two suites catch. The simulated output groups the devices that declare `grouping`, and does with a member what it does with the coordinator also for what a test does by hand (`take_over`, `report_position` and the others); a test changes its groups outside the host with `join_elsewhere`, `leave_elsewhere` and `hand_over`, and takes a device away with `remove`. The local output and the Spotify Connect output declare no `grouping` and answer `not-supported`. The Sonos plugin, which reads the groups to send a speaker's commands to its coordinator and reports what comes of them for the speaker it was asked for (ADR 0029), declares no `grouping` and names no coordinator in 0.16, so that each speaker stays a device of its own to the host. It does not conform to 0.16 until row P17: of two speakers grouped in the Sonos app it reports the group's playback under the member it was asked for and names no coordinator, which is the broken output `HidesItsGroups` of the suite's own tests. Neither suite catches it today: its harness does not group speakers outside the host, so the output suite meets each speaker alone, and no speaker declares `grouping`, so `check_grouping` does not apply. Row P17 gives the harness `regroup_elsewhere`, `hand_over` and `remove`, and lands with or after row P19, which comes after P18: before P18 the core does not expect a play made for a member to be reported by the coordinator, and before P19 the host does not follow a request reported by another device, so after a hand-over the old coordinator's session would stay playing and a stop from its station would go to a speaker that plays nothing |
| `svc-commands`, `svc-now-playing`, `svc-limits` and `svc-progress`, typed host interfaces left for 0.7, and no world that follows the core and asks it to act | The world `integration-plugin` (0.17): it exports `integration` with `changed(event)`, `answered(request, answer)` and `poll()`, and imports `host-api` with `command(name, input)` and `query(name, input)`, each returning the request's number at once; events, inputs, outputs and errors are the application API's JSON | One surface for the WebUI, MCP and integrations, which ADR 0023's scopes will guard alike; a typed interface per service would repeat the API in WIT and fall behind it. "Integrations" below says what the host does |
| `begin-auth(account)` (0.10 to 0.17): the source made the state of a sign-in itself, and `continue-auth` took the address the browser ended at or the code alone | `begin-auth(account, state: string)` (0.18): the host gives the state, 1 to 600 ASCII letters, digits, `-`, `_` and `.`, and the source puts it into the address it makes as it is, where the service gives it back with its answer (OAuth's `state`). `continue-auth` takes the answer as the whole address or as the fields of its query from the `?` on, and only with that state, compared in a time that does not depend on where it differs; a code alone is `not-the-answer` | Row B6 of `plan-0.4.md` (D354, D356): the WebUI is sent back to the node by the project's relay page (ADR 0039), which reads where to send the browser from the state, so the host must make it: `<check>` for a sign-in begun from the command line, `<check>.<base64url of the page's origin>` for one begun in the WebUI. The host keeps its sign-ins, finds one by its state and takes an answer once. A code alone said nothing of the sign-in it answered, so a code given to the wrong node or for the wrong account could have been taken; nothing needs it now that every answer comes back as an address. The source checks the state's form and refuses another, so that what it writes into an address cannot break the address |
| The address a service sends a browser back to after a sign-in known only to the plugin's settings (0.10 to 0.17) | `redirect-address() -> result<option<string>, error>` (0.18): the address as the household registers it with its app at the service (OAuth's redirect URI), answered from what the plugin knows; none for a source without sign-ins | Row B6 of `plan-0.4.md` (D357, D358): the WebUI shows the address to register, and where it is not the project's relay page, which sends the browser back to the node's page, asks the person for the address the browser ended at |
| Paging totals | Left out | Added with the first plugin that needs them |

### Containers and codecs

An `encoding` names the container and the codec of a stream or a file in words of ASCII letters in lower case,
digits and hyphens, not starting with a hyphen; the contract suites refuse others. Sources and outputs use these
words; another word is allowed and matches only itself, so a new one is added here when a plugin first needs
it. A source that does not know one leaves it out: an output takes a stream or a file whose container or codec is
unknown and may fail when it plays it (ADR 0015, consequences), whereas one whose container or codec is known must
be in the output's lists.

| Containers | | Codecs | |
|---|---|---|---|
| `adts` | AAC frames without a container (`.aac`) | `aac` | Advanced Audio Coding, also HE-AAC |
| `flac` | A FLAC file or stream | `alac` | Apple Lossless |
| `hls` | HTTP Live Streaming: a playlist of segments | `flac` | FLAC |
| `mp3` | MPEG audio frames, with or without ID3 tags | `mp3` | MPEG-1 or MPEG-2 Layer III |
| `mp4` | MPEG-4 Part 14 and Part 12 (`.m4a`, `.m4b`, `.mp4`) | `opus` | Opus |
| `ogg` | Ogg | `pcm` | Uncompressed samples |
| `wav` | RIFF WAVE | `vorbis` | Vorbis |

### Integrations

An integration (F-ACT-12) has no devices: it follows what the node does and asks the node to act, through the
application API (ADR 0007), as an MQTT bridge to Home Assistant does. The host calls it one call at a time, always
from the same thread: Jukelet's program makes each instance on a thread of its own and calls it there, and a host
without threads calls it on the node's. In Jukelet's program a call that does not return within 5 s fails the
instance, as a panic does.

- **What it is handed.** The events of the API's stream (`surface-changed`, `playback-changed`, `profile-changed`,
  `mode-changed`), as the JSON a client of the stream gets, except for what they show of a private profile (below). A
  new instance is first handed what it is shown of each surface, output and station, and of each station's mode, so that
  it starts from the state a client that subscribes now would have; then each of them again whenever what it is shown of
  it changes, as the node is at the end of a step. A change it is not shown hands it nothing, and two changes of one
  thing in one step reach it as the second: it cannot rely on a state that lasted less than a step, as a key that lit
  and cleared or an item that became audible and ended or was paused at once, which a client of the stream is told of.
  An event of a kind it does not know is passed over.
- **What it asks.** `command` and `query` take an operation's name and its input as JSON and return the request's
  number at once. The node performs the request at its next step and hands the answer to `answered`: the output as
  JSON (`null` for a command that returns nothing) or the API's error as JSON. Each request is answered once, at a
  later call than the one that asked; an answer to a number it does not know is passed over.
- **What it may ask.** Whoever reaches the integration's service reaches what it asks, as anyone with access to a home
  automation system's broker. The node therefore allows an integration only `surface.press` on a surface that does not
  ask for a PIN and that it is shown, `playback.stop`, `playback.set-volume`, `playback.play`, `playback.pause`,
  `playback.resume`, `playback.next`, `playback.previous`, `scene.run`, `station.switch-profile`
  between public profiles that ask for no PIN, and the queries `node.overview`, `station.mode`, `station.profile` and
  `playback.now-playing`; it performs them
  as the household's profile, which may not make a private profile active, lift a restriction or view history
  (ADR 0013). Every other name, an operation of the API or not, also one the API adds later, is refused with
  `permission` and the reason `not-for-integrations` until it is allowed here, and so is a switch to a profile
  that asks for its PIN; an input that is not the operation's is refused with `validation` and `malformed`. ADR 0023's
  principal of a plugin, with the commands granted to it, replaces this list. `node.overview` tells it no text of the
  host's: of an instance that failed, its kind, name and failures but not what happened to it; of a damaged state
  database the node replaced, that it did, whether from a snapshot and whether that undid something; of a snapshot it
  could not take, its kind and since when; of a purge of deleted history that is owed, that it is, and not what it
  waits for; with `not shown to an integration` in place of each text. The audit trail names an integration by its
  key. No other press makes a private profile active: no key, gesture or scene of the configuration switches to one,
  and no station offers one among its profiles.
- **What it is not shown.** A private profile (`visibility: private`; a user who owns a profile does not make it
  private) is not shown to an integration: it is told that someone listens, and not who or to what (C-04).
  - `profile-changed` names it `private`, also when it becomes active; the event of the return names the default
    profile and nothing else.
  - `playback-changed` of an output that has a station in a private profile, or that plays a private profile's session,
    also after its station left the profile, says how it plays (`starting`, `playing`, `paused`, or nothing), with the
    item `itm_00000000000000000000000000`, the title and the owner `private` and no stream. How it plays still says when
    each item starts, from which an integration can estimate how long the tracks of a private session are, though not
    which they are. The volume is shown as it is: it is heard in the room, whoever listens.
  - `surface-changed` of a surface whose station is in a private profile or whose output is not shown, or that asks
    for a private profile's PIN, shows the screen `private` on one page, with as many keys, each without image
    (`tile` empty), label or state. What the keys would show of the profile's library, of what plays, of favourites,
    progress, series or limits is left out with them.
  - A switch to a private profile is answered as one to a profile the household does not have (`validation`,
    `not-selectable`). `station.profile` of a station whose active profile is private, `playback.now-playing` and
    `playback.set-volume` of an output it is not shown, a switch of such a station, a press on a surface it is not
    shown, `scene.run` on a station whose surfaces it would not be shown, and `playback.play`, `playback.pause`,
    `playback.resume`, `playback.next` and `playback.previous` on an output it is not shown or whose station's surfaces
    it would not be shown, are answered alike, `permission` with the reason `not-shown`, whichever profile, station,
    output or surface it is: a volume above a private profile's ceiling would be set to it, and a scene and the keys of
    playback act for the active profile.
  - `mode-changed` is shown as it is: a mode is the station's, whichever profile listens there, and names no profile.

  Every kind of event has its rule in the host, which does not build without one for a kind the stream adds. An
  integration that passes the node's state on, as the MQTT plugin does to a broker, passes on what it is handed.
- **How much it may ask.** The node performs at most 16 of an instance's requests at a step and keeps at most 64
  waiting; one asked while 64 wait is answered `unavailable` with the reason `too-many-requests`.
- **Its turn.** `poll` is called at every step of the node, many times a second, after what changed was handed and
  before what it asked is performed. A plugin that waits for its service (a socket, a broker) looks there without
  blocking and asks what it found. An instance is not given another turn while what it asked is performed.
- **Its settings** are the instance's under `integrations.<key>` (`config-schema.md`, "Integrations as built"), with
  each `{ secret: <name> }` replaced by the secret before the instance is made.
- **A panic** in any call, or while the instance is made, and a call or a making that does not answer within 5 s
  (section 13), are contained as for the other kinds: the log says so once, the instance is let go, and what it asked
  and was not performed is dropped. It is made anew after a wait as they are, and given up as they are; the instance
  made anew is handed what it is shown of the node's state first, and `node.overview` lists the instance under
  `failed` with the kind `integration` meanwhile.

The suite `jukelet_sdk::integration::check` hands an integration the events of each kind and one of an unknown
kind, gives it its turn, checks that everything it asks names an operation of the API with JSON as its input,
answers it (one success, then refusals) for a few rounds, and answers numbers it never asked; a harness that can
make the plugin's service send something checks that the integration then asks the node.

### Shelves of an account's library

A source with accounts may list among its roots the shelves of an account's library: all that the account saved or
follows of one kind, as every playlist it follows. A shelf's identifier is `library/<shelf>`, as the Spotify source's
`library/playlists`, `library/albums`, `library/shows` and `library/audiobooks`, and such a source names nothing else
so (D473). A content pack may name a folder or an item of the household's source, but not a shelf, which is all that
the household's account keeps of a kind: `jukelet pack check` and the node refuse, in a pack, a `path` or a `uri` whose
first part is `library`, as they refuse one that names the whole source. The words are the contract's, so the refusal
needs no plugin: a pack is checked where no plugin runs. A folder named `library` at the top of a source without
accounts, as one of `local-files`, cannot be named by a pack either.

Sections 3 to 11 keep the draft as the direction; they are corrected as each part is built.

## 15. Open points

1. WASI 0.2 with host-managed concurrency or WASI 0.3 native async for the exported interfaces (decide before the
   freeze; ADR 0004).
2. Whether large payloads (images to a surface, synthesised audio) are passed as byte lists or as handles to host
   blobs; to be decided by measurement on a Raspberry Pi Zero 2 W.
3. The exact form of declarative panel pages.
4. Streaming of device input for HID through a callback export versus polling a resource.
