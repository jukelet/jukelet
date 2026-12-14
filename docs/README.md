# Jukelet – Project documents

> Bootstrap set, version 0.1 (draft, 2026-11-29). Produced from `requirements.md` 0.9 by following
> `bootstrap-prompt.md`. Everything here is a proposal until the project owner accepts it. Since 2026-11-30 the
> code exists next to these documents: milestones M0, 0.1 and 0.2 are built, and 0.3 is under way; where the code
> met a draft, the draft says what changed.

Read in this order:

| # | Document | Contents |
|---|---|---|
| – | [`requirements.md`](requirements.md) | The requirements specification (input) |
| – | [`bootstrap-prompt.md`](bootstrap-prompt.md) | The task that produced the rest (input) |
| 1 | [`open-questions.md`](open-questions.md) | Findings, decisions taken, contradictions resolved, new requirements |
| 2 | [`vision.md`](vision.md) | Problem, personas, goals, non-goals |
| 3 | [`scenarios.md`](scenarios.md) | 31 reference scenarios with acceptance criteria and milestones |
| 4 | [`domain-model.md`](domain-model.md) | Concepts, diagrams, invariants, glossary |
| 5 | [`architecture/README.md`](architecture/) | C4 context, containers, core components |
| 5 | [`architecture/flows.md`](architecture/flows.md) | The ten reference flows |
| 5 | [`architecture/threat-model.md`](architecture/threat-model.md) | Threats, mitigations, derived security requirements |
| 5 | [`architecture/performance-budgets.md`](architecture/performance-budgets.md) | Budgets per platform variant and their measurement |
| 5 | [`architecture/test-strategy.md`](architecture/test-strategy.md) | Test layers, simulators, demo mode |
| 6 | [`adr/README.md`](adr/) | Index of 33 architecture decision records |
| 7 | [`plugin-api.md`](plugin-api.md) | Draft plugin contract in WIT, manifest, compatibility |
| 7 | [`config-schema.md`](config-schema.md) | Draft configuration schema, profile definition, pack format |
| 8 | [`risks.md`](risks.md) | Risk analysis with sources and the date checked |
| 9 | [`roadmap.md`](roadmap.md) | Milestones with scope, exit criteria and postponed items |
| 9 | [`plan-0.1.md`](plan-0.1.md) | The working plan of milestone 0.1: stages, pull requests, open decisions |
| 9 | [`plan-0.2.md`](plan-0.2.md) | The working plan of milestone 0.2: stages, pull requests, open decisions |
| 9 | [`plan-0.3.md`](plan-0.3.md) | The working plan of milestone 0.3: stages, pull requests, open decisions |
| 9 | [`plan-0.4.md`](plan-0.4.md) | The working plan of milestone 0.4: stages, pull requests, open decisions |
| 9 | [`plan-0.5.md`](plan-0.5.md) | The working plan of milestone 0.5: people and sessions, history, backups, debts of M0 |
| 9 | [`plan-0.6.md`](plan-0.6.md) | The working plan of milestone 0.6, begun with the MQTT plugin and content packs |
| 9 | [`plan-browser-demo.md`](plan-browser-demo.md) | The working plan of the demo in the browser (ADR 0037), beside the milestones |
| 9 | [`plan-documentation.md`](plan-documentation.md) | The working plan of the documentation site (ADR 0041), beside the milestones |

## Requirement identifiers introduced by this set

To be merged into the next revision of `requirements.md`.

| ID | Summary | Tag | Defined in |
|---|---|---|---|
| F-SRC-8 | RSS podcasts as a built-in source | [1.0] | open-questions G-01 |
| F-SRC-9 | "Authorisation needed" as a source state | [1.0] | open-questions G-02 |
| F-SRC-10 | Several accounts per source, chosen through the cascade | [1.0] | open-questions G-03 |
| F-OUT-8 | Content-policy flags honoured by the core | [1.0] | open-questions G-04, ADR 0015 |
| F-CS-9 | Stations: surfaces sharing a profile, mode and output | [1.0] | open-questions G-05, ADR 0013 |
| F-ACT-14 | Favourites as per-profile local state | [1.0] | open-questions G-06 |
| F-ACT-15 | Action sequences: one gesture, card or rule runs an ordered list of actions (for example volume, then play) | [1.0] | owner's request 2026-11-29, ADR 0009, S-31 |
| F-SES-8 | Foreign sessions | [1.0] | open-questions G-07, ADR 0014 |
| F-SES-9 | Every play command has an owning profile | [1.0] | open-questions G-08, ADR 0014 |
| F-PRF-12 | Definition of inactivity for the automatic return | [1.0] | open-questions G-09, ADR 0013 |
| F-PRF-13 | Modes | [1.0] | open-questions G-12, ADR 0013 |
| F-CFG-10 | Identity data as its own category | [1.0] | open-questions G-10, ADR 0006 |
| F-MCP-7 | Confirmation outside the conversation for privileged operations | [1.0] | open-questions G-11, ADR 0023 |
| NF-SEC-2 to NF-SEC-7 | Setup code, origin checks, import review flags, secret-leak test, rate-limited sign-in, security review | [1.0] | threat model section 5 |
| NF-SEC-8 | API, WebUI and MCP serve the local network only; no tunnel recipe, no relay | [1.0] | open-questions Q-09 (owner's decision), threat model 4.10, ADR 0023 |
| NF-DEV-2 | The demo runs in a web page: the node of a release in the visitor's browser, served as static files, with nothing to install | [1.0] | owner's request 2026-12-06, ADR 0037 |
| NF-OBS-2 | The log follows each press a line a step, with times, and a detailed level adds keys, positions, media requests and speaker commands; no secret in any line | [1.0] | owner's request 2026-12-08, `plan-0.4.md` D227 to D229 |
| F-PRG-10 | Only what was paused goes on from where it was left; any other play starts from the beginning unless its container, or the screen it was pressed on, is set to resume | [1.0] | owner's decision 2026-12-10, `plan-0.4.md` D234 |
| NF-PERF-2 | What using the jukebox costs (requests to services, a start, a press, a screen change, memory) does not grow with the size of the household's catalogue, up to at least several hundred thousand items | [arch] | owner's request 2026-12-08, `plan-0.4.md` D233 |

## Open work before the set is final

1. ADRs 0002 to 0007, 0009 to 0024, 0026 to 0037 and 0040 to 0043 are accepted; 0001, 0008, 0025, 0038 and 0039
   await the owner's acceptance.
2. The WIT in `plugin-api.md` is a draft; the part that is built, contract 0.18, is valid WIT in
   `crates/jukelet-plugin-api/wit/`. The schema in `config-schema.md` is a draft; the part that is read is listed
   in its section 10. Its JSON Schema, `schemas/config.json`, is generated from the types the core reads a document
   into; it describes the merge of the layers, and `config-layer.json`, made from it, one document of a layer, which
   may say part of an entity or remove one; `pack.json` and `pack-manifest.json` describe a content pack. They have
   the patterns of times and the ranges of numbers the node reads, but not how long a time may be or the references
   between entities the node checks, nor the values of behaviours, which are free-form in them; the settings of
   plugins are free-form in the files too. A node answers `config.json` to `config.schema` with the settings of the
   plugins it has typed by the schema each plugin declares, and `jukelet config schema` prints the file. The OpenAPI and
   AsyncAPI documents in `schemas/` are generated from the API's types. `openapi.json` is read by the generator of the
   WebUI's types. CI validates both whenever they change (`.github/workflows/schemas.yml`): `@asyncapi/cli`
   finds `asyncapi.json` valid, and `@redocly/cli` finds `openapi.json` valid under its recommended rules less
   three that the API does not meet: no `security` and no explicit `4XX` answer until users can sign in, and no
   `servers`, as each node's address is its own (`tools/schemas/redocly.yaml`).
3. The Embedded and Lite budgets are proposals without measurements.
4. Milestone M0: its code is merged and its two technical exit criteria run in CI (S-11 in a browser; flow 1
   with the press-feedback benchmark). Still open:
   - the repository is public since 2026-12-04, but no issue carries the "good first issue" label yet (the third
     exit criterion);
   - the documentation site is built in CI with mdBook; it is published at `jukelet.org/docs/` by the website's own
     build, from a revision set there by hand. ADR 0041 moves it to `docs.jukelet.org`, built here, not set up yet;
   - the demo plays generated tunes; a demo pack with real public-domain content is not chosen;
   - the API listens on the node's own machine only until sign-in exists (ADR 0023), which is narrower than
     NF-SEC-8; since milestone 0.1 a network speaker fetches local files from a second listener,
     `jukeletd run --media`, which serves those files and nothing else;
   - a plugin that panics or hangs is contained in the native programs (F-PLG-4), in the node's calls, in making it
     and in those the program makes as it polls devices: it is dropped and made anew after a wait of 1 s that doubles
     up to 5 min, and given up after 5 failures in 10 minutes until the node starts again or the configuration
     changes it. Each linked instance lives on a thread of its own, and a call it does not answer within 5 s fails it
     (ADR 0042); its thread is left to end by itself, and may hold a device meanwhile. An answer that comes after the
     deadline is dropped, not yet handed to the node as an input (the second step of ADR 0042). What a failed
     output's devices were playing is stopped by the output made anew, if its plugin can stop what an earlier
     instance started. The node in a web browser aborts on a panic and waits for a plugin that hangs;
   - `requirements.md` has not been revised to 1.0 with the decisions and identifiers of this set (M-1).
5. Milestones 0.1 and 0.2: every row of [`plan-0.1.md`](plan-0.1.md) and [`plan-0.2.md`](plan-0.2.md) is merged.
   Their exit criteria were shown: 0.1's by hand on the project's devices on 2026-12-03 (row F1); 0.2's scenarios
   S-01, S-09, S-18 and S-31 in `crates/jukelet-host/tests/scenarios.rs` (row H1, without the criteria the roadmap
   moves), the power cut in `crates/jukeletd/tests/power_cut.rs` (row B2), and a run by hand on the deck and the
   speaker on 2026-12-03 (row H2). What each postponed is in `roadmap.md`, and what each leaves open in its plan.
