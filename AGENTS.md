# Jukelet – instructions for coding agents

Jukelet is an open-source, local-first home jukebox: physical buttons and cards that play music and stories for
a household, with profiles, limits and plugins. It is written from scratch in Rust with a TypeScript WebUI.

## State of the project

- The specification and architecture are written, and the code of milestones **M0**, **0.1** and **0.2** in
  `docs/roadmap.md` exists: a walking skeleton with simulators, then real devices (Stream Deck, Sonos, the node's
  own audio), profiles, series, favourites, gestures and collections. `cargo demo` starts the demo; `README.md` and
  `CONTRIBUTING.md` say how to build, test and run every part. What M0 still lacks is in the open work of
  `docs/README.md`. The milestone under way is **0.3**.
- `docs/plan-0.3.md` orders the work of 0.3 into stages, as `plan-0.1.md` and `plan-0.2.md` did for theirs. A
  session works on one stage: it starts from that plan, marks what it finished, and writes into the repository
  whatever the next session must know. Nothing carries over in a conversation.
- `docs/README.md` is the entry point: reading order, new requirement identifiers and open work.
- `spikes/` holds throwaway checks made for ADR 0002. They are evidence, not a base to build on, and each has its
  own workspace. Do not add them to the production workspace.

## What binds you

- `docs/requirements.md` is the specification. Refer to requirements by identifier (F-ACT-15, NF-SEC-8). A new
  requirement gets a new identifier and a tag (`[1.0]` or `[arch]`) and a row in `docs/README.md`.
- ADRs in `docs/adr/` record decisions; `docs/adr/README.md` shows which are accepted. Follow accepted ADRs. An
  accepted ADR is not edited apart from its status line: a change of mind is a new ADR. A proposed ADR may be
  edited, and deviating from one needs the owner's agreement first.
- Only the project owner accepts ADRs, chooses between options that the documents leave open, and merges.
- The drafts in `docs/plugin-api.md` (WIT) and `docs/config-schema.md` have not been compiled or validated; expect
  to correct them when they first meet a tool, and record what changed.

## Architecture in one paragraph

A `no_std` + `alloc` core without I/O (`jukelet-domain`, `jukelet-core`, `jukelet-render`, and beside them
`jukelet-api` and `jukelet-plugin-api`) takes events and returns effects; hosts execute the effects (ADR 0003). The
core must keep building for `riscv32imafc-unknown-none-elf` and `xtensa-esp32s3-none-elf`; CI checks it. Plugins
implement a WIT contract and are linked or sandboxed (ADR 0004). Configuration is layered YAML and the program never
rewrites hand-written files (ADR 0005). The API, the WebUI and MCP serve the local network only (NF-SEC-8).

## Repository rules

- Work on a feature branch from `origin/main`; never commit to `main`. Open a pull request against `main`; pull
  requests are merged by rebase, so every commit lands on `main` as written. Only a pull request from outside
  whose later commits merely fix its earlier ones is squashed instead (the owner's decision of 2026-12-04; see
  "Commits" in `CONTRIBUTING.md`). An agent's own pull request arrives with its commits in order and is rebased.
- Commit, push and merge only when the owner asks.
- Conventional Commits 1.0: `<type>(<scope>): <description>`, English, imperative, no trailing period, at most
  72 characters; the body explains why. One commit is one logical change.
- Every commit carries a sign-off (`git commit -s`), as the section "Sign-off" of `CONTRIBUTING.md` explains.
- No `Co-Authored-By` trailers and no tool attribution in commits or pull requests.
- Code is licensed `MIT OR Apache-2.0`, documentation CC BY 4.0 (ADR 0026). Linked dependencies must be compatible
  with both licences; MPL-2.0 is allowed and listed; GPL and AGPL components run only as separate programs.
- Documents and code are in English. Lines in Markdown wrap at 120 characters.

## Review

Every pull request that changes code is reviewed before the owner is asked to merge it.

- The review is independent: it is made by an agent that did not write the change and that is given the pull
  request, not the author's account of it.
- It looks for defects first: behaviour that differs from the requirement, the ADR or the contract the change
  names; errors that are swallowed; missing tests for what the change claims; a rule of this file that is broken.
- A confirmed finding is fixed in a further commit on the same branch, or the pull request says why it stays. The
  pull request lists what the review found and what became of each finding, and says so when it found nothing.
- A pull request that changes only documents is read through once more by its author instead.
- A review is not a merge: only the owner merges.

## How to work

- Check facts against current sources and state the date checked; do not rely on memory for library versions,
  service policies or protocol revisions.
- Say what was verified and how, and what was not. "Compiles" is not "runs on the device".
- Performance claims need a measurement; budgets are in `docs/architecture/performance-budgets.md`.
- Code comments say what the code does for every device of its kind and why. What a trial showed (the device, its
  firmware, the date, what was seen) is evidence, not a property of the code: it goes into the plan of the
  milestone or the pull request. Tests use made-up addresses, serial numbers and device identifiers, never those
  of a real household.
- Tests follow `docs/architecture/test-strategy.md`; scenarios in `docs/scenarios.md` are the acceptance criteria
  of each milestone.
- Several files are generated and checked in CI: the renderer's reference images, `schemas/*.json`, and the
  WebUI's `api-types.ts`. Regenerate them with the commands in `CONTRIBUTING.md` and commit them with the change
  that caused them; never edit them by hand.
- The WebUI needs Node.js 22.12 or later; its end-to-end tests drive the demo in a real browser.
- Tests on real hardware (speakers, Stream Deck) make sound and may take devices from a jukebox in use: ask the
  owner of the devices before each run and restore the previous state afterwards.

## Documentation

The documentation site has eight sections by reader (ADR 0041); what is still to write is in
`docs/plan-documentation.md`. These rules hold for every page of it.

- **With the change.** A pull request that changes what a reader meets (a command, a setting, a device's behaviour,
  a screen or a message) updates its page in the same pull request. A page not written yet stays a draft chapter
  (`[Title]()`) in `docs/SUMMARY.md`.
- **Where.** A new page goes into the folder of its section (`docs/use/`, `devices/`, `run/`, `extend/`,
  `reference/`, `develop/`; Introduction and Project at the top of `docs/`) and into `docs/SUMMARY.md`, or CI fails.
  One page has one job: a task, a device, a screen.
- **Short.** A page fits on a screen or two, in short steps. Leave out what few readers need, or put it in
  Reference. A diagram or a simple picture is welcome where it says more than words (a Mermaid diagram of how the
  parts connect, a tile or a screen made by the build, never a screenshot taken by hand); a page without one is
  fine.
- **Plain words.** Pages of Introduction, Use, Devices and services and Run say what is, for a person who did not
  follow the project: no ADR or decision numbers, no plan, no account of how it came to be.
- **No terminal for a household.** Use, and the household's part of a device page, describe only the WebUI and the
  devices. Command lines belong to Run, Reference and Develop. Where a household's step still needs one, the page
  says so and that it is for makers until the WebUI can do it.
- **True for every device of its kind.** Check each fact against the code on `main`, not against a plan. What one
  trial showed stays in the pull request. Examples use made-up addresses, names and serial numbers.
- **Generated, not written.** Reference that can be derived from the code (command line, configuration, API, MCP
  tools, plugin contract, compatibility list) is generated; never edit a generated page by hand. The levels of the
  compatibility list are the one part kept by hand.
- **Plans are temporary.** `docs/plan-*.md` will be removed. A lasting document (a page of the site, an ADR,
  `requirements.md`, a code comment) does not name a plan; it names a requirement, an ADR or a scenario, or links to
  the plan at a fixed revision. `AGENTS.md`, `docs/README.md`, `docs/SUMMARY.md` and the plans themselves name plans
  while they exist, and lose those names when a plan is removed. When a milestone closes, what its plan knows that a
  reader needs moves to the site.
- **Before pushing.** `mdbook build docs`, then `python3 tools/check-docs-site.py`; lines of Markdown wrap at 120
  characters.
