# 0001. Record architecture decisions

- Status: proposed
- Date: 2026-11-29

## Context and problem statement

Jukelet is meant to live for years and to be extended by people who were not present when its shape was decided.
The bootstrap prompt requires every architectural decision to be justified, recorded and reversible where that is
cheap.

## Decision outcome

Architecture decisions are recorded as MADR documents in `docs/adr/NNNN-title.md`.

- Numbers are assigned in order and never reused.
- Status is one of *proposed*, *accepted*, *superseded by NNNN*, *rejected*. An accepted ADR is not edited apart
  from its status line; a change of mind is a new ADR.
- Each ADR names the requirements it serves by identifier, the options considered, why the others were rejected,
  what would make us revisit the decision, and how expensive reversing it is.
- An ADR that relies on a fact about an external service or library gives the source and the date it was checked.
- Requirements proposed by an ADR get a new identifier and a milestone tag and are added to `requirements.md` with
  the next revision of the specification.

All ADRs written during the bootstrap are *proposed* until the project owner accepts them.

## Consequences

- Reviewers can challenge a decision by reading one page.
- The ADR set has to be kept consistent by hand; `docs/adr/README.md` is the index and shows the status of each.
