# 0007. Application API and WebUI protocol

- Status: accepted (2026-11-29, by the project owner)
- Date: 2026-11-29
- Requirements: A-2, A-3, F-WEB-1, F-WEB-2, F-MCP-1, F-MCP-6, F-CFG-8, F-ACT-12, F-TILE-4, NF-OFF-7, NF-PLAT-4

## Context and problem statement

There is one application API – commands, queries and event subscriptions – and the panel, MCP, the CLI, Home
Assistant and third parties are its clients (A-3). Every call carries its context: the user or the surface, and
the active profile. The WebUI needs live state and tile images (F-WEB-1), and a light WebUI and MCP must also be
servable from an ESP32 (NF-PLAT-4).

## Decision drivers

- One definition of every operation, from which documentation, the CLI, MCP tools and client types are derived.
- Live updates without polling; surfaces in the browser must feel like the device.
- Implementable on a microcontroller's HTTP server.
- Third parties must be able to use it with ordinary tools.

## Considered options

1. HTTP with JSON for commands and queries, WebSocket for subscriptions and surface streams.
2. JSON-RPC over a single WebSocket for everything.
3. GraphQL with subscriptions.
4. gRPC with gRPC-Web for the browser.
5. Server-rendered pages with partial updates.

## Decision outcome

Option 1.

### Shape

- **Commands** change something and return a result or a domain error: `POST /api/v1/commands/{name}`.
  **Queries** read: `GET /api/v1/queries/{name}`. Names are stable identifiers such as `playback.play`,
  `screen.add-placement`, `config.propose-change`. The types live in `jukelet-api` (ADR 0003); OpenAPI 3.1 and JSON
  Schema are generated from them and published with each release.
- **Subscriptions**: one WebSocket per client at `/api/v1/stream`. The client subscribes to topics (playback of an
  output, a station's screen, configuration changes, the event log). Messages are described in AsyncAPI. Events
  carry a position, so a reconnecting client resumes from where it stopped or receives a fresh snapshot.
- **Surface stream**: a virtual surface subscribes to its station. It receives the resolved screen as a list of
  positions, each with the tile's content hash, label, state and accessibility text, and fetches images by hash
  (`GET /api/v1/tiles/{hash}`, immutable and cacheable). Input goes back as commands (`surface.press` with the
  position and gesture).
- **Context** (A-3): the server derives the origin from the credentials – a user session, a token, or a surface
  credential – and puts origin, station, acting profile and permissions into the command context. A client cannot
  claim a context; it can only choose among those its credentials allow (for example which station a user's
  remote controls).
- **Errors** are typed: validation, permission, restriction (with the rule that refused and the feedback key),
  not playable (with the reason from playback resolution), conflict, confirmation pending (F-MCP-7), unavailable.
- **Versioning**: the path carries the major version. Within a major version changes are additive; removed
  operations are deprecated for at least one minor release.

### Clients

- **WebUI**: the static application calls the API with the user's session cookie (ADR 0023).
- **CLI**: a thin client generated from the same definitions; every command and query is available (F-CFG-8).
- **MCP server**: an adapter inside the daemon that exposes selected commands and queries as tools and state as
  resources, over Streamable HTTP, plus a small stdio bridge binary for local agents (F-MCP-6). As checked on
  2026-11-29 the current MCP revision is 2026-07-28 (stateless requests, `subscriptions/listen` for resource
  updates); the adapter is the only place that knows the MCP revision.
- **Home Assistant and MQTT**: plugins that subscribe to the event stream and issue commands through the same
  handlers (in-process for linked plugins).
- **Surface plugins** use the plugin contract, not this API; both end in the same command handlers.

### Consequences

- Any HTTP client can script Jukelet; the browser needs no special tooling.
- The same definitions drive documentation, validation, the CLI and MCP tool schemas, so parity (F-MCP-1) is a
  property of the build: an operation without an MCP mapping is listed by a test.
- Two transports instead of one. The WebSocket is used only for server-to-client messages and surface input
  latency is covered by HTTP keep-alive; if measurements show otherwise, commands may also be sent over the
  socket with the same schemas.
- Tile images are raster and fetched separately, which costs requests on first load and nothing afterwards.

### Rejected options

- **JSON-RPC over one socket**: efficient, but awkward for scripts, caches and ordinary HTTP tooling.
- **GraphQL**: flexible queries are not needed (the queries are known), and the server is heavy for an ESP32.
- **gRPC**: poor fit for browsers and microcontrollers; a proxy would be needed.
- **Server-rendered pages**: simple, but the panel (drag and drop editor, live previews) and third-party clients
  need a data API anyway.

## Reversibility

The operation names and types are the contract. Adding a transport for them is cheap; changing the names or the
context model is a new major API version.
