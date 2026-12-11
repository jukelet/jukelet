# The node's own audio output

The node can play on its own machine's sound device: a speaker on the headphone jack, a USB sound card, or HDMI.

## What works

- One device, `speaker`: the machine's default sound device.
- Local files and radio, with the titles a station sends.
- MP3, AAC (also in `.m4a` and `.m4b` files), FLAC, Ogg Vorbis and WAV.
- Announcements: the music goes quieter and the announcement plays over it.

## Setup

```yaml
outputs:
  here:
    plugin: local-output
    settings: { volume: 25 }

stations:
  kitchen:
    output: here/speaker
    default-profile: family
```

On Linux the node's account needs the group `audio`; the [installation](../install.md) gives it.

## Settings

| Setting | What it does |
|---|---|
| `volume: 25` | The volume the speaker starts at, from 0 to 100; 30 without it. |

## Known issues

- Stations given as HLS playlists (`.m3u8`) do not play.
- Opus files and Apple Lossless files do not play.
- Pausing a radio station closes its stream; going on opens it again.
