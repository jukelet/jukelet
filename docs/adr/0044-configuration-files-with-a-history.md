# 0044. The configuration is the household's files, with a history of patches

- Status: accepted (2026-12-13, by the project owner)
- Date: 2026-12-13
- Requirements: F-CFG-1, F-CFG-3, F-CFG-4, F-CFG-6, F-MCP-5, F-WEB-2; scenario S-25; changes ADR 0005 and ADR 0028

## Context and problem statement

ADR 0005 splits the configuration into layers that each writer owns. A person's documents (`files`) are only read;
whatever the panel, MCP, the API or the command line change goes to a layer of the program's own, `managed`, which
overrides the documents value by value. ADR 0028 puts that layer in the node's state folder as `managed.yaml`. As
built, `config.change` writes it, `config.overrides` and `jukelet config diff` list what it overrides, and the audit
trail records each change by its paths.

The owner wants every part of a household's configuration to be changed through the panel or an assistant over MCP:
screens and tiles, the installation and settings of plugins, and wizards that set a device or a service up. With
ADR 0005 every such tool has to say where a value comes from, write an override in place of a change, write a removal
marker in place of a deletion, and live with overrides that no longer match anything after the person edits a file.
The truth of one screen is then in two places, and a person who edits files and one who uses the panel each see half
of it.

ADR 0005 rejected the alternative, one set of documents that the program writes too, because it "needs
comment-preserving edits of arbitrary user formatting". Such an editor now exists in Rust: `yaml-edit`, which keeps a
lossless syntax tree of the document (built on `rowan`) and edits it in place.

What it does was checked on 2026-12-13 with version 0.3.6 (released 2026-10-31, Apache-2.0), by a throwaway program
on a document shaped like a household's: a value set deep in the document kept the comment at the end of its line; an
entry removed left the rest of the document and its comments as they were; a nested map added under an existing one
was indented as its neighbours; Polish letters, emoji and quoted strings were kept; the result parsed again. Not
checked: anchors and aliases, several documents in one file, documents of thousands of lines, and how it formats a
value that it adds in a style other than its neighbours'.

ADR 0005 also needs no history: undo (F-CFG-3) is the inverse of a change set of the managed layer, and edits of a
file are "the author's job". Once the program writes the documents, the history has to cover both.

## Decision drivers

- A household changes everything from the panel or MCP and never sees a file (V-1, F-WEB-2).
- A maker keeps writing the same documents by hand, with comments and their own order, and sees the program's
  changes in them (F-CFG-4).
- There is one truth of every value, in one place.
- Every change, the program's and a person's, can be looked at and taken back (F-CFG-3), with who made it (F-MCP-5).
- A change is validated as a whole and applied at once or not at all; a power cut leaves the old configuration or the
  new one (F-CFG-1, NF-REL-2).
- Nothing that needs a program the Embedded variant does not have (ADR 0003).

## Considered options

### A. The documents are the configuration, and the node keeps a journal of patches

The program edits the household's documents in place with a comment-preserving editor. Every change, the program's
or a person's, becomes an entry of a journal kept beside the documents: who, when, why, and a patch of each document
it touched. Taking a change back applies its patch in reverse.

### B. ADR 0005 as it is, with a history of the managed layer

Keeps the split and adds versions of `managed.yaml`. Changes nothing of the cost described above, and edits of the
files stay out of the history.

### C. A database is the configuration

The configuration and its changes are kept in the node's store (ADR 0006); documents are only exported and imported.
One place and one backup, but a maker's documents become a round trip, which ADR 0005 rejected and the owner does not
want (2026-12-13).

### D. The documents in a Git repository on the node

History, differences and reverting come with Git, and a maker can push the folder to a remote. In Rust it would be
`gix` (MIT OR Apache-2.0, 0.91.0 on 2026-12-13) or `grit-lib` (MIT, 0.5.33, first released 2026-04 and released every
few days since). Either is a large dependency that the browser demo and the Embedded variant do not have, and ADR 0005
rejected Git for its model of conflicts. The owner chose a journal of the node's own on 2026-12-13.

## Decision outcome

Option A.

### The layers

From lowest to highest precedence: `defaults` (the release), `packs/<namespace>` (pack import and update; ADR 0005,
unchanged) and `files`, the household's documents. The layer `managed` goes. A subscription (F-CFG-9, [arch]) remains a
read-only layer below `files`, as ADR 0005 says.

### How the program changes a document

- `config.change` keeps its edits by path. Each edit is made in the document that holds the path: a value that a
  document says is changed there, with the editor that keeps comments and formatting.
- A new entity goes into the document that holds the other entities of its section, if there is exactly one such
  document; otherwise into `<section>.yaml` at the top of the configuration's folder, made if missing.
- A value that only a pack or the defaults say is overridden in the household's documents, under the same path, with
  ADR 0005's removal marker for a removal. This is the only case of an override; the panel shows that the entity comes
  from a pack and is changed here.
- The edits of one change are made in memory, the layers are merged and validated as a whole, and only a valid result
  is written. A document changed on disk since it was read is read again and the edits made again; an edit whose path
  is gone refuses the change.

### Editing live

The panel has no "Save" button (the owner, 2026-12-13). An edit there is applied as it is made: the node validates
the configuration it gives and, if valid, runs it at once, so the keys of the household show it; an edit that is not
valid is refused at once and changes nothing.

- The running configuration follows every edit. The documents follow once no edit has come for a short while (about
  2 s, to be measured), so that dragging a tile does not write a file at each step and an SD card is not worn by a
  stream of small writes. A power cut in that while loses the edits not yet written; the documents are whole, as the
  write order below keeps them.
- What is written at once is one **step**: the edits of the panel gathered in that while, an assistant's accepted call
  over MCP, a wizard's run, a command of the API or the command line, or a person's save of a file.
- Steps of one person in the panel belong to one **editing session**, which opens with their first edit and closes
  when they leave the editor, when no edit has come for some minutes, or when another author changes the
  configuration. A session only labels its steps: the history is shown by sessions, and each step stays as it was.

### The journal

- It is kept in the folder `.jukelet/` of the configuration's folder, which the reader of the documents passes over
  as it does every name that starts with a dot. Copying or moving the folder takes the history with it. A
  configuration that is one file keeps the folder beside that file.
- One entry is one step: an identifier ordered by time (ADR 0020), the time, the author (a user, a token, `file` for a
  person's edit, `node` for a migration), the origin (panel, MCP, API, command line, file, migration, pack), the
  editing session, if any, a description, and a unified diff of each document the step touched. An entry is a text
  file of its own, `.jukelet/history/<identifier>.patch`, that `patch` and `git apply` read.
- `.jukelet/last/` holds the documents as the last entry left them. A person's edit is recorded when the node applies
  the configuration it gives, as the difference from `last/`, also for an edit made while the node was stopped. An edit
  that is not valid is not recorded and not applied (S-25); the entry made once it is valid holds all of it.
- A step is written in this order: its entry, marked as begun, through a temporary file and a rename; each document,
  likewise; `last/`; the entry, marked as done. At start, an entry that is begun and not done is finished or undone by
  comparing the documents with both sides of its patch.
- The audit trail (F-MCP-5) keeps its entry of each step, by its paths, and names the journal's entry; the values
  stay in the journal.
- Secrets are not in the documents (F-CFG-6), so they are not in the journal. A secret that a person wrote into a
  document is in the journal too, so the secret-leak test (NF-SEC-5) covers the journal as it covers exports.
- Every entry is kept. Trimming the oldest, after which nothing older can be restored, is left until a household's
  journal is measured.

### Keeping the history is a setting

`household.configuration-history`, on unless the household switches it off (the owner, 2026-12-13). It is apart from
`household.history`, which is the history of listening (ADR 0017).

- Off, the node keeps no entries and no `last/`. Only the record of the step being written is kept, until the step is
  done, so that a power cut still leaves the documents whole.
- Off, "undo" takes back the steps of the open editing session only, from the node's memory; they are gone when the
  session closes or the node stops. `config.revert` and `config.restore` refuse with the reason, and the panel does not
  offer them.
- Switching it off is a step of its own and the last one recorded. The entries already kept stay until the household
  deletes them (`config.history-delete`); switching it on again starts from the documents as they are then.

### Taking a change back

- "Undo" (`config.undo`) takes back the last step: for an assistant, the last step of the journal; for a person in the
  panel, the last step of their own editing session, refused, with the reason, when another author changed the same
  lines since.
- `config.revert { step }` applies the patch of one step in reverse to the documents as they are now. It is refused,
  with the reason, when the patch does not apply because a later step touched the same lines, or when the result is
  not valid.
- `config.restore { before: step }` brings the documents to what they were before a step, or before the first step of
  a session, by applying the patches of that step and of every later one in reverse, newest first. As the journal
  holds every step in order, the patches apply; the result is validated as any change is.
- Each of these is a step of its own, recorded in the journal, and so taken back in the same way.

### Where there is no file system

The browser demo keeps its documents and journal in memory. The Embedded variant keeps them as blobs of its store
(ADR 0006) [arch].

### Migration

At the first start with this decision, a node that has `managed.yaml` writes what it says into the documents as one
change with the author `node` and the origin `migration`, then removes the file. Migrations of the schema (ADR 0005,
"Schema versions") are written into the documents in the same way.

## Consequences

- The panel, MCP, wizards and the installation of plugins write one place, and "where does this come from" is asked
  only of packs and the defaults.
- The panel edits live: the household's own keys are the preview, and there is no draft to lose or forget. A
  half-made screen is seen on the device while it is being made.
- One history serves the panel's "undo", an assistant's and the view of what changed; it is shown by sessions and
  kept by steps. A household that does not want it switches it off and keeps only the undo of the open session.
- A maker sees every change of the program in their own documents, with their comments kept, and the history of both
  as patches they can read.
- The program now writes the person's documents. A value it adds is formatted its way, and a bug of the editor
  reaches a person's file. The journal and `.jukelet/last/` make every write reversible.
- Two dependencies are added: `yaml-edit` (Apache-2.0, 0.x, so its API may change) and a library that makes and
  applies unified diffs, such as `diffy` (MIT OR Apache-2.0).
- `jukelet config diff` and `config.overrides` list only overrides of packs and the defaults; new are
  `config.history`, `config.undo`, `config.revert`, `config.restore` and `config.history-delete`.
- A backup of the node (ADR 0006, ADR 0028) takes the configuration's folder with its journal, not only the state
  folder.
- ADR 0028's state folder no longer holds a layer of the configuration.

## Reversibility

The journal is plain text beside the documents and can be dropped without changing the configuration. Going back to a
layer of the program's own would split the documents again, which a migration can do because every override is a
path.
