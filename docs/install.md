# Installing a node on Linux

This page installs a Jukelet node on a Raspberry Pi, or on another Linux machine with systemd, so that it starts at
boot under an account of its own, opens a Stream Deck attached to the machine and plays on speakers of the local
network. It is done by hand, one command at a time; a system image, a package and updates that roll back by
themselves come later (roadmap, 0.8). [`CONTRIBUTING.md`](https://github.com/jukelet/jukelet/blob/main/CONTRIBUTING.md)
says how to write a configuration for the devices and how to try a node from a clone.

The files it installs are in the repository's `packaging/linux/`:

| File | Installed as | What it is |
|---|---|---|
| `build.sh` | – | Builds `jukeletd` and `jukelet` for the machine in a container |
| `jukelet.service` | `/etc/systemd/system/jukelet.service` | The unit that starts the node at boot |
| `60-jukelet-streamdeck.rules` | `/etc/udev/rules.d/60-jukelet-streamdeck.rules` | The right to open a Stream Deck |

## What it needs

- **The machine**: a Raspberry Pi 4 or 5 with Raspberry Pi OS Lite (64-bit), or any 64-bit ARM or x86_64 machine
  with Debian 12 or 13, or a system derived from them, with systemd. An account that may use `sudo`, and SSH to it.
  A Raspberry Pi 3 or Zero 2 W is not tried.
- **Another computer** that builds the programs, with Docker and a clone of the repository. A Mac with Apple
  silicon or an ARM Linux machine builds for the Pi natively, an x86_64 machine with Debian's cross compiler; the
  container brings both.
- **The configuration** of the household, a folder of YAML files that `jukelet config check` accepts.
- **The network**: the speakers and the node on one local network. Give the machine a fixed address in the
  router's DHCP settings: speakers are handed addresses of the node to fetch files from.

The layout:

| Path | Owner | What is there |
|---|---|---|
| `/usr/local/bin/jukeletd`, `/usr/local/bin/jukelet` | root | The node and the command line |
| `/etc/jukelet/` | who edits it; group `jukelet` | The configuration; the node reads it, writes what is changed in the WebUI into it, and keeps the history of those changes in `.jukelet/` |
| `/srv/jukelet/media/` | who fills it; group `jukelet` | The household's local files, if it has any |
| `/var/lib/jukelet/` | `jukelet` alone | The state folder: `state.db`, `identity.json`, `cache/` |
| `/etc/default/jukelet` | root | Options of the program, if any beyond the unit's |

## 1. Build the programs

On the computer, in the clone:

```sh
packaging/linux/build.sh aarch64      # a Raspberry Pi; x86_64 for a PC
```

The first build fetches Debian, the Rust toolchain and the crates, and takes some minutes; the next ones keep them
in Docker volumes. The programs are left in `target/packaging/linux-aarch64/`. Built against Debian 12's C library,
they run on Debian 12 and 13. Built after `npm ci && npm run build` in `webui/`, the node carries the WebUI's pages.

Copy them to the machine (`pi` is the machine's name on the network, `raspberrypi.local` on a fresh Raspberry Pi
OS):

```sh
scp target/packaging/linux-aarch64/jukeletd target/packaging/linux-aarch64/jukelet \
    packaging/linux/jukelet.service packaging/linux/60-jukelet-streamdeck.rules pi:
```

## 2. Install them

On the machine, from the folder they were copied to:

```sh
sudo install -m 0755 jukeletd jukelet /usr/local/bin/
jukeletd --version
```

The account the node runs as, with no password and no shell, in the groups that own the deck (`plugdev`) and the
sound device (`audio`):

```sh
sudo adduser --system --group --no-create-home --home /var/lib/jukelet jukelet
sudo usermod --append --groups plugdev,audio jukelet
```

The folders of the configuration and the media belong to the person who edits them. The group `jukelet` may read
the media, and may read and write the configuration, since the node writes what is changed in the WebUI into it. The
set-group bit gives every file and folder made in them later to the group as well. That person joins the group,
without which the system takes the bit off a folder they make there; it applies from their next login:

```sh
sudo install -d -o "$USER" -g jukelet -m 2770 /etc/jukelet
sudo install -d -o "$USER" -g jukelet -m 2750 /srv/jukelet/media
sudo usermod --append --groups jukelet "$USER"
```

The state folder is made by systemd when the node first starts.

## 3. Let the node open the deck

A Stream Deck is a HID device, which on Linux is root's alone unless a rule gives it out. The rule gives the
`hidraw` device of every Elgato device to the group `plugdev`:

```sh
sudo install -m 0644 60-jukelet-streamdeck.rules /etc/udev/rules.d/
sudo udevadm control --reload
sudo udevadm trigger --subsystem-match=hidraw
ls -l /dev/hidraw*        # the deck's device: crw-rw---- root plugdev (crw-rw----+ beside a desktop session)
```

Plugging the deck out and in again does the same as the last two commands. A rule written earlier for the deck
under another name can be deleted.

## 4. Put the configuration in place

Copy the household's configuration into `/etc/jukelet/` and its files into `/srv/jukelet/media/`, for example from
the computer:

```sh
rsync -rlt --chmod=D2770,F0660 home/ pi:/etc/jukelet/
rsync -rlt --chmod=D2750,F0640 media/ pi:/srv/jukelet/media/
```

Without `-a`, the files take the group of the folder, `jukelet`, and not that of the computer's account, which the node
could not read or write. Write the folder of the files as the root of the source of local files, as the machine sees it
(`/srv/jukelet/media`). Check the configuration on the machine, and that the node's account reads all of it (the second
command lists nothing then):

```sh
jukelet config check /etc/jukelet
(cd / && sudo -u jukelet find /etc/jukelet /srv/jukelet/media \! -readable)
```

The node writes a file in place of the old one with the old one's permissions, and a file it makes new is readable and
writable by the group, so the person who edits the folder can go on editing what the node wrote.

Keep the configuration in one place: the node applies an edit to `/etc/jukelet` within a second, and writes what is
changed in the WebUI into it, so a second copy edited elsewhere is easily copied over the first. Copy the folder back
from the machine before you edit it elsewhere. Keeping the folder in Git is a good way to see what changed; the node
keeps its own history of each change in `/etc/jukelet/.jukelet/`, which Git may leave out.

## 5. Keep the log

The node's log goes to systemd's journal. Raspberry Pi OS keeps the journal in memory only, so that it is lost at
every restart, and with it what led to one. To keep it on the card, at most 200 MB of it:

```sh
sudo mkdir -p /etc/systemd/journald.conf.d
printf '[Journal]\nStorage=persistent\nSystemMaxUse=200M\n' \
    | sudo tee /etc/systemd/journald.conf.d/90-jukelet.conf
sudo systemctl restart systemd-journald
sudo journalctl --flush
```

The last command moves what the journal holds to the card now; from the next boot on it is written there at once.

## 6. Start the node

```sh
sudo install -m 0644 jukelet.service /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now jukelet
systemctl status jukelet
journalctl -u jukelet -f
```

The first lines say where the node is and where speakers fetch its files:

```text
Jukelet is running at http://127.0.0.1:7878
  The local network reaches it at http://192.168.1.20:7878

  Its configuration is /etc/jukelet
  Changes made through it are written into its documents, their history into /etc/jukelet/.jukelet
  Speakers on the network fetch its files from http://192.168.1.20:7879/media
```

The unit starts `jukeletd run /etc/jukelet --state /var/lib/jukelet --media 0.0.0.0:7879`. Other options go into
`/etc/default/jukelet`, which replaces the unit's options as a whole, then `sudo systemctl restart jukelet`:

```sh
# /etc/default/jukelet
JUKELET_OPTIONS=--media 0.0.0.0:7879 --hooks 0.0.0.0:7880 --detailed-log
```

`--detailed-log` writes each key going down and up and each command sent to a speaker, about a line a second for
each output that plays; `--hooks` takes incoming webhooks from the local network. `jukeletd --help` lists them all.

From now on the node starts at boot, and again five seconds after it ends with an error. At boot it waits until the
network is up, or until the system stops waiting for it; without a network it starts all the same, plays what is on
the machine, and finds the speakers when the network comes.

## 7. Use it from another computer

The WebUI answers the whole local network at port 7878, as the second line above says: `http://192.168.1.20:7878`,
or the machine's name, as `http://jukelet.local:7878`. It answers only senders of the local network, and only under
the machine's address or a local name (one without a dot, or ending in `.local`, `.lan`, `.home`, `.home.arpa`,
`.internal`); a request that came through a proxy is refused. The networks it takes as local are those of the machine's
interfaces, apart from tunnels and VPNs; its log names them when it starts.

A node without users waits for its first one, who looks after it. Until then it prints a setup code in its log:

```text
No one is set up yet. Open Jukelet's web page and enter the setup code 7KQM-2XRB.
```

`journalctl -u jukelet | grep "setup code"` finds it. Open the WebUI, enter the code, a name and a password: that user
is the node's administrator, and is signed in. "Show the code on the device" puts the code on the keys of the control
surface for two minutes instead. The administrator adds everyone else under **People**, with a role and a first
password, and they sign in with those.
A browser stays signed in for 30 days after it was last used, until it signs out, or until its user's password or role
changes.

A program on the node's machine may do everything without signing in, when it asks for the node at `localhost` or
`127.0.0.1`: `jukelet status` there, or from another computer through SSH, which carries a port to the machine
itself. On the device, use `localhost` or `127.0.0.1`, not the machine's name: under its name, as `--node pi:7878`, a
program signs in as everyone does, though the name leads to the machine itself. The tunnel may use another port on
the computer, as `--node 127.0.0.1:17878` after `ssh -L 17878:127.0.0.1:7878 pi`:

```sh
ssh -L 7878:127.0.0.1:7878 pi
```

Jukelet 0.4 supports no reverse proxy in front of the node, as nginx or Caddy. A proxy that adds a forwarding header,
as `X-Forwarded-For`, is refused. One that adds none passes its clients on as requests from the machine itself. If it
keeps the name they asked for, as `jukelet.lan`, they sign in as everyone does. But nginx's own default,
`proxy_pass http://127.0.0.1:7878;` without `proxy_set_header`, sends `Host: 127.0.0.1:7878`: the node cannot tell its
clients from a program on the machine, and every one of them may do everything without signing in.

To keep the WebUI and the API on the machine itself, as before the first user is set up on a network that others
share, put `--loopback` into the options:

```sh
# /etc/default/jukelet
JUKELET_OPTIONS=--media 0.0.0.0:7879 --loopback
```

The commands that write the node's secrets keep them in its state folder, which only the account `jukelet` may
read; they are run as that account, and the node reads them when it starts:

```sh
sudo -u jukelet jukeletd pin <profile> --state /var/lib/jukelet
sudo -u jukelet jukeletd secret <name> --state /var/lib/jukelet
sudo -u jukelet jukeletd hook <name> --state /var/lib/jukelet
sudo systemctl restart jukelet
```

A user who lost the password, the administrator too, is given a new one the same way, over SSH; the running node takes
it at once, without a restart, and its [audit trail](run/audit.md) records it. There is no other way back to a lost
password:

```sh
sudo -u jukelet jukeletd user password <name> --state /var/lib/jukelet
```

A new password signs the user out of its browsers, but leaves the tokens its programs call with. A user who changes a
password because someone else may know it looks at its tokens too, with `token.list` of the
[application API](reference/api.md#tokens), and revokes those it did not make.

An AI assistant on the machine, or on a computer with the tunnel open, can use the node too:
[An AI assistant](run/assistant.md) says how.

### Signing in to Spotify

A household listens to Spotify through an app of its own, which one of its people registers once at Spotify; the
account that registers it needs Spotify Premium. Sign in to the WebUI as an administrator and open **Accounts**.
Under "Register the app at Spotify" it shows the steps, and the address to give as the app's Redirect URI, exactly so:

```text
https://auth.jukelet.org/callback
```

The app's settings then show its Client ID. Give it on the same page, or write it into the configuration as the source's
setting `client-id` (section 10 of [the configuration schema](config-schema.md)).

Then press **Sign in** beside the account. Spotify asks you to sign in and to agree. Afterwards it sends the browser
to Jukelet's page at `auth.jukelet.org`, which passes it straight on to this node, and the WebUI shows the account
as signed in. That page keeps nothing and sends nothing of its own; it passes the browser on only to an address of a
local network. So open the WebUI under the machine's address or a local name, as `http://192.168.1.20:7878` or
`http://jukebox.local:7878`, and sign in at home, on the network the node is on. Under another address, the WebUI
opens Spotify in a tab of its own, Jukelet's page shows the address to copy afterwards, and you paste it back into
the WebUI.

An app registered before with another Redirect URI keeps working when the source's setting `redirect` names that
address: the WebUI shows it under "Register the app at Spotify", and after you agree, the browser ends at that address,
where nothing may answer. Copy the whole address from the browser's address bar and paste it into the WebUI.

`jukelet accounts spotify-app` and `jukelet accounts sign-in spotify <account>` do the same on the machine, over SSH,
for those who prefer a terminal. There the page shows the address to copy into the terminal instead ("Accounts as
built" in section 10 of [the configuration schema](config-schema.md)).

## Updating

Build and copy the new programs as in step 1. On the machine, keep the old programs and a copy of the state, which
a newer node may change in a way an older one does not read:

```sh
sudo systemctl stop jukelet
sudo cp -a /var/lib/jukelet /var/lib/jukelet.before-update
for program in jukeletd jukelet; do sudo cp -a /usr/local/bin/$program /usr/local/bin/$program.previous; done
sudo install -m 0755 jukeletd jukelet /usr/local/bin/
sudo systemctl start jukelet
```

To go back:

```sh
sudo systemctl stop jukelet
for program in jukeletd jukelet; do sudo cp -a /usr/local/bin/$program.previous /usr/local/bin/$program; done
sudo rm -rf /var/lib/jukelet && sudo cp -a /var/lib/jukelet.before-update /var/lib/jukelet
sudo systemctl start jukelet
```

What the household did between the update and the way back, as the count of a day's stories, is lost with it, and
an account whose service has replaced its sign-in's token in the meantime must be signed in again. Delete the
copies once the new version runs as it should.

### Updating from a version that kept `managed.yaml`

An earlier version kept what was changed in the WebUI in `/var/lib/jukelet/managed.yaml` and never wrote
`/etc/jukelet`. With the new programs in place, let the node write the configuration folder and install the new unit:

```sh
sudo chmod -R g+w /etc/jukelet
sudo install -m 0644 jukelet.service /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl restart jukelet
```

At its start the node writes what `managed.yaml` says into the configuration's files, as one step of its history, and
removes `managed.yaml`; its log says so. Where it cannot write the folder, it runs all the same, says why in its log,
refuses changes from the WebUI, and keeps `managed.yaml` until a later start can bring it in.

## Moving a node to another machine

Stop the old node for good (`sudo systemctl disable --now jukelet`), install the new machine as above without
starting it, and move the state folder: `identity.json` holds the sign-ins of the accounts, and Spotify replaces a
sign-in's token each time it is used, so two nodes with copies of one state folder sign each other out. On the old
machine, `sudo tar -C /var/lib -czf jukelet-state.tar.gz jukelet`.

A service that has started once has made a state folder of its own, which the moved one must not be mixed into.
If `/var/lib/jukelet` is there on the new machine, set it aside first:

```sh
sudo systemctl stop jukelet && sudo mv /var/lib/jukelet /var/lib/jukelet.unused
```

Then, on the new machine, after copying the archive:

```sh
sudo tar -C /var/lib -xzf jukelet-state.tar.gz
sudo chown -R jukelet:jukelet /var/lib/jukelet && sudo chmod 0700 /var/lib/jukelet
sudo systemctl enable --now jukelet
```

A node that was started by hand, with a state folder of another name, is stopped first (Ctrl-C, or `kill` with
its process number), so that it writes what it keeps; then its folder is copied into place on the same machine,
with `/var/lib/jukelet` set aside as above if it is there:

```sh
sudo cp -a <its state folder> /var/lib/jukelet
sudo chown -R jukelet:jukelet /var/lib/jukelet && sudo chmod 0700 /var/lib/jukelet
sudo systemctl enable --now jukelet
```

Delete the archive, the old folder and `/var/lib/jukelet.unused` once the new node runs.

## When something does not work

- **The deck stays dark.** `ls -l /dev/hidraw*` shows the group `plugdev`, and `id jukelet` shows the account in
  it; plug the deck in again after installing the rule. A deck that the kernel says it "cannot enable" in
  `journalctl -k` often has a bad cable or too little power: use a powered hub on a Raspberry Pi.
- **A speaker plays radio but not the household's files.** The speaker fetches them from the node on port 7879:
  the first lines of `journalctl -u jukelet` say the address, and a firewall on the machine must let the speakers
  reach that port, and the port the Sonos plugin takes their events on. While the machine has no address on the
  local network the node refuses files and says "this machine has no address on the local network now"; it names
  the address again for each file it hands out.
- **The day changes at the wrong time.** A Raspberry Pi has no clock that runs while it is off (the Pi 5 has one
  with a battery). Until the network gives it the time, `timedatectl` says "System clock synchronized: no", the
  node's log says "the clock is not synchronised", and the node goes on from the last time it kept rather than
  trust the clock; "the clock is synchronised again" follows when the system has the time.
- **The node does not start.** `journalctl -u jukelet -b` says why; a configuration it does not accept is named
  with file and line, as by `jukelet config check /etc/jukelet`.

## Removing it

```sh
sudo systemctl disable --now jukelet
sudo rm /etc/systemd/system/jukelet.service /etc/udev/rules.d/60-jukelet-streamdeck.rules
sudo rm -f /usr/local/bin/jukeletd /usr/local/bin/jukelet /usr/local/bin/jukelet*.previous
sudo systemctl daemon-reload
```

The configuration, the media and the state folder stay until they are deleted; the state folder holds the
household's history and the sign-ins of its accounts.
