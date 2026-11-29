# 0022. Tile rendering

- Status: accepted (2026-11-29, by the project owner)
- Date: 2026-11-29
- Requirements: F-TILE-1 to F-TILE-5, F-ACT-6, F-EXP-9, NF-PERF-1, NF-TEST-2, F-WEB-5, NF-PLAT-4; decision C-10

## Context and problem statement

One renderer serves all surfaces, and a tile looks the same on a Stream Deck and in the WebUI (F-TILE-4). Labels
need full Unicode with Polish diacritics and multi-codepoint emoji (F-TILE-2); badges are one shared mechanism
(F-TILE-3); icons come from six kinds of source (F-TILE-1). The renderer is compared against reference images in
CI on every platform variant (NF-TEST-2) and must fit the performance budget (NF-PERF-1). The Rust prototype
rendered 96-pixel tiles in 0.5–1.2 ms with a pure-Rust shaping and rasterising stack and monochrome emoji; glyph
edges differed from the Python renderer because the rasteriser does not hint.

## Decision drivers

- Pixels must be identical on every host of a variant, or reference tests are worthless.
- No system libraries: fonts and rendering must not depend on what the machine has installed.
- The renderer must compile for the Embedded targets, possibly with fewer features.
- The WebUI must be accessible (WCAG 2.2 AA), which a bitmap alone is not.

## Considered options

1. Render with web technology (HTML and CSS or SVG) in the browser and in a headless engine for devices.
2. Bind a native graphics library (Skia, Cairo with FreeType and HarfBuzz).
3. A pure-Rust renderer in a portable crate, from a declarative tile description.
4. A renderer per surface kind.

## Decision outcome

Option 3.

### Pipeline

1. The core computes a **tile description** for each position: background (colour or image reference with fit
   mode), icon (image reference, emoji sequence or built-in glyph), label lines with truncation or scrolling
   policy, badges (kind and corner), overlays (busy, dimmed, progress bar), theme tokens. The description is plain
   data and is what plugins produce for widgets.
2. `jukelet-render` turns a description plus a **render profile** (pixel size, rotation, colour format, font set)
   into pixels. Text is shaped (ligatures, combining marks, emoji sequences) and rasterised without hinting by
   bundled fonts; images are decoded, scaled and cached at tile size.
3. The result is cached by the hash of description and profile. Surfaces receive only tiles whose hash changed.
   A screen change sends labels and placeholders first and artwork as it arrives (F-EXP-9).
4. The surface driver encodes for the device (JPEG or BMP, rotation) as the device requires.

### Same look everywhere (C-10)

- The WebUI shows the same rendered image, fetched by hash (ADR 0007), together with the tile's label, state and
  badge meanings as text for assistive technology and as the accessible name of the button. High-contrast and
  zoom needs are met by rendering at the requested size and theme, not by scaling a small bitmap.
- **Render profiles differ per variant, not per host.** Full and Lite use the full font set with colour emoji;
  Embedded uses subset fonts and monochrome emoji. Reference images exist per profile. Within a profile the
  output is bit-identical on every operating system and CPU, because no system library takes part.
- Fonts are bundled, under licences that allow redistribution (the Noto families are under the Open Font
  Licence); the font set is a build input with a recorded version.

### Icons (F-TILE-1)

All icon sources resolve to an image reference handled by one image service: provider artwork, local files,
remote URLs (cached with a lifetime), the built-in set, and generated images. SVG is rasterised by the host on
Full and Lite; on Embedded, SVG icons are rasterised when the configuration is prepared for the device.

### Themes (F-TILE-5)

A theme is a set of tokens (colours, font roles, frame style, badge style). One household theme in 1.0; the
description already carries tokens instead of concrete values, so per-profile and per-screen themes ([arch]) need
no renderer change.

### Consequences

- Deterministic output makes visual regression tests exact; a pull request shows image differences.
- No dependency on FreeType, HarfBuzz or a browser on the device.
- Unhinted text at 72–96 pixels looks slightly softer than the PoC's; the label sizes in the default theme are
  chosen with that in mind.
- Text layout is limited to what tiles need: a few lines, centred, truncated or scrolled. Complex scripts are
  supported as far as the shaping library supports them; right-to-left layout of whole tiles is not designed yet.
- Colour emoji need a colour font and a rasteriser for its format; if the chosen library cannot render the
  bundled font's format on a target, that profile falls back to monochrome emoji (this is one of the checks in
  ADR 0002).

### Rejected options

- **Web technology**: a browser engine on a Raspberry Pi Zero or an ESP32 is not realistic, and browsers do not
  render text identically.
- **Native graphics libraries**: system dependencies on four operating systems, different output per platform,
  and no path to the Embedded targets.
- **Renderer per surface**: contradicts F-TILE-4 and multiplies the reference images.

## Reversibility

The tile description is part of the plugin API (widgets) and is versioned. The rendering libraries behind the
crate can be replaced; reference images are then regenerated in one reviewed change.
