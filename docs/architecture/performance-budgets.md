# Jukelet – Performance budgets

> Version 0.1 (draft, 2026-11-29). Required by NF-PERF-1: budgets per platform variant and how they are measured
> in CI. The numbers for Full on a Raspberry Pi 4 come from the requirement; the others are proposals to be
> confirmed by the first measurements, and are marked as such.

## 1. What is measured

All latencies are measured inside the node, from the moment the input reaches the core to the moment the last
effect leaves it. Device transfer time (USB image upload) and service response time are reported separately,
because the node cannot change them.

| Metric | Start | End |
|---|---|---|
| **Press feedback** | Key event received from the surface driver | Feedback tile image handed to the surface driver |
| **Screen transition, warm** | Key event that navigates | All tiles of the new screen handed to the driver, cache warm |
| **Screen transition, cold** | As above, cache cold | Labels and placeholders for all tiles handed to the driver |
| **Command accept** | Command received by the gate | Play effect sent to the output plugin |
| **Tile render** | Tile description ready | Pixels ready (one tile, cache miss) |
| **Configuration apply** | Change set received | Affected screens handed to drivers |
| **Start-up** | Process start | First screen on a connected surface |
| **Idle resources** | – | Resident memory and CPU with one surface, one output, nothing playing |
| **State writes** | – | Bytes written to the state store per hour while playing |

## 2. Budgets

Values are the 95th percentile unless stated.

| Metric | Full (Raspberry Pi 4) | Lite (Zero 2 W) – proposed | Embedded (ESP32-P4) – proposed |
|---|---|---|---|
| Press feedback | 100 ms (required); target 30 ms | 100 ms | 100 ms |
| Screen transition, warm | 300 ms (required) for 32 tiles | 500 ms for 15 tiles | 500 ms for 15 tiles |
| Screen transition, cold (labels) | 300 ms | 500 ms | 800 ms |
| Command accept | 50 ms | 100 ms | 100 ms |
| Tile render, 96 px | 5 ms | 15 ms | 40 ms |
| Configuration apply (one placement) | 500 ms | 1 s | 2 s |
| Start-up | 5 s | 15 s | 5 s |
| Idle memory | 150 MB | 80 MB | within internal RAM plus 8 MB of PSRAM |
| Idle CPU | 2 % of one core | 5 % | – |
| State writes while playing | 1 MB per hour | 1 MB per hour | 100 KB per hour |

Notes:

- The prototype rendered a 96-pixel tile in 0.5–1.2 ms on a laptop; the Raspberry Pi 4 budget leaves a wide
  margin, and a 32-tile screen fits the warm budget even without the tile cache.
- Uploading 32 images to a Stream Deck XL over USB is outside these budgets and has no published figure
  (checked 2026-11-29); it is measured in the hardware pipeline and is one of the checks of ADR 0002. If it alone
  exceeds 300 ms, the transition sends changed tiles first and the budget is restated for the user-visible
  result.
- Time until sound is audible depends on the output and the service; the node's part is "command accept". The
  hourglass covers the rest, with a timeout per output.

## 3. Measurement in CI

- **Benchmark scenarios** run the real core with simulated surfaces, outputs and sources that answer instantly:
  press feedback, warm and cold transitions on 6-, 15- and 32-key geometries with the demo library, configuration
  apply, start-up. The host emits a span per effect (NF-OBS-1), and the benchmark reads the spans.
- **Where they run**:
  - on every pull request on the hosted x86_64 runners, compared against the main branch on the same runner;
    a regression above a threshold (proposed 15 %) fails the check;
  - nightly on a self-hosted Raspberry Pi 4 and a Raspberry Pi Zero 2 W, against the absolute budgets above; a
    breach opens an issue and blocks the next release;
  - Embedded budgets are measured when the firmware exists; until then the render and layout benchmarks run under
    an instruction-count tool as a trend indicator.
- **Hardware pipeline**: device transfer times, time to audible on the reference speaker, and the end-to-end press
  feedback measured at the device, on the project's own devices, before each release.
- **Soak test** (NF-REL-1): a simulated household runs for 72 hours in CI weekly and continuously on a reference
  device; memory growth, handle counts and write volume are tracked.
- Results are published with each release so that budgets can be tightened on evidence.

### What exists so far (milestone M0)

- `crates/jukelet-host/benches/press_feedback.rs` measures **press feedback** and **command accept** on the real
  node (configuration, core, renderer) with simulated devices, on 6-, 15- and 32-key grids, with the tile cache
  warm and cold. The pressed key is the last of a full screen, because the node still sends a whole page when one
  tile changes.
- Since milestone 0.1 it also measures **configuration apply** for one placement: a configuration in which the
  last placement of a full screen has another label, from the node being handed it (`Node::apply`) to the screen
  being handed to the surface, with the label drawn before (warm) and never (cold). Reading the documents from
  disk, merging and validating them is not in the measurement. On an Apple M3 Pro on 2026-11-30 the 95th
  percentiles were 0.02 to 0.05 ms warm and 0.10 to 0.17 ms cold; nothing was measured on a Raspberry Pi.
- Since milestone 0.1 (row B1) it also measures the **screen transition**: a press on a placement that opens
  another screen of a full grid, or on "back", to the last tile of that screen being handed to the surface,
  between two screens drawn before (warm) and on the first opening of a screen (cold). On an Apple M3 Pro on
  2026-11-30 the 95th percentiles were 0.009 to 0.028 ms warm and 0.51 to 3.5 ms cold; nothing was measured on a
  Raspberry Pi. Cold here means tiles never drawn; there is no artwork to load yet, so "labels first" of the cold
  budget is not separate from the whole screen.
- Since milestone 0.1 (row B4) it also measures the screen transition to a screen whose tiles show pictures from PNG
  files of 640 × 480 pixels, warm and cold, where cold is a screen never drawn whose pictures the image service has
  read: the most a transition does on the node's thread with pictures. A picture is read and decoded on a thread of
  its own and its tile shows what stands in for it until then, so "labels and placeholders first" of the cold budget
  is that path, and costs what an emoji does. Beside the budgets it reports how long the service takes from a
  node's start until the pictures of every screen are read and drawn. On an Apple M3 Pro on 2026-11-30, three runs,
  95th percentiles: the transition to pictures 0.006 to 0.044 ms warm and 0.67 to 1.0, 1.6 to 2.4 and 5.1 to 5.8 ms
  cold on 6, 15 and 32 keys (one run 14.7 ms on 32), against 0.42 to 0.68, 1.1 to 1.6 and 3.9 to 5.0 ms for the
  screen with emoji in the same runs; reading 5, 14 and 31 pictures took 15 to 16, 42 to 44 and 92 to 103 ms at the
  median, about 3 ms a picture. Nothing was measured on a Raspberry Pi, where decoding is expected to be several
  times slower; no budget covers the time until pictures arrive.
- Since milestone 0.3 (row E3 of `plan-0.3.md`) it also measures the **transition to a node of a source's tree**: a
  press on a placement that explores a folder of 500 stories of the simulated source, to the last tile of the node's
  screen being handed to the surface. The node lists the source's first page, 100 entries, on its own thread before the
  screen is drawn, and the next one only when a surface comes near it, so the cold budget covers one page of an
  in-process tree; a tree that answers over the network answers `timeout` first, and its node is drawn when the answer
  comes, or at once from the cache if it was listed before (D117). Warm is into the node and back, its tiles drawn
  before; cold the first opening on a new node. On an Apple M3 Pro on 2026-12-04 the 95th percentiles were 0.15 to 0.18
  ms warm and 0.59, 1.5 and 5.5 ms cold on 6, 15 and 32 keys; nothing was measured on a Raspberry Pi.
- Since milestone 0.2 (row C1 of `plan-0.2.md`) `crates/jukelet-core/benches/behaviours.rs` measures the **behaviour
  cascade** (ADR 0010) on a full screen: four behaviours resolved for each of 32 placements for one profile, in a
  configuration that sets every behaviour at every rung the context reaches, for that profile and another, on 20 screens
  and 640 items. The cascade has no budget of its own; the run fails above the warm transition's, which the whole
  transition has to fit in, so it catches only a regression of several orders of magnitude. On an Apple M3 Pro on
  2026-12-01 the 95th percentiles were 0.03 ms for the values alone and 0.09 ms for the values with the places they come
  from; nothing was measured on a Raspberry Pi. Since row C2 every tile of an item resolves `core.label` and
  `core.icon`, and the screens are laid out without the items hidden for the active profile. The press-feedback
  benchmark therefore goes through the cascade too, but over a configuration that sets no value, where every lookup
  misses at once; its 95th percentiles stayed where they were on 2026-12-01 (press feedback 0.005 to 0.029 ms warm, warm
  transitions 0.006 to 0.031 ms). What values cost is what the cascade's own benchmark measures.
- Since milestone 0.5 `crates/jukelet-host/benches/history.rs` measures **an answer of `history.list`** (F-STAT-4),
  which runs on the node's thread, so that a press coming meanwhile waits for it. It reads a year of a profile's history
  in a database file, 365 days of 20 plays or 14,600 entries. It measures the first page, a page in the middle, the
  year's last day asked for from the start before the node has folded the year into its day index, and the most an
  answer reads: 1,000 entries for starts and 500 more for ends. The answer has no budget of its own; the run fails if
  its 95th percentile exceeds that of press feedback. On an Apple M3 Pro on 2026-12-12, over three runs, the 95th
  percentiles were 0.21 to 0.45 ms for the first page, 0.20 to 0.21 ms in the middle, 0.77 to 1.7 ms for the last day
  from the start and 1.7 to 3.4 ms for the most an answer reads. Reading the whole year took 74 answers and 17 to 18 ms
  in all, and reaching its last day from the start 15 answers and 11 to 18 ms; the node takes presses between answers.
  Nothing was measured on a Raspberry Pi.
- The same benchmark measures **keeping the history** (F-STAT-5, NF-PRIV-1, ADR 0017), which runs on the node's thread
  too, ten times over a new database file of the year with 1,200 days of totals, each the largest record of a day, one
  that names 100 items, artists and series (18.9 kB): once the node has folded the year into its totals, which a trim
  waits for, the ticks at which it trims the plays to the 90 days it keeps by default and the totals to 180 days, a step
  of at most 1,000 entries and of at most 1,000 days' totals and 256 KiB of them a tick; the parts of `history.delete`,
  each reading at most 1,000 entries, for a day and then for the whole history, with their totals; and the purge the
  deletions owe. Steps and parts have no budget of their own; the run fails if their 95th percentile exceeds that of
  press feedback. The purge has none: the node purges only when nothing sounds and no key moved for 30 seconds, and a
  press that comes during it waits. On an Apple M3 Pro on 2026-12-12, over three runs, the 95th percentiles were 5.6 to
  6.2 ms for a tick that trims (at most 13.5 ms), 1.2 to 1.4 ms for a part of a deletion of a day and 6.0 to 6.6 ms for
  a part of a deletion of a whole history (at most 17.4 ms); the purge of the 35.6 MB file, most of it erased, took 4.4
  to 5.4 ms at the median and at most 5.9 ms. With a step of up to 1,000 of these days, before the bound in bytes, a
  tick that trims took 94 ms at the 95th percentile and up to 148 ms (one run). A purge writes again what the database
  holds, so it takes longer the more the database keeps; how long it takes on a Raspberry Pi, which sets the size above
  which a node purges only when it starts, was not measured.
- The same benchmark measures **the totals of history** (F-STAT-3), which the node makes on its thread too: every tick
  at which it folds the year from the start, a step of at most 1,000 entries a tick, five times over; the tick at which
  it folds ten plays recorded since the last fold, as it folds every quarter of an hour; and the answer for the year's
  last day once the day index begins it at that day's first play. The steps have no budget of their own; the run fails
  if their 95th percentile exceeds that of press feedback. On an Apple M3 Pro on 2026-12-12, over three runs, the 95th
  percentiles were 1.3 to 1.4 ms for a tick that folds the year (at most 4.5 ms), 0.14 ms for a tick that folds a
  quarter of an hour and 0.06 ms for the last day from the start with the index, which one answer reaches. `jukeletd
  history rebuild`, which runs only while no node does, made the year's totals again in 15 ms at the median. Nothing was
  measured on a Raspberry Pi.
- The same benchmark measures **state writes while playing** of history: an hour from noon of one profile, or of three
  at once, each starting two plays a minute as a child who skips from track to track, after a morning of the same, so
  that the present day's totals are as large as such a day makes them (9.9 kB for a varied day, 18.1 kB for one of more
  items, artists and series than a day names). A reader keeps SQLite's write-ahead log from being copied into the
  database for the hour, so that the log holds all it wrote; what copying it writes into the database is counted from
  the pages it holds, as SQLite copies it each 1,000 frames. On an Apple M3 Pro on 2026-12-12, the same in three runs,
  the fold, every quarter of an hour, logged 74 to 82 kB for one profile and 222 kB for three; folding every minute, as
  before, it logged 536 to 1,055 kB and 1,607 kB. The history's entries, a batch each as the recorder writes them,
  logged 2,732 kB for one profile and 9,600 kB for three, and the copies into the database added 135 to 152 kB and 578
  kB: all told some 3 MB an hour for one profile and 10.4 MB for three, above the budget of 1 MB an hour, almost all of
  it the entries'. A profile that plays whole tracks of three minutes writes a sixth as many entries. The figures are
  not checked against the budget.
- Since milestone 0.5 the native program makes each plugin instance on a thread of its own and calls it there with a
  deadline (ADR 0042), and the press-feedback benchmark does the same with its surface and output; the key event is
  timed as it leaves the surface on the surface's thread. `crates/jukelet-host/benches/plugin_calls.rs` measures one
  call through such a thread against a direct call, and against a bare round trip to a thread over two channels; it
  has no budget and CI does not run it. On an Apple M3 Pro on 2026-12-12, while other programs kept it busy (load
  average 25 to 58 on 11 cores), three runs of 100,000 calls each: 3.1 to 4.2 µs at the median, 9.9 to 14 µs at the
  95th percentile and 17 to 87 µs at the 99th through the thread, against 2.4 to 3.6, 8.0 to 14 and 31 to 66 µs for
  the bare round trip and 0.04 µs directly. Single calls took up to 110 ms, which is the scheduler of a machine that
  busy. In the press-feedback benchmark, run before and after in turn three times, every 95th percentile stayed
  within its budget; a warm screen transition on 32 keys, 32 calls to the surface, went from 0.06 to 0.73 ms at the
  95th percentile (medians of the runs), warm press feedback on 32 keys from 0.065 to 0.089 ms, and the largest 95th
  percentile of any run, a cold transition to 31 pictures, was 13.7 ms. Nothing was measured on a Raspberry Pi.
- It takes its own timestamps where the image and the play request are handed to the simulated devices. Spans
  per effect (NF-OBS-1) do not exist yet.
- It runs on every pull request on a hosted x86_64 runner and fails if a 95th percentile exceeds the Full budget.
  On such a machine that catches a regression of orders of magnitude, not one of 15 %.
- Not there yet: the comparison with the main branch, which first needs to know how much two runs on a hosted
  runner differ; the Raspberry Pi runners and their absolute budgets; the other metrics of section 1.
- First figures, on an Apple M-series laptop on 2026-11-30, in milliseconds at the 95th percentile over four
  runs: press feedback 0.004 to 0.03 warm and 0.12 to 0.27 cold; command accept the same within a few
  microseconds. They say that the node's own share of the 100 ms is small; they say nothing about a Raspberry
  Pi. The same figure differed by up to a factor of two between runs on the same idle machine, which is why
  a 15 % comparison with the main branch is not switched on yet.

## 4. Design rules that keep the budgets

- Feedback is produced before any plugin, network or storage call is awaited (flow 1).
- The command gate, cascade, layout and rule evaluation are pure functions over in-memory state.
- Tiles are cached by content hash; only changed tiles are sent.
- State writes are batched; only limit counters and session changes are written at once (ADR 0006).
- Exploration requests have lower priority than playback commands and are prefetched one page ahead (ADR 0016).
