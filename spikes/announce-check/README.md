# announce-check

Throwaway evidence for row D1 of `docs/plan-0.3.md` (R-06) and the run of D2 on a real speaker: how long an
announcement takes on a Sonos speaker and whether what played comes back. It is not built on and stays out of the
production workspace (`AGENTS.md`); what it found is recorded in section 4 of the plan.

The program starts a node of the workspace (the core, the host and the Sonos plugin) with the simulated source and
a virtual deck, plays a recording or a radio station on the speaker, or nothing, and asks the node for an
announcement (`Node::announce`). A thread of its own reads the speaker over UPnP about ten times a second, apart
from the plugin, and the program prints when the clip was playing, when it was over and when the content was playing
again, with its position and the speaker's volume.

```text
cargo run -- <speaker-address> <room> <this-machine's-address> <folder> <file|radio|silent> [volume] [radio-url]
```

`<folder>` holds `content.mp3` (a recording a few minutes long; one that counts aloud lets a listener hear where it
goes on) and `clip.wav` (the announcement). The program serves both on port 8765 with byte ranges, so that the
speaker can seek. It sets the volume (at most 30 %, 15 % without it) before the run, and leaves the speaker stopped at
the volume it had before. It makes sound: ask the owner of the speaker first.
