# History

Where the household switched history on, the node notes what each profile listens to: what played, when, on which
speaker, what started it and how long it was heard. [Configuration](configuration.md) says how to switch it on and
how to leave a profile out.

## Reading it

Until the panel shows it, history is read on the command line of the machine the node runs on:

```sh
jukelet history list --profile mia
```

It prints the profile's plays, oldest first, one a line: its number, when it started, what played and where, what
started it, and how long it was heard.

```text
12  2027-03-02T18:04:11Z  Sam, the fireman on living-room at hall, pressed on the device; heard 3:07, finished
13  2027-03-02T19:00:00Z  Lullaby on living-room, played by the rule bedtime; no end recorded
```

- `--from 2027-03-01 --to 2027-03-02` gives only the plays that started on those days of the household, both included.
- `(time uncertain)` after the time says that the node's clock was not synchronised then; *before the clock was read*
  stands for a play from before the node knew the time.
- *no end recorded* is a play that still goes on, or whose end the node could not note, as after a power cut.
- *The history of dad is not recorded now* says that the profile is left out, or that history is off; the plays
  noted before are listed all the same.
- `--node <address>:<port>` names the node when it does not answer at `127.0.0.1:7878`.

## Taking it elsewhere

```sh
jukelet history export --profile mia --format csv >| mia.csv
```

writes every play of the profile, of the days asked for with `--from` and `--to`, for a spreadsheet: one row a play,
with the times, the item, the speaker, what started it, and how long it was heard. `--format json` writes the same
plays as JSON.

## Who may read it

The node answers only requests from the machine it runs on, so for now whoever uses that machine reads every
profile's history. Once people sign in, a user reads the history of the profiles they may view; of any other
profile the node answers that it has no such profile, so the answer does not tell that it exists.
