# 0032. The tree provider port in the plugin contract

- Status: accepted (2026-12-03, by the project owner, as decision D48 of [`plan-0.3.md`][plan-0.3])
- Date: 2026-12-03
- Requirements: F-EXP-1 to F-EXP-9, F-SRC-5; ADR 0016, ADR 0027

## Context and problem statement

ADR 0016 chose category trees served by providers, and gave the port three questions: `roots()`, `children(node,
page)` returning nodes *or* entries, and `search(node, prefix, page)`. The draft of the contract (`plugin-api.md`,
section 5) has four functions instead: `roots`, `child-nodes`, `entries` and `entries-by-prefix`, and its world
`source-plugin` exports `tree-provider` beside `source`, so that every source plugin would have to provide a tree.

Row E1 of [`plan-0.3.md`][plan-0.3] is the first to build the port, for the radio directory, local files and podcasts. A
folder of files has both subfolders and files, which one `children` returning nodes or entries cannot give. A node's
name is translatable in ADR 0016, and the catalogue that would translate it (ADR 0024) is not built in 0.3.

This ADR settles the shape of the port. It changes ADR 0016 only where the two differ; the rest of ADR 0016 stands.

## Considered options

1. **The draft's four functions**: a node has child nodes and entries both, each paged on its own.
2. ADR 0016's `children` returning nodes or entries: a node is either a category or a listing.
3. No port of its own: the host makes a tree out of `source.children`, which some sources already walk.

## Decision outcome

Option 1.

```wit
interface tree-provider {
    use types.{item-page, page, image-ref, error};

    enum node-kind { category, listing }

    record node {
        key: string,
        name: string,
        icon: option<image-ref>,
        kind: node-kind,
        explicit: option<bool>,
    }

    record node-page { nodes: list<node>, next: option<string> }

    roots: func() -> result<list<node>, error>;
    child-nodes: func(key: string, page: page) -> result<node-page, error>;
    entries: func(key: string, page: page) -> result<item-page, error>;
    entries-by-prefix: func(key: string, prefix: string, page: page) -> result<item-page, error>;
}

world tree-source-plugin {
    include source-plugin;
    export tree-provider;
}
```

- A node's key is stable across calls, as ADR 0016 requires; the source's own identifiers stay behind it.
- A node's name is text in the profile's language as the provider gives it. The variant with a message key returns
  with the Fluent catalogue (ADR 0024); until then a provider names nodes in the household's language or in its
  source's.
- `entries-by-prefix` answers `not-supported` when the provider cannot search; the core then filters the entries it
  has, as ADR 0016 says.
- The world `source-plugin` no longer exports `tree-provider`: a source offers a tree by being built for the world
  `tree-source-plugin`. A linked plugin offers it through `Source::tree()`, which gives none by default (ADR 0027).

### Consequences

- The radio, files and podcasts plugins get a second interface beside `source`, although their `children` already
  walks part of their tree. The two may share code inside a plugin; the contract keeps them apart.
- Configured trees (row E2) and later packs use the same port as the trees of sources.
- `plugin-api.md` section 5 and the worlds of section 11 are corrected to this shape when E1 builds it, and the Rust
  form of the contract follows (ADR 0027).

[plan-0.3]: https://github.com/jukelet/jukelet/blob/2a6a8ceacef1/docs/plan-0.3.md
