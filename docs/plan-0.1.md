# Jukelet – Plan of milestone 0.1

> Working plan, written 2026-11-30. The scope and the exit criteria are those of [`roadmap.md`](roadmap.md),
> section 0.1; this document only orders the work. It is kept current: a pull request that finishes a row marks
> it, and a pull request that changes the order says why.

Milestone 0.1 is done in **stages**. A stage is worked on in one session of a coding agent, which starts from this
document and from `AGENTS.md` and knows nothing else of earlier sessions. Whatever a later stage needs to know is
therefore written here or in the documents this one points to, not left in a conversation.

## 1. Decisions the plan waits for

Only the owner decides these. A stage that depends on an open decision stops at it and asks.

On 2026-12-01 the owner said of the choices of stage B that waited (D7 to D15): "decyzje realizuj zgodnie z
rekomendacją" (carry the decisions out as recommended); and, asked about the points that those rows put to the owner
without a recommendation, to leave them open. The State of each row says what that settles and what it leaves open; the
Recommendation is what was recommended before the decision.

| No. | Decision | Recommendation | Needed by | State |
|---|---|---|---|---|
| D1 | Media addresses on the local network before sign-in exists. The API listens on the node's own machine only, and a network speaker cannot fetch `/media/{name}`. | A second listener on the local network that serves `/media/{name}` only; names stay unguessable; the rest of the API stays on the node's own machine until ADR 0023 is built | C | decided by the owner on 2026-12-01: as recommended; built in C3 as `jukeletd run --media <address>:<port>`, which serves `GET /media/{name}` and nothing else, to senders on loopback, private and link-local addresses only, under names salted with a secret the node draws when it starts |
| D2 | Stream Deck: an own protocol crate, or the crate `elgato-streamdeck` | An own crate that is independent of the USB transport, as ADR 0002 plans | D | an own crate: decided 2026-11-30 by the merge of D-1 |
| D3 | HID access on Linux: the hidraw backend with a udev rule, or the libusb backend | A udev rule in the repository and hidraw; libusb as a build option | the node on a deck attached to Linux, which replacing the PoC in 0.4 needs; the hardware pipeline of 0.5 | decided by the owner on 2026-12-11: hidraw with the rule `packaging/linux/60-jukelet-streamdeck.rules` (row F3 of `plan-0.4.md`); libusb is not built |
| D4 | Sonos: the crate `sonos-api`, or an own UPnP client | An own thin client (discovery, control, eventing); to be recorded as a new ADR | C | decided by the owner on 2026-12-01: as recommended; the ADR is written with C7 as ADR 0029, accepted by the owner on 2026-12-01 |
| D5 | The node's own audio output: a library in the process, or a separate player program | A pure-Rust library in the process; the crates are proposed, with their licences, in a new ADR | C | decided by the owner on 2026-12-01: as recommended; the ADR that names the crates is written with C6 as ADR 0030, accepted by the owner on 2026-12-01 |
| D6 | Where the self-hosted runner runs and which Raspberry Pi 4 measures the budgets | The owner offered a Linux machine for the runner on 2026-11-30; the Raspberry Pi 4 is not named yet | 0.5 (moved out of 0.1 with the hardware pipeline on 2026-12-01) | partly open |
| D7 | What a surface shows when it comes back (S-26: "its current screen") | The core remembers where a surface that left was, by the name its plugin reports, and shows it there again; at most eight such surfaces are remembered (section 6) | B1 | decided by the owner on 2026-12-01: as recommended, which is as built in B1 |
| D8 | Navigation shared by a station's surfaces (ADR 0011's default, F-CS-3) is not built in B1; every surface navigates on its own | Build the shared mode, with the station's `navigation: shared \| per-surface`, together with stations and profiles once ADR 0013 is decided; the roadmap puts stations and profiles in milestone 0.2. Until then every surface keeps per-surface navigation, which ADR 0011 permits and M0 already had for paging (section 6) | 0.2 | decided by the owner on 2026-12-01: as recommended: the shared navigation of a station is built together with stations and profiles once ADR 0013 is decided (it is still proposed; the roadmap puts stations and profiles in 0.2); until then every surface keeps per-surface navigation, which the owner accepts for 0.1 |
| D9 | What a fixed layout's variant does with what it does not position, how it pages, and how a position is written: the schema draft says only that "other placements flow", and ADR 0011 that nothing is lost | Placements a variant does not position flow around it in the screen's order and on to further pages; the paging keys take the last two keys the variant leaves free, on every page; a variant that leaves no room for them is refused; a position is `[row, column]` counted from 1, and a variant is named `<columns>x<rows>`; after the review of B2, an automatic layout keeps its variants checked and unused, so that `mode: automatic` alone in a higher layer switches a screen back. Also open: a change that removes a placement a variant in another layer positions is refused (built, recommended) or the variant's entry is passed over (section 6) | B2 | decided by the owner on 2026-12-01: as recommended, which is as built in B2, including the refusal of a change that removes a placement a variant in another layer positions |
| D10 | How a layout template is written and how its slots meet fixed layouts and small grids: ADR 0011 names anchors by example and says that templates are inherited and that a screen may drop a slot or opt out, and leaves the grammar, the way of writing, the place of the paging keys and the precedence open | Anchors are corners or `row <n>, column <n>` counted from 1, negative from the end, with `row 1, last` as ADR 0011 writes it, and `dial <n>` refused until a surface has dials; the household's template is `household.layout-template`, a screen's is `template`, `template: false` opts out and `slots: { <slot>: false }` drops a slot; slots may hold `nav.back`, `nav.home`, and `nav.previous-page` and `nav.next-page`, which place the paging keys when the content overflows; a variant's position at a slot's key is refused, and so are two slots that hold one key of a variant's grid (added after the review of B3); of two slots on one key of a small grid, one that holds something has it before a paging slot (changed after the review of B3); a template whose slots leave a grid no room for paging keys and a placement, when the content overflows that grid, is left off it as a whole, so that adding a placement can take "back" and "home" off a very small grid (kept after the review of B3; recommended for 0.1, to be decided again when slots beyond navigation come, section 6); a slot a screen drops must be one that some template has (section 6) | B3 | decided by the owner on 2026-12-01: as recommended, which is as built in B3; the slots giving way as a whole on a small grid is recommended for 0.1 only, and how slots give way is to be decided again when slots beyond navigation come |
| D11 | How an icon from a picture file is written, read and shown: F-TILE-1 names local images, the schema draft writes `icon: { file: tiles/bookworm.png }`, and ADR 0022 says one image service resolves every image reference; nothing says what a path is relative to, what a picture that cannot be had shows, or when a changed file is seen | The path is relative to the folder of the configuration (also when the managed layer writes it) and cannot leave it, also not through a link; `emoji` and `file` are fields of one icon, the emoji standing in while the picture cannot be had and a muted framed-picture glyph without one; PNG and JPEG by their first bytes, at most 8 MiB, 4096 pixels a side and 16 megapixels; a picture that cannot be had is no error, and the node's log and `jukelet config check` say why, once; the host's image service reads the files on a thread of its own, decodes them there with the renderer's decoder (ADR 0022), and looks at those in use again every five seconds, reading a file again when its size or time changed and every file once a minute; on Unix a picture is opened folder by folder without following links, so a folder swapped for a link cannot lead out of the folder; on Windows, never built or tested by the project, a folder swapped between the check and the opening still can (section 6). Questions of reading for the owner: ADR 0022 says images are "cached at tile size"; rendered tiles are cached at tile size, and decoded pictures are kept at the largest icon square of the largest tile a host draws (307 pixels for keys of 512), not per tile size; the plugin contract does not bound the size of a key, so that bound is the renderer's `LARGEST_TILE`, and a surface with larger keys is not drawn (section 6). "Unavailable" also marks an item whose source could not be reached when it was asked, which F-TILE-3 could call "offline"; recommended to keep one badge until the connectivity service of 0.3 can tell the two apart. A tile that shows only a picture has no name for assistive technology, which ADR 0022 asks for; recommended: the placement's label, which a household can write, until tiles carry a name. A badge goes only in a top corner: `Corner` has `TopLeft` and `TopRight`, because a tile with a badge has its label at the bottom, where a badge would cover it; this narrows "badges (kind and corner)" of ADR 0022 for the plugins that will set badges; the alternative is four corners with the label made narrower beside a bottom badge (section 6) | B4 | decided by the owner on 2026-12-01: as recommended where the row recommends, which is as built in B4: the reading of a picture file, one "unavailable" badge also for an item whose source could not be reached, and the placement's label as the name of a tile that shows only a picture. Built as the row describes and left open by the owner on 2026-12-01, the row making no recommendation on it: whether keeping decoded pictures once at the largest icon square (307 pixels) fits ADR 0022's "cached at tile size"; `LARGEST_TILE` as the bound on the size of a key; and badges in the top corners only, which narrows ADR 0022's "badges (kind and corner)" |
| D12 | The icon sources of F-TILE-1 that B4 does not build | Remote images after C3b, through the outbound HTTP client the stream proxy brings, with the size and type limits and the refusal of loopback of threat model 4.11; provider artwork with C1, C4 and C5; SVG either with `resvg` 0.50.0 on the host as ADR 0022 says (about twenty more linked crates, among them an XML reader) or as PNG made beforehand as the roadmap's lightening of 1.0 proposes, which the owner chooses; the built-in set is the bundled Noto Emoji for 0.1, and a set of named icons waits for themes or packs (section 6) | C3, C4, C5 | decided by the owner on 2026-12-01: as recommended for the order of the remaining sources: remote images after C3, provider artwork with C1, C4 and C5, the bundled Noto Emoji as the built-in set for 0.1, named icons with themes or packs. Still open: SVG with `resvg` on the host or as PNG made beforehand, which the row leaves to the owner without recommending one |
| D13 | How the now-playing widget is written, what it shows and what a press on it does: F-ACT-6 names the widget, ADR 0011 gives it a slot, B3 left `SlotContent` an enum for it, and the schema draft has no way of writing a widget | `widget: now-playing` in a slot in the place of its action, or on a placement in the place of its item, screen or action; a slot has exactly one of `action` and `widget`, so turning a slot of a file into the widget takes two values in one change, as turning a placement's item into a screen does; it shows what the station's output plays of Jukelet's as the placement whose press started it shows it now (icon, and label or else the item's title), while that placement still plays the item and otherwise with the item's title alone and no icon, with its live state, the busy indicator and the mark of a timeout included, and nothing (a dark key, or a placement's own label and icon) while nothing plays; a press on it does nothing; the other widgets of F-ACT-6 are refused (section 6). Wording for the owner to settle: the words a key gives assistive technology, among them the widget's "now playing, Fireman Sam, playing", "Cisza, now playing, nothing" while a placement shows its own look, and "now playing, Wielki pożar, did not play" after a start that failed, which reads oddly; B5's words are English and are not translated (ADR 0024) | B5 | decided by the owner on 2026-12-01: as recommended, which is as built in B5, except the words a key gives assistive technology, which the row puts to the owner (among them "now playing, Wielki pożar, did not play", which reads oddly) and which are left open by the owner on 2026-12-01, the row making no recommendation on it; B5's words stand until then |
| D14 | How a surface says how much of its keys' edge it does not show: on the owner's XL the frame of the playing tile was hard to see at the left edge of a key (section 4), and ADR 0022 puts what differs between surfaces in the render profile without saying where a value comes from | A setting of the station, `hidden-edge`, in per cent of a key's side (0 to 20, 0 without it), which the renderer draws every tile inside; no plugin reports one, because nobody has measured a device. To settle it the owner sets `hidden-edge: 2`, `3` and `4` on the XL's station while `jukeletd run` runs (applied within a second, without a restart), presses an item, and looks at the frame on all four sides of the playing key and of the busy key (section 4). If one value makes all four sides equal, the window covers the edge and that value is the XL's, which the Stream Deck plugin should then report per model; if the left side becomes visible only when the right side shows a gap, the device is off-centre, a symmetric edge is the wrong model, and a second device should be compared. Questions of reading for the owner: ADR 0022 says that the renderer turns "a description plus a **render profile** (pixel size, rotation, colour format, font set) into pixels" and that "Render profiles differ per variant, not per host"; B5 reads the hidden edge as a property of a surface beside its pixel size and rotation, which already differ between surfaces of one variant, and "per variant, not per host" as about machines ("Within a profile the output is bit-identical on every operating system and CPU"), so not as a departure. The setting is the station's, not the device's, so it applies to every surface of the station, and the browser's copy of a surface shows the band too, because "The WebUI shows the same rendered image, fetched by hash" (tested). Recommended to keep it so for 0.1, since one look on the device and in the browser is what F-TILE-4 asks; the alternative is that the surface plugin reports the edge per model and the browser's copy is drawn without it, which needs a field of the plugin contract and a second image per key. The reviewer's reading, for the owner to accept explicitly or not: the property itself, an edge the device hides, reads as a property of ADR 0022's render profile; taking its value from the station, so that it applies to every surface of the station and to the browser's copy, is a choice of source the ADR does not make, and the owner is asked to accept it or to prefer a value per model that the plugin reports. And ADR 0022 says "Reference images exist per profile": a setting from 0 to 20 per cent gives 21 profiles for each size of key, and reference images exist for 0, 4 and 8 per cent only (section 6) | B5 | the station setting as the source of `hidden-edge` decided by the owner on 2026-12-01: as recommended, by the owner's general "decyzje realizuj zgodnie z rekomendacją" above and not by a separate acceptance of this point (the reviewer of B5 had asked for it to be accepted explicitly). The trial on the owner's Stream Deck XL (2022, product 0x008F, macOS, keys of 96 pixels), on 2026-12-01: with `hidden-edge: 0`, "lewa ramka na obu kafelkach jest przycięta, prawdopodobnie obudowa jest źle spasowana, warto to wiedzieć, to może kiedyś zrobimy ofsetowanie kafelków?" (the left frame is clipped on both tiles, probably the housing is badly fitted, worth knowing, maybe one day we do an offset of the tiles?); with `hidden-edge: 2`, then `3`, "przesuń jeszcze jeden pixel w prawo i w dół" (move one more pixel to the right and down); asked whether a true shift should be built to try, "wyrenderuj" (render it); with **`hidden-edge: 2` and `shift: { right: 1, down: 1 }`**, a release build and the simulated output, looking at the frame of the playing tile on the top left key and of the now-playing widget on the bottom right key, "jest ok" (it is fine). The shift, `shift: { right, down }` on the station, was built at the owner's request and stays; asked on 2026-12-01 how it should stay given ADR 0022, the owner chose that it applies on the device only and the browser's copy stays centred, so it is not in the render profile and no reading of ADR 0022 is claimed for it (where it is applied is D16). What the trial does not show: it is one device and two keys, judged by eye; the recommendation's "a second device should be compared" stays undone, because the owner has none, so the values are this device's and belong in its station's configuration, not in the Stream Deck plugin as a value per model; nothing was tried on a deck of 15 keys. The alternative of a hidden edge per side, which keeps the tile whole but makes its drawing area not square, is recorded and not chosen. Still open, left open by the owner on 2026-12-01, the row making no recommendation on it: whether more stored reference images are wanted for the hidden edge, the only one of the two in the profile, of which 0, 4 and 8 per cent are stored of 21 values per size of key (section 6) |
| D15 | What the busy indicator covers and how long it waits: the requirements carry over "a starting indicator (hourglass) until sound is actually audible, with a timeout", flow 1 drops a second press on a starting tile and ends a start without "audible" before the timeout with a feedback tile, the budgets want "a timeout per output", and none says how long, what "ends" means for the output, or what the tile shows afterwards | A press on a placement that plays is busy from the press (its first frame is the press feedback) until the output reports that it plays or pauses the item, and once it has, a later report that it transitions (a stream that buffers, a speaker between the tracks of its queue) leaves the tile as it was, starts no timer and never makes the core stop the output (changed after the review of B5, which found a stream stopped after 15 s of buffering; the alternative the owner may prefer, a timer for buffering too, departs from proposed ADR 0014, which has no way back from playing to starting); a second press on the item meanwhile is dropped, a press on another item replaces it, and a stop asked for ends the start at once without a mark; after 15 s (`STARTING_TIMEOUT`, one value for every output) the core gives the request up: the event `StartTimedOut`, `Stop` to the output so that nothing sounds later unseen, the node's log, nothing playing in the API (also if the output starts late, which is told to stop again, at most three times, and logged; a stop through the API reaches it while the output stays attached), and the item's tiles and the widget marked as "did not play" until the next press or request; a start that the output reports stopped before it was ever audible, and that nobody asked to stop, did not play either and is marked the same, with the event `StartFailed` and the plugin's reason in the log where the host has it; the hourglass is drawn in the top left corner as a badge is, not animated (section 6). Where B5 follows flow 1 and differs from ADR 0014, which is proposed, the owner's agreement is asked for: (1) ADR 0014 says "further play presses for the same output are dropped (PoC behaviour)" while starting; B5 drops only a second press on the item that starts, as flow 1 says ("A second press on a tile whose play command is still starting is dropped"), and lets another item replace it; changing it is one condition in `Playback::play` and a test. (2) ADR 0014 leaves Starting only for Playing ("output reports audible") or Ended ("timeout or error"); B5 also ends a start when the output reports paused, which counts as audible, and when a person asks for a stop; holding a paused start to the timeout is a few lines in `transport_changed` and would then stop a paused output after 15 s. (3) After an item was audible, B5 never makes it busy again nor gives it up (ADR 0014 has no way back to Starting); a timer for buffering after audible is the alternative the owner may prefer, and departs from ADR 0014. Since the review of B5 this third point matches ADR 0014; its cost is that a stream which falls silent and never recovers is shown as playing until stage C can tell. (4) ADR 0014 starts with "[*] --> Starting: play command accepted", while B5 is busy from the press, as flow 1 shows the "starting" overlay before "C->>O: play(plan)", so that the first frame is the press feedback. Further: a failed start and a refused press look the same on the device (the reference images `live-failed` and `live-refused` are byte for byte the same), and only their words differ ("did not play", "cannot be played"); the alternative is a look of its own for a failed start | B5 | decided by the owner on 2026-12-01: as recommended, which is as built in B5, including the owner's agreement to the four places where B5 follows flow 1 and differs from ADR 0014; ADR 0014 stays proposed and is not edited by the decision, and whoever next edits it should bring it in line with these four points or ask the owner again. Still open, left open by the owner on 2026-12-01, the row making no recommendation on it: whether a start that failed gets a look of its own, instead of the look of a refused press |
| D16 | Where a station's shift is applied, now that the owner decided on 2026-12-01 that it applies on the device only and the browser's copy of a surface stays centred (D14) | The host applies the station's `shift: { right, down }` when it hands a key's image to a surface plugin, with the pure pixel operation `jukelet_render::Image::shifted`, outside rendering: the render profile, the render cache, the hashes and what the API reports and serves are those of the centred tile. The setting stays the station's, as written since B5, so a live change through `Node::apply` and an override of one value from the managed layer keep working; the strip that opens is the theme's background, the colour the renderer fills a tile and its hidden edge with. A key is sent an image again when its rendered image or the shift changes, so a change of the shift sends every key of the station's surfaces again (section 6). The alternative is a setting of the Stream Deck plugin applied when it encodes a key, which is closer to a property of that one device; but a plugin that holds its device exclusively refuses a change of its own settings while the node runs (section 5), and the list of a station's surfaces cannot be overridden value by value from the managed layer (ADR 0005) | B5 | built on the recommendation of the session that managed the rework of 2026-12-01; decided by the owner on 2026-12-03: as recommended, which is as built ("akceptuję D16") |
| D17 | TLS for the stream proxy (C3b) and the radio source (C4): the node had no HTTPS client | ureq 3 with rustls and the ring provider, the system's certificates read with rustls-native-certs; to be recorded in a new ADR | C | decided by the owner on 2026-12-01: as recommended; recorded in ADR 0031, accepted by the owner on 2026-12-01, and built in C3b without ureq's bundled roots (`webpki-roots`, CDLA-Permissive-2.0), so that only the system's store is trusted |
| D18 | How a start that did not play is shown: on the owner's deck on 2026-12-01 its full red frame, of the same shape as the blue frame of what plays, was taken for a tile that is chosen, and stayed until the next press | The red frame and a sign of warning (⚠) in its top left corner, where the hourglass of a start is, both gone after 5 s (`FAILED_SHOWN`) or with the next press | C | decided by the owner on 2026-12-01: as recommended; a refused press keeps its mark until the next press, as before; this settles what D15 left open, whether a start that did not play has a look of its own: the reference images `live-failed` and `live-refused` differ since |
| D19 | What the key of play and pause does when nothing plays or is paused, as after a stop or a start that did not play: on the owner's deck its refusal looked like the choice moving to the key | It plays again the item last asked for on the station's output, as the PoC's key did by resuming the speaker; while an item still starts, a press is refused | C | decided by the owner on 2026-12-01: as recommended, then, asked again after the review of the change, with no time limit and also after an item came to its end, the risk that a press takes the speaker from someone who plays something else on it being accepted (the core cannot tell that from an end); and, the same day, that it is set per key, as households expect different things: `with: { replay: always }` (the default), `after-stop` (only what did not play or Jukelet stopped) or `never` |
| D20 | How the node learns that a source's items changed (F-SRC-2's "watching for changes", row C5): it asks a source for the items of its screens only when it starts and when the configuration changes, so a tile keeps a title that was retagged, and a file that was removed or added shows as playable or unavailable until a restart | The node asks its sources again for the items of its screens every 60 s, without a change of the contract, as it already does every 30 s for the items a source could not reach (C4); a change is seen within a minute, for every source. The draft's `source.changes-since` and `source-changed`, with the source watching its folders (`notify`), wait for 1.0, when a source needs changes at once; they would change only when the node asks. A command of the API to ask at once was named as a possible addition, not built | C | decided by the owner on 2026-12-01: as recommended |
| D21 | HLS streams (row C3b): Sonos plays HLS over plain HTTP only, the node's own output plays none (Symphonia reads no MPEG-TS), and the stream proxy passes bytes on, so an HLS station cannot be played; on 2026-12-01 23 of radio-browser's 1011 working Polish stations were HLS, among them the most voted entry of "PR TRÓJKA" and "Polskie Radio Dzieciom", both of which also have an entry of plain HTTP MP3 | Not in 0.1: such an item keeps being resolved as not playable, with the reason on its tile, and a household writes a station's plain HTTP address into its configuration. Before 0.3, whose browsing of the directory shows such entries, the proxy may rewrite HLS playlists for Sonos (its segments passed on under `/media/`); joining segments into one stream, for the node's own output too, needs an MPEG-TS demultiplexer | C | decided by the owner on 2026-12-01: as recommended |
| D22 | How a paging key is drawn, now that the key of play and pause (C9) shows ▶️: the paging keys showed ◀ and ▶, the same sign, so the key that turns the page looked like the one that plays | The paging keys show the arrows ⬅ and ➡ of the bundled Noto Emoji, which no action of playback uses; ⏯ for play and pause was not taken, as it does not say what a press does | C | decided by the owner on 2026-12-01: as recommended |

ADR 0014 (playback sessions) is still proposed and Sonos touches it (foreign sessions, groups). Stage C builds only
what does not need it and names the places where it will.

## 2. Stages

A row is one pull request unless the work shows it must be split. "Hardware" says whether the work needs a real
device; such runs need the owner's permission (`AGENTS.md`).

### A. Configuration (S-25)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| A1 | Errors in what a configuration says carry the file and the line (S-25, F-CFG-2) | no | yes |
| A2 | The layers `defaults`, `files`, `managed` and their merge rules (ADR 0005) | no | yes: read and merged at the start; section 5 |
| A3 | A change is applied as a whole without a restart, or rejected as a whole | no | yes: `Node::apply`; nothing calls it in the program until A4; section 5 |
| A4 | Watching the configuration files | no | yes: `jukeletd run` applies an edited file within about a second; S-25's first two points pass with the built program; section 5 |
| A5 | The CLI: `jukelet config check`, `config diff`, diagnostics | no | yes: the program `jukelet` with `config check`, `config show`, `config diff` and `status`; section 5 |
| A6 | Overrides written to the managed layer through the API; S-25 as a whole | no | yes: `config.change` and `config.overrides`, `jukeletd run --state`; S-25 passes with the built program, the panel's part of it as far as section 5 says |

### B. Screens and tiles (ADR 0011)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| B1 | Several screens and navigation with history | no | yes: placements that open screens, `nav.back`, `nav.home`; a returning surface as D7 recommends; section 6 |
| B2 | Fixed layouts with a variant per geometry | no | yes: `layout: fixed` with a variant per grid, the automatic layout on other grids; S-18 as far as section 6 says; D9 |
| B3 | Layout templates with fixed slots on anchors | no | yes: templates for the household and each screen with slots for "back", "home" and paging on anchors, household → screen; S-18 as far as section 6 says; D10 |
| B4 | Icons from the remaining sources (F-TILE-1) and badges | no | yes: icons from PNG and JPEG files in the folder of the configuration, read off the node's thread and read again when they change; the badge of an unavailable item; every key in `surface.screen` also when its tile cannot be rendered; the other sources wait (D11, D12); the findings of its review fixed, and its questions of reading put to the owner in D11, of which the owner left three open on 2026-12-01; section 6 |
| B5 | The live now-playing widget and the busy indicator with its timeout | no | yes: the now-playing widget in template slots and as a placement (D13); the busy indicator from a press until the output plays, given up after 15 s with feedback, and a second press dropped (D15); a station's hidden edge for the frame on the XL (D14; the owner's trial of 2026-12-01 is in section 4); a surface is sent only keys whose image changed, and since the station's shift (D16) every key of the station's surfaces again, empty ones included, when the shift changes; section 6 |

### C. Sound

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| C1 | Plugin contract 0.2: volume, position, metadata, containers and codecs | no | yes: contract 0.2 (`plugin-api.md`, section 14, with the words for containers and codecs); resolution matches a form's container and codec against what an output plays, and says so when that is why an item cannot be played; the host takes up the volume with C2 and position and metadata with C4 and C6, and until then passes them over; a device that changes what it declares is still not seen until it leaves and comes back, which the review found before C1 and which C7, with the first output whose declaration can change, takes up (done in C7) |
| C2 | Volume as in the PoC: presses summed, one call, a ceiling | no | yes: `action: volume.step` with `with: { by }` on placements and in template slots, `volume: { max }` of the station's default profile, where the schema draft writes it; the core knows each output's volume as the output reports it (asked when it attaches), asks for the volume and the step in one call, sums the presses while the call is not answered (given up after 3 s or when the output does not take it; only the volume asked for is its answer), and holds the ceiling: up at or above it, or down at 0, changes nothing and marks the key as refused (S-15's first two points); the "max" badge of F-RULE-5 and the volume in the API are not built; tried on the owner's speaker through the XL's node on 2026-12-01 (section 7) |
| C3 | The listener for media on the local network (D1) | no | yes: split from the stream proxy on 2026-12-01, because the proxy needs an HTTPS client, a set of cryptographic dependencies of its own to choose, while the listener alone lets a network speaker play local files; a file played on the owner's Sonos speaker from the listener (section 7) |
| C3b | The stream proxy (ADR 0015): HTTPS and HLS streams served again as plain HTTP | no | partly: HTTPS streams, for outputs that fetch plain HTTP only, under `/media/{name}` as the file server's files, passing on `Range`, `Icy-MetaData`, the status and the headers a player needs, eight streams at once, never to this machine (ADR 0031, D17; tested with a server of HTTPS on this machine and an authority of the tests, and by hand against a radio station over HTTPS and two invalid certificates on 2026-12-01). Not built: HLS, which needs its playlists read and its segments joined, and which the owner left out of 0.1 (D21) |
| C4 | The radio source: a directory of stations and ICY metadata (F-SRC-3) | no | yes: `plugins/radio`, stations of the configuration (`stations: [{ key, name, url }]`, the items `station/<key>`, in that order) and radio-browser's directory (`directory`, read with the node's HTTPS client through `jukelet_host::http::fetch`: countries by number of stations, a country's stations the most voted first, a station by its identifier, `radio-browser/<uuid>`), each a live stream in the encoding the directory last found, HLS with container `hls`; the titles a station sends (ICY) are read by the outputs (C6, C8). The trial of 2026-12-01 is in section 7. Not built: telling radio-browser of a play (`/json/url/<uuid>`, which its documentation asks for), which needs a call at play time that the source contract does not have; a choice among radio-browser's servers beyond `all.api.radio-browser.info`, whose name the system resolves to each of them |
| C5 | Local files: tags, embedded artwork, change watching (F-SRC-2) | no | yes: title, artist, length and an embedded PNG or JPEG picture read from the tags with Symphonia's format readers (no new crate), and read again when a file's time or size changes; the PoC's stories have no title tags, so they keep their file names. The node asks its sources again for every item of its screens every 60 s (D20), eight items at each tick of 20 ms (184 local files took 25 to 35 ms on a MacBook on 2026-12-01): a tile shows a retagged title, a removed file is marked unavailable and an added one plays, within a minute and without a restart; only an item its source says it does not have is gone, others keep what they were last described as, a media folder that is not there is out of reach, while a mount point without its drive is an empty folder whose files are marked unavailable until the drive is back, which is true, as they cannot play; only what changed is logged; a press on play and pause waits for its answer while only items change, and the mark of a refused press goes when an item changed. A source that hangs, as a hard-mounted network share can, still holds the node's loop, as at the start. Not built: a source that says itself that its items changed (`source.changes-since`, 1.0), and a command of the API to ask at once |
| C6 | The node's own audio output (F-OUT-4, D5) | yes | yes: `plugins/local-output` with ADR 0030 (accepted on 2026-12-01): rodio, cpal and Symphonia in the node's process, one device `speaker`, local files and plain HTTP streams with their ICY titles, volume, position and the end of an item; heard by the owner on 2026-12-01 through `jukeletd run` on the MacBook's own output (section 8) |
| C7 | Sonos: discovery and transport (D4) | yes | yes: `plugins/sonos` with ADR 0029 (accepted on 2026-12-01): speakers found by SSDP and by `hosts`, named by their rooms, one device for a room with several speakers (stereo pairs, home theatre satellites; bridges are no devices), commands to the coordinator of a group, a live stream played as radio with the item's title, transport and position asked once a second; the output suite passed on the owner's SYMFONISK Bookshelf on 2026-12-01 (section 7); volume, events and changes of the groups as they happen are C8. Order of the stage changed on 2026-12-01: C7 and C8 come before C2 to C6, while the owner's speaker was at hand |
| C8 | Sonos: events, volume, groups read-only | yes | yes: UPnP eventing of transport, volume and groups with a listener of the plugin, volume told, set and reported (asked every 30 s besides), what a radio station says it plays and a track's fields as metadata, a change of the groups searched at once; the output suite with volume passed on the owner's speaker on 2026-12-01 (section 7); the host takes up volume and metadata with C2 and C4 |
| C9 | Play and pause (F-ACT-3): `pause` and `resume` in the output contract, in the Sonos plugin and the node's own output, and an action for placements and template slots whose tile shows which of the two a press does; added by the owner on 2026-12-01, because the PoC has the key and 0.4 replaces the PoC; a press on the now-playing widget still does nothing (D13) | yes | yes: contract 0.3 with `output.pause` and `output.resume` (`plugin-api.md`, section 14), in the simulated output, the Sonos plugin (`Pause`, and `Play` to go on) and the node's own output (the sound device holds what it was handed); `action: playback.play-pause` on placements and in template slots, whose key shows ⏸ while a press would pause and ▶️ otherwise, and is marked as refused when an item still starts; with nothing to pause or go on with it plays again the item last asked for, as its `with: { replay }` says (D19). Tried on 2026-12-01 on the reference speaker and on the MacBook's own output (sections 7 and 8). Not built: a press on the now-playing widget (D13); whether a device can pause at all is not declared, as every output so far can |

### D. Stream Deck (S-26)

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| D-1 | The protocol crate for the 15-key and 32-key models, tested on recorded reports (D2) | to verify | yes: `plugins/streamdeck-protocol`, tried on an XL (2022) |
| D-2 | The protocol of the Mini, which is a different, older one | to verify | not in 0.1: the owner took the Mini out of the milestone on 2026-11-30, because the project has no device to try it on |
| D-3 | The surface plugin on hidapi: keys and images | yes | yes: `plugins/streamdeck` and `jukeletd run`, tried on an XL (2022) on macOS |
| D-4 | Hot-plug and reconnection (F-CS-4); S-26 on the simulator and on the device | yes | yes: on the simulator, and on an XL on macOS within the 3 s of S-26 (section 4) |
| D-5 | Brightness and night dimming (F-CS-6, basic) | yes | yes: a station's `brightness` and `dim`, seen by the owner on an XL (2022) on macOS; dimming at set hours is 0.3 (the owner's choice, 2026-11-30) |

### E. Boundaries

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| E1 | The boundary test: no core code names Sonos or the local output (exit criterion) | no | yes: `no_core_code_names_an_output` in `tools/boundary-check`: the outputs are the first-party plugins whose description begins `Jukelet output plugin:` (today `local-output` and `sonos`, which the test requires); no text file of a crate of the core, the host, the command line, the SDK, its simulators or the firmware names one as a word of its own, as written, with underscores or spaces, or joined as in `LocalOutput`, tests and comments included; a link or a file that is neither UTF-8 nor a picture, font or certificate fails the check; `jukeletd`, which links the plugins, may name them. A name that spans two lines and the WebUI are not checked |
| E2 | The contract suites run against every new plugin | no | yes: `every_plugin_runs_the_suite_of_its_kind` in `tools/boundary-check`: a plugin names its kind in its crate's description (`Jukelet output plugin:`; the simulators are one of each), and a test of its own marked `#[test]`, and neither `#[ignore]` (also through `cfg_attr`) nor `#[should_panic]`, calls `<kind>::check` outside a comment; a plugin that names no kind fails. Today the radio and local-files sources, the Sonos and local outputs, the Stream Deck and the three simulators pass. The output suite checks the requirement found by the review of B5 (section 6): a report names a play number only for the request the device was handed, so a device that someone else plays on reports its request `stopped`, once, and nothing of what the other plays; stated in contract 0.3 (`plugin-api.md`, section 14) without a change of the interface. The harness of the node's own output cannot be taken over and says so; the Sonos plugin's test network takes a speaker over as the Sonos app does, and the real-speaker suite does with `JUKELET_SONOS_HOST` and `JUKELET_SONOS_OTHER_STREAM`, which passed on the reference speaker (section 7). In contract 0.3 a takeover is reported as `stopped` and so looks like the end of the item or a stop; F-RULE-1, S-14 and the `Suspended` state of the proposed ADR 0014 need to tell them apart, so the contract that builds them adds a report of a takeover (`plugin-api.md`, section 14) |

### F. The exit criterion on the devices

On 2026-12-01 the owner moved the hardware pipeline out of 0.1, to milestone 0.5, so that replacing the PoC in 0.4
comes first: the self-hosted runner, the nightly workflow that plays from a key press and unplugs the deck, and the
nightly measurement of press feedback and the warm screen transition on a Raspberry Pi 4 (the former rows F1 and
F2, and decision D6). What stays in 0.1 is the exit criterion shown once by hand.

| No. | Pull request | Hardware | Done |
|---|---|---|---|
| F1 | A file and a radio station played on the reference speaker from a key press on the deck, and the node surviving the deck unplugged, in one run of `jukeletd run` by hand, recorded in section 7; with the owner's permission | yes | yes: on 2026-12-03 on the owner's XL (2022) on macOS and the reference speaker, with `main` at `2b3a92e`; a local file and Radio 357 heard by the owner, the deck unplugged and plugged in again while the radio played, its tiles back within about 1.5 s, and a press after that played the file again (section 7) |

Stages A and B depend on no open decision. C6 to C8 and D depend on the decisions named in their rows.

## 3. The self-hosted runner

Built in milestone 0.5 since the owner's decision of 2026-12-01 (section 2, F); kept here until that milestone has a
plan of its own. The repository is to become public, and a self-hosted runner executes what a workflow says. The
runner therefore:

- runs as a user of its own, without administrator rights and outside the `docker` group;
- is used by one workflow, started by a schedule or by hand from `main`, never by a pull request;
- relies on the repository setting that requires approval for workflows of outside contributors.

## 4. What is known about the Stream Deck protocol

Read from Elgato's HID documentation (<https://docs.elgato.com/streamdeck/hid/>) on 2026-11-30. What follows on
the 32-key family was tried the same day on a Stream Deck XL (2022, product 0x008F, firmware 2.01.002) attached
to a Mac; nothing was tried on a 15-key device or on a Mini.

- Vendor 0x0FD9. The 15-key family: products 0x006D, 0x0080, 0x00A5 and the module 0x00B9; keys of 72 × 72
  pixels. The 32-key family: 0x006C, 0x008F and the module 0x00BA; keys of 96 × 96 pixels. Both take JPEG rotated
  by 180°.
- Both families share one protocol. A key's image goes in output reports of 1024 bytes: 0x02, 0x07, the key, 1 on
  the last chunk, the length of the chunk and the number of the chunk (16 bits each, little-endian), then the data
  from byte 8. Keys arrive in an input report of at most 512 bytes: 0x01, 0x00, the number of keys (16 bits), then
  one byte per key from byte 4. Feature reports have 32 bytes: brightness 0x03 0x08 and a value from 0 to 100, the
  logo 0x03 0x02, a key filled with a colour 0x03 0x06, the serial number in report 0x06 from byte 2.
- The documentation does not say whether keys count from 0, in which order they are numbered, or whether an image
  is also mirrored. On the XL keys count from 0 along the rows from the top left, in images and in input reports
  alike, and an image turned by 180° without mirroring reads correctly. The documentation recommends reading
  every 50 ms and names no keep-alive.
- On the XL an input report is 512 bytes long whatever it says, and the serial number in report 0x06 has 14
  characters. JPEG with full colour resolution (4:4:4) is accepted. A screen of 32 rendered tiles took 96 reports
  and 64 to 76 ms to render, encode and send from a release build on an Apple-silicon Mac (three runs). This
  was measured with a scratch program on hidapi 2.6.7 that was not kept; D-3 repeats it with the plugin.
- A program of the vendor that runs on the same machine holds the device and repaints it; it must be closed
  while Jukelet uses the deck.
- With the plugin (D-3), on macOS: a press of a real key started an item and the tile showed it; pulling the
  cable was noticed at the next read, the surface left the node and playback went on.
- On the owner's XL the frame around the playing tile, which the renderer draws 4 % of the side wide at the very
  edge, was hard to see on the left side of the key and clear on the other three. Either the key's window covers
  the outermost pixels or this one device is off-centre; no second device was compared. If it is the window, the
  renderer needs a margin per surface (ADR 0022 leaves surface properties to the profile); row B5 is where the
  now-playing display is next worked on.
- Since B5 a station may say `hidden-edge: <per cent>`, and every tile of its surfaces is drawn that much in from each
  edge of the key, frame, badges and busy indicator included; without it nothing changes on any surface. B5 gave no
  value for the XL, because nothing was measured, and tried nothing on a device. What the owner was to try, and what
  each outcome means, is decision D14 of section 1; the trial is the next point.
- On 2026-12-01 the owner tried it on the XL (2022, product 0x008F, macOS, keys of 96 × 96 pixels), looking at the frame
  of the playing tile on a key at the left of the deck (top left) and on a key at the right of it (the now-playing
  widget, bottom right). With `hidden-edge: 0`: "lewa ramka na obu kafelkach jest przycięta, prawdopodobnie obudowa jest
  źle spasowana, warto to wiedzieć, to może kiedyś zrobimy ofsetowanie kafelków?" (the left frame is clipped on both
  tiles, probably the housing is badly fitted, worth knowing, maybe one day we do an offset of the tiles?). Clipped on
  the left at both sides of the deck, the image is shifted against the key windows rather than covered by them on all
  sides. With `hidden-edge: 2`, then `3`: "przesuń jeszcze jeden pixel w prawo i w dół" (move one more pixel to the
  right and down). The owner reported no gap on the right; that a symmetric edge large enough to uncover the left side
  leaves a gap on the right is expected from the geometry, not seen. Asked whether a true shift should be built to try:
  "wyrenderuj" (render it). A station may therefore say `shift: { right, down }`, which moves what its devices are sent
  for every key by whole device pixels after the hidden edge. The same day, with a release build of it and the simulated
  output, with `hidden-edge: 2` and `shift: { right: 1, down: 1 }`: "jest ok" (it is fine). That is one device and two
  keys, judged by eye; no second deck exists to compare and nothing was tried on a deck of 15 keys, so these values are
  this device's, written in its station's configuration, and the Stream Deck plugin reports no edge or shift per model
  (section 1, D14). During the trial the shift was part of the render profile; since the owner's decision of the same
  day it moves only what the device is sent (D16), and the device is sent the same pixels for the same values (section
  6).
- The plugin reads keys when the program's loop calls it, every 20 ms, on the node's thread, and sends images on
  that thread too. Four times a second it also lists the system's HID devices there (D-4), to open decks that were
  plugged in. Listing Elgato's devices took 1.3 to 5.1 ms on an Apple M3 Pro (release build, 100 calls; listing
  all 36 HID devices of that machine took 3.4 to 8.1 ms); it was not measured on Linux or on a Raspberry Pi.
- A device that cannot be opened, or that is lost while the system still lists it, is tried again after 2, 4, 8,
  16 seconds and then every 30, and at once after it was pulled and plugged in.
- S-26 on the device (D-4, macOS, three times): pulling the cable took the surface off the node within 60 ms of
  the system losing the USB device. After plugging in, the node listed the surface, with its screen drawn, 0.90,
  0.25 and 0.91 s after the system listed the USB device. The owner saw the tiles about 3 s after pushing the
  cable in: the deck needs about 2 s before the system sees it. That was with a look once a second. The owner
  decided on 2026-11-30 that the time of S-26 counts from the cable going in and that 2 to 3 s is what is asked;
  the scenario now says 3 s, and the plugin looks four times a second, which takes up to 0.75 s off. The listing
  above then runs four times a second on the node's thread; it is unmeasured on a Raspberry Pi.
- S-26 on the device with a look four times a second (macOS, the same day, four times): the node listed the
  surface, with its screen drawn, 0.16, 0.29, 0.10 and 0.32 s after the system listed the USB device, and dropped
  it within 1 ms of the system losing it. The owner timed about 1.5 s from the cable going in to the tiles.
- Until B1 a surface that came back started on the first page of its screen, because the core kept nothing about
  a surface that left. Since B1 it comes back to the screen, page and history it left with (section 6, D7).
- Brightness and dimming (D-5). The owner chose on 2026-11-30: for 0.1 a surface dims after a time without a
  press and the first press only wakes it; dimming at set hours waits for the rules and the time of day in 0.3.
  A station says `brightness` and `dim: { after-inactivity, to }`; the core decides and tells the surface through
  `set-brightness` of the plugin contract, so every kind of surface behaves alike. The core has no clock: the
  program tells it how much time went by (`Input::TimePassed`), and a surface counts from its last press. The
  Stream Deck plugin's own `brightness` setting, which existed for a day, is gone.
- On the owner's XL (macOS, 2026-11-30) with 70 per cent and dimming to 5 after ten seconds: the deck dimmed with
  its tiles showing, the first press only brightened it, the second started the item, and it dimmed again while
  the item played. That was before the review's changes; after them only the tests ran.
- A press through the API wakes a dimmed surface and acts, because its client sees the screen; a surface that
  refuses a brightness, or has none, is not dimmed and never spends a press on waking.
- Not built of F-CS-6: a screen saver (the keys keep their tiles, only darker), and dimming at set hours.
- On Linux the plugin uses hidapi's backend written in Rust (`linux-native-basic-udev`), so that building needs
  no system library. It was built there by CI only and has not been run on Linux. Decision D3 (the right to open
  `hidraw`) is still open and is needed before it can be.
- The Mini (0x0063, 0x0090 and others) uses an older protocol: BMP of 80 × 80 pixels rotated by 90°, a header of
  16 bytes without a length, an input report of 65 bytes, and feature reports of its own. Its documentation
  leaves more open than that of the other two.

## 5. What is known about the configuration layers

Built in A2 on 2026-11-30; `config-schema.md`, section 10, says what a document may say and how it is read.

- The merge is the core's (`jukelet_core::config::layers::merge`): documents as data in, the effective document
  and the origin of every value out. It knows no YAML and no files, so the Embedded variant can use it.
- The host's `jukelet_host::config::Layers` holds the documents as text and makes a `Config` of them, or
  diagnostics. It is built once, at the start, by `jukeletd run <file or folder> [--managed <file>]`.
- `Layers` cannot replace or drop one document. A4 does not need that: it reads the layers from disk again
  (`Layers::read`) when a file changes, which costs one read of a few small files.
- A3 (2026-11-30): `Node::apply(&config, &plugins)` applies a changed `Config` to a running node, or returns the
  reasons and leaves the node as it was; `Node::config` is what runs. A configuration that does not validate
  never becomes a `Config`, so it never reaches the node. The steps and what they keep are in the documentation
  of `apply`; in short: plugin instances that the configuration says the same of are kept with their devices and
  what plays on them, new and changed ones are created before anything is touched, and then the core is given
  the new setup as `Input::SetupChanged` and redraws only the surfaces whose tiles differ.
- A4 (2026-11-30): `jukelet_host::config::watch::Watcher` reads the documents it knows again every half second
  on a thread of its own, and when two looks in a row read the same text and it differs from what was last
  handed on, it validates and hands on a `Config` or the diagnostics. It watches by reading, without a service of
  the operating system: no new dependency, the same behaviour on every platform and on mounted folders, and no
  trust in file times. Which documents there are it finds by walking the folder at every twentieth look, and at
  once when a known document cannot be read. On an Apple M3 Pro a look at one known document took 10 µs and a
  walk of a folder with 20,000 other files in 200 folders 12 ms (release build, 50 runs, a scratch test that was
  not kept). Neither was measured on a Raspberry Pi with an SD card; the idle budget there is 2 % of one core.
- The watcher's thread is not waited for when the program ends, so a file system that stopped answering cannot
  hold the program. A fault of the program during a look is reported as a problem and the watching goes on; if
  the thread ends all the same, that is said once.
- A change that validates and that the node refuses is logged with the plugin instance and the reason, without
  file and line: `Node::apply` returns text, and validation does not know which plugins the program has. The same
  text is not tried again; the log line says so.
- `jukeletd run` takes what the watcher hands on in its ticker, on the node's thread, and calls `Node::apply`
  there; the ticker now owns the plugins. The node's thread reads no file and validates nothing. What became of
  a change is written to the program's log (standard error): applied, or not applied with the file, line and
  reason. `Linked` knows its simulated outputs and Stream Decks without owning them, so an instance the node
  drops is gone and "a Stream Deck can be a surface only once" counts the decks that exist.
- A change of the managed file on disk is watched and applied like a change of the others.
- The Stream Deck plugin was not run with a changed configuration on a device: removing `streamdeck` from a
  station and adding it again while the node runs is untried.
- A request through the API (A6) reaches the node through the server's `Ask`, and the server has no plugins: the
  function that starts the node returns `(Node, Tick)`. A6 has to hand the server the plugins, or route its
  changes through the ticker as A4 does.
- The budget "configuration apply (one placement)" is measured by the benchmark for `Node::apply` alone
  (`performance-budgets.md`, section 3). What comes before it is not in the budget's span ("change set
  received") and is not measured: noticing the change, which takes one to two looks of the watcher (0.5 to 1 s),
  and reading, merging and validating, which run on the watcher's thread.
- `apply` does not ask a source again for an item it already described, so that a source which does not answer
  just now takes no working tile away. The other side of that: a title or a form that changed at the source is
  not noticed until the item leaves and joins the configuration, or the source's settings change, or the node
  restarts. Change watching for sources is row C5.
- Found by the review of A3, left then and fixed in row B4 (2026-11-30): when a tile could not be rendered,
  `Node::show` left its key out of what the API says the surface shows, so the keys after it shifted and a client
  that presses by position pressed the wrong key; the deck kept the old image on that key. Now every key is in
  `surface.screen` at its place, with the label and the words of its tile, and the deck is sent an empty key with
  the frame of the tile's live state (`Node::draw`); the log (standard error of `jukeletd`) says once which tile
  could not be rendered and why, because the outcome is kept like a drawn tile. No tile the configuration can
  describe is refused by the renderer, so the test (`a_tile_that_cannot_be_rendered_keeps_its_key_in_what_the_api_says`
  in `crates/jukelet-host/src/node/tests.rs`) puts a renderer that refuses one label in its place; with the old
  code it fails. A surface whose keys are not square is still not drawn at all, and is not in `surface.screen`.
- A5 (2026-11-30): the program `jukelet` (`crates/jukelet`, the CLI of ADR 0003) reads a configuration from disk
  with the host's `Layers`, as `jukeletd run` does, and needs no running node for it. `config check` says whether
  a node would apply it, with every problem's file and line; `config show` prints the effective configuration as
  JSON, which is YAML too, or with `--origins` one line per value with the layer, document and line that says
  it; `config diff` lists what the managed file overrides, value by value, with where the override and the
  overridden value are written, and marks overrides that change or remove nothing. `status` asks a running node
  over its API for its surfaces and outputs and what they do; that is all of "diagnostics" so far.
- The host gives the CLI `Layers::effective` (the merge and `origin` of a path) and `Layers::overrides`; the
  listing itself is the core's (`layers::overrides`). A6 can use both to tell the panel where an entity is
  defined and that it is overridden.
- What `config diff` does not do, of what ADR 0005 says of it: print the overrides as a patch for the author to
  fold into their files, and drop them. Dropping is a change to the managed layer, which nothing writes before
  A6. `check` does not ask the plugins: a plugin the program does not have, or settings a plugin refuses, show
  only when a node applies the configuration.
- `config show` and `config diff` print the merge and the overrides also when the configuration is not valid, and
  then say what is wrong with it and end with 1. A managed file that is named and not there is said on standard
  error and is no error. `config show --effective`, as ADR 0005 writes it, is the same as `config show`.
- A path is keys joined with dots, in diagnostics, origins and overrides alike. Keys of entities have no dots, but
  keys inside a plugin's free-form `settings` may, and two such values then share a path and a position. The
  review of A5 found it; it stays, because the path is the configuration's convention from the core to the CLI.
  The API of A6 should carry a path as a list of keys.
- An argument that is not Unicode, which a path on Unix may be, is refused by `jukelet` and `jukeletd` with a
  message; such a path cannot be named.
- `status` speaks plain HTTP to an address of this machine with a client of its own, a dozen lines; the generated
  client of ADR 0007 does not exist. Its test answers like a node from canned text; with a real node it was
  tried by hand against `jukeletd demo`.
- Not built of flow 7: the change is not recorded (the audit trail of ADR 0005, with the origin "file"), and no
  event tells the clients of the API that the configuration changed; they see the redrawn surfaces. A changed
  instance is created while the old one exists, so a plugin that holds a device exclusively refuses a change of
  its own settings; no plugin has such settings yet.
- The effective document is not kept after `Layers::config`: `config show --effective` and `config diff` (A5)
  need it, with the layer of each value, which `Merged::origin` already answers.
- A folder below the configuration folder that the program is not allowed to read is passed over (the owner's
  choice, 2026-11-30, after the review of A2 asked). Only a refused permission is passed over; a folder that
  fails otherwise, as on a disk or a mount in trouble, is still an error. The layers carry the folders that were
  passed over (`Layers::passed_over`): `jukeletd run` says them at its start, and `jukelet config check`, `show`
  and `diff` on standard error. If no document is left, that is the error, and it names those folders.
- A running node does not lose documents that way: when a folder that could be read at the node's last
  configuration no longer can, the watcher hands on a problem and no configuration, also after edits to other
  documents, until the folder can be read again or the node is restarted. `jukeletd run` was not tried with such
  a folder; the watcher's part is tested with scripted looks and the commands with the built `jukelet`.
- A6 (2026-11-30): the API changes the configuration. `config.change` takes edits, each a path as a list of keys
  with a value to set or the word to drop it; `config.overrides` lists what the managed layer overrides, with
  where the overridden value is defined. `jukelet_host::config::managed::Managed` makes the change: it edits the
  managed document, validates the layers with it as a whole, has the node apply the result, and then writes the
  document under another name and renames it into place. If the document cannot be written, the node is given
  back what it ran. The node reaches all this through `node::Configuration`, which the program gives it, because
  the files and the plugins are the program's; `jukeletd` tells the watcher what it wrote, so that its own write
  is not taken for an edit.
- Where the node keeps what it writes is ADR 0028, which the owner accepted on 2026-11-30: `jukeletd run --state
  <folder>`, with `managed.yaml` inside, and no default folder. Without `--state` or `--managed` the node
  refuses changes (`no-managed-layer`), and `node.overview` says so in `keeps-changes`.
- S-25 as a whole, with the built program (`crates/jukeletd/tests/watch.rs`): a broken edit of a file is rejected
  and reported with file, line and reason; the fix applies without a restart; a change through the API is an
  override in the managed layer, the maker's file is byte for byte as it was, the node says that the value is
  defined in that file, the override is what `jukelet config diff` lists, and it holds after a restart and after
  the maker's next edit.
- What of S-25 is the panel's: the page lists the overrides under "Changed here", says of each in which file its
  value is defined and that the file is not changed, and can take an override back. The page cannot *make* a
  change: it has no editor of screens, so "a change from the panel" is a command to the API until the panel of
  roadmap 0.4 exists. A rejected edit of a file shows in the program's log and in `jukelet config check`, not in
  the page.
- Not built of ADR 0005's changes: a change set with an identifier, author, description and inverse; proposing a
  change without applying it; the audit trail; undo. They need the state database (ADR 0006, ADR 0028). The API
  has no sign-in yet (ADR 0023), so whoever reaches the node's own machine can change its configuration, as they
  can press its keys.
- The owner said on 2026-11-30, about that last point, that there should be sign-in. ADR 0023 is still proposed
  and the roadmap has users, sessions and tokens in a later milestone; nothing of it is built or planned in 0.1.
  Until it is, the API stays on the node's own machine, which is all that guards `config.change`. Whether sign-in
  moves into 0.1, or `config.change` waits for it, is the owner's to say before stage C opens a listener on the
  local network (decision D1).
- The order of a change, after the review of A6: the document is written beside its place and made durable
  before the node is asked, so a state folder that cannot be written is found while nothing has changed; the node
  applies; the file is renamed into place. Only a failed rename, which no test provokes, makes the node go back.
- The watcher and a change through the API: the watcher is told what the program wrote, drops what it found
  before it knew, and walks the folder again at its next look. Each outcome carries the number of such tellings
  the watcher's thread knew of, and `Watcher::next` passes over the older ones.
- A managed file that would be a document of the layer `files` is refused from its path, also before it exists:
  `--state home.d/state` does not start.
- `jukeletd` answers `config.overrides` from what it listed last while the node's configuration is the same, so
  that the node's thread reads no file for every redraw of a page. An override that a person writes into the
  managed file by hand and that changes nothing is therefore listed only after the next change.
- Left by the review of A6: the page reads the list of overrides again when its surface is redrawn, so a change
  that redraws nothing (a brightness, another screen) shows in a second tab only later. It needs an event of the
  stream that says the configuration changed, which goes with the panel.
- A change through the API reads the files from disk at that moment. If the maker is in the middle of an edit
  that does not validate, the change is refused with the file's problem.
- The owner decided on 2026-11-30: a removal marker with other keys beside it replaces the map; a value is typed
  by how it is written, so `label: 123` needs quotes; and the `files` layer looks into the folders inside its
  folder. A4 therefore watches a tree, not one folder.

## 6. What is known about screens and tiles

Built in B1 on 2026-11-30. `config-schema.md`, section 10, says what a document may write; the core's
documentation of `Input`, `Event` and `navigation` says the same as this section in more detail.

- A configuration has several screens. A placement stands for at most one thing: an `item`, a `screen` that a
  press opens, or a bare `action`, of which `nav.back` and `nav.home` are read. Validation refuses a placement
  that opens a screen that is not there and one that names two of the three, with file and line; another action
  is refused as an unknown value. In the model a placement has a `Target` (`jukelet_domain::screen`): an item, a
  screen, or an `Action`. B3 can put the same `Action` into the slots of a template.
- The core is set up with all screens and the key of the home screen (`Setup::screens`, `Setup::home`), the home of the
  station's default profile. Every surface has its own navigation, the per-surface mode of ADR 0011 (D8)
  (`crates/jukelet-core/src/navigation.rs`): the screen and page it shows and a history of screens with their pages.
  Opening a screen adds the screen and page that were shown to the history; turning a page adds nothing; "back" returns
  to the newest entry, at its page or the last page the screen now has; "home" goes to the first page of the home screen
  and forgets the history. The history holds 32 screens (`jukelet_core::HISTORY`); one more forgets the oldest.
- A key that would lead nowhere is dark, as a paging key without a page is: "back" without a history, "home" on
  the first page of the home screen without a history. A press on it does nothing. "Back" and "home" show ↩ and
  🏠 unless the placement gives an icon; a placement without a label is named after the screen it opens, as one
  with an item is named after the item.
- Moving to another screen is the event `ScreenShown` (surface, screen, page); `PageTurned` stays for paging within
  a screen. The effect `ShowTiles` names the screen, and the API's `surface.screen` says the screen's key and
  name (`screen`, `name`), so `jukelet status` prints them. The WebUI has them in its types and shows neither
  yet. A surface is sent tiles again when its screen changes, also when the tiles look the same.
- The name is the one property of a screen that the API shows beside its tiles and pages, and the core does not
  send tiles for it: a change that only renames the screen a surface shows would leave the old name in
  `surface.screen` and on the stream. After a change the node therefore gives the screens that surfaces show their
  new names and tells the clients of the stream, without sending the deck any image (`Node::rename_screens`;
  found by the review of B1).
- A surface that leaves and comes back (S-26) is shown the screen, page and history it left with. This is choice D7 of
  section 1, made on the recommendation given to the session that built B1, where the documents leave it open, and
  decided by the owner on 2026-12-01 as recommended. How it works: `Input::SurfaceAttached` carries a `name`, which the
  host makes of the surface's plugin instance and the device identifier the plugin reports (see below). When a surface
  detaches, the core keeps where it was under that name; a surface that attaches under the name, with whatever handle,
  gets it back, once. At most eight surfaces that left are remembered (`jukelet_core::REMEMBERED`); the one that left
  longest ago is forgotten first. A surface that attaches again without having left, with another grid, keeps its place
  too. The page is kept as a number and is the nearest page the grid has, so a deck that comes back with another grid
  may show other entries of the same screen.
- Alternatives that were weighed for D7: (1) start every returning surface at home, as before B1, which is simpler
  and contradicts S-26's "its current screen" as soon as there are several screens; (2) the host keeping a surface's
  handle the same across unplugging: the core would need no name, but the host would hold a second list that has to
  be bounded too. Navigation shared by a station would make a returning surface of that station show the station's
  screen without anything remembered about the device, but that is a question of its own, D8.
- D8: ADR 0011 gives navigation to the station, or to a single surface when the station is configured for independent
  navigation (F-CS-3, `navigation: shared | per-surface` in the schema draft). B1 builds only the per-surface mode, for
  every surface: a mode the ADR permits and what M0 already did for paging, but not the ADR's default. Stations with
  profiles are ADR 0013, which is proposed, and the roadmap puts them in 0.2; the shared mode is recommended to be built
  with them. With it, D7 matters only for surfaces of `per-surface` stations. The owner decided on 2026-12-01 as
  recommended (section 1, D8): the shared mode is built together with stations and profiles once ADR 0013, which is
  still proposed, is decided, in the milestone the roadmap names for them, and until then every surface navigates on its
  own, which the owner accepts for 0.1. The review of B1 asked for it to be stated apart from D7.
- The name is the place of the surface's plugin instance in the station and the device identifier:
  `streamdeck/0/<serial>`, `virtual-surface/1/deck`. The place is the plugin and how many instances of it come before it
  in the station's `surfaces`. B1 first used the device identifier alone; the review found that every virtual surface
  reports `deck`, so two of them in one station overwrote each other's remembered place, also when a change replaced
  both at once (found by the review of B1, fixed with a test in `crates/jukelet-host/tests/screens.rs`). An instance
  that a change replaces in its place gives its devices the same names and they keep their places. An instance that is
  kept keeps the place it was created with, also when an instance before it is removed; a new instance may then get the
  same place, and its devices share what is remembered with the kept one's if their identifiers are the same. An
  instance that moves to another place loses what its devices had.
- The API still names a surface by the device identifier alone (`node.overview`, `surface.screen`,
  `surface.press`), so two instances whose devices have the same identifier are one name there, and the API reaches
  the first. That is older than B1 and is left: it needs a decision on how the API names surfaces, which goes with
  the station's `match` of the schema draft.
- A configuration that changes under a running node (`Input::SetupChanged`): a screen that is gone leaves every
  history, also of surfaces that left; a surface whose screen is gone goes to the newest screen of its history
  that is left, or else to the first page of the (new) home screen, which is a `ScreenShown`; a surface whose
  screen is still there stays on it, on the nearest page there is (`PageTurned` if that moved). A new home
  screen takes effect at the next "home" and for surfaces that attach, not for surfaces that are elsewhere. A
  surface plugin instance that a change replaces detaches and attaches its devices again, and they keep their
  place by name. Tested in `crates/jukelet-core/tests/screens.rs` and, through the node and the renderer, in
  `crates/jukelet-host/tests/screens.rs`.
- Visits of one screen that a removed screen separated become one, the newer with its page, and a newest visit of
  the screen that is shown is dropped, so that "back" never leads to the screen it starts from (found by the review
  of B1). This happens only when the configuration changes: a placement that opens the screen it is on still adds
  a visit of that screen, and "back" then returns to the page it left.
- The core does not refuse a setup in which a placement opens a screen that is not there or the home screen is
  missing, which validation keeps from a node: such a placement leads nowhere and such a screen is shown as empty
  keys.
- S-26 as far as B1 goes: in the core and through the node with the simulated deck, a deck unplugged on another
  screen than home comes back to it, with its history. It was not tried on a Stream Deck: no hardware was used in
  B1. The 3 seconds of S-26 are not touched by B1; the core's part is one step.
- Measured with `press_feedback` on an Apple M3 Pro (release build, 2026-11-30): the screen transition from the
  key event to the last tile of a full new screen handed to the surface driver, 95th percentile, 0.009, 0.010 and
  0.028 ms warm and 0.51, 0.74 and 3.5 ms cold on 6, 15 and 32 keys; the budget is 300 ms on a Raspberry Pi 4.
  Press feedback, command accept and configuration apply were no slower than before B1 by more than a few
  hundredths of a millisecond. Nothing was measured on a Raspberry Pi.
- Not built of ADR 0011 and left to later rows: templates with fixed slots on anchors, so that "back" and "home"
  sit at the same place on every screen (B3; until then they are placements and on a paged screen are on one page
  only); icons from other sources and badges (B4, which built icons from files and the first badge); the
  now-playing widget (B5); navigation shared by a station and the key `navigation` (F-CS-3, with stations and
  profiles in 0.2); screens attached to profiles and a profile's own home (F-SCR-1, 0.2); dynamic screens and the
  cache that makes "back" instant for them (F-EXP-9, 0.4); placement rules (F-SCR-4); `with:` on actions; opening
  a screen from a card (F-CS-5). The demo still has one screen, so the end-to-end tests in the browser do not
  navigate.

### Fixed layouts (B2)

Built in B2 on 2026-11-30. `config-schema.md`, section 10, says what a document writes; the documentation of
`jukelet_domain::layout` and `jukelet_domain::screen` says the same as this part in more detail.

- A screen has a `Layout` (`jukelet_domain::screen`): `Automatic`, or `Fixed` with `Variant`s, each a `Grid` and the
  positions it gives placements by their keys. `Screen::with_layout` resolves every variant against the placements once,
  into a `layout::Pinned` (the key of the first page each positioned placement has, and the others in their order), so
  that resolving a page costs one pass over the keys. It keeps only the keys a variant positions, so a variant costs
  memory for what it positions and not for its grid, which may be up to `255x255` (changed after the review of B2, which
  found a table the size of the grid for every variant of every screen at every apply). `Screen::page(grid, page)` uses
  the variant for exactly that grid (rows and columns; `3x2` and `2x3` differ) and the automatic layout otherwise.
  Navigation did not change: it already resolved every page through `Screen::page`.
- The automatic layout and a variant are one function (`layout::lay_out`): keys that the first page gives away
  before anything flows, then the flowing entries, with paging keys on the last two keys that are free. B3 can
  reserve the slots of a template in the same place, as keys taken on every page rather than on the first. A
  `Grid` is written and read as `<columns>x<rows>` (`Display`, `FromStr`), one way only.
- Choices the documents leave open, made on the best grounds found and decided by the owner on 2026-12-01 as
  recommended (section 1, D9):
  - Placements a variant does not position flow around it in the screen's order, into the keys it leaves and on
    to further pages. The draft's comment says so ("other placements flow"), and ADR 0011 says nothing is dropped.
    Weighed and rejected: showing only what the variant positions (drops entries), and taking the automatic layout
    whenever a variant does not position everything (a user could not fix two keys and leave the rest).
  - Paging: when the placements do not fit on the first page, the paging keys take the last two keys the variant
    leaves free, previous before next, and keep them on every page. Later pages hold flowing placements on every
    other key; the ones the variant positions are on the first page only. Weighed and rejected: the last two keys
    of the grid as in the automatic layout (it would move positioned placements away from where the user put
    them), positioned placements repeated on every page (that is what template slots are for, B3), and pages
    written in the variant (more schema than a household needs now).
  - A variant that leaves fewer than two keys free while its screen needs paging keys, on a grid of more than two
    keys, is refused by validation at the variant's line. Weighed: laying such a screen out automatically, which
    would change a hand-made grid without a word when one more placement is added; and giving the paging keys the
    last keys of the grid, which moves positioned placements. The refusal means that adding a placement to a full
    variant is refused until the variant leaves room. The core, which validation keeps such a setup from, lays the
    screen out automatically (`Pinned::fits`), so it never loses an entry.
  - A position is `[row, column]` counted from 1, because the anchors of templates in ADR 0011 count rows from 1
    (`row 1, last`) and a user counts that way; the model counts from 0. A variant is named `<columns>x<rows>`,
    as ADR 0011's `3x2`, `5x3` and `8x4` are the Mini, the 15-key deck and the XL.
- Answered by what was built rather than chosen: a key that nothing fills is empty and dark, as in the automatic
  layout; "back" and "home" are placements like any other in a variant, keep their key and are dark where they lead
  nowhere, and are on the first page only. A variant never changes how many pages a screen has on its grid (the
  keys it takes on the first page are keys the entries it positions would have taken), so adding, changing or
  removing a variant leaves every surface on its page; only a change of the placements turns a surface to the last
  page there is.
- Validation (`jukelet_core::config`) refuses, each with the file and line of the variant or the position: a fixed
  layout without variants, a name that is not a grid, a placement the screen does not have, a row or a column that is 0
  or outside the grid, a key given twice, a variant without room for paging, and, from the reader, a position that is
  not two numbers, the draft's `sort` and `new-placement` of a layout and its `template` of a screen, which are not
  built. All problems of a document are reported at once, as the other contradictions are.
- An automatic layout keeps the variants it has, checked and unused (changed after the review of B2, part of D9).
  The review found that a layer above a file with a fixed layout could not turn it back: the managed layer's
  `mode: automatic` merged with the file's variants, and the configuration was refused at the file's line, which
  the program never rewrites; only an undocumented `variants: { $remove: true }` beside it worked. Now the mode
  alone switches the layout, and dropping it brings the variants back (`crates/jukelet-host/tests/screens.rs`,
  through the layers and a running node). A fixed layout without variants is still refused: a higher layer that
  removes the last variant is shown its own line, because its document is the highest that writes into the
  layout, and `mode: automatic` is the one value that says what it means; the panel can write both in one change.
- A change under a running node (`Input::SetupChanged`, `Node::apply`) lays every surface out by the layout as it
  is now; a surface whose tiles are the same is not drawn again, so a variant for one grid redraws only the surfaces
  of that grid. A surface that left is laid out for the grid it comes back with, on the nearest page there is.
  Tested in `crates/jukelet-core/tests/layouts.rs` and, through the node, the renderer and the simulated decks, in
  `crates/jukelet-host/tests/screens.rs`; the documents and their lines in `crates/jukelet-host/tests/config.rs`.
- S-18 as far as B2 goes, in `s_18_one_screen_two_devices` (core): the screen of 34 stories and "back" uses its
  variant for 32 keys on an XL and the automatic layout on a Mini; both show every story exactly once over their
  pages; a story added by a change is shown on both without a restart. Not of B2: the fixed slots for "back" and
  paging on the XL (B3; here "back" is a placement the variant positions), screens attached to profiles and the
  panel that lists them (0.2). It was not run with the built program or on a device.
- The defect of section 5 (a tile that cannot be rendered left its key out of what `surface.screen` says, so the
  keys after it shifted) was untouched by B2 and weighed more once a key's place is chosen by hand: a client that
  presses by position would press a key other than the one a user placed. The review of B2 confirmed it and left
  it to B4, which fixed it in `Node::show` (section 5).
- A change to the placements can be refused because of a variant in another layer (found by the review of B2, part of
  D9): when the managed layer removes a placement that a variant in a hand-written file positions, validation refuses
  the change with `…variants.3x2.clock: the screen has no placement 'clock'`, at the file's line. This is kept, as
  recommended and as the owner decided on 2026-12-01 (D9): it is how a placement that opens a screen that is gone is
  refused, and a variant that silently forgot a placement would no longer be the grid the user arranged. The
  alternative is to pass over a variant's entry for a placement the screen does not have, as the domain already does
  (`Screen::with_layout`), which lets any layer remove a placement freely. The consequence of the choice for the panel
  (roadmap 0.4): it cannot delete a story that a hand-made variant mentions until the variant is edited or overridden;
  it can write the removal of the placement and of the variant's entry (`clock: { $remove: true }` under the variant) in
  one change.
- Measured with `press_feedback` on an Apple M3 Pro (release build, 2026-11-30, three runs each, 95th percentile):
  before and after B2 the numbers overlap run for run on 6, 15 and 32 keys. On 32 keys after B2: press feedback
  0.022 to 0.027 ms warm and 0.24 to 0.33 ms cold, screen transition 0.021 to 0.023 ms warm and 2.8 ms cold,
  configuration apply 0.05 to 0.06 ms warm and 0.17 to 0.34 ms cold; before it 0.023 to 0.028, 0.24 to 0.34, 0.025
  to 0.026, 2.8 to 2.9, 0.05 to 0.08 and 0.18 to 0.86 ms. A scratch change, not kept, gave every household of the
  benchmark a variant for its grid, so that every page went through a variant; in six runs on 32 keys, press
  feedback warm was 0.021 to 0.029 ms in four and 0.079 and 0.113 ms in two, screen transition cold 2.6 to 2.8 ms in
  four and 4.5 and 5.5 ms in two, configuration apply warm 0.04 to 0.12 ms in five and 0.20 ms in one; the high
  values came in the first three runs and did not repeat in the next three. The budgets are 100, 300 and 500 ms on
  a Raspberry Pi 4, where nothing was measured.
- Not built: the draft's `sort` (manual, alphabetical, recent) and `new-placement` of the automatic layout
  (F-SCR-2's "sorted list" and F-SCR-4); a variant for the other zones of a geometry (dials, touch strip, 0.3);
  variants for grids that only nearly match. The WebUI shows what the API says and needed no change; the demo has
  no fixed layout, so the end-to-end tests in the browser do not show one.

### Layout templates (B3)

Built in B3 on 2026-11-30. `config-schema.md`, section 10, says what a document writes; the documentation of
`jukelet_domain::layout` (`Anchor`, `Slots`, `Pinned`) and `jukelet_domain::screen` (`Slot`, `SlotContent`) says the
same as this part in more detail.

- A template is a set of slots, each an anchor and what it holds (`SlotContent`): an `Action` (`nav.back`,
  `nav.home`), or a paging key (`nav.previous-page`, `nav.next-page`). A slot holds its key on every page of every
  screen that has the template, on every grid; a paging slot only says where the paging key goes when the content
  overflows, and its key holds content otherwise, as ADR 0011 says. The core shows and presses a slot as a placement
  with its action and without a label or an icon of its own: "back" and "home" show ↩ and 🏠 and are dark where they
  lead nowhere. The now-playing widget of B5 is another `SlotContent`; nothing of it is built.
- Resolution is still one function (`layout::lay_out`): the keys the slots hold are reserved on every page, the keys
  a fixed variant positions on the first page only, the paging keys go where the paging slots say or else to the last
  keys that are free, and the placements flow around all of them. `Screen::page(grid, page)` is the pure function of
  ADR 0011: the screen carries its content, its layout and the slots its template leaves it; the geometry and the page
  are the arguments. A screen keeps its slots, and a variant keeps only the slots that are on its grid, so memory
  grows with what is configured (screens × slots) and not with the grid; resolving a page on a grid without a variant
  makes a list of the keys the slots hold there, a few entries.
- Inheritance: household → screen is built; the core is handed each screen with the slots of the template it ends up
  with, and knows no templates. The profile level waits for profiles (ADR 0013 is proposed; the roadmap has "layout
  template inheritance per profile" in 0.2), and a profile's `layout-template` is refused as an unknown field until
  then. When one screen can be shown under profiles with different templates, the slots can no longer be a property
  of the screen: `Screen::page` will take them as an argument, or the core will keep a resolved screen per profile.
- Choices the documents leave open, made on the best grounds found and decided by the owner on 2026-12-01 as
  recommended (section 1, D10), with the alternatives that were weighed:
  - The grammar of anchors (`config-schema.md` open point 3): corners, `row <n>, column <n>` with negative numbers
    from the end, `first` and `last`, and `row 1, last` in short, which is every form ADR 0011 and the draft use.
    Counting from 1 follows the positions of B2. Weighed: indexes counted from 0, which ADR 0011 rules out by name.
  - Dials: `dial <n>` is read and refused with a message that no surface has dials yet, as every unbuilt part of the
    schema is refused. Weighed: passing such slots over on grids without dials, which would let a template mean less
    than it says on every surface the project has; ADR 0011 puts dials in the geometry, which the Stream Deck Plus of
    milestone 0.3 brings. Touch strips have no anchor in the documents; any other text is not an anchor.
  - The way of writing: `household.layout-template` (the draft names no place for the household's template; the
    profile's is `layout-template`), a screen's `template` as in the draft, `template: false` to opt out, and
    `slots: { <slot>: false }` to drop a slot. A map, so that a higher layer drops or brings back one slot without
    restating the others (ADR 0005 replaces lists whole). Weighed: `drop-slots: [...]`, which a higher layer would
    have to restate, and `template: none`, which a template could be called.
  - Paging slots: S-18 asks for "fixed slots for back and paging", and ADR 0011 says the automatic layout adds paging
    slots only when the content overflows. Built as two slot actions that place the paging keys when they are needed;
    without them the paging keys take the last two free keys, as before; with one of them, the other takes the last
    free key. They are not placement actions. Weighed: paging keys always on the last free keys, which a template
    could not move.
  - A variant's position at a key a slot takes on its grid is refused at the position's line, naming the slot and the
    way out (`slots: { back: false }`). ADR 0011 wants both a hand-made grid honoured and the slots at the same place
    on every screen; a refusal tells the user instead of breaking one of them silently. The core, which validation
    keeps such a setup from, lets the slot have the key and the placement flow (`Pinned::around`). Weighed: passing
    the position over without a word, and letting the variant win on its first page, which would take "back" away
    from that page. The unused variants of an automatic layout are not checked against the template, so that a higher
    layer can add a household template and turn a screen to automatic in one change.
  - When a screen's content overflows a grid and the slots that hold keys leave it two keys or fewer, too few for the
    paging keys and a placement, the template is left off that grid as a whole, so that the screen is laid out as it
    would be without it and nothing is lost. This is a property of the grid and the content together: on 2 × 2 keys
    with "back" and "home", two placements are shown as `back, home, p1, p2`, and a third gives `p1, p2, p3` and an
    empty key (five give `p1, p2, ⬅, ➡`), so a surface loses its way back when a placement is added (pinned by
    the test `a_template_gives_way_on_a_small_grid_only_when_the_content_overflows` in `layout.rs`, found by the
    review of B3). Validation cannot see it, because the grids are the devices'; for the grid of a variant it can
    and does refuse it. Weighed: dropping slots one at a time, the last in the template's order first, until content and
    paging keys fit, which keeps "back" longest only because of how the slots happen to be named, since the documents
    give slots no order of importance; and keeping the slots with pages that nothing can turn. Recommendation: keep
    it for 0.1, where slots hold only navigation and no deck of the project is that small (a Mini with "back" and
    "home" keeps four keys), and decide how slots give way when slots beyond navigation come: the reviewer pointed out
    that the schema draft's `child` template holds four keys on a Mini, so with volume slots S-18's Mini would show no
    "back" as soon as its content overflows. Giving slots an order of importance (navigation last to go) would be the
    way to do it then. A slot outside a grid is not on it.
  - Of two slots that fall on one key of a small grid (`top-left` and `bottom-left` on one row), a slot that holds
    something (an action, later a widget) has it before a paging slot, whose paging key then goes to the last free
    key; between two slots of one kind the one whose key sorts first has it. Changed after the review of B3, which
    found that the key order alone let a paging slot named `aa` take "back" off a row of three keys although no
    paging was needed. Validation asks the layout which slot has a key (`Slots::slot_at`), so the two agree.
  - A slot that a screen drops must be a slot of some template of the configuration; one that only another template
    has is passed over. That catches a misspelt name and still lets a higher layer switch a screen's template or opt it
    out with one value over a file that drops slots. Weighed: refusing any name the screen's own template lacks, which
    would make that one value impossible (the trap the review of B2 found with `mode: automatic`), and passing every
    name over, which leaves a misspelt drop unseen.
- Slots, unlike variants, change how many pages a screen has (a variant still does not, given the slots). A change
  that adds, moves or removes a slot leaves a surface on its page if the screen still has it and turns it to the last
  page there is otherwise (`PageTurned`); a surface that left comes back to the nearest page. Tested in
  `crates/jukelet-core/tests/templates.rs` and, with the domain's property test, in `layout.rs`
  (`slots_are_on_their_anchors_on_every_page_and_every_entry_is_shown_exactly_once`: grids up to 4 × 5, up to 30
  entries, random templates and variants; nothing lost, nothing shown twice, slots at their anchors on every page,
  paging keys in place on every page).
- Layers (ADR 0005): each change of the managed layer over a hand-written file is one value: dropping a slot on a
  screen, bringing back one the file drops, opting a screen out over the slots the file drops, moving a slot. One
  needs two values: taking a slot out of the template while the file drops it on a screen is refused at the file's
  line, because no template would have the slot it names; the managed layer removes both in one change. So is adding
  a template, or a slot, whose slot falls on a key that a hand-written fixed variant positions: it is refused at the
  variant's line, and the managed layer also drops the slot on that screen, opts the screen out, or turns its layout
  to automatic, in the same change; and so is a slot that a managed change puts where another slot that holds its
  key already is on the grid of a fixed variant. Validation refuses the latter since the review of B3, which found
  that "home" at `row 1, column -3` silently never showed on a Mini with a variant where "back" was at the top left;
  every single value that resolves it (dropping either slot on the screen, moving one, opting out, `mode:
  automatic`) still works alone. On grids without a variant validation cannot see such slots. A clash that a managed
  change brings into a template, such as a slot at an anchor another slot of the template already has, is reported at
  whichever of the two slots' keys sorts later, which may be the hand-written one; the message names both. It is left
  so after the review of B3, because the variants of B2 report the same way. Tested through
  `Layers` and a running node in `crates/jukelet-host/tests/screens.rs`
  (`a_managed_layer_changes_a_template_of_a_file_with_one_value`); the documents and their lines in
  `crates/jukelet-host/tests/config.rs`.
- A change under a running node (`Node::apply`) lays every surface out with the slots as they are now and draws only
  the surfaces whose tiles differ: a template for one screen does not draw a deck on another, and slots that are dark
  where a deck is (home with no history) do not draw it either; a deck unplugged meanwhile comes back with the new
  slots (`a_template_changed_under_a_running_node_redraws_only_the_decks_of_its_screens`).
- The defect of section 5 (`Node::show` left a tile that cannot be rendered out of what the API says) was untouched by
  B3: a slot's tile goes through the same composer and renderer as a placement's, and the tests above read every key
  of a templated screen through the API. B4 fixed it (section 5).
- S-18 as far as B3 goes, in `s_18_one_screen_two_devices_with_fixed_slots_for_back_and_paging` (core): the screen of
  34 stories, with a template of "back", "home" and the two paging keys, is paged on the XL with the slots at their
  anchors on every page and the XL's variant around them, and on the Mini with the same slots at the same anchors;
  both show every story exactly once; "back" and "home" from a later page lead where they say; a story added by a
  change is shown on both without a restart. This is the scenario's "fixed slots for back and paging", left open by
  B2. Not of B3: screens attached to profiles and the panel that lists them (0.2). It was not run with the built
  program or on a device.
- Measured with `press_feedback` on an Apple M3 Pro (release build, 2026-11-30, three runs each, 95th percentile),
  before and after B3, on 32 keys: press feedback 0.030 to 0.032 and 0.030 to 0.033 ms warm, 0.38 to 0.44 and 0.38
  to 0.39 ms cold; screen transition 0.029 to 0.031 and 0.030 to 0.036 ms warm, 3.8 to 4.7 and 3.8 to 4.0 ms cold;
  configuration apply 0.06 to 0.21 and 0.06 to 0.08 ms warm, 0.23 to 0.32 and 0.23 to 0.25 ms cold. On 6 and 15 keys
  the runs overlap too. The committed benchmark has no template. A scratch change, not kept, gave every household of
  the benchmark a template (a "home" slot at `row 1, column 2` and both paging slots) and one placement fewer, so
  that every page was resolved around slots; three runs on 32 keys gave press feedback 0.031 to 0.036 ms warm and
  0.41 to 0.61 ms cold, screen transition 0.031 to 0.034 ms warm and 3.8 to 4.3 ms cold, configuration apply 0.09
  to 0.11 ms warm and 0.24 to 0.32 ms cold. Those households draw other tiles than the committed ones (a dark "home"
  key on the first screen), so they are not the same work. The budgets are 100, 300 and 500 ms on a Raspberry Pi 4,
  where nothing was measured.
- A template's key made only of digits is written in quotes where it is referred to (`template: "2024"`), as every
  key that is a value is (section 5, the owner's choice that a value is typed by how it is written); `template: 2024`
  is refused as "invalid type: integer".
- After the review of B3, `press_feedback` ran three times again (same machine, release build, 95th percentile, 32
  keys): press feedback 0.030 to 0.041 ms warm and 0.40 to 0.50 ms cold, screen transition 0.029 to 0.044 ms warm
  and 3.8 to 4.0 ms cold, configuration apply 0.08 to 0.09 ms warm and 0.22 to 0.27 ms cold; within the spread of
  the runs before B3. The committed benchmark has no template, so this measures that the path without slots did not
  get slower, not the slots.
- Not built: a profile's template (0.2); changing a slot on one screen other than dropping it; a label or an icon of a
  slot's own; the other contents of slots in the draft (`say.now-playing`, `volume.step`, the active profile) and the
  now-playing widget (B5); slots on dials and touch strips (0.3); `nav.previous-page` and `nav.next-page` as actions of
  placements. The demo has no template, so the end-to-end tests in the browser do not show one; the WebUI shows what
  the API says and needed no change.

### Icons and badges (B4)

Built in B4 on 2026-11-30. `config-schema.md`, section 10, says what a document writes; the documentation of
`jukelet_domain::tile`, `jukelet_render` (`Picture`, `render`) and `jukelet_host::pictures` says the same as this part
in more detail.

- The scope, from F-TILE-1, ADR 0022 and the roadmap's "icons from all sources (F-TILE-1)" in 0.1: emoji existed (M0);
  B4 builds local image files (PNG, JPEG). Not built, with the reasons in D12 (section 1): remote images (they need the
  outbound HTTP client and its policies of threat model 4.11, which the stream proxy of C3b brings; NF-SEC-8 is about
  what the node serves, not what it fetches), provider artwork (the plugin contract 0.1 has no artwork; C1, C4 and C5
  bring it), SVG and other generated icons (ADR 0022 has the host rasterise SVG; with `resvg` that is about twenty more
  linked crates, and the roadmap proposes PNG made beforehand for 1.0, so the owner chooses; D12 recommends neither, and
  the owner left the choice open on 2026-12-01), and a built-in set of named icons (the documents name no set; the
  glyphs of the bundled Noto Emoji are what the program has, and ↩, 🏠, ⬅ and ➡ come from it).
- The tile description has `Icon::Picture { image, instead }`: an `ImageRef` (so far `File`, a path relative to the
  folder of the configuration) and the emoji to show while the picture cannot be had. The core copies it from the
  configuration and does nothing else with it.
- Where decoding lives (ADR 0022: the renderer decodes images, and one image service resolves every image
  reference): the decoder is `jukelet_render::decode`, a pure function from the bytes of a file to a `Picture` with
  the limits as arguments, behind the renderer's feature `decode`, which `jukelet-host` enables; without it the crate
  stays `no_std` and the riscv and xtensa builds are as before (ADR 0022 lets the Embedded variant build the
  renderer "with fewer features"). The image service (`jukelet_host::pictures`) owns the files, the thread
  (`jukelet-pictures`, started with the first picture), the rereading and the cache of pictures, and calls the
  decoder. The node's thread asks for a picture when it draws a tile and when a configuration names it, and never
  waits. The renderer scales a decoded picture by area into the icon's square with its proportions and lays it over
  the tile with its alpha. Until the review of B4 the decoder was in the host, which the review found to depart from
  ADR 0022's pipeline; the reading recorded in D11 then was withdrawn.
- What is cached, where and at what size: rendered tiles are cached by the node at the size of the surface's keys
  (`rendered`, by tile, size and picture), as ADR 0022's "cached at tile size" has it; decoded pictures are kept by the
  image service at the largest square an icon takes on the largest tile a host draws (`pictures::kept_side`, as
  `jukelet_render::icon_side` computes it from `jukelet_render::LARGEST_TILE`), one picture for every tile size. Keeping
  one per tile size in use would decode or scale again when a surface with other keys attaches; whether the ADR asks for
  is a question of reading that the owner left open on 2026-12-01 (D11); until it is answered a decoded picture is kept
  once, at the largest icon square, for every tile size.
- Until a picture is read, and for good when it cannot be, its tile shows the `emoji` given with it or a muted
  framed-picture glyph (🖼), and the label stands where it will stand when the picture comes, so the cold path is
  labels and placeholders first, as ADR 0022 and the budget of a cold screen transition have it. When the picture
  comes, the node draws again only the keys that show it, on every surface, and tells the clients of the API
  (`take_pictures`, called at the start of every `pump`). A picture is kept at 307 pixels a side at most (below);
  the pictures of every screen of the
  configuration are read and kept, so that a screen opened later finds them, and those the configuration no longer
  names are forgotten at the next change.
- What is refused and where (`crates/jukelet-host/tests/config.rs`, `crates/jukelet-host/tests/pictures.rs`): the path
  is checked when the configuration is validated (absolute, `..`, empty folder names, `\`, `:`, a remote address, a
  name that is not `.png`, `.jpg` or `.jpeg`), at the line that writes it; everything else when the file is read,
  where a failure is no error of the configuration: a file that is not there or not a file, a link that leads out of
  the folder, more than 8 MiB, neither PNG nor JPEG by its first bytes (a JPEG named `.png` is shown), more than 4096
  pixels a side or 16 megapixels (checked from the header before any pixel is decoded; the PNG decoder is also given
  a limit of memory), or broken. A decoder that panics is caught on the service's thread. The reason is written to
  the node's log once (standard error of `jukeletd`), and again only when it changes; `jukelet config check` says it
  on standard error for every picture it cannot show and still ends with 0. Neither the API nor `jukelet status` says
  it: the API has no diagnostics yet.
- An image file that changes on disk under the same path (the question B4 had to answer): the watcher of A4 reads
  documents only, so the image service reads the pictures in use again every five seconds (`pictures::LOOK`), counted
  by `Node::advance`, which `jukeletd` calls every 20 ms. A file whose bytes are the same is not decoded again; one
  that changed, appeared or disappeared is drawn again on the keys that show it, and nothing else is. Weighed:
  noticing only at the next change of a document (a household that replaces a picture would see nothing), and the
  watcher of A4 looking at pictures too (it would have to hand on something that is not a configuration).
- How a look tells that a picture changed (changed after the review of B4, which measured that reading and hashing
  32 files of 8 MiB at every look took 156 ms, 3.1 % of a core against the idle budget of 2 %): a look takes the
  size and the time of last writing of each file from the file system, and reads and hashes only a file whose size
  or time changed; every twelfth look, once a minute (`pictures::FULL_LOOK`), reads every file whatever they say.
  A4 trusts no file times for documents, which are few and small; pictures may be many and large, and reading them
  all every five seconds costs more than a household's node should spend idle. What this gives up: a file rewritten
  with the same size within the resolution of the file system's clock, or given back its old time, is seen at the
  next full look, within a minute, instead of within five seconds
  (`a_file_with_the_same_size_and_time_is_read_again_at_the_full_look`). Measured afterwards on the same Apple M3 Pro
  (release build, page cache warm, 32 unchanged files of 8 MiB), two measurements: by the author, a look took 1.3 ms
  at the median and 1.7 ms at most and a full look 173 to 238 ms, together about 0.3 % of a core, timed through the
  node with the files in the format of a broken PNG; by the reviewer, through the image service alone, a look 1.3 ms
  and a full look 90 ms, together 0.17 % of a core. Nothing was measured on a Raspberry Pi. A picture
  that is being read is not asked for again, so a file system that stopped answering holds one job per picture and
  not one per look (`a_picture_being_read_is_not_asked_for_again`; the review found a thousand looks leaving a
  thousand jobs). Paths are written one way in the model: `./tiles/a.png` and `tiles/a.png` are one picture, read
  once. Names that differ only in letter case, or in the Unicode normalisation of their letters, are still two
  pictures, also where the file system, such as APFS on macOS, takes them for one file; each is read and kept.
- Layers (ADR 0005): `emoji` and `file` are two fields of one icon, so the managed layer turns a file's emoji into a
  picture with one value, the file's emoji then standing in for it, and dropping the value brings the emoji back
  (`a_managed_layer_turns_an_emoji_into_a_picture_with_one_value`, through `Layers` on a running node). Every check of
  a path is of the value alone, so an error is shown at the line of the document that wrote it. Weighed: `emoji` and
  `file` as alternatives, which would have made that override a removal marker and a value.
- A change under a running node (`Node::apply`): an icon that becomes a picture, another picture or an emoji again
  draws the surfaces that show it, through the core's comparison of tiles; a picture on a screen no surface shows is
  read and draws nothing.
- `Node::start_in(folder, …)` gives a node the folder of its configuration; `jukeletd run` passes the folder it reads,
  or the folder of the one file (`config::folder_of`). A node started with `Node::start`, as the demo and most tests
  are, reads no picture file and says so once for each. `Node::wait_for_pictures` waits for the service, for tests and
  the benchmark; a program does not need it.
- Not built of icons: icons of template slots (the draft's slots have an anchor and an action and nothing else, and
  ADR 0011 gives slots no icon; they look like their action), icons of screens and profiles (not read yet), the
  orientation a camera writes into a JPEG, words for assistive technology of a tile that has only a picture (the API's
  `text` is its label, or the emoji that stands in, or nothing), and a per-surface size of the kept picture for tiles
  larger than 144 pixels.
- Badges (F-TILE-3): the tile description has `badges`, each a kind and a corner, one mechanism for every kind as
  F-TILE-3 asks; plugins will set them on the tiles of their widgets when widgets come. Of the kinds F-TILE-3 and
  the documents name, 0.1 has the state of one: an item that its source does not have, or did not describe because
  it could not be reached, which until B4 was a tile that refused its press and looked like a label alone or an
  empty key. The core gives its tile the badge `Unavailable` on the top right corner, drawn as ⚠ in the theme's
  warning colour on a disc of the background colour, and the API adds "unavailable" to the tile's words
  (`Missing, unavailable`). Requirements and scenarios have it as the ⚠️ badge of unavailable items. The other
  kinds come with the features that know their state: limit, max and 🌙 with the rules of 0.3 (the volume ceiling
  of C2 may want "max" sooner), favourite with favourites (0.2), loading with the busy indicator (B5), offline with
  the connectivity service (0.3), new with refreshing from sources, series progress with series (0.2), and
  "authorisation needed" with Spotify. Nothing in a configuration sets a badge.
- Where badges are drawn: one a corner, the first of a corner if there are more, at the corner of the content, the
  tile's margin of 6 % in from both edges, so the frame of the live state (4 % at the very edge) never covers them and
  they are where the frame's problem on the owner's XL (section 4) cannot hide them; the one badge there is is on the
  right, away from the left edge where that frame was hard to see. They are placed from the same `margin` as the label
  and the icon, so the per-surface margin that B5 may add moves them with everything else. A badge covers the corner of
  an icon; the disc keeps the sign readable. A label never goes under a badge: a tile with a badge has its label at the
  bottom, where it is under an icon, and badges go only in the top corners (`Corner` has no bottom ones), which narrows
  ADR 0022's "badges (kind and corner)"; the owner left that question open on 2026-12-01 (D11). Until the review of B4 a
  label alone stood in the middle and the badge covered the end of the first line of three
  (`a_badge_does_not_cover_the_label`, and the reference image `badge-unavailable-label-three-lines`). A dimmed surface
  dims the badge with the rest; a dark key (nothing there, or "back" that leads nowhere) has no item and no badge.
- The reference images (`crates/jukelet-render/tests/reference`) gained 8 cases of pictures and 7 of badges at each
  of the three sizes, which were looked at; the earlier images did not change.
- Measured with `press_feedback` on an Apple M3 Pro (release build, 2026-11-30, three runs each, 95th percentile),
  before B4 (`origin/main`) and after it, on 32 keys: press feedback 0.030 to 0.031 and 0.033 to 0.036 ms warm, 0.41
  to 0.48 and 0.45 to 0.50 ms cold; screen transition 0.034 to 0.082 and 0.035 to 0.048 ms warm, 3.8 to 3.9 and 3.9
  to 5.0 ms cold; configuration apply 0.084 to 0.115 and 0.074 to 0.087 ms warm, 0.23 to 0.28 and 0.24 to 0.25 ms
  cold. On 6 and 15 keys the runs overlap. Warm press feedback on 32 keys was a few microseconds slower in every run
  after B4; the node now keeps each surface's tiles for pictures that arrive later (moved, not copied) and the API's
  words of a key are joined from a list. The runs after B4 were noisier than those before. The benchmark gained a
  transition to a screen of pictures from PNG files of 640 × 480 pixels (B4's cold path: pictures read, tiles never
  drawn): 0.67 to 1.0, 1.6 to 2.4 and 5.1 to 5.8 ms cold on 6, 15 and 32 keys (one run 14.7 ms on 32), against 0.42
  to 0.68, 1.1 to 1.6 and 3.9 to 5.0 ms for the screen with emoji in the same runs, and at most 0.044 ms warm; and
  the time from a node's start until the image service has read and drawn every picture: 15 to 16, 42 to 44 and 92
  to 103 ms at the median for 5, 14 and 31 pictures, about 3 ms a picture on the service's thread. The budgets are
  100, 300 and 500 ms on a Raspberry Pi 4, where nothing was measured; decoding there is expected to take several
  times as long, which delays the pictures and not the press.
- After the review of B4, memory is bounded by what is in use: the images served to clients are those of tiles the
  node keeps drawn or a surface shows now; tiles drawn with a picture are forgotten when the picture changes or the
  configuration no longer names it; and a surface that is unplugged leaves nothing behind (its `surface.screen` and
  its tiles kept for pictures), since it comes back as a new surface. The review had found every changed picture,
  every configuration with another picture and every replug leave entries for as long as the node runs
  (`the_kept_images_and_tiles_are_bounded_by_what_is_in_use`, `an_unplugged_surface_leaves_nothing_behind`). Tiles
  drawn with labels a configuration no longer has are still kept, as before B4.
- Opening a picture file (after the review of B4, which read pictures from outside the folder thousands of times in
  200,000 reads while a test swapped a folder for a link, and found that a pipe swapped in after the check could
  hold the image thread): the path is resolved, following links, and checked to stay inside the folder, so links
  inside it still work; then, on Unix, the resolved path is opened from a handle of the folder one name at a time
  with `openat` and `O_NOFOLLOW`, and the file with `O_NONBLOCK`, so that a folder or the file swapped for a link
  after the check makes the opening fail instead of leading out, and a pipe is not waited on; the open file then
  says whether it is plain and how large it is. `openat` comes from `nix` 0.30.1 (MIT, released 2025-05-04, checked
  on crates.io on 2026-11-30), which was already in the build through `ctrlc`; `jukelet-host` uses it on Unix with
  its feature `fs`, and it replaces the direct use of `libc`. The first fix of the review compared the open file's
  device and inode with what the path named afterwards; the second round of the review showed that this followed a
  swapped folder in the middle of the path as the open did, so it found nothing, and the race still read the outside
  picture 2,982 times; the "162" given for it then did not hold. With the folder-by-folder opening the reviewer's
  race (a folder swapped for a link as fast as macOS allows, 200,000 reads on an Apple M3 Pro) read the outside
  picture 0 times, refused 149,426 reads and read the inside picture 50,571 times. On other systems (Windows, which
  the project neither builds nor tests) the resolved path is checked and then opened by its name, following links
  and reparse points: there a folder swapped between the check and the opening still leads out of the folder, which
  needs the right to write in the folder of the configuration.
- Smaller findings of the review of B4: a JPEG whose body ends early is refused (the decoder's strict mode) instead
  of being shown with pixels filled in; a complete body under a header patched to claim a larger picture is still
  accepted and filled in, within the limits (269 ms for 4096 × 4096 in the reviewer's probe), which the second round
  of the review found and which `a_complete_jpeg_under_a_larger_header_is_still_filled_in` pins; the decoder's
  reasons are said on one line without its quotes; `pictures::read` names a path that leads out of the folder as
  such when it is called without validation.
- `Node::wait_for_pictures`, which blocks the node's thread, exists only for tests and benchmarks (after the review of
  B4), with the feature `test-support` of `jukelet-host`, which its own tests and benchmark enable through a
  dev-dependency on the crate.
- After the review of B4, `press_feedback` ran three times again (same machine, release build, 95th percentile, 32
  keys): press feedback 0.033 to 0.061 ms warm and 0.35 to 1.4 ms cold (one run of each high), screen transition
  0.032 to 0.035 ms warm and 3.9 to 4.0 ms cold, configuration apply 0.073 to 0.33 ms warm and 0.24 to 0.62 ms cold
  (one run high), the transition to pictures 0.033 to 0.036 ms warm and 5.0 to 6.7 ms cold, and the image service read
  31 pictures in 94 to 96 ms at the median. Within the spread of the runs before the review; the budgets are 100,
  300 and 500 ms on a Raspberry Pi 4, where nothing was measured.
- The largest tile (after the second round of the review of B4, which found pictures kept for tiles of 144 pixels and
  enlarged 2.5 times on the keys of up to 512 pixels that the virtual surface takes): the plugin contract does not bound
  the size of a key, so the bound is one constant, `jukelet_render::LARGEST_TILE` (512, what the virtual surface already
  accepted); `jukeletd`'s virtual surface takes sizes up to it (`node::LARGEST_KEY`), the node does not draw a surface
  with larger keys and says so in its log, and pictures are kept at `icon_side(LARGEST_TILE)`, 307 pixels, so that no
  tile enlarges them (`a_picture_is_not_enlarged_on_the_largest_tile`). The cost: a kept picture of 307 × 307 pixels
  takes 368 KiB instead of 29 KiB (a photograph of 4:3, 307 × 230, 276 KiB), so a hundred pictures take about 37 MiB of
  the idle budget of 150 MB; a picture smaller than that is kept at its own size. Reading 31 pictures of 640 × 480 took
  76 ms at the median in one run of the benchmark, against 94 ms when they were kept at 86 pixels. Keeping each picture
  at the largest key of the surfaces attached would cost less and would have to read pictures again when a larger
  surface attaches; it waits with the question of D11, which the owner left open on 2026-12-01, as is `LARGEST_TILE` as
  the bound on the size of a key.
- A thread of the image service that stopped (found by the second round of the review of B4: a picture asked for
  after the thread had stopped, and before anything noticed, stayed unread for good): a job that cannot be handed to
  the thread starts a new one and is handed to it; the pictures the stopped thread had not read are answered as
  failed and asked for again at the next look, and those it had read keep what they show until then
  (`a_picture_asked_for_after_the_thread_stopped_is_read`). The tests stop the thread by hand; no decoder fault was
  provoked.
- After the second round of the review of B4, `press_feedback` ran three times again (same machine, release build,
  95th percentile, 32 keys): press feedback 0.023 to 0.028 ms warm and 0.24 to 0.25 ms cold, screen transition 0.025
  to 0.028 ms warm and 2.8 ms cold, configuration apply 0.052 to 0.060 ms warm and 0.17 to 0.18 ms cold; the machine
  was quicker in these runs than in the earlier ones for every metric without pictures. The transition to pictures
  took 0.023 to 0.024 ms warm and 8.3 to 8.6 ms cold, against 5.0 to 6.7 before: a picture kept at 307 pixels costs
  more to scale into an icon's square than one kept at 86, once per tile, on the node's thread. Reading 31 pictures
  took 74 to 75 ms at the median. The budget of a screen transition is 300 ms on a Raspberry Pi 4, where nothing was
  measured.

### Now playing and busy (B5)

Built in B5 on 2026-11-30. `config-schema.md`, section 10, says what a document writes; the documentation of
`jukelet_domain::tile::Widget`, `jukelet_core::navigation` (`shows`) and `jukelet_core::playback` says the same as
this part in more detail.

- The now-playing widget (F-ACT-6, roadmap 0.1) is `Widget::NowPlaying`: a `SlotContent` of a template's slot, and a
  `Target` of a placement. Its tile is composed by the core like any other (`navigation::shows`), from what the
  default output plays of Jukelet's (`Playback::now`), so it is redrawn exactly when what it shows changes, and the
  core's comparison of tiles sends a surface tiles only when one of them differs. The tile description carries
  `widget`, so that the API's words say what the key is.
- What it shows with what the core knows today: the item that Jukelet started on the station's output and its live
  state (starting with the busy indicator, playing, paused, or the mark of a start that timed out, until the next
  press), with the icon and the label of the placement whose press started it, as the configuration has that
  placement now; without a label, the item's title as the source described it when it was asked for, which it
  keeps while the item plays, also when a change takes the item off every screen. When the placement is gone, its
  screen is gone, or a change kept its key and gave it another item, the widget shows the item's title alone and no
  icon (`the_widget_shows_the_placements_look_only_while_it_plays_the_item`; until the review of B5 a placement
  given another item lent the widget its label and icon over the first item's state). A start that does not come
  from a placement (none does yet) shows the title alone. While nothing plays a slot's key is dark, as a key that leads
  nowhere is, and a placement shows its own label and icon. A press on it does nothing.
- Choices the documents leave open, made on the best grounds found and decided by the owner on 2026-12-01 as
  recommended (section 1, D13), apart from the words for assistive technology, which the owner left open,
  with the alternatives that were weighed:
  - Written in both places: a slot, so that it has a fixed place on every screen (ADR 0011's purpose of templates,
    and what B3 left `SlotContent` an enum for), and a placement, so that a screen such as a player's has it among
    its tiles. Weighed: the slot alone, which leaves no way of putting it on one screen without a template.
  - `widget: now-playing` beside `action`, not `action: now-playing`: a press on it does not do it, and the draft's
    `say.now-playing` is an action that speaks (F-ACT-8). A slot with both is refused, so turning a hand-written
    slot into the widget is two values in one change (`action: { $remove: true }` and `widget`), the same as turning
    a placement's item into a screen; adding a widget slot, moving it, or dropping it on a screen is one value
    (`a_managed_layer_adds_the_widget_to_a_template_of_a_file_with_one_value`, through `Layers` on a running node).
    Weighed: a slot with both meaning the widget wins, which would let a document mean less than it says.
  - A widget placement keeps its `label` and `icon`, and shows them while nothing plays: refusing them would make a
    higher layer that turns an item's placement into the widget remove them too.
  - The icon and label of the placement that started what plays, looked up by its screen and key at every
    composition while it still plays that item, and not copied at the press: a change of the configuration shows
    at once, and the widget never names a picture the configuration no longer names, so the image service keeps no
    picture for it that B4's bound does not already count. Weighed: an icon of the item (items have none until
    provider artwork, D12), a glyph per state (says less to a listener who cannot read), and the first placement of
    the item on any screen (arbitrary).
  - A press does nothing. The documents give the widget no action; stop or pause would surprise a listener who
    presses what plays, the output contract has no pause before C1, and "what's this song" (F-ACT-8) is an action
    of its own. Weighed: stop, pause and resume (with C1/C2), and opening a screen of what plays (none exists).
- A station's `hidden-edge` (D14) is the render profile's `hidden` (`jukelet_render::Profile::hiding`): the tile is
  drawn whole for the side that is shown and placed in the middle of the key, with the background on the hidden edge, so
  that the frame of the live state, the badges, the busy indicator, the icon and the label all move inside together and
  keep their proportions (`a_hidden_edge_moves_the_whole_tile_inside`, and the reference images `hidden-edge-*`, drawn
  with 4 and 8 per cent). It is in per cent of a key's side, so that one value serves decks of 72 and 96 pixels, and at
  most 20; a change under a running node draws every surface again with the tiles it has, sending only keys whose image
  changes, and forgets the tiles drawn for the old edge
  (`a_hidden_edge_set_on_a_running_node_draws_every_key_again_inside_it`, through `Layers`, with one value in the
  managed layer). Weighed: a property the surface plugin reports per model, which is where a measured value belongs and
  which needs a value nobody has (the plugin contract would carry it beside the key's size); a setting per surface entry
  of the station, which ADR 0005 could not override with one value, because a list is replaced whole; pixels instead of
  per cent, which mean another share of a key on a 72- and a 96-pixel deck behind one setting; and an edge per side,
  which an off-centre device would need. On 2026-12-01 the owner's XL turned out off-centre (section 4); the shift was
  built for it instead (D16), and an edge per side stays the recorded alternative (D14).
- A station's `shift` (D14 and D16) moves only what the devices of the station's surfaces are sent, as the owner decided
  on 2026-12-01: the host renders the tile as before, with the hidden edge, and when it hands a key's image to a surface
  plugin it moves it by whole device pixels with `jukelet_render::Image::shifted`; what moves out of the key is cut and
  the strip that opens is the theme's background. The render profile, the render cache, the hashes, what
  `surface.screen` and the stream report and the image the API serves are the centred tile's, so the browser's copy of a
  surface is not moved (`the_device_gets_the_pixels_of_the_trial_and_the_api_the_centred_tile`). With an edge of 2 per
  cent and a shift of one pixel right and down a key of 96 pixels has a band of 3 pixels at the left and top and of 1 at
  the right and bottom, and the frame is whole (`a_hidden_edge_and_a_shift_together_keep_the_frame_whole`;
  `a_shifted_image_is_the_image_moved_with_a_strip_of_the_fill` for the extremes at 72, 96 and 144 pixels). What a key
  took is remembered as the hash of its rendered image and the shift, so a key is sent again only when one of them
  changes: a change of the shift sends every key of the station's surfaces again, the empty ones included, whose pixels
  do not change, and the same configuration applied again sends nothing
  (`a_shift_changed_on_a_running_node_resends_every_key_and_leaves_the_api_alone`, with each value overridden alone in
  the managed layer, on decks of 72 and 96 pixels). A picture that arrives late and a deck that comes back after it was
  unplugged are sent moved images too, and no change of the shift keeps anything more in memory
  (`many_shifts_keep_nothing_more`). The node has one station, so no other station's surfaces exist to be left alone.
  The shift is in pixels, not per cent, because the trial was about single pixels of one device, and at most 8 each way,
  a ninth of the smallest Stream Deck key. From commit 1217843 until the owner's decision it was part of the render
  profile; the pixels a device is sent for the same values are the same as then, which
  `the_device_gets_the_pixels_of_the_trial_and_the_api_the_centred_tile` checks against the profile's drawing, so the
  trial of section 4 holds.
- The browser's copy of a surface is the images the device has before the station's shift moves them (D16), served by
  their hashes, so it shows the hidden edge of the station as a band of background around every key, as the device does
  (`a_hidden_edge_set_on_a_running_node_draws_every_key_again_inside_it` decodes the served image). That follows ADR
  0022's "The WebUI shows the same rendered image, fetched by hash" and F-TILE-4; drawing the browser's copy without the
  edge would need a second image of every key. Whether a station setting is a reading of ADR 0022's render profile or a
  departure from it was put to the owner in D14, with the ADR's words; the station setting as the source of the
  hidden edge is decided as recommended by the owner's general sentence of 2026-12-01 (section 1), not by a separate
  acceptance of this point. The shift is not part of the render profile (D16), so no
  reading of ADR 0022 is asked for it.
- The busy indicator (requirements, section 2: "a starting indicator (hourglass) until sound is actually audible, with
  a timeout"; flow 1; ADR 0022's busy overlay of the tile description). Which presses: a press on a placement whose
  item the station's output is asked to play, from a deck or from a client of the API (`surface.press`); navigation,
  paging and widgets act at once and are never busy, and a press that only wakes a dimmed surface does nothing else.
  From when to when: from the press, in the same step, so that its first frame is the press feedback of
  NF-PERF-1, until the output reports that it plays or pauses the item. Once the item has been audible, a report
  that the output transitions (a stream that buffers, a Sonos speaker between the tracks of its queue) keeps the
  tiles and the API as they were, playing or paused, starts no timer and never leads the core to stop the output
  (`transitioning_after_it_was_audible_is_not_a_start_and_is_never_given_up`,
  `an_output_that_buffers_after_it_played_is_left_playing`). Until the review of B5 it made the tile busy again with
  a timer of its own, so a stream that buffered for 15 s was stopped; ADR 0014, which is proposed, has no way back
  from playing to starting, and the review asked for the shape that does not go beyond it. Showing the last audible
  state rather than the hourglass is chosen because an hourglass without a timer could stay for ever, which is the
  failure the timeout exists to prevent, and because Sonos reports `TRANSITIONING` between the tracks of a queue,
  which would flash it. A buffering that never ends is therefore not told to the household; stage C can treat it
  with what the outputs report (position that stops moving, C1; Sonos's events, C7 and C8). What ends a start
  besides: another item replacing it, the output leaving, the timeout, and a stop that a person asks for, which ends
  it at once and without a mark (the event `StartCancelled`;
  `a_stop_asked_for_while_starting_ends_the_start_without_a_mark`, `a_stop_while_starting_ends_the_start_quietly`):
  until the review of B5 such a start stayed busy, and 15 s later
  the timeout said that it did not play and sent a second stop. A stop of an item that the output made audible
  still waits for the output to say that it stopped. A second press on the item while
  it starts is dropped (flow 1); a press on another item replaces it, as before B5.
- The timeout (`jukelet_core::STARTING_TIMEOUT`, 15 s): Sonos made a radio stream audible after 2.4 s and a Spotify
  track after 3.6 s (ADR 0002, check 1), so 15 s leaves several times that before a household is told. At the timeout
  the request is over: the event `StartTimedOut`, `Stop` to the output so that the item does not start sounding later
  while the tile says it did not, the node's log (`the output '…' did not make '…' audible within 15 s; it was told to
  stop`), nothing playing in `playback.now-playing` and on the stream, and the item's tiles and the widget marked as
  failed (`Live::Failed`, drawn with the warning frame of a refused press), in words "did not play", until the next
  press anywhere or the next request. A refused press (an item the source does not have, an output that is not there, a
  form it cannot play) keeps its own state and words, "cannot be played": the first version of B5 gave both "did not
  play", and the review asked to keep the two apart, which costs one state of the tile and of the API (`refused`,
  `failed`). On the device the two look the same; whether a failed start gets a look of its own the owner left open on
  2026-12-01 (D15). The core keeps the given-up request (and one ended by a stop asked for while it started) until the
  output reports that it stopped it, another request is made or the output leaves, so that a real output which ignores
  the stop and becomes audible late can be dealt with: a report that it plays or holds the request paused is answered
  with `Stop` again and the event `PlaysAfterEnd`, which the node logs (`the output '…' plays '…', which Jukelet had
  ended; it was told to stop again`), at most three times a request (`STOPS_AFTER_END`), so that an output that answers
  a stop by playing makes no loop; the next report is logged once as no longer answered, and later ones are passed over,
  so that an output that keeps reporting does not fill the log (since the second round of the review of B5); and a stop
  asked for through the API reaches such an output while it stays attached. An output that leaves and comes back starts
  with nothing of Jukelet's, as before B5, so the record goes with it and a stop through the API then sends nothing:
  sending a stop to an output that plays nothing Jukelet knows of could stop what someone else started on it, which
  needs ADR 0014's foreign sessions (`an_ended_request_is_forgotten_when_its_output_leaves`). Meanwhile the API and the
  tiles say that nothing plays and that the item did not play: Jukelet considers the request over and is stopping it,
  and the log says that the output disagrees. Until the review of B5 the core forgot the request at the timeout, so a
  late start was neither seen nor stoppable (`a_late_start_of_an_ended_request_is_stopped_again_a_few_times`,
  `a_late_start_after_the_timeout_is_stopped_again_and_logged`). The core has no clock: it counts the `TimePassed` it is
  given, and says that it waits (`Core::waits`) while a start is under way, so that `jukeletd` hands it time then.
  Tested to the millisecond in `crates/jukelet-core/tests/busy.rs` and through the node, with an output that never
  reports and time in the program's steps of 20 ms, in `a_start_that_never_becomes_audible_is_given_up_and_reported`
  (`crates/jukelet-host/tests/node.rs`).
- A start that fails (added after the review of B5, which found that a start the output stopped before it was audible
  went back to idle without a word, while only a stalled one was reported): when the output reports that it stopped
  a request it never made audible, and nobody asked it to stop, the core marks the item's tiles and the widget as
  failed exactly as after the timeout and emits `StartFailed`, which is told apart from `StartTimedOut`. The node logs
  it with the output and the item, and with the plugin's reason when the request failed as it was handed over (the
  host turns a refused `play` into a report of stopped): `'…' did not play: the output '…' refused to play: …`, or
  `the output '…' stopped '…' before it was audible; it did not play`. A request that another press replaced is not
  current any more and its end is not recorded; a stop asked for ends a start without a mark (above)
  (`a_start_that_stops_before_it_is_audible_failed`, `a_start_that_the_output_stops_before_it_is_audible_did_not_play`,
  `an_output_that_refuses_or_goes_away_does_not_leave_a_tile_starting`).
- How it is drawn: an hourglass on a disc in the top left corner, placed and sized as a badge is, beside the
  half-strength frame a starting tile had before; the label stands low as on a tile with a badge, so the hourglass
  never covers it (`the_busy_indicator_does_not_cover_the_label`, reference images `busy-*` and `live-starting`,
  looked at in all three sizes). It is not animated: a starting tile changes when the start does and not with time,
  so a start costs a deck one image for the pressed key and one for each widget, and nothing while it waits. A
  spinner would cost an image a frame on every surface that shows the key; on the XL a key's image is about 2 ms of
  the node's thread (section 4: 32 keys in 64 to 76 ms). F-TILE-3's "loading" badge, which B4 left to this row, is
  taken to be this indicator, which ADR 0022 lists among the overlays and the core sets from the live state rather
  than as a badge; a badge in the top left corner would be covered by it, and the core sets none there.
- Choices of D15 that the documents leave open, decided by the owner on 2026-12-01 as recommended, with the alternatives
  weighed: one timeout for every output, until outputs say how long they take (a field of the plugin contract with C1,
  or of the output's settings), against a setting per output now that no output needs; a stop at the timeout, against
  leaving the request to start late, which would leave a tile saying "did not play" over sound; the mark until the next
  press, as a refused press has, against letting it fade by itself, which the core could now do and which would make it
  wait for time whenever a mark is shown; and a second press dropped only for the item that starts (flow 1, and the
  requirements' "a press of a button whose action is still running is dropped"), where ADR 0014, which is proposed,
  drops every play press for the output while it starts.
- Places where B5 differs from ADR 0014, which is proposed, and follows flow 1 of `architecture/flows.md`; the owner
  agreed to each on 2026-12-01 with D15, together with the four points of that row in section 1. ADR 0014 stays proposed
  and this decision does not edit it; whoever next edits ADR 0014 should bring it in line with these four points or ask
  the owner again. ADR 0014 (lines 53 and 54): "**Starting** lasts until the output reports that sound is audible;
  surfaces show the hourglass, and further play presses for the same output are dropped (PoC behaviour). A timeout ends
  the session with feedback." Its diagram leaves Starting only by "Starting --> Playing: output reports audible" and
  "Starting --> Ended: timeout or error". B5 drops only a second press on the item that starts (flow 1: "A second press
  on a tile whose play command is still starting is dropped"; the requirements: "a press of a button whose action is
  still running is dropped"); dropping every play press for the output is one condition in `Playback::play`. B5 ends a
  start when the output reports paused, which it takes as audible, and when a person asks for a stop (`StartCancelled`),
  neither of which the diagram has; holding a paused start to the timeout would stop a paused speaker after 15 s. A
  start that the output stops before it is audible is the diagram's "error", and B5's timeout its "timeout". Once
  audible, nothing goes back to Starting in B5, as in ADR 0014.
- A requirement on the plugin contract for stage C, found by the second round of the review of B5: re-stopping a
  request the core ended relies on an output tagging its reports with Jukelet's play number only for Jukelet's own
  requests. A plugin that tagged what someone else started on the device (a Sonos speaker playing from a phone, C7
  and C8) with the last play number it was given would have that person's playing stopped, up to three times. C1
  must state in the contract that a report names a play number only for the request it was handed, and the
  contract suite of E2 must test it. Done with E2: the contract states it and the output suite tests it.
- Reference images and the hidden edge: ADR 0022 says "Reference images exist per profile"; with `hidden-edge` from 0 to
  20 per cent there are 21 profiles for each size of key, and reference images exist for 0, 4 and 8 per cent. The
  property test `a_hidden_edge_moves_the_whole_tile_inside` holds for 1, 3 and 10 per cent at every size, and the
  reviewer rendered every value from 0 to 20 at 72, 96, 144 and 512 pixels; whether more stored images are wanted was
  put to the owner in D14 without a recommendation, and the owner left it open on 2026-12-01. The shift is not part of
  the render profile (D16) and adds no profiles; its pixels are checked by the tests of `Image::shifted`, and the stored
  images `shift-*` it had while it was in the profile were removed with it.
- Known look: while a tile is busy its label stands low as under an icon, so a label of three lines alone is cut to
  two with an ellipsis for the time of the start, and comes back whole when the item plays; the same holds for a
  badge (B4). The alternative is to keep a label alone where it is and draw the hourglass over the frame's corner,
  smaller than a badge, which the margin of 6 % leaves little room for.
- Not detected: a deck that loses its images while its handle survives, as a USB suspend and resume might do. Since
  B5 the node sends a key an image only when its hash changes, so such a deck heals key by key as tiles change,
  where before the next change on the page redrew all of it. Nothing was seen of it on the XL and it cannot be tested
  here. What would detect it: the plugin telling the host that a device was reset (the Stream Deck protocol has no
  report for it; a plugin could take a reopened handle or a read error that recovered as one) and the host
  forgetting what the keys took, as it does for a surface that leaves; or a full redraw at a wake from dimming.
- The tick: the program's loop calls `Node::advance` every 20 ms, and the node hands the core `TimePassed` every
  tenth of a second, only while the core waits: while a surface may dim (D-5) or a start is under way. A tick
  composes every tile of every surface and compares them with what each was sent; it sends nothing when nothing
  changed. Nothing in B5 changes with time alone (no elapsed time, no progress), so a widget on screen costs no
  image between changes of what plays.
- Only keys that differ are sent (ADR 0022: "surfaces receive only tiles whose hash changed"): the node keeps the
  hash of the image each key took and sends a key an image only when it differs, and again after a key refused one.
  Until B5 one changed tile sent the whole page, 32 images on the XL. The core still sends the host every tile of a
  surface whose tiles differ, and the API still says every key. What is tested to send only what changes: a press and
  each report of the output, on two decks of 72 and 96 pixels on different screens
  (`two_decks_of_different_sizes_are_sent_only_the_keys_that_change`), a tick while busy and while playing, a
  configuration that adds the widget, takes it off a screen or changes the placement that started what plays
  (`crates/jukelet-core/tests/widget.rs`, `crates/jukelet-host/tests/widget.rs`), the slot on every page of a screen
  that pages and the placement where a fixed variant puts it, a dimmed surface, which is sent the change without
  waking (`a_dimmed_surface_shows_the_widget_change_without_waking`), and a deck unplugged and plugged in again while
  something plays, which comes back to its screen (D7) with the widget showing it
  (`a_deck_that_comes_back_while_something_plays_shows_it`). The widget with a picture of the placement that was
  pressed is drawn through the image service and drawn again when the file changes
  (`the_now_playing_widget_shows_the_picture_of_what_was_pressed`); it never makes the service read a picture the
  configuration does not name, so B4's memory bound and D11's question are as they were.
- Left by B4's review and fixed in B5: a surface whose keys are not square or larger than `LARGEST_TILE` was logged
  at every change of what it would show; it is said once, and again after the surface left and came back.
- The API and the WebUI: a key's words name the widget, "now playing, Fireman Sam, playing", and while nothing plays say
  so after the label and icon a placement shows then, "now playing, nothing" in a slot and "Cisza, now playing, nothing"
  for a placement labelled "Cisza" (`an_idle_widget_says_that_nothing_plays`; until the review of B5 that read "now
  playing, Cisza", which is not true); a busy key says "starting" and a failed start "did not play". These words are
  B5's; the owner left their wording open on 2026-12-01 (D13). The first version of B5 did not change the API's types;
  the review added `failed` to the API's live state, and `schemas/*.json` and `api-types.ts` were regenerated with it.
  The WebUI marks a starting key with `aria-busy`, and the demo's configuration has the widget in a template slot at the
  bottom right, which the end-to-end tests read.
- Where the widget will need ADR 0014, which is proposed and on which nothing of B5 is built: which session a
  station's widget shows when a station has outputs with sessions of their own; an output group (Sonos groups,
  F-SES-7), whose session the widget of every member's station would show; a foreign session (S-22, F-SES-8), which
  the widget should show with the track the output reports and no owner badge, where the core now knows only what
  Jukelet started (invariant 10); the owner's badge and "another profile" for a private one (F-SES-6, S-14);
  a suspended session and "back to mine" (F-SES-5); the idle timeout of a paused session; and the drop of every play
  press for an output while it starts, which ADR 0014 proposes in place of B5's drop of a second press on one item.
- What stage C brings to the widget: position and duration from the outputs (C1), for the progress overlay of
  ADR 0022 and an elapsed time, at which point a redraw rate has to be chosen (a progress bar on a 96-pixel key
  changes a column every 1/80 of the item; once a second at most is the obvious bound, and it costs an image a
  second on every surface that shows it); metadata from outputs and sources (C1), with the station's name and the
  title from ICY for radio (C4) and the tags of files (C5), so that the widget can show the track rather than the
  placement; artwork from tags (C5) and from providers (D12) through the image service, whose memory D11 asks about;
  and per-output start times from Sonos's `TRANSITIONING` (C7, C8), for a timeout per output, and a way to tell a
  household about a stream that has buffered for too long after it played, which B5 leaves alone.
- Not built: a press action for the widget, the other widgets of F-ACT-6 and widgets of plugins (1.0), a mark of a
  refused press that fades by itself (a start that did not play fades since D18), a timeout per output, an animated
  indicator, progress and elapsed time, and words for assistive technology in the household's language (ADR 0024).
- Measured with `press_feedback` on an Apple M3 Pro (release build, 2026-11-30, 95th percentile, 32 keys), three runs
  of `origin/main` and of the branch interleaved, after earlier sets of three runs each: press feedback 0.023 to
  0.028 and 0.023 to 0.028 ms warm, 0.24 to 0.28 and 0.25 to 0.33 ms cold (the cold starting tile now draws the
  hourglass); screen transition 0.023 and 0.025 to 0.027 ms warm, 2.8 and 2.8 ms cold; transition to pictures 0.024
  to 0.029 and 0.024 to 0.026 ms warm, 8.3 to 11.5 and 8.3 to 8.9 ms cold; configuration apply 0.051 to 0.061 and
  0.052 to 0.062 ms warm, 0.19 to 0.20 and 0.17 to 0.19 ms cold. In the first sets a cold transition to pictures had
  a 95th percentile of 14.9 and, run again, 11.4 ms after B5, against 8.1 to 9.9 before; in the interleaved runs one
  run before B5 had 11.5 ms, so it is the noise of that row and not the change. New rows, in the seven runs after
  B5: from a press to the widget's image with the busy indicator, 0.005 to 0.006, 0.010 to 0.012 and 0.023 to 0.034
  ms on 6, 15 and 32 keys (0.062 ms on 32 in one run that was slower in every row); a tick of 0.1 s while a start is
  under way, which sends nothing, 0.001, 0.001 to 0.002 and 0.003 ms at the median on 6, 15 and 32 keys, about
  0.003 % of a core while something starts or a surface may dim, and nothing otherwise. The budgets are
  100, 300 and 500 ms and 2 % of a core idle on a Raspberry Pi 4, where nothing was measured.
- Not verified: nothing was run on a Stream Deck or a speaker in B5. How the hourglass and the hidden edge look on the
  XL was untried in B5 (the owner tried the edge and the shift on 2026-12-01, section 4); the timeout was tested with
  simulated outputs only, and no real output was made to stall; nothing was measured on a Raspberry Pi.
- Left by the review of B5 and not fixed: the subject of the commit on `main` "fix(core): show the pressed placement's
  look only while it plays the item" is 73 characters, one over the rule of `CLAUDE.md`, because history that was
  already pushed is not rewritten. Found on 2026-12-01 and left for the same reason: three earlier subjects on `main`
  over 72 characters, "feat(plugin-streamdeck): add the protocol of the 15-key and 32-key devices" (80e7121, 74),
  "feat(plugin-streamdeck): add the surface plugin on the system's HID layer" (fe28ff9, 73) and "fix(plugin-streamdeck):
  retry devices with patience and trust no failed listing" (90e3ed6, 79).

## 7. What is known about Sonos speakers

Observed on 2026-12-01 on the owner's IKEA SYMFONISK Bookshelf (model S33, software 98.0-82170),
from a MacBook on the same network, while building row C7:

- `GetPositionInfo` names a radio station's track as `x-rincon-mp3radio://http://…`, not as the URI it was handed
  (`x-rincon-mp3radio://…`); `GetMediaInfo` gives that URI back. The plugin therefore tells its own request from
  another by `GetMediaInfo`.
- A speaker that cannot open a stream answers `Play` with UPnP error 701, or takes `Play` and stays `STOPPED`. Radio
  Paradise's `aac-320` answered with HTTP 403 "Too many clients connected" that day and its `mp3-128` did not start;
  Radio 357 (`http://stream.rcs.revma.com/an1ugyygzk8uv`) was transitioning for about two seconds and then played.
- A plain HTTP URL of a live stream given as a track is refused with UPnP error 714; as `x-rincon-mp3radio:` it plays.
- On 2026-12-01, `jukeletd run --media 0.0.0.0:7880` with the radio source played Radio 357 from radio-browser's
  directory, an HTTPS stream of AAC, on the reference speaker through the stream proxy (C3b): the speaker was handed the
  node's address under `/media/` and reported playing 2 s after the press; Radio Paradise, a station of the
  configuration over plain HTTP, was handed to it directly and played 2 s after its press. The speaker was stopped
  and left at the volume it had, 26. Whether it was heard was not asked.
- On 2026-12-01, with a key of `playback.play-pause` (C9), a story from the PoC's folder served by the media listener
  on the reference speaker was paused with `Pause` and went on with `Play`, each reported within half a second of the
  press; a press with nothing playing was refused. The speaker was stopped and left at its volume, 26.
- The SSDP search sent by the test program failed with "No route to host" on that Mac, which also has a VPN interface
  with a route for 239.255.255.250, while the same search from Python found the speaker. With `hosts` the speaker was
  found. Why the program's search fails there (the route, or macOS's permission for the local network) is not known.
- `GetZoneGroupState` takes no `InstanceID`, unlike the renderer's services; the speaker, alone in its group, named
  itself as its coordinator.
- The output suite (`plugins/sonos/tests/speaker.rs`) passed with Radio 357, also after the groups were read. The
  speaker was left stopped. Its volume was 22 before the runs and 26 after them; the plugin of C7 does not set the
  volume, and the speaker had been playing through AirPlay before.
- Row C8, the same day: a subscription to `RenderingControl` was granted for 1800 s and its first event, with the
  volume, reached a listener on the Mac within a second. While a radio station started, the speaker said
  `ZPSTR_CONNECTING` and then `ZPSTR_BUFFERING` in `streamContent`, and gave as the track's title the last part of the
  station's address (with its query); once it played, `streamContent` was `Wayne Johnson Trio - Kite Music`. The output
  suite with volume passed: 26 became 21 and 26 again, each reported from the speaker.
- Row C2, the same day: `jukeletd run` with the owner's XL, the output `sonos` and a screen of two volume keys (-5 and
  +5) under a ceiling of 35. Four presses on "louder" sent through the API at once took the speaker from 26 to 35, a
  fifth changed nothing, and two presses on "quieter" gave 30 and 25. The volume was put back to 26 afterwards.
- Row C3, the same day: `jukeletd run --media 0.0.0.0:7879`, named to the speaker as `<the Mac>:7879`, with
  `local-files` over the PoC's stories and a virtual surface (the deck was held by another session): a press through
  the API handed the speaker `http://<the Mac>:7879/media/<name>.mp3`; it played at once and was reported stopped
  18.2 s later, at the end of the 17 s file.
- After E2, on 2026-12-01, the output suite on the reference speaker with Radio 357 failed at its pause: the speaker
  answers `Pause` on a radio station (`x-rincon-mp3radio:`) by going `STOPPED` at once, keeping the URI, and `Play`
  opens the stream again (seen from Python: `STOPPED` within half a second and for six seconds after, then
  `TRANSITIONING` for two seconds and `PLAYING`). The plugin took that for the end of the request, so the key of
  play and pause (C9, tried on a file) could not go on with a station. The plugin now keeps such a stop of a
  station that has played and that it paused as a pause, also when one or two answers after the change still say the
  old state, and the test network stops a station on `Pause` as the speaker does. With that, and
  with `JUKELET_SONOS_OTHER_STREAM` (FIP, `http://icecast.radiofrance.fr/fip-midfi.mp3`) handed to the speaker by the
  test as a second control point, the whole suite passed, the takeover included: request 4 was reported `stopped`
  once and nothing of FIP. Radio Paradise's `mp3-192` could not stand in for someone else: the speaker answered
  `Play` with UPnP error 701, and the server answered 403 "Too many clients connected". The speaker was left stopped
  at its volume, 26. A station stopped by someone else while Jukelet has it paused is still taken for paused.
- Row F1, the exit criterion shown by hand, on 2026-12-03, with the owner's leave and the owner at the deck. A
  release build of `main` at `2b3a92e` on the owner's MacBook, `jukeletd run --media 0.0.0.0:7879` with a
  configuration of one station: the owner's Stream Deck XL (2022), the output `sonos/<speaker>` (found through `hosts`),
  a key for a story of the PoC's folder (`local-files`) and one for Radio 357 (`radio`, a station of the
  configuration). The speaker's state was read from Python every half second beside the node. A press on the story
  at 11:11:27 had the speaker play `http://<the Mac>:7879/media/<name>.mp3` within the half second of the
  reading; a press on the radio at 11:11:53 had it `TRANSITIONING` on `x-rincon-mp3radio://…` and `PLAYING`
  2.7 s later; the owner heard both. While the radio played, the owner unplugged the deck's cable for about ten
  seconds and plugged it in again: the node said the deck was gone and then in use, kept running and kept the radio
  playing, and the tiles were back within about 1.5 s by the owner's eye; a press on the story at 11:12:39 played it
  again. What the run does not show: the times of the deck's leaving and return come from the owner, as the node's
  log has no times; the deck was the only surface, and nothing was tried on a deck of 15 keys or on Linux, where
  the node cannot open the deck without a decision of D3. Two things seen on the way: a freshly built `jukeletd`
  was answered "No route to host" by the speaker until the owner allowed it the local network in macOS's privacy
  settings, while Python and `nc` on the same Mac reached the speaker, so that permission is given per program; and
  once after that, the node's reading of the speaker's state failed with "No route to host" a single time, without
  an effect on what played. The speaker was stopped afterwards and left at the volume it had before the run, 2; it
  had been playing the Mac's sound through AirPlay, which the run took over.

## 8. What is known about the node's own audio output

- On 2026-12-01, `jukeletd run` with a station of the owner's Stream Deck XL, the source `local-files` over the PoC's
  folder of stories and the output `local-output` at 25 per cent played an MP3 story on the MacBook's own output from
  a press sent through the API (`surface.press`); the API said it played, and the owner heard it. A key pressed on the
  deck itself was offered to the owner and not reported back. Nothing was tried on Linux or a Raspberry Pi.
- On 2026-12-01, a key of `playback.play-pause` (C9) paused a story on the MacBook's own output at 20 per cent and
  went on with it, each reported at once: the sound device holds what it was handed. Whether it was heard was not
  asked.
- The same day, Radio Paradise's MP3 stream on the MacBook's own output at 15 per cent was paused for 20 s and went on:
  the stream is closed on pause and opened again, and it played on afterwards.
