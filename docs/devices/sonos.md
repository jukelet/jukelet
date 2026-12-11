# Sonos speakers

Jukelet plays on Sonos speakers, and on the IKEA Symfonisk speakers built on them, over the home network.

```mermaid
flowchart LR
    node[Jukelet node] -- "play, pause, volume" --> speaker[Sonos speaker]
    speaker -- "what it plays now" --> node
    speaker -- "local files, through --media" --> node
    speaker -- "radio and podcasts" --> internet[The internet]
```

## What works

- Every speaker on the network is found by itself and named by its room as one word: `Living Room` is
  `living-room`.
- Speakers that Sonos groups play as one. Jukelet does not group or ungroup them.
- Local files, radio stations and podcasts. Spotify plays with the Spotify account added in the Sonos app,
  whoever listens.
- Announcements pause what plays, speak and go on, or wait for silence.

## Setup

1. Put the speakers and the node on the same network.
2. Start the node with `--media 0.0.0.0:7879`, so that the speakers can fetch the node's local files. The
   installation does this for you.
3. If the node's machine has a firewall, let the speakers of the local network reach it. They fetch files on the
   port of `--media`, and send news of what they play to a port the node picks anew each time it starts.
4. Name the speakers as an output, and a speaker as the output of a station:

   ```yaml
   outputs:
     sonos:
       plugin: sonos

   stations:
     living-room:
       output: sonos/living-room
       default-profile: family
   ```

## Settings

| Setting | What it does |
|---|---|
| `hosts: [192.0.2.20]` | Addresses of speakers to ask directly, for a network where the search finds none (another subnet, a VPN). |
| `spotify: false` | For speakers without a Spotify account in the Sonos app: Spotify keys on their stations are shown as not playable at once, rather than failing on the speaker. |

## Known issues

- Pausing a radio station stops it; going on takes a few seconds of silence while the stream opens again.
- A station given as an HLS playlist (`.m3u8`) at an `https://` address does not play. Use the station's plain MP3
  or AAC address.
- An episode that goes on from where it was left starts at its beginning for a moment, then jumps.
- When someone plays something else on the speaker, for example from the Sonos app, Jukelet's play ends there.
