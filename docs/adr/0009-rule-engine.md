# 0009. Rule engine

- Status: accepted (2026-12-03, by the project owner); its point "Failure" changed by ADR 0035 (2026-12-04)
- Date: 2026-11-29
- Requirements: V-8, F-RULE-0 to F-RULE-7, F-ACT-5, F-ACT-15, F-SES-2, F-SES-3, F-PRF-13, F-PRG-3 (unlock pace),
  C-01, C-08

## Context and problem statement

Limits, schedules, scenes, quiet hours, the sleep timer, series unlocking and modes must be configurations of one
mechanism (V-8, F-RULE-0). The mechanism must tell a one-off action from a standing restriction (F-RULE-7), give
feedback for every refusal (F-RULE-5), be extensible by plugins, run on an ESP32, and later be simulated ("what
would happen at 8:05 pm for Mia", F-RULE-6).

## Decision drivers

- A non-technical parent edits rules in a form; a maker edits them as text; an agent edits them through tools.
- A rule must be explainable: which rule refused this press, and why.
- Evaluation must be deterministic for tests, simulation and multi-node agreement.
- No arbitrary code in configuration or packs: a pack is data (F-COL-2).

## Considered options

1. A declarative engine: typed triggers, a condition tree of typed predicates, typed effects.
2. An embedded expression language for conditions (CEL or similar) on top of option 1.
3. An embedded scripting language (Lua, Rhai, JavaScript) with an event API.
4. Template-based automations in the style of Home Assistant (YAML with a template language).

## Decision outcome

Option 1 for 1.0. Custom logic beyond it belongs in a plugin, which can register triggers, predicates and effects
(F-RULE-0).

### Shape of a rule

```yaml
rules:
  mia-story-limit:
    scope: { profile: mia }
    when: { trigger: playback.item-started }       # optional for pure restrictions
    if:
      all:
        - { item.in-category: stories }
        - { counter: stories-today, at-least: 3 }
    then:
      - restrict: { play: deny, category: stories, feedback: limit-reached }
```

- **Scope**: household, output, station or profile. The scope decides whom the rule binds (see below).
- **Trigger**: an event type from the bus with parameters (time, press, card, playback event, profile or mode
  change, webhook, external entity change). A rule without a trigger is evaluated continuously.
- **Conditions**: a tree of `all` / `any` / `not` over predicates. Each predicate has a schema and is a pure
  function of the evaluation context (profile, station, output, time, counters, session, item).
- **Effects**, of two kinds:
  - **Action**: something done once when the trigger fires and the conditions hold (set volume, start a mode,
    play, announce, call HTTP, start a timer, increment a counter). Anyone may later change the result within
    their own limits.
  - **Restriction**: a constraint that holds for as long as the conditions hold. A restriction names a *restriction
    key* and a value: `volume.max: 25`, `play: deny` with an item filter, `exploration: deny`, `takeover: deny`.
    It also names the feedback shown when it bites.

### Evaluation

- **Restrictions are computed, not stored.** For every command the core computes the set of restrictions that
  apply to the command's context and checks the command against it. The result names the rule, which is what the
  feedback, the rule log and "why?" in the panel use.
- **Who is bound.** A profile-scoped restriction binds commands issued from stations in that profile. An
  output-scoped restriction binds every command that targets the output, whoever issues it. Household scope binds
  all. When several apply, the strictest value wins per key (C-01, F-SES-3). Each restriction key declares what
  "stricter" means.
- **Overrides.** An authorised user may lift a restriction until a chosen time; the override is state, is written
  to the audit log and ends by itself (F-RULE-7). Device users cannot override.
- **Counters** are named, belong to a profile and a rule, and have a window (per day, per week, rolling). They are
  mergeable across nodes (they only grow within a window). The grace period of the PoC is a counter increment that
  is cancelled if the item is replaced within the period (F-RULE-1).
- **Timers** (sleep timer, grace period, mode end) are state with a deadline, so they survive a restart.
- **Actions run through the same command path as a press**, with the rule as origin and the rule's scope as
  context, so they are subject to restrictions of a wider scope.

### Action sequences (F-ACT-5, F-ACT-15)

The owner asked for a button that plays, for example, a playlist at a given volume: several actions under one
press. Wherever one action is accepted – a gesture on a tile, a card, a dial, a webhook, a rule's `then` – an
ordered list of steps is accepted too. A **scene** is such a list with a name, so that several bindings can share
it; an inline list and a scene run on the same executor.

- **Checked when the configuration is applied**: every step names a known action with valid parameters; a scene
  may call a scene, but a cycle is an error; a sequence has at most 16 steps.
- **Refused as a whole before anything runs.** The core first evaluates the restrictions against every step. If a
  step would be denied – the daily limit is reached, the item is not playable on the output – the press is
  refused with the usual feedback and no step runs, so a tile that cannot play does not change the volume either.
- **Clamped, not refused, where a restriction is a ceiling.** "Set volume to 60" under `volume.max: 35` sets 35
  and shows the ceiling's feedback; the sequence goes on.
- **Order.** Steps run in the order written; each waits until the previous command is accepted by its target, not
  until playback ends. Setting the volume before playing therefore takes effect before the first sound. A step
  cannot wait for time to pass: a delay is a timer action ("stop in 20 minutes"), and timers are state that
  survives a restart.
- **Failure.** A step that fails at run time stops the sequence, unless the step says `on-error: continue`.
  Earlier steps are not rolled back. The feedback shows the failure, and the log names the binding and the step.
- **One press, one origin.** All steps carry the same origin, station and profile; the history has one listening
  record for the play step; the rule log shows the sequence as one entry with its steps.
- **Context.** A step without a target acts on the station's output and session, as a single action would. The
  step `tile.default` runs what the tile would do without the binding (play its item, continue its series), so a
  tile keeps its item, artwork and badges while a press does more than play.
- **Volume stays.** A volume set by a step is an ordinary one-off action: it remains after the item ends, and
  anyone may change it within their limits. Restoring the earlier volume when the session ends is not part of 1.0.
- **"Oops"** (F-ACT-3) returns to the state captured before the sequence: the previous track, position and volume.
- **Packs.** A sequence in a pack that changes volume or calls HTTP is listed for review at import, like any such
  action (NF-SEC-4).

### What ships as templates

Daily count limit, daily time limit (with overrun and fade, C-08), quiet hours, volume ceiling by time of day,
sleep timer, alarm, lullabies at a time, return to the default profile, series unlock pace, Evening mode. A
template is a rule with holes and a form description; the panel shows the form, the file shows the rule.

### Consequences

- Every refusal can be explained and every rule can be simulated by evaluating it against a constructed context;
  simulation (F-RULE-6, **[arch]**) needs no new engine.
- The engine is a pure function over events and state and has no dependency on an interpreter, which keeps it in
  the portable core.
- Users cannot write arbitrary expressions ("if the title contains …"). New predicates need a plugin or a core
  release. This is the main cost.

### Rejected options

- **Expression language**: more flexible, but each expression is opaque to the form editor and to "why was this
  refused"; it adds an interpreter to the portable core. Can be added later as one more predicate type without
  changing the model.
- **Scripting**: arbitrary code in configuration and packs conflicts with "a pack is data", cannot be simulated
  safely and is hard to sandbox on ESP32.
- **Template automations**: stringly-typed, errors surface at run time, and restrictions would have to be emulated
  by reacting to events after the fact.

## Reversibility

The rule document format is part of the configuration schema and is versioned with migrations. Adding an
expression predicate later is cheap; replacing the declarative model would invalidate users' rules and is
expensive.
