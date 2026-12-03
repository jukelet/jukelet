# 0016. Category tree source

- Status: accepted (2026-12-03, by the project owner); its port is changed by ADR 0032
- Date: 2026-11-29
- Requirements: F-EXP-1 to F-EXP-9, F-SRC-5, A-9, NF-OFF-3; decision Q-02

## Context and problem statement

Exploration screens are generated from a category tree (F-EXP-1), and the tree must come from an exchangeable
provider because a source may not expose categories (F-EXP-3). For Spotify that is now the case: as read on
2026-11-29, apps in development mode have no browse categories, no recommendations, no related artists, no
popularity field and at most 10 search results per request (`open-questions.md` section 1.1). The owner decided
(Q-02) that 1.0 delivers the shared mechanism on sources that have a tree, and a genre tree for Spotify comes
later as a data pack.

## Decision drivers

- One exploration mechanism for all sources (F-EXP-8) and one screen model (A-9).
- A tree must be usable offline once seen (NF-OFF-3).
- Tree data from the community must be data, not code.

## Considered options

1. The source plugin's browse API is the only tree.
2. A tree hard-wired per source in the core.
3. A *tree provider* port with several implementations, chosen per source in the configuration.

## Decision outcome

Option 3.

### The port

A tree provider answers three questions:

- `roots()` → nodes;
- `children(node, page)` → nodes or entries, with a continuation token;
- `search(node, prefix, page)` → entries within a node, if the provider can (F-EXP-5).

A **node** has a stable key, a translatable name, an optional icon and a kind (`category` or `listing`). An
**entry** is an item reference. A listing node may instead carry a *source query* (for example "this folder",
"stations with tag jazz in Poland"), which the source plugin executes. Node keys are stable across calls, so
navigation history, behaviour settings at rung 6 (ADR 0010) and profile branch limits (F-EXP-7) can refer to them.

### Implementations in 1.0

| Provider | Tree | Used by |
|---|---|---|
| Source-native | Whatever the source exposes | Radio directory (tags, countries, languages); local files (folders); RSS (subscribed feeds); Spotify (the account's library: followed artists, saved albums, playlists, shows) |
| Configured | A tree written in the configuration, with listings as item lists or source queries | Any source; the way to curate "Children → Lullabies" by hand |
| Pack | The same structure shipped in a pack, with a namespace and a version | Community dictionaries |

A genre → artists dictionary for Spotify is a pack for the pack provider (**[arch]**, Q-02). The provider contract
already carries what it needs: listings of item references in an order the pack defines.

### Around the port (core, shared by all providers)

- **Letter search** (F-EXP-4): a dynamic screen of letters from the profile's language; after each letter the
  core asks `search(node, prefix)` or, for a source without prefix search, filters the cached listing. Matching is
  on the start of any word (C-17). On small grids letters are grouped.
- **Caching** (F-EXP-9, NF-OFF-3): nodes and entries are cached persistently with the provider's or the content
  policy's lifetime; screens render from the cache first and refresh in the background; cached screens are marked
  as such when offline.
- **Request budget**: every provider call goes through the source's rate limiter (A-6). Exploration requests have
  lower priority than playback commands, and fast paging is served from the cache and prefetch of the next page
  only.
- **Profile governance** (F-EXP-7): a profile can disable exploration, list allowed root nodes, require a PIN and
  filter explicit entries; these are restrictions (ADR 0009) checked when a node is opened.
- **Sorting**: in the order the provider supplies, or alphabetical; "by popularity" exists only if a provider
  supplies such an order (Q-02).

### Consequences

- Scenario S-20 (radio and folders) exercises the full mechanism in 1.0 without any dependency on a music
  service's catalogue API; S-06 uses the library tree and letter search for Spotify.
- When a genre pack exists, it plugs in without core changes.
- Spotify exploration in 1.0 is limited to what the listener's account already contains plus search. This is a
  visible gap against the original F-EXP-1 and is recorded as such in the roadmap.
- Letter search against a source limited to 10 results per request needs several requests per letter for long
  lists; the cache and the request budget bound this, at the price of slower first results.

### Rejected options

- **Source browse API only**: no exploration at all for sources without categories.
- **Hard-wired trees**: core releases for data changes, and no community dictionaries.

## Reversibility

The port is part of the plugin API and versioned with it. Providers can be added without affecting stored
configuration; node keys of a removed provider leave dangling references that validation reports.
