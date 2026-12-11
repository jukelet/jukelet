# 0030. The node's own audio output

- Status: accepted (2026-12-01, by the project owner)
- Date: 2026-12-01
- Requirements: F-OUT-0, F-OUT-4, F-OUT-5, F-SRC-3, NF-PLAT-1; decision D5 of [`plan-0.1.md`][plan-0.1]

## Context and problem statement

Milestone 0.1 needs the node's own audio output (F-OUT-4): local files and radio streams played on the machine the
node runs on, the jack of a Raspberry Pi or a USB sound card (row C6 of the plan). The node is a Rust program. It can
play through a library in its own process or start a separate player program, such as mpv, and drive it.

On 2026-12-01 the owner chose a pure-Rust library in the process (D5), as the plan recommended, with the crates and
their licences to be proposed in a new ADR. This is that record.

## Decision drivers

- A plugin call starts work and returns; the core never waits for a file, the network or the sound device
  (ADR 0003).
- Linked dependencies are compatible with MIT and Apache-2.0; MPL-2.0 is allowed and listed (ADR 0026).
- One program to install on a Raspberry Pi, without a player program and its own dependencies.
- What the output plays is reported as the contract asks: transport, position, what plays, volume (contract 0.2).

## Considered options

1. **rodio 0.23** (MIT or Apache-2.0) for the device and mixing, with **cpal 0.18** (Apache-2.0) under it, and
   **Symphonia 0.5** (MPL-2.0) for the decoders, which rodio brings.
2. **cpal and Symphonia** directly, with resampling and mixing of Jukelet's own.
3. **A separate player program**, such as mpv, driven over its IPC.

## Decision outcome

Option 1, as the owner decided for a library in the process.

- **Crates**: `rodio` 0.23.0 without default features, with `playback`, `flac`, `mp3`, `mp4`, `vorbis` and `wav`.
  Under it come `cpal` 0.18.2 and twelve crates of Symphonia 0.5.5 under MPL-2.0. They are linked unchanged, each is
  listed in `deny.toml`, and `NOTICE` says where their source is. On Linux, cpal builds against ALSA, so a build
  needs the ALSA headers (`libasound2-dev` on Debian), and the node links the system's `libasound` dynamically; it is
  LGPL-2.1, which ADR 0026 does not restrict, and `cargo deny` does not see it, so `deny.toml` names it beside SQLite.
- **Plugin**: `plugins/local-output` (`jukelet-plugin-local-output`), an output of contract 0.2 with one device,
  `speaker`, the machine's default sound device. The device is there once the sound device could be opened; the
  plugin tries again every ten seconds until it can. A sound device that fails, as a USB sound card that is unplugged
  does, ends what played on it, and the device is gone until it opens again.
- **What it plays**: local files, and streams over plain HTTP (HTTPS through the stream proxy of ADR 0015, row C3b),
  in the containers `adts`, `flac`, `mp3`, `mp4`, `ogg`, `wav` and the codecs `aac`, `flac`, `mp3`, `pcm`, `vorbis`.
  Opus and ALAC are not decoded.
- **Streams**: fetched by a small HTTP/1.0 client of the crate, which tries every address a name resolves to, follows
  redirects to `http` addresses and asks for ICY metadata; the titles a station names in its stream are taken out of
  the sound and reported as what plays when the sound they come with is heard. A stream that breaks off is reported as
  stopped with the reason, not as an item that came to its end.
- **Threads**: the plugin keeps one thread for the sound device, which owns it, and one decoding thread per item.
  The decoder sends the item's length, then chunks of whole frames through a bounded channel; the player hands them to
  the device three seconds ahead of what is heard, so a slow network never holds sound that is decoded, and a long file
  is never decoded whole. What is heard is counted from the samples the device takes, not from the silence that fills
  a wait for the decoder, and an item ends a moment after its last sound was taken.
  What the player reports is handed to the host when the program calls the plugin's `poll` on the node's thread.
- **Volume**: in per cent, applied as the square of its share of the loudest, since hearing follows the square of the
  amplitude more closely than the amplitude; 30 per cent at the start unless the setting `volume` says otherwise.

### Consequences

- The node plays sound without any other program, on every platform cpal supports; Linux builds need ALSA.
- Decoding happens in the node's process: a decoder that panics on a broken file ends only its own thread, and the
  item is reported stopped.
- Formats beyond Symphonia's (Opus, for one) need another decoder or the transcoder of ADR 0015, which is `[arch]`.
- The MPL-2.0 files stay unchanged; a change to one would have to be published under MPL-2.0 (ADR 0026).

### Rejected options

- **cpal and Symphonia directly**: resampling to the device's rate and mixing would be the project's to write, which
  rodio already does.
- **A separate player program**: a second program to install, to keep running and to talk to, against one program to
  install on a Raspberry Pi; mpv is under the GPL by default, which ADR 0026 allows only as a separate program.

## Reversibility

The plugin is one crate behind the output contract; the device, the decoders or the whole of it can be replaced
without touching another crate.

[plan-0.1]: https://github.com/jukelet/jukelet/blob/2a6a8ceacef1/docs/plan-0.1.md
