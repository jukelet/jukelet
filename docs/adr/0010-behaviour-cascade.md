# 0010. Behaviour cascade

- Status: accepted (2026-12-01, by the project owner)
- Date: 2026-11-29
- Requirements: F-BEH-1 to F-BEH-4, F-SRC-6, F-SCR-1, F-ACT-7, F-PRF-13, C-02

## Context and problem statement

A behaviour ("what happens when entering an album", "what plays next", "what a long press does") is set at
several levels and the most specific wins (F-BEH-1). The requirements list the levels as global → item type →
profile → screen/collection → item. Screens are shared between profiles (F-SCR-1), so "profile" and "screen" are
not points on one line: Mia's setting for a shared screen is more specific than the screen's own setting, yet
less specific than a setting for one item.

## Decision drivers

- One answer to "why does this tile behave like this", shown in the panel, API and MCP.
- The order in the requirements must hold wherever it applies.
- The same resolution for library and dynamic screens (F-BEH-3) and for behaviours registered by plugins
  (F-BEH-4).
- Cheap to evaluate: a screen of 32 tiles resolves several behaviours per tile.

## Considered options

1. A single line of five levels, as in the requirements, with profile below screen.
2. Free-form selectors with computed specificity, like CSS.
3. A fixed ladder with two axes: content (what the setting is attached to) and audience (for whom).

## Decision outcome

Option 3. A behaviour value can be set at these rungs; the highest rung that has a value wins.

| Rung | Content | Audience |
|---|---|---|
| 1 | Built-in default from the behaviour's definition | everyone |
| 2 | Household | everyone |
| 3 | Item type (album, artist, podcast, …) | everyone |
| 4 | Household | profile |
| 5 | Item type | profile |
| 6 | Screen or collection | everyone |
| 7 | Screen or collection | profile |
| 8 | Item, or its placement on a screen | everyone |
| 9 | Item, or its placement on a screen | profile |
| 10 | Any of the above, inside an active mode | station |

- Rungs 2, 3, 4, 6, 8 are the five levels of F-BEH-1 in their stated order; rungs 5, 7, 9 are the profile-specific
  refinements that a shared library makes necessary; rung 10 lets a mode change behaviour temporarily (F-PRF-13).
- A value at rung 8 can be attached to the item (applies wherever the item appears, including exploration) or to
  one placement; the placement wins over the item.
- For dynamic screens, "screen" at rungs 6 and 7 is the tree node or the parent item the screen was generated
  from; a node without settings falls through to the item-type rungs (F-BEH-3).

A **behaviour definition** has a namespaced key (`core.on-enter`, `core.next`, `core.gesture.long-press`,
`weather.units`), a value schema, a built-in default and the item types it applies to. Plugins register
definitions in their manifest. Resolution returns the value and the rung and place it came from.

Name, icon and "hidden" overrides for provider items (F-SRC-6) are behaviours with keys `core.label`,
`core.icon`, `core.hidden` and use the same ladder, so "hide this intro for Mia only" needs no special case.

### Consequences

- The panel can show the effective value, where it comes from, and what would apply if that level were cleared.
- Ten rungs are more than five; the panel shows only the rungs that have a value plus the one being edited.
- A profile's general wish ("for Leo, never autoplay") loses to a screen-level setting. That follows the
  requirement's order; a restriction, not a behaviour, is the tool when something must hold everywhere.

### Rejected options

- **Single line**: cannot express "on the shared Stories screen, for Mia only".
- **Selectors with specificity**: maximally flexible, but "why" becomes hard to explain, validation cannot list the
  places a value may be set, and evaluation cost is harder to bound on small devices.

## Reversibility

Adding a rung is cheap (existing settings keep their meaning). Reordering rungs changes behaviour of existing
configurations and needs a schema migration.
