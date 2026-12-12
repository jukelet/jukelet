# Importing a content pack

A content pack is screens, series and modes that someone else made and shares, such as a set of fairy tales. Until the
WebUI can import one, whoever runs the node imports it with a command, on the machine of the node.

```mermaid
flowchart LR
    pack["The pack's folder"] --> preview["What it is, where it plays from,<br/>what to look at"]
    preview -->|confirmed| copy["A copy beside packs/"]
    copy -->|"one rename"| packs["packs/ in the state folder"]
    packs --> node["The node reads it"]
```

## Steps

1. Look at the pack first. This changes nothing:

   ```sh
   jukelet pack import ~/Downloads/classic-tales /etc/jukelet --state /var/lib/jukelet --dry-run
   ```

   Name the household's configuration and the state folder as the node is started with them. The command shows what
   the pack is and what it brings; which of the household's sources it plays from, with every folder and item it names
   there; what to look at before importing it, such as a scene, a rule that acts at a time of day or changes the
   volume; which profiles would show its screens; and whether the node would run it, or leave it out and why. It also
   says here what would stop the import, such as a choice below that needs a running node when none runs.
2. Where the household has several sources of a plugin the pack needs, say which one it plays from, as
   `--source podcasts=pods`. The node must be running: it keeps the choice with the changes made in the WebUI. A node
   that does not run is not written for, so start it first, or name the source in the household's files as the
   [configuration](configuration.md#where-a-pack-plays-from) page shows.
3. A profile that lists the screens it shows does not show the pack's until they are added to its list:
   `--attach leo` adds them, and the command says which screens each profile gets. A profile without such a list
   shows every screen already, and keeps it so. Like a source, this is kept by the running node, which from then on
   keeps the profile's whole list, as it keeps a change made in the WebUI, over the list in the household's files.
4. Run the command again without `--dry-run`, and answer `y`. With `--yes` it does not ask; without a terminal, as in a
   script, it needs one of the two.

A running node reads the pack within about ten seconds; one that does not run reads it when it starts. The log says
which source the pack plays from, as for every pack. With `--source` or `--attach`, the pack is put in place first and
the choice handed to the node then, as the node checks it against the packs it has; until then the log may say that the
pack is left out for want of a source. Should the node refuse the choice, the pack is taken out again and nothing is
imported; so it is when the node that answers is not the one that runs on the state folder, which the command says.
Should the node give no answer, the pack stays in place, and the node's log says whether it took the choice.

## What the import does not do

- It imports nothing that the node would leave out, and does not replace a pack that is there already. A pack that is
  there already as this one, file for file, as an import stopped on the way leaves it, is not copied again: the
  command goes on to give the node the choices above.
- It makes no state folder: one that is not there is likely mistyped. It does not import while a program other than a
  node holds the state folder, as while a backup is put back, nor while another import puts a pack in place.
- It copies only what a node reads of a pack: files and folders whose names start with a dot stay behind. A link, a
  file with a second name, more than 4096 files and folders or more than 256 MiB stop it, and nothing is put in place.
- It imports no pack that names the whole of a source, or anything below a top folder named `library`, which stands
  for an account's library at every source: rename such a folder of local files, or name the folders inside it.
- It adds no key that opens the pack's screens: a placement of the household's, or a profile's home, names one, as
  `classic-tales/stories`.
- It does not yet say whether the services have the items, nor whether the node has the capabilities a pack asks for.

When the node's API does not listen on `127.0.0.1:7878`, name it with `--node <host:port>`, and name only the node that
runs on the state folder: another node would keep the choices in its own files, which the command notices only
afterwards. When the node is started with `--managed <file>`, give the import the same. A node reads no name in `packs/`
that starts with a dot, so what an import keeps there while it copies, `.import.lock` and `.import-<id>`, never stops a
node, and a node reads none of it.
