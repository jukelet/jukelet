# 0033. Trusted time replaces an uncertain time that is ahead of it

- Status: accepted (2026-12-03, by the project owner, as decision D47 of [`plan-0.3.md`][plan-0.3])
- Date: 2026-12-03
- Requirements: NF-OFF-4, NF-OFF-5, F-RULE-1, F-RULE-2, scenario S-27; ADR 0018

## Context and problem statement

ADR 0018 gives the time service two rules that guard limits against a clock set back: the service never reports a
time earlier than one it has reported before, and the household date, which daily limits count by, only moves
forward.

The review of row A1 of [`plan-0.3.md`][plan-0.3] found a trap in them. Take a board whose clock module is set years
ahead, as after a flat battery or a wrong setting by hand. It starts with an empty state folder and no network, so the
system's clock is not synchronised, and it has nothing better: it reports that future time, uncertain, and the household
date is in the future. When the network comes and the clock is synchronised, the real time is earlier than the time
reported. The service may not report it, so its time stands still until the real time catches up, years later. The
household date stays in the future, and daily limits never open a new day. Nothing but deleting the state folder
gets the node out.

The trap needs a clock far ahead and no trusted time before it, which is rare, but it does not heal by itself and it
takes the limits away for good. This ADR changes ADR 0018 only where the trap lies; the rest of ADR 0018 stands.

## Considered options

1. **A trusted time replaces an uncertain one that is ahead of it**, once, and the household date with it; a time
   that was ever trusted still never goes back.
2. Keep ADR 0018 as written, and let the household reset the state by hand.
3. Count no days while time is uncertain: limits would not work on a node that starts without a network, against
   NF-OFF-1.
4. Refuse an uncertain time far ahead of a bound, such as the date the program was built: a guess, which does not
   catch a clock a few days or weeks ahead.

## Decision outcome

Option 1.

- When the time service gets a trusted time that is earlier than the time it reported, and every time it reported
  since it last had a trusted time was uncertain, it reports the trusted time. It says in the log how far it went
  back.
- The household date then becomes the date of the trusted time, once, if that is earlier. Counters of the dates
  after it are dropped, as no day after it has been lived.
- A time that was trusted, or persisted from a trusted one (source 4 of ADR 0018 after a trusted time), is never
  replaced by an earlier one, trusted or not: a clock set back by hand or by a wrong time server still cannot open a
  new day.

### Consequences

- A node with a clock far ahead recovers at the first synchronisation, without a hand.
- At worst one day's limits open early once: the uses counted under the wrong date are not carried to the true one,
  so a child may get a day's allowance twice on the day the clock is corrected. This favours the bypass, against the
  rule of ADR 0018 that the worst case favours the restriction; it happens only after a time that was never
  trusted, and once.
- A hardware clock that kept running (source 3 of ADR 0018) counts as trusted. Row D44 of [`plan-0.3.md`][plan-0.3]
  leaves it for later, and none is read now, so a clock module's time is uncertain today and this rule covers it. When
  source 3 is built, a hardware clock set ahead would be trusted and the trap would return. That row decides whether a
  hardware clock is trusted before a time from source 1 or 2 has confirmed it once.
- Row A1, built as ADR 0018 says, is changed to this rule before row B3 brings limits that count by the household
  date.

[plan-0.3]: https://github.com/jukelet/jukelet/blob/2a6a8ceacef1/docs/plan-0.3.md
