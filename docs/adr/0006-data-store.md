# 0006. Data store

- Status: accepted (2026-11-29, by the project owner)
- Date: 2026-11-29
- Requirements: A-5, NF-REL-2, F-CFG-6, F-CFG-7, F-CFG-10, F-STAT-5, F-NODE-3, NF-PLAT-4, NF-OFF-3

## Context and problem statement

Five kinds of data need a home (domain model, section 6): configuration, listener state, identity, secrets and
cache. The choice must be justified, have migrations and work on the Embedded variant (A-5). State must survive
power loss, and writes must be limited because the media are SD cards and flash (NF-REL-2).

Facts checked on 2026-11-29: there is no SQLite component maintained by Espressif for ESP-IDF, only community
ports; redb 5.0.0 is ACID, has a stable file format and supports `no_std` with a custom storage backend, with no
statement on flash wear; sequential-storage 8.0.2 and ekv 1.0.0 are power-fail-safe, wear-levelling stores for NOR
flash.

## Decision drivers

- Proven behaviour under power loss.
- A project lifetime of many years: the file format must stay readable.
- The same core code on a Raspberry Pi and an ESP32.
- History queries for the dashboard and for "what did Mia listen to this week?".

## Considered options

1. SQLite everywhere, including a community port on ESP32.
2. One embedded Rust key-value store everywhere (redb).
3. A narrow storage port in the core, implemented with SQLite on Full and Lite and with a flash store on Embedded.
4. Plain files (JSON or YAML) for everything, as in the PoC.

## Decision outcome

Option 3.

### The storage port

The core sees four operations, all asynchronous effects (ADR 0003):

- **Records**: get, put and delete by (collection, key); ordered range scan within a collection.
- **Journal**: append an event; read from a position; truncate before a position.
- **Batch**: several record and journal writes applied atomically.
- **Blobs**: put and get by content hash, with a size budget and eviction for cache collections.

Everything the core stores is expressed in these terms: progress and counters are records; history and the audit
trail are journals with record indexes; remembered sessions and active profiles are records; rendered tiles and
artwork are blobs. Statistics are rollup records maintained from the journal (ADR 0017), so no implementation
needs a query language.

### Implementations

| Variant | Records, journal | Blobs | Configuration documents | Secrets and identity |
|---|---|---|---|---|
| Full, Lite | One SQLite database file in WAL mode with synchronous commits for state; a second database for cache indexes | Files named by hash in the cache directory | YAML files (ADR 0005) | A separate file readable only by the service user; the operating system's credential store where one exists |
| Embedded | A flash key-value store on a dedicated partition; the choice among sequential-storage, ekv and redb is made at the Embedded milestone with a wear and power-cut test | The same store or files on an SD card | Binary-encoded documents in flash | The platform's encrypted storage |
| Tests, demo | In memory | In memory | In memory or temporary files | In memory |

A contract test suite for the storage port runs against every implementation from the first release, so the port
does not grow SQLite-only assumptions.

### Write policy (NF-REL-2)

- State writes are batched: the core coalesces changes for a short interval (default 2 s) unless a write is marked
  durable-now (limit counter increments, session suspension, shutdown).
- Position sampling is written at most every 30 s per session (ADR 0012); the time service persists the clock on
  the same schedule (ADR 0018).
- Cache writes never share a transaction with state.
- A startup check verifies the state database; on corruption the node starts from the latest automatic backup
  and says so in the panel.

### Backups and migrations

- State has its own backup and export (F-CFG-7): a consistent snapshot of the database plus a portable JSON
  export; automatic local snapshots daily with a retention count.
- The state schema has a version; migrations run at start inside a transaction after an automatic snapshot.
- Identity data is backed up separately (F-CFG-10); secrets are never exported (F-CFG-6).

### Multi-node readiness (F-NODE-3)

Records that are shared between nodes carry the hybrid logical clock and node identifier of their last change,
and each record type has a merge rule defined in the domain crate (ADR 0012 for progress; counters merge per
window; history is a union of journals). Synchronisation itself is **[arch]**; the stored shape is ready for it.

### Consequences

- Full and Lite get the most proven embedded database available, inspectable with standard tools.
- The Embedded store is chosen with evidence, later, without touching the core.
- Two implementations must be kept behaviourally identical; the contract suite is the guard.
- No SQL in the core means statistics are limited to what the rollups anticipate; a new statistic needs a new
  rollup and a backfill from the retained journal.

### Rejected options

- **SQLite everywhere**: depends on an unmaintained or single-maintainer port on ESP32.
- **One Rust key-value store everywhere**: attractive, but a young store with one maintainer under the whole
  product on SD cards is a larger bet than SQLite, and its flash-wear behaviour is undocumented.
- **Plain files**: no atomic multi-record updates; the PoC's limit file shows the approach does not scale beyond
  one small document.

## Reversibility

Replacing an implementation behind the port is cheap and can be done with an export and import. Changing the port
itself touches the core's persistence code but not the domain.
