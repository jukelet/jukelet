//! Watching the files of a configuration (ADR 0005, flow 7, S-25).
//!
//! A [`Watcher`] looks at the layers on disk on a thread of its own and hands on every configuration that
//! differs from the last one it handed on: validated, or with what is wrong with it. Whoever runs the node
//! takes them with [`Watcher::next`] and applies the valid ones; the node's thread reads no file and
//! validates nothing.
//!
//! It looks by reading. Every interval it reads the documents it knows again and compares their text with
//! what it read before; a household's documents are a few small files, which the system keeps in memory. That
//! needs no service of the operating system, so it behaves the same on every platform and on folders that are
//! mounted from elsewhere, where such services often say nothing, and it does not depend on the clock of a
//! file system. A change counts when two looks in a row read the same: an editor that is still writing, or
//! that writes several files, is waited for.
//!
//! Which documents there are is found by walking the folder, and a folder may hold a household's music beside
//! its documents. So the walk is made at every [`WALK`]th look only, and at once when a document it knew
//! cannot be read: a new document is seen a little later than an edit to a known one.

use super::{Diagnostic, Layers, Running};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, TryRecvError};
use std::time::Duration;

/// What the files say after a change: the configuration a node runs, without the packs that fail their checks, or
/// everything that is wrong with them.
pub type Outcome = Result<Running, Vec<Diagnostic>>;

/// What a look found: the documents, or why they cannot be read.
type Found = Result<Layers, Vec<Diagnostic>>;

/// The folder is walked for documents that came or went at every look with this number. Walking a folder
/// with 20,000 other files in 200 folders took 12 ms on an Apple M3 Pro (2026-11-30), a thousand times what
/// reading one known document took; it was not measured on a Raspberry Pi.
pub const WALK: u32 = 20;

/// Watches the files of a configuration until it is dropped.
pub struct Watcher {
    /// What the thread hands on, each with the number of expectations the thread knew of when it looked.
    outcomes: mpsc::Receiver<(u64, Outcome)>,
    /// How many times the watcher was told what the files say ([`Watcher::expect`]).
    told: std::cell::Cell<u64>,
    /// Dropping this end tells the thread to stop at its next look. The thread is not waited for: a look that
    /// hangs on a file system which no longer answers must not keep the program from ending.
    _stop: mpsc::Sender<()>,
    /// Whether it was said that the thread is gone.
    gone: std::cell::Cell<bool>,
    /// What the files are known to say now, for [`Watcher::expect`].
    expected: mpsc::Sender<Layers>,
}

/// The folders that were passed over when these layers were found.
fn passed_over(found: &Found) -> Vec<String> {
    found
        .as_ref()
        .map(|layers| layers.passed_over().to_vec())
        .unwrap_or_default()
}

/// A diagnostic about the watching itself, which is in no document.
fn trouble(message: &str) -> Vec<Diagnostic> {
    vec![Diagnostic {
        layer: None,
        file: None,
        position: None,
        path: None,
        message: message.into(),
    }]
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
        Self::start_with_packs(files, managed, None, interval, running)
    }

    /// Starts watching as [`Watcher::start`] does, and the layer `packs` in the folder `packs` too
    /// ([`Layers::read_with_packs`]): a pack that comes, goes or changes is a change like an edit of a file.
    pub fn start_with_packs(
        files: PathBuf,
        managed: Option<PathBuf>,
        packs: Option<PathBuf>,
        interval: Duration,
        running: Layers,
    ) -> Self {
        let mut documents = None;
        let mut looks = 0;
        Self::spawn(interval, running, move |walk| {
            looks += 1;
            let walked = match documents.take() {
                Some(known) if looks % WALK != 0 && !walk => known,
                _ => Layers::find(&files, managed.as_deref(), packs.as_deref())?,
            };
            let found = Layers::load(&walked, managed.as_deref());
            // After a document that cannot be read, the next look walks again: it may have been removed.
            documents = found.is_ok().then_some(walked);
            found
        })
    }

    /// Watches what `look` finds. A look is told when it has to find the documents anew instead of reading
    /// those it knows: after the program changed the configuration itself, which it did on a fresh walk.
    fn spawn(
        interval: Duration,
        running: Layers,
        mut look: impl FnMut(bool) -> Found + Send + 'static,
    ) -> Self {
        let (hand_on, outcomes) = mpsc::channel();
        let (stop, stopped) = mpsc::channel::<()>();
        let (expected, expects) = mpsc::channel::<Layers>();
        std::thread::spawn(move || {
            // What was last handed on, or was running at the start, and what the look before this one found.
            let mut handled: Found = Ok(running);
            let mut before = handled.clone();
            // The folders that were passed over in the configuration the node runs.
            let mut passed_over = passed_over(&handled);
            // How many expectations this thread has taken in.
            let mut known = 0;
            // Nothing is ever sent on this channel: it ends the wait when the watcher is dropped.
            while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(interval) {
                // A fault of the program while it reads one state of the files must not end the watching:
                // it is reported like a configuration that is not valid, and the next change is looked at.
                let looked = catch_unwind(AssertUnwindSafe(|| {
                    // What the program wrote itself and applied already is no change to hand on.
                    let mut walk = false;
                    while let Ok(layers) = expects.try_recv() {
                        handled = Ok(layers);
                        passed_over = self::passed_over(&handled);
                        known += 1;
                        walk = true;
                    }
                    let found = look(walk);
                    let settled = found == before;
                    before = found;
                    if !settled || before == handled {
                        return None;
                    }
                    handled = before.clone();
                    // A folder that could be read when the node took its configuration and cannot be now
                    // would take its documents out of the configuration without a word. That is no edit:
                    // the node keeps what it runs until the folder can be read again.
                    let lost: Vec<Diagnostic> = (self::passed_over(&handled).iter())
                        .filter(|line| !passed_over.contains(line))
                        .flat_map(|line| {
                            trouble(&format!(
                                "{line}; the documents in it were part of the configuration, which is kept \
                                 as it runs until the folder can be read again"
                            ))
                        })
                        .collect();
                    if !lost.is_empty() {
                        return Some(Err(lost));
                    }
                    let outcome = handled.clone().and_then(|layers| layers.running());
                    if outcome.is_ok() {
                        passed_over = self::passed_over(&handled);
                    }
                    Some(outcome)
                }));
                let outcome = match looked {
                    Ok(None) => continue,
                    Ok(Some(outcome)) => outcome,
                    Err(_) => Err(trouble(
                        "the configuration could not be read because of a fault in the program; it is looked \
                         at again when a file changes",
                    )),
                };
                if hand_on.send((known, outcome)).is_err() {
                    return;
                }
            }
        });
        Watcher {
            outcomes,
            told: 0.into(),
            _stop: stop,
            gone: false.into(),
            expected,
        }
    }

    /// Tells the watcher what the files say now, after the program changed one of them itself and applied
    /// the result: the watcher then finds nothing new in it. What the watcher found before it knew of this,
    /// also in a look that is under way, is older than the program's change and is not handed on any more;
    /// if the files say something else again, a later look finds that.
    pub fn expect(&self, layers: Layers) {
        self.told.set(self.told.get() + 1);
        // A watcher whose thread is gone says so in `next`.
        let _ = self.expected.send(layers);
    }

    /// The next changed configuration, if the files changed since the last one; it does not wait. If the
    /// watching has ended by itself, that is said once, as a problem.
    pub fn next(&self) -> Option<Outcome> {
        loop {
            match self.outcomes.try_recv() {
                // Found before the thread knew what the program wrote: applying it would undo that.
                Ok((known, _)) if known < self.told.get() => continue,
                Ok((_, outcome)) => return Some(outcome),
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => break,
            }
        }
        match self.gone.replace(true) {
            true => None,
            false => Some(Err(trouble(
                "the configuration files are no longer watched; changes apply after a restart",
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Found, Watcher};
    use crate::config::Layers;
    use jukelet_core::config::layers::Layer;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    const INTERVAL: Duration = Duration::from_millis(5);

    fn household(label: &str) -> Found {
        let text = format!(
            "schema: 1\noutputs: {{ browser: {{ plugin: simulated-output }} }}\n\
             stations: {{ demo: {{ output: browser/tab, default-profile: family }} }}\n\
             profiles: {{ family: {{ name: Family, home: stories }} }}\n\
             screens: {{ stories: {{ name: Stories, placements: {{ sam: {{ label: {label} }} }} }} }}\n"
        );
        Ok(Layers::new().with(Layer::Files, "home.yaml", text))
    }

    /// A watcher whose looks find these states one after the other, and the last one from then on. `None`
    /// is a look at which the program has a fault.
    fn scripted(running: Found, looks: Vec<Option<Found>>) -> (Watcher, Arc<Mutex<usize>>) {
        let done = Arc::new(Mutex::new(0));
        let (count, mut looks) = (done.clone(), VecDeque::from(looks));
        let watcher = Watcher::spawn(INTERVAL, running.unwrap(), move |_walk| {
            *count.lock().unwrap() += 1;
            let found = if looks.len() > 1 {
                looks.pop_front().unwrap()
            } else {
                looks[0].clone()
            };
            found.unwrap_or_else(|| panic!("a fault while reading"))
        });
        (watcher, done)
    }

    /// Everything the watcher hands on until it has looked more than `looks` times.
    fn handed_on(watcher: &Watcher, done: &Arc<Mutex<usize>>, looks: usize) -> Vec<String> {
        let until = Instant::now() + Duration::from_secs(10);
        let mut labels = Vec::new();
        loop {
            let looked = *done.lock().unwrap();
            while let Some(outcome) = watcher.next() {
                labels.push(match outcome {
                    Ok(running) => running.config.screens.values().next().unwrap().placements()[0]
                        .label
                        .clone(),
                    Err(problems) => format!("problem: {}", problems[0]),
                });
            }
            if looked > looks {
                return labels;
            }
            assert!(Instant::now() < until, "the watcher stopped looking");
            std::thread::sleep(INTERVAL);
        }
    }

    #[test]
    fn a_state_that_is_read_once_is_not_handed_on() {
        // An editor writes the file in pieces: every look reads something else until it is done.
        let broken: Found =
            Ok(Layers::new().with(Layer::Files, "home.yaml", "schema: 1\nscreens: ["));
        let looks = vec![
            Some(household("Half")),
            Some(broken),
            Some(household("Almost")),
            Some(household("Done")),
        ];
        let (watcher, done) = scripted(household("Start"), looks);
        assert_eq!(handed_on(&watcher, &done, 8), ["Done"]);
    }

    #[test]
    fn a_change_and_the_way_back_are_each_handed_on_once() {
        let looks = vec![
            Some(household("Start")),
            Some(household("Start")),
            Some(household("New")),
            Some(household("New")),
            Some(household("New")),
            Some(household("Start")),
        ];
        let (watcher, done) = scripted(household("Start"), looks);
        assert_eq!(handed_on(&watcher, &done, 10), ["New", "Start"]);
    }

    #[test]
    fn what_the_program_wrote_itself_is_not_handed_on() {
        // The program wrote the file and says so before the watcher looks again.
        let (watcher, done) = scripted(household("Start"), vec![Some(household("Written"))]);
        watcher.expect(household("Written").unwrap());
        assert_eq!(handed_on(&watcher, &done, 8), [] as [&str; 0]);
    }

    /// What the watcher found before it was told of the program's own change would undo that change.
    #[test]
    fn what_was_found_before_the_program_s_change_is_not_handed_on() {
        // The maker's edit is found and waits to be taken; then the program changes the configuration itself.
        let looks = vec![
            Some(household("Maker")),
            Some(household("Maker")),
            Some(household("Both")),
        ];
        let (watcher, done) = scripted(household("Start"), looks);
        let until = Instant::now() + Duration::from_secs(10);
        while *done.lock().unwrap() < 3 {
            assert!(Instant::now() < until);
            std::thread::sleep(INTERVAL);
        }
        watcher.expect(household("Both").unwrap());
        assert_eq!(handed_on(&watcher, &done, 12), [] as [&str; 0]);
    }

    /// After the program's own change the next look finds the documents anew.
    #[test]
    fn a_look_after_the_program_s_change_walks_again() {
        let walks = Arc::new(Mutex::new(Vec::new()));
        let seen = walks.clone();
        let watcher = Watcher::spawn(INTERVAL, household("Start").unwrap(), move |walk| {
            seen.lock().unwrap().push(walk);
            household("Start")
        });
        let looked = |count: usize| {
            let until = Instant::now() + Duration::from_secs(10);
            while walks.lock().unwrap().len() < count {
                assert!(Instant::now() < until);
                std::thread::sleep(INTERVAL);
            }
        };
        looked(2);
        watcher.expect(household("Start").unwrap());
        let before = walks.lock().unwrap().len();
        looked(before + 3);
        let walks = walks.lock().unwrap();
        assert!(walks[..before.min(2)].iter().all(|walk| !walk));
        assert_eq!(
            walks[before..].iter().filter(|walk| **walk).count(),
            1,
            "{walks:?}"
        );
    }

    /// A folder that could be read and no longer can would take its documents out of the configuration
    /// without a word: that is reported, and no configuration is handed on until it can be read again.
    #[test]
    fn a_configuration_that_lost_a_folder_is_not_handed_on() {
        let without = |label: &str| {
            let mut layers = household(label).unwrap();
            layers.passed_over =
                vec!["home.d/kids: the folder cannot be read and is passed over: denied".into()];
            Ok(layers)
        };
        let looks = vec![
            Some(without("Start")),
            Some(without("Start")),
            // The maker edits another document while the folder is still out of reach.
            Some(without("Edited")),
            Some(without("Edited")),
            Some(household("Edited")),
        ];
        let (watcher, done) = scripted(household("Start"), looks);
        let handed = handed_on(&watcher, &done, 12);
        assert_eq!(handed.len(), 3, "{handed:?}");
        assert!(
            handed[0].starts_with("problem: home.d/kids: the folder cannot be read"),
            "{handed:?}"
        );
        assert!(
            handed[0].contains("kept as it runs until the folder can be read again"),
            "{handed:?}"
        );
        assert_eq!(
            handed[1], handed[0],
            "the edit does not let the smaller configuration through"
        );
        assert_eq!(handed[2], "Edited");

        // A folder that was passed over when the node started is no news.
        let (watcher, done) = scripted(without("Start"), vec![Some(without("Edited"))]);
        assert_eq!(handed_on(&watcher, &done, 8), ["Edited"]);
    }

    #[test]
    fn a_fault_while_reading_is_reported_and_the_watching_goes_on() {
        let looks = vec![None, None, Some(household("After"))];
        let (watcher, done) = scripted(household("Start"), looks);
        let handed = handed_on(&watcher, &done, 8);
        assert_eq!(handed.len(), 3, "{handed:?}");
        assert!(handed[0].contains("a fault in the program") && handed[1] == handed[0]);
        assert_eq!(handed[2], "After");
    }

    #[test]
    fn a_watcher_whose_thread_is_gone_says_so_once() {
        let (watcher, _) = scripted(household("Start"), vec![Some(household("Start"))]);
        // The thread ends when it finds nobody to hand on to; here its end is made by hand.
        let (_, outcomes) = std::sync::mpsc::channel::<(u64, super::Outcome)>();
        let watcher = Watcher {
            outcomes,
            ..watcher
        };
        let said = watcher.next().unwrap().unwrap_err();
        assert!(
            said[0].to_string().contains("no longer watched"),
            "{}",
            said[0]
        );
        assert!(watcher.next().is_none());
    }
}
