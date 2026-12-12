# Jukelet – Plan of the documentation site

> Working plan, written 2026-12-11. It orders the work of [ADR 0041](adr/0041-documentation-site.md): the
> documentation site at `docs.jukelet.org`, in eight sections by reader. It belongs to no milestone and runs beside
> them, as [`plan-browser-demo.md`](plan-browser-demo.md) does. It is kept current: a pull request that finishes a
> row marks it in a few lines (what was written, what was not, what was not checked), and one that changes the order
> says why.

The work is done in **stages**, as the milestones' is. A stage is worked on in one session of a coding agent, which
starts from this document and from `AGENTS.md` and knows nothing else of earlier sessions: whatever a later stage
needs is written here or in the documents this one points to.

## 1. Where it starts

On 2026-12-11 (`main` at `2a6a8cea`) the documents under `docs/` are these:

| Document | Lines | From 1.0 on |
|---|---|---|
| `requirements.md` | 666 | Stays: the specification. It is revised to 1.0 first (M-1), with the identifiers listed in `docs/README.md` and the decisions of `open-questions.md` |
| `vision.md`, `scenarios.md`, `domain-model.md` | 721 | Stay. The vision feeds the Introduction, the scenarios feed the recipes, the domain model's glossary becomes the Glossary |
| `architecture/` (5 documents) | 869 | Stays, in Develop |
| `adr/` (39 records and the index) | about 3,500 | Stays; accepted records do not change |
| `roadmap.md`, `risks.md` | 946 | Stay in Project. Done milestones are shortened after 1.0; the risks are re-read and re-dated before 1.0 (an exit criterion) |
| `install.md` | 287 | Stays, in Run |
| `config-schema.md` | 2,388 | Changes. Its section 10 (schema 1 as built, about 1,840 lines with 105 decision numbers) gives way to the reference generated from the JSON Schema (C2); what is left is design |
| `plugin-api.md` | 819 | Changes. The draft WIT gives way to the contract in `crates/jukelet-plugin-api/wit/` and its generated reference; the rest becomes the guide of Extend. Section 14 still names plan rows and decisions in its paragraph on the contract's versions and in its table, which a page of the site does not: they go with that rewrite |
| `plan-0.1.md` to `plan-0.6.md`, `plan-browser-demo.md` | about 3,300 | Go, after what they know has moved (A2 to A7) |
| `open-questions.md`, `bootstrap-prompt.md` | 465 | Go after the revision of `requirements.md` (E2) |
| `README.md` | 90 | Becomes the front page of the site (E2) |

In the repository's root, `README.md`, `CONTRIBUTING.md`, `GOVERNANCE.md`, `SECURITY.md`, `MAINTAINERS.md` and
`CODE_OF_CONDUCT.md` stay; the site includes them rather than copying them (M4). `CHANGELOG.md` is empty until
releases write it (OSS-3).

**Where the site is published.** `jukelet.org/docs/` serves these documents today. The website's private repository
builds them from the revision in its `docs-revision.txt` (`757ceba9` on 2026-12-11). It adds a page on trying the
demo (its `content/getting-started.md`), inserts that page before the heading `# The project` of `SUMMARY.md`,
draws the Mermaid diagrams in the browser with modules it serves itself, and deploys to Cloudflare Workers when its
workflow is run by hand. `docs.jukelet.org` has no DNS record yet. Since A1 the heading `# The project` is gone, so
the website's build no longer inserts its page when its revision moves past A1; B2 settles this.

**What is missing, by reader.** Nothing is written for a household. For a maker there is the installation and
nothing on configuration, backups, updates or the log outside the plans and `CONTRIBUTING.md`. For a plugin author
there is the draft contract only. Contributors have `CONTRIBUTING.md` and the architecture, but no guide to a first
contribution and no issue labelled "good first issue". There is no reference of the command line or of MCP, and no
compatibility list (OSS-7).

## 2. Decisions the plan waits for

Only the owner decides these. A stage that depends on an open decision stops at it and asks. The numbers follow the
highest of all `docs/plan-*.md`, as section 2 of `plan-0.3.md` says; D320 to D329 were set aside for this plan while
other sessions numbered theirs.

| No. | Decision | Recommendation | Needed by | State |
|---|---|---|---|---|
| D320 | The sections of the site: eight by reader (Introduction, Use, Devices and services, Run, Extend, Reference, Develop, Project) | As in ADR 0041 | A1 | decided by the owner on 2026-12-11: as recommended |
| D321 | The address: `docs.jukelet.org` or `jukelet.org/docs` | `docs.jukelet.org` | B1 | decided by the owner on 2026-12-11: `docs.jukelet.org` |
| D322 | Accepted ADRs that name a plan get a link to it at a fixed revision, the one change of an accepted ADR besides its status | Allow it once | A1 | decided by the owner on 2026-12-11: allowed |
| D323 | When what the plans know moves to the site: from now on, or in 0.8 as the roadmap says | From now on | A2 | decided by the owner on 2026-12-11: from now on |
| D324 | Accept ADR 0041 (publication from this repository by Cloudflare Workers, two versions, generated reference, tested recipes) | Accept | B1 | decided by the owner on 2026-12-12: accepted |

## 3. Rules for every row

- One row is one pull request, pushed once when it is ready. A row that changes only documents is read through once
  more by its author; one that changes code or a workflow is reviewed as `AGENTS.md` says.
- A page is short, in short steps and plain words, without citing ADRs (ADR 0041, "Clear and short"). A diagram or
  a simple picture is welcome where it says more than words, not required. A Mermaid diagram is drawn on the
  published site from B1 on, and on `jukelet.org/docs/` already.
- A page says what holds on `main` for every device of its kind. What one trial showed stays in its pull request.
  Examples use made-up addresses, names and serial numbers.
- A page of Use, and the household's part of a device page, needs no terminal. Where a step still needs one, the
  page says that it is for makers until the WebUI can do it.
- A row copies what a plan knows to a page and leaves the plan as it is; plans are removed whole (A7). A lasting page
  never names a plan, except by a link at a fixed revision (ADR 0041).
- Before pushing: `mdbook build docs` and `python3 tools/check-docs-site.py`, and the lines of Markdown at most 120
  characters (tables aside).

## 4. Stages

### A. The outline, and what the plans know

A1 to A4 are one pull request: the pages of A2 to A4 need the outline of A1, and a second pull request would have
had to wait for the first or stand on it.

- **A1** ADR 0041; this plan; `SUMMARY.md` in the eight sections, with every planned page as a draft chapter; the
  ADRs that name a plan link to it at `2a6a8ceacef1` (D322); the section "Documentation" of `AGENTS.md` and a line of
  the pull request template. *Written 2026-12-11.*
- **A2** Devices and services, from what 0.1 to 0.3 know: Stream Deck, Sonos speakers, the node's own audio output,
  local files, radio and podcasts. Each page has the headings of ADR 0041 but the support level, which comes with
  C5, and only facts checked against the code;
  what was not checked was left out (a deck that loses its images after a USB suspend, a deck that fails once after
  a restart, macOS's Local Network permission, a share that hangs). *Written 2026-12-11.*
- **A3** Run: configuration (layers, merging, the state folder, `config check`, `show` and `diff`), backups
  (`jukeletd backup` and `restore`) and the log. *Written 2026-12-11.* Left for later rows:
  - `CONTRIBUTING.md` still describes running a node, its devices, `--media`, `--hooks`, the log and backups at
    length; it should keep what a contributor needs and link to these pages;
  - `install.md` copies the state folder with `cp -a` and `tar`, where it could point to Backups; its table of the
    state folder lacks `speech/` and `state.lock`; it asks to open the port of the speakers' news, which the node
    picks anew at each start; and it says that Spotify replaces a sign-in's token at each use, which the trials of
    0.4 did not see.
- **A4** Use, as 0.2 and 0.3 built it: keys, what a key shows, holding and double presses, oops, series, profiles
  and favourites. *Written 2026-12-11.* Collections, modes and limits are left for the pages of the panel (M1), where
  a household meets them.
- **A5** What 0.4 knows, once 0.4 is closed: Spotify and Spotify Connect, signing in from the WebUI, searching, and
  the detailed level of the log.
- **A6** Network, security and privacy: which ports the node opens and to whom (the API on the machine itself,
  `--media`, `--hooks`, the speakers' news), that a node is not to be reached from the internet, what the state folder
  and the log hold. Then troubleshooting headed by what a household sees, from the symptoms the plans list.
- **A7** Plans 0.1 to 0.4 are removed, after A2 to A6 and once code no longer names them (rows M6 and M7 of
  `plan-0.5.md`). Lasting documents that still name a plan get a link at a fixed revision or lose the mention first:
  on 2026-12-11 these were `risks.md`, `config-schema.md`, `roadmap.md`, `requirements.md`, `architecture/` and
  `CONTRIBUTING.md`. The same is done for each later plan when its milestone closes.

### B. Publication

- **B1** `docs.jukelet.org`. A job of `docs.yml` builds the site from `main` and publishes it with `wrangler` to
  Cloudflare Workers (Static Assets), as `auth.jukelet.org` is. Until the first release, the root and `/dev/` both
  show `main`, and every page says that it describes no release yet. Mermaid is drawn, with modules served from the
  site itself as the website does today. The owner adds a Cloudflare token as a secret of an environment that only
  `main` can use. The job's workflow is reviewed. Needs D324.
- **B2** The website: `jukelet.org/docs/` leads to `docs.jukelet.org` by a redirect rule in the zone (the owner);
  the website's build stops building the documentation and links to it; its page on trying the demo moves to the
  Introduction here. In the website's repository, after B1.
- **B3** Two versions: from the first release, the root shows the release and `/dev/` shows `main`. With the
  releases of 0.8.

### C. Generated reference

Each generator writes Markdown under `docs/reference/` and CI fails when the committed file differs from what it
writes, as for `webui/src/api-types.ts`.

- **C1** The command line, from the argument definitions of `jukelet` and `jukeletd`.
- **C2** The configuration, from the JSON Schema of configuration schema 1, `schemas/config.json`, which the core
  generates from the types it reads a document into; its descriptions are written for people who write
  configuration. It replaces section 10 of `config-schema.md`.
- **C3** The application API, from `schemas/openapi.json` and `schemas/asyncapi.json`.
- **C4** The MCP tools, with the MCP adapter of 0.6.
- **C5** The compatibility list and the generated part of each device page, from the plugins' manifests and
  declared forms (F-OUT-5, OSS-7), with the level of each device from a file kept by hand; the device pages show
  their level from then on.
- **C6** The plugin contract from its WIT, with the SDK of 0.7; it replaces the draft WIT of `plugin-api.md`.

### M. Pages that come with their milestones

- **M1** Use: getting started with the setup code, and the panel page by page, as 0.5 builds users and the panel
  (ADR 0023).
- **M2** Recipes. Each recipe's configuration is a file that CI checks with `jukelet config check`, which does not
  start plugins: a recipe's plugin settings are checked once they can be read from the plugins' declared forms.
  They come from the scenarios and from V-8: a limit on stories, bedtime, the sleep timer, "what's this song".
- **M3** Extend, with the SDK of 0.7. S-12 is its test: a plugin by someone outside the team, written from the SDK
  and these pages alone.
- **M4** Develop and Project: `CONTRIBUTING.md`, `GOVERNANCE.md` and `SECURITY.md` included with `{{#include}}`,
  with their links made to hold in both places; a guide to a first contribution; the first issues labelled "good
  first issue" (open work of M0).
- **M5** Releases and support, and the changelog, with the channels of 0.8 (NF-PLAT-5, OSS-3).

### E. Before 1.0

- **E1** The two households of the exit criterion of 1.0 set up and use their node from the site alone. What they
  ask goes into the troubleshooting pages.
- **E2** `docs/README.md` becomes the front page. `open-questions.md` and `bootstrap-prompt.md` are removed once
  `requirements.md` is revised to 1.0.

## 5. What other projects show

Read on 2026-12-11. Each is a music server or a Rust program with a mix of readers like Jukelet's.

- **Mopidy** (`docs.mopidy.com`, Zensical, versions on Read the Docs): sections Get started, Extensions, Guides,
  Reference and About. Its configuration reference gives every key a heading of its own (`core/cache_dir`), so any
  key can be linked to. Its troubleshooting begins with showing the effective configuration and logging more, which
  for Jukelet are `jukelet show` and the detailed level of the log. A page on versioning says what a release
  promises. Its guide for a Raspberry Pi goes through SSH, which ADR 0041 rules out for a household.
- **Music Assistant** (`music-assistant.io/documentation/`), the nearest to Jukelet's household:
  - an entry by task ("Install", "Listen to…", "Stream to…") and a page on how the parts fit together;
  - settings pages that follow the screens of the app one by one;
  - one page per provider with the same headings: Features, Configuration, Settings, Known issues;
  - troubleshooting headed by symptoms, with "how to report an issue";
  - a page on its release cycle.

  It keeps more than a hundred such pages by hand; C5 generates their skeleton instead.
- **SolidCraft** (`docs.solidcraft.io`, mdBook): an introduction that says plainly what works; a user guide, a
  developer guide and a reference of its commands generated from their schemas. `CONTRIBUTING.md` is included, not
  copied. Its pictures are made by its build, it has pages on updates and privacy and on managed installations, and
  its troubleshooting is headed by the exact messages a user sees. Its design notes stay in `docs/`, outside the
  book.
