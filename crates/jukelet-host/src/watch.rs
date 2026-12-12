//! Which plugin call holds the node's thread (F-PLG-4, ADR 0004).
//!
//! The node calls its linked plugins on its own thread, one call at a time. A call that does not return holds every
//! press, every device and every request of the API with it, and nothing can end it from outside the thread. What
//! another thread can do is name it: the node's thread notes in a [`Watch`] each plugin call it is in, with the
//! instance and the call by its name in the contract, also as it makes an instance or lets one go, and in what the
//! program keeps of sign-ins, which may call plugins. A watchdog on a thread of its own ([`watchdog`]) says in the
//! log which call holds the node once it has for [`STALL`], and when it returns. The server says it too, to a request
//! that the node did not answer in time.
//!
//! Only a thread that is watched notes its calls ([`Watch::watch_this_thread`]): a node that a test or a benchmark
//! drives itself costs nothing more.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long a plugin call holds the node before the watchdog names it: ten times the time a press may take to show
/// (the press feedback budget, 100 ms), so that a call that holds presses back is named and an ordinary one is not.
pub const STALL: Duration = Duration::from_secs(1);

/// How often the watchdog looks.
const LOOK: Duration = Duration::from_millis(100);

/// The plugin call that the node's thread is in, if any, shared with the threads that watch it.
#[derive(Clone, Default)]
pub struct Watch(Arc<Mutex<Option<UnderWay>>>);

/// A plugin call under way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnderWay {
    /// The instance, as the log names it: `output 'speakers' (plugin 'simulated-output')`.
    pub what: Arc<str>,
    /// The call, by its name in the contract (`output.play`), as the program names its own (`poll`), `making` while
    /// the instance is made, or `drop` while it is let go.
    pub call: &'static str,
    /// When it began.
    pub since: Instant,
}

thread_local! {
    /// The watch of the node that runs on this thread, if something watches it.
    static WATCHED: RefCell<Option<Watch>> = const { RefCell::new(None) };
}

impl Watch {
    /// Has the plugin calls made on this thread from now on noted in this watch. The thread that runs a node does this
    /// before it makes the node, so that making its plugins is watched too.
    pub fn watch_this_thread(&self) {
        WATCHED.with(|watched| *watched.borrow_mut() = Some(self.clone()));
    }

    /// The call under way now, if the node is in one.
    pub fn under_way(&self) -> Option<UnderWay> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Notes `under_way` as the call under way, and says which was before.
    fn set(&self, under_way: Option<UnderWay>) -> Option<UnderWay> {
        let mut noted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::replace(&mut *noted, under_way)
    }
}

/// Runs `run`, the call `call` of the instance `what`, noted as under way while it runs if this thread is watched. The
/// call it was made in, if any, is noted again after it, also when `run` panics.
pub(crate) fn during<R>(what: &Arc<str>, call: &'static str, run: impl FnOnce() -> R) -> R {
    let Some(watch) = WATCHED.with(|watched| watched.borrow().clone()) else {
        return run();
    };
    let under_way = UnderWay {
        what: what.clone(),
        call,
        since: Instant::now(),
    };
    let before = watch.set(Some(under_way));
    let _after = Restore(watch, before);
    run()
}

/// Notes again, as it is dropped, the call that was under way before.
struct Restore(Watch, Option<UnderWay>);

impl Drop for Restore {
    fn drop(&mut self) {
        self.0.set(self.1.take());
    }
}

/// What a call that has held the node for `waited` is called in the log and in an answer of the API.
pub fn holding(under_way: &UnderWay, waited: Duration) -> String {
    let what = match &*under_way.what {
        "" => "a plugin",
        what => what,
    };
    format!(
        "the node has waited {} for {what} in {}",
        seconds(waited),
        under_way.call
    )
}

/// A time to the nearest second, at least one.
fn seconds(time: Duration) -> String {
    format!("{} s", ((time.as_millis() + 500) / 1000).max(1))
}

/// Where the watchdog's lines go: the program's log, as [`say_with`] set it, or standard error.
static SAY: OnceLock<fn(&str)> = OnceLock::new();

/// Has the watchdog's lines written with `say`, as the program writes its log; set once, before a node is watched.
/// Without it, they go to standard error.
pub fn say_with(say: fn(&str)) {
    let _ = SAY.set(say);
}

fn say(line: &str) {
    match SAY.get() {
        Some(say) => say(line),
        None => eprintln!("{line}"),
    }
}

/// Watches the node of `watch` from a thread of its own until `ended` is set, and says in the log each plugin call
/// that holds the node for [`STALL`] or longer, once, and once more when it returns.
pub fn watchdog(watch: Watch, ended: Arc<AtomicBool>) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let mut said: Option<UnderWay> = None;
        loop {
            let now = watch.under_way();
            if let Some(held) = said.take_if(|held| now.as_ref() != Some(held)) {
                // Seen within a look of its return.
                say(&format!(
                    "{}; it returned after about {}, and the node goes on",
                    holding(&held, held.since.elapsed()),
                    seconds(held.since.elapsed())
                ));
            }
            if let Some(now) = now.filter(|now| said.is_none() && now.since.elapsed() >= STALL) {
                say(&format!(
                    "{}: until it returns, the node takes no press, tells its devices nothing and answers no \
                     request of the API",
                    holding(&now, now.since.elapsed())
                ));
                said = Some(now);
            }
            if ended.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(LOOK);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(what: &str) -> Arc<str> {
        Arc::from(what)
    }

    #[test]
    fn a_call_on_a_watched_thread_is_under_way_while_it_runs() {
        let watch = Watch::default();
        let seen = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    watch.watch_this_thread();
                    during(&named("output 'speakers'"), "output.play", || {
                        let inner = during(&named("source 'radio'"), "source.get", || {
                            watch.under_way().map(|under_way| under_way.call)
                        });
                        (inner, watch.under_way().map(|under_way| under_way.call))
                    })
                })
                .join()
                .unwrap()
        });
        assert_eq!(seen, (Some("source.get"), Some("output.play")));
        assert_eq!(watch.under_way(), None);
    }

    #[test]
    fn a_call_that_panics_is_no_longer_under_way() {
        let watch = Watch::default();
        let joined = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    watch.watch_this_thread();
                    std::panic::catch_unwind(|| {
                        during(&named("surface 'deck'"), "surface.clear", || panic!("dark"))
                    })
                })
                .join()
                .unwrap()
        });
        assert!(joined.is_err());
        assert_eq!(watch.under_way(), None);
    }

    #[test]
    fn a_thread_that_is_not_watched_notes_nothing() {
        let watch = Watch::default();
        assert_eq!(during(&named("source 'radio'"), "source.get", || 3), 3);
        assert_eq!(watch.under_way(), None);
    }

    #[test]
    fn a_call_that_holds_the_node_is_named_with_its_instance() {
        let under_way = UnderWay {
            what: named("output 'speakers' (plugin 'simulated-output')"),
            call: "output.play",
            since: Instant::now(),
        };
        assert_eq!(
            holding(&under_way, Duration::from_millis(6400)),
            "the node has waited 6 s for output 'speakers' (plugin 'simulated-output') in output.play"
        );
        let unnamed = UnderWay {
            what: named(""),
            ..under_way
        };
        assert_eq!(
            holding(&unnamed, Duration::from_millis(300)),
            "the node has waited 1 s for a plugin in output.play"
        );
    }
}
