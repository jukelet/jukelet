//! The cost of a call of a plugin instance on a thread of its own (ADR 0042), against a direct call of the same
//! instance.
//!
//! An instance of a surface that does nothing is called 100,000 times directly, on this thread, and 100,000 times
//! through [`Apart`]: the call goes to the instance's thread, which answers on a channel of its own, and this thread
//! waits for the answer within the deadline. Beside them, 100,000 bare round trips to a thread and back over two
//! channels made once show what the hop costs without the call's own channel and job. Each is timed alone. It reports
//! the median, the 95th and 99th percentile and the longest, in microseconds. No budget is checked: the cost adds to
//! every call the node makes of a plugin, and the press-feedback benchmark shows what it comes to there.
//!
//! ```sh
//! cargo bench -p jukelet-host --bench plugin_calls
//! ```

use jukelet_host::node::{Apart, Fuse};
use jukelet_plugin_api::surface::{Device, Image, Surface};
use jukelet_plugin_api::types::Error;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const CALLS: usize = 100_000;

/// Calls made before those that are timed, so that both ways start warm.
const WARM_UP: usize = 1_000;

/// A surface without devices, whose calls return at once.
struct Idle;

impl Surface for Idle {
    fn devices(&mut self) -> Result<Vec<Device>, Error> {
        Ok(Vec::new())
    }

    fn set_key_image(&mut self, _: String, _: u8, _: u8, _: Image) -> Result<(), Error> {
        Ok(())
    }

    fn clear(&mut self, _: String) -> Result<(), Error> {
        Ok(())
    }

    fn set_brightness(&mut self, _: String, _: u8) -> Result<(), Error> {
        Ok(())
    }
}

/// The time of each of [`CALLS`] calls of `surface`, after [`WARM_UP`] calls that are not timed.
fn timed(surface: &mut dyn Surface) -> Vec<Duration> {
    let mut call = || {
        surface
            .set_brightness("deck".into(), 50)
            .expect("the call is answered")
    };
    (0..WARM_UP).for_each(|_| call());
    (0..CALLS)
        .map(|_| {
            let begun = Instant::now();
            call();
            begun.elapsed()
        })
        .collect()
}

/// The time of each of [`CALLS`] round trips to a thread and back, after [`WARM_UP`] that are not timed.
fn bare() -> Vec<Duration> {
    let (to, there) = mpsc::channel::<()>();
    let (from, back) = mpsc::channel::<()>();
    let thread = std::thread::spawn(move || {
        while there.recv().is_ok() {
            let _ = from.send(());
        }
    });
    let trip = || {
        to.send(()).expect("the thread runs");
        back.recv().expect("the thread answers");
    };
    (0..WARM_UP).for_each(|_| trip());
    let times = (0..CALLS)
        .map(|_| {
            let begun = Instant::now();
            trip();
            begun.elapsed()
        })
        .collect();
    drop(to);
    thread.join().expect("the thread ends");
    times
}

/// The value below which `percent` of 100 samples are.
fn percentile(samples: &[Duration], percent: usize) -> Duration {
    samples[(samples.len() * percent).div_ceil(100).saturating_sub(1)]
}

fn microseconds(duration: Duration) -> String {
    format!("{:.2}", duration.as_secs_f64() * 1e6)
}

fn main() {
    let mut direct = timed(&mut Idle);
    let fuse = Fuse::default();
    let mut apart = Apart::make(&fuse, || Ok(Box::new(Idle))).expect("the instance is made");
    let mut through = timed(&mut apart);
    assert!(!fuse.blown(), "every call was answered in time");
    let mut trips = bare();

    println!("### A call of a plugin instance\n");
    println!(
        "`surface.set-brightness` of an instance that does nothing, and a bare round trip to a thread; times in \
         microseconds.\n"
    );
    println!("| Call | Calls | p50 | p95 | p99 | max |");
    println!("|---|---|---|---|---|---|");
    for (way, times) in [
        ("direct", &mut direct),
        ("on its own thread", &mut through),
        ("bare round trip", &mut trips),
    ] {
        times.sort();
        println!(
            "| {way} | {} | {} | {} | {} | {} |",
            times.len(),
            microseconds(percentile(times, 50)),
            microseconds(percentile(times, 95)),
            microseconds(percentile(times, 99)),
            microseconds(*times.last().expect("there are samples")),
        );
    }
}
