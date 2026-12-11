# 0023. Authentication and authorisation

- Status: accepted (2026-12-11, by the project owner)
- Date: 2026-11-29
- Requirements: NF-SEC-1, NF-PRIV-1, F-USR-1, F-USR-2, F-MCP-5 to F-MCP-7, F-PRF-10, F-CFG-6, F-CFG-10, F-WEB-1,
  F-WEB-6; decisions Q-03, Q-06, Q-09, C-11

## Context and problem statement

The panel and API need authentication, roles, protection against cross-site requests and a practical approach to
HTTPS on a home network (NF-SEC-1). The PoC's limit page had no authentication at all. Agents act through tokens
with scopes (F-USR-2, F-MCP-5), and some operations must be confirmed by a person outside the agent's
conversation (F-MCP-7). Facts checked on 2026-11-29:

- Browsers treat `http://` on a LAN address or a `.local` name as a non-secure context: no service worker, so no
  installable PWA.
- MCP revision 2026-07-28 makes authorisation optional; when used over HTTP it follows OAuth 2.1 with protected
  resource metadata. Claude and ChatGPT connect to remote MCP servers from the vendor's cloud and need a public
  HTTPS endpoint; command-line and desktop agents connect from the user's machine. The owner decided that MCP
  stays on the local network (Q-09), so only the second group is supported.
- Chrome's Local Network Access (shipped in version 142, 2025-10-28) asks the user before a public secure page
  reaches a local address.

## Decision drivers

- A fresh device on a home network must not be open to everyone on that network.
- A non-technical user cannot be asked to manage certificates.
- An agent must not be able to raise its own privileges.

## Considered options

For HTTPS: (a) HTTP only; (b) self-signed certificate; (c) project-operated domain and certificates in the style of
`plex.direct`; (d) HTTP by default plus user-provided HTTPS.

For API credentials: (a) one shared password; (b) users with sessions and scoped tokens; (c) an external identity
provider.

## Decision outcome

### First run

A new node has no users. Setup is possible only with a **setup code** that the node shows where a person at the
device can see it: on the control surface, on the console, and on the first-boot screen of the image. The wizard
creates the first administrator. Until then the API accepts nothing else.

### Users and sessions

- Local accounts with a password hashed by a memory-hard function; identity data is stored apart from
  configuration (F-CFG-10).
- The WebUI uses a session cookie that is HTTP-only and same-site; state-changing requests also need an anti-forgery
  token and are checked for origin. The API rejects cross-origin requests by default.
- Roles and permissions are those of ADR 0013; every command handler checks the permission from the command
  context (ADR 0007).

### Tokens (F-USR-2)

- A token belongs to a user, has a name, an expiry and **scopes**: `read`, `control`, `administration`, each
  optionally limited to profiles and stations. A token can never exceed its user's permissions. Tokens are stored
  hashed, shown once and revocable.
- **Privileged operations** – creating users or tokens, changing roles, installing plugins or widening their
  permissions, reading or setting secrets, overriding standing restrictions, deleting history, activating a
  private profile for another user – are outside the default scopes. Even with the scope, a call made with a token
  returns "confirmation pending"; a signed-in person approves it in the WebUI or, where configured, with a PIN or
  the card of a member or an administrator on a station (F-MCP-7). Confirmation by the caller itself does not count.
- **Surface credentials**: a virtual surface that may open without sign-in (Q-06) holds a credential that grants
  exactly that surface's stream and input, nothing else, and can be revoked in the panel. The QR code on a control
  surface (F-WEB-6) opens the sign-in page, never a session.

### MCP

- stdio transport: the bridge runs as the local user and uses a token from its configuration.
- Streamable HTTP on the LAN: bearer tokens as above, created in the panel or with the CLI and placed in the
  agent's configuration. There is no OAuth authorisation server and no protected resource metadata (owner's
  decision, 2026-11-29); the MCP revision makes authorisation optional, so this stays within the specification.
- Tool descriptions mark destructive operations, and the server enforces confirmation regardless of what a client
  does with the marks.
- MCP is served on the local network only (Q-09, NF-SEC-8). The HTTP server, which carries the API, the WebUI and
  MCP, refuses a request when its source address is not loopback, link-local or inside a subnet of one of the
  node's own interfaces (which also covers global IPv6 addresses on a home network), when it carries a
  forwarding header (`Forwarded`, `X-Forwarded-For` and the like) and no reverse proxy has been configured by the
  administrator, or when its `Host` is not on the allowlist (NF-SEC-3). Refusals are logged and shown in the
  panel.
- Assistants that connect from a vendor's cloud are not supported. The documentation gives no tunnel recipe and
  the project operates no relay. These checks stop accidental exposure and the common tunnel set-ups; they cannot
  stop an administrator who deliberately configures a proxy that rewrites addresses and headers, which the threat
  model states (4.10).

### HTTPS on the LAN (C-11)

- Default: HTTP on the LAN, with the measures above. Everything works; the WebUI is not installable as a PWA.
- Option: the administrator supplies a certificate (own domain, a reverse proxy on the LAN) or enables a
  certificate issued by a household certificate authority that the node creates, with instructions for installing
  the authority on family devices. Then the PWA is installable.
- Secrets are never sent to a browser after entry, so plain HTTP on the LAN exposes session cookies and passwords
  at sign-in to an attacker who can observe the LAN, which the threat model states.

### Device PIN (F-PRF-10)

PINs are per profile, stored hashed, with a lockout after a configurable number of failures and a delay that
grows. A PIN protects a profile from another listener, not data from an attacker; this is stated in the documentation.

### Consequences

- No default password and no open first run.
- An agent with an administration token can do daily administration and cannot escalate.
- HTTP by default is a conscious weakness against attackers on the LAN; it is the price of zero-configuration
  setup, and the option exists for those who want more.
- Tokens are the only way for an agent to authenticate: fewer endpoints to attack and to maintain. An MCP client
  that accepts only OAuth and cannot send a configured bearer token over HTTP cannot connect directly; it can use
  the stdio bridge. Which clients this affects has not been checked.
- A user cannot use a cloud-hosted assistant (the phone apps of Claude and ChatGPT) with Jukelet. Agents that
  run on a computer in the household can; on a phone the user uses the WebUI.

### Rejected options

- **Project-operated certificates**: a service run by the project that learns every node's address, against V-2.
- **Self-signed certificate by default**: browser warnings teach users to click through them.
- **One shared password**: no roles, no audit trail per person.
- **External identity provider**: a dependency a home does not have.
- **Built-in OAuth 2.1 authorisation server for MCP**: it served mainly cloud-hosted assistants, which are not
  supported (Q-09, NF-SEC-8); for agents on the LAN it adds endpoints and attack surface without adding
  protection over scoped, revocable tokens.

## Reversibility

Adding authentication methods is cheap. Scope names and the confirmation rule are visible to integrations;
tightening them later breaks agents, so the privileged list starts wide.
