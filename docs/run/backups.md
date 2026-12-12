# Backups

```mermaid
flowchart LR
    config["The configuration folder<br/>and managed.yaml"] -- "copy as files, or keep in Git" --> safe[(A safe place)]
    state["state.db and identity.json"] -- "jukeletd backup" --> safe
    safe -- "jukeletd restore, with the node stopped" --> state
```

## What to keep

| What | How |
|---|---|
| The configuration folder (`/etc/jukelet`) | Copy it, or keep it in Git. |
| `managed.yaml` in the state folder | Copy it as a file, below. |
| `state.db` and `identity.json` | `jukeletd backup`, below. |
| `cache/` and `speech/` | Nothing: the node makes them again. |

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
sudo install -o jukelet -g jukelet -m 600 /var/lib/jukelet/managed.yaml \
    /var/backups/jukelet/managed-$(date +%F).yaml
```

The last command is needed only once something was changed in the WebUI: until then there is no `managed.yaml`.
Copy that folder off the machine, with the configuration. A copy of `identity.json` holds the household's PIN
hashes, secrets and sign-ins to services: keep it like a password. `jukeletd backup` makes it readable by its
owner only.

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
sudo install -o jukelet -g jukelet -m 600 /var/backups/jukelet/managed-2026-12-01.yaml \
    /var/lib/jukelet/managed.yaml
sudo systemctl start jukelet
```

`restore` checks both copies before it puts them back; `managed.yaml` is put back as a plain file.

A release reads the state of the releases before it, but not always the other way round. Since 0.6 a running timer,
as a sleep timer, is kept in a way that 0.5 does not read: going back to 0.5, or putting back a copy taken by 0.6,
loses the timers that were running.

A copy put back is the same node as before, with the identifier its records carry. Do not run two nodes from copies of
one state folder: they use the same sign-ins to services, and a service may take a sign-in back from one when the
other uses it; and their records could no longer be told apart.
