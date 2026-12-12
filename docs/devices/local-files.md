# Local files

Audio files in a folder on the node: the household's own music, stories and recordings.

## What works

- The folder is the catalogue: its subfolders can be browsed on the device, and its files played.
- Files ending in `.mp3`, `.aac`, `.m4a`, `.m4b`, `.flac`, `.ogg` and `.wav`.
- Title, artist, length and picture come from the file's tags; a file without tags is named by its file name.
- A file added, removed or retagged shows within about a minute, without a restart.

## Setup

```yaml
sources:
  files:
    plugin: local-files
    settings: { roots: ["/srv/jukelet/media"] }
```

A tile then names a file by its path in that folder:

```yaml
item: { source: files, path: stories/the-dragon.mp3 }
```

Sonos and other network speakers fetch these files from the node: start the node with `--media` (see
[Sonos speakers](sonos.md)).

## Settings

| Setting | What it does |
|---|---|
| `roots: ["/srv/jukelet/media"]` | The folder to offer. One folder for now. |

## Known issues

- `.opus` files are listed, but no output plays them yet.
- A file that is moved or renamed is a new item: tiles that named the old path show ⚠, and what was listened to
  stays with the old path.
- A missing drive or share makes its tiles show ⚠ until it is back.
- Jukelet waits up to five seconds for the folder to answer. A folder that takes longer, as a large one read for the
  first time from a memory card, a USB disk that is spinning up or a network share, makes Jukelet set the source
  aside: its items are unavailable until it is started again, a second later at first, and it shows under
  [Needs attention](../use/needs-attention.md).
