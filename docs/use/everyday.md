# Everyday use

## Keys

| A key with… | A press… |
|---|---|
| a story, a song, a station | plays it |
| an album, a folder, a podcast | opens its list; the household may make it play at once |
| a screen ("Stories", "Radio") | opens a screen of more keys |
| ↩ or 🏠 | goes back, or home |
| ⬅ or ➡ | shows the rest of a screen that has more keys than the device |
| a control: play and pause, volume | does what it shows |

## What a key shows

```mermaid
stateDiagram-v2
    direction LR
    state "⏳ starting" as starting
    state "frame: playing" as playing
    state "⚠ did not play" as failed
    [*] --> starting: press
    starting --> playing: sound starts
    starting --> failed: no sound within 15 s
    failed --> [*]: after 5 s
```

| Mark | Means |
|---|---|
| a frame around the key | it plays; a fainter frame: paused |
| a frame in the warning colour | the press was refused, or it did not play |
| ⚠ | it cannot be played now |
| 🔌 | it needs the internet or a service that is away |
| 🔑 | it needs a sign-in to its service: ask whoever set up the jukebox |
| ✔ / 🔖 | finished / started and not finished |
| 12/70 | 12 of a series' 70 episodes finished |
| ❤ | a favourite |
| max | the volume is as high as it may go |
| 🔒 | not allowed now |
| 🌙 | the limit for today is reached, or it is quiet time |

## Holding and double presses

The times below are the usual ones; the household may change them.

- **Hold** a key for a moment (about 0.6 s): what it does is set by the household, for example saying the key's
  name.
- **Press twice** quickly: only on keys the household gave a double press.
- **Oops**: the oops key undoes the last start within 5 minutes. What played before goes on where it was.

## Stories and series

- A series key plays the first episode the profile has not finished.
- The previous key, in the first 5 seconds of an episode, goes to the one before; later, it starts the episode
  again.
- Each profile has its own place in each series.
- A content pack, such as a set of fairy tales someone shares, brings screens and series of its own. Importing one
  needs a terminal for now, so it is for makers until the WebUI can do it: see
  [Importing a content pack](../run/packs.md).

## Profiles

- The profile key switches who is listening: each profile has its own screens and favourites.
- A profile may ask for a PIN of 4 digits. After 3 wrong PINs, switching is locked for 5 minutes, unless the
  household set it otherwise.
- Only where the household switched history on, the node notes what each profile listens to and for how long; a
  profile can be left out. Switched off, it notes nothing more; what it noted stays. The node does not remove old
  notes yet. Reading the notes needs a terminal for now, so it is for makers until the panel shows them: see
  [History](../run/history.md).
- The now-playing key shows whose music plays, with the profile's emoji or the first letter of its name, when it
  belongs to another profile than the one listening now. What was started for the whole household has no mark.

### Private profiles

A private profile is one that no device names: a parent's music on a child's station, for example.

- No profile key or switcher offers it. It is made active through the API, by someone allowed to; that is for
  makers until the WebUI can do it.
- While it is active, the station shows its screens. The key of the active profile says "private" with 👤, and
  "who is listening?" says that a private profile is listening. Its music shows 👤 on the now-playing key wherever
  another profile is listening.
- Keys that would switch to another profile show ⚠ and do nothing, unless the household lets devices switch back.
- After 30 minutes without a press, or the time the household set, the station goes back to its usual profile.
  What plays keeps playing.
- Nothing it listens to goes into the household's history, unless the profile's settings ask for it. It still
  goes on where it left each story or song.

## Favourites

The favourite key adds what plays to the profile's favourites, or takes it away; a favourites key opens them.
