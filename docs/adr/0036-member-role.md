# 0036. The user role Parent is named Member

- Status: accepted (2026-12-06, by the project owner)
- Date: 2026-12-06
- Requirements: F-USR-1; ADR 0013

## Context and problem statement

ADR 0013 builds three roles into the node: Administrator, Parent and Guest [arch]. The middle one may play from
the remote, edit screens, series, cards, rules and limits, correct progress and counters, see the history of the
profiles it is permitted, activate its own private profile, override standing restrictions and manage public
profiles; it may not manage users, tokens, plugins, sources, secrets or updates.

The name says a family relation, not what the role may do. Jukelet is a jukebox for any household, and also for a
place such as a café or a waiting room, where the people who look after the music have this role and are nobody's
parents. The positioning chosen in Q-01 describes a home jukebox with limits for children as one of its uses, not as
its purpose; a role named after parents says the opposite in every screen and document that names it.

Nothing is built yet: users and roles come with milestone 0.5 (ADR 0023), so the name exists only in documents.

## Considered options

1. **Member.** Administrator, Member, Guest: the set people know from shared tools and home apps; it reads the same
   at home and in a venue.
2. **Manager.** It matches the definition of a user ("who manages"), but sounds formal at home.
3. **Editor.** It says too little: the role also controls playback, sees history and overrides restrictions.
4. **Keep Parent.**

## Decision outcome

Option 1. The role of ADR 0013 named Parent is named Member; its permissions do not change. Administrator and Guest
keep their names, and so do the profile templates of F-PRF-1 (child, adult, senior, party), which name a starting
set of settings for a profile, not a person's role.

### Consequences

- F-USR-1, the glossary of `requirements.md`, `domain-model.md`, the threat model and scenario S-10 name the role
  Member. The table of ADR 0013 is read with Member for Parent.
- The API, the panel and the configuration name the role `member` when they are built.
- The documents describe a person who manages as a user and a person who listens as a listener with a profile,
  as the model already separates them, and not as a parent and a child.
