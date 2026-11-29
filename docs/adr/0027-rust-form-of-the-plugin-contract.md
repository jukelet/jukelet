# 0027. Rust form of the plugin contract

- Status: accepted (2026-11-29, by the project owner)
- Date: 2026-11-29
- Requirements: F-PLG-1, F-PLG-2, F-PLG-6, NF-PLAT-4, NF-TEST-1, A-1

## Context and problem statement

ADR 0004 defines one plugin contract in WIT with two hosting modes: sandboxed WebAssembly components and
**linked** Rust crates, which the Embedded variant depends on. ADR 0003 describes `jukelet-plugin-api` as "the
plugin contract in WIT and the Rust traits generated from it". When the contract first met the tools, no tool
generated traits that a linked plugin can implement.

Checked on 2026-11-29 with `wit-bindgen` 0.63.0 and a probe world with one export and one import, built for the
native target and expanded:

- The exported interface becomes a trait whose functions take no `self` (`fn play(play: u64, url: String)`). A
  linked plugin with state, or two instances of one plugin, would need global state.
- Imported functions compile outside WebAssembly but their bodies are `unreachable`, so a linked plugin cannot
  call the host through them.
- The generated code contains `unsafe` glue for the component ABI. The portable crates forbid `unsafe`.

`wasmtime::component::bindgen!` generates the host's side of the same contract and needs Wasmtime, which the
Embedded variant does not have (ADR 0004).

## Decision drivers

- One contract: the WIT stays the only place where the contract is defined.
- Linked plugins need ordinary Rust: methods on a value, a host handed in as an object, no `unsafe`, `no_std`.
- The two forms must not drift apart unnoticed.
- The team is one person; the contract will change often before 0.7.

## Considered options

1. Rust traits written by hand next to the WIT, with a test that compares the two.
2. An own generator from WIT to Rust traits, built on `wit-parser`.
3. Use the code `wit-bindgen` generates for linked plugins too.
4. Run every plugin as a component in Wasmtime, also first-party ones and the simulators.

## Decision outcome

Option 1.

- `crates/jukelet-plugin-api/wit/plugin.wit` is the contract. It is valid WIT, and CI parses it.
- The crate has one module per WIT interface, named after it, holding a trait for the interface's functions and
  plain types for its records, enums, variants and aliases. Names follow one rule: kebab case in WIT, the usual
  Rust case in Rust. Methods take `&mut self`; a plugin is given the host's interfaces as objects when the host
  creates it.
- A conformance test parses the WIT with `wit-parser` and the modules with `syn`, writes both as the same text
  (functions with parameters and results, types with fields and cases, with their types) and compares them in
  both directions. Something present on one side only, or spelled or typed differently, fails the build.
- A construct the test does not know (flags, resources, tuples, new primitive types) makes it fail with a request
  to teach it, so the check cannot be passed by using something it ignores.

This replaces the words "generated from it" in the crate table of ADR 0003 and "generated from the same WIT" in
`docs/plugin-api.md`; nothing else in ADR 0003 or ADR 0004 changes.

### Consequences

- Linked plugins are ordinary Rust and build for the Embedded targets.
- Every change to the contract is made twice, in the WIT and in Rust; the test says when the second was
  forgotten.
- The test compares shape, not meaning, and it does not prove that a component built against the WIT works with
  the host. That proof comes with sandboxed hosting (milestone 0.7): the adapter between Wasmtime's generated
  bindings and these traits will not compile if they disagree. Until then the WIT is checked by parsing only.
- The contract tests of the SDK (NF-TEST-1) run against the traits, so both hosting modes are held to the same
  behaviour once the adapter exists.

### Rejected options

- **Own generator**: matches the wording of ADR 0003 and cannot drift, but it is several hundred lines of tooling
  to write and maintain before the first plugin exists, and every new WIT construct needs generator work before
  it can be used. Worth revisiting if hand-written changes become a burden as the contract grows.
- **`wit-bindgen` output for linked plugins**: static functions, unreachable imports and `unsafe`, as found
  above.
- **Everything in Wasmtime**: one form of the contract and no adapter, but it contradicts ADR 0004 (linked
  plugins on Embedded and on the path from key press to tile), and puts Wasmtime on the critical path of M0.

## Reversibility

Cheap. Replacing the hand-written modules by generated ones changes no plugin, as long as the generator follows
the same naming rule; the conformance test then becomes a test of the generator.
