# 0043. A rule that a person sets off plays for the station's active profile

- Status: proposed (the owner chose this option on 2026-12-12; acceptance of this ADR is the owner's, by changing this
  line himself)
- Date: 2026-12-12
- Requirements: F-SES-1, F-SES-9, F-RULE-1, F-OUT-6; changes ADR 0014

## Context and problem statement

ADR 0014 fixes the owner of a session when it starts and sends progress, history and counters to that owner. Of
rules it says: "A rule without a profile uses the household profile, which keeps no history." Building that showed
what it costs where a rule that names no profile is set off by someone at a station:

- **Accounts.** The household profile's account streams on every station such a rule fires on. On devices that play
  with the account a request names, every station after the first is refused, because one account streams in one
  place at a time (F-OUT-6), and the parents' account can play on a child's speaker.
- **Limits.** What such a rule plays never counts for the profile that is active, also where that profile's own press
  set the rule off, so a child's presses can play past her limits through a rule of the household.
- **What plays.** Such a rule's play of the item the active profile plays does not go on with it; it starts the item
  where the household profile left it, as a session of its own.
- **Existing households.** Progress, series positions, history, accounts and counters of such plays would move from
  the active profile to the household profile without notice.

## Decision drivers

- What a person sets off at a station counts for, resumes for and streams with the profile that person listens as.
- Rules that nobody sets off at that moment (the clock, a timer, a webhook, an integration) need an owner that is no
  person, which keeps no history.
- A household can say which it means where the default does not fit.

## Considered options

1. Keep ADR 0014: every rule without a profile plays for the household profile.
2. A rule set off by a person at a station plays for the station's active profile; every other rule without a
   profile plays for the household profile. A rule's `play` can name either with `profile: active` and
   `profile: household`.
3. Every rule without a profile plays for the station's active profile, as before ADR 0014 was built.
4. Keep ADR 0014 as the default and add only the two words of option 2.

## Decision outcome

Option 2. It replaces the sentence of ADR 0014 quoted above; the rest of ADR 0014 stays.

- **Set off by a person.** A rule whose trigger is a press on a key of a station, and every rule in the chain that
  such a rule begins, plays for the profile active on the station at its play. So does a rule set off by what the
  press did: a profile switch that it made, and what it played or stopped (`playback`), directly or through the rules
  it set off. Whatever a person's press started carries this mark, also what the press waited for, as the entries of
  a container, and what a queue plays next by itself after it. A press on play and pause that goes on with what is
  paused is a control command: what is paused keeps what set it off, with or without the mark. A card is a press of
  this kind when cards come. The core cannot tell who pressed a key: a press through a virtual surface or by an
  integration counts as a press.
- **Not set off by a person.** A rule set off by the clock, a timer, an incoming webhook, an integration, inactivity,
  or a profile switch made through the API plays for the household profile. So does a rule set off by what plays
  (`playback`) where no person's press started it: what such a rule, a user of the remote or the API played. The
  household profile that the node makes keeps no history (ADR 0014); a profile of the household that
  `household.profile` names keeps what its own settings say.
- **Said in the rule.** `profile` in a rule's `play` names a profile, or is `active` for the station's active profile
  at the play or `household` for the household profile, whatever set the rule off. A rule written for a profile
  (`scope: { profile }`) plays for that profile unless its `play` names another.

What stays of ADR 0014: the owner is fixed when the session starts; progress, history and counters of what the
session plays go to its owner; control commands do not change the owner; the household profile that the node makes
keeps no history, while a profile that `household.profile` names keeps what its settings say.

### Consequences

- A household's existing rules set off by a press keep doing what they did before ADR 0014 was built: they play for
  the active profile, with its account, its limits and its progress.
- Rules of the clock and other automations play for the household profile on every station they fire on. On devices
  that play with the account a request names, every station after the first is refused unless the rule says
  `profile: active` or names a profile; the configuration's documentation says so.
- A rule's restrictions are still checked for the station's active profile (ADR 0009), whoever owns its play.

### Options not taken

- Option 1 lets a person's own presses escape that person's limits, and plays one account everywhere.
- Option 3 gives automations, which nobody sets off, a person's history, account and counters.
- Option 4 leaves the cost of option 1 in every household that does not write the words.
