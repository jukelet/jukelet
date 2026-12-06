# Jukelet – Vision

> Version 0.1 (draft, 2026-11-29). Sources: `requirements.md` 0.9 section 3 and the decisions in
> `open-questions.md`.

**Jukelet** is an open-source, local-first home jukebox controlled by physical buttons and cards. A Stream Deck or a
row of arcade buttons shows pictures; pressing one plays a story, an album or a radio station on the speakers the
home already has. A browser and AI agents manage the same device. *Beyond the jukebox.*

## Problem

Listening at home runs through phones. That works for the person who owns the phone and fails for everyone else:

- A four-year-old cannot read, cannot unlock a phone and does not remember which of 70 episodes came last.
- A grandparent wants four buttons for four radio stations, not an app.
- Whoever sets the jukebox up wants limits (three stories a day, quiet after 8 pm) that hold without anyone
  standing next to the speaker.
- Someone who likes albums wants to browse music with their hands, without a screen full of notifications.

Closed products solve these cases with their own content shop and their own speaker. Open projects solve them
for one hardware combination and one source, and are configured over SSH. Nothing open lets a household use the
music services, files and speakers it already has, with physical controls, per-person rules and a setup a
non-technical user can finish.

## What Jukelet is

- **A physical interface first (V-9).** Browsing, switching listener and everyday control work on the device.
  The phone is for setup and administration.
- **Bring your own hardware and content (V-6).** Sources, outputs and control surfaces are plugins behind
  capability declarations. Sonos, Stream Deck, Raspberry Pi and Spotify are the first implementations; local files,
  radio and RSS podcasts make the product complete without any account (Q-01).
- **Aware of who is listening.** Each surface has an active listener profile with its own screens, progress,
  limits and history. One press plays the next episode of the listener's series.
- **Rules instead of special cases (V-8).** Daily limits, quiet hours, the sleep timer and "what's this song" are
  configurations of one rule engine and shared services.
- **Local (V-2).** No account with the project, no project-run service that stores or processes user data, no
  telemetry without consent. Static project pages (documentation, schemas, a sign-in relay) are allowed (Q-03).
- **One system for beginners and makers (V-1).** A wizard and sensible defaults on one side; a text configuration,
  CLI, API, MCP and plugins on the other.

## Personas

| Persona | Needs | What Jukelet gives them |
|---|---|---|
| Non-technical user | It just works; setup from a phone | Flash-and-run image, wizard, panel in plain language |
| Young listener (2–8) | Cannot read; presses everything | Picture tiles, spoken names, one "continue" button, limits with clear feedback |
| Senior | A few large buttons, radio | Fixed screens without navigation; configured remotely by family |
| Maker | Home Assistant, ESP32, configuration as code | Text configuration, API, MQTT, plugin SDK, hardware abstraction |
| Music explorer | Browse by genre and artist without a phone | Exploration screens generated from a source's tree, letter search, pinning |
| Guest | Temporary access from a phone | Party mode (after 1.0) |
| Plugin author | Stable API, simulators, documentation | Versioned plugin contract, SDK, contract tests |
| Core contributor | Run everything without hardware or accounts | Demo mode with a virtual deck, simulated output and public-domain content |

## Goals

1. **First sound in 10 minutes** from demo content, radio or local files on a supported device; a music service is
   a separate guided step (Q-03).
2. **Anyone can use it alone**: every press gives feedback within 100 ms, every refusal is understandable
   without reading (F-RULE-5), and "continue series" always finds the right episode (F-PRG-3).
3. **Rules are set once**: per-profile limits and per-room restrictions hold whoever is listening and whichever
   surface is used (F-SES-2, F-SES-3).
4. **No device is special**: a new source, output or control surface is a plugin, with no change to the core or to
   other plugins (A-10, scenario 12).
5. **Works when the internet does not** (NF-OFF-1): local content, rules, limits and the panel keep running, and
   limits survive a restart without a clock source.
6. **A project others can join**: public from the walking skeleton, documented, testable without hardware, with a
   stable plugin API at 1.0.
7. **One core from a Raspberry Pi to an ESP32**: the Embedded variant after 1.0 runs the same domain logic, and
   continuous integration protects that from the first commit (OSS-4).

## Non-goals

- **Not a music library manager.** No tagging or deduplication; Navidrome, Jellyfin and beets do that and can be
  sources.
- **Not a multi-room system.** No audio synchronisation of our own; Jukelet drives Sonos groups, Snapcast and
  similar.
- **Not a replacement for a music service's client.** Jukelet starts and controls playback; it does not reproduce
  recommendations, social features or account management.
- **Not a home automation platform.** Jukelet exposes itself to Home Assistant and MQTT and can call them.
- **No tracking of playback started elsewhere.** What another app starts is shown and can be paused, but it is not
  recorded and does not count towards limits (F-SES-8).
- **No project cloud.** No accounts, sync service or relay operated by the project (V-2, Q-09).
- **Not a way around a service's rules.** A source declares what its content may be used for, and the core honours
  that (F-OUT-8).

## Success measures for 1.0

- The reference household (the PoC's users) runs on Jukelet alone, with the PoC switched off.
- Every reference scenario without an [arch] dependency passes as an automated test in demo mode
  (`docs/scenarios.md`).
- A plugin author outside the project adds a source without changing the core (scenario 12).
- The performance budgets in `docs/architecture/performance-budgets.md` hold on a Raspberry Pi 4 in CI.
