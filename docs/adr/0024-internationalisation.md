# 0024. Internationalisation

- Status: accepted (2026-12-03, by the project owner); its portable core changed by ADR 0034 (2026-12-04)
- Date: 2026-11-29
- Requirements: NF-I18N-1, F-WEB-5, F-ACT-10, F-ACT-11, F-EXP-4, F-PLG-3, F-TILE-2; decision C-17

## Context and problem statement

Every user-facing text is translatable, including spoken utterances and category names; English and Polish exist
from the start (NF-I18N-1, F-WEB-5). Spoken texts are templates (F-ACT-10): "You have {count} stories left today"
needs plural forms, and Polish has three. Texts live in four places – the core, the WebUI, plugins and packs – and
the core must format messages on an ESP32 too.

## Decision drivers

- One message format for the core, the WebUI, plugins and packs.
- Correct plurals and grammatical variation for Polish and beyond.
- Formatting must work in the portable core.

## Considered options

1. Key-value strings with positional placeholders.
2. gettext catalogues.
3. ICU MessageFormat.
4. Fluent.

## Decision outcome

Option 4, Fluent, with a restricted subset in the portable core.

- **Messages** are identified by a namespaced key (`core.limit.stories-left`, `weather.report`). Each language has
  message files per namespace. Selection by plural category and by named variants is part of the format, so a
  translator, not the code, decides how a sentence changes with a number or a gender.
- **Where they live**: the core and first-party plugins carry their files in the repository; a sandboxed plugin
  ships its files in its package (F-PLG-3); a pack ships translations of its screen names and labels; a tree
  provider gives category names as message keys or as already-localised text.
- **Language selection**: the WebUI uses the user's choice; a station's tiles and speech use the active profile's
  language, falling back to the household language and then English.
- **Spoken templates** are messages. A magic button's text is a message key plus values supplied by services, so a
  new button needs no code for wording (F-ACT-10).
- **Portable core**: message formatting in `no_std` supports placeholders, plural and select expressions and
  number formatting for the bundled languages. Messages that use more are rejected when a plugin or pack is
  validated, so the Embedded variant never meets a message it cannot format.
- **Letter screens** (F-EXP-4) take their alphabet and grouping from the language's data, not from code (C-17).
- **Names from providers** (titles, artists) are not translated. A label override is a behaviour (ADR 0010) and can
  be set per profile.
- Missing translations fall back to English and are reported by a CI check for the bundled languages.
- Documentation, code and identifiers are in English.

### Consequences

- Polish plurals and case variations are expressible by translators.
- One format across the stack; the WebUI and the core read the same files.
- The portable subset has to be implemented and kept in step with the full implementation used on hosts; a shared
  test corpus guards that.
- Fluent has fewer translation-platform integrations than gettext; a community translation workflow is chosen
  before 1.0.

### Rejected options

- **Positional strings**: cannot express plurals properly; Polish would read wrongly.
- **gettext**: good tooling, weaker handling of several variables and variants in one message, and source-string
  keys make spoken templates fragile.
- **ICU MessageFormat**: comparable in power; its syntax is harder for translators to edit by hand, and a portable
  implementation is as much work.

## Reversibility

Message keys are referenced by configuration (spoken templates) and plugins. The file format behind the keys can
be converted mechanically; changing keys is a migration.
