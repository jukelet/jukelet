//! Watching the files of a configuration (ADR 0005, flow 7, S-25).
//!
//! A [`Watcher`] looks at the layers on disk on a thread of its own and hands on every configuration that
//! differs from the last one it handed on: validated, or with what is wrong with it. Whoever runs the node
//! takes them with [`Watcher::next`] and applies the valid ones; the node's thread reads no file and
//! validates nothing.
//!
//! It looks by reading. Every interval it reads all documents again and compares their text with what it read
//! before; a household's documents are a few small files, which the system keeps in memory. That needs no
//! service of the operating system, so it behaves the same on every platform and on folders that are mounted
//! from elsewhere, where such services often say nothing, and it does not depend on the clock of a file
//! system. A change counts when two looks in a row read the same: an editor that is still writing, or that
//! writes several files, is waited for.

use super::{Diagnostic, Layers};
use jukelet_core::config::Config;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::Duration;

/// What the files say after a change: a configuration, or everything that is wrong with them.
pub type Outcome = Result<Config, Vec<Diagnostic>>;

/// What a look found: the documents, or why they cannot be read.
type Found = Result<Layers, Vec<Diagnostic>>;

/// Watches the files of a configuration until it is dropped.
pub struct Watcher {
    outcomes: mpsc::Receiver<Outcome>,
    /// Dropping this end tells the thread to stop.
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Watcher {
    /// Starts watching the layers [`Layers::read`] reads from `files` and `managed`, looking once every
    /// `interval`. `running` is what was read when the node started: only what differs from it is handed on.
    pub fn start(
        files: PathBuf,
        managed: Option<PathBuf>,
        interval: Duration,
        running: Layers,
    ) -> Self {
        let (hand_on, outcomes) = mpsc::channel();
        let (stop, stopped) = mpsc::channel::<()>();
        let thread = std::thread::spawn(move || {
            // What was last handed on, or was running at the start, and what the look before this one found.
            let mut handled: Found = Ok(running);
            let mut before = handled.clone();
            // Nothing is ever sent on this channel: it ends the wait when the watcher is dropped.
            while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(interval) {
                let found = Layers::read(&files, managed.as_deref());
                let settled = found == before;
                before = found;
                if !settled || before == handled {
                    continue;
                }
                handled = before.clone();
                let outcome = handled.clone().and_then(|layers| layers.config());
                if hand_on.send(outcome).is_err() {
                    return;
                }
            }
        });
        Watcher {
            outcomes,
            stop: Some(stop),
            thread: Some(thread),
        }
    }

    /// The next changed configuration, if the files changed since the last one; it does not wait.
    pub fn next(&self) -> Option<Outcome> {
        self.outcomes.try_recv().ok()
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
