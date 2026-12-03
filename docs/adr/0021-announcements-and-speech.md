# 0021. Announcements and speech

- Status: accepted (2026-12-03, by the project owner)
- Date: 2026-11-29
- Requirements: F-OUT-7, F-OUT-8, F-ACT-8 to F-ACT-11, F-PRG-9, F-RULE-5, NF-OFF-1, NF-I18N-1; decisions Q-01, Q-10

## Context and problem statement

"What's this song", spoken tile names, limit messages and magic buttons all end in a short sound on an output
while something may be playing, after which playback must return to where it was (F-OUT-7). The requirements give
a chain of strategies. The PoC only ever played a message when nothing was audible and never restored state.
Facts checked on 2026-11-29:

- Sonos players on S2 support `audioClip`, which mixes a clip with playing content. The cloud API needs a Sonos
  account; the local WebSocket variant on port 1443 is not in Sonos's public documentation and is used by Home
  Assistant with a key embedded in the library. Sonos's snapshot-and-restore approach cannot restart a cloud queue
  or a Spotify Connect session.
- The Spotify Web API has no announcement feature; playback can be restarted with context, offset and position.
- The Spotify Developer Policy forbids overlapping Spotify content with other audio (`open-questions.md` 1.1).
- Local speech: Piper is GPL-3.0 (version 1.8.0, embedding espeak-ng) and "looking for maintainers"; sherpa-onnx
  2.0.3 is Apache-2.0 and lists Polish voices; Espressif's on-chip speech synthesis supports Chinese only.

## Decision drivers

- A child's press must produce the sound quickly or produce clear feedback that it cannot.
- Returning to the previous state matters more than the elegance of the interruption.
- Service content rules are honoured by the core (Q-01).
- Speech must work offline for the messages that matter (limits, tile names).

## Considered options

1. One strategy for all outputs: pause, play the clip, resume.
2. Each output plugin implements announcements however it likes.
3. A core announcement service that picks from strategies the output declares, constrained by content policy.

## Decision outcome

Option 3.

### Strategies

An output declares which of these it supports; the service tries them in this order and uses the first that the
current session's content policy allows:

| Strategy | Meaning | Allowed over `no-overlap` content |
|---|---|---|
| `native-overlay` | The output mixes or ducks by itself and restores by itself | No |
| `duck` | Jukelet lowers the volume, plays the clip on a second channel, restores | No |
| `pause-resume` | Jukelet records the state, pauses or stops, plays the clip, restores item, position, queue and volume | Yes |
| `when-silent` | The clip plays only if nothing is playing | Yes |

- For a live stream, "restore" means reconnecting to the stream.
- If no allowed strategy is available, the request fails with the feedback "cannot speak now" on the surface
  (F-RULE-5); it never blocks.
- The session enters the *interrupted* state (ADR 0014): no takeover, no history, no limit count, progress
  tracking continues (F-PRG-9).
- Requests are queued per output with a priority and a maximum age; a newer request of the same kind replaces a
  waiting one, so repeated presses do not stack.
- A restore that fails (the output did not resume within its timeout) is retried once and then reported; the
  session is left paused at the stored position, never lost.

### Speech

- The **speech service** turns a template and its values into audio through a speech provider, which is an
  extension point (F-ACT-11). Voice and language come from the profile.
- Texts are **translatable templates** (ADR 0024). Utterances are cached by provider, voice and text; fixed
  utterances (limit reached, cannot speak now, tile names of library screens) are synthesised ahead of time when
  the configuration changes, so they exist offline (NF-OFF-1).
- Providers in 1.0: **recorded** (audio files in a pack or the configuration), **cached** (whatever was synthesised
  before), **local engine** as an external program on Full (ADR 0004), **cloud** through a plugin. Because the
  common local engines are GPL-3.0, the engine is never linked or bundled; the image for Raspberry Pi may install
  it as a separate package once the licence question (Q-10) is settled.
- A title in another language than the voice is read by the profile's voice; a provider may declare support for
  language tags within a text, and the template passes the item's language when the source knows it.
- On Embedded, synthesis happens on another node or in the cloud, or the recorded and cached providers are used.

### Consequences

- "What's this song" over a radio stream on a Sonos speaker can use the native overlay; over Spotify content it
  uses pause and resume, which is slower and audibly interrupts. That is the price of honouring the policy flag.
- The native Sonos path depends on an undocumented local interface; the plugin declares it only when the player
  answers on it and otherwise falls back.
- Pause-and-resume quality depends on what the output can restore; the session model stores what Jukelet knows, so
  a queue started by Jukelet is restorable even where the output's own snapshot is not.
- Pre-synthesis costs time and storage after configuration changes; it runs at low priority.

### Rejected options

- **Pause and resume only**: needlessly disruptive where an output can mix, and slow.
- **Left to each output**: no common guarantee about restoration, policy flags or feedback.

## Reversibility

Strategies are capabilities; adding one is cheap. The speech provider interface is part of the plugin API.
