# Jukelet

Jukelet is an open-source, local-first home jukebox controlled by physical buttons and cards. A Stream Deck or a
row of arcade buttons shows pictures; pressing one plays a story, an album or a radio station on the speakers the
home already has. A browser and AI agents manage the same device.

## Status

The specification and the architecture are written, and milestone M0 of the [roadmap](docs/roadmap.md) is being
built: a walking skeleton with simulated devices. Nothing here can be installed for a household yet.

What runs today is the demo: a node with a virtual control surface, a simulated output and a few generated
tunes, started with one command after cloning. It needs no account, no device and no network.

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
