# 0019. Repository structure

- Status: accepted (2026-11-29, by the project owner)
- Date: 2026-11-29
- Requirements: OSS-2 to OSS-7, V-7, NF-DEV-1, F-PLG-6, A-1; decision Q-04

## Context and problem statement

The requirements ask for a decision between a monorepo and several repositories for core, SDK, official plugins,
firmware, packs and documentation (OSS-6). The team is one person with AI agents in the first year (Q-04); the
plugin contract will change often before 1.0; a contributor must start everything with one command (NF-DEV-1).

## Decision drivers

- A change to the plugin contract must update the core, the SDK, the first-party plugins and the documentation in
  one reviewed change.
- One CI configuration, one release process, one issue tracker.
- Community plugins and packs must not need commit rights to the project.

## Considered options

1. One monorepo for everything.
2. A repository per component from the start.
3. A monorepo for everything the project releases together, plus separate repositories for things with a
   different release cycle or a different community.

## Decision outcome

Option 3.

### `jukelet/jukelet` (this repository)

```
crates/            portable and host crates (ADR 0003)
plugins/           first-party plugins: spotify, sonos, streamdeck, local-files, radio, rss,
                   local-output, card readers, mqtt, home-assistant, speech engines
sdk/               plugin SDK, project template, contract tests, simulators, example plugins
webui/             the TypeScript application
firmware/          the ESP32 host (after 1.0; a placeholder crate exists for the CI portability check)
packs/             sample and demo packs with public-domain content references
schemas/           generated JSON Schema, OpenAPI, AsyncAPI, WIT (published with releases)
docs/              the documentation site source, ADRs, architecture, this bootstrap set
packaging/         Docker, system packages, the Raspberry Pi image recipe
tools/             repository tooling (boundary checks, reference-image diff)
```

Rust code is one Cargo workspace; the WebUI is one package workspace. First-party plugins are released with the
core and are versioned with it until the plugin API reaches 1.0.

### Separate repositories in the `jukelet` organisation

| Repository | Why separate | When |
|---|---|---|
| `jukelet/community` | Indexes of community plugins and packs, the hardware compatibility list (OSS-7); contributions are data and get a lighter review | With the first community plugin; the catalogue itself is [arch] |
| `jukelet/homeassistant-jukelet` | A native Home Assistant integration lives in that ecosystem's language and distribution (C-15) | [arch] |
| `jukelet/jukelet.org` | Only if the site needs more than the generated documentation; includes the static sign-in relay page (Q-03) | With the public repository |

The plugin project template is generated from `sdk/` into a template repository by the release process, so that
authors can start from a clean repository without the project maintaining a second source.

### Rules

- Conventional Commits with a scope per top-level area (`core`, `webui`, `plugin-sonos`, `sdk`, `docs`, …);
  releases and changelogs are generated from them (OSS-3).
- The OSS-2 files (README, CONTRIBUTING, CODE_OF_CONDUCT, SECURITY, GOVERNANCE, MAINTAINERS, templates, CHANGELOG)
  are added before any code; LICENSE when the licence is chosen (C-13; chosen in ADR 0026).
- Ownership of areas is recorded in a CODEOWNERS file once there is more than one maintainer.

### Consequences

- Atomic changes across contract, core, plugins and documentation; one place to look.
- CI must be selective (run what a change affects) to stay fast as the repository grows.
- First-party plugins cannot have an independent release cadence before 1.0. After the plugin API is stable, a
  plugin can move out without changing its code.

### Rejected options

- **Everything in one repository, including community content**: gives outside authors no place of their own and
  mixes data contributions with code review.
- **A repository per component**: every contract change becomes a sequence of coordinated releases; too costly
  for a small team before the contract is stable.

## Reversibility

Splitting a directory into its own repository later keeps history with standard tooling and is cheap. Merging
repositories back is more work, which is why the starting point is the monorepo.
