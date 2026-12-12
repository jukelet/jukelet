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
  A `--from` later than the `--to` is refused.
- `(time uncertain)` after the time says that the node's clock was not synchronised then; *before the clock was read*
  stands for a play from before the node knew the time. Such a play has no day, so `--from` and `--to` leave it out;
  the command says how many it left out, and lists them without `--from` and `--to`.
- *no end recorded* is a play that still goes on, or one whose end the node did not note: the power was cut or the
  node stopped before it could, or its storage did not take the write, as when the card is full. It may also be a
  play whose end comes hundreds of entries later in the history, as a radio left on in one room while hundreds of
  songs played in another: the node looks for ends only 500 entries past the plays it lists at once, so such a play
  shows its end in one listing and not in another.
- *The history of dad is not recorded now* says that the profile is left out, or that history is off; the plays
  noted before are listed all the same.
- `--node <address>:<port>` names the node when it does not answer at `127.0.0.1:7878`.

## Taking it elsewhere

```sh
jukelet history export --profile mia --format csv > mia.csv
```

writes every play of the profile, of the days asked for with `--from` and `--to`, for a spreadsheet: one row a play,
with the times, the item, the speaker, what started it, and how long it was heard. `--format json` writes the same
plays as JSON.

- A field that a spreadsheet would take for a formula, one that starts with `=`, `+`, `-` or `@`, gets a `'` in front
  of it, so that opening the file runs nothing.
- The shell makes the file, and whoever the umask lets read it can: usually everyone with an account on the machine.
  `umask 077` before the command keeps it to you.

## How long it is kept

The node keeps the plays of the last 90 days of the household, today among them, unless the household says otherwise:

```yaml
household:
  history: true
  retention:
    detail: 30d   # or 2y; none keeps only today's
```

Once it knows the date, and then once a day, it erases the plays that started before. A play without a day goes with
the next play that has one, and stays while none follows it. With `detail: none` the node keeps the plays of the
present day only: it is meant to keep nothing but totals made of them, and the node makes no totals yet. The history
of a profile taken out of the configuration is erased the same way, until nothing is left of it.

## Who may read it

The node answers only requests from the machine it runs on. Whoever uses that machine reads every profile's history,
private profiles included, with the commands above. An [AI assistant](assistant.md) connected to the node reads the
history of every profile that a station offers, and none of a private profile's: it is told the same as for a profile
the household does not have.
