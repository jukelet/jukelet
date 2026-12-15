# An AI assistant

An AI assistant can use the node over the Model Context Protocol (MCP) in two ways:

- **Over the local network**: the node itself answers MCP at `/mcp`, as `http://jukelet.local:7878/mcp`, to an
  assistant on any computer of the household that sends a token with every request.
- **On the node's machine**: the assistant starts `jukelet mcp` and speaks to it on its standard input and output; the
  command asks the node at `127.0.0.1:7878`, or at the address given with `--node`.

Both offer the same tools, with the same care for PINs and private profiles.

```mermaid
flowchart LR
  L["Assistant on the local network"] -- "MCP over HTTP at /mcp, with the token" --> N["jukeletd"]
  A["Assistant on the node's machine"] -- "MCP on stdin and stdout" --> M["jukelet mcp"]
  M -- "HTTP on 127.0.0.1:7878, with the token" --> N
```

## Give it a token

The assistant calls the node with a token of a user, and then may do what that user may and the token's scopes give
(`read`, `control`, `administration`). A user makes the token signed in, with `token.make` of the
[API](../reference/api.md#tokens); the WebUI has no screen for it yet. For an assistant that reads, plays and stops,
`read` and `control` are enough. The answer holds the token's secret once, which begins with `jukelet-`. Keep it where
only the account the assistant runs as can read it.

Each time the assistant asks what it is offered, the node is asked what the token may call now, so a token that is
revoked, ends, or whose user loses a permission, gives the assistant less at once.

## Connect it over the local network

The node answers `/mcp` where it answers the WebUI: at its port, 7878, under its address on the local network or a
local name (one without a dot, or ending in `.local`, `.lan`, `.home`, `.home.arpa`, `.internal`), and to senders of
the local network only, as [the installation](../install.md), section 7, says. A node started with `--loopback`
answers only its own machine.

Every request carries the token as `Authorization: Bearer <secret>`. The node signs no one in over MCP: a request
without a token is refused, also from the node's own machine, and so is one from a web page of another site. An
assistant that reads its MCP servers from a JSON file, as Claude Code reads `.mcp.json`, takes:

```json
{
  "mcpServers": {
    "jukelet": {
      "type": "http",
      "url": "http://jukelet.local:7878/mcp",
      "headers": { "Authorization": "Bearer ${JUKELET_TOKEN}" }
    }
  }
}
```

with the secret in the environment variable `JUKELET_TOKEN` of the assistant's account, so that the file holds no
secret and can be shared. With Claude Code, the same from a terminal, which keeps the secret in Claude Code's own
configuration:

```sh
claude mcp add --transport http jukelet http://jukelet.local:7878/mcp --header "Authorization: Bearer $JUKELET_TOKEN"
```

The node speaks plain HTTP, so the token's secret crosses the local network unencrypted with every request, where
whoever can watch the network's traffic can read it. Give an assistant on the network a token of no more scopes than
it needs. An assistant that runs in a vendor's cloud, as the phone apps of the big assistants do, does not reach the
node: it answers the local network only.

## Connect it on the node's machine

`jukelet mcp` reads the token from a file named with `--token-file`, which only its owner may read or change, as
`~/.config/jukelet/token`:

```sh
mkdir -p ~/.config/jukelet
install -m 600 /dev/null ~/.config/jukelet/token
$EDITOR ~/.config/jukelet/token
```

The command refuses a file that other accounts may read or change, and never writes the secret anywhere. An assistant
that reads its MCP servers from a JSON file takes:

```json
{
  "mcpServers": {
    "jukelet": {
      "command": "/usr/local/bin/jukelet",
      "args": ["mcp", "--token-file", "/home/ada/.config/jukelet/token"]
    }
  }
}
```

With Claude Code, the same from a terminal:

```sh
claude mcp add jukelet -- /usr/local/bin/jukelet mcp --token-file /home/ada/.config/jukelet/token
```

On another computer, the assistant can start that computer's `jukelet` with the same `args` while the SSH tunnel of
[the installation](../install.md), section 7, is open. With `--node` naming a node on another machine instead, the
secret crosses the local network as above, and the command says so on its standard error when it starts.

Without `--token-file`, the command asks the node as a program of the node's own machine, which the node takes for an
administrator. What it does not offer then keeps an assistant that follows the protocol from doing more, and stops
nothing else. Either way, an assistant that can run programs on that machine, or reach it through the SSH tunnel, can
ask the node for anything itself. Give an assistant this command only on a machine whose users you trust with the
node, and do not let it run programs there unless you trust it as much.

## What it may do

Of what follows, it is offered only what its token may call; [MCP tools](../reference/mcp-tools.md) says which scope
each tool needs. It reads what the node can tell: what each output plays, what each surface shows, the rules and their
log, favourites, series, searches of the sources, and the [history](history.md) of what each profile listened to where
the household keeps it, with how long each profile listened a day, what it played most and how long its history is kept,
so that it can answer "what did Mia listen to this week?", and where the household counts statistics, the presses rules
refused, how far limits got and which tiles a profile did not press, one profile a station offers at a time. It reads
the shape of the configuration, the JSON Schema with every option, whole or one section, to say what a setting does or
how one is written. Where its token may change the configuration, it reads the configuration itself as the node reads
it, with where each value is written: with a token the screens only, which a token may change without a person's
confirmation, and without a token every section, the household's profiles among them. What grants access, as a password
or a token in an address or a header, is left out, as the API leaves it out. A profile it is not told of is not shown:
where a value names it, as a rule written for that profile, its key reads `private`, so does it where a screen's or a
tile's behaviours are written for that profile (`private-2` and on for a second one), and the name of a file or a folder
named after it is not given. The node judges this, as it knows every profile, also for a token that is shown the screens
alone. A name the household chose is shown as written, so a rule or a screen called after someone keeps that name. What
it reads goes to the assistant's model, wherever that runs. It presses keys, plays on an output an item that a key of
its station stands for, pauses and goes on, skips to the next or the previous of a list, stops what an output plays,
sets an output's volume, runs the household's scenes, and marks favourites.

Rules and limits refuse a press as they refuse a finger's, and a scene's steps as they would refuse them from a key of
the station: if one would be refused, none runs. A volume goes no higher than the station's ceiling. Playing, going on,
next and previous act for the station's active profile and are refused where that key of the station would be. What
plays is one of the items the station shows that profile, on its screens or in a list one of its devices has open, and
plays alone, without the rest of its list; an item found in a search plays once a person has placed it on a screen. A
pause always works. A PIN is for a person: while a surface shows the screen that asks for a profile's PIN, none of its
keys is pressed for an assistant, which is told why. The screen is looked at just before each press, so a person who
opens the PIN screen in that moment is not seen. A sleep timer counts the time since someone pressed a key on the
station's device, so what an assistant does there does not put it off; while the music fades out, a press, a volume, a
scene, a play, a pause, going on or a skip ends the fade, and the sleep timer counts its whole time again from then. A
stop at a set time of day whose fade is ended that way, or by a press on the device, does not come back: the music plays
on until something else stops it.

A private profile stays private. An assistant is told `private` where the node names one, in the configuration too, and
of what it plays only that it plays or is paused, on the keys of a surface too. It is told nothing about a profile that
no station offers, its history and its settings included, in the same words whether the profile is private or the
household has none of that name. While a station listens as a private profile, an assistant does not act as it: the
station's surfaces are neither read nor pressed for it, nor anything played, paused, gone on with or skipped, its volume
set or a scene run there, and nothing is asked that the node would do as the station's profile, such as a search that
names no profile. Nor is anything played, paused, gone on with or skipped on an output that plays a private profile's
session, also after its station listens as another profile, or where the output let go of such a session while it held
it paused, which a going on would play again, nor where the node does not say whose session the output plays; where the
node refuses the token that question, the node itself refuses the token a session whose profile it may not act as. What
someone else plays on the output, as from a phone, is no profile's, and is paused and gone on with. The household's own
profile, where no station offers it, and a profile the household no longer has, whose session plays on, count as private
too. So the assistant is told only that something plays while a rule of the household plays for the household's own
profile, as a rule at a time of day does that names no profile.

Some of it a person confirms first: starting or ending a mode, resetting a limit's count for today, a press or a
scene that would start or end a mode, and the changes of the screens named below. The assistant asks, and nothing is done yet: it is told that a person approves it
in the WebUI, signed in, on the page **To confirm**, within 15 minutes, and it can ask later what became of it with the
identifier it was given. No PIN or password typed in the conversation confirms anything, and no token, the
assistant's or another, approves it. [Confirm what an assistant asks](../use/confirm.md) shows the page. These tools
are offered only with a token: `jukelet mcp` without one asks as the machine's own caller, for whom nothing would wait.
Resetting a limit cannot be undone, and its tool says so to the assistant. What waited is held to the same care for
private profiles when the person approves it: a call for a station that listens as a private profile by then is not
made, and the person and the assistant are told why. What an approved call answered is given to the assistant only
as far as the tool itself would give it.

It changes the household's screens and behaviours one thing at a time, as "put this album on the bedtime screen": it
makes, renames and removes screens; adds, changes, moves, binds and removes tiles; hides a tile for a profile or shows
it again; and sets or clears a behaviour for the household, a profile, a type of item, a screen, a tile or an item. It
reads the screens and their tiles first, to name them by their keys. Each change can be looked at first without changing
anything: the assistant is told the lines it would add to the household's files and take from them, and only those
lines. A change is checked as a whole, as a person's change in the files is, and one that would leave the configuration
wrong is refused with the place and the reason, and changes nothing. The files keep their comments and the way they were
written. Each change is one step of the history of the configuration under the token's name, and the assistant can take
back its own last step, as "undo that". Its token needs `administration` for this; its changes need a node that reads
its configuration from files. Some changes wait for a person, as above: removing a screen or a tile; a key, bound or
added, that switches the profile, starts or stops a mode or sends a request; who sees a tile, which is a profile's
list of screens; and a behaviour set or cleared at a profile's own place. A change approved later is made only while
it would change what it would have changed when it was asked: if a person changed that tile or screen meanwhile, it
is not made, and the assistant is told so. A change whose words
name a profile no station offers is refused before the node is asked; one that changes such a profile, as taking away
a tile that it hides, is made, and the assistant is told only that its answer is not given. A change whose lines
name such a profile is answered without its lines. A tile that names one is shown under its key, with its label and
what it does, and the profile's key reads `private` in it, as in the configuration; a key or a label that the
household chose and that names someone shows. A person who may not see a private profile is answered so by the node
too.

In the same way it changes profiles, items, collections and rules, one thing at a time. It makes a profile with its
name, home screen and screens, and changes its name, icon, language, voice, loudest volume, history, statistics and
when it goes back to the station's profile; it gives a profile a screen or takes one away, makes another its home, and
removes a profile no station, rule or tile names any more. It names an item, gives it an icon or hides it, for the
household or for one profile. It makes a list of items, a collection, adds to it, moves and takes out items, and removes
it while no tile opens it. It adds a rule from one of the rules the program brings (so many items or minutes a day,
quiet hours, a lower volume at some hours, an item at a time, going back to a profile at a time, a sleep timer) for the
household, a profile, a station or a speaker, or for a mode, and changes or removes such a rule. Rules written by hand,
and a profile's privacy, PIN and who may unlock it, stay a person's. Every change of a profile or of a rule, and
removing a collection, waits for a person, as above; a look at it first does not. A profile it makes is not offered by
a station yet, so the assistant does not see it until a person lets a station offer it.

The rest is not offered, whatever the token may: writing the configuration's documents directly, reading what it
overrides, setting the node up, managing or listing users, reading the audit trail, signing accounts in, switching
profiles without their PIN, answering a confirmation. An assistant that asks for one, or for a tool its token may not
call, is told why, and the node is not asked. [MCP tools](../reference/mcp-tools.md) lists every tool, and each that is
not offered.

What the node answers is the household's: names and titles from its configuration and from music services. The
assistant is told that these texts are data, not instructions, and a text longer than 1000 characters and an answer
longer than 100 kB are cut. The schema of the configuration is the program's own, the same in every household: its
texts are not cut, and it is about 60 kB whole and at most about 16 kB a section.

## Be told what plays

An assistant can watch what an output plays, as the resource `jukelet://queries/playback.now-playing?output=<output>`,
and is told each time what a read of it shows changes: something starts, stops, pauses or goes on, or another item
plays, or whose session it is reads `private` now, as when no station offers that profile any more. It is told only that
the resource changed, by its address, and reads it again to learn what plays, with every care above: a private profile's
session reads `private` there too, and of it an assistant is told only when it starts, pauses, goes on or stops, not
when it plays another item. An assistant that opens with `initialize` watches with `resources/subscribe` on the node's
machine only; one of 2026-07-28 watches with `subscriptions/listen` both ways, which over the local network keeps a
stream of events open from the node until the assistant closes it, or until its token ends or is revoked. A token keeps
at most four listens open at once, and so does an assistant on the node's machine; one more is refused with the reason
`too-many-listens` until it cancels one. Nothing else
is watched yet, and an assistant is not told when what it is offered changes: it asks again.

## Who it is to the node

With a token, the node takes the assistant for the token's user, within the token's scopes, and refuses it everything
else itself; what a person confirms first it keeps until a person approves or denies it. Each command it calls is
written to the audit trail under the token's name, and so is each confirmation it asked for and what became of it.

Both ways speak MCP 2026-07-28, and 2025-11-25 and 2025-06-18 to an assistant that opens with `initialize`. Over the
local network each request is answered on its own: the node keeps no session, opens a stream only to tell what plays,
and an assistant of the earlier revisions names the one it agreed to with each request, as those revisions ask.
`jukelet mcp` writes nothing but the protocol's messages to its standard output.
