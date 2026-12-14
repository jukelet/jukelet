# History

Where the household switched history on, the node notes what each profile listens to: what played, when, on which
speaker, what started it and how long it was heard. [Configuration](configuration.md) says how to switch it on and
how to leave a profile out. A private profile is left out unless its settings ask for its history; it still goes on
where it left each story, and its limits still count what it plays.

What a rule plays is in the history of the profile it plays for: the profile its `play` names, or the profile the rule
is written for. A rule that names neither plays for the profile active on the station when someone's press on the
station set it off, also through what the press played, and otherwise, as at a time of day, for the household's own
profile. That one keeps no history unless the household's settings name a profile of its own for it.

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

## Totals

Every quarter of an hour, and as it stops, the node adds what was played to each profile's totals: for each day, how
many plays started and how long they were heard, in all and for each item, artist and series. A play counts to the day
it started on, also when it ends after midnight. One with no end recorded counts no time, and one from before the node
knew the time counts to no day. A day names at most 100 items, 100 artists and 100 series; what comes after them that
day counts as *other*. The API reads the totals for the panel's statistics and for an assistant, a profile at a time
and for whoever may see its history: `statistics.listening` gives how many plays started on each day of a period of up
to 366 days and how long they were heard, a part of the period at a time where its totals are large, and
`statistics.top` the items, artists and series played most in up to 31 days, with what the rows past its limit and the
days' *other* counted. Neither counts the plays of the last quarter of an hour, which are
not in the totals yet, nor what a profile played while its history was not kept; a period that begins before the totals
the household keeps says where they begin, and no day after today is given; a day whose totals the node cannot read
is marked as such. `history.status` says whether a profile's
history and statistics are kept, for how long the household keeps them, and the oldest day it still has of each.

The node goes on from where its totals stopped, after a power cut too, so a play is never counted twice, and it erases
no play before the play counts in them. A backup put back with `jukeletd restore` holds the totals of the plays it
holds, and the node goes on from where they stopped in it. Where it cannot read a profile's totals, it says so in its
log and adds nothing more to them; the plays it erases meanwhile, as the household keeps them, are missing from them.
Then, with the node stopped,

```sh
sudo -u jukelet jukeletd history rebuild --state /var/lib/jukelet
```

makes every profile's totals again from its history: those of each day the history holds plays of, from the date of its
first play up to the present date on. A play dated later, by a clock that ran ahead for a while, does not count as the
first. The totals of other days, whose plays may no longer be kept, stay as they were, and the command says which days
those are. It is refused while the node runs, and where the machine's clock is before every play of a history, as it
would count none of them: set the clock right first.

## Statistics

Where the household switched statistics on as well, and the profile did not switch them off, the node also counts what
the profile does on the stations: each press on a tile of a screen, each press a rule refused, with the rule, each time
wrong PINs locked the switching to a profile with a PIN and each press that asked for one meanwhile, and the count of
each limit when its day ended. A press is written within two seconds, with the presses that came meanwhile, so a power
cut in those seconds loses them. The node adds them to the profile's totals of each day with the plays, and erases each
once it is counted: only the counts are kept, as long as the totals. `jukeletd history rebuild` keeps what the totals
of a day counted of them, as it cannot count them again.

The API reads these counts for the panel's statistics and for an assistant, for whoever may see the profile's history,
in periods as for the listening: `statistics.blocked` gives the presses rules refused on each day and by each rule, and
the locked switching; `statistics.limits` how far each counter got on each day, with its limit, of which today has
none yet. `statistics.unused` lists the tiles that no profile pressed in up to 31 days. It counts one profile, or every
profile the caller may see whose statistics are counted, and names them, and the profiles it may see whose statistics
are not counted apart: a tile any of those see is not listed, as they may press it every day, and the answer counts
such tiles. A tile a profile hides, or on a screen not attached to it, counts as unseen by that profile. The panel's
editor can then remove a tile; `screen.users` says which profiles use its screen. Each answer says whether the profile's statistics are counted now; what it did while they were off was not
counted, so a tile added during the period, or a profile whose statistics were switched on during it, can look unused.

## How long it is kept

The node keeps the plays of the last 90 days of the household, today among them, and the totals of the last 3 years,
unless the household says otherwise:

```yaml
household:
  history: true
  retention:
    detail: 30d   # or 2y; none keeps only today's
    totals: 5y    # never shorter than detail
```

Once it knows the date, and then each time the date changes, it erases the plays that started before, once they count
in the totals, and the totals of the days before those it keeps. A play without a day goes with the next play that has
one, and stays while none follows it; so does a play dated after today, noted while the clock was ahead. A play dated
ahead is never erased as old: where the next play with a day comes more than a thousand entries later (about 500
plays), the node keeps it, and the plays after it, until its date is past. With `detail: none` the node keeps the
totals, and the plays of the present day only until the date changes. The history of a profile taken out of the
configuration, its plays and then its totals, is erased the same way, until nothing is left of it.

When the date has moved on by more than a day since the node last erased, and the node did not run all that time, as
after a clock that jumped ahead, the node erases nothing until it has run for a day with a synchronised clock after that
date, counted across restarts. A node that was off for longer, as for a month, so erases a day after it starts; one
switched off every night, or used at weekends only, counts the hours it runs and erases once they make a day. The count
begins again when a synchronised clock jumps ahead once more, or is put right to an earlier time, which the node waits
for while it keeps its own time ahead. A time server that gives a wrong date for a whole day of running still has the
node erase by that date.

## Deleting it

```sh
jukelet history delete --profile mia --yes
```

deletes the profile's whole history, its totals and statistics with it. With `--from` and `--to` it deletes only the plays that
started on those days, and the totals of those days, also where the plays are no longer kept; plays without a day go
only with the whole history. It says how many entries, a start and an end of each play, and how many days' totals it
deleted. `--yes` says that you mean it: a deletion cannot be undone. The
history of a profile taken out of the configuration can be deleted the same way.

- A play of the profile that is playing then, and is among what is deleted, is noted no further, not even its end.
- The audit trail notes who deleted which history, and of which days, as the deletion begins. A deletion is made in
  parts; one left half-way keeps its entry, and a part asked more than a minute after the one before has its own.
- A backup taken before the deletion and put back with `jukeletd restore` has the history deleted again, its totals
  with it, while the audit trail of the `state.db` it replaces notes the deletion: for 90 days.
  [Backups](backups.md#putting-a-copy-back) says more.
- The node's own snapshots in `backups/` are replaced within seconds with one taken after the deletion, once the disk
  has room for that copy; until then, `jukeletd query node.overview` names it under `snapshots-failed`. Should the node
  find `state.db` damaged and start from an older snapshot, what was deleted after that snapshot is back, and
  `state-replaced` in `node.overview` says so: delete it again.
- The node wipes the deleted plays from `state.db` once nothing plays and nobody has pressed a key for half a minute.
  Until then they may still be read from the file. A node that plays without a pause, or a `state.db` larger than
  256 MiB, waits for the next start. The wipe needs free space on the disk of the state folder for twice the data in
  `state.db`, where the file system says how much is free; without it, or when a backup is being taken, the node tries
  again an hour later. While a wipe is owed, `jukeletd query node.overview` says what it waits for under `purge-owed`. A
  node that could not keep SQLite's temporary files in the state folder says so in its log when it starts, and does not
  wipe. If the system stopped the node during a wipe, the next start does not wipe before the node is in use, but once
  it has run an hour and is idle. Should the system stop it during that wipe too, the start after it waits in the same
  way; a start after a run that made no wipe wipes before the node is in use.

A deletion does not reach these, which still say what the profile played; `jukelet history delete` lists them too:

- backups made with `jukeletd backup`, and exports made with `jukeletd export` or `jukelet history export`, before it:
  delete those too;
- the `state-damaged-…` files the node kept after finding `state.db` damaged;
- the audit trail, which keeps that the history was deleted, and by whom, and names settings and users, and may so
  name the profile;
- the end of a play noted hundreds of plays after its start, when `--from` and `--to` are given: it says when a play
  ended and how long it was heard, not what played;
- the profile's progress (which items it played, how far, which it finished), its places in series, its favourites
  and the counters of its limits;
- the log of the rules, which notes the plays a rule refused, by item;
- the node's log in the system's journal, which notes each press, what the device showed and what played;
- how many entries the history ever had, and how many records its statistics had, kept under their names
  `history/<profile>` and `interactions/<profile>`, so that the node never numbers two entries alike;
- what the file system or the memory card keeps of the places where the data was.

## Who may read and delete it

Whoever uses the machine the node runs on reads every profile's history, private profiles included, with the
commands above. Through the node's API, a signed-in administrator reads every profile's history too, a member those of
the profiles they were permitted, and a guest none. Whoever may correct a profile's progress and counters may delete
its history: whoever uses the node's machine, an administrator, or a member, of a profile whose history they may read or
of a private profile of their own. An [AI assistant](assistant.md) connected to the node reads the history of every
profile that a station offers, and none of a private profile's: it is told the same as for a profile the household does
not have. It deletes no history.
