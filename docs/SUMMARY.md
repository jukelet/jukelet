# Summary

<!-- The table of contents of the documentation site, in the sections of ADR 0041. A document that is not listed
     here is not on the site; a test in CI fails when a Markdown file under docs/ is missing from this list. A
     chapter with an empty link, `[Title]()`, is a page that is planned but not written yet; mdBook shows it greyed
     out. New pages go into the folder of their section: use/, devices/, run/, extend/, reference/, develop/. -->

[About these documents](README.md)

# Introduction

- [What Jukelet is]()
- [Try the demo]()

# Use

- [Getting started](use/getting-started.md)
- [Everyday use](use/everyday.md)
- [When something needs attention](use/needs-attention.md)
- [Confirm what an assistant asks](use/confirm.md)
- [The panel](use/panel.md)
- [When something does not work]()

# Devices and services

- [Compatibility list]()
- [Stream Deck](devices/stream-deck.md)
- [Sonos speakers](devices/sonos.md)
- [The node's own audio output](devices/local-audio.md)
- [Spotify]()
- [Local files](devices/local-files.md)
- [Radio](devices/radio.md)
- [Podcasts](devices/podcasts.md)

# Run

- [Installing a node on Linux](install.md)
- [Configuration](run/configuration.md)
- [Importing a content pack](run/packs.md)
- [Recipes]()
- [Backups](run/backups.md)
- [Updates]()
- [The log](run/log.md)
- [The audit trail](run/audit.md)
- [History](run/history.md)
- [An AI assistant](run/assistant.md)
- [Network, security and privacy]()

# Extend

- [Writing a plugin]()
- [Testing a plugin]()
- [Compatibility and deprecation]()

# Reference

- [Command line]()
- [Configuration schema](config-schema.md)
- [Application API](reference/api.md)
- [MCP tools](reference/mcp-tools.md)
- [Plugin API](plugin-api.md)
- [Glossary]()

# Develop

- [Contributing]()
- [A first contribution]()
- [Domain model](domain-model.md)
- [Architecture overview](architecture/README.md)
  - [Reference flows](architecture/flows.md)
  - [Threat model](architecture/threat-model.md)
  - [Performance budgets](architecture/performance-budgets.md)
  - [Test strategy](architecture/test-strategy.md)
- [Releasing]()

# Project

- [Vision](vision.md)
- [Requirements](requirements.md)
- [Scenarios](scenarios.md)
- [Roadmap](roadmap.md)
  - [Plan of milestone 0.1](plan-0.1.md)
  - [Plan of milestone 0.2](plan-0.2.md)
  - [Plan of milestone 0.3](plan-0.3.md)
  - [Plan of milestone 0.4](plan-0.4.md)
  - [Plan of milestone 0.5](plan-0.5.md)
  - [Plan of milestone 0.6](plan-0.6.md)
  - [Plan of the demo in the browser](plan-browser-demo.md)
  - [Plan of the documentation site](plan-documentation.md)
- [Risks](risks.md)
- [Open questions and decisions](open-questions.md)
- [Architecture decision records](adr/README.md)
  - [0001. Record architecture decisions](adr/0001-record-architecture-decisions.md)
  - [0002. Language and stack](adr/0002-language-and-stack.md)
  - [0003. Core split for portability to ESP32](adr/0003-core-split-for-portability.md)
  - [0004. Plugin model](adr/0004-plugin-model.md)
  - [0005. Configuration source of truth](adr/0005-configuration-source-of-truth.md)
  - [0006. Data store](adr/0006-data-store.md)
  - [0007. Application API and WebUI protocol](adr/0007-application-api-and-webui-protocol.md)
  - [0008. Platform variants](adr/0008-platform-variants.md)
  - [0009. Rule engine](adr/0009-rule-engine.md)
  - [0010. Behaviour cascade](adr/0010-behaviour-cascade.md)
  - [0011. Screen and layout model](adr/0011-screen-and-layout-model.md)
  - [0012. Series and progress model](adr/0012-series-and-progress-model.md)
  - [0013. Profile and user model](adr/0013-profile-and-user-model.md)
  - [0014. Playback session model](adr/0014-playback-session-model.md)
  - [0015. Playback resolution and content policy](adr/0015-playback-resolution.md)
  - [0016. Category tree source](adr/0016-category-tree-source.md)
  - [0017. History and statistics storage](adr/0017-history-and-statistics-storage.md)
  - [0018. Time sources and offline operation](adr/0018-time-sources-and-offline-operation.md)
  - [0019. Repository structure](adr/0019-repository-structure.md)
  - [0020. Identifiers](adr/0020-identifiers.md)
  - [0021. Announcements and speech](adr/0021-announcements-and-speech.md)
  - [0022. Tile rendering](adr/0022-tile-rendering.md)
  - [0023. Authentication and authorisation](adr/0023-authentication-and-authorisation.md)
  - [0024. Internationalisation](adr/0024-internationalisation.md)
  - [0025. Platform support tiers](adr/0025-platform-support-tiers.md)
  - [0026. Licence](adr/0026-licence.md)
  - [0027. Rust form of the plugin contract](adr/0027-rust-form-of-the-plugin-contract.md)
  - [0028. The node's state folder](adr/0028-node-state-folder.md)
  - [0029. An own client for Sonos speakers](adr/0029-sonos-client.md)
  - [0030. The node's own audio output](adr/0030-local-audio-output.md)
  - [0031. The node's HTTPS client](adr/0031-https-client.md)
  - [0032. The tree provider port in the plugin contract](adr/0032-tree-provider-port.md)
  - [0033. Trusted time replaces an uncertain time that is ahead of it](adr/0033-trusted-time-replaces-uncertain-time-ahead.md)
  - [0034. Messages are formatted on hosts; the Embedded variant formats only the core's own](adr/0034-messages-formatted-on-hosts.md)
  - [0035. Steps of a sequence do not wait for what fails later](adr/0035-steps-do-not-wait-for-a-failure.md)
  - [0036. The user role Parent is named Member](adr/0036-member-role.md)
  - [0037. The demo's node runs in the visitor's browser](adr/0037-demo-node-in-the-browser.md)
  - [0038. A key whose list is awaited shows the busy mark](adr/0038-busy-mark-for-an-awaited-list.md)
  - [0039. The sign-in relay page has a repository and a name of its own](adr/0039-sign-in-relay-page-of-its-own.md)
  - [0040. The storage port erases a range of a journal, reads its last position and purges](adr/0040-journal-erasure-and-purge.md)
  - [0041. The documentation site](adr/0041-documentation-site.md)
  - [0042. How the host calls a plugin with a deadline](adr/0042-plugin-calls-with-deadlines.md)
  - [0043. A rule that a person sets off plays for the station's active profile](adr/0043-owner-of-a-rule-s-play.md)
  - [0044. The configuration is the household's files, with a history of patches](adr/0044-configuration-files-with-a-history.md)
- [Governance]()
- [Security policy]()
- [Releases and support]()
- [Changelog]()
- [The task that produced the first documents](bootstrap-prompt.md)
- [Licence of the documentation](LICENSE.md)
