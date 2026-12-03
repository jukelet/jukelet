# 0018. Time sources and offline operation

- Status: accepted (2026-12-03, by the project owner; the source list confirmed by R-13 of `risks.md`); a trusted
  time that is earlier than an uncertain one is taken as ADR 0033 says
- Date: 2026-11-29
- Requirements: NF-OFF-1 to NF-OFF-5, NF-OFF-7, NF-REL-2, F-RULE-1, F-RULE-2, scenarios S-16, S-27

## Context and problem statement

Daily limits and schedules depend on the date, and many target devices lose the time when unplugged. The PoC
compares the saved date with the system date, so a restart with a wrong clock either resets the limit or keeps
yesterday's forever. A limit must not reset after a restart without network (NF-OFF-4). Separately, everything
that does not need the internet must keep working without it, and tiles that do need it must say so (NF-OFF-1,
NF-OFF-2).

## Decision drivers

- A child must not gain stories by pulling the plug.
- A wrong clock must not fire an alarm at night.
- Rule evaluation must stay deterministic and testable with a controllable clock.

## Considered options

1. Trust the system clock.
2. Refuse time-dependent features until the clock is synchronised.
3. A time service that reports a time together with a confidence, plus rules for uncertain time.

## Decision outcome

Option 3.

### Time service

The time service is a port (A-7). It returns the current time, the household's time zone and a **confidence**:
*trusted* or *uncertain*. It is the only clock the core, rules and plugins use, and tests replace it.

Sources, in order of preference:

1. the operating system clock when it reports itself synchronised (network time, including a LAN time server);
2. a time source plugin, such as Home Assistant or another Jukelet node;
3. a hardware clock that kept running while powered off;
4. the **last known time**: the service persists the time regularly (with the journal's write budget) and at
   shutdown, and on start takes the later of the persisted time and the system clock.

Time is *trusted* when it comes from sources 1 to 3, *uncertain* otherwise. The service never reports a time
earlier than one it has reported before.

### Rules under uncertain time

- **Counters and daily windows** use the *household date*, which only moves forward. With uncertain time the date
  advances only when the device has been running, by its monotonic clock, long enough to have passed midnight
  since the last trusted or persisted time. A restart therefore never opens a new day by itself (S-27). When
  trusted time returns and shows a later date, the window rolls over once.
- **Standing restrictions** tied to a time of day (quiet hours) are evaluated with the uncertain time; when
  uncertain, a restriction that was active at the last known time stays active until the uncertain clock leaves
  its window by elapsed running time.
- **One-off scheduled actions** (alarm, "lullabies at 8 pm") do not fire while time is uncertain unless the rule
  says `when-uncertain: fire`. After a jump forward to trusted time, a schedule that was missed by less than its
  `catch-up` period fires once; older ones are skipped and logged.
- The panel shows a notice while time is uncertain, and the rule log records the confidence of each evaluation.

### Connectivity

- A connectivity service tracks three states per dependency: local network, internet, and each source's service
  reachability, from the outcome of real requests and a low-frequency probe.
- Playback resolution (ADR 0015) takes these states as input: an item with no plan because its source is
  unreachable gets the offline badge and gives feedback on press at once (NF-OFF-2).
- Recovery is event-driven: when a state returns, affected tiles are recomputed and sources resume; no restart
  (NF-OFF-5).
- Library screens render from the persistent metadata and artwork cache, so they look the same offline
  (NF-OFF-3); cache lifetimes follow the content policy of the source.
- The WebUI is served entirely by the node, including fonts and icons (NF-OFF-7).

### Consequences

- Limits hold across power cuts; the worst case favours the restriction (a new day starts late), never the
  bypass.
- After a long power cut without network, a limit stays "used up" until either time is trusted again or the
  device has run past midnight by its own count. A parent can reset the counter in the panel.
- Persisting the time adds small periodic writes; they share the journal's batching.

### Rejected options

- **Trust the system clock**: the PoC's behaviour and the failure described in NF-OFF-4.
- **Refuse until synchronised**: the product would be unusable offline, against NF-OFF-1.

## Reversibility

The policy for uncertain time is internal logic behind the time service and cheap to change. The
`when-uncertain` and `catch-up` rule options are part of the configuration schema.
