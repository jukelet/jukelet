# Jukelet – Test strategy

> Version 0.1 (draft, 2026-11-29). Required by NF-TEST-1, NF-TEST-2 and NF-DEV-1.

## 1. Principles

- Everything can be tested without hardware and without accounts. Hardware and service tests exist, in a separate
  pipeline, and never gate a contributor's pull request.
- The core is deterministic (ADR 0003): a test is a list of inputs and the expected events and effects.
- A simulator used in tests is the same simulator a contributor uses in demo mode and a plugin author gets in the
  SDK.

## 2. Layers

| Layer | What it checks | How | Runs |
|---|---|---|---|
| Domain | Invariants of `domain-model.md` section 4; cascade, layout, rule evaluation, playback resolution, series derivation, merge rules | Unit and property tests in `jukelet-domain`; no dependencies; also compiled for the embedded targets | Every change |
| Core scenarios | The reference scenarios of `scenarios.md` | Scripted inputs to `jukelet-core` with a controllable clock; assertions on events and effects | Every change |
| Contract | Every plugin of a type behaves as the contract says; every storage implementation behaves the same | One suite per extension point and one for the storage port, run against each implementation and each simulator | Every change |
| Renderer | Tiles look as expected | Reference images per render profile: Polish diacritics, emoji sequences, every badge, long labels, truncation and scrolling frames; exact comparison; a difference image is attached to the pull request | Every change |
| API | The published schemas match the implementation; permissions hold | Generated clients against a running node with simulators; a permission matrix test per role and scope; parity test: every operation has a CLI command and an MCP mapping or is listed as excluded | Every change |
| WebUI | The panel and remote work and are accessible | Component tests; end-to-end tests in a browser against a node in demo mode; automated accessibility checks on every page, manual screen-reader review before a release | Every change; manual before release |
| Performance | Budgets of `performance-budgets.md` | Benchmark scenarios; regression gate; nightly on reference devices | Every change; nightly |
| Soak | Months without a restart | Simulated household for 72 hours; fault injection: device unplugged, network lost, service errors, power cut during a write | Weekly |
| Hardware | Real devices and services | The contract suites and selected scenarios against owned devices and a test account | Nightly and before release, separate pipeline |
| Portability | The portable crates build for ESP32 targets | `cargo check` for two embedded targets (OSS-4) | Every change |
| Security | The threat model's mitigations | Tests for origin checks, setup code, token scopes, confirmation flow, planted secrets; dependency and secret scanning | Every change |

## 3. Simulators (NF-TEST-1, NF-DEV-1, F-PLG-6)

Each is a plugin that implements the real contract.

| Simulator | Behaviour |
|---|---|
| Virtual surface | Any geometry (6, 15, 32 keys; dials; touch strip; four large buttons); shown in the browser; scriptable input, including long and double press; records every image it receives |
| Simulated output | Configurable capabilities; a clock-driven transport with states including a transitioning phase; reports position; can drop events, stall, or be "taken over" by a scripted foreign client; in demo mode it plays in the browser |
| Simulated source | A catalogue from a fixture file with a browse tree, search, artwork; configurable latency, rate limits, errors, expired authorisation, items unavailable for the account |
| Simulated card reader | Scripted taps and removals; with and without removal detection |
| Simulated services | Controllable time with confidence; connectivity states; a speech provider that returns tones of the right length |

Fixtures use public-domain recordings and artwork only.

## 4. Demo mode (NF-DEV-1)

One command after cloning builds and starts a node with: a virtual Stream Deck in the browser, a simulated output
that plays in the browser, a local-files source with public-domain content, a radio source with a small fixed
list, a sample category tree, two profiles and a story limit. It needs no account, no device and no network. The
same configuration is the fixture of the end-to-end tests, so it cannot rot unnoticed.

## 5. What a pull request must pass

Formatting and lints; the boundary and licence checks (ADR 0003); domain, core, contract, renderer, API and WebUI
tests; the portability build; the performance regression gate; security tests and scans. Renderer changes must
include regenerated reference images with a visible difference in the review.

## 6. Traceability

Each scenario test is named after its scenario (`S-14`), and each domain test of an invariant after the invariant.
A generated table lists every requirement identifier with the tests that cite it; a **[1.0]** requirement without
a test is a release blocker.
