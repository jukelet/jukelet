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

Do not run two nodes from copies of one state folder: they use the same sign-ins to services, and a service may
take a sign-in back from one when the other uses it.
