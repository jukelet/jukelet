# 0035. Steps of a sequence do not wait for what fails later

- Status: accepted (2026-12-04, by the project owner, as decision D129 of [`plan-0.3.md`][plan-0.3])
- Date: 2026-12-04
- Requirements: F-ACT-4, F-ACT-5, F-ACT-15; ADR 0009

## Context and problem statement

ADR 0009 says of a sequence of steps (a press's list, a scene): "A step that fails at run time stops the sequence,
unless the step says `on-error: continue`." Milestone 0.2 built lists of steps whose every action is checked before
anything runs and whose effects are handed to their devices in order. No step there could fail later in a way the
core would learn of before the next step had gone, so `on-error` was left unread.

Scenes (row C1 of [`plan-0.3.md`][plan-0.3]) bring the first step that does fail later: an HTTP request (row C2). The
core asks the host to send it, and learns how it went only from the answer, in a later step of the core
(`Input::RequestDone`). To stop the sequence on a failure, the core would have to hold the rest of it until the answer
comes, with a time after which it gives up, and decide what a press in the meantime, a restart, or "oops" does to a
sequence held half-run. The same would then be asked of a play that the speaker refuses after it accepted the command.

A jukebox for a child also makes the default questionable: "good night" dims the light and plays lullabies, and a
light gateway that is off would leave the child without the lullabies.

## Considered options

1. **Steps do not wait.** Every step runs when the one before it was handed to its device; a step that fails later
   does not stop those after it. `on-error` stays unread and refused, and the failure is said where it is known: the
   rule log has the answer of a request (`request-done`).
2. **Steps wait for the answer of a request**, as ADR 0009 says, with `on-error: continue` to go on regardless.
3. **Scenes without HTTP requests** until option 2 is built.

## Decision outcome

Option 1. It changes the point "Failure" of ADR 0009; the rest of ADR 0009 stands, among it the refusal of a press
as a whole before anything runs, which covers what the core can know in advance.

### Consequences

- A sequence runs to its end once it started; what failed is in the rule log and, for a press, in the node's log.
- `on-error` is refused when the configuration is read, as in 0.2, so a household does not write a choice that is
  not kept.
- Option 2 stays possible later, by a new ADR: it would add a held sequence to the core's state and `on-error` to
  the schema, without changing what a sequence that does not fail does.

[plan-0.3]: https://github.com/jukelet/jukelet/blob/2a6a8ceacef1/docs/plan-0.3.md
