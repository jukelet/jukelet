# 0028. The node's state folder

- Status: accepted (2026-11-30, by the project owner)
- Date: 2026-11-30
- Requirements: F-CFG-1, F-CFG-4, F-CFG-6, F-CFG-7, NF-REL-2, NF-PLAT-2; scenario S-25

## Context and problem statement

ADR 0005 gives the program one layer of the configuration to write, `managed`, and says that the documents a
person wrote are only read. ADR 0006 says what the node stores besides: a state database, cache indexes, blobs,
secrets and identity. Neither says where on disk any of it is. Until milestone 0.1 the node wrote nothing: the
state is still in memory, and the managed layer could be read from a file named with `--managed` and was written
by nobody.

Row A6 of the [plan of 0.1][plan-0.1] makes the API write the managed layer, so the first file the node writes
needs a place. The same question comes back with each thing ADR 0006 lists, and answering it file by file would give
a node whose data is spread over options.

## Decision drivers

- The program never writes where a person's documents are (ADR 0005). Such a folder may be a Git repository, or
  mounted read-only, and since 0.1 every YAML file below it is read as a document of the layer `files`.
- One thing to back up, to mount as a volume in a container (NF-PLAT-2), and to give to the service's user.
- A node that was given no place must not write somewhere by surprise.
- No dependency for finding platform folders before the packaging that needs it exists.

## Considered options

1. **Beside the documents**: `managed.yaml` in or next to the configuration folder.
2. **In the state database**: the managed layer as records.
3. **One state folder of the node**, named when the node is started, with fixed names inside.
4. **One state folder with a default per platform** when none is named.

## Decision outcome

Option 3.

- `jukeletd run <configuration> --state <folder>` names the folder in which the node keeps everything it writes
  itself. The folder is created when the first file is written into it.
- The managed layer is the file `managed.yaml` in it. It is written whole: under another name in the same folder,
  made durable, and then renamed into place, so that a power cut leaves the old document or the new one.
- What ADR 0006 lists goes into the same folder as it is built, under names this ADR is extended with: the state
  database, the cache, and the file of secrets and identity, which stays readable by the service's user only.
- Without `--state` the node keeps nothing: it runs the documents as they are, and the API refuses changes of
  the configuration with the reason `no-managed-layer`. `node.overview` says whether the node keeps changes, so
  that a client need not offer them.
- The state folder must not be where the layer `files` reads. Inside the configuration folder it is allowed only
  below a folder whose name starts with a dot, which that layer passes over; the node refuses a managed file that
  the layer `files` would read.
- `--managed <file>` stays, for naming that one file by its own path. It takes precedence over `--state` for the
  managed layer and is meant for tests and for trying a document.
- The demo keeps its state in memory, as ADR 0006 says of tests and the demo.

There is no default folder in 0.1. A packaged node is started by something that knows where its data belongs: a
service unit passes the folder the service manager made for it, a container image a volume, the Raspberry Pi
image a folder on its data partition. Each passes `--state`. Whether a node that a person starts by hand should
find a folder by itself (option 4) is decided with the first package, when the names per platform can be checked
against the platforms of ADR 0025.

### Consequences

- Backing up a node's own data is copying one folder; restoring a household is that folder and its documents.
- A node started without `--state` is read-only as far as its configuration goes. That is right for trying a
  configuration and wrong as a product default, which is why packaging has to pass the option.
- A person can read and edit `managed.yaml`. Edits are watched and applied like those of other documents; the
  program writes the file from its data, so comments in it are not kept, and the file says so in its first lines.
- The change sets of ADR 0005 (identifier, author, inverse, audit trail, undo) are journal entries of the state
  database and arrive with it. Until then the managed document is the only record of what was changed.

### Rejected options

- **Beside the documents**: the program would write into what ADR 0005 leaves to a person; a read-only mount
  would make the panel useless; and the file would be read as a document of both layers.
- **In the state database**: ADR 0006, which is accepted, stores configuration documents as YAML files on Full
  and Lite, so that they can be read, compared and carried without the program. The managed layer would be the
  one document that cannot.
- **A default per platform now**: it needs either a dependency that knows the folders of each platform or a list
  kept by hand, before any package exists to say what is right there; and a node that writes to a folder nobody
  named is the surprise the third driver rules out.

## Reversibility

The folder is an option of the program and the names inside it are few. Moving to a default folder later is
adding a fallback; moving the managed layer elsewhere is moving one file at an upgrade.

[plan-0.1]: https://github.com/jukelet/jukelet/blob/2a6a8ceacef1/docs/plan-0.1.md
