# Jukelet

Jukelet is an open-source, local-first home jukebox controlled by physical buttons and cards. A Stream Deck or a
row of arcade buttons shows pictures; pressing one plays a story, an album or a radio station on the speakers the
home already has. A browser and AI agents manage the same device.

The project's website is [jukelet.org](https://jukelet.org).

## Status

Milestones M0, 0.1 and 0.2 of the [roadmap](docs/roadmap.md) are built. The code of 0.3 (rules and voice) is
built too; its run by hand on the project's devices is still to come. 0.4 (services and exploration) is under way,
and its first parts of Spotify are merged: an account signed in through the command line, and its items played on
Sonos speakers through the speaker's own Spotify service. [`docs/plan-0.3.md`](docs/plan-0.3.md) and
[`docs/plan-0.4.md`](docs/plan-0.4.md) say what of each is done. There is no release yet: Jukelet is built from
source, for people who want to try it or help to build it, not yet for a household that wants a finished device.

What a node does today:

- shows tiles on a Stream Deck with 15 or 32 keys, and the same surface in a browser;
- plays on Sonos speakers and on the sound device of the machine it runs on;
- plays local files, internet radio (configured stations and the radio-browser directory) and podcasts;
- keeps profiles for the people of a household, series that continue where they stopped, favourites, gestures
  and collections;
- follows rules: daily limits by count or by time with a grace period, quiet hours, a volume ceiling by time of
  day, a sleep timer that fades out, schedules and modes, built from templates or written by hand;
- runs scenes and HTTP actions, and takes incoming webhooks from the local network;
- speaks: announcements over what plays and "what's this song?", through a speech engine the household chooses
  (Jukelet bundles none);
- explores: the radio directory and configured trees browsed on the keys, letter search, and an item pinned to a
  key from its menu on a long press;
- reads its configuration from YAML files and applies an edit while it runs.

[CONTRIBUTING.md](CONTRIBUTING.md) says how to run a node with these devices, and
[`docs/install.md`](docs/install.md) how to install one on a Raspberry Pi or another Linux machine, started at boot.

## Try it

The home page of [jukelet.org](https://jukelet.org) runs a node in the visitor's browser, compiled to WebAssembly
([ADR 0037](docs/adr/0037-demo-node-in-the-browser.md)): press its keys and hear its tunes, with nothing to
install.

The same demo runs from a clone: a node with a virtual control surface, a simulated output and a few generated
tunes, started with one command. It needs no account, no device and no network.

```sh
cargo demo
```

It prints its address. Open it in a browser on the same machine: the page shows the virtual control surface,
and a press on a tile plays its tune. The page is built separately, once, with `npm ci && npm run build` in
`webui/`.

## Where to read

- [`docs/README.md`](docs/README.md) is the entry point to the documents and gives their reading order.
- [`docs/vision.md`](docs/vision.md) says what Jukelet is for and what it is not.
- [`docs/requirements.md`](docs/requirements.md) is the specification; [`docs/adr/`](docs/adr/README.md) holds the
  architecture decisions.

## Repository layout

The layout is decided in [ADR 0019](docs/adr/0019-repository-structure.md) and the crates in
[ADR 0003](docs/adr/0003-core-split-for-portability.md). The core is written in Rust, `no_std` and without I/O, so
that the same code runs on Linux, macOS, Windows and, after 1.0, on ESP32. `spikes/` holds throwaway checks made
for ADR 0002; it is evidence, not a base to build on.

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) explains how to build, test and send a change. Everyone taking part follows the
[Code of Conduct](CODE_OF_CONDUCT.md). [GOVERNANCE.md](GOVERNANCE.md) says how decisions are made and
[MAINTAINERS.md](MAINTAINERS.md) who makes them.

Report a vulnerability privately, as [SECURITY.md](SECURITY.md) describes, and not in a public issue.

## Licence

Code is licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. The
documentation in `docs/` is licensed under [CC BY 4.0](docs/LICENSE.md). The reasons are in
[ADR 0026](docs/adr/0026-licence.md).
