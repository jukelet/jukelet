# 0034. Messages are formatted on hosts; the Embedded variant formats only the core's own

- Status: accepted (2026-12-04, by the project owner, as decision D125 of [`plan-0.3.md`][plan-0.3])
- Date: 2026-12-04
- Requirements: NF-I18N-1, F-ACT-10, F-ACT-11, F-PLG-3; ADR 0024, ADR 0003

## Context and problem statement

ADR 0024 chose Fluent for every text the node says and shows, and asked for formatting in the portable core: a
`no_std` subset with placeholders, plural and select expressions and number formatting, so that the Embedded variant
formats the same messages as a host. Plugins and packs would bring messages too, and the Embedded variant would refuse
those it cannot format.

Row D3 of [`plan-0.3.md`][plan-0.3] (the speech service) was to check whether a Fluent crate builds for the core's
targets, and to stop and ask if none does (D36). As checked on 2026-12-04, none does:

- The `fluent` crates need `std`.
- ICU4X's `icu_plurals` 2.4 builds for `riscv32imafc-unknown-none-elf` without `std`. A formatter of the subset
  would have to be written around it.

The Embedded variant (roadmap, E1, after 1.0) is a standalone ESP32 without Linux. It plays without a host, but it
has neither speech nor plugins in sandboxes. What is not realistic there may be marked unsupported on that hardware,
as the owner said on 2026-12-04.

## Considered options

1. **Formatting on hosts only.** The core says what to say, as a message key with its values, and the host formats
   it with the `fluent` crates. On the Embedded variant, the core's own messages are compiled when the firmware is
   built and formatted by a small `no_std` formatter with ICU4X's plural rules; messages of the household, of packs
   and of plugins, and speech, are not supported there.
2. **A Fluent subset in the core now.** Write and keep the portable formatter of ADR 0024 from 0.3 on, with a shared
   test corpus against the `fluent` crates on hosts.
3. **Another format in the core.** Give up one format for the whole stack.

## Decision outcome

Option 1. This changes the decision of ADR 0024 on the portable core; the rest of ADR 0024 stands: Fluent, message
keys, where messages live, language selection, spoken templates as messages, and letter screens from language data.

- **The core** does not format messages. Where it would say or show a text, its event or effect carries a message key
  and the values of the message: numbers, names, and the values that plural and select expressions choose by. The
  core stays free of I/O and of a formatter (ADR 0003).
- **Hosts** format with the `fluent` crates. The messages are those of the core and the first-party plugins, in the
  repository, and those that sandboxed plugins and packs bring. A host checks a plugin's or a pack's messages when it
  loads them, as ADR 0024 says.
- **The Embedded variant**, when it is built (E1), compiles the core's own messages for its languages into the
  firmware and formats them with a small `no_std` formatter: placeholders, plural expressions by ICU4X's rules, and
  select expressions. These are not supported on that hardware, and the documentation and the validation of a
  configuration for it say so:
  - messages of the household, of packs and of plugins;
  - speech.
- 0.3 builds only the host's side, for what speech needs (D36).

### Consequences

- 0.3 needs no portable formatter. The `fluent` crates are Apache-2.0 OR MIT (checked on 2026-12-04), which ADR 0026
  allows.
- The core's events and effects name messages by key, so a test can check what was said without a language.
- One message format stays across the stack. The ESP32 formatter covers only the core's own messages, which the
  project writes, so it can refuse a message it does not support when the firmware is built rather than at run time.
- A household on the Embedded variant gets texts in the core's languages only, and no speech.

[plan-0.3]: https://github.com/jukelet/jukelet/blob/2a6a8ceacef1/docs/plan-0.3.md
