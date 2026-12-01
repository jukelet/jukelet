# 0014. Playback session model

- Status: accepted (2026-12-01, by the project owner)
- Date: 2026-11-29
- Requirements: F-SES-1 to F-SES-9, F-PRG-6, F-PRG-9, F-RULE-1, F-OUT-6, F-OUT-7, scenarios S-14, S-15, S-21, S-22

## Context and problem statement

Several stations with different profiles, signed-in users and rules control the same speaker. Section 5.11 of the
requirements proposes a model and asks for it to be checked against the scenarios and improved. Open points were:
who owns what a rule or a user starts, what happens to playback started outside Jukelet, how groups behave, and
what a protected session blocks.

## Decision drivers

- Limits and progress must go to the listener who chose the content, not to whoever touched the volume.
- A takeover must never lose the place in a story.
- The model must work with outputs that report little (no queue, no position).

## Considered options

1. No sessions: the output's current state is all there is; counters go to whoever pressed last.
2. One session per profile, moving between outputs.
3. One current session per output or group, owned by a profile, with suspended sessions remembered.

## Decision outcome

Option 3, the requirements' proposal, with the additions below.

### Session

A session belongs to one output or output group and has: an owner profile (absent for a foreign session), the
origin that started it (station, user, rule), the source account in use, the queue or context as far as Jukelet
knows it, the current item and position, and a state.

```mermaid
stateDiagram-v2
    [*] --> Starting: play command accepted
    Starting --> Playing: output reports audible
    Starting --> Ended: timeout or error
    Playing --> Paused: pause
    Paused --> Playing: resume
    Playing --> Interrupted: announcement
    Interrupted --> Playing: announcement finished
    Playing --> Suspended: taken over
    Paused --> Suspended: taken over
    Suspended --> Starting: owner resumes
    Suspended --> Ended: expired or replaced
    Playing --> Ended: queue finished or stopped
    Paused --> Ended: idle timeout
```

- **Starting** lasts until the output reports that sound is audible; surfaces show the hourglass, and further play
  presses for the same output are dropped (PoC behaviour). A timeout ends the session with feedback.
- **Interrupted** is entered only by Jukelet's own announcements and is invisible to progress, history and
  limits (F-PRG-9).

### Ownership (F-SES-1, F-SES-9)

The owner is fixed when the session starts: the station's active profile, the user's acting profile, or the
profile named by the rule. A rule without a profile uses the household profile, which keeps no history. Progress,
history and counters of everything the session plays go to the owner, including items started automatically by
"what plays next"; whether those count towards a limit is the limit rule's choice (F-RULE-1).

Control commands (pause, volume, next, seek) do not change the owner. They are checked against the restrictions
of whoever issues them (F-SES-2, ADR 0009).

### Takeover (F-SES-4, F-SES-5)

A play command on an output with a current session is a takeover.

1. If the current session's owner profile has session protection and the command comes from another profile, it
   is refused with feedback. Protection does not block output-scoped rules, commands from the owner, or users
   with the override permission.
2. Otherwise the current session is **suspended**: position, item, queue and volume are recorded and the item's
   progress is written as on a pause. The new session starts.
3. One suspended session is remembered per owner profile and output, for a configurable time (default 12 hours).
   The owner resumes it with "back to mine" from any station in that profile or from the remote. Resuming is
   itself a takeover of whatever plays now.

### Foreign sessions (F-SES-8)

When an output reports playback that Jukelet did not start, or a Jukelet session's item is replaced by another
client, the Jukelet session is suspended (its position stored) and a foreign session is shown: metadata on the
now-playing tile, no owner badge. Pause and volume work within the issuer's restrictions; nothing is recorded;
a foreign session is never resumed by Jukelet.

Detection depends on output capabilities: change events where available, otherwise comparison of the reported
item with the expected one at each poll. An output that can report neither declares so, and takeover detection is
then limited to "playback stopped unexpectedly".

### Display (F-SES-6)

A station shows the session of its default output: the owner as a profile badge, or "another profile" when the
owner is private and the station is in a different profile. Track metadata is always shown.

### Output groups (F-SES-7)

- A group is an output for the purposes of this ADR; it has one current session.
- Restrictions of every member apply to the group and the strictest wins per key (ADR 0009). A volume ceiling is
  applied per member.
- Joining output B to a group playing session S suspends B's own session (resumable after B leaves) and extends S.
- Splitting leaves the session with the group's coordinator; outputs that leave have no session, and their own
  suspended session, if still remembered, can be resumed.
- Groups changed outside Jukelet are followed from the output plugin's topology events.

### Source accounts (F-SRC-10)

A session records the source account it uses. Before starting a session that needs an account already streaming
elsewhere, the core knows it would stop that stream: from the remote it asks first; from a station it proceeds as
a takeover of that other session, subject to its protection (S-21).

### Consequences

- Scenarios S-14, S-15, S-21 and S-22 are expressible without special cases.
- Suspended sessions restore only what Jukelet knows; for an output without queue access the restore is "this item
  at this position" and the rest of the earlier queue is rebuilt from the stored context where possible.
- Remembering sessions is state that must be cleaned up; the expiry time does that.

### Rejected options

- **No sessions**: cannot attribute limits correctly and cannot resume.
- **Session per profile**: one listener can then only play in one place, and "what is playing on this speaker"
  needs a second concept anyway.

## Reversibility

The session state machine is internal. Ownership rules affect recorded history and counters; changing them later
would not rewrite the past but would change limit behaviour, so it needs a release note, not a migration.
