# 0012. Series and progress model

- Status: accepted (2026-12-01, by the project owner)
- Date: 2026-11-29
- Requirements: F-PRG-1 to F-PRG-9, F-RULE-1, F-NODE-3, NF-REL-2, C-06, C-07, scenarios S-01, S-28

## Context and problem statement

A child presses one button and must hear the right episode out of 70 that are spread over several albums as
ordinary tracks (F-PRG-2, F-PRG-3). Progress must be kept locally for any source (F-PRG-1), survive power loss
without wearing out an SD card (NF-REL-2), cover only what Jukelet started (F-PRG-6) and later merge between nodes
(F-NODE-3). The PoC kept no playback position at all.

## Decision drivers

- "Which episode is next" must be computable offline, from local state alone.
- A parent must be able to correct both the series (order, names, hidden entries) and the progress.
- Regenerating a series from the source must not destroy manual corrections.
- Writes must be few and safe to interrupt.

## Considered options

1. Rely on the provider's resume points (Spotify keeps them for episodes and audiobooks).
2. A series stores a pointer "current episode"; progress is that pointer.
3. Progress per (profile, item) as the only stored fact; a series' position is derived from its entries and that
   progress.

## Decision outcome

Option 3.

### Progress

A progress record is keyed by (profile, item) and holds: last position, duration if known, a *finished* mark with
its time, the time and node of the last update, and a reset generation.

- **Finished** is decided when playback of the item ends or is left: by the series' or household's definition
  (share listened, or all but the last N seconds; F-PRG-4). Once finished, an item stays finished until a parent
  steps back or restarts (F-PRG-5); a restart increases the reset generation so that late updates from another node
  cannot bring old progress back.
- **Sampling**: the position is taken from the output (position events where the output has them, polling
  otherwise) and kept in memory. It is written on pause, stop, item change, takeover, shutdown, and otherwise at
  most once per configured interval (default 30 s) through the journal of ADR 0006.
- **Takeover by another client** (F-PRG-6): tracking of the item stops and the last known position is written.
  An interruption made by Jukelet (announcement, block message) is not a takeover (F-PRG-9).
- **Merging between nodes**: per record, the higher reset generation wins; within a generation, *finished* is
  sticky and the latest position by logical clock wins.

Progress is listener state of its own. It is kept when history is switched off, and a profile may switch progress
off separately (C-06).

### Series

A series is configuration: an ordered list of seasons and entries, each pointing at an item, with a display name,
an optional icon and a hidden mark.

- **Creation** (F-PRG-8): a series is generated from a *recipe* – a source structure (an artist's albums, a
  playlist, a podcast, a folder) plus an ordering strategy (album and track number, a title pattern such as
  `S01E03` or `Episode 12`, release date). Manual corrections are stored as changes on top of the generated list
  (reorder, rename, hide, insert, remove). A refresh from the source re-runs the recipe, appends new entries and
  re-applies the corrections; an entry that disappeared at the source is kept and marked unavailable.
- **Derived position**: the *first unfinished entry* for a profile is computed from the entry list and the
  profile's progress records. Nothing else is stored, so a parent marking an episode as finished changes what
  "continue" does without any further bookkeeping.
- **Modes** (F-PRG-3), a behaviour (`core.series.mode`) and therefore settable per series, per profile or globally:
  - *resume*: the most recently played unfinished entry at its stored position, else the first unfinished from the
    start;
  - *next*: the first unfinished entry from the start;
  - *unlock*: as *next*, and entries after the first unfinished one are restricted for the profile. The
    restriction is attached to the items, so it holds on every path – tile, card, search (C-07). An unlock pace
    ("one new episode a day") is a counter in a rule template (ADR 0009).
- **Badges** (F-PRG-7) are computed: "12/70" on the series tile; finished or in progress on episode tiles.

### Consequences

- One source of truth for progress; series, badges, "recently played" and the unlock restriction all derive
  from it.
- Works identically for Spotify tracks, podcast episodes and files, online or offline.
- Position accuracy depends on the output: at worst the sampling interval is lost on power failure.
- The provider's own resume points are ignored, so listening continued in the provider's app is not known to
  Jukelet. That matches the non-goal on external playback.

### Rejected options

- **Provider resume points**: exist only for some content types at some providers, are per account instead of per
  profile, and are unavailable offline.
- **Stored pointer**: simple, but it diverges from reality as soon as a parent edits progress or a child plays an
  episode from its own tile, and two nodes cannot merge two pointers sensibly.

## Reversibility

The progress record is small and versioned; adding fields is cheap. The recipe-plus-corrections form of a series
is part of the configuration schema; changing it needs a migration.
