# audioclip-check

Throwaway evidence for row D1 of `docs/plan-0.3.md` (D40): whether a Sonos speaker answers its native `audioClip`,
the clip that it plays over what it plays. It is not built on; whether the Sonos plugin uses this interface is the
owner's choice after the record in section 4 of the plan.

The interface is the speaker's local WebSocket API on port 1443 (subprotocol `v1.api.smartspeaker.audio`), which is
not in Sonos's public documentation. It asks for an API key in the header `X-Sonos-Api-Key`; this repository holds
none, so the key is given in the environment.

```text
SONOS_API_KEY=<key> python3 -I audioclip_check.py <speaker-address>                       # capabilities only, silent
SONOS_API_KEY=<key> python3 -I audioclip_check.py <speaker-address> <clip-url> [volume]   # plays the clip
```

Only the standard library is used (a minimal WebSocket client over TLS; the speaker's certificate is self-signed).
With a clip it makes sound: ask the owner of the speaker first.
