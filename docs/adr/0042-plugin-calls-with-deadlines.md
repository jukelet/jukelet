# 0042. How the host calls a plugin with a deadline

- Status: accepted (2026-12-12, by the project owner): option A, with option D for the Embedded variant
- Date: 2026-12-12
- Requirements: F-PLG-4, NF-PERF-1, NF-PLAT-4; reads ADR 0004's "Supervision" for linked plugins; changes ADR 0027

## Context and problem statement

ADR 0004 makes every call into a plugin a request with a deadline, and runs linked plugins "on the host's executor with
the same deadlines". It does not say what that executor is. As built, the node calls each linked instance on the node's
own thread, one call at a time. A panic is contained: the instance is let go, made anew after a wait that grows from 1 s
to 5 min, given up after five failures within ten minutes, listed under `failed` of `node.overview`, and shown on the
WebUI's "Needs attention" with "Try again". A call that does not return is not contained. It holds every press, every
device and every request of the API, and the watchdog only names it in the log after a second.

Two facts bound every option. Rust cannot stop a thread from outside, so a call that hangs runs until it returns
whatever the host does; a deadline can only mean that the host stops waiting for it. Tokio, which the node's HTTP
server and stream proxy run on (1.54.1, current-thread runtimes), says the same of its blocking tasks: "tasks spawned
using `spawn_blocking` cannot be aborted" (its documentation in the 1.54.1 sources, read 2026-12-12).

Most plugins already keep slow work off the call: the Sonos, Spotify and MQTT plugins run their network on threads of
their own (for Sonos, ADR 0029), and a source that must ask its service answers `timeout` and is asked again. The calls
that can still hang are those into a device or a library that blocks inside the call. None has been seen hanging, and
which calls run long normally has not been measured.

## Decision drivers

- A press is answered within 100 ms on a Raspberry Pi 4, with a target of 30 ms (NF-PERF-1), whatever a plugin
  does (F-PLG-4).
- The core stays `no_std` and without I/O (ADR 0003). None of the options touches it: they all live in the hosts.
- One contract for linked and sandboxed plugins (ADR 0004).
- Small hosts: Lite on a Raspberry Pi Zero 2 W with 512 MB, and Embedded, which has linked plugins only.

## Considered options

### A. A thread for each instance

Each linked instance is made on a thread of its own and lives there. The node hands it each call and waits for the
answer until the call's deadline. Past it, the instance is abandoned: the call fails as a panic does, with "did not
answer within 5 s in `output.play`", and the instance goes the same way as one that panicked (made anew after the
wait, given up after five failures, listed under `failed`, "Try again"). Its thread is left to end by itself, and
what it answers later is dropped. A first step waits on the node's thread. A second step lets calls whose result
the node does not need at once answer as inputs at a later step, as ADR 0004 describes ("a slow plugin delays only
its own result"), so the node does not wait at all.

- **Host:** one thread per instance of a source, an output, a surface or an integration: three in the demo, nine for
  three services, three speakers, two decks and an integration. Instances need not be `Send` if each is made on its own
  thread, but the factory and every handle the host passes in (event sinks, `HostApi`) must be: the host's `Rc` handles
  become `Arc`, and the Rust form of the contract (ADR 0027) gains `Send` bounds on those handles only.
- **A plugin that hangs:** presses wait for one deadline, then never again for that instance. The household sees one
  press that takes up to 5 s, then the instance's items unavailable or its devices gone, and the plugin on "Needs
  attention" with "Try again", as after a panic. An abandoned thread that never returns stays, and the give-up limit
  bounds that to five per instance in ten minutes. An abandoned instance may still hold its device (a Stream Deck's HID
  handle), so the one made anew may not open it. Only a real device shows whether it does; if it cannot, the instance is
  given up and "Needs attention" says so.
- **Sandboxed plugins:** a component instance runs on its thread like a linked one. Wasmtime's epoch interruption traps
  guest code at a deadline, so its thread comes back. It "does not assist in handling WebAssembly code blocked in a call
  to the host" (Wasmtime documentation, 53.0.0-dev, read 2026-12-12), so the host interfaces need deadlines of their
  own.
- **Budgets:** measured on an Apple M3 Pro on 2026-12-12, three runs of 100,000 calls each: a call through a channel to
  a thread of its own and back cost 2.8 µs at the median, 8 to 9 µs at the 95th percentile and 47 to 74 µs at the 99th,
  against well under a microsecond for a direct call. Each idle thread added 21 KiB of resident memory, with Rust's
  default stack of 2 MiB reserved but not touched. A warm transition on 32 keys makes 32 calls to the surface, about 0.3
  ms. To measure on a Raspberry Pi 4: the press-feedback benchmark with the surface on its own thread, and idle memory
  with ten instances.

### B. A shared pool of threads

Calls run on a pool, for example tokio's blocking pool or a fixed number of threads. Each instance sits behind a
lock, so that its calls stay in order.

- **Host:** fewer threads only where instances outnumber the pool, which a handful of instances does not. Instances
  move between threads, so every plugin trait and every plugin must be `Send`; plugins built on `Rc` change.
- **A plugin that hangs:** it holds a pool thread as in A. A fixed pool is used up by as many hangs, after which
  every plugin waits. Tokio's pool grows to 512 threads by default instead, and its tasks cannot be aborted, so the
  same leak has a looser bound.
- **Sandboxed plugins and budgets:** as A, plus waiting for a free thread and for the lock.

### C. Calls as `async` on the host's runtime

The contract's Rust traits become `async`. The node runs on a runtime and awaits each call with a timeout
(`tokio::time::timeout`).

- **Host:** no thread per instance. Every linked plugin and the node's whole loop are rewritten for `async`, and so
  is the Rust form of the contract (ADR 0027).
- **A plugin that hangs:** a plugin that blocks inside an `async` call blocks the runtime's thread, and its timeout
  never fires. C contains only plugins that are written well, which need it least.
- **Sandboxed plugins:** this is the route Wasmtime's documentation suggests for host calls (async host functions
  under a timeout), and the one WASI 0.3's native `async` points to. ADR 0004 already defers that choice to before
  the plugin API's 1.0 freeze.
- **Budgets:** unknown until it is built; the runtime's cost per call would have to be measured.

### D. One thread as now; the watchdog ends the program

The watchdog of milestone 0.5 ends the process once a call has held the node for, say, 30 s. The service manager
then starts it again, as the fallback named when the problem was first written down.

- **Host:** nothing more.
- **A plugin that hangs:** everything stops until the deadline, then the node starts again (5 s budget). The node
  forgets the failure unless it keeps it across the restart, so a plugin that hangs at every start restarts the node
  in a loop.
- **Sandboxed plugins and budgets:** nothing changes until a hang, which breaks every budget for its length.

## Recommendation

**A, with D kept for Embedded.** A is the only option under which a linked plugin that hangs holds the node for at most
one deadline, without rewriting the contract. Its cost is small where it was measured, and plugins already use the same
shape inside. Its leak is bounded by the limit that already gives up a failing instance, and it shows on "Needs
attention". Sandboxed instances fit it unchanged. B adds `Send` to every plugin and a shared point of exhaustion for no
saving at a household's size. C is where the contract may go with WASI 0.3, and that choice stays where ADR 0004 put it.
Embedded runs only first-party linked plugins on a microcontroller, where a task for each instance costs memory it may
not have, so it keeps one thread, with D as its last resort.

Proposed with A, all to be checked against measurements:

- a deadline of 5 s for every call to start with, the same as the API's answer to a request;
- lowered per call once the watchdog's lines show how long the longest normal call is;
- the second step (answers as inputs) taken for the calls of an output first.

## Decision outcome

The owner chose the recommendation on 2026-12-12: option A on the node and on every host that runs on an operating
system, option D on the Embedded variant. The first deadline and the order of the steps are those proposed above, to
be checked against measurements. The Rust form of the contract (ADR 0027) gains `Send` bounds on the handles that the
host passes into a plugin, and on nothing else.

## Consequences

- The node's calls into a linked plugin cross a thread. The plugins themselves do not change.
- A hang becomes a failure like a panic, with the same back-off, the same place in `node.overview` and the same way
  back from the WebUI.
- Threads that never return stay until the program ends.

## Reversibility

A and B differ only inside the host and can be swapped. C changes the contract's Rust form and every linked plugin.
Moving from A to C later costs that rewrite and no more than moving to it now.
