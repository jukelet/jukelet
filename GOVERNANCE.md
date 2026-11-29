# Governance

Jukelet is at its beginning and is run by one person, the project owner, who is also its only maintainer
([MAINTAINERS.md](MAINTAINERS.md)). This file describes how decisions are made today and when the description
changes.

## Roles

- **Contributors** send issues, pull requests, reviews, documentation, packs and reports about hardware. Anyone
  can be one; the rules are in [CONTRIBUTING.md](CONTRIBUTING.md).
- **Maintainers** review and merge pull requests, triage issues, handle vulnerability reports
  ([SECURITY.md](SECURITY.md)) and enforce the [Code of Conduct](CODE_OF_CONDUCT.md).
- **The project owner** accepts architecture decisions, chooses between options that the documents leave open,
  and appoints maintainers.

## How decisions are made

- The specification is [`docs/requirements.md`](docs/requirements.md). A change to it is a pull request like any
  other.
- A decision that is expensive to reverse is written as an architecture decision record
  ([ADR 0001](docs/adr/0001-record-architecture-decisions.md)). Anyone may propose an ADR; the project owner
  accepts or returns it. An accepted ADR is not edited apart from its status; a change of mind is a new ADR that
  supersedes it.
- Everything else is decided in the pull request or the issue where it comes up, by the maintainer who reviews
  it. Disagreement that cannot be settled there is decided by the project owner.

## Changes to this document

This arrangement fits a project with one maintainer. It is revised when a second maintainer is appointed: at that
point the file says how maintainers are added and removed and how they decide together, and a `CODEOWNERS` file
records who owns which area ([ADR 0019](docs/adr/0019-repository-structure.md)). Changes are made by pull request
and accepted by the project owner.
