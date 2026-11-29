# Security policy

## Reporting a vulnerability

Report a vulnerability privately through GitHub: open the repository's **Security** tab and choose **Report a
vulnerability**, or go to <https://github.com/jukelet/jukelet/security/advisories/new>. Do not open a public
issue, discussion or pull request for it.

Please include:

- what an attacker can do and what they need for it (network position, account, physical access);
- the version or commit, the platform and the relevant configuration;
- steps to reproduce, or a proof of concept.

The project is maintained by volunteers and promises no response time. A maintainer acknowledges the report,
agrees with you when the details become public, and credits you in the advisory unless you ask otherwise.

## Supported versions

There is no release yet. Until the first release, fixes are made on `main` only.

## What the project considers a vulnerability

The [threat model](docs/architecture/threat-model.md) lists the threats the design defends against. Two points
decide many reports:

- The API, the WebUI and MCP serve the local network only (NF-SEC-8). A node that someone made reachable from
  the internet through a tunnel or a forwarded port is outside the supported configuration. A way to reach the
  API from outside the local network without such a step is a vulnerability.
- Linked first-party plugins are trusted code. Sandboxed plugins are not: an escape from the sandbox or from the
  permissions a plugin was granted is a vulnerability.
