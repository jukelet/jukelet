# Configuration

A node's configuration is text: YAML files that the household writes and keeps, for example in Git. What is
changed in the WebUI is written into those same files, and kept as a step of their history.

```mermaid
flowchart LR
    defaults["1. Built-in defaults"] --> merged
    packs["2. Content packs<br/>packs/ in the state folder"] --> merged
    files["3. The household's files<br/>/etc/jukelet"] --> merged
    webui["Changes made in the WebUI"] -- "written into" --> files
    files -. "each change a step" .-> history[(".jukelet/<br/>the history")]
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

## Changes made in the WebUI

- A change is written into the file that says the value, and the lines, comments and blank lines around it stay as
  they were.
- Something new, as a new screen, goes into the file that holds the other entries of its kind, if exactly one file
  does, and otherwise into a file of its own at the top of the folder, as `screens.yaml`. A configuration of one file
  takes everything.
- Removing something that only a pack or the defaults say is written as `$remove: true` in its place.
- Each change is a step of the configuration's history, kept in `.jukelet/` in the configuration folder, or beside
  the file of a configuration of one file. An edit of a file by hand is noticed and kept as a step too. Through the
  node's API, a person may undo their last change, and a program that calls with a token its own; an administrator,
  signed in, may list the steps, take back one, put the files back as they were before a step, or delete the history.
  The WebUI does not show the history yet.
- `household: { configuration-history: false }` keeps no history on disk: the last 100 changes since the node started
  can still be undone, but no step can be taken back otherwise. Switching it on again starts a new history.
- The node must be able to write the configuration folder. Where it cannot, it runs what the files say, says why in
  its log, and refuses changes from the WebUI.

## Checking

The state folder is readable by the node's account only, hence `sudo -u jukelet` where a command reads the packs
in it.

| Command | What it does |
|---|---|
| `jukelet config check /etc/jukelet` | Says whether the configuration is valid, or names the file and line of each problem. Starts nothing. |
| `sudo -u jukelet jukelet config show /etc/jukelet --packs /var/lib/jukelet/packs` | Prints what the layers merge to; `--origins` adds the file and line of each value. |
| `sudo -u jukelet jukelet config diff /etc/jukelet --packs /var/lib/jukelet/packs` | Lists what the household's files change of the packs and the defaults, value by value. |
| `jukelet config schema --node 127.0.0.1:7878` | Prints the JSON Schema of the configuration as the running node reads it; `--section rules` prints one section. Without `--node`, the schema of this `jukelet`'s own version, which no node is asked for. |

`config check` does not start the plugins, so an unknown plugin or a wrong plugin setting shows only in the log of
the node that applies it.

An editor of YAML that knows JSON Schema, as VS Code with its YAML extension, checks and completes a file with the
schema: save what `jukelet config schema --node …` prints and name the file in the editor's settings. The schema
describes the configuration as the node merges it from all its layers, so an editor flags a file that writes only
part of an entity, as one that overrides a single field, though the node takes it. The node's schema is the one that
counts where `jukelet` and the node are of different versions, and `jukelet` says so when they are. Write times of
day in quotes, as `"20:00"`: an editor that reads YAML 1.1 takes `20:00` without them for a number.

## Packs

A content pack is a folder in `packs/` of the state folder, named after the pack's id, which
[an import](packs.md) puts there. Its screens, modes and other entries are named with the id in front:
`classic-tales/stories`.

A pack that fails its checks is left out whole, and the node runs the rest. The log says which pack was left out and
why, with the file and line in the pack, when the node starts and whenever the files change. So does
`jukelet config check /etc/jukelet --packs /var/lib/jukelet/packs`, which then exits with an error. Anything else in
`packs/`, as a file or a link, is passed over, and the log says so too.

What leaves with a pack that was running:

- Its screens leave the decks, which show the home screen of the profile.
- Its mode, where it was active, ends, and does not start again by itself when the pack is back.
- A sleep timer it started runs on and stops playback at its time; its rules that waited for its timers are gone.
- What the household's files change of it is not applied, and the log names it. It stays in the files and is
  applied again once the pack passes its checks.

A file of the household that names something of a pack that was left out, such as a profile's home screen, is an
error like any name of something that is not there: the node does not start with it, or goes on as it was.

### Where a pack plays from

A pack names the plugin its stories and series play from, such as `podcasts`, and the node plays them from the
household's source of that plugin. Where the household has more than one source of it, say which one in any of its
files, or in the WebUI:

```yaml
packs:
  classic-tales:
    sources:
      podcasts: pods        # the key of one of the household's sources
```

A pack is left out, and the log says what to set, when the household has no source of the plugin, has several and
names none, or names one that is not a source of that plugin. Adding a second source of a plugin therefore leaves out a
pack that played from the first, until the household names one.

A pack plays the stories, series and folders it names, from the source it plays from. It may name any folder of that
source, but not the whole source, nor a shelf of an account's library such as all its playlists, and it cannot explore
the source's tree as the household's screens can. A shelf is named `library/…` at every source, so a pack names no
folder `library` at the top of any source, even one without accounts, where it is an ordinary folder. With one source of
a plugin, a pack plays from it without being named there, so look at what a pack names before you put it in `packs/`:
the import shows it. The log of the node says which source each pack plays from and the first few things it names there,
when the node starts and when that changes. An entry of `packs` for a pack that is not there, or for a plugin the pack
does not need, is likely a typo: the log says so, and the pack plays on.

When a pack plays from another source, or leaves and comes back, the node still knows where each story was left, and
what was playing when the pack left plays on to its end.

## Integrations

`integrations` connects the node to other systems of the house. Each entry has a name of the household's choice,
the `plugin` it runs and that plugin's `settings`. A setting written `{ secret: <name> }` is a secret kept in the
state folder, set with `jukeletd secret <name> --state <folder>` and read when the node starts, so no password is
written in the files. An integration that cannot start, because its plugin is missing, a setting is wrong or a
secret is not set, does not stop the node: the log says why.

An integration is never told which private profile listens, or what it plays. While one listens, and while what it
started plays on, the integration is told `private` in place of the profile, of what plays and of what the station's
keys show, and whether it plays or is paused; it cannot press that station's keys, set its volume or run a scene
there. Since it is told when each item starts, it can tell how long the items played, though not which they were.
It is told the volume and the station's mode as they are, as anyone in the room hears and sees them.

The plugin `mqtt` keeps the state of every station and speaker on an MQTT broker of the house, as Mosquitto, for
a home automation system such as Home Assistant:

```yaml
integrations:
  home-assistant:
    plugin: mqtt
    settings:
      broker: mqtt://broker.example
      user: jukelet
      password: { secret: mqtt-password }
```

Then `jukeletd secret mqtt-password --state /var/lib/jukelet` asks for the broker's password. The broker gets the
profile active on each station and what each speaker plays, under the topic `jukelet`; while a private profile listens,
it gets `private` in their place, as above. The connection is not encrypted, so the broker belongs on the household's
own network. The node's log says when it reaches the broker, and why it cannot, as for a password the broker refuses.

## The state folder

Besides the configuration's files and their history in `.jukelet/`, the node writes only into its state folder,
named with `--state` (`/var/lib/jukelet` after the [installation](../install.md)); an import of a pack writes there
too, into `packs/`. Keep it outside the configuration folder.

| In the configuration folder | What it is |
|---|---|
| `.jukelet/history/` | The steps of the history, one file each: who made it, when and how, and the lines it changed. |
| `.jukelet/last/` | Copies of the files as the last step left them, by which an edit by hand is noticed. |

| In the state folder | What it is |
|---|---|
| `packs/` | The content packs, a folder each. |
| `state.db` | What the household did: where each story was left, favourites, counts for limits, and what each profile listened to where history is switched on, with its totals. |
| `identity.json` | PIN hashes, secrets and sign-ins to services. Readable by the node's account only. |
| `cache/` | What the sources said of their items, and their pictures. Safe to delete. |
| `speech/` | Spoken messages made by the voice engine. Made again when missing. |
| `state.lock` | Keeps two nodes from running on one folder, and tells an import whether a node runs. |
| `backups/` | The node's own snapshots of `state.db`, one a day, the newest seven kept. See [backups](backups.md). |
| `state-damaged-….db`, `-wal` | A damaged `state.db` and its log, kept for a closer look; the newest three. |
| `state-replacing.json` | A replacement of a damaged `state.db` that the node finishes at its next start. |
| `state-replaced.json` | How a damaged `state.db` was replaced; shown until removed in the WebUI, or deleted and restarted. |

Without `--state` the node keeps its state in memory only.

What can be written in the files is in the [configuration schema](../config-schema.md).
