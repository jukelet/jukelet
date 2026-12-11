# 0038. A key whose list is awaited shows the busy mark

- Status: proposed (the owner agreed in conversation on 2026-12-07; he accepts it by changing this line himself)
- Date: 2026-12-08
- Requirements: NF-PERF-1, F-EXP-9, F-SRC-9; ADR 0022, ADR 0003; D172, D176 and D224 of [`plan-0.4.md`][plan-0.4]

## Context and problem statement

ADR 0022 gives a tile description overlays, among them "busy", and the core draws it for one state: an item that
was asked to play and that the output has not made audible yet (`Live::Starting`). A press on a container or on a
node of a tree asks the host for a list (`Effect::ListEntries`, `Effect::ListNode`), and the screen changes when the
list comes. Until then the key looked as it did before the press. A local source answers within one tick and nobody
saw the gap. A service that counts its requests does not: the first real run of the Spotify plugin, on 2026-12-07,
showed a list waiting seconds for room in the plugin's count, and a press that showed nothing for up to 10 seconds
(`LISTING_WAIT`) before the key was marked refused. NF-PERF-1 asks for feedback within 100 ms of a press, and a key
that looks untouched invites the same press again.

## Decision drivers

- Feedback within 100 ms of the press whatever the source does (NF-PERF-1), and no picture more for a list that is
  there at once: a key's picture costs a write to the device. The core decides what a key shows from what the host
  tells it, and does not wait for a plugin (ADR 0003).
- One mark for "asked for and not there yet", so that the household learns one sign.
- No new picture: the renderer's reference images and the WebUI stay as they are.

## Considered options

1. The busy mark of ADR 0022 for a key whose list was asked for and is not shown yet.
2. A mark of its own for "a list is coming", a second picture beside the busy one.
3. Nothing until the list comes or the press is refused, as before.

## Decision outcome

Option 1. The busy mark means "asked for and not shown yet": an item that is not audible yet, or a list that has not
opened yet.

- The core asks for the list as before, for the entries of a container (also one that a collection is made of) and
  for a node of a tree. The host asks the source at once; when the list is not there at once and the cache does not
  stand in for it, the host tells the core so (`Input::ListAwaited`) in the same step, and the core marks the key
  busy if the surface still shows what it showed at the press. The surface is sent the busy tile then, before the
  host's next tick. A list that is there at once opens without it.
- The mark goes when the list opens, when the press is refused (the refusal's mark replaces it), when another key of
  the surface is pressed, or when the surface's screen changes: in each of these the list would not open on that key
  any more.
- It is `Live::Starting` of the tile, which the renderer already draws busy and the WebUI reports as `aria-busy`; the
  API's `starting` says both meanings.

### Consequences

- A press on a container of a slow source has feedback at once; one whose list is there at once draws no busy
  picture, and its screen is the first thing the surface is sent (the press-feedback benchmark, and
  `a_tree_that_lists_at_once_opens_without_the_busy_mark`).
- A tile description cannot tell "the item starts" from "the list comes"; nothing reads the difference today. A
  client that needs it would get a state of its own then.
- What a press refused after the wait looks like is unchanged.

### Rejected options

- **A mark of its own**: a second sign for the same waiting, a new picture in every render profile and in the
  reference images, for a difference nobody acts on.
- **Nothing**: the gap that the first real run showed stays, against NF-PERF-1.

## Reversibility

Local to the core's navigation (`awaited` of a shown surface), to the input the host steps when a list is awaited,
and to the two places in the host that step it; taking it out leaves the tile as it was before the press.

[plan-0.4]: https://github.com/jukelet/jukelet/blob/2a6a8ceacef1/docs/plan-0.4.md
