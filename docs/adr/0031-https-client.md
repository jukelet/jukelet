# 0031. The node's HTTPS client

- Status: accepted (2026-12-01, by the project owner)
- Date: 2026-12-01
- Requirements: A-6, F-SRC-3, F-OUT-0, NF-PLAT-1; ADR 0015; decision D17 of [`plan-0.1.md`][plan-0.1]

## Context and problem statement

Milestone 0.1 needs the node to fetch from the internet over HTTPS: the stream proxy of ADR 0015 (row C3b of the plan)
opens HTTPS streams for outputs that fetch plain HTTP only, such as Sonos speakers and the node's own audio output
(ADR 0030), and the radio source (row C4) reads a directory of stations. Remote images (D12) will use the same client.
Until now the node had no HTTP client and no TLS; each output that fetches streams has its own plain HTTP reader.

The client sits in the host, in the node's process, on threads of its own (the stream proxy) or of a plugin (a
source). It must build for the platforms of ADR 0025 without a C library of the system, and its licences must be
compatible with MIT and Apache-2.0 (ADR 0026).

On 2026-12-01 the owner chose rustls with the ring provider for TLS (D17), as the plan recommended.

## Decision drivers

- No system TLS library to link or to find at run time: the node is one binary on a Raspberry Pi as on macOS.
- Blocking and small: the proxy and the sources read on threads; the async server does not need an async client.
- The system's trusted certificates, so that the household's administrator decides whom the node trusts, as for every
  other program on the machine.
- Few crates, each permissive.

## Considered options

1. **ureq 3 with rustls and ring**, the system's certificates read with rustls-native-certs.
2. ureq 3 with native-tls: OpenSSL on Linux, the platform's TLS elsewhere.
3. reqwest on the node's tokio runtime.
4. rustls with aws-lc-rs instead of ring.

## Decision outcome

Option 1: `ureq` 3.5 without its default features, with `rustls-no-provider`; `rustls` 0.23 with the provider of
`ring`; the certificates of the system's store read once with `rustls-native-certs` 0.8. ureq's bundled roots
(`webpki-roots`, a list of Mozilla's under the CDLA-Permissive-2.0 licence) are not linked: a system without
certificates fetches nothing over HTTPS, and says so in the log, rather than trusting a list the administrator does
not see.

- The licences are MIT, Apache-2.0 and ISC; ISC is added to `deny.toml`, permissive like MIT.
- ring builds C and assembly with the Rust toolchain's C compiler for the host; the core's targets of ADR 0003 are not
  affected, as the client is in the host only.
- The client follows redirects and refuses invalid certificates. Its resolver drops the addresses of this machine, so
  that data from a source cannot make the node fetch its own API (threat model 4.11); this uses ureq's `unversioned`
  interface for resolvers, which may change in a minor release of ureq and is pinned by the lockfile.
- The client connects directly, whatever proxy the environment names (`HTTPS_PROXY` and the like), so that the check of
  addresses sees every address it connects to; a household that needs a proxy to reach the internet is not served yet.
- The client times out a connection after 15 s, an answer after 15 s and a stream that sends nothing for 30 s.

## Consequences

- One HTTP client for every fetch of the node, as A-6 asks; per-purpose policies (sizes, types) are added where they
  are used.
- An ICY server that answers `ICY 200 OK` instead of an HTTP status line is not understood; over HTTPS such servers
  are rare, and the outputs keep their own readers for plain HTTP.
- A household behind an inspecting proxy that installs its own authority in the system's store is trusted as the
  system trusts it.

## Rejected options

- **native-tls**: OpenSSL is linked or loaded on Linux, whose versions differ between distributions, and cross-building
  for the Raspberry Pi needs its headers.
- **reqwest**: brings hyper's client and more crates for what a blocking read does; the proxy reads on threads anyway.
- **aws-lc-rs**: the default of rustls, but it builds a much larger C library, with more tools on some targets, and the
  licence of its C library includes OpenSSL's; ring is smaller and its licences are ISC and Apache-2.0.

## Reversibility

The client is used through a few functions of the host. Another TLS provider is a change of one line and a dependency;
another client is a change of the proxy and of the sources that fetch.

[plan-0.1]: https://github.com/jukelet/jukelet/blob/2a6a8ceacef1/docs/plan-0.1.md
