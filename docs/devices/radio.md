# Radio

Internet radio: stations the household names, and the stations of the public directory
[radio-browser.info](https://www.radio-browser.info/).

## What works

- Stations named in the configuration.
- The directory, browsed on the device by country, language or tag, the most voted stations first.
- The title a station sends shows on the now-playing key and can be spoken.

## Setup

```yaml
sources:
  radio:
    plugin: radio
    settings:
      stations:
        - { key: jazz, name: Jazz Radio, url: "http://radio.example/jazz.mp3" }
```

A tile then plays the station:

```yaml
item: { source: radio, path: station/jazz }
```

## Settings

| Setting | What it does |
|---|---|
| `stations` | The household's stations: a `key` for tiles, a `name` and the stream's `url`. |
| `directory` | `false` leaves the directory out; an `https://` address uses another radio-browser server. Without it, the public one is used. |

## Known issues

- Stations given as HLS playlists (`.m3u8`) do not play on the node's own audio output, nor on Sonos speakers from
  an `https://` address. Where a station has one, use its plain MP3 or AAC address.
- The directory cannot be searched by name yet: browse it, or find the station's address and name it.
