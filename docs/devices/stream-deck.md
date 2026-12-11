# Stream Deck

An Elgato Stream Deck plugged into the node by USB shows the household's tiles on its keys and plays what they
stand for.

## What works

| Stream Deck | Keys |
|---|---|
| Stream Deck (2019), MK.2, MK.2 with scissor keys, the 15-key module | 15, in 3 rows of 5 |
| Stream Deck XL, XL (2022), the 32-key module | 32, in 4 rows of 8 |

Other models (the Mini, the Plus with its dials, and the rest) do not work yet.

- Every deck plugged into the node is used, also one plugged in later.
- A deck that is unplugged and plugged back shows the screen it left.
- Brightness can be set, and the keys can dim when nobody presses them.

## Setup

1. Close Elgato's own Stream Deck program if it runs on the same machine: it holds the device.
2. On Linux, let the node open the deck: step 3 of [Installing a node on Linux](../install.md).
3. Give the deck to a station:

   ```yaml
   stations:
     living-room:
       surfaces: [{ plugin: streamdeck }]
       output: sonos/living-room
       default-profile: family
   ```

## Settings

They are written on the station and hold for every deck it has.

| Setting | What it does |
|---|---|
| `brightness: 60` | Brightness in per cent. Without it the deck keeps the brightness it has, or, with `dim`, is at 100. |
| `dim: { after-inactivity: 2m, to: 5 }` | Dims the keys after two minutes without a press. The first press on a dimmed deck only wakes it. |
| `hidden-edge: 3` | Draws every tile 3 % of a key's side in from its edges, for a deck whose key windows cover the edge (0 to 20). |
| `shift: { right: 1, down: 1 }` | Moves each key's image by whole pixels (−8 to 8; negative for left and up), for a deck whose images sit off-centre. |

## Known issues

- A deck keeps the brightness it was last given after the node stops.
- A station takes every deck plugged into the machine: two decks cannot be given to two stations yet.
