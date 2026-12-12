# Backups

```mermaid
flowchart LR
    config["The configuration folder<br/>with .jukelet/"] -- "copy as files, or keep in Git" --> safe[(A safe place)]
    state["state.db and identity.json"] -- "jukeletd backup" --> safe
    safe -- "jukeletd restore, with the node stopped" --> state
    state -- "the node itself, daily" --> snapshots["backups/ in the state folder"]
```

## What to keep

| What | How |
|---|---|
| The configuration folder (`/etc/jukelet`) | Copy it, or keep it in Git. It holds what was changed in the WebUI, and its history in `.jukelet/`. |
| `state.db` and `identity.json` | `jukeletd backup`, below. |
| `cache/` and `speech/` | Nothing: the node makes them again. |
| `backups/` in the state folder | Nothing more: the node's own snapshots, below. |

## Making a copy

The node may keep running. Once, make a folder for the copies that the node's account can write:

```sh
sudo install -d -o jukelet -g jukelet -m 700 /var/backups/jukelet
```

Then, each time, with the day in the names, as a backup never replaces a file:

```sh
sudo -u jukelet jukeletd backup --state /var/lib/jukelet \
    --to /var/backups/jukelet/state-$(date +%F).db \
    --identity /var/backups/jukelet/identity-$(date +%F).json
```

Copy that folder off the machine, with the configuration folder. A copy of `identity.json` holds the household's PIN
hashes, secrets and sign-ins to services: keep it like a password. `jukeletd backup` makes it readable by its
owner only.

## Snapshots the node takes

A node with a state folder also copies `state.db` by itself into `backups/` in that folder: when it starts with no copy
there, at once after it replaced a damaged `state.db`, and then once a day while it runs. Each copy has a number, one
past the copies before, and the moment it was taken in UTC, such as `state-000042-2026-12-01T03-00-00Z.db`. The highest
number is the newest, also when the system's clock was wrong. A file there with a number of more than twelve digits was
not numbered by a node: the node leaves it as it is and never starts from it. The node keeps the newest seven, readable
by the node's account only. The copies are on the same disk as the state, so they do not replace the copies above, but
`jukeletd restore --from` puts one back as it puts back a backup. When a [history](history.md) is deleted, the node
replaces its copies within seconds with one taken after the deletion, so that none of its own copies keeps what was
deleted; while the disk has too little room for that copy (below), the older copies stay, and the node tries again
later. It does not replace the damaged files below.

A copy needs as much space free on the disk as the parts of `state.db` that hold something, and 5 % of that and 10 MB
more for the node's own writes; with less, the node takes none and tries again later. A file system that does not say
how much is free, as some served through FUSE, gets the copy tried. A copy that the node could not take is in its log
and in `jukeletd query node.overview` under `snapshots-failed`, as `daily` or `after-deletion`, with why and since when,
until a copy of that kind is taken.

When the node starts and finds `state.db` damaged, it keeps the damaged file in the state folder as
`state-damaged-<number>-<moment>.db`, with its log as `state-damaged-<number>-<moment>.db-wal` when it had one; when a
file has that name already, `-2`, `-3` and so on follow the moment. When a hundred such names are taken, the node does
not start, changes nothing and says in its log that the state database "is damaged (…) and cannot be replaced: each name
under which it would be kept, numbered … at this moment, is taken": delete the damaged files nobody needs and start the
node again. Otherwise it starts from the newest snapshot that passes the check: what `state.db` kept since that snapshot
is lost (the plays, progress, favourites, counts of limits and modes), and a history deleted since is back, until it is
deleted again. `state-replaced` says so under `undone`, with what the node's clock read when the snapshot was taken.
What was changed in the WebUI is in the configuration folder and stays. When the disk has less space free than the copy
of that snapshot needs, with the same room to spare, the node does not start, changes nothing and says in its log how
much space it needs: free that much and start the node again. A snapshot that does not pass is left, and goes in its
turn as newer ones are taken. With none that passes, the node starts from a new state, without progress, favourites or
counters; PINs, passwords and sign-ins are in `identity.json` and stay. It says so in its log, and `jukeletd query
node.overview` shows it under `state-replaced`, as the WebUI does, until someone removes the notice in the WebUI, which
deletes `state-replaced.json` from the state folder, or you delete that file and the node starts again. The node keeps
the newest three damaged files. They hold the household's state as well: delete them once nobody needs to look at them.
Before it sets a damaged file aside, the node gives `state.db` a second name, `state.db.second-name`, for a moment, to
learn whether the disk allows it. After a power cut in that moment the file may be left in the state folder, holding the
household's state as `state.db` does; the node deletes it when it next starts.

When the disk cannot give the node a part of `state.db`, as a worn memory card may fail to, the node does not start,
changes nothing and says in its log that the state database could not be read. Copy the state folder to a disk that
works, or put a backup back on one.

A node that stopped half-way through such a replacement leaves `state-replacing.json` in the state folder and finishes
the replacement when it starts again. `jukeletd restore` waits for that: start the node once, then restore.

## Exporting the state

An export writes what the node keeps in `state.db` into one JSON file that people and other programs can read:
progress, favourites, counters, the rule log and the rest. The node may keep running:

```sh
sudo -u jukelet jukeletd export --state /var/lib/jukelet \
    --to /var/backups/jukelet/state-$(date +%F).json
```

It differs from a backup:

- It is for reading, not for putting back: `jukeletd restore` does not take it.
- It holds no PINs, passwords, secrets or sign-ins: it never reads `identity.json`. It does hold the node's
  identifier, which names the node and grants nothing. Addresses in the rule log are shown as the log shows them,
  without the names, passwords and keys in them.
- As a backup, it is the state as it was when it began, readable by its owner only, and it never replaces a file. It
  holds what the household did: keep it as you keep the backups.

While an export or a backup is being taken, the node cannot wipe from the disk what was deleted from the state. And
a copy keeps what is deleted after it was made: when a history is deleted, delete the older exports and backups too.

## Putting a copy back

Stop the node first; `restore` is refused while a node runs on the folder. Name the copies to put back:

```sh
sudo systemctl stop jukelet
sudo -u jukelet jukeletd restore --state /var/lib/jukelet \
    --from /var/backups/jukelet/state-2026-12-01.db \
    --identity /var/backups/jukelet/identity-2026-12-01.json
sudo systemctl start jukelet
```

`restore` checks both copies before it puts them back. A restore stopped half-way, as by a power cut, leaves the old
`state.db` or the copy in its place, whole, and may leave the copy beside it as `state.db.restored`: the node deletes
that file when it next starts.

The configuration folder is put back as files, with its `.jukelet/` folder if the copy has one. Where the files differ
from what that history last saw, the node keeps the difference as a step of the history when it starts.

A copy taken before a [history](history.md) was deleted still holds what was deleted. `restore` deletes it again: before
it replaces `state.db`, it reads there which histories were deleted, and deletes again in the copy each one that the
copy does not know of, with the totals of its days. It says which, or that it found none, and the node wipes the deleted
plays from the file and replaces its own snapshots when it starts, as after any deletion. The copy then knows of those
deletions, so plays recorded after them stay when it, or a later copy, is put back in its turn. There is no way to put a
copy back without that: a deletion cannot be undone. It has limits:

- `state.db` knows a deletion from its audit trail, which keeps 90 days. A history deleted longer ago comes back with
  an older copy: delete it again.
- A copy taken of another node is put back with nothing deleted again in it, and `restore` says so.
- So is a copy when it, or `state.db`, does not say which node it is of, as a state written by a release that did not
  yet give each node an identifier: delete again what was deleted since the copy was taken.
- A large deletion is made in parts, one after the other. A copy taken between two of them knows of the deletion and
  still holds what the later parts deleted, which comes back: delete that history again.
- Where there is no `state.db`, or its audit trail cannot be read, as in a `state.db` of a newer release, the copy is
  put back all the same, and `restore` says that it could not look for deletions: delete again what was deleted since
  the copy was taken. A `state.db` whose log cannot first be moved into the file, as a damaged one may not, is left as
  it is and nothing is put back: move it away with the files beside it named as it is, and restore again.

The tokens that programs call the node with are not put back: an older copy would bring back tokens revoked since and
lose those made since. Each user makes its programs' tokens again after a restore, and `restore` says how many the copy
had. Users, passwords, PINs and sign-ins to services come back as the copy has them, and so do the sessions of the
browsers that were signed in then: sign out of the browsers you no longer trust, or change the passwords.

A release reads the state of the releases before it, but not always the other way round. Since 0.6 a running timer,
as a sleep timer, is kept in a way that 0.5 does not read: going back to 0.5, or putting back a copy taken by 0.6,
loses the timers that were running.

A copy put back is the same node as before, with the identifier its records carry. Do not run two nodes from copies of
one state folder: they use the same sign-ins to services, and a service may take a sign-in back from one when the
other uses it; and their records could no longer be told apart.
