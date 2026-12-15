# Application API

The node's WebUI, the `jukelet` command and other programs speak to the node through its API: commands at
`POST /api/v1/commands/<name>`, queries at `GET /api/v1/queries/<name>`, and a stream of changes at
`/api/v1/stream`. The published documents describe every operation: `schemas/openapi.json` (OpenAPI 3.1) and
`schemas/asyncapi.json` (AsyncAPI 3.0), in the repository.

An AI assistant reaches the same operations as tools of MCP at `POST /mcp`, behind the same checks, and only with a
token: [An AI assistant](../run/assistant.md) says how.

## Who may call

```mermaid
flowchart LR
    request[A request] --> network{From the local network,<br/>under a local name?}
    network -- no --> refused[403]
    network -- yes --> token{A token?}
    token -- yes --> program[Its user, within the token's scopes]
    token -- no --> session{A session's cookie?}
    session -- yes --> user[The signed-in user, by its role]
    session -- no --> machine{From the node's own machine?}
    machine -- yes --> local[Everything]
    machine -- no --> nobody[Signing in, and the setup<br/>while the node has no user]
```

- **A signed-in user** may do what its role grants (administrator, member or guest), as the table below says.
- **A program with a token** may do what the token's user may and the token's scopes give, but not what a person
  confirms first (see [Tokens](#tokens)).
- **A program on the node's own machine** that does not sign in may do everything: whoever has the machine has its
  configuration and its identity data too. It asks under `localhost` or an address of loopback, at any port, as
  through a tunnel to another port. A request from the machine under another name, the machine's own name too, signs
  in, as one a reverse proxy passed on must. `jukeletd demo --require-sign-in` has every program sign in all the
  same.
- **An integration** of the configuration asks through the plugin contract, not over HTTP, and only the few
  operations the node lets integrations ask. It is no user and is granted only to control playback, so it is held
  to the column of that grant too: it views no profile's history and changes no configuration. It is told `private` in
  place of a private profile, of what that profile's session plays and of its station's keys, and a press on such a
  station's keys, its volume and a scene on it are refused, also while that session plays on after the station left
  the profile; `node.overview` tells it no text of the host's, as why an instance or a snapshot failed.
- **Anyone else** may only sign in and ask whom the node takes it for; while the node has no user, it may set it up
  with the setup code too. Everything else is refused with 401.

The API answers only senders of the local network (loopback, link-local, or a network of one of the machine's
interfaces), only under the machine's address or a local name (one without a dot, or ending in `.local`, `.lan`,
`.home`, `.home.arpa`, `.internal`, `.localhost`) at the node's port, or under `localhost` or an address of loopback at
any port, and never a request that a proxy passed on. The network of an interface counts only when the interface is up
and is no tunnel or VPN (point-to-point, as WireGuard, Tailscale or `utun`), and only up to a prefix of /8 for IPv4 and
/48 for IPv6. The node's log names these networks when it starts.

## Signing in

`session.sign-in` takes a name and a password and sets the cookie `jukelet-session`: `HttpOnly`, `SameSite=Strict`,
`Path=/`, and `Secure` over HTTPS. A session lasts 30 days after it was last used. It ends when it signs out
(`session.sign-out`), when its user is taken away, or when its user's role or password changes; a user who changes its
own password stays signed in where it changed it. A session whose user may no longer act as its acting profile is taken
for none, and its cookie away; signing in again says why. `session.status` says whom the node takes the caller for,
and, to any caller but one who has not signed in, the operations it may call in `operations`, as far as their
permission and a token's scopes say before a call is read. One about a profile is listed only for a caller that may
view, or act as, some profile, and may still be refused for the profile it names.

A user who sets its own password with `user.set-password`, an administrator too, gives the one it has in
`current-password`, so that a browser left signed in does not let whoever has it lock the user out. A wrong one is
counted as a failed sign-in of the name is. An administrator who sets another user's password gives none.

Every command of a session sends the session's anti-forgery token, which `session.sign-in` and `session.status`
answer, in the header `jukelet-anti-forgery`, and the node's own origin in `Origin`. `session.sign-in` and
`setup.finish` send the origin only: a page may sign in while it does not know the session that another of its tabs
began. A WebSocket of a session is opened from the node's own origin. Queries need the cookie only.

A sign-in also sets the cookie `jukelet-device`, which names the browser as one the user signed in on: `HttpOnly`,
`SameSite=Strict`, sent with `session.sign-in` only, for a year. The node keeps its hash with the names of the users
who signed in on it, and forgets it for a user who is taken away or gets a new password.

Failed sign-ins are counted so that a stranger keeps no one from signing in where they signed in before:

- A browser that brings the cookie `jukelet-device` of the user it tries is counted by that cookie alone.
- Any other try is counted for the name and for the sender, by its whole address. Guessing at one name from many
  addresses is as slow as from one.
- A name no user can have fails at once and is counted for the sender only.
- The counts of users' names and of their browsers are kept for their whole time. Senders, and names that are no
  user's, are counted up to 4096 of each; past that, the one that failed longest ago is forgotten.

After five failures, each next try waits a second, then twice as long after each further failure, up to 15 minutes.
One try is checked at a time for each of these counts, and another waits until it is, for a minute at most. A try that
must wait is answered 429 with the seconds in `Retry-After`. `setup.finish` is counted for its sender the same way, and
so is a request with a token the node does not know, which counts for no user.

## Tokens

A program calls as a user with a token, which the user makes signed in with `token.make`: a name, one or more scopes,
the profiles it is limited to if any, and the days it lasts (1 to 365, 90 if not given). The answer holds the token's
secret, which begins with `jukelet-` and is shown this once; the node keeps only its hash. The program sends it with
every request as `Authorization: Bearer <secret>`, and is then its user, from any machine of the local network. A
request with a token is no session's: it needs no cookie, no anti-forgery token and no `Origin`.

The node speaks plain HTTP, so whoever can watch the local network's traffic can read a secret on its way. Give a
program its secret in an environment variable or in a file that only the program's account may read, never as an
argument of its command line, which every account of the machine may see. A program on the node's own machine that
sends a token is that token's user and no more: it gets less than a call from the machine without one, at `localhost`,
which may still do everything.

Wrong secrets are counted by the address they come from, as failed sign-ins are. A machine whose program keeps sending a
revoked or expired token is made to wait (`429`) for a while, with every token it sends, valid ones too, until that
program stops; every program on the node's own machine sends from one address.

Each scope gives, as far as the user may:

- `read`: views the history and statistics of profiles.
- `control`: controls playback, and activates the user's own private profiles, never another user's.
- `administration`: edits screens, series and cards, and administers the node, but for what a person confirms first.

A token that names profiles views and acts as those alone, and manages none. What a token may do is worked out at each
call from its user as the user is then: a user who loses a permission loses it in its tokens too. A token acts as its
user's acting profile, and is refused (`token-cannot-act`) while it may not act as it, rather than acting as another;
`token.make` refuses such a token at once (`acting-profile-left-out`). A press plays into the history of the profile
active on its station, so a token's press is refused (`token-cannot-act`) while a profile it may not act as is active
there, and so is its switch to such a profile. A token's press is refused before any of it runs where it would make such
a profile active, by what its key stands for, by a step of the key's list or of a scene, or by a digit of a PIN, and
where a rule that a press on the key sets off would make one active or play for one, by name or as the household's
profile where the household has one of its own (`token-cannot-act`); and where such a rule would start or stop a mode
(`confirmation-needed`). A token's `scene.run` is held as its press is, before any step runs: refused while a profile it
may not act as is active on the station, and where a step would make such a profile active (`token-cannot-act`) or send
one of the household's HTTP requests that no key sends, as one a rule sends at night (`confirmation-needed`). A token's
scene is checked by its own steps, and its press by what it does and by the rules that the press itself sets off. Rules
set off by what a press or a scene causes, as an item that starts to play, a profile that becomes active or a timer that
one of its steps starts and that runs out, are not held to the token: they are the household's rules, and act as they do
whoever pressed or ran the scene. So a token runs a scene that only starts a timer, and the rule that the timer sets off
may send a request that no key sends or start a mode. A token's `playback.stop` and `playback.set-volume` are not held
to the profile active on the station, as they play nothing into a history; its volume key and a scene that only sets the
volume are, as every press and scene of a token is. A token's `playback.play`, `playback.pause`, `playback.resume`,
`playback.next` and `playback.previous` are held as its press on the station's key is: refused while a profile it may
not act as is active on the station of the output (`token-cannot-act`). Pause, going on, next and previous act on the
session the output plays, for its owner, so they are also refused while the session is that of a profile the token may
not act as, though the station listens as another now, and so is a going on where the output let go of such a
profile's session while it held it paused, which plays it again for that profile (`left-owner` of
`playback.now-playing`). What someone else plays on the output has no owner.

A person confirms first what a token asks of these: `token.make`, `token.revoke`, `user.remove`, `user.set-role`,
`account.sign-out`, `counters.reset`, `history.delete`, `station.start-mode`, `station.stop-mode`, `plugin.restart`,
`node.clear-state-replaced`, `config.history`, `config.revert`, `config.restore`, `config.history-delete`, and an edit
of the configuration other than of its `screens`, `templates`, `series`, `collections`, `trees`, `items`, `behaviours`
and `cards`: rules, limits, modes, scenes and profiles can lift a restriction that binds a listener, and the rest is the
node's. So does a press or a scene of a token that would start or end a mode, and a change after which a key sends one
of the household's HTTP requests that no key sent before, by itself, by a step of its list or by a scene: a person
writes the requests and puts on a key those a press may send. A token's command of these is not made: it is kept, and
answered `202` with the kind `confirmation-pending`, a message that says a person confirms it in the WebUI, and the
confirmation's identifier as its `reason` (see [Confirmations](#confirmations)). A query of these, as
`config.history`, is refused (`confirmation-needed`), as nothing is kept for one. A token never makes `user.create`,
`user.set-password` and `account.sign-in.*`, which carry a password or sign in at a service, nor answers a
confirmation, nor a `config.change` that sets what `config.get` withholds as granting access, as a password in a
plugin's settings, a header of a request or an address with a password in it (`person-needed`): the user makes these
signed in, and nothing of them is kept to be shown.

A token asks for another token only with the scope `administration`, else it is refused at once
(`administration-needed`) and nothing waits; and the token it asks for gives no more than it does itself, no other scope
and no profile it does not have, and ends no later than it does, else the approved call fails (`token-gives-more`).
Without `days`, it ends after 90 days or when the asking token ends, whichever is sooner; with `days` that would outlive
the asking token, it fails. While it waits, `confirmation.list` gives the end it would have as `token-ends`.

### Confirmations

The node keeps a token's command that a person confirms first, with the arguments it was sent, for 15 minutes; a
signed-in person approves it in the WebUI, or denies it, and only then is it made, once, exactly as it was asked.
Nothing that waits is made otherwise, and nothing is kept across a restart of the node. A body the command could not
read is answered `malformed` at once, as when the command is made, and nothing waits.

- `confirmation.list` gives the confirmations the caller may see, the oldest first, or the one it names with `id`: a
  token those of its own calls, a signed-in user those of its own tokens, and one that may administer the node every
  one. Each says what was asked (`operation`, `arguments`), by which user and token, when it was asked and when it
  expires, and its `state`: `pending`, `approved` while it is made, `done`, `failed` with the `error` the node answered,
  `denied` or `expired`, with who decided and when. The answer of a call that was made, as a new token's secret, is
  given in `result` to the token that asked alone, known by its secret: a token made later under the same name is
  another token, and sees none of it.
- `confirmation.approve` and `confirmation.deny` answer a pending one by its `id`. Only a signed-in person answers one
  (`person-needed`): never a token, not one of the same user, nor a program of the node's machine that did not sign in.
  The person sees it (`no-such-confirmation` otherwise) and may call the operation itself, else the confirmation is
  refused as the operation would be and waits on. An approved call is made as the token now, within what the person may
  do, and fails as the token would where the token was revoked or its user may no longer make it. A call that an
  assistant's MCP server sent, which says so in the header `jukelet-via: mcp`, is held to the assistant's guard of
  private profiles again: where its station listens as a private profile by then, it is not made and fails
  (`private-profile`). A call whose effect hangs on what can change while it waits is made only while it would do what
  it did when it was kept, else it fails (`changed`): a press while its key reaches the same (the same screen and key,
  set up the same, and what the press and the rules it sets off reach; what the key shows, as the title of what plays,
  may change), a scene while its steps, what they reach and the requests they send are the same, a start or an end of a
  mode while the mode and the rules are the same and, for an end, the same mode is active, and an undo while it takes
  back the same step. A deletion of a history is made whole, part after part, and its `result` says what all the parts
  deleted. An approved call is made to its end even when the approving request is dropped.
- One that was answered or that expired is `not-pending`. The node keeps 64 confirmations at most, a token 8 pending at
  most and all tokens of one user 16 (`too-many-pending`), a body of 64 KiB at most (`too-large-to-keep`), and an
  answered one for an hour. Only one that is over gives way to a new one; one that waits or is being made does not,
  nor what a made or failed call came to before its token listed it: a table full of these takes no more calls.

The audit trail has each confirmation asked, approved, denied and expired, with the operation but without its
arguments. One that nobody answers is written as expired within seconds of its time being up, and its `decided` is the
end of its time; one that still waits as the node stops is written as expired then. Only a node that did not stop as it
should, as one whose power was cut, leaves a confirmation asked for without an end.

`token.list` gives the caller's own tokens, or every user's to one that may administer the node; `token.revoke` ends one
at once. A token ends when it expires, when it is revoked, and when its user is taken away; a new password or role
leaves it. When it expires is judged by the node's time: while the node's clock is not synchronised, by the last
synchronised time moved on by the time the node ran, so a clock set ahead ends no token, and an expired token is kept
until the clock is synchronised again. A node that never had a synchronised time makes no token (`time-never-trusted`),
as it could not tell when one ends. A node that was off for long and starts without a synchronised time goes on from the
time it kept, so it accepts the tokens that ended meanwhile until its clock is synchronised. A user has 32 tokens at
most. The audit trail has each token made and revoked, and the commands a token calls, refused ones too: one entry
`token-used` for each token and command, with the number of calls since the first, written an hour after the first call,
when the trail is read, and when the node stops.

A stream opened with a token is closed within a minute, also while nothing else happens on the node, once the token ends
or is revoked, once its user is taken away, and once its user's role or acting profile changes: the program opens it
again, and is sent what it may see now.

## Refusals

| Status | Reason | Why |
|---|---|---|
| 400 | `too-large` | The body is too long: 4 KiB at most for `session.*`, `setup.*`, `user.*`, `token.*`; else 2 MiB. |
| 401 | `not-signed-in` | The operation needs a signed-in caller. |
| 400 | `current-password-needed` | A user sets its own password without the one it has. |
| 401 | `sign-in-failed` | The name or the password is wrong; the answer does not say which. |
| 401 | `current-password-wrong` | A user sets its own password, and the one it gave as its current one is wrong. |
| 401 | `token-not-valid` | The token is none the node knows: never made, ended or revoked. |
| 403 | `not-local` | The sender is not on the local network. |
| 403 | `forwarded` | A proxy passed the request on. |
| 403 | `foreign-origin` | The `Host` is not the node's, or `Origin` is another site. |
| 403 | `anti-forgery` | A command or a stream of a session without the token or the node's origin. |
| 403 | `…-needed` | The caller's role does not grant what the operation needs, as `administration-needed`. |
| 202 | `confirmation-pending` | A token's command that a person confirms first: kept, not made; `reason` is its identifier. |
| 403 | `confirmation-needed` | A token's query of what a person confirms first, or one that cannot be kept. |
| 403 | `person-needed` | A token's call of what only a signed-in person makes, as answering a confirmation. |
| 400 | `no-such-confirmation` | No confirmation of this identifier that the caller may see. |
| 409 | `not-pending` | The confirmation was answered already, or expired. |
| 409 | `too-many-pending` | The token has 8 calls that wait for a person, its user's tokens 16, or the node 64 that do not give way. |
| 409 | `withheld` | A change, an undo, a revert or a restore that would change or take away a value the caller is shown as `private`, or the element of a list that holds one. |
| 400 | `too-large-to-keep` | A token's command that a person confirms first, with a body longer than 64 KiB. |
| 403 | `token-cannot-act` | The token may not act as the acting, the station's active or the asked-for profile, or the owner of the session a call of playback acts on. |
| 429 | `too-many-attempts` | Too many failed tries; `Retry-After` says how many seconds to wait. |

## Permissions

What each permission takes, by role.

| Permission | Administrator | Member | Guest |
|---|---|---|---|
| anyone, setup, signed-in | yes | yes | yes |
| control-playback, control-profile | yes | yes | no |
| edit-screens, edit-rules, override-restrictions | yes | yes | no |
| view-profile | yes | the profiles it is permitted | no |
| view-every-profile | yes | no | no |
| edit-configuration | yes | by section: screens, rules, and the profiles that are no one's private ones | no |
| edit-any | yes | yes | no |
| administer | yes | no | no |
| administer-or-self | yes | itself | itself |

`edit-configuration` is checked for each edit by the section it changes: screens, templates, series, collections, trees,
items, behaviours and cards need edit-screens; rules, rule templates, modes and scenes need edit-rules; profiles need
the permission to manage them; everything else needs administer. `config.overrides` shows a caller the overrides of the
sections it may edit in the same way, and none of a private profile it may not be told of. `config.get` shows the
configuration so, whole or one section, taking a profile the files make private as private before the node runs it:
where a value names such a profile elsewhere, the key reads `private`. What is that profile's alone, as a rule written
for it or a screen only it has, is listed under the key the household chose, with the profile's key read `private` in
it. Where such a profile's key is the key of an entry of a map by profile, as a screen's, a tile's, a collection's or an
item's behaviours for it (`behaviours.profiles.<profile>`, `items.<item>.profiles.<profile>`), the entry is listed under
`private`, or `private-2`, `private-3` and on where several are in one map, in the map's order and never a key the map
has already; `withheld` and the origins name it by that key. No edit made for a caller, by `config.change`,
`config.undo`, `config.revert` or `config.restore`, changes what is withheld from it so: one that would change or take
away a value shown as `private`, such an entry, or the element of a list that holds such a value, is refused as such
(`withheld`); the other elements of that list, and the other entries of that map, may be added, changed, moved and taken
away. A value such a step writes anew that names a profile the caller may not be told of, and an entry it adds under
such a profile's key, is refused as one that names no profile, word for word (`invalid-configuration`), so that what a
caller may write tells it nothing of which such profiles there are. While the documents cannot be read as written, such
a step for a caller from whom something may be withheld is refused (`unreadable-configuration`) without saying what they
say. A `private` written back where the caller was shown it keeps the key it stands for, an entry's key written back as
shown, in a map or in an edit's path, is the key it stands for, and an element written back as it was shown keeps what
it stands for wherever it now stands. Where a value is written, a document whose name names such a profile, as words of
its path within the folder of the household's documents (of its whole path for a document elsewhere, as a pack's, or
where the folder is not known), without the extension, its runs of letters and digits in any case, reads `[withheld]`;
the folders the household's documents lie in are not read so. A key the household chose that names someone, as a rule or
a screen called after them, is shown as written. It leaves out what can grant access (a header's text, a value in a
plugin's settings under a member named as a password, a token, a secret or a key, and what the log leaves out of an
address) and lists each such value in `withheld`, a list as a whole; its `revision` changes with every change of the
documents it is merged from, a person's edit of a file too. Asked for an assistant, with `jukelet-via: mcp`, it counts a
profile that no station offers as one the caller may not be told of, also where the caller may see every profile or is
shown no section of the profiles, and says so in `judged-for-assistant`. `config.undo` takes back the caller's own last
step, and is checked in the same way for every value that step changed. A token's steps are its own, as the audit trail
names it with its user: the token takes back none that its user made signed in or with another token, and its user
signed in none of the token's.

The commands that change one thing of the screens or the behaviours (`screen.create`, `screen.update`, `screen.remove`,
`tile.*`, `behaviour.set`, `behaviour.clear`) are made into the edits of `config.change` and checked, written and kept
as its are, one step each. Each takes `dry-run`, which answers the same without changing anything, and `session` and
`description` for the step. Each answers the key of what it changed, whether it was changed, the step, the edits, and
the lines of the household's documents it adds and takes away, without the lines around them, with the profiles the
change names. Where the change names a profile the caller may not be told of, in its edits or in what they replace or
take away, read where the configuration takes a profile's key and not from a label or another text, the patch is
withheld (`patch-withheld`) and the change is made all the same, as it is where it writes at, above or within behaviours
by profile that hold such a profile's entry, or where a line it makes or takes away is one such an entry is written on,
as a line in flow style that holds it beside what is changed, judged by where it writes and where the entry is written,
as the documents' reader finds them, and not by the patch's words; a document whose name names such a profile, as
`dad.yaml`, reads `[withheld]` in the patch's headers, as in `config.get`'s origins; asked for an assistant
(`jukelet-via: mcp`), every profile no station offers counts so, as in `config.get`, and the answer says
`judged-for-assistant`; the edits that name such a profile are left out and counted (`edits-withheld`). A profile a
command names that the caller may not be told of, in its arguments or where its edits write, is answered as one there is
not (`no-such-profile`). `screen.update` that changes the template and makes a screen without variants fixed is refused
(`template-and-layout`): the template is changed first. `screen.get` shows each tile under its key with the profiles it
names, as `config.get` shows the screen: a profile the caller may not be told of reads `private`, and a tile that names
one is the tile it is to every command. `tile.hide-for` and `tile.show-for` change the profile's list of screens, which
needs the permission to manage profiles; `tile.hide-for` for a profile without one is refused (`screens-list-needed`). A
`tile.remove` of a tile that a profile hides takes it out of the profile's list as part of its step, which needs no more
than the removal. A `screen.remove` takes the screen out of the profiles' and modes' lists of screens in its step, which
needs what `config.change`'s edits of those lists need, a refusal naming the list, and so does its `config.undo`; a
screen that is a profile's home, a mode's or a profile's only screen, opened by another screen's tile or pressed by a
rule is refused (`screen-in-use`), and a tile pressed by a rule, the household's or a mode's, is refused
(`tile-in-use`). A `cell` is a key of a fixed layout's variant, its grid written as `8x4`; on a screen laid out
automatically it is refused (`not-fixed`). With a token, `screen.remove` and `tile.remove` wait for a signed-in person
to confirm them (`confirmation-pending`), and so does a command that makes a key do `profile.switch`, `mode.start`,
`mode.stop` or `http.request`, or run a scene that does one (at any depth of the scenes it runs), or lets a gesture
reach such an action it did not (an unbound press does the tile's own action, and so does `tile.default`), or changes
what such a key is given (as `tile.bind`, `tile.add` or `tile.update` may), or that changes a profile's own section, as
a `tile.hide-for` or a behaviour at a profile's own place does, as `config.change`'s edit of it waits. A `dry-run` of
any of them waits for no one and is answered at once. Approved, such a call is made only while its edits, and what they
change as written, are what they were when it was kept; otherwise it fails as `changed`.

The commands of the profiles (`profile.create`, `profile.update`, `profile.remove`, `profile.attach-screen`,
`profile.detach-screen`, `profile.set-home`), of an item's own name, icon and visibility (`item.update`), of the static
collections (`collection.create`, `collection.add`, `collection.remove-item`, `collection.move-item`,
`collection.remove`) and of the rules made from a built-in template (`rule.add`, `rule.update`, `rule.remove`) are made
into the edits of `config.change` in the same way, take the same `dry-run`, `session` and `description`, and answer in
the same way. A profile the caller may not be told of is answered as one there is not, also where a rule's scope or a
command's edits name it. `profile.create` refuses a key any profile has, or a pack or the defaults keep, alike
(`key-taken`); without a key it makes one from the name. `profile.remove` takes the values the household keeps for the
profile on screens, tiles, items, modes and collections away in its step, checked as `config.change` checks them, and
refuses a profile that a station, a rule, a tile, a scene or the household's settings name (`profile-in-use`; one the
caller may not be told of reads "a profile"); the profile's history is kept. `profile.detach-screen` refuses the home
screen (`screen-in-use`) and a profile without a list of screens (`screens-list-needed`); `profile.set-home` refuses a
screen that is not among the profile's (`screen-not-attached`). A collection's positions count from 1
(`no-such-position`); a collection made by a rule is refused (`not-static`), and so is the removal of one a tile or
another value names (`collection-in-use`). `item.update` refuses an item the node does not know (`unknown-item`).
A rule's `template` is one of `daily-count-limit`, `daily-time-limit`, `quiet-hours`, `volume-ceiling-by-time`,
`schedule`, `return-to-default-profile` and `sleep-timer`, its `scope` `household` or `{ profile | station | output }`,
and `mode` makes it a mode's own; a rule written by hand or made from another template is refused
(`not-from-a-template`), and so is the removal of one whose counter another rule counts with (`rule-in-use`). With a
token, a change of a profile and of a rule waits for a signed-in person to confirm it, as `config.change`'s edits of
those sections do, and so do `collection.remove`; a change of an item or of a collection is made at once.

`view-profile` and `control-profile` are checked for the profile a call names once it is read. A profile the caller may
not view, or act as, is answered exactly as a key that is no profile, `no-such-profile`, so that a call does not tell
which keys are profiles the caller may not see. So is a private profile that the caller may neither view nor activate,
by every operation that names a profile; `station.switch-profile` answers it with `not-selectable`, as it answers a key
that is no profile. `rules.explain` without a profile explains the station's active one; if the caller may not view it,
it is refused with `history-needed`, which does not name it. A profile's favourites are read by whoever may mark them,
with `control-profile`: also the owner of a private profile, who may activate it. `history.delete` needs edit-rules,
and is checked in the same way for a profile the caller may act as: one whose history it may view, or a private profile
of its own.

| Operation | Permission |
|---|---|
| `account.notices` | administer |
| `account.sign-in.begin` | administer |
| `account.sign-in.complete` | administer |
| `account.sign-in.finish` | administer |
| `account.sign-out` | administer |
| `audit.log` | administer |
| `behaviour.clear` | edit-configuration |
| `behaviour.explain` | signed-in |
| `behaviour.set` | edit-configuration |
| `collection.add` | edit-configuration |
| `collection.create` | edit-configuration |
| `collection.move-item` | edit-configuration |
| `collection.remove` | edit-configuration |
| `collection.remove-item` | edit-configuration |
| `config.change` | edit-configuration |
| `config.get` | edit-any |
| `config.history` | administer |
| `config.history-delete` | administer |
| `config.overrides` | edit-any |
| `config.restore` | administer |
| `config.revert` | administer |
| `config.schema` | signed-in |
| `config.undo` | edit-configuration |
| `confirmation.approve` | signed-in |
| `confirmation.deny` | signed-in |
| `confirmation.list` | signed-in |
| `counters.reset` | edit-rules |
| `favourite.set` | control-profile |
| `history.delete` | edit-rules |
| `history.list` | view-profile |
| `history.status` | view-profile |
| `item.update` | edit-configuration |
| `node.clear-state-replaced` | administer |
| `node.compatibility` | signed-in |
| `node.devices` | administer |
| `node.overview` | signed-in |
| `playback.next` | control-playback |
| `playback.now-playing` | signed-in |
| `playback.pause` | control-playback |
| `playback.play` | control-playback |
| `playback.previous` | control-playback |
| `playback.resume` | control-playback |
| `playback.set-volume` | control-playback |
| `playback.stop` | control-playback |
| `plugin.restart` | administer |
| `profile.attach-screen` | edit-configuration |
| `profile.create` | edit-configuration |
| `profile.detach-screen` | edit-configuration |
| `profile.favourites` | control-profile |
| `profile.remove` | edit-configuration |
| `profile.set-home` | edit-configuration |
| `profile.update` | edit-configuration |
| `progress.finish` | edit-rules |
| `rule.add` | edit-configuration |
| `rule.remove` | edit-configuration |
| `rule.update` | edit-configuration |
| `rules.explain` | view-profile |
| `rules.log` | view-every-profile |
| `scene.run` | control-playback |
| `screen.create` | edit-configuration |
| `screen.get` | signed-in |
| `screen.list` | signed-in |
| `screen.remove` | edit-configuration |
| `screen.update` | edit-configuration |
| `screen.users` | signed-in |
| `series.entries` | view-profile |
| `series.refresh` | edit-screens |
| `series.restart` | edit-rules |
| `series.step-back` | edit-rules |
| `session.sign-in` | anyone |
| `session.sign-out` | anyone |
| `session.status` | anyone |
| `setup.finish` | setup |
| `setup.show-code` | setup |
| `setup.status` | setup |
| `source.search` | signed-in |
| `station.blocked` | view-every-profile |
| `station.mode` | signed-in |
| `station.profile` | signed-in |
| `station.start-mode` | override-restrictions |
| `station.stop-mode` | override-restrictions |
| `station.switch-profile` | control-playback |
| `statistics.blocked` | view-profile |
| `statistics.limits` | view-profile |
| `statistics.listening` | view-profile |
| `statistics.top` | view-profile |
| `statistics.unused` | view-profile |
| `surface.press` | control-playback |
| `surface.screen` | signed-in |
| `tile.add` | edit-configuration |
| `tile.bind` | edit-configuration |
| `tile.hide-for` | edit-configuration |
| `tile.move` | edit-configuration |
| `tile.remove` | edit-configuration |
| `tile.show-for` | edit-configuration |
| `tile.unbind` | edit-configuration |
| `tile.update` | edit-configuration |
| `token.list` | signed-in |
| `token.make` | signed-in |
| `token.revoke` | administer-or-self |
| `tree.list` | signed-in |
| `user.create` | administer |
| `user.list` | administer |
| `user.remove` | administer |
| `user.set-password` | administer-or-self |
| `user.set-role` | administer |
