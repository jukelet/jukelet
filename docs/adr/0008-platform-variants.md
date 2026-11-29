# 0008. Platform variants

- Status: proposed
- Date: 2026-11-29
- Requirements: NF-PLAT-1, NF-PLAT-4, NF-PLAT-6, F-PLG-3, NF-PERF-1; decisions C-09, C-10, C-14

## Context and problem statement

Jukelet runs on machines from a desktop to a microcontroller. The requirements name three platform variants – Full,
Lite, Embedded – and demand that they follow from the device's declared capabilities, not from separate code
branches, and that a configuration can be moved between them with unsupported elements listed (NF-PLAT-6). They
also ask which features belong to Embedded and which only to Full (NF-PLAT-4). Lite was never defined (C-14).

## Decision drivers

- No `if variant == …` in the core.
- A user moving a configuration must be told exactly what will not work.
- Documentation and test matrices need a small number of named targets.

## Considered options

1. Three builds with compile-time feature sets and separate code paths.
2. One build that probes the machine at runtime and adapts silently.
3. **Host capabilities**: each host declares a set of capabilities; features, plugins and configuration elements
   declare what they require; variants are named presets of capabilities.

## Decision outcome

Option 3.

- A **host capability** is a named fact about the node: `plugins.sandboxed`, `plugins.external-programs`,
  `usb.hid`, `net.multicast`, `audio.local-output`, `speech.local`, `render.colour-emoji`, `render.full-fonts`,
  `history.detail`, `cache.persistent-artwork`, `transform.stream-proxy`, `transform.transcode`, `webui.panel`,
  `updates.self`.
- The host reports its capabilities at start. Some are fixed by the build (a firmware has no Wasmtime), some by
  the machine (memory, a sound device), some by the administrator (switching local speech off).
- Every plugin (C-09), behaviour, rule effect, tile feature and configuration element can state **required
  capabilities**. Validation of the effective configuration (ADR 0005) produces, for a given capability set, the
  list of elements that are unsupported. Import, pack installation and "move to another device" show this list
  (NF-PLAT-6); nothing is dropped silently, and unsupported tiles are shown as unavailable.
- A **platform variant** is a named capability preset used in documentation, performance budgets and test
  matrices. A node's variant is whichever preset its capabilities match.

### The three presets

| Feature | Full | Lite | Embedded |
|---|---|---|---|
| Reference device | Raspberry Pi 4/5, x86_64 | Raspberry Pi Zero 2 W (512 MB) | ESP32-P4 with a radio co-processor; ESP32-S3 reduced |
| Core, rules, profiles, sessions, series, cascade | yes | yes | yes |
| Linked plugins | yes | yes | yes |
| Sandboxed plugins installed at runtime | yes | yes, with a lower memory budget | no |
| External programs (local speech engine, vendor player) | yes | no | no |
| Sources | all | all | radio, files on SD card, service control over the Web API |
| Outputs | all | all | network speakers, I2S; no service receiver |
| Stream Deck over USB | yes | yes | P4: high-speed USB host; S3: full-speed, to be measured |
| Speech | local engine, cloud, cached, recorded | cloud, cached, recorded | cached and recorded; synthesis on another node or in the cloud |
| Tile rendering | colour emoji, full fonts | as Full | monochrome emoji, subset fonts |
| Artwork cache | large, persistent | small, persistent | minimal |
| History and statistics | detail with retention, rollups | detail for a shorter period, rollups | rollups only |
| WebUI | panel and remote | panel and remote | remote and a reduced settings panel |
| MCP | yes | yes | reduced tool set |
| Self-update with rollback | yes | yes | firmware update with two partitions |
| Remote configuration by URL | [arch] | [arch] | [arch], the main way to manage it |

The Embedded column is a proposal to be confirmed at the Embedded milestone by measurement. Facts behind it, checked
on 2026-11-29: the P4 has 768 KB of internal RAM with up to 32 MB of PSRAM, a hardware JPEG codec, high-speed USB
and no radio; the S3 has 512 KB, Wi-Fi and full-speed USB host only; a TLS connection in ESP-IDF's example needs
about 22–42 KB of heap; Espressif's speech synthesis supports Chinese only; no Component Model runtime exists for
these chips.

### Consequences

- The core branches only on capabilities, which is the rule it already follows for outputs and surfaces
  (invariant 11).
- "Lite" becomes a testable definition: the capability preset of a 512 MB ARM64 Linux device.
- Capability names become part of the configuration and plugin schemas and need the same care as any API.
- A feature that degrades (monochrome emoji) rather than disappears needs a capability pair and a defined
  fallback, which is more work than a build flag.

### Rejected options

- **Separate builds with separate paths**: forbidden by NF-PLAT-6 and the way portability erodes.
- **Silent adaptation**: users would not know why something is missing after moving a configuration.

## Reversibility

Adding capabilities is cheap. Renaming or splitting one is a schema migration for plugins and configuration.
