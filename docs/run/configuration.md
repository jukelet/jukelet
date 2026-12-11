# Configuration

A node's configuration is text: YAML files that the household writes and keeps, for example in Git. What is
changed in the WebUI goes to a file of the node's own, so the household's files are never rewritten.

```mermaid
flowchart LR
    defaults["1. Built-in defaults"] --> merged
    files["2. The household's files<br/>/etc/jukelet"] --> merged
    managed["3. Changes made in the WebUI<br/>managed.yaml in the state folder"] --> merged
    merged["What the node runs with"]
```

A layer with a higher number wins over a lower one.

## The files

- The configuration is one YAML file, or a folder of `*.yaml` and `*.yml` files, subfolders included. Names that
  start with a dot are passed over.
- Every file starts with `schema: 1`.
- The files of the folder add up: each station, screen, profile or other entry is written in one file only.
- Between the layers, a map is merged key by key, and a list or a single value of the higher layer replaces the
  lower one. `$remove: true` in a map's place removes what the lower layers have there.
- An edit is applied within about a second, without a restart, and a new file is noticed within about ten seconds.
  An edit that is not valid changes nothing: the log names its file and line, and the node goes on as it was.

## Checking

The state folder is readable by the node's account only, hence `sudo -u jukelet` where a command reads
`managed.yaml`.

| Command | What it does |
|---|---|
| `jukelet config check /etc/jukelet` | Says whether the configuration is valid, or names the file and line of each problem. Starts nothing. |
| `sudo -u jukelet jukelet config show /etc/jukelet --managed /var/lib/jukelet/managed.yaml` | Prints what the layers merge to; `--origins` adds the file and line of each value. |
| `sudo -u jukelet jukelet config diff /etc/jukelet --managed /var/lib/jukelet/managed.yaml` | Lists what the WebUI changed, value by value. |

`config check` does not start the plugins, so an unknown plugin or a wrong plugin setting shows only in the log of
the node that applies it.

## The state folder

The node writes only into its state folder, named with `--state` (`/var/lib/jukelet` after the
[installation](../install.md)). Keep it outside the configuration folder.

| In the state folder | What it is |
|---|---|
| `managed.yaml` | The changes made in the WebUI. |
| `state.db` | What the household did: where each story was left, favourites, counts for limits, and what each profile listened to where history is switched on. |
| `identity.json` | PIN hashes, secrets and sign-ins to services. Readable by the node's account only. |
| `cache/` | What the sources said of their items, and their pictures. Safe to delete. |
| `speech/` | Spoken messages made by the voice engine. Made again when missing. |
| `state.lock` | Keeps two nodes from running on one folder. |

Without `--state` the node keeps its state in memory only, and refuses changes from the WebUI.

What can be written in the files is in the [configuration schema](../config-schema.md).
