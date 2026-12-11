# Podcasts

Podcasts from their RSS feeds, with no account.

## What works

- A feed's episodes, the newest first, with the day each came out.
- Feeds are read again every hour, or as often as the setting says.
- When a feed cannot be read, the episodes read before stay. A feed that was never read shows that it cannot be
  reached.

## Setup

```yaml
sources:
  podcasts:
    plugin: podcasts
    settings:
      feeds:
        - { key: tales, url: "https://podcast.example/feed.xml", name: Bedtime Tales }
```

A tile then opens the feed's episodes:

```yaml
item: { source: podcasts, path: feed/tales }
```

## Settings

| Setting | What it does |
|---|---|
| `feeds` | The feeds: a `key` for tiles, the feed's `url`, and a `name` if the feed's own is not wanted. |
| `every: 2h` | How often feeds are read again; `1h` without it, at least `5m`. |

## Known issues

- Only the newest 1,000 episodes of a feed are kept.
- Feeds cannot be searched; browse them.
