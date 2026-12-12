# The audit trail

The node keeps a record of who changed what on it: its audit trail. Where the [log](log.md) follows what the node
does, the trail says who asked for a change and what it changed.

## What it records

| An entry | When |
|---|---|
| The configuration was changed | Something was changed in the WebUI or through the API. The entry names each setting changed, not the value it was given. |
| The change was not made after all | A change of the configuration or of the users was written to the trail and could then not be put into effect; it stayed as it was. |
| The notice of a replaced database was removed | Someone removed the notice that the node had replaced its damaged state database. The entry is written first; if the node cannot then delete the notice, a further entry says it was not removed after all. |
| A music source, a speaker, a button panel or a link to another system was tried again | Someone had a part of the node that had stopped working tried again. The entry names the part, not what went wrong with it. |
| An account was signed in or out | An account of a source, such as a music service, was signed in or signed out. |
| A setup code was made | The node had no user: at a start before it was set up, or after all its users were taken away. Whoever enters the code makes its first administrator. |
| A new setup code was made | The code was entered wrong five times, which made it void, and the node made a new one in its place. |
| The node was set up | Its first administrator was made with the setup code. |
| A user was made, given a role, given a new password or taken away | Someone changed the node's users, in the WebUI, through the API or with `jukeletd user password`. |
| A profile's history was deleted | Someone deleted a profile's history, whole or of some days. The entry names the profile and the days, nothing of what was played. It marks where the deletion began: a deletion is made in parts, one left half-way keeps its entry, and a part asked more than a minute after the one before has an entry of its own. When `jukeletd restore` deletes a history again in a backup it puts back, it copies the deletion's entries into the backup's trail as they were, with when and who. |
| A token was made or revoked | A user made a token for a program, or a token was ended. The entry names the token and what it may do, never its secret. |
| A token called a command | A program asked the node to do something with a token. One entry an hour for each command says how many times, the refused ones too. |

Each entry says when, and who asked: the user who was signed in, the user and the token a program called with, or *this
machine* for a program on the machine the node runs on that asked without signing in. A setup code is made by the node
itself, and `jukeletd user password` is run on the machine: both are *this machine*.

It never holds a password, the setup code, a token's secret, a value of the configuration or anything a person brought
back from a music service's sign-in. It does name settings by their keys, and a profile's key is often a child's name,
and it names users. These names stay in the trail as long as their entries do, also after the profile or the user is
gone.

It does not record an edit of the configuration's files, nor the commands of `jukeletd` other than
`jukeletd user password`.

## Reading it

Only an administrator may read it, and whoever uses the machine the node runs on. There:

```sh
jukelet audit log
```

It prints every entry, oldest first, one a line: its number, the time, who, and what. A later entry may name an
earlier one by its number.

```text
41  2027-03-02T18:04:11Z  this machine: changed the configuration: set screens.stories.name
42  2027-03-02T18:06:40Z  this machine: created the user bob as a member
```

`(time uncertain)` after the time says that the node's clock was not synchronised then. `--node <address>:<port>`
names the node when it does not answer at `127.0.0.1:7878`.

## How long it is kept

The node keeps every entry of the last 90 days, and older ones only while the trail has no more than a thousand.
While the machine's clock is not set (it shows a year before 2020), the node keeps the newest thousand alone.

The trail is in `state.db` in the state folder, so a [backup](backups.md) holds it. A node started without a state
folder keeps it only while it runs.

## When it cannot be written

If the trail cannot be written, as when the state folder's disk is full, the log says why, once. A change of the
configuration, of the users or of their tokens is then not made, a notice is not removed, a part that stopped working is
not tried again, and `jukeletd user password` changes nothing. A sign-in or a sign-out has already happened at its
service by then: it stays, and the answer says that the trail lacks it. The commands a token calls are counted
meanwhile, and written once the trail takes them again. The counts are kept in memory until they are written: a crash or
a power cut loses those not written yet, up to an hour of them, and more while the trail cannot be written.

A node without users makes no setup code then, and a code entered wrong five times is void with no new one in its
place. To set the node up, free space on the disk, or let the user the node runs as write to its state folder. The
next time the setup page asks, the node makes a code and says it in its log and on its console, as at a start.
