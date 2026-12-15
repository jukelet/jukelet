<!-- Generated from the code: JUKELET_UPDATE_MCP_TOOLS=1 cargo test -p jukelet-host --lib page_of_the_tools -->

# MCP tools

What an AI assistant is offered, by the node at `/mcp` on the local network and by `jukelet mcp` on an assistant's
machine; [An AI assistant](../run/assistant.md) says how to connect one. Each tool is an operation of the node's API,
named as the operation with its dots as underscores, and takes the operation's fields. A tool that reads asks a
query of the node; one that changes something sends a command.

With a token, a tool is offered only where the token may call it: its column Scope names the scopes that let a token
call it, as far as the token's user may (`any` for every scope), for a user without private profiles of its
own, whom `control` also lets act as those. Where a tool names a profile, the node answers it only for one the
token may view or act as. The node's `/mcp` always needs a token; `jukelet mcp` without one is offered every tool below
but those a person confirms first and `confirmation_list`, as nothing of its own waits.

A tool that a person confirms first is not made when an assistant calls it: the answer says that it waits, with an
identifier, and a signed-in person approves or denies it in the WebUI within 15 minutes ([Confirm what an
assistant asks](../use/confirm.md)). `confirmation_list` with the identifier says what became of it. A tool marked
destructive changes what cannot be undone, and its annotation `destructiveHint` says so.

## Tools

| Tool | Kind | What it does | Fields | Scope | Marks |
|---|---|---|---|---|---|
| `account_notices` | reads | What the node has to say about the accounts of its sources, for a person to act on. | – | administration | – |
| `behaviour_clear` | changes | Take a behaviour's value away from one place of the cascade, named as `behaviour.set` names it, so that the value of the place below applies there again. | `behaviour`; optional: `description`, `dry-run`, `item`, `item-type`, `profile`, `screen`, `session`, `tile` | administration | – |
| `behaviour_explain` | reads | The value of a behaviour for a profile, an item and the screen and placement it is shown on, with every place of the cascade that sets one. | `behaviour`; optional: `item`, `item-type`, `placement`, `profile`, `screen`, `station` | any | – |
| `behaviour_set` | changes | Set a behaviour's value at one place of the cascade, as `core.next: shuffle` on a screen or `core.on-enter: play` for albums. | `behaviour`, `value`; optional: `description`, `dry-run`, `item`, `item-type`, `profile`, `screen`, `session`, `tile` | administration | – |
| `collection_add` | changes | Put an item into a static collection, at `position` (counted from 1) or at its end. | `collection`, `item`; optional: `description`, `dry-run`, `position`, `session` | administration | – |
| `collection_create` | changes | Make a new static collection, with its name and, as wished, its first items, each as `source.search` answers it, by its `source` and `path`, or by its identifier where the node knows the item. | `items`, `name`; optional: `collection`, `description`, `dry-run`, `session` | administration | – |
| `collection_move-item` | changes | Move the item at `from` to `to` in a static collection, both counted from 1; the others keep their order. | `collection`, `from`, `to`; optional: `description`, `dry-run`, `session` | administration | – |
| `collection_remove` | changes | Take a static collection out of the household. | `collection`; optional: `description`, `dry-run`, `session` | administration | a person confirms it first |
| `collection_remove-item` | changes | Take the item at `position` (counted from 1) out of a static collection. | `collection`, `position`; optional: `description`, `dry-run`, `session` | administration | – |
| `config_get` | reads | The configuration as the household's documents, the packs and the defaults say it now, merged, whole or one section, with where each value is written. | optional: `section` | administration | – |
| `config_schema` | reads | The JSON Schema of the configuration as this node reads it, whole or one section: what each section takes, with its options, patterns, ranges and defaults. | optional: `section` | any | – |
| `config_undo` | changes | Take back the caller's last step that is not taken back yet, of the editing session `session` if it names one. | optional: `session` | administration | – |
| `confirmation_list` | reads | The confirmations the caller may see, the oldest first. | optional: `id` | any | – |
| `counters_reset` | changes | Sets a profile's count of a counter to 0 for today, as a user who allows one more does. | `counter`, `profile` | administration | destructive; a person confirms it first |
| `favourite_set` | changes | Mark an item as a favourite of a profile, or take the mark away. | `favourite`, `item`, `profile` | read + control | – |
| `history_list` | reads | What a profile listened to, oldest first, a play to an entry. | `profile`; optional: `after`, `from`, `to` | read | – |
| `history_status` | reads | What the node keeps of a profile's history and statistics: whether it records them now, the household's switches and periods, the oldest household date of the plays it still keeps and of their totals, and the first dates the household keeps as of the present date, before which the node erases what it holds at its next trim. | `profile` | read | – |
| `item_update` | changes | The name and icon an item is shown with wherever a tile gives none, and whether it is hidden, for everyone or, with `profile`, for one profile (the behaviours `core.label`, `core.icon` and `core.hidden` of the item). | `item`; optional: `description`, `dry-run`, `hidden`, `icon`, `label`, `profile`, `session`, `unset` | administration | – |
| `node_compatibility` | reads | Which of the items the node knows of its sources each attached output plays. | – | any | – |
| `node_overview` | reads | The surfaces and outputs of the node, for a client that does not know their names yet. | – | any | – |
| `playback_next` | changes | The next entry of the list what plays on an output came from, as the station's key of next does: for the session's owner, from where `core.resume` says, past the entries the output does not play. | `output` | control | – |
| `playback_now-playing` | reads | What Jukelet is playing on an output. | `output` | any | – |
| `playback_pause` | changes | Pause what plays on an output, Jukelet's or what someone else plays there, as the key of play and pause of the station on the output does; a pause always works. | `output` | control | – |
| `playback_play` | changes | Play an item on an output as a key of the station that plays on it would: for the station's active profile, which `station.profile` names, into whose history and counts it goes, checked as that key's press is, by the profile's rules and limits, the sign-in of its account, and an account that streams elsewhere. | `item`, `output` | control | – |
| `playback_previous` | changes | The entry before in the list what plays on an output came from, as the station's key of previous does: once an item has played 5 seconds, or at the first entry, it plays again from its start. | `output` | control | – |
| `playback_resume` | changes | Go on with what is paused on an output, Jukelet's or someone else's, as the key of play and pause of the station on the output does, checked as that key's press is for the station's active profile: a rule that denies the item, or everything, now refuses it (`restriction`, `restricted`, naming the rule), and so do the sign-in and an account that streams elsewhere. | `output` | control | – |
| `playback_set-volume` | changes | Set an output's volume, in per cent from 0 to 100, as a key of the station that plays on it does with `volume.set`: a volume above the ceiling of the station's active profile, or of a rule that binds the station, is set to that ceiling. | `output`, `percent` | control | – |
| `playback_stop` | changes | Stop what Jukelet plays on an output. | `output` | control | – |
| `profile_attach-screen` | changes | A profile has a screen of the library, at the end of its list of screens. | `profile`, `screen`; optional: `description`, `dry-run`, `session` | administration | – |
| `profile_create` | changes | Make a new profile of the household, with its name and its home screen. | `home`, `name`; optional: `description`, `dry-run`, `history`, `icon`, `language`, `profile`, `return`, `screens`, `session`, `statistics`, `voice`, `volume-max` | administration | – |
| `profile_detach-screen` | changes | A profile no longer has a screen of the library, with the tiles it hid on it. | `profile`, `screen`; optional: `description`, `dry-run`, `session` | administration | – |
| `profile_favourites` | reads | The favourites of a profile, the one it marked last first. | `profile` | read + control | – |
| `profile_remove` | changes | Take a profile out of the household. | `profile`; optional: `description`, `dry-run`, `session` | administration | a person confirms it first |
| `profile_set-home` | changes | The screen a profile starts on. | `profile`, `screen`; optional: `description`, `dry-run`, `session` | administration | – |
| `profile_update` | changes | Change a profile's name, icon, language, voice, ceiling of the volume keys, whether its history and statistics are kept and when a station goes back from it to its default profile, or take them away with `unset`. | `profile`; optional: `description`, `dry-run`, `history`, `icon`, `language`, `name`, `return`, `session`, `statistics`, `unset`, `voice`, `volume-max` | administration | – |
| `rule_add` | changes | Make a rule from a built-in template, with whom it binds (`scope`) and the values of the template's parameters (`with`), as `{ limit: 3 }` for `daily-count-limit`. | `scope`, `template`; optional: `description`, `dry-run`, `mode`, `rule`, `session`, `with` | administration | a person confirms it first |
| `rule_remove` | changes | Take a rule made from a built-in template out of the household or out of a mode. | `rule`; optional: `description`, `dry-run`, `mode`, `session` | administration | a person confirms it first |
| `rule_update` | changes | Change whom a rule made from a built-in template binds, or the values of its parameters: each value of `with` is put in place of the rule's, the others stay, and `unset` takes values away so that the template's defaults apply. | `rule`; optional: `description`, `dry-run`, `mode`, `scope`, `session`, `unset`, `with` | administration | a person confirms it first |
| `rules_explain` | reads | What the household's rules say now on a station for a profile: every restriction that applies, the ceiling of the volume keys and the rule it comes from, and, for an item, whether a press on it would be refused and by which rule. | optional: `item`, `profile`, `station` | read | – |
| `rules_log` | reads | What the household's rules did, oldest first, as the node journals it with the time service's time and its confidence: the rules that fired, each action and what became of it, the schedules skipped, the chains of rules cut, the timers that ran out, and the presses a rule restricted. | optional: `after`, `rule`, `station` | read | – |
| `scene_run` | changes | Run a scene of the configuration, a pack's too, on a station, as a key of the station that runs it does: its steps are first checked as that key's would be, for the station's active profile, and if one would be refused, none runs and the call is refused with `step-refused`, saying which step and why. | `scene`, `station` | control | – |
| `screen_create` | changes | Make a new screen of the library, with its name and, as wished, a layout template and its layout. | `name`; optional: `description`, `dry-run`, `layout`, `screen`, `session`, `template` | administration | – |
| `screen_get` | reads | A screen of the library with its tiles in the screen's order, each with its key, which the commands `tile.*` name it by, its order, its label and what it stands for: what to read before adding, moving or changing a tile. | `screen` | any | – |
| `screen_list` | reads | The screens of the library, in the order of their keys, each with its name and how many tiles it has. | – | any | – |
| `screen_remove` | changes | Take a screen out of the library, with its tiles. | `screen`; optional: `description`, `dry-run`, `session` | administration | a person confirms it first |
| `screen_update` | changes | Change a screen's name, layout template or layout, or take the template or the layout away with `unset`. | `screen`; optional: `description`, `dry-run`, `layout`, `name`, `session`, `template`, `unset` | administration | – |
| `screen_users` | reads | The profiles that use a screen of the library: those that can be chosen on a station of the node and have the screen, attached to them or, without a list of screens, as every one of the library. | `screen` | any | – |
| `series_entries` | reads | A series' list, after the corrections of its configuration, and, for a profile, how far it got in each entry. | `series`; optional: `profile` | read | – |
| `source_search` | reads | What the catalogue of a source has for words a person typed, a page at a time, for a profile as it acts on a station. | `query`, `source`; optional: `cursor`, `limit`, `profile`, `station`, `types` | any | – |
| `station_blocked` | reads | The interactions a station blocked: wrong PINs, the locks they set and the presses refused while switching was locked, oldest first, as the node journals them with the time service's time and its confidence. | `station`; optional: `after` | read | – |
| `station_mode` | reads | The mode active on a station, if one is, and the modes of the configuration, which can be started there. | `station` | any | – |
| `station_profile` | reads | Which profile is active on a station, and which can be chosen there. | `station` | any | – |
| `station_start-mode` | changes | Make a mode the active one of a station, in place of the one active there, as a rule's `mode.start` does. | `mode`, `station`; optional: `for`, `until` | control | a person confirms it first |
| `station_stop-mode` | changes | End the mode active on a station, as a rule's `mode.stop` does. | `station` | control | a person confirms it first |
| `statistics_blocked` | reads | The presses a rule refused a profile in a period, by the rule and day by day, and how often wrong PINs locked a station's switching while it was active. | `from`, `profile`, `to` | read | – |
| `statistics_limits` | reads | How far a profile's counters of limits got on each household date of a period, with the limit a rule compared each with, for a chart of the use of limits. | `from`, `profile`, `to` | read | – |
| `statistics_listening` | reads | How long a profile listened on each household date of a period, and how many plays started on it, for a chart: the dates from `from` to `to`, both household dates as ISO 8601 writes them and both in the period, at most 366 of them; `from` after `to` is refused. | `from`, `profile`, `to` | read | – |
| `statistics_top` | reads | What a profile played most in a period: its items, the artists of those items and the series they are entries of, at most `limit` of each (10 without it, from 1 to 100), ranked by plays or by the time heard (`by`, plays without it). | `from`, `profile`, `to`; optional: `by`, `limit` | read | – |
| `statistics_unused` | reads | The placements of the configuration the node runs that no profile counted pressed in a period, so that a dashboard can offer to edit or remove them; `screen.users` says which profiles use a screen before a placement is removed from it. | `from`, `to`; optional: `profile` | read | – |
| `surface_press` | changes | A key of a surface was pressed, by someone who sees its screen elsewhere. | `key`, `surface`; optional: `gesture` | control | – |
| `surface_screen` | reads | What a surface shows now. | `surface` | any | – |
| `tile_add` | changes | Put a new tile on a screen of the library, standing for an item (as `source.search` found it), a collection, a series or its entries, another screen, a node of a source's tree, or a bare action. | `screen`; optional: `at`, `content`, `description`, `dry-run`, `icon`, `label`, `session`, `tile` | administration | – |
| `tile_bind` | changes | What a gesture on a tile does: one action, or a list of steps done in their order, in place of what the gesture did before. | `action`, `gesture`, `screen`, `tile`; optional: `description`, `dry-run`, `session` | administration | – |
| `tile_hide-for` | changes | A profile no longer sees a tile of a screen attached to it (`hidden-placements`). | `profile`, `screen`, `tile`; optional: `description`, `dry-run`, `session` | administration | – |
| `tile_move` | changes | Put a tile elsewhere on its screen: before or after another tile, at the end, in the alphabet's order, or on a key of a fixed layout's variant. | `at`, `screen`, `tile`; optional: `description`, `dry-run`, `session` | administration | – |
| `tile_remove` | changes | Take a tile off its screen, with where the variants of a fixed layout put it. | `screen`, `tile`; optional: `description`, `dry-run`, `session` | administration | a person confirms it first |
| `tile_show-for` | changes | A profile sees a tile again that `tile.hide-for` hid from it. | `profile`, `screen`, `tile`; optional: `description`, `dry-run`, `session` | administration | – |
| `tile_unbind` | changes | A gesture on a tile does again what it does without a binding: a press what the tile stands for, a long press what `core.gesture.long-press` says. | `gesture`, `screen`, `tile`; optional: `description`, `dry-run`, `session` | administration | – |
| `tile_update` | changes | Change a tile's label, icon or what it stands for, or take them away with `unset`. | `screen`, `tile`; optional: `content`, `description`, `dry-run`, `icon`, `label`, `session`, `unset` | administration | – |
| `tree_list` | reads | What a node of a tree holds, a page at a time, for a profile as it acts on a station: its child nodes first, then its entries, as the device's screen of the node lists them. | `tree`; optional: `cursor`, `limit`, `node`, `profile`, `station`, `via` | any | – |

## Resources

A query that needs no field is also a resource:

- `jukelet://queries/account.notices`
- `jukelet://queries/config.get`
- `jukelet://queries/config.schema`
- `jukelet://queries/confirmation.list`
- `jukelet://queries/node.compatibility`
- `jukelet://queries/node.overview`
- `jukelet://queries/rules.explain`
- `jukelet://queries/rules.log`
- `jukelet://queries/screen.list`

Without a token, a part of a query's answer is a resource too; with one, the node shows the configuration's
screens only, which a token may change without a person's confirmation:

- `jukelet://queries/config.get?section=profiles`

A query that takes fields is also a resource template, its fields after `?`:

- `jukelet://queries/behaviour.explain{?behaviour,item,item-type,placement,profile,screen,station}`
- `jukelet://queries/config.get{?section}`
- `jukelet://queries/config.schema{?section}`
- `jukelet://queries/confirmation.list{?id}`
- `jukelet://queries/history.list{?after,from,profile,to}`
- `jukelet://queries/history.status{?profile}`
- `jukelet://queries/playback.now-playing{?output}`
- `jukelet://queries/profile.favourites{?profile}`
- `jukelet://queries/rules.explain{?item,profile,station}`
- `jukelet://queries/rules.log{?after,rule,station}`
- `jukelet://queries/screen.get{?screen}`
- `jukelet://queries/screen.users{?screen}`
- `jukelet://queries/series.entries{?profile,series}`
- `jukelet://queries/source.search{?cursor,limit,profile,query,source,station,types}`
- `jukelet://queries/station.blocked{?after,station}`
- `jukelet://queries/station.mode{?station}`
- `jukelet://queries/station.profile{?station}`
- `jukelet://queries/statistics.blocked{?from,profile,to}`
- `jukelet://queries/statistics.limits{?from,profile,to}`
- `jukelet://queries/statistics.listening{?from,profile,to}`
- `jukelet://queries/statistics.top{?by,from,limit,profile,to}`
- `jukelet://queries/statistics.unused{?from,profile,to}`
- `jukelet://queries/surface.screen{?surface}`
- `jukelet://queries/tree.list{?cursor,limit,node,profile,station,tree,via}`

## Changes told

What an output plays can be watched: `jukelet mcp` takes `resources/subscribe` and `subscriptions/listen`, the
node's `/mcp` takes `subscriptions/listen` and answers it with an event stream. The resource watched is
`jukelet://queries/playback.now-playing?output=<output>`; when what a read of it shows changes, the assistant is
told `notifications/resources/updated` with that address alone, and reads it again. No other resource is watched,
and no change of a list is told.

## Not offered

An assistant that asks for one of these is told why, and the node is not asked.

| Tool | Why |
|---|---|
| `account_sign-in_begin` | A person signs an account in, with `jukelet accounts sign-in`. |
| `account_sign-in_complete` | A person signs an account in, on the WebUI's page of accounts. |
| `account_sign-in_finish` | A person signs an account in, with `jukelet accounts sign-in`. |
| `account_sign-out` | A person signs an account out, with `jukelet accounts sign-out`. |
| `audit_log` | The audit trail says who changed what on the node, for an administrator to read. |
| `config_change` | An assistant changes the configuration with the commands that each change one thing, as `tile_add` and `behaviour_set`, not by writing its documents. |
| `config_history` | Its steps hold values of the configuration as they are written, which can hold an address with a password. |
| `config_history-delete` | A deletion of the history of the configuration cannot be undone, and a person confirms it outside the conversation. |
| `config_overrides` | Its answer holds values of the configuration as they are written, which can hold an address with a password. |
| `config_restore` | Bringing the configuration back to an earlier step changes it, which waits for proposals with a preview and a confirmation outside the conversation. |
| `config_revert` | Taking a change of the configuration back changes it, which waits for proposals with a preview and a confirmation outside the conversation. |
| `confirmation_approve` | A person approves what waits for a confirmation, signed in to the WebUI, never an assistant. |
| `confirmation_deny` | A person denies what waits for a confirmation, signed in to the WebUI, never an assistant. |
| `history_delete` | A deletion of history cannot be undone, and a person confirms it outside the conversation. |
| `node_clear-state-replaced` | It deletes a file of the node's state, for whoever looks after the node to do from the WebUI. |
| `node_devices` | It makes the node search the network and the machine for devices, and what it answers serves a change of the configuration, which waits for proposals with a preview and a confirmation outside the conversation. |
| `plugin_restart` | Whoever looks after the node brings a plugin that failed back from the WebUI; no key on the device does it. |
| `progress_finish` | A profile's progress is edited by a person; no key on the device does it. |
| `series_refresh` | No key on the device does it; a series is listed again every hour. |
| `series_restart` | Starting a series again cannot be undone, and no key on the device does it. |
| `series_step-back` | A profile's progress is edited by a person; no key on the device does it. |
| `session_sign-in` | A person signs in to the node in its WebUI; an assistant on the node's machine needs no session. |
| `session_sign-out` | A person signs out of the node in its WebUI; an assistant on the node's machine has no session. |
| `session_status` | It says whom the node takes a browser for, which only the WebUI needs. |
| `setup_finish` | It makes the node's first administrator, which waits for a confirmation outside the conversation. |
| `setup_show-code` | A person sets the node up, at the device, with the code it shows. |
| `setup_status` | A person sets the node up, at the device, with the code it shows. |
| `station_switch-profile` | The command does not ask for the PIN a profile may have; pressing the profile's key with `surface_press` switches to a profile without a PIN, and opens the PIN screen on the device for one with a PIN, where a person enters it. |
| `token_list` | The tokens of the household's users are identity data, for their users to read. |
| `token_make` | Making a token waits for a confirmation outside the conversation. |
| `token_revoke` | A person revokes a token, signed in, so that an assistant does not take away its own. |
| `user_create` | Managing users waits for a confirmation outside the conversation. |
| `user_list` | The household's users are identity data, for an administrator to read. |
| `user_remove` | Managing users waits for a confirmation outside the conversation. |
| `user_set-password` | Managing users waits for a confirmation outside the conversation. |
| `user_set-role` | Managing users and their roles waits for a confirmation outside the conversation. |
