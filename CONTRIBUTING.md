# Contributing to Jukelet

Thank you for considering a contribution. This file says how to build and test the project and what a change must
look like to be merged. By taking part you agree to follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## Before you start

- [`docs/README.md`](docs/README.md) lists the project documents in reading order.
- [`docs/requirements.md`](docs/requirements.md) is the specification. Refer to requirements by their identifier
  (for example F-ACT-15 or NF-SEC-8) in issues, commits and tests.
- Decisions are recorded as ADRs in [`docs/adr/`](docs/adr/README.md). Code follows the accepted ones. An accepted
  ADR is changed by writing a new ADR, not by editing the old one.
- For anything larger than a small fix, open an issue first, so that the direction is agreed before the work is
  done. [GOVERNANCE.md](GOVERNANCE.md) says who decides.

No device, account or service is needed to contribute: tests run against simulators
([test strategy](docs/architecture/test-strategy.md)).

## Building and testing

Install Rust with [rustup](https://rustup.rs). The toolchain version, its components and the RISC-V target are
pinned in `rust-toolchain.toml` and installed by `rustup toolchain install` in the repository root.

A pull request must pass the same checks as CI (`.github/workflows/ci.yml`):

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo deny --all-features check
cargo check --target riscv32imafc-unknown-none-elf \
  -p jukelet-domain -p jukelet-core -p jukelet-render -p jukelet-api -p jukelet-plugin-api -p jukelet-firmware
```

The WebUI is in `webui/` and needs [Node.js](https://nodejs.org) 22.12 or later:

```sh
cd webui
npm ci
npm run check
npm test
npm run build
```

The page's types of the API are generated. After a change to `crates/jukelet-api`, regenerate the published
documents and then the types, and commit both with the change:

```sh
JUKELET_UPDATE_SCHEMAS=1 cargo test -p jukelet-api --test documents
(cd webui && npm run api)
```

The reference page of the MCP tools, `docs/reference/mcp-tools.md`, is generated from the API's operations and from
what an assistant is offered (`crates/jukelet-host/src/mcp/catalogue.rs`). After a change to either, write it again and
commit it with the change:

```sh
JUKELET_UPDATE_MCP_TOOLS=1 cargo test -p jukelet-host --lib page_of_the_tools
```

The pictures of the WebUI in the documentation, as `docs/use/needs-attention.png`, are made by its end-to-end tests
in English, UTC and the light theme. After a change to what one shows, make them again, look at them, and commit them
with the change; CI does not compare them, as browsers draw text a little differently on each system:

```sh
(cd webui && JUKELET_UPDATE_SCREENS=1 npm run e2e)
```

The JSON Schema of the configuration, `schemas/config.json`, is generated from the types in `crates/jukelet-core`
that a configuration document is read into, with the core's feature `schema`, and so are the schemas made from it:
`config-layer.json`, of one document of a layer, and `pack.json`, of a content pack's documents; `pack-manifest.json`
is generated from the type a pack's manifest is read into. After a change to them, regenerate the four files and
commit them with the change:

```sh
JUKELET_UPDATE_SCHEMAS=1 cargo test -p jukelet-core --features schema --test schema
```

The node and `jukelet` compile the file in (`jukelet_host::config::schema`) and answer it to `config.schema`, so a
build after the change carries the new schema only once the file is regenerated. The descriptions in it are the doc
comments of those types and their fields, so these comments are written for a
person who writes configuration; a note for developers goes into a `//` comment beside them. A text the core reads
with a grammar, a number it holds to a range and a value it takes without a field belong in the schema too: the
pattern as a constant beside its reader, the range and the default from the constants `validate` checks with, given
to the field with `schemars(regex(pattern = …))`, `schemars(range(…))` or `schemars(extend("default" = …))`. The tests
in `crates/jukelet-host/tests/config_schema.rs` feed the same values to the node and to the schema; add the field to
them. Those in `crates/jukelet-host/tests/layer_schema.rs` feed documents of a layer and of a pack to the node, to
`jukelet pack check` and to the schemas made from it.

Each plugin declares the JSON Schema of the settings of its instances: generated from the type it reads them into
(`SettingsDocument`, read with `jukelet_plugin_api::settings::read`, which refuses a setting the plugin does not
have), with the plugin's feature `schema`, and kept as a file of its crate, `schema/<plugin>.json`, which the crate
offers as text and `jukeletd` hands the node (`Plugins::declared_settings`). The node puts them into its answer to
`config.schema`. A setting that grants access is marked `writeOnly`. After a change to such a type, regenerate the
files and commit them with the change; `jukelet_sdk::settings` holds the tests that keep them in step and that feed
the same settings to the plugin and to its schema:

```sh
JUKELET_UPDATE_SCHEMAS=1 cargo test --workspace --test settings
```

`cargo test -p jukeletd --test power_cut` kills a running node with SIGKILL at random moments during playback and
checks that its state database opens and lost at most one interval of progress (NF-REL-2); it prints its seed,
which `JUKELET_POWER_CUT_SEED` sets again. On Linux CI runs it a second time with the state on
[LazyFS](https://github.com/dsrhaslab/lazyfs), a FUSE file system that drops what was not synced when it is told
to, as a power cut does; the job in `ci.yml` shows how LazyFS is built and mounted, and the environment variables
that point the test at it (`JUKELET_POWER_CUT_STATE`, `JUKELET_POWER_CUT_FIFO`, `JUKELET_POWER_CUT_DONE`).

`npm run e2e` starts the demo and drives its page in a real browser, from a press on a tile to the sound in the
page; before its first run, fetch the browser with `npx playwright install chromium`.

`npm run build` writes the pages to `webui/dist`, where the demo finds them. A program that is to run elsewhere
carries its pages inside itself: build the pages first and then the program with `JUKELET_EMBED_PAGES=1`.
While working on a page, run
`cargo demo` in one terminal and `npm run dev` in another: the development server shows changes at once and
passes requests for the API on to the demo.

`cargo demo` starts a node with simulated devices and generated sound on this machine and prints the address of
its API; it is the quickest way to see a change at work.
`cargo demo --made-up-service` adds a Spotify source whose service the program answers for itself, so that
the page's sign-in of an account can be tried without an account or a network. Nothing serves the made-up service's
sign-in page, `https://accounts.example/authorize`: `webui/e2e/accounts.spec.ts` answers it in the browser, and so
does whoever tries it by hand, by opening `/accounts/finish?code=made-up&state=<the state of that address>` on the
demo.

`cargo run -p jukeletd -- run <file>` starts a node with the configuration in a file and the devices attached to this
machine. A folder in place of the file is read as every `*.yaml` and `*.yml` file in and below it. `--state <folder>`
names where the node keeps what it writes itself: `packs`, and `state.db`, the SQLite database of the state the node
keeps (ADR 0006); without it the node keeps its state in memory. A change made through the API is written into the
configuration's own documents in place, keeping their comments, and kept as a step of their history in `.jukelet/`
beside them (ADR 0044; "Layers as built" in `docs/config-schema.md`, section 10). The `managed.yaml` of an earlier
version, in the state folder or named with `--managed <file>`, is written into the documents at the start and
removed. `jukeletd pin <profile> --state <folder>` reads a PIN of four digits from standard input,
without showing it when that is a terminal, and keeps its Argon2id hash in `identity.json` in that folder, readable by
its owner only, for a profile whose configuration says `switch: { pin: required }`; `--clear` takes it away.
`jukeletd user password <name> --state <folder>` gives a user of the node a new password, read the same way (asked
twice on a terminal) and kept as a hash beside the PINs: the way back to a lost password, the administrator's too, for
whoever can log in to the machine, and the only one; a running node takes it at once.
`jukeletd backup --state <folder> --to <file>` copies `state.db`, also while a node runs on the folder, whole as it was
at one moment, and `--identity <file>` copies `identity.json` into a file readable by its owner only.
Nothing else of the folder is copied: `packs` is configuration, so copy it as files with the configuration and its
history in `.jukelet/`; the cache and `speech` are made again. `jukeletd restore --state <folder> --from <file>` (and
`--identity <file>`) checks the copies and puts them back; it is refused while a node runs on the folder, which the node
holds through the lock of `state.lock`, and where that file cannot be locked (NFS without its lock manager), where a
node runs without the lock and says so. Before it puts the state database back, it deletes again in the copy each
deletion of history that the audit trail of the database it replaces notes and the copy's does not
(`jukelet_host::history::redo` says how it tells them apart).
`jukeletd export --state <folder> --to <file>` writes every collection and
journal of `state.db` as JSON, also while a node runs, as they were at one moment, with the version of the schema and
of the format, into a file readable by its owner only; it holds no identity data and no secret. The format is
described in `crates/jukelet-host/src/export.rs`. A backup and an export are copies: what a person deletes from the
state afterwards stays in them, so whoever deletes a history deletes the older backups and exports too. A node with
`--state` takes its own snapshots of `state.db` into `backups/` there, one a day and the newest seven kept, replaces
them after a deletion that owes it, and replaces a database that it finds damaged when it starts with the newest whole
one; `crates/jukeletd/src/snapshots.rs` says how.
`jukeletd query <name> [<key>=<value> …] [--node <address>:<port>]` asks a running node's API one of its queries and
prints the answer as JSON, as `jukeletd query station.blocked station=living-room` or
`jukeletd query screen.users screen=stories`. While the node runs, an edit to
these files is applied within about a second, without a restart; an edit that is not valid is reported on standard
error with its file and line, one that the node cannot apply with its reason, and neither changes anything. A new
document is noticed within about ten seconds. A placement's icon
may be a PNG or JPEG file, named relative to the folder of the configuration (`icon: { file: tiles/sam.png }`); a
picture that cannot be shown is reported on standard error, and one that changes on disk is shown within about five
seconds. A surface with `plugin: streamdeck` is every Stream Deck with 15 or 32 keys that is attached, also one that is
plugged in later; each is named by its serial number in lower case. `brightness: 60` on the station sets how bright its
surfaces are, in per cent, and `dim: { after-inactivity: 2m, to: 5 }` dims them when nobody presses them; the first
press on a dimmed surface only wakes it. A deck keeps the brightness it was last given after the program ends.
`hidden-edge: 3` on the station draws every tile 3 per cent of a key's side in from each edge, for a device whose window
covers the edge of its keys; none is hidden without it. `shift: { right: 1, down: 1 }` on the station moves the image
each device is sent for a key one pixel right and down (from -8 to 8 each, negative for left and up), for a device whose
image is off-centre against its key windows; it applies after the hidden edge, what moves out of the key is cut and the
strip that opens is the tile's background, so a shift larger than the hidden edge cuts the tile on the side it moves
towards. The browser's copy of a surface is not moved. Close the vendor's Stream Deck program first: it holds the
device. On Linux the program needs the right to open the device's `hidraw` node, which the rule
`packaging/linux/60-jukelet-streamdeck.rules` gives to the group `plugdev` (`docs/install.md`).
An output with `plugin: local-output` plays on this machine's default sound device: one device, `speaker`, so a
station plays on it with `output: <output>/speaker`; `settings: { volume: 25 }` sets the volume it starts at (30
without it). It plays local files and plain HTTP streams, and says what a radio station names in its stream. On Linux
the build needs the ALSA headers (`sudo apt-get install libasound2-dev` on Debian and Ubuntu).
A placement or a template's slot with `action: volume.step` and `with: { by: 5 }` (or `-5`) steps the volume of the
station's output; `volume: { max: 45 }` on the station's default profile is the highest the keys go.
A network speaker fetches a local file from the node, so start such a node with `--media 0.0.0.0:7879`: a second
listener, on the local network, that serves the files the node hands to outputs and nothing else, to senders of the
local network only. The API stays on this machine. With `0.0.0.0` the node names itself to speakers by the first
private IPv4 address of its interfaces; on a machine with several, or with a full-tunnel VPN, name the address
(`--media 192.168.1.10:7879`). With `0.0.0.0` the address is found each time the node hands a speaker a file, so a
node started before the network gave the machine an address starts all the same, and one whose address changed
hands out the new one.
In the same way `--hooks 0.0.0.0:7880` takes incoming webhooks from the local network, `POST /hooks/<token>` and
nothing else; `jukeletd hook <name> --state <folder>` makes a token, and a rule with `when: { webhook: <name> }`
fires when it is called (`docs/config-schema.md`, "Incoming webhooks as built").
The program's log is standard error (NF-OBS-2). Each line starts with the local date and time to the millisecond and
the offset (`2026-12-08T14:03:07.412+01:00`); under systemd, which keeps the time itself, no time is written
(`journalctl -o short-iso-precise` shows the journal's with the date). `--log-time on` or
`--log-time off` decides it either way. Each press is followed a line a step: its key and what the key showed, what
the node decided, what the output was handed and whether it took it, and what the output said of the request after,
also when what it says is of a request that is no longer its own. `--detailed-log` adds each key going down and up,
each position an output reports, each request of the `--media` listener with its range and the bytes it was sent,
and each command sent to a Sonos speaker or a Spotify Connect device with its answer and each change seen when
asking it, named by the device's word (and a speaker's address, but never a Spotify account) and with the time it
happened, which can be seconds before the line's own time
(`jukeletd run home.yaml --detailed-log`; under systemd, on the line `ExecStart`). The detailed level writes about a
line a second for each output that plays, and the program does not rotate a file its standard error goes to. No line
holds the part of an address that grants access to it: the name and password before its host, its query, and a
segment of its path that looks like a token are left out or cut; a token of another shape, or one written outside an
address, is not recognised (row F5 of `docs/plan-0.4.md`). A key of a PIN's screen is named by its surface only. The
commands run by hand (`pin`, `hook`, `secret`, `query`) write to the terminal, without a time and outside the log.
An output with `plugin: sonos` is every Sonos speaker on the local network, each named by its room as a word
(`Pokój Mii` is `pokoj-mii`), so a station plays on it with `output: <output>/<room>`. Speakers are searched for every
minute; `settings: { hosts: [192.168.1.20] }` adds addresses for a network or a machine where the search finds none.
A speaker plays plain HTTP streams; a live one as a radio station. The plugin listens for the speakers' events on a
port the system chooses, so a firewall on the node must let the speakers reach it; without events it asks them. The
output suite runs on a real speaker by hand, as `plugins/sonos/tests/speaker.rs` says; it makes sound.

`cargo run -p jukelet -- config check <file or folder> [--packs <folder>]` reads a configuration as a node would
and says whether it is valid, with the file and line of every problem; `config show` prints what the layers merge
to (`--origins` adds where each value is written), `config diff` lists what the household's documents override of
the packs and the defaults, `pack check
<folder>` reads a content pack and says whether it could be imported, and `status` asks a running node what it has.
`cargo run -p jukelet` alone prints the usage.

`cargo run -p jukelet-poc-migration -- <config.yaml> --out <folder> --sonos <device>` turns the configuration of
the proof of concept, the program the reference household ran before Jukelet, into documents of the layer `files`
(C-16). It is repository tooling for that one household and is not released; `--help` lists its options, and
[section 9 of the configuration schema](docs/config-schema.md) says what becomes what. Its tests use a made-up
configuration (`tools/poc-migration/tests/fixtures/config.yaml`) and compare what it writes with the files beside
it, which `JUKELET_UPDATE_EXPECTED=1 cargo test -p jukelet-poc-migration` writes again after a change of the mapping.
It reads what it wrote with the code of `jukelet config check` before it puts a file in its place, which is why it
depends on `jukelet-host`; nothing depends on it. Nothing of a real household's configuration belongs in the
repository.

`cargo deny` needs [cargo-deny](https://github.com/EmbarkStudios/cargo-deny). CI also builds the portable crates
for `xtensa-esp32s3-none-elf`, which needs Espressif's compiler (installed with
[espup](https://github.com/esp-rs/espup)); running that check locally is optional.

The documents in `docs/` are also a website, built with [mdBook](https://rust-lang.github.io/mdBook/) 0.5.4:

```sh
mdbook serve docs
python3 tools/check-docs-site.py
```

`docs/SUMMARY.md` is its table of contents. A new document is added there; the check fails for a document that
is not listed and for a link between pages that leads nowhere.

### Try the panel from a phone

With the WebUI built, run `cargo demo --lan --dir ../panel-demo --port 7917` on a trusted home network.
Use a new folder. The demo creates a configuration with simulated devices and keeps its history and accounts.
Open the computer's local network address on port 7917 from your phone. Use the setup code from the terminal.
To reopen the same demo, run
`cargo run -p jukeletd -- run ../panel-demo/demo.yaml --state ../panel-demo/state --port 7917`.

## Rules for code

- The portable crates (`jukelet-domain`, `jukelet-core`, `jukelet-render`, `jukelet-api`, `jukelet-plugin-api`)
  are `no_std` with `alloc`, do no I/O and depend on each other only as the table in
  [ADR 0003](docs/adr/0003-core-split-for-portability.md) allows. So is the protocol part of a plugin
  (`jukelet-plugin-<name>-protocol`), which only its own plugin and the firmware may depend on.
- A linked dependency must have a licence compatible with both MIT and Apache-2.0. MPL-2.0 is allowed per
  dependency and listed in `deny.toml`; GPL and AGPL code is never linked
  ([ADR 0026](docs/adr/0026-licence.md)). A pull request that adds a dependency with a licence not yet in
  `deny.toml` adds the licence there and says why it is compatible.
- Tests follow the [test strategy](docs/architecture/test-strategy.md). A scenario test is named after its
  scenario (`S-14`).
- A plugin says its kind in the first words of its crate's description (`Jukelet output plugin: …`) and runs the
  contract suite of that kind from the SDK (`jukelet_sdk::output::check`) in a test of its own that is not ignored;
  `tools/boundary-check` fails for a plugin that does not. No core crate (the portable crates, the host, the
  command line, the SDK, its simulators and the firmware) names an output; `jukeletd`, which links the plugins,
  may (the exit criterion of milestone 0.1). The same check fails for a core crate that does.
- `jukeletd` links the Spotify source and the Spotify Connect output through its feature `spotify`, on by default;
  `cargo build -p jukeletd --no-default-features` leaves them out, and such a node refuses a configuration that names
  them (D168 of `docs/plan-0.4.md`). CI lints both builds and tests the plugins of the one without.
- A claim about performance comes with a measurement
  ([performance budgets](docs/architecture/performance-budgets.md)).
  `cargo bench -p jukelet-host --bench press_feedback` measures press feedback, command accept, the screen
  transition, the now-playing widget with the tick that hands the node time, and configuration apply on the node.
- Code, comments and documents are in English. Lines in Markdown wrap at 120 characters.

## Commits

- [Conventional Commits 1.0](https://www.conventionalcommits.org/en/v1.0.0/): `<type>(<scope>): <description>`,
  in English, imperative, without a trailing period, at most 72 characters. The scope is the top-level area:
  `core`, `domain`, `render`, `api`, `host`, `webui`, `sdk`, `docs`, `plugin-sonos` and so on
  ([ADR 0019](docs/adr/0019-repository-structure.md)). Releases and the changelog are generated from these lines.
- The body explains why the change is made.
- One commit is one logical change. Pull requests are merged by rebase, so every commit lands on `main` as you
  wrote it, and each one should build and pass the checks.
- A pull request whose later commits only fix its earlier ones ("address review", "fix typo") may be squashed
  into one commit instead. Its title then becomes the line of that commit and of the changelog, so the title
  follows Conventional Commits too, and the commit keeps the `Signed-off-by` lines of the squashed commits. You
  need not rewrite your commits for this; the maintainer who merges chooses.
- Do not add tool attribution to commits or pull requests. You answer for what you submit, whichever tools helped
  to write it.

## Sign-off

Contributions are accepted under the project's licences: code under `MIT OR Apache-2.0`, documentation under
CC BY 4.0. There is no contributor licence agreement. Instead, every commit carries a sign-off that certifies the
[Developer Certificate of Origin 1.1](https://developercertificate.org):

```
Signed-off-by: Your Name <your.address@example.org>
```

`git commit -s` adds the line from your Git identity. Use your real name.

The first 58 commits on `main`, from `c361459` to `4be4307`, were made on 2026-11-29 by the project's owner before
this rule and carry no sign-off. They are the owner's own work and are licensed like the rest of the repository.

## Pull requests

1. Branch from `main`; do not build on another unmerged branch.
2. Keep the pull request small and about one thing. Say what it changes, why, what you verified and how, and what
   you did not verify.
3. A change to the renderer includes the regenerated reference images, so that the review shows the old and the
   new picture: `JUKELET_UPDATE_REFERENCES=1 cargo test -p jukelet-render --test reference`. When the test
   fails, the images it compared are in `target/reference-differences/`, and CI uploads them.
4. A maintainer reviews and merges. Only maintainers merge.

## Reporting bugs and proposing features

Use the issue templates. Report vulnerabilities privately, as [SECURITY.md](SECURITY.md) describes.
