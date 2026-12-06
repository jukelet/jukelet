# 0013. Profile and user model

- Status: accepted (2026-12-01, by the project owner); its role Parent named Member by ADR 0036 (2026-12-06)
- Date: 2026-11-29
- Requirements: F-PRF-1 to F-PRF-13, F-USR-1, F-USR-2, F-CS-5, F-CS-8, F-CS-9, F-WEB-1, NF-PRIV-1; decisions Q-05,
  Q-06, C-04, C-05

## Context and problem statement

Jukelet must know who is listening (to apply limits and keep progress) and who is managing (to authorise changes),
and these are different people: a child has a profile and no account. Surfaces are shared, a browser can be both a
remote and a wall tablet, some profiles must stay invisible on devices, and time-of-day set-ups such as "Evening"
must not erase the listener's limits (Q-05).

## Decision drivers

- A child must never end up with fewer restrictions because an adult forgot something (F-PRF-8).
- A private profile must leave no trace on devices (NF-PRIV-1).
- The model must answer, for every command: whose restrictions apply, and whose state changes.

## Considered options

1. Profiles only: a profile is both listener and login.
2. Profiles and users, with time-of-day set-ups as further profiles (the requirements' initial model).
3. Profiles, users, stations and modes as four separate concepts.

## Decision outcome

Option 3.

### Profile – who is listening

- Holds: attached screens with per-profile overrides, behaviour settings (ADR 0010), rules and limits, volume
  limit, content filter, exploration permissions, default output, source account, voice and language, theme,
  session protection, and switches for history, statistics and progress (F-PRF-6).
- Owns listener state: progress, counters, favourites, history.
- **Public** profiles may be selected on stations where they are listed (F-PRF-9), optionally behind a PIN or a
  card (F-PRF-4, F-PRF-10).
- **Private** profiles are never listed, never named on a surface, in MQTT or in Home Assistant, and can be
  activated only by a user with the permission, from the WebUI, API or MCP. A rule or a card cannot activate one.
  While active on a station its screens are shown there; widgets and external state report the neutral value
  `private` (C-04). The automatic return to the station's default profile cannot be disabled for a private
  profile (F-PRF-8).
- Profiles are created from templates (child, adult, senior, party) and can be cloned (F-PRF-1).

### Station – where

Every surface belongs to one station (ADR 0011). The station holds the active profile, the active mode, the
default profile, the list of selectable public profiles and the return policy. "Inactivity" means no input on any
surface of the station; a public profile may be configured to stay while its own session is playing (F-PRF-12).

A profile card ("it's me") switches the station it is tapped on, if the profile is selectable there; elsewhere it
gives feedback. A card replaces the PIN only if the profile allows it (C-05).

### Mode – what applies now

A mode is an overlay on a station or on a profile wherever it is active: a set of visible screens, behaviour
overrides (rung 10 of ADR 0010) and rules that are active only while the mode is. Rules switch modes on and off.
A mode does not change the active profile, so limits, progress and history continue (invariant 7).

### User – who manages

- An account for the WebUI, API and MCP with a role. Roles are sets of permissions; three are built in:

| Permission | Administrator | Parent | Guest [arch] |
|---|---|---|---|
| Control playback from the remote | yes | yes | within party limits |
| Edit screens, series, cards | yes | yes | no |
| Edit rules and limits; correct progress and counters | yes | yes | no |
| View history and statistics | all profiles | permitted profiles | no |
| Activate private profiles | own and permitted | own | no |
| Override standing restrictions | yes | yes | no |
| Manage profiles | yes | public profiles | no |
| Manage users, tokens, plugins, sources, secrets, updates | yes | no | no |

- A user may have an **acting profile**: what the user plays from the remote is owned by that profile. Without one,
  the household's default profile for users is used.
- **Tokens** belong to a user, carry a subset of the user's permissions as scopes (read, control, administration,
  each optionally limited to profiles) and can be revoked (F-USR-2).

### Two ways to use a browser (Q-06)

- A **virtual surface** is a surface in a browser tab. It belongs to a station, has that station's active profile
  and obeys it like a physical device. An administrator may allow one to be opened without sign-in (a wall
  tablet); it then exposes nothing but that surface.
- The **remote of a signed-in user** is not a surface. Its commands carry the user as origin: profile-scoped
  restrictions do not apply, output-scoped restrictions do, with the override path of ADR 0009 (C-01).

### Consequences

- For every command the origin (station or user) decides the restrictions, and the owning profile decides where
  state goes; both are explicit fields of the command context (A-3).
- Four concepts must be explained to users. The wizard creates a default set (one station per device, a Family
  profile, an administrator) so that a beginner meets only "profile".
- A household where the child uses a parent's unlocked phone has no child protection in the remote. That is stated
  in the documentation; the virtual surface is the tool for a child's tablet.

### Rejected options

- **Profiles only**: children would need credentials, or administration would be reachable from a child's
  profile.
- **Time-of-day profiles**: switching to "Evening" moves limits, progress and history to another listener; a
  schedule would then lift a daily limit (S-23).

## Reversibility

Adding permissions or roles is cheap. The split between profile and mode is visible in configuration and in
listener state; merging them later would need a migration of both.
