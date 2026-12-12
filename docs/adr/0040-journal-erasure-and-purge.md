# 0040. The storage port erases a range of a journal, reads its last position and purges

- Status: proposed (awaits the owner's acceptance; he accepts it by changing this line himself)
- Date: 2026-12-11
- Requirements: F-STAT-5, NF-PRIV-1, NF-REL-2, A-5; D276 and D288 of [`plan-0.5.md`][plan-0.5]; changes ADR 0006

## Context and problem statement

ADR 0006 gives a journal three operations: append an entry, read from a position and truncate before a position.
F-STAT-5 asks that a person can delete a profile's history or a period of it, and NF-PRIV-1 that history can be
deleted. A period lies in the middle of a journal, where truncation cannot reach. Whatever deletes or folds a journal
also needs to know where it ends without reading all of it, after a restart too.

A deletion that a person asked for should leave nothing to read back. Tests against the SQLite 3.54.1 that rusqlite
0.43.0 bundles showed on 2026-12-11 that deleting rows does not do that, even with `secure_delete` on:

- `secure_delete` overwrites the free space a deletion leaves with zeros.
- The write-ahead log keeps copies of pages as they were until it is truncated, which a reader, such as a backup
  being taken, can keep from happening.
- When journals grow side by side, as the history of several profiles, the audit trail and the rule log do, SQLite
  splits their pages and may leave a second copy of an entry in the unused space of a page that stays in use. Deleting
  the entry zeroes one copy and not the other. With five journals of 300 entries each, some entries had a second
  copy, and after they were erased and the log was truncated, copies were still in the database file.

## Decision drivers

- A person's deletion leaves no copy in the database file or its log.
- A batch stays atomic and survives a loss of power (NF-REL-2); a deletion that the power cut short is finished after
  the restart.
- Writes are limited, because the media are SD cards and flash (ADR 0006).
- The Embedded variant can offer the same port (A-5).

## Considered options

1. Add an erasure of a range and a read of the last position to the port, and an explicit purge that a deletion a
   person asked for is followed by.
2. Add the erasure and the read, and have the SQLite store truncate its log after each batch with an erasure.
3. Add the erasure and the read, and promise only what `secure_delete` gives.

## Decision outcome

Option 1. The port gains three operations:

- **Erase** (a write in a batch): drops the entries of a journal at or after one position and before another. Positions
  are not reused.
- **Last position** (a read): the position of the last entry ever appended to a journal, 0 for none; truncation and
  erasure keep it.
- **Purge** (not in a batch): removes from the medium the copies of what earlier batches deleted, truncated or erased,
  as far as the store can reach them, and changes nothing that the store holds. It answers that it is done, that
  another user of the medium held it (try again later), or an error. A store keeps nothing about a purge it did not
  finish: the caller keeps that one is owed, in the batch of the deletion, and purges again after a restart and while
  it is held.

### What each store does

| Store | Erase and last position | Purge |
|---|---|---|
| SQLite (Full, Lite) | A range delete; `last` is kept in its own table | `VACUUM`, which writes the database again, then `wal_checkpoint(TRUNCATE)`. No step waits for another connection. One page written into the log before the rewrite finds a reader that is reading when the purge begins. The copy that `VACUUM` builds is a temporary file in the state folder, for that statement alone; a purge is not made where the host could not have SQLite keep its temporary files there, as the system's temporary folder may be in memory. `secure_delete` stays on, so free space is zeroed between purges |
| Memory (tests, demo) | In memory | Nothing to do: freed memory cannot be reached through the store |
| Embedded (E1) | The flash store must erase a range from the middle of a journal and keep the last position | The flash store must be able to erase, not only mark as deleted, the sectors that hold deleted items, by moving what is kept elsewhere first. This is a criterion for choosing among the stores ADR 0006 names |

The contract suite checks the erasure, the last position and that a purge changes nothing that a store holds. It
cannot check what is left on a medium; each store's own tests do that.

### What a deletion promises

- After a purge, the SQLite store's database file and its log hold no copy of what was deleted. Tests check this with
  one journal and with five journals grown side by side, after a reader held the purge, after another writer held it,
  and after a restart that came without closing the database.
- Not promised: what the file system or the medium keeps of blocks that the database used before (a file system may
  leave freed blocks as they were, and an SD card's controller moves blocks on its own), copies in backups (the node
  replaces its own snapshots taken before a deletion with one taken after it, not copies kept elsewhere), and what
  other programs read before the purge.
- Before a purge, deleted data may still be read from the file and the log.

### Cost

`VACUUM` writes the whole database once more into the log, and the checkpoint writes it into the database file. It
needs free space on the medium for a second copy and for the log it is written back through. Measured on an Apple M3
Pro laptop, with five journals grown side by side:

- Time of `VACUUM` with its copy in memory (2026-12-11): 10 ms for a 3 MB database, 148 ms for 21 MB, 352 ms for 62 MB.
- Memory: with the copy in memory, a purge takes about the database's size more. A 56 MB database took the process
  from 7.6 MB to 83 MB, and a made-up 327 MB database took it to 373 MB; with the copy in a temporary file, the same
  327 MB database took it to 19 MB (2026-12-12). The copy is therefore a file.
- Nothing was measured on a Raspberry Pi. With the copy in memory, a database of a few tens of megabytes would have
  doubled the idle memory budget of the Lite variant on a Zero 2 W, 80 MB (`performance-budgets.md`), and one of a
  few hundred could have stopped the node for want of memory.

A purge holds the database's write lock while it runs. On another connection than the node's, the node's batches
would wait for it, and fail if it lasts longer than the busy timeout (5 s); on the node's own connection, nothing
else runs meanwhile, and on a laptop a 62 MB database already takes more than the 100 ms that a press's feedback
may take (`performance-budgets.md`).

A purge can be held after it wrote the database again, when a reader began while it ran; this cannot be told
beforehand. The log is then as large as the database and holds the new copy, without what was deleted, while the
database file still holds what it held before, until a purge is done; each try writes the database again.

### Consequences

- The writer of a deletion keeps that a purge is owed in the deletion's batch, purges after the batch and at start
  while one is owed, tries again after a while, not at once, while it is held, and reports an error.
- A purge runs on the node's connection while the node is idle, never on the path of a press. A database larger
  than a fixed size, 256 MiB until a purge is measured on a Raspberry Pi, is purged at the next start, before the
  node takes presses. A purge first asks the disk for room for the copy and the log, and without it is tried again
  later. A start that finds a purge left unfinished does not purge before presses, so that a database that cannot
  be purged does not keep the node from running.
- Only a deletion that a person asked for is purged, not retention, because of the writes above.
- The power-cut test of the deletion cuts the power between a deletion and its purge.
- ADR 0006's list of journal operations is read together with this record.

### Rejected options

- **Truncating the log after each batch with an erasure** (a first version of the erasure): it does not reach the second
  copies that page splits leave in pages in use, and a truncation that a reader held was forgotten at a restart.
- **Only what `secure_delete` gives**: copies stay in the log and in pages in use, so a person's deletion could be read
  back from the file.
- **Purging after every deletion, retention included**: the database would be written again every day.

## Reversibility

Cheap. A store can change how it purges without changing the port. Removing the purge from the port would remove the
promise of NF-PRIV-1 at the level of the database.

[plan-0.5]: https://github.com/jukelet/jukelet/blob/144f5c28d87b/docs/plan-0.5.md
