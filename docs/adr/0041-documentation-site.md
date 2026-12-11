# 0041. The documentation site

- Status: proposed (the owner chose its sections, its address, the change of links in accepted ADRs and its start
  in conversation on 2026-12-11; the owner accepts it by changing this line)
- Date: 2026-12-11
- Requirements: V-7, OSS-5, OSS-7, NF-I18N-1, the personas of section 3.2 of `requirements.md`; changes ADR 0019

## Context and problem statement

OSS-5 asks for documentation as a website for users, administrators, plugin authors and core contributors, with
recipes, the ADRs and a guide to a first contribution. OSS-7 asks for a hardware compatibility list, and V-7 makes
the documentation part of 1.0, not an afterthought.

What exists on 2026-12-11 is the documentation of the bootstrap: the specification, the design and the decisions,
one page on installing a node, and the plans of the milestones. mdBook builds it from `docs/` in CI, where
`tools/check-docs-site.py` checks that every document is listed and that no link leads nowhere. The private
repository of the website builds it again from a revision pinned in its `docs-revision.txt`, adds a page on trying
the demo and renders the Mermaid diagrams. It publishes the result at `jukelet.org/docs/`.

Nothing is written for a household, which knows neither YAML nor SSH (section 3.2 of `requirements.md`), nor for a
plugin author. What a maker needs to set up a node and its devices is mostly in the plans of the milestones, in
sections such as "What is known about Sonos speakers". Those plans are working documents and will be removed. Yet
code, accepted ADRs and other lasting documents name them.

Three projects close to Jukelet were read on 2026-12-11:

- **Mopidy** (`docs.mopidy.com`): Get started, Extensions, Guides, Reference and About. Its configuration reference
  has a heading for every key.
- **Music Assistant** (`music-assistant.io/documentation/`): an entry by task ("I want to…"), settings pages that
  follow the screens of the app, and one page per provider with the same headings: Features, Configuration,
  Settings, Known issues. Its troubleshooting is headed by symptoms.
- **SolidCraft** (`docs.solidcraft.io`), a Rust project built with mdBook: a user guide, a developer guide and a
  generated reference. It includes `CONTRIBUTING.md` instead of copying it, and its pictures are made by its build.

## Decision drivers

- Each kind of reader finds their part without reading the others'. A household never needs a terminal.
- A reader sees how things fit at a glance, with little text, and a diagram where one says more than words.
- What a page says about the program holds for the version its reader runs. What can be generated is generated, so
  that it cannot drift from the code.
- The documents that bind the project (requirements, ADRs, scenarios) keep the paths that code and pull requests
  point to.
- One site generator, which CI already runs, is enough to keep.
- A plan can be removed without breaking a link.

## Considered options

1. One mdBook site at `docs.jukelet.org`, built and published from this repository, in eight sections by reader.
2. The site as today, built by the website's private repository from a pinned revision at `jukelet.org/docs/`, with
   sections added.
3. Another generator with versions and translations built in: Starlight, or Zensical (the successor of MkDocs
   Material, used by Mopidy).
4. Separate places per reader: pages for households on the website, and Markdown read on GitHub for everyone else.

## Decision outcome

Option 1.

### Sections

| Section | For | What it holds |
|---|---|---|
| Introduction | everyone | What Jukelet is, how its parts fit together (node, control surfaces, outputs, sources, WebUI, MCP, plugins), the demo, what works in this version |
| Use | a household | Getting started from a phone, everyday use of keys, cards and screens, the panel page by page, troubleshooting headed by symptoms |
| Devices and services | households and makers | One page per output, control surface, source and integration, each with What works, Setup, Settings, Known issues and its support level; the hardware compatibility list (OSS-7) |
| Run | makers and administrators | Installation per platform and tier (ADR 0025), configuration as text (ADR 0005, ADR 0028), recipes, backups, updates, logs, network, security and privacy |
| Extend | plugin authors | A first plugin from the SDK's template, extension points, manifest and permissions, testing with simulators and contract suites, compatibility and deprecation |
| Reference | everyone | The command line, the configuration schema, the application API, MCP tools, the plugin contract, the glossary |
| Develop | contributors | Contributing, a first contribution, architecture, domain model, flows, test strategy, performance budgets, threat model, releasing |
| Project | everyone | Vision, requirements, scenarios, ADRs, roadmap, risks, governance, security policy, releases and support, changelog |

- **Clear and short.** A page does one job and fits on a screen or two, in short steps. A diagram of how the parts
  connect, or a tile or a screen made by the build, is welcome where it says more than words; it is not required.
  A page of Introduction, Use, Devices and services or Run describes what is, in plain words; it does not cite ADRs
  or tell how a choice was made. Detail that few readers need goes to Reference, or is left out.
- **Pages.** Existing documents keep their paths: `docs/SUMMARY.md` places them in a section. New pages go into a
  folder named after their section: `use/`, `devices/`, `run/`, `extend/`, `reference/`, `develop/`; pages of
  Introduction and Project stay at the top of `docs/`, where the documents of Project already are. A page that is
  planned but not written is listed as a draft chapter (`- [Title]()`), so that the outline shows what is missing.
  Documents in the repository's root (`CONTRIBUTING.md`, `SECURITY.md`, `GOVERNANCE.md`) are included in the site
  with mdBook's `{{#include}}`, not copied.
- **Generated reference.** Every reference that can be derived from the code is generated and checked in CI, like
  the other generated files:
  - the command line from the definitions of its arguments;
  - the configuration from the JSON Schema of configuration schema 1, which replaces section 10 of
    `config-schema.md`;
  - the application API from `schemas/openapi.json` and `schemas/asyncapi.json`;
  - the plugin contract from its WIT;
  - the MCP tools from the node's definitions of them;
  - the compatibility list, and the part of each device page that lists forms and settings, from the plugins'
    manifests and declared forms. The level of each device in the list (supported, reported by the community, does
    not work, as OSS-7 asks) cannot be derived: it is a file kept by hand, which reports from households change.

  Text written by hand adds what a schema cannot say: why, and what to watch for.
- **Recipes are tested.** A recipe's configuration is a file that CI checks with `jukelet config check`, so that a
  recipe does not stop working when the schema changes. That command does not start plugins; a recipe's plugin
  settings are checked too once they can be read from the plugins' declared forms, and until then its page says they
  are not.
- **A household needs no terminal.** The pages of Use, and the parts of the device pages meant for a household,
  describe only what the WebUI and the devices do. Command lines belong to Run, Develop and Reference. Where a step
  still needs the command line, the page says so and says that it is for makers until the WebUI can do it.
- **Documentation changes with the code.** A pull request that changes what a reader sees changes its page in the
  same pull request: a command, a setting, a device's behaviour or a message. The pull request template asks for
  it.
- **Pictures are made, not taken.** The build makes them: tiles with `jukelet-render`, and screens of the WebUI in
  its end-to-end tests. Nobody takes a screenshot by hand.
- **Facts, not trials.** A page states what holds for every device of its kind, as code comments do. What one trial
  showed (a model, a firmware, a date) is evidence, and stays in the pull request or the plan. Examples use made-up
  addresses and names.
- **Language.** English (NF-I18N-1). The documentation is not translated in 1.0.

### Address and publication

- The site is served at `https://docs.jukelet.org`, the name the owner chose on 2026-12-11.
- This repository's CI builds it with mdBook. It is published as static files by Cloudflare Workers, as
  `jukelet.org` and `auth.jukelet.org` are.
- **Two versions.** The root holds the documentation of the latest release, and `/dev/` holds that of `main`, which
  is published on every merge. Until the first release, the root also shows `main`, and every page says that it
  describes no release yet.
- Mermaid diagrams are drawn on the site, not shown as their source.
- `jukelet.org/docs/` leads to `docs.jukelet.org` by a redirect in the domain's zone. The website keeps its own
  pages and links to the documentation, but no longer builds it. Its page on trying the demo moves to the
  Introduction.

### Plans and other working documents

- The plans (`docs/plan-*.md`) are working documents. When a milestone is closed, whatever its plan knows that a
  reader of the program needs moves to the pages of the site. The plan is then removed, once no lasting document
  and no code points to it.
- A lasting document never sends its reader to a plan by its name or its path. It names a requirement, an ADR or a
  scenario instead, or it links to the plan at a fixed revision:
  `https://github.com/jukelet/jukelet/blob/<commit>/docs/plan-0.4.md`.
- The ADRs that name plans today get links to them at a fixed revision. For the accepted ones, the owner allowed
  this one change on 2026-12-11; what they decide does not change.
- `open-questions.md` and `bootstrap-prompt.md` are removed once `requirements.md` is revised to 1.0 (M-1).

### Consequences

- ADR 0019 allows the website's repository "only if the site needs more than the generated documentation". That
  repository no longer builds the documentation at all, and its row in ADR 0019 changes with this record.
- The documentation of `main` reaches readers with each merge, without a change in a private repository.
- There is one more deployment, with a Cloudflare token kept as a secret of this repository and used only by a job
  that runs on `main`.
- The generators are code to write: the command line's reference, the JSON Schema of the configuration, the
  reference of the MCP tools and of the plugin contract, the compatibility list. Until each exists, its draft
  chapter stays a draft.
- The site grows with each milestone from now on instead of being written in 0.8, which still completes it.
- mdBook has neither versions nor translations of its own: the two versions are two builds, and translating the
  household's pages after 1.0 would need a tool beside mdBook or another generator.
- The headings of `SUMMARY.md` change. The website's build looks for one of them (`# The project`) to insert its
  page on the demo, and has to change when its pinned revision moves past this record.

### Rejected options

- **The site as today**: a change of the documentation reaches readers only when someone moves a revision in a
  private repository. A version that follows `main` cannot exist that way, and no one outside can see how the
  published pages were built.
- **Another generator**: versions, translations and a better search come with a Node or Python toolchain beside
  Rust. Every page and the checks of CI would move as well. mdBook is enough for SolidCraft, a Rust project with a
  similar mix of readers. This is worth revisiting if the household's pages are to be translated.
- **Separate places per reader**: OSS-5 asks for one website for all four kinds of reader. Two places would
  duplicate navigation, search and the generated reference, and a maker who is also a household member would need
  both.

## Reversibility

The address is the costly part, because households, forums and search engines will link to it. Sections and pages
can move at little cost: mdBook writes redirects for moved pages (`[output.html.redirect]`). The pages are
Markdown, so moving them to another generator costs the build and the checks, not the text.
