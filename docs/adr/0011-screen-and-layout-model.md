# 0011. Screen and layout model

- Status: accepted (2026-11-29, by the project owner)
- Date: 2026-11-29
- Requirements: F-SCR-1 to F-SCR-4, F-CS-1 to F-CS-3, F-CS-7, F-EXP-9, F-TILE-4, A-9, scenario S-18

## Context and problem statement

The same screen must work on a 6-key Mini and a 32-key XL (F-SCR-2), on a Stream Deck Plus with knobs and a touch
strip, in a browser, and later on four arcade buttons. Library and exploration screens must share one model (A-9).
Some tiles (back, home, volume) must sit at the same place on every screen (F-SCR-3). The PoC used absolute key
indexes for one device and dropped entries that did not fit.

## Decision drivers

- A screen is defined once, without knowing the devices it will be shown on.
- No entry is ever dropped because a device is small.
- A parent who arranges a grid by hand for one device gets exactly that grid there.
- A new tile from the panel, an agent or pinning lands at a predictable place (F-SCR-4).

## Considered options

1. Screens defined per device model.
2. Absolute key indexes with scaling rules.
3. A screen as an ordered list of entries plus a layout; the layout is resolved against the surface's geometry.
4. A general layout language (constraints or a CSS-like grid).

## Decision outcome

Option 3.

### Model

- A surface declares its **geometry** as zones: a key grid (rows × columns, display per key or not), dials, a
  touch strip, large-area keys. A virtual surface declares whatever geometry it was created with.
- A **screen** has *content* and a *layout*.
  - Content of a library screen: an ordered list of placements. Content of a dynamic screen: entries from a
    content provider (tree node, item children, search results, collection query), delivered in pages.
  - Layout: `automatic` (sort order, flow, paging) or `fixed`. A fixed layout holds one or more **variants**, each
    for a grid size (`3x2`, `5x3`, `8x4`) with explicit positions. A surface uses the variant matching its grid;
    without one it falls back to automatic over the same placements, so nothing is lost (S-18).
- A **layout template** reserves **fixed slots**. A slot is addressed by an anchor (`top-left`, `bottom-right`,
  `row 1, last`, `dial 1`), never by an index, so one template serves all grid sizes. Templates are inherited
  household → profile → screen; a screen may drop a slot or opt out. The automatic layout adds paging slots only
  when the content overflows.
- **Resolution** is a pure function: (screen content, layout, template, geometry, page) → a list of positions,
  each with a tile description or empty. The same function serves every surface kind.
- **Navigation** belongs to the station (or to a single surface if the station is configured for independent
  navigation, F-CS-3): a stack of screen references with page and scroll state. A screen reference is either a
  library screen key or a provider key plus node key, so "back" restores exploration screens from the cache
  without asking the source again (F-EXP-9).
- **Placement rules** for a new tile: `end`, `alphabetical`, `first-free`, `at: <position>`; a rule is a property
  of the screen with a household default, and one command (`screen.add-placement`) implements it for the panel,
  MCP and pinning.

### Surfaces without displays or without navigation

Arcade buttons and the simplified mode (F-CS-7, **[arch]**) are surfaces whose geometry has few keys and whose
template has no navigation slots; the model needs no additional concept. Merging keys into larger areas is a
geometry declared by the surface driver.

### Consequences

- Every screen works on every surface; hand-made grids are honoured where they fit.
- Fixed slots take keys away from content: on a Mini with back and paging, three keys remain per page. Templates
  for small devices will be sparse by default.
- Position-specific muscle memory ("the third key is Fireman Sam") holds only with a fixed variant for that
  device.

### Rejected options

- **Per-device screens**: every change is made once per device; contradicts F-SCR-1.
- **Absolute indexes**: the PoC's approach; it cannot adapt and silently drops entries.
- **General layout language**: more power than tiles on a small grid need, harder to edit by drag and drop, and
  heavy for the Embedded variant.

## Reversibility

The resolution function is internal and cheap to change. Anchors and variant names are part of the configuration
schema; changing them needs a migration.
