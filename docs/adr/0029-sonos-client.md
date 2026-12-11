# 0029. An own client for Sonos speakers

- Status: accepted (2026-12-01, by the project owner)
- Date: 2026-12-01
- Requirements: F-OUT-0, F-OUT-1, F-OUT-5, F-SES-8, NF-SEC-8; decision D4 of [`plan-0.1.md`][plan-0.1]

## Context and problem statement

Milestone 0.1 needs a Sonos output: discovery, transport, volume, events and groups read-only (rows C7 and C8 of
the plan). Sonos speakers, and the IKEA Symfonisk speakers built on them, are UPnP media renderers on port 1400 with
a few services of their own. The PoC drove them through the Python library SoCo. A Rust node needs either a library
for it or its own client.

On 2026-12-01 the owner chose an own thin client (D4), as the plan recommended, to be recorded in a new ADR. This
record says what the client is and what it is not.

## Decision drivers

- A plugin call starts work and returns; the core never waits for a speaker (ADR 0003). A speaker that does not
  answer must not hold the node's thread.
- Few linked dependencies, each compatible with MIT and Apache-2.0 (ADR 0026).
- Only what the core uses: 0.1 plays one item, stops, sets the volume and reads groups; queues, Spotify on the
  speaker and grouping by Jukelet come later.
- Everything the speaker is told comes from the node's own data; nothing the speaker sends is trusted beyond the
  fields read from it.

## Considered options

1. **The crate `sonos-api`** and the crates it brings.
2. **An own thin client** over the standard library: SSDP, HTTP/1.1, SOAP and UPnP eventing, for the actions used.

## Decision outcome

Option 2, as the owner decided.

- **Crate**: `plugins/sonos` (`jukelet-plugin-sonos`), a linked plugin that implements `output` of contract 0.2.
- **Discovery**: an SSDP search for `urn:schemas-upnp-org:device:ZonePlayer:1` on the local network when the plugin
  starts and every minute after, and the addresses in the setting `hosts`, for networks that filter multicast. A speaker
  is described by `http://<address>:1400/xml/device_description.xml`. Its device identifier is the name of its room as a
  word, as a station names its output: lower case, letters without their diacritics, anything else a hyphen, with the
  marks of a decomposed name left out (`Pokój Mii` is `pokoj-mii`). A room with several speakers, as a stereo pair or a
  home theatre is, is one device: the speaker the household shows, while the speakers that play only as a part of it,
  and the bridges of the household's network, are not devices. A speaker whose room is renamed is a new device, and a
  room whose name gives no word is named by its UDN (`rincon-…`). A speaker found before is gone when three searches in
  a row miss it.
- **Control**: SOAP over HTTP/1.1 to port 1400: `AVTransport` (`SetAVTransportURI`, `Play`, `Stop`, `GetTransportInfo`,
  `GetMediaInfo`, `GetPositionInfo`) and `RenderingControl` (`GetVolume`, `SetVolume`). A live stream is handed over as
  `x-rincon-mp3radio://…`, the speaker's radio mode, and any other stream as its plain URL; both with DIDL-Lite metadata
  that carries the item's title.
- **What a speaker accepts**: HTTP streams with the scheme `http` (HTTPS through the stream proxy, ADR 0015), in the
  containers `adts`, `flac`, `hls`, `mp3`, `mp4`, `ogg`, `wav` and the codecs `aac`, `alac`, `flac`, `mp3`, `pcm`,
  `vorbis`, as Sonos lists its supported formats (support article 79 and the developer page "Supported audio
  formats", read on 2026-12-01; HLS from the developer documentation); no service URIs and no local files in 0.1.
- **Concurrency**: the plugin keeps three threads of its own for the network: one searches, once a minute and when the
  groups change; one takes the speakers' events; one sends the commands and asks the speakers. A call from the host
  queues a command and returns; the thread sends it with a timeout of a few seconds, and asks a speaker that does not
  answer more and more rarely, so that it does not keep the others waiting. What the speakers answer and report is
  queued for the host and handed over when the program calls the plugin's `poll` on the node's thread, as the Stream
  Deck plugin does.
- **Transport**: a speaker that plays Jukelet's request is asked once a second for its transport, the URI it was handed
  and its position (C7). UPnP eventing (C8): the plugin subscribes to `AVTransport`, `RenderingControl` and
  `ZoneGroupTopology` of every speaker, with a listener it opens on the machine for the speakers' `NOTIFY`, each read on
  a thread of its own. It takes a lease of one to thirty minutes, whatever the speaker grants, renews it at half, and
  tries to end the subscriptions when it ends, waiting up to three seconds. It passes over an event that does not come
  from an address of the speaker of a subscription it holds; a host name is resolved when the speaker is subscribed to
  and at each renewal. A transport event of a coordinator is news of every speaker of its group that plays a request:
  a change of state or of URI makes the speaker be asked at once, and its answer decides, so that a late event of
  before the request ends nothing. A speaker that refuses a subscription, does not answer, or whose address is not
  known is subscribed to again after a minute, then more and more rarely.
- **Volume** (C8): a speaker's own (`RenderingControl`, also in a group), read when the speaker is found, set and read
  back for the host, reported from events, and asked once in 30 seconds besides, so that a lost event or a refused
  subscription is not a lost volume; a speaker that does not answer is asked more and more rarely.
- **What plays** (C8): of a radio station, what its stream says in `streamContent` (`Artist - Title` is split), but not
  the speaker's own words of state (`ZPSTR_…`) nor the track's fields, which name the station's address; of a track,
  its title, creator and album, unless they are only the item's title said back.
- **Groups**: `ZoneGroupTopology` is read at each search to know each speaker's coordinator and the speakers that
  play only as a part of another (C7); transport commands for a speaker in a group go to its coordinator. An event of
  the topology that names the groups starts a search at once (C8). Jukelet does not group or ungroup speakers in 0.1.
- **XML**: the few elements read (device description, SOAP replies, `LastChange` events, the zone group state) are
  read by a small reader in the crate that unescapes entities and ignores everything else; values written into SOAP
  and DIDL are escaped. No XML library is linked.
- **Foreign playback** (F-SES-8): a speaker that plays something Jukelet did not ask for is reported by its own
  state only for Jukelet's request; ADR 0014, which is proposed, decides what the core does with foreign sessions.

### Consequences

- No linked dependency beyond the standard library and the contract.
- The client knows only the actions listed; each new one (queue, Spotify, grouping) is added to the crate with the
  core feature that needs it.
- SSDP and the event listener open sockets on the local network: the threat model's speaker protocols (section 1)
  cover them. The listener takes `NOTIFY` only from addresses of known speakers and for subscriptions it made.
- The contract suite of outputs runs against a real speaker only by hand, as it makes sound.

### Rejected options

- **`sonos-api`**: a larger surface than the core uses, an asynchronous runtime of its own beside the node's, and a
  dependency whose maintenance the project would follow without needing most of it.

## Reversibility

The plugin is one crate behind the output contract; replacing its client with a library changes no other crate.

[plan-0.1]: https://github.com/jukelet/jukelet/blob/2a6a8ceacef1/docs/plan-0.1.md
