# 0015. Playback resolution and content policy

- Status: accepted (2026-11-29, by the project owner)
- Date: 2026-11-29
- Requirements: A-10, F-OUT-0, F-OUT-5, F-OUT-8, F-SRC-5, F-SRC-10, NF-OFF-2; decision Q-01

## Context and problem statement

A new source must need no change in any output and the other way round (A-10). The PoC shows why this is not
trivial: the same Spotify album reaches a Sonos speaker either through the speaker's own Spotify service or
through Spotify Connect; a local file reaches it only through an HTTP server run by Jukelet; a radio stream must
be plain HTTP for it. The user interface must know in advance which combinations cannot work (F-OUT-5), and some
content comes with conditions on how it may be played (Q-01).

## Decision drivers

- Sources and outputs know nothing about each other.
- The compatibility matrix is computed, not written by hand.
- Impossible combinations are known before the press.

## Considered options

1. Every output plugin handles every source it supports (the PoC's structure).
2. A common denominator: everything is converted to an HTTP audio stream by Jukelet.
3. Sources offer *playable forms*, outputs declare *accepted forms*, the core matches them and may insert
   *transformers*.

## Decision outcome

Option 3.

### Playable forms

A source reference offers one or more forms, in the source's order of preference:

| Form | Description | Example |
|---|---|---|
| `service-uri` | An identifier that only a client of that service can play; carries the service name and needs an account | A Spotify track URI |
| `http-stream` | A URL with scheme, container, codec, bitrate and a live or seekable flag | A radio stream; a podcast enclosure |
| `local-file` | A path on the node with container and codec | A file in the media folder |
| `pcm-source` | A stream produced in the node on demand | Synthesised speech |

An output declares the forms it accepts with constraints: which services for `service-uri` (and whether the
account is linked on the device or supplied by Jukelet), which schemes, containers and codecs for `http-stream`,
whether it can read local files.

### Transformers

A transformer is a core service that turns one form into another:

- **File server**: `local-file` → `http-stream` on the LAN, with range requests.
- **Stream proxy**: `http-stream` (HTTPS or HLS) → `http-stream` (plain HTTP), re-serving bytes without decoding.
- **Speech renderer**: `pcm-source` → `local-file` in the cache.
- **Transcoder** (**[arch]**): one codec or container to another.

### Resolution

For a play command the core takes the item's forms, the target output's accepted forms and the available
transformers and picks the first match in this order: a direct match in the source's order of preference, then a
match through one transformer. The result is a *plan*: form, transformer if any, account. No match is a
definite "not playable here", with a reason.

The same function, run without playing, yields the source × output matrix for the panel, MCP and for tiles: a
tile whose item has no plan for the station's default output is shown as unavailable with the reason on press
(F-OUT-5). The function also takes connectivity into account, which gives the offline badge (NF-OFF-2).

### Content policy (F-OUT-8)

A source may attach policy flags to an item or to all its items:

| Flag | Effect in the core |
|---|---|
| `no-overlap` | Announcements never duck or mix over this content; the strategy pause → announce → resume is used (ADR 0021) |
| `no-alarm` | The item cannot be the content of an alarm rule; refused when the rule is saved |
| `metadata-required` | A surface without a display for now-playing information warns in the panel when such content is assigned to it |
| `cache-ttl` | Metadata and artwork of the item are refreshed or dropped after this time |
| `transform: none` | The form may not pass through a transformer |

The flags are general; the Spotify plugin sets them according to the service's published rules as read on
2026-11-29 (`open-questions.md` section 1.1).

### Consequences

- Adding a source means declaring forms; adding an output means declaring what it accepts. The two Sonos paths for
  Spotify are two accepted `service-uri` variants of the Sonos output and the core picks by preference and account
  availability.
- The file server and stream proxy are part of the core's services on every variant that has a network stack.
- An output with unusual needs can still fail at play time (a codec it claims but cannot decode); such failures
  are reported and the plan is marked as failed for that item and output for a while.
- One transformer step is the limit in 1.0; chains (proxy plus transcoder) come with the transcoder.

### Rejected options

- **Output handles sources**: N × M code; the PoC's Sonos adapter knows about Spotify share links, files and
  radio.
- **Everything as an HTTP stream**: impossible for service content that only the service's own client may play,
  and it would route all audio through the node.

## Reversibility

Adding forms, constraints and policy flags is cheap and backwards compatible. The form vocabulary is part of the
plugin API and follows its versioning (ADR 0004).
