# 0017. History and statistics storage

- Status: accepted (2026-12-11, by the project owner)
- Date: 2026-11-29
- Requirements: F-STAT-1 to F-STAT-7, A-2, NF-PRIV-1, NF-REL-2, V-2, F-NODE-3; decision C-06

## Context and problem statement

The event bus that keeps surfaces in sync also feeds history and statistics (A-2). History is optional per
household and per profile (F-STAT-1), stays on the device (V-2), has configurable retention and deletion
(F-STAT-5), and must be answerable for questions such as "what did Mia listen to this week?" (F-STAT-4). The data
store has no query language in the core (ADR 0006) and the media wear out (NF-REL-2).

## Decision drivers

- Privacy by default: nothing recorded for a profile that has history off; nothing about private profiles visible
  on devices.
- Bounded storage on a 32 GB SD card and on flash.
- Statistics must survive the deletion of old detail.

## Considered options

1. Compute statistics on demand by scanning the full event log.
2. Store only aggregates.
3. A filtered journal of detail records with retention, plus incrementally maintained rollups.

## Decision outcome

Option 3.

### What is recorded

A recorder subscribes to the bus and writes, subject to the switches below:

- **Listening records**: item, owning profile, session, output, origin (tile, card, remote, MCP, rule), start, end,
  listened duration, finished or not, whether started automatically.
- **Interaction records** (only with statistics on): presses, blocked attempts with the refusing rule, card reads,
  exploration nodes opened, searches (the fact, not the text, unless enabled).
- **Rule log** and **audit trail** are separate journals with their own retention; they are operational data, not
  listener history, and are always kept for a short period.

Switches: history and statistics each have a household switch and a per-profile switch (F-STAT-1). With history
off for a profile, no listening or interaction record is written for it; progress and counters are separate state
and continue (C-06). Playback started outside Jukelet and Jukelet's own announcements are never recorded.

### Rollups

For each profile the recorder maintains daily rollup records: listening time per hour of day, per item, per
artist, per series, per category; counts of blocked attempts per rule; presses per placement; reads per card;
opens per exploration node. Weekly and monthly figures are sums of daily rollups. "Unused tiles and cards" is the
set of placements and cards without a press in the period.

### Retention and deletion (F-STAT-5)

- Detail records are kept for a configurable period (default 90 days on Full, 30 on Lite, none on Embedded);
  rollups are kept for a longer configurable period (default 3 years).
- A user with the permission can delete a profile's history or a period; this removes detail and rollups and is
  itself written to the audit trail without the deleted content.
- Export is CSV or JSON for a profile and period.

### Access (F-STAT-4, F-STAT-7)

History and statistics are read through queries that require a permission per profile. No widget or tile in the
core shows them. Navigation collections such as "recently played" read the profile's own listening records
through the history service and, with history off, return a defined "not available" state (F-STAT-6). A plugin
needs the history permission, per profile, to read them.

### Storage

Detail records are a journal with indexes by profile and time; rollups are records keyed by profile, day and
dimension (ADR 0006). Recorder writes are batched and never block the bus. Records carry node and logical clock,
so several nodes' journals can later be united and rollups recomputed (F-NODE-3).

### Consequences

- The dashboard reads small rollup ranges and is fast on a Raspberry Pi Zero.
- Old detail can be deleted without losing the weekly chart.
- A new kind of statistic can be backfilled only as far back as detail is retained.
- Rollups per item and day grow with listening variety; a cap per profile and day folds the long tail into
  "other".

### Rejected options

- **Scan on demand**: too slow on small devices and impossible once detail is deleted.
- **Aggregates only**: cannot answer "what exactly did Mia listen to on Tuesday" or support export.

## Reversibility

Rollup definitions can change and be rebuilt from retained detail. The record format is versioned.
