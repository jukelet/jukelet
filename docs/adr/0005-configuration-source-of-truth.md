# 0005. Configuration source of truth

- Status: accepted (2026-11-29, by the project owner)
- Date: 2026-11-29
- Requirements: F-CFG-1 to F-CFG-9, F-COL-2, F-COL-3, F-MCP-5, F-SCR-1, V-1; scenario S-25

## Context and problem statement

Configuration is changed from the panel, MCP, the API, the CLI and by editing a text file (F-CFG-1, F-CFG-4), with
history and undo (F-CFG-3). Packs and a subscribed remote configuration must be updatable while the user's local
changes are kept (F-COL-3, F-CFG-9). The requirements ask for a decision on the single source of truth, conflicts
and comments in the file.

## Decision drivers

- A maker's hand-written file, with its comments and ordering, must never be rewritten by the program.
- A parent who only uses the panel must never see a file.
- Pack updates, remote configuration and local edits should be one mechanism (V-8).
- A change is validated as a whole and applied atomically or not at all.

## Considered options

1. **One file is the truth**; the panel rewrites it, preserving comments.
2. **A database is the truth**; text is an export and import format.
3. **A Git repository** on the device is the truth.
4. **Layered documents**: the truth is an ordered set of text documents; the effective configuration is their
   merge; each writer owns a layer.

## Decision outcome

Option 4.

### Layers

From lowest to highest precedence:

| Layer | Written by | Editable on the device |
|---|---|---|
| `defaults` | The release (built in) | No |
| `packs/<namespace>` | Pack import and update | No; changes go to `managed` |
| `subscription` | The remote configuration at a URL (F-CFG-9, **[arch]**) | No; changes go to `managed` |
| `files` | A person with an editor; a directory of documents the program only reads | By editing the files |
| `managed` | The panel, MCP, API, CLI and importers | Yes, through change sets |

- A document is YAML restricted to the JSON data model, validated against the published JSON Schema (F-CFG-2);
  editors get completion from the schema. On the Embedded variant the same documents are stored in a compact
  binary encoding of the same model.
- **Merge**: entities are addressed by type and key (ADR 0020). Maps merge by key; scalar values and lists are
  replaced by the higher layer; an entity or field is removed with an explicit removal marker in the higher
  layer. Collections whose order matters (placements, series entries) are maps with an order field, so a higher
  layer can change one element.
- The **effective configuration** is the merge of all layers, validated as a whole: schema, references, plugin
  schemas, capability requirements. Only a valid result replaces the running configuration, in one step; screens
  affected by the difference are redrawn (F-CFG-1).

### Changes

- Every change through the panel, MCP, API or CLI is a **change set** against the `managed` layer: an identifier,
  the author (user, token, origin), a description, the difference and its inverse. Change sets are the audit
  trail (F-MCP-5) and undo applies the inverse as a new change set (F-CFG-3).
- A change set can be **proposed** without being applied: the caller gets validation results, a preview of
  affected tiles and an identifier to apply later. The panel's preview and the MCP flow of S-05 use this.
- An edit to a document in `files` is detected, merged and validated like any other change. If the result is
  invalid, the previous effective configuration stays and the error names the file, line and reason (S-25). The
  change is recorded in the audit trail with the origin "file"; undoing it is the author's job in the file.
- When the panel changes something defined in `files` or a pack, the change is stored as an override in
  `managed`. The panel shows where an entity is defined and that it is overridden. The CLI lists overrides
  (`jukelet config diff`), prints them as a patch for the author to fold into their files, and can drop them.

### Packs, updates and remote configuration

A pack is a namespaced layer with a version. Updating a pack replaces its layer; local changes live in `managed`
and are untouched. Before applying, the difference of the effective configuration is shown, including overrides
that no longer match anything (F-COL-3). A subscription is the same mechanism with a fetch, a signature or
checksum verification and automatic application; on any failure the previous layer stays (F-CFG-9).

### Schema versions

Every document states its schema version. Migrations are functions from one version to the next, run on load for
the read-only layers and applied in place, as a change set, for `managed`. Documents in `files` are migrated in
memory, and the CLI offers to rewrite them.

### What is not configuration

Listener state, identity data, secrets and caches are stored elsewhere (ADR 0006) and are never part of an export
or a pack (F-CFG-6, F-CFG-7). A document refers to a secret by name.

### Consequences

- Comments and formatting in hand-written files are safe because the program never writes there.
- One mechanism serves packs, remote management, configuration as code and panel edits; "where does this value
  come from" has the same answer shape as in the behaviour cascade.
- People who mix files and panel edits accumulate overrides. The panel and CLI make them visible; they do not
  merge them back automatically.
- The merged view, not any single file, is what runs. `jukelet config show --effective` prints it, with the layer
  of each value on request.
- Removal markers and order fields make documents slightly less natural to write by hand than plain lists.

### Rejected options

- **One file, rewritten**: needs comment-preserving edits of arbitrary user formatting, and a pack update or a
  remote configuration would still need a second mechanism.
- **Database as truth**: configuration as code becomes a round trip through export and import, with conflicts
  when both sides changed.
- **Git on the device**: gives history and merging, but adds a dependency that does not exist on ESP32 and a
  conflict model that a non-technical parent cannot be asked to resolve.

## Reversibility

The document schema is versioned with migrations. The layer model is visible to users (overrides, pack
namespaces); replacing it would need a migration that flattens layers into one, which is possible because the
effective configuration is always computable.
