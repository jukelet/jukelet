# The log

The node writes its log to standard error. Under systemd it goes to the journal:

```sh
journalctl -u jukelet -f
```

## What it says

Each press is followed step by step, a line each:

1. the key and what it showed;
2. what the node decided;
3. what the output was handed, and whether it took it;
4. what the output said of it afterwards.

A problem with the configuration, a source or a device is logged with its reason.

## When a plugin fails

A plugin that fails, by a fault in its code, is set aside, and the log says which one, in which call, and what it
said. The node goes on without it: the items of a source show as unavailable, the devices of an output or a surface
count as gone, and an integration is told nothing until it is back; what it asked and was not done yet is dropped.

The node starts the plugin again after a second, and waits twice as long after each failure that follows within ten
minutes, up to five minutes. After five failures within ten minutes it gives up until the node is restarted or the
plugin's own settings change; reloading the same configuration does not bring it back. An output that is back within
ten minutes of its last failure is asked to stop what Jukelet was playing on its speakers when it failed; whether it
can depends on the plugin. The API's `node.overview` lists each plugin that is set aside under `failed`, with what
happened and when it is tried again; the WebUI does not show it yet. What happened is said as the log says it, without
passwords, and cut short; an integration that asks is told which plugin it is, not what happened.

A plugin that hangs is set aside too. The node waits up to five seconds for each call, and takes no press meanwhile;
once a call has held it for a second, the log names the plugin and the call, and says so again when the node goes on.
A call that has not answered after five seconds fails the plugin as above, and the log says, for example, `did not
answer within 5 s in output.play`. The plugin's own work is not stopped: it ends when it ends, and what it answers then
is dropped, but what it does still happens: a play that reaches a speaker late may start it after the plugin started
again stopped it. Until then the plugin may also still hold a device, such as a Stream Deck, which the plugin started
again may then not be able to open.
A request to the API that the node does not answer within five seconds is told which call holds it.

## Options

They are added to the node's command line. After the [installation](../install.md), they go into
`JUKELET_OPTIONS` of `/etc/default/jukelet`, which replaces the options of the service as a whole: keep
`--media 0.0.0.0:7879` on that line, or speakers on the network can no longer play local files.

```sh
# /etc/default/jukelet
JUKELET_OPTIONS=--media 0.0.0.0:7879 --detailed-log
```

Then `sudo systemctl restart jukelet`.

| Option | What it does |
|---|---|
| `--detailed-log` | Also logs each key going down and up, each position an output reports, each file a speaker fetches, and each command sent to a speaker with its answer. About a line a second for each output that plays. |
| `--log-time on` or `off` | Writes the date and the time at the start of each line, or not. Without it, the time is left out under systemd, whose journal keeps it, and written elsewhere. |

## What it keeps out

An address in the log loses the parts that grant access to it: a name and password, its query, and a part of its
path that looks like a token. A token written anywhere else is not recognised, so keep secrets out of names and
labels. The log does name what plays: titles and the paths of files.

The node does not rotate a file its log is written to; under systemd the journal does.
