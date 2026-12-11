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
| `--log-time on` or `off` | Writes the time at the start of each line, or not. Without it, the time is left out under systemd, whose journal keeps it, and written elsewhere. |

## What it keeps out

An address in the log loses the parts that grant access to it: a name and password, its query, and a part of its
path that looks like a token. A token written anywhere else is not recognised, so keep secrets out of names and
labels. The log does name what plays: titles and the paths of files.

The node does not rotate a file its log is written to; under systemd the journal does.
