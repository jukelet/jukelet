//! `jukeletd export`: what a node keeps in its state database, as JSON (F-CFG-7, ADR 0006), in the format of
//! [`jukelet_host::export`]: every record of every collection and every entry of every journal, as they were at one
//! moment, with the version of the database's schema and of the export's format.
//!
//! The export only reads. It runs beside a node that writes the database, and reads it in one read transaction
//! ([`Snapshot`]), so it holds every batch committed before it began and none committed after; it takes no lock of the
//! state folder, which would keep it from running while a node does. As long as it reads, a purge of the database,
//! which follows a deletion a person asked for, is held, as it is while a backup is taken. A restore of the folder that
//! starts meanwhile waits for it, up to SQLite's busy timeout, only when it reads commits from the write-ahead log, and
//! then stops with nothing changed; otherwise the restore puts the database back meanwhile, and the export gives the
//! database as it was when it began. An export that begins while a restore runs gives the database from before the
//! restore or the one put back. The records and the entries are written one at a time as SQLite reads them, so a
//! journal of any length is exported in little memory.
//!
//! It gives every collection and journal the database holds, without naming them. It holds no identity data: the PINs,
//! secrets, tokens of webhooks and sign-ins are in `identity.json`, which the export does not open, and the state
//! database never holds them (F-CFG-6). The node's identifier is in the export: it names the node and grants nothing,
//! and an import needs it to be the same node. Every address in the entries of the rule log is shown as the log shows
//! it, without what grants access to it (NF-OBS-2), and an entry of the rule log that is not JSON is left out. The rest
//! is what the household did: progress, favourites, counters, history, the rule log, the interactions stations blocked.
//! The file is readable by its owner only, as a backup is. It is a copy: what a person deletes from the state
//! afterwards, such as a period of a profile's history (F-STAT-5), stays in it, so old exports are deleted too.

use crate::backup;
use crate::run::STATE_DATABASE;
use jukelet_host::export::{Counted, written};
use jukelet_host::storage::Snapshot;
use std::fs::OpenOptions;
use std::io::{BufWriter, Write};
use std::path::Path;

/// Writes the export of the state folder `state` into the new file `to`, readable by its owner only; a file that is
/// there is never replaced. Returns what to tell the person who asked.
pub fn export(state: &Path, to: &Path) -> Result<Vec<String>, String> {
    let database = state.join(STATE_DATABASE);
    backup::free(to, "an export", "export")?;
    if !database.is_file() {
        return Err(format!(
            "there is no state database '{}': a node keeps its state there when it runs with --state",
            database.display()
        ));
    }
    let snapshot = Snapshot::open(&database).map_err(|error| {
        format!(
            "the state database '{}' cannot be exported: {error}",
            database.display()
        )
    })?;
    let mut counted = Counted::default();
    backup::write_new(to, |partial| {
        let file =
            (OpenOptions::new().write(true).open(partial)).map_err(|error| error.to_string())?;
        let mut out = BufWriter::new(file);
        counted = written(&snapshot, &mut out).map_err(|stopped| stopped.to_string())?;
        out.flush().map_err(|error| error.to_string())
    })?;
    let mut said = vec![format!(
        "The state of '{}' is exported to '{}' as it was at one moment: {} records of {} collections and {} entries of \
         {} journals, readable only by the user who ran this. It holds what the household did, and no identity data \
         and no secret.",
        state.display(),
        to.display(),
        counted.records,
        counted.collections,
        counted.entries,
        counted.journals
    )];
    if counted.left_out > 0 {
        said.push(format!(
            "Entries of the rule log that are not JSON are given as \"left-out\", without their content, as whether \
             they name an address with what grants access to it cannot be told: {} of them.",
            counted.left_out
        ));
    }
    Ok(said)
}
