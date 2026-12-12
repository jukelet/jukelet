# Jukelet – Threat model

> Version 0.1 (draft, 2026-11-29). Required by NF-SEC-1. Decisions referenced here are in ADR 0004 (plugins),
> ADR 0005 (configuration), ADR 0023 (authentication). This is a design-time model; it is reviewed before 1.0
> against the implementation.

## 1. What is protected

| Asset | Why it matters |
|---|---|
| Listening history and statistics | A record of what each profile listens to and when |
| Private profiles | Their existence and content are meant to be invisible on devices |
| Rules, limits and restrictions | Their integrity is what the household relies on |
| Service credentials | Tokens for the household's music accounts, Home Assistant, cloud speech |
| User accounts and tokens | Control over all of the above |
| The node and the home network | A node must not become a foothold or a way to play arbitrary audio at night |
| The speakers | Volume and content control in rooms where children sleep |

## 2. Who might attack, and from where

| Actor | Position | Capability assumed |
|---|---|---|
| Listener without an account | Physical access to surfaces and cards; perhaps a tablet on the LAN | Presses everything, pulls plugs, borrows cards, guesses PINs |
| Guest on the LAN | A device on the home Wi-Fi | Can reach the node's ports; can observe unencrypted traffic on a shared network |
| Malicious website | A page open in a browser in the household | Can make the browser send requests to LAN addresses |
| Malicious or buggy plugin | Code running in the node | Whatever its sandbox and permissions allow |
| Malicious pack | Data imported by an administrator | Whatever the configuration schema can express |
| Malicious subscribed configuration | Controls a URL the node fetches ([arch]) | Can serve any document at any time |
| Curious user with a lower role | A legitimate account below administrator | Uses the panel and API within their role |
| AI agent | A legitimate token | Follows instructions that may come from untrusted text (item titles, pack descriptions) |
| Internet attacker | No LAN access | Reaches the node only if the user exposed it (tunnel, port forward), which is unsupported |

Out of scope: an attacker with root on the node's operating system, physical extraction of the SD card (see 4.9),
and attacks on the speakers' or services' own protocols.

## 3. Trust boundaries

1. Network → API server (HTTP, WebSocket, MCP).
2. Browser origin → API (cross-site requests).
3. Core → sandboxed plugin (WebAssembly boundary, host interfaces).
4. Imported data → effective configuration (packs, subscriptions, files).
5. Surface → core (physical input, cards).
6. Node → external services (outbound requests, fetched content).
7. Role → role inside the API (administrator, member, guest, token scopes, surface credentials).

## 4. Threats and mitigations

### 4.1 An unconfigured node on the network
*Threat*: someone on the LAN completes setup before the owner and becomes administrator.
*Mitigation*: setup needs the setup code shown only at the device (surface, console, first-boot screen); nothing
else is served before setup (ADR 0023). *Residual*: someone with physical access during setup.

### 4.2 Observation on the LAN
*Threat*: with HTTP, a guest who can observe traffic captures a password at sign-in or a session cookie.
*Mitigation*: optional HTTPS (own certificate or household certificate authority); short-lived sessions; tokens
shown once; privileged operations need fresh confirmation. *Residual*: accepted for the default set-up and stated
in the documentation; households with untrusted guests should use a guest network or enable HTTPS.

### 4.3 Cross-site requests and DNS rebinding
*Threat*: a website makes the browser call the node's API with the user's session, or rebinds a name to the node's
address.
*Mitigation*: same-site cookies, anti-forgery tokens, origin checks on every state-changing request and on the
WebSocket handshake; the server answers only for its own host names and addresses (host header allowlist);
no permissive cross-origin headers. Browsers' local network access prompts add a layer but are not relied upon.

### 4.4 A listener working around limits
*Threats and mitigations*:
- Pulling the plug to reset a daily limit → counters are durable and the household date never goes back
  (ADR 0018).
- Using a card or search to reach locked content → restrictions follow the item on every path (invariant 8).
- Using another station or a member's remote → profile limits follow the profile; the remote of a signed-in
  member or administrator is by design unrestricted, so the phone's own lock is the control. A listener's tablet
  is a virtual surface bound to the listener's profile.
- Borrowing someone else's card → a card is possession only; profiles that matter can require the PIN as
  well (C-05).
- Guessing a PIN → lockout with growing delay, attempts recorded and shown to users.
- Switching a mode or profile by a schedule quirk → modes never change counters (invariant 7).
*Residual*: a determined listener with LAN skills is a "guest on the LAN".

### 4.5 A malicious or buggy plugin
*Threat*: a community plugin reads history or other plugins' secrets, scans the LAN, exhausts resources, or shows
a deceptive panel page.
*Mitigation* (ADR 0004): WebAssembly sandbox; only granted host interfaces are linked; network limited to declared
hosts or private ranges as declared; secrets and storage scoped per plugin; history access is a per-profile
permission; memory and time limits; panel contributions are declarative or framed on a separate origin without
the session; permissions shown before installation; installation is a privileged operation.
*Residual*: a plugin with LAN permission can talk to LAN devices (that is what an output plugin does); a plugin
with history permission sees that history. Linked plugins are trusted code and reviewed as such.

### 4.6 A malicious pack or subscribed configuration
*Threat*: imported data adds an HTTP action that sends data out, a rule that plays loud audio at night, a remote
image used for tracking, a tile that imitates the PIN screen, or lowers a restriction.
*Mitigation*: a pack is data and cannot contain code or secrets; it lives in its own namespace and cannot modify
entities outside it, users, tokens, permissions or plugin installations; HTTP actions, webhooks, remote images
and rules that affect volume or schedules are listed in the import preview as "needs review"; an update shows the
difference before applying (ADR 0005). A subscription must be verified by signature or checksum pinned on the
node, is restricted to the same entity kinds as a pack, and any failure keeps the previous version.
*Residual*: an administrator who approves without reading.

### 4.7 Privilege escalation through an agent
*Threat*: an agent is induced, for example by text in a track title or pack description, to create a token,
install a plugin, lift a restriction or export history.
*Mitigation*: default token scopes exclude privileged operations; with the scope, such operations still wait for
confirmation by a person outside the conversation (F-MCP-7); every change is a change set with the token's
identity and can be undone; history access through a token is limited to profiles named in its scope; tool results
mark text that came from external sources. *Residual*: an agent with control scope can play content and change
screens, within what its user could do.

### 4.8 Seeing another profile's data
*Threat*: a member reads another user's private profile; a guest sees the history of profiles; a surface shows
that a private profile exists.
*Mitigation*: history queries require a per-profile permission; private profiles are excluded from every list visible
below their own permission; surfaces, MQTT and Home Assistant show "private" (C-04); "no history" profiles record
nothing (ADR 0017). *Residual*: what is audible in the room is audible; track metadata of a private session is shown on
the now-playing tile by decision (F-SES-6); an integration is told whether a private session plays and when each of its
items starts, so it can estimate how long the tracks are, though not which they are.

### 4.9 Secrets at rest and in exports
*Threat*: service tokens leak through backups, exports, packs, logs or a stolen SD card.
*Mitigation*: secrets are stored apart from configuration and referred to by name; exports, packs, logs and
diagnostics never contain them (a test checks the log and export paths with planted secrets); a backup of the
state never contains them either, and the identity data are backed up only on request, from the command line, into a
file readable by its owner only (F-CFG-10); the secret store uses the operating system's facilities where they exist.
*Residual*: on a Raspberry Pi without a hardware-backed store, someone with the SD card can read the tokens, and
someone with the identity data's backup can too; disk encryption is the user's choice and is documented.

### 4.10 Exposure to the internet
*Threat*: the node becomes reachable from the internet – a forwarded port, a tunnel set up for a cloud-hosted
assistant, a router that exposes it – and is attacked.
*Mitigation*: exposure is not supported: the API, the WebUI and MCP are for the local network only (Q-09), the
documentation gives no tunnel recipe and the project runs no relay. The HTTP server refuses requests whose
source address is not loopback, link-local or inside a subnet of one of the node's own interfaces, requests that
carry a forwarding header when no reverse
proxy is configured, and requests whose `Host` is not on the allowlist (NF-SEC-3, NF-SEC-8); it logs each refusal
and the panel shows a warning. Rate limiting, lockout and local confirmation of privileged operations still
apply. *Residual*: a tunnel client or proxy on the LAN that rewrites the address and headers looks like a local
client, so the node cannot detect an administrator who exposes it deliberately; the documentation says that this
is unsupported and why. *As built in 0.1*: the API listens on loopback only; the one listener on the local network
(decision D1 of `plan-0.1.md`) serves the files and the HTTPS streams the node hands to outputs, the streams fetched
by the node from the internet as they are asked for (4.11), under names salted with a secret of the node, to senders on loopback, private and link-local addresses only, as far as a sender's address reaches the node
unchanged (a router that rewrites the address of a forwarded port defeats the check, as the residual above says).
*As built in 0.4*: the API and the WebUI listen on every interface, with the checks of the sender, of forwarding
headers, of `Host` and of `Origin` above; a caller of the local network signs in, and only a program on loopback may
do everything without; `--loopback` keeps them on the machine. The panel's warning is not built.

### 4.11 Outbound requests chosen by users or data
*Threat*: HTTP actions, remote icons, radio URLs or feed URLs are used to reach internal services (request
forgery from the node) or to track.
*Mitigation*: all outbound requests go through the host HTTP client (A-6) with per-purpose policies: media and
icon fetches are size- and type-limited and cannot reach loopback or the node's own API; HTTP actions to private
addresses are allowed (that is how local integrations work) but only when created by a user with the permission,
never by a pack without review. *As built in 0.1*: the stream proxy (ADR 0015, ADR 0031) fetches only the URLs the
node handed to an output, and its client drops every loopback address a name resolves to, at first and after each
redirect; private addresses are reached, as a radio server on the local network is.

### 4.12 Updates and supply chain
*Threat*: a tampered release, plugin or dependency.
*Mitigation*: signed releases with a bill of materials, dependency and secret scanning, reproducible builds as a
goal (OSS-3, OSS-4); self-update verifies signatures and keeps the previous version for rollback; plugin packages
carry a checksum, and the community catalogue ([arch]) adds signatures.

## 5. Security requirements derived from this model

| ID | Requirement | Tag |
|---|---|---|
| NF-SEC-2 | No API access before setup except with the setup code shown at the device | [1.0] |
| NF-SEC-3 | Host-header allowlist and origin checks on HTTP and WebSocket | [1.0] |
| NF-SEC-4 | Import previews flag network actions, remote resources and restriction-lowering changes for review | [1.0] |
| NF-SEC-5 | A test plants secrets and verifies they never appear in logs, exports, packs or diagnostics | [1.0] |
| NF-SEC-6 | Authentication endpoints are rate-limited with lockout | [1.0] |
| NF-SEC-7 | A security review of this model against the implementation is an exit criterion of 1.0 | [1.0] |
| NF-SEC-8 | The API, the WebUI and MCP serve the local network only: requests from non-local source addresses, and forwarded requests when no reverse proxy is configured, are refused and logged | [1.0] |
