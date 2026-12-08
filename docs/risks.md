# Jukelet – Risk analysis

> Version 0.1 (draft, 2026-11-29). Covers every risk of `requirements.md` section 11, plus risks found during the
> bootstrap. All sources were read on **2026-11-29** unless a line says otherwise; "unconfirmed" marks a statement
> for which no primary source was found. Legal assessment is out of scope (section 11); published service rules
> are treated here as technical constraints.

Scales: **impact** on the 1.0 goals – high (a goal or a [1.0] requirement cannot be met as written), medium (met
with a visible limitation), low. **Likelihood** – that the risk materialises or already has.

## Summary

| ID | Risk | Likelihood | Impact | Main mitigation |
|---|---|---|---|---|
| R-01 | Spotify access model for self-hosted apps | Happened | High | Own app per household; guided setup; product complete without Spotify |
| R-02 | Spotify catalogue exploration | Happened | High | Tree provider port; library and search in 1.0; genre pack later |
| R-03 | Spotify service rules against product features | Present | High | Content-policy flags honoured by the core |
| R-04 | Country-dependent availability | Present | Medium | Per-account availability check at import and at play |
| R-05 | Position reading and takeover detection | Present | Medium | Capability-declared detection; own session record |
| R-06 | Announcements across outputs | Present | Medium | Strategy chain; pause-resume as the universal fallback |
| R-07 | Polish speech synthesis | Present | Medium | Engine as external program; cache and recordings |
| R-08 | Radio metadata missing | Present | Low | Defined "station does not say" path |
| R-09 | Other services' APIs | Present | Low | Self-hosted servers and RSS first |
| R-10 | ESP32 resources and toolchain | Likely | Medium (after 1.0) | Portable core, CI check, P4 first, measured feature split |
| R-11 | Card readers | Present | Low | Three reader classes behind one capability |
| R-12 | USB and discovery in Docker and on Windows | Present | Medium | Support tiers; Linux hosts only for devices in containers |
| R-13 | Time without internet | Present | Medium | Time with confidence; forward-only household date |
| R-14 | Many platforms, small team | Certain | High | Tiers, simulators, selective CI |
| R-15 | Spotify on the node's own audio output | Happened | Medium | Official client as user-installed external program |
| R-16 | Sonos local control | Possible | High | Two control paths; capability probing; second output type early |
| R-17 | Young plugin runtime standards | Possible | Medium | Contract in WIT; freeze late; linked mode |
| R-18 | Scope of 1.0 | Certain | High | Milestones with exit criteria; proposed re-tagging |
| R-19 | Agents and remote assistants | Present | Medium | LAN agents only; no exposure to the internet; confirmation outside the conversation |

---

## R-01 Spotify Web API: access, authorisation, limits

**Sources**
- Development mode changes: owner needs Premium, at most 5 authorised users, reduced endpoints, from 2026-02-11
  for new apps and 2026-03-09 for existing ones; endpoint changes for existing apps "postponed" –
  developer.spotify.com/blog/2026-02-06-update-on-developer-access-and-platform-security.
- If the owner's Premium lapses "the app will stop working" –
  developer.spotify.com/documentation/web-api/tutorials/february-2026-migration-guide.
- Client-ID limit raised from 1 to 25; quota counted per developer account –
  developer.spotify.com/blog/2026-07-23-web-api-quota-updates.
- Refresh tokens expire 6 months after authorisation; re-login needed –
  developer.spotify.com/blog/2026-06-18-refresh-token-expiration.
- Extended quota: organisations only, at least 250k monthly active users, since 2025-05-15 –
  developer.spotify.com/documentation/web-api/concepts/quota-modes (corrected on 2026-12-04: the post
  developer.spotify.com/blog/2025-04-15-updating-the-criteria-for-web-api-extended-access, named here before, gives
  the date and "established, scalable, and impactful use cases", and neither of the two criteria).
- Redirect URIs: HTTPS or loopback IP literal; `localhost` not allowed; flows listed are authorisation code (with
  PKCE) and client credentials; no device authorisation flow documented –
  developer.spotify.com/documentation/web-api/concepts/redirect_uri and `/concepts/authorization`.
- Rate limits: rolling 30-second window, lower in development mode, no numbers published –
  developer.spotify.com/documentation/web-api/concepts/rate-limits.
- Playback control requires Premium – developer.spotify.com/documentation/web-api/reference/start-a-users-playback.

**Read again on 2026-12-04** (row A1 of `plan-0.4.md`; every address under developer.spotify.com, checked that day).
All of the above stands, and nothing was published since 2026-08-13 (`/community`; `/blog` answered 404). Added:
- Refresh tokens: the six months count "from the moment of the user's original authorization", for apps new from
  2026-06-18 and existing ones from 2026-07-20; the token does not say when it was issued; when it has run out the
  token endpoint answers 400 `invalid_grant`; signing in again with the same scopes starts six new months –
  `/blog/2026-06-18-refresh-token-expiration`, `/documentation/web-api/tutorials/refreshing-tokens`.
- PKCE needs no client secret; an access token lives one hour; a refresh may return a new refresh token –
  `/documentation/web-api/tutorials/code-pkce-flow`, `/tutorials/refreshing-tokens`.
- A loopback redirect address may be registered without a port, the port being added in the request; this is
  "only supported for loopback IP literals" – `/documentation/web-api/concepts/redirect_uri`.
- A user who is not on the app's list can sign in, and every request of theirs is then answered 403 –
  `/documentation/web-api/concepts/quota-modes`.
- Two limits, told apart by the answer: the rate limit (429, "normally" with `Retry-After` in seconds) and the quota
  of development mode, counted for the developer account in buckets of endpoints of unpublished size (429 with
  `"reason": "QUOTA_EXCEEDED"`) – `/concepts/rate-limits`, `/concepts/quota-modes`,
  `/documentation/web-api/references/changes/july-2026`. No page says when a quota fills again.
- `GET /me` no longer gives `product`, `country`, `email` or `explicit_content` to a development-mode app, and since
  May 2026 gives `account_id` – `/references/changes/february-2026`, `/references/changes/may-2026`.
- Developer Terms, IX.8: access or single permissions that an app "has not used or accessed within a 90-day period"
  may be ended – `/terms`.

What this adds to the mitigation: the plugin keeps the day of each sign-in beside its tokens, since nothing else
tells when they run out, and treats `invalid_grant` as "authorisation needed"; it cannot check that an account has
Premium or is on the app's list before the first refusal, so the guided setup tests with a real request and reads
the 403; it tells a quota from a rate limit and waits accordingly; it tells two accounts apart by `account_id`.

**Impact** – High. A shared project app is not reachable, so every household registers its own app; the "10
minutes" goal cannot include Spotify (Q-03). A headless node cannot be a redirect target on the LAN. Sign-in
expires twice a year. On ESP32 the same applies, with less room for an authorisation UI.

**Mitigation**
1. The wizard guides app registration step by step, with the exact values to paste, and verifies each step.
2. Sign-in through a static relay page on the project's domain using PKCE, with "paste the address" as fallback
   (Q-03); the redirect URI to register is fixed and documented.
3. "Authorisation needed" is a first-class state with a badge, a panel notice and an optional reminder some weeks
   before expiry (F-SRC-9, S-19).
4. All requests go through the host's rate limiter with priorities; playback before exploration (A-6).
5. Several accounts per source, each a listed user of the household's app (F-SRC-10).
6. Every 1.0 exit criterion is demonstrable without Spotify (Q-01).

**Residual** – The rules have changed four times in two years; further tightening is likely. The plugin is the
only place that knows them.

## R-02 Exploring the Spotify catalogue

**Sources**
- Removed for new and development-mode apps on 2024-11-27: category playlists, featured playlists,
  recommendations, related artists, audio features – developer.spotify.com/blog/2024-11-27-changes-to-the-web-api.
- Removed in February 2026: browse categories, new releases, artist top tracks, batch GET endpoints, the
  `popularity`, `followers` and `available_markets` fields; search `limit` at most 10 –
  developer.spotify.com/documentation/web-api/references/changes/february-2026.
- Artist `genres` is marked deprecated on the reference page (date unconfirmed).
- Genre data elsewhere: MusicBrainz genres, relationships and URLs (including Spotify artist links) are CC0, while
  "tags (including genre associations)" are CC BY-NC-SA 3.0 – musicbrainz.org/doc/MusicBrainz_Database; Wikidata is
  CC0 with properties for genre (P136), subclass (P279) and Spotify artist ID (P1902) –
  wikidata.org/wiki/Wikidata:Licensing; Every Noise at Once is a static snapshot "through 2023-11-19" with no
  licence stated – everynoise.com.

**Read again on 2026-12-04** (every address under developer.spotify.com, checked that day). The above stands.
Added:
- The contents of a playlist "are only returned for playlists the user owns or collaborates on"; of any other,
  only the metadata, and `GET /playlists/{id}/items` answers 403 –
  `/documentation/web-api/tutorials/february-2026-migration-guide`,
  `/documentation/web-api/reference/get-playlists-items`. Spotify's own and algorithmic playlists were taken from
  development-mode apps on 2024-11-27 already (`/blog/2024-11-27-changes-to-the-web-api`).
- Also removed in February 2026: `GET /users/{id}`, `GET /users/{id}/playlists`, an album's `label` and
  `album_group`, a track's `linked_from`; the library's "save", "remove" and "contains" endpoints became
  `/me/library` and `/me/library/contains`, a playlist's `/tracks` became `/items`; `external_ids` came back in March
  2026 – `/references/changes/february-2026`, `/references/changes/march-2026`.
- Search gives 5 results when `limit` is not written, 10 at most, up to an `offset` of 1000; an artist's albums
  come 10 at most a request too, as its reference page says today – `/reference/search`,
  `/reference/get-an-artists-albums`. Search matches as Spotify chooses; no page promises a match on the start of
  a word.
- "Audiobooks are only available within the US, UK, Canada, Ireland, New Zealand and Australia markets" –
  `/reference/search`.
- An artist's `genres`, `followers` and `popularity` are marked deprecated on `/reference/get-an-artist`; the date
  is still unconfirmed.

What this adds to the mitigation: a playlist the account follows but does not own is an item that can be shown
and, as far as the documents say, started as a whole by its URI, and has no list of entries (to be tried in row
A2 or C1 of `plan-0.4.md`); an artist with many albums costs a request for every ten.

**Impact** – High for F-EXP-1 and F-EXP-2 as written: a "category → artists" tree cannot be built from the API.
The PoC's `show_top_tracks` behaviour is also affected once the postponed changes reach older apps.

**Mitigation**
1. Tree provider port with three implementations (ADR 0016); the mechanism ships in 1.0 on radio, files, RSS and
   the Spotify library.
2. A genre dictionary pack built outside the device from CC0 data (Wikidata genre hierarchy and artist
   identifiers; MusicBrainz genre list and artist links) is [arch]. MusicBrainz genre *associations* are
   non-commercial share-alike and are not used.
3. Letter search works within the 10-result limit through paging, caching and a request budget.
4. "Top tracks" becomes a capability of the source; where absent, the artist screen shows albums only.

**Residual** – Spotify exploration in 1.0 is narrower than the original vision. A dictionary pack needs
maintenance and a way to order artists without popularity.

## R-03 Service rules that touch product features

**Sources** – Spotify Developer Policy and Developer Terms version 10, both effective 2025-05-15
(developer.spotify.com/policy, `/terms`): no products "targeted to children"; no device may "segue, mix, re-mix,
or overlap any Spotify Content with any other audio content"; no voice control of Spotify; no alarm functionality
without written approval; no playback without showing cover art and metadata; only "temporary caching" of
metadata and cover art; streaming applications "for private personal use".

**Read again on 2026-12-04** (developer.spotify.com/policy, `/terms` and `/compliance-tips`, checked that day; the
clauses were asked for twice, through a tool that retells pages). Both documents still carry the date 2025-05-15,
the terms the version 10, and the clauses above stand, with their numbers: policy III.8 (children), III.7
(overlap), III.3 (voice), III.1 (alarms), II.5 (cover art and metadata), terms IV.3.2 (caching), III.1.a (private
personal use). The first reading left out:
- Policy III.8 goes on: people known or suspected to be children are to be blocked from the product.
- Policy III.5: "Do not create any product or service which is integrated with streams or content from another
  service." III.11: no product that mimics or replaces "a core user experience of Spotify" without written
  permission. III.9: no transfer of data to another service, but for a user moving their own data.
- Policy II.4: content shown "must clearly attribute the content as being supplied and made available by Spotify",
  and metadata and cover art "must be accompanied by a link back". Compliance tips: "do not modify, crop or adjust
  artwork".
- Terms II.1 and III.1.a: the licence is for use "on Approved Devices", which "means only desktop computers,
  laptops, netbook PCs, tablets, mobile, and such other devices that we approve in writing from time to time".
- Terms IV.3.1: "Do not store Spotify Content indefinitely"; "use reasonable efforts to ensure that any data you
  display to users is the most up to date data available through the Spotify Platform, and to delete older data".
  No clause gives a time. Spotify Content includes metadata, cover art, playlists and user data (II.8).

What this means for the project, as technical constraints (section 11 leaves the legal reading out):
- The cache lifetime of flagged items (decision D90 of `plan-0.4.md`) has no number to take from the terms. They
  ask for three things: not for ever, refreshed when the service can be reached, older data deleted. The cache
  of 0.3 asks the source again behind what it shows and drops what was not used for 30 days; a lifetime that the
  plugin states bounds how long an entry may be shown without having been confirmed.
- A tile of a Spotify item is its cover with marks drawn over it (badges, the label's bar) and cut to the key:
  F-TILE-1 and F-TILE-3 meet the tip on artwork, and a key has no link. The flag "artwork as given" is in the plugin
  contract since 0.11 (D169 of `plan-0.4.md`), and since 2026-12-05 a tile draws such a picture whole with its
  marks beside it; the link back and the attribution wait for a page (0.5).
- Policy III.5 and the "Approved Devices" of the terms were not before the owner when Q-01 was decided. They do
  not change what the plugin can technically do, and the mitigation below is unchanged; they are put to the owner
  as an input to Q-01 (`open-questions.md`, section 1.1).

**Impact** – High. V-4, F-OUT-7, F-ACT-8, F-RULE-2 (alarm), F-EXP-4 (voice), NF-OFF-3 (persistent cache) and
screenless surfaces all meet a clause.

**Decided 2026-12-08** (D168 of `plan-0.4.md`): the owner read III.5, III.8 and the "Approved Devices" and kept
Q-01. The Spotify plugin stays in the project's repository, linked into `jukeletd` through a feature that a build may
leave out; whether the project's own builds carry it is decided at the first release. Whether Spotify's items may
stand beside other sources' in a queue or a collection (III.5) is D438, open.

**Mitigation** – Decision Q-01: content-policy flags that the core honours as a general mechanism (ADR 0015):
pause-and-resume instead of overlay for flagged content, no flagged content in alarms, a cache lifetime for
flagged metadata, a panel warning for surfaces without now-playing display. Project texts describe a home jukebox
with parental controls among its uses. The Spotify plugin stays optional and replaceable.

**Residual** – Whether a given household's use is within the service's rules is that household's matter with the
service; the project documents the rules it knows and does not help to get around them.

## R-04 Country-dependent availability of content

**Sources** – The `available_markets` field and the `/markets` endpoint were removed for development-mode apps in
February 2026 (changelog above); single-item requests remain and reflect the signed-in account's market.
Audiobook availability by market: unconfirmed in this review.

**Read again on 2026-12-04** (developer.spotify.com, checked that day). The removal stands. Audiobooks, unconfirmed
before: "only available within the US, UK, Canada, Ireland, New Zealand and Australia markets"
(`/documentation/web-api/reference/search`). The account's own `country` is no longer given by `GET /me`
(`/documentation/web-api/references/changes/february-2026`), so the plugin cannot name the market it asks for; with
a user's token "the user's account country takes priority" over a `market` parameter (`/reference/search`). What
tells that an item does not play is its `restrictions.reason` (`market`, `product`, `explicit`), which an album
carries only when one applies (`/reference/get-an-artists-albums`); other kinds of item were
not read for it.

**Impact** – Medium. A pack, series or card made in one country may point at items that do not play in another
(F-COL-3). Availability can only be learned by asking for each item with the target account, one request each.

**Mitigation** – The import check asks the source per item and account within the request budget and reports the
result before applying (S-13); unavailable items stay visible with the ⚠️ badge (PoC behaviour); series entries
that become unavailable are kept and marked (ADR 0012); packs may list alternates for an entry (a proposal for
the pack format).

## R-05 Reading the playback position and detecting takeover

**Sources**
- Spotify: `GET /me/player` returns `progress_ms`, a `timestamp` of the last state change and the active device;
  there is no push channel – developer.spotify.com/documentation/web-api/reference/get-information-about-the-users-current-playback.
- Sonos: SoCo (0.32.5, 2026-11-25) subscribes to transport, rendering and topology events, falling back to
  polling when the speaker cannot reach the listener – github.com/SoCo/SoCo. Whether position is evented:
  unconfirmed (it is polled in practice). Spotify Connect playback appears on Sonos with a distinct URI scheme
  (SoCo source), which lets a Sonos output tell service-side from Connect playback.
- The PoC reads no position at all.

**Read again on 2026-12-04** (developer.spotify.com, checked that day). `GET /me/player` stands as described
(`progress_ms`, `timestamp` "of when the playback state last changed", `is_playing`, `item`, `context`, `device`),
needs the scope `user-read-playback-state`, and no push channel is documented for the Web API. Added:
- A device with `is_restricted` accepts no command of the Web API; "Some device models are not supported and will
  not be listed"; a device's `id` is "not guaranteed" to stay the same –
  `/documentation/web-api/reference/get-a-users-available-devices`. Whether the reference speaker is listed and
  unrestricted is for row A2 of `plan-0.4.md` to see.
- With the player endpoints "the order of execution is not guaranteed" – `/reference/start-a-users-playback`,
  `/reference/transfer-a-users-playback`. A start at a position is `position_ms` of the same request.
- Every reading of the position is a request against the quota of R-01, whose size is not published.
- Soloist's local API does push: `position_sync` with a position, the wall-clock time it was measured at and the
  speed, and `playback_state`, `device_changed` – `/documentation/soloist/reference/websocket-api`.

**Impact** – Medium. F-PRG-1, F-PRG-6 and the session model depend on it; accuracy differs per output.

**Mitigation** – Outputs declare `position`, `position-events` and `external-change-events` (plugin API). The core
keeps its own record of what it started and compares it with what the output reports (ADR 0014); with events the
detection is immediate, with polling it is within the poll interval, and an output with neither is limited to
"stopped unexpectedly". Polling of a remote API respects the request budget. Check 1 of ADR 0002 verifies event
subscriptions from Rust on the real speaker.

## R-06 Announcements on different outputs

**Sources**
- Sonos `audioClip`: "All Sonos players running S2 software support audioClip"; a clip "may be mixed with any
  playing content" – docs.sonos.com/reference/audioclip and `/audioclip-loadaudioclip-playerid`. The local
  WebSocket on port 1443 is not in Sonos's public documentation; it is used by Home Assistant through
  github.com/jjlawren/sonos-websocket (0.2.0, 2026-06-12). Behaviour over Spotify Connect or radio specifically:
  unconfirmed.
- Sonos snapshot: "if a cloud queue was playing it will not restart" (SoCo `snapshot.py`); a Spotify Connect
  session could not be restored – github.com/SoCo/SoCo/issues/875 (open since 2021).
- Spotify Web API: no announcement feature; playback can be started with context, offset and position.
- UPnP/DLNA and Chromecast: no announcement primitive found (unconfirmed); Home Assistant plays through
  Chromecast's default media receiver.

**Impact** – Medium. F-OUT-7 and everything spoken (F-ACT-8 to F-ACT-10, F-RULE-5). The PoC has no experience
with restoring state.

**Mitigation** – ADR 0021: the output declares strategies; the core restores from its own session record, not from
the device's snapshot; failed restores leave the session paused at the stored position. The Sonos plugin probes
for the local clip interface and falls back to pause-and-resume. A hardware test measures latency and restore
success per strategy on the reference speaker before the feature is called done; the result decides the default.

**Measured** (row D1 of `plan-0.3.md`, section 4, 2026-12-04) – On the reference speaker (software 98.0-82170, local API
1.55.0) `pause-resume` through a node played the clip 0.1–0.4 s after the request; a recording came back at its position
about 4 s later for a clip of 3.3 s, a radio station from its live point about 6.5 s later (2.3 s of it the speaker
reopening the stream), at the volume it had, in every run. With nothing playing the clip played and the speaker stayed
stopped. The speaker answers the local `audioClip` and lists `AUDIO_CLIP` among its capabilities; a clip played over a
recording, which the speaker lowered under it and raised again, and the recording went on without a gap; when the clip
became audible was not measured. Behaviour over Spotify Connect stays unmeasured. Whether the plugin uses `audioClip`,
and with which key, is the owner's choice (D40).

## R-07 Polish text-to-speech

**Sources**
- Piper: github.com/OHF-Voice/piper1-gpl, GPL-3.0, version 1.9.0 (2026-12-03, checked 2026-12-04; the Python module
  is now `piper_tts`, `piper` a deprecated alias), "looking for maintainers"; the
  earlier MIT repository is archived; it embeds espeak-ng (GPL-3.0). Polish voices at
  huggingface.co/rhasspy/piper-voices: `darkman-medium`, `gosia-medium`, `mc_speech-medium`, `mls_6892-low`,
  `bass-high`.
- sherpa-onnx 2.0.3 (2026-11-22), Apache-2.0, lists those voices and further Polish ones –
  k2-fsa.github.io/sherpa/onnx/tts/all/Polish/. Since 2.0.0 (pull request 4055, "GPL-free") it bundles neither
  espeak-ng nor piper-phonemize, so its Polish Piper voices need their phonemes from outside, which for Polish means
  espeak-ng (GPL-3.0); checked 2026-12-04. Its copies of `darkman` and `gosia` are older models than those on Hugging
  Face. Supertonic 3, which it also lists, reads text with its own frontend and needs no espeak-ng; its weights are
  under the BigScience Open RAIL-M licence, which restricts uses, and its code is MIT.
- Kokoro and MeloTTS: no Polish. RHVoice 1.18.5 lists Polish (engine LGPL-2.1+).
- ESP32: Espressif's esp-tts "Only supports Chinese language" – github.com/espressif/esp-sr.
- Real-time factors on Raspberry Pi and the handling of mixed-language text: no published figures found; D1 measured
  them (below).

**Impact** – Medium. Speed on a Raspberry Pi 4 was measured in D1 (below), on a 5 and a Zero 2 W it was not; the
common engine's licence conflicts with linking under Q-10; no on-chip Polish speech for ESP32.

**Mitigation** – Speech is an extension point with a cache and pre-synthesis of fixed utterances (ADR 0021), so
speed matters only for dynamic text. The local engine runs as an external program on Full. A measurement task in
milestone 0.3 records synthesis time for typical utterances on a Raspberry Pi 4, 5 and Zero 2 W and listens to
English titles read by Polish voices; the result picks the default voice and decides whether titles get a
language hint. Lite and Embedded use cached, recorded or remotely synthesised speech (ADR 0008). The licence of
any engine the image installs is settled with Q-10.

**Measured** (row D1 of `plan-0.3.md`, section 4, 2026-12-04) – On a Raspberry Pi 4B the Piper medium voices speak about
three times faster than real time (RTF 0.30–0.35): about 1 s for a short sentence and 3–4 s for 26 words, with a cold
start of 3.2–3.7 s. sherpa-onnx with the same voices reaches RTF 0.4 at four threads but loads a voice in 5.6–6.6 s.
Piper's `bass-high` (RTF 2.3) and Supertonic 3 (RTF 2.6, 35 s for 26 words) are slower than real time on that board, so
there they can speak only what is made ahead. A Raspberry Pi 5 and Zero 2 W were not measured; the project had none
free. With every Polish Piper voice, in either engine, the text goes through espeak-ng, which is GPL: under `AGENTS.md`
it may run only as a separate program, as ADR 0021 already has the engine run. espeak-ng reads English titles by Polish
rules ("Queen" as `ɡvˈin`). The owner listened to six voices: Supertonic 3 read English titles best, and `gosia` has the
nicest voice.

**Decided** (D109 and D135 of `plan-0.3.md`, 2026-12-04) – Jukelet bundles no engine and no weights; a household chooses
its own, and a node without one uses recorded and cached speech (D109). The documents and examples recommend Supertonic
3 first: it reads English titles best and needs no espeak-ng (D135). On a Raspberry Pi 4 it can speak only what is made
ahead without a wait: fixed utterances are made ahead (D3), and dynamic text such as a title takes several seconds
there. The use restrictions of its weights under Open RAIL-M are shown beside it (D109). Whether titles get a language
hint is settled in D3.

## R-08 Radio metadata

**Sources** – ICY: the client sends `icy-metadata: 1` and reads `StreamTitle`; HLS carries ID3 frames; Sonos reads
only `StreamTitle` – docs.sonos.com/docs/supported-audio-formats. The radio-browser directory today: 53,434
stations, 64.5 % with an HTTPS stream address (47.2 % of the 940 Polish ones), 6.6 % HLS –
docs.radio-browser.info and the live API. No study of how many stations send a usable `StreamTitle` was found.

**Impact** – Low. "What's this song" and the now-playing tile sometimes have nothing to say; many stations send
slogans instead of titles.

**Mitigation** – The now-playing service marks metadata as absent or unstructured; the spoken template has a
"station does not say" variant (S-03); the radio source may add a station API plugin per broadcaster later; a
song-recognition plugin is [arch]. The share of HTTPS and HLS streams confirms the need for the stream proxy for
outputs that want plain HTTP (the PoC's Sonos path), although Sonos documents HTTPS and HLS support, to be
verified on the reference speaker.

## R-09 SoundCloud and other services for new apps

**Sources**
- SoundCloud: registration open; terms (effective 2024-03-30) forbid offline access and any "alternative digital
  content service" – developers.soundcloud.com/docs/api/terms-of-use.
- YouTube Music: no official API – developers.google.com/youtube/v3/docs.
- Apple Music: MusicKit for Apple platforms, Android and the web; Linux not mentioned –
  developer.apple.com/musickit.
- Tidal, Deezer, Qobuz: status unconfirmed (portals unreadable or app creation reported disabled).
- Self-hosted: Jellyfin, Navidrome (Subsonic and OpenSubsonic) and Plex have open, documented APIs –
  navidrome.org/docs/developers/subsonic-api, developer.plex.tv/pms.

**Impact** – Low for 1.0 (F-SRC-4 is [arch]); it shapes which community plugins are realistic.

**Mitigation** – RSS podcasts move into 1.0 (F-SRC-8); the first [arch] sources are the self-hosted servers
(scenario S-12 uses Jellyfin); commercial services depend on their terms and are left to plugin authors.

## R-10 ESP32-S3 and ESP32-P4

**Sources**
- Chips: S3 – 512 KB SRAM, Wi-Fi and BLE, full-speed USB host; P4 – 768 KB SRAM, up to 32 MB PSRAM, high-speed
  USB, Ethernet MAC, hardware JPEG, "does not support Wi-Fi natively" (a C6 co-processor is used) –
  espressif.com product pages and docs.espressif.com (wifi-expansion guide).
- TLS heap in ESP-IDF's example: about 42 KB, about 22 KB with dynamic buffers – docs.espressif.com mbedtls page.
- Rust: esp-hal 1.2.3 (2026-11-26) lists S3 and P4 (P4 revision 3.0 or later); Wi-Fi crate in beta; the `std`
  route is community-maintained on Tier 3 targets with nightly – github.com/esp-rs/esp-hal, github.com/esp-rs/esp-idf.
- USB host from Rust: an Embassy-based host driver exists in esp-hal; HID class support unconfirmed. In C the
  HID host driver is `espressif/usb_host_hid` 1.2.1.
- Plugins: Wasmtime has no Xtensa backend and RISC-V 32-bit bare metal is Tier 3; WAMR runs on S3 and P4 but has
  no Component Model.
- Boards: M5Stack Tab5 (P4, 32 MB PSRAM, C6) about $55–60; Waveshare ESP32-P4-WIFI6 from $13.99.

**Impact** – Medium, after 1.0. Risks: Stream Deck image upload over full-speed USB on S3; memory for large JSON
responses and artwork; fonts with diacritics and emoji in flash; no runtime plugins; P4 boards with an early chip
revision are not supported by esp-hal; history space.

**Mitigation** – P4 is the main target, S3 reduced (NF-PLAT-4). The portable core has no I/O and is built for
both targets in CI from the first commit (ADR 0003); the firmware picks its host route at the Embedded milestone.
Linked plugins only (ADR 0004). Subset fonts and monochrome emoji, rollups-only history, streaming JSON parsing
in source plugins, hardware JPEG on P4 (ADR 0008). A Stream Deck protocol crate independent of the USB transport
is written for the host first. The Embedded milestone starts with measurements: USB image upload on S3 and P4,
heap with TLS and one artwork decode, flash wear of the candidate stores.

## R-11 RFID/NFC readers

**Sources**
- Phoniebox (RPi-Jukebox-RFID 3.6.0) distinguishes "place" from "swipe" readers; place-capable: RDM6300, MFRC522
  over SPI, PN532 over I2C; "not all USB readers are place-capable" – github.com/MiczFlor/RPi-Jukebox-RFID
  documentation.
- TonUINO detects removal by polling an MFRC522 with a debounce of three polls – github.com/tonuino/TonUINO-TNG.
- PC/SC readers report card presence and removal through `SCardGetStatusChange`; pcsc-lite 2.5.4; Rust `pcsc`
  2.9.0 covers Windows, macOS and Linux – pcsclite.apdu.fr, docs.rs/pcsc. The ACR122U "has reached its
  end-of-life"; the ACR1252U is its current relative – acs.com.hk.
- PN5180 reads ISO 14443, ISO 15693 and FeliCa – nxp.com. Card types read by RC522 and PN532: unconfirmed here.

**Impact** – Low. Three classes of reader behave differently; the cheapest (USB keyboard emulation) cannot detect
removal and types into whatever has keyboard focus.

**Mitigation** – One card-reader surface contract with the `card-removal` capability (plugin API). Three
first-party drivers: keyboard-emulating readers read exclusively from their input device on Linux; PC/SC readers
(removal detection, all desktop systems); SPI and I2C modules on Raspberry Pi and later ESP32, with debounced
removal by polling. The hardware list (OSS-7) records removal detection per reader. Scenario S-02 states the
behaviour for both kinds.

## R-12 USB/HID and network discovery in Docker and on Windows

**Sources**
- Docker on Linux: devices are assigned at container creation; `--device` "cannot be safely used with ephemeral
  devices"; hot-plug needs a device cgroup rule and a node created afterwards –
  docs.docker.com/reference/cli/docker/container/run.
- Docker Desktop "does not support direct USB device passthrough"; USB/IP is the route; host networking is
  opt-in, layer 4 only – docs.docker.com/desktop and `/engine/network/drivers/host`. Multicast there: unconfirmed.
- Windows with WSL2: usbipd-win 5.3.0; an attached device is unavailable to Windows – learn.microsoft.com
  (updated 2026-06-02).
- Stream Deck: Elgato publishes the HID protocol – docs.elgato.com/streamdeck/hid; Linux needs udev rules per
  product ID; conflict with a running Elgato application on Windows: unconfirmed.

**Impact** – Medium. NF-PLAT-2 cannot hold on Docker Desktop; Windows needs care around the vendor's software.

**Mitigation** – Support tiers (ADR 0025): Docker with devices and discovery is supported on Linux hosts, with the
cgroup rule and host networking documented and tested, including unplugging; Docker Desktop runs demo mode.
Windows is tier 3 with a documented note about the vendor application. The packages install udev rules. The
hardware pipeline covers hot-plug on Linux natively and in a container.

## R-13 Time without internet

**Sources**
- Only the Raspberry Pi 5 has a clock on board, and it keeps time without power only with a battery –
  raspberrypi.com/documentation/computers/raspberry-pi.html.
- Raspberry Pi OS: the Bookworm image installs `fake-hwclock`; the current image builder (Trixie) uses
  `systemd-timesyncd`, which saves the time at each synchronisation and starts from it –
  github.com/RPi-Distro/pi-gen, manpages.debian.org (systemd-timesyncd).
- ESP32: the RTC timer persists across resets "with the exception of power-on resets" – docs.espressif.com
  (system time).

**Impact** – Medium. Without care a restart either resets a daily limit or freezes it (the PoC does the former
when the date differs).

**Mitigation** – ADR 0018: time with a confidence; a household date that only moves forward and advances under
uncertain time only by measured running time; schedules do not fire under uncertain time unless told to; the time
service persists the clock itself, so it does not depend on which operating-system mechanism is present; a user
can reset a counter. Scenario S-27 is an automated test.

## R-14 Cost of many platforms for a small team

**Sources** – `requirements.md`: 149 [1.0] tags; four operating systems, containers, a system image, three
release channels (section 6). Assumption Q-04: one person with AI agents.

**Impact** – High. The likeliest way for 1.0 not to happen.

**Mitigation** – Support tiers with Linux as tier 1 (ADR 0025); everything testable in simulators so that CI, not
a person, covers the matrix (`architecture/test-strategy.md`); one static binary per platform; first-party
plugins in the monorepo (ADR 0019); milestones that each leave a usable product (`roadmap.md`); the hardware list
maintained by the community (OSS-7).

## R-15 Spotify on the node's own audio output

**Sources**
- Spotify Soloist: an official closed-binary headless Connect client for Linux (aarch64, armv7l, x86_64), macOS
  and Windows; output through PipeWire or PulseAudio; authorised with a per-user key from the developer dashboard
  plus pairing from the Spotify app; a local WebSocket API with play, pause, seek, volume, queue and state events;
  "Do not redistribute Spotify Soloist archives or binaries directly"; builds expire after 90 days –
  developer.spotify.com/blog/2026-08-13-introducing-spotify-soloist and `/documentation/soloist/…`.
- librespot 0.8.0 (2025-11-10): maintainers report on 2026-11-07 that audio keys are blocked for many accounts,
  with a relayed statement that "these devices are being phased out" – github.com/librespot-org/librespot/issues/1649.
- cspot (ESP32): no releases; open reports of playback failing since March 2026 – github.com/feelfreelinux/cspot.

**Read again on 2026-12-04** (developer.spotify.com, checked that day; librespot and cspot were not read again).
The Soloist lines stand, but for its audio back ends, which are on pages not read this time. Added:
- Builds: Linux aarch64, armv7l and x86_64, macOS on Apple Silicon, Windows x86_64; one stops 90 days "after their
  build date" with exit code 10, and `--version` gives the build's time –
  `/documentation/soloist/reference/downloads-and-updates`.
- The key is made in the dashboard by an account with Premium, one for each user, and given at every start; sign-in
  is by choosing the device in the Spotify app on the same network, and the session is kept in the data folder
  (`/documentation/soloist/concepts/authentication`). "A Premium account is needed to set up Spotify Soloist, but
  once it's running both Free and Premium users can connect" (`/blog/2026-08-13-introducing-spotify-soloist`).
- The WebSocket API is off unless started with `--ws ADDR:PORT`, and has "no built-in client authentication,
  authorization, TLS": it is to be bound to the node itself. `play` takes a `uri` (a track, an album, a playlist,
  an episode), so the node can start an item without the Web API's player; `seek`, `set_volume`, `pause`,
  `activate` and `deactivate`; events `playback_state`, `position_sync`, `track_changed`, `device_changed`. A
  `command_result` says a command was taken, not that playback changed. No version or promise of stability is
  given – `/documentation/soloist/reference/websocket-api`.
- Using it means accepting "the Spotify Terms and Conditions of Use" (`/documentation/soloist`). No page read says
  whether the Web API lists a Soloist device.

For row A3 of `plan-0.4.md`: what remains to be tried by hand is whether `play` with a `uri` starts an item on a
device nobody chose in the app, how long a kept session lasts, and what an expired build does to a running node.

**Impact** – Medium. A Raspberry Pi with only a DAC cannot play Spotify without a receiver (Q-11). The unofficial
receivers named in F-OUT-4 are failing; the official one may not be bundled and needs updating every 90 days. On
ESP32 there is no working receiver.

**Mitigation** – An output plugin that drives a user-installed Soloist as an external program (ADR 0004): the
wizard explains installation, the plugin checks the version and warns before expiry. It is proposed for [1.0]
subject to a hands-on evaluation in milestone 0.4 (Q-11). librespot and cspot stay [arch] and are not planned.
The Embedded variant controls Spotify on network speakers and Connect devices only (ADR 0008).

**Read for row A3 of `plan-0.4.md`** (2026-12-04; the other pages under
`developer.spotify.com/documentation/soloist`, the post of 2026-08-13 with its update of October, and
`github.com/spotify/soloist`). Nothing was installed: see the last point. Added to the reading above:

- **Audio.** On Linux it plays through PipeWire, else PulseAudio (`--pipewire-device` chooses a node); no ALSA output
  is documented and no configuration file is read (`/concepts/overview`, `/reference/command-line`). The node's own
  output plays through ALSA (ADR 0030), so a machine without PipeWire or PulseAudio needs one of them for this output
  alone. The aarch64 build is "primarily tested" on a Raspberry Pi 3 A+ with a Debian 13 system
  (`/tutorials/getting-started`).
- **How it is obtained.** Archives at fixed addresses on `soloist-builds.spotifycdn.com`
  (`soloist_release_<arm64|arm32|x86_64>.tar.gz`), one current build for each platform, with no version in the name
  and no checksum or signature on the page. A `HEAD` request without a sign-in was answered with 200 on 2026-12-04
  (13 to 14 MB, last changed that day). No application to Spotify and no review is asked for: the gate is the key,
  which the dashboard page "Spotify Soloist API Key" gives after "the Spotify Terms and Conditions of Use" are
  accepted. The key "is for the person who generated it", may not be shared, published or put into distributed
  scripts, and can be revoked; no expiry of the key is stated. The repository on GitHub shows a README and the issue
  tracker: no source, no release, no licence.
- **Redistribution.** "Do not redistribute Spotify Soloist archives or binaries directly. Link users to this page
  instead" (`/reference/downloads-and-updates`). Nothing is said of images, containers, packages or installers that
  fetch it; the Homebrew cask `spotify-soloist` fetches from Spotify's address when it is installed. The pages do not
  say how the Developer Terms apply.
- **Expiry.** The remaining time is logged at start and a warning comes before the end. Updating is by hand:
  download, replace the executable, restart. No self-update is described, and no way to learn that a newer build
  exists other than `--version` against a new download.
- **The local interface.** `play` takes no start position: a start at a position is `play` and then `seek`
  (`position_ms`). Further commands: `skip_next`, `skip_prev`, shuffle and repeat, `add_to_queue` (tracks only),
  `get_state`, `get_queue`, `get_auth_state`. `position_sync` is sent "whenever the position anchor changes", and a
  client reckons the position between two of them. A second mode, `--single-track URI`, plays one item and exits.
- **What this means for an image.** An image or a package of Jukelet may not contain the program, and a copy older
  than 90 days would not start. The key cannot be shipped either. The household downloads the build, makes a key and
  pairs the device itself, and a new build must be fetched at least every 90 days. Whether an installer or a timer
  of the project that downloads from Spotify's address on the household's machine redistributes "directly" the pages
  do not say; only Spotify can.
- **Not verified.** Nothing was downloaded, no key was made and no agreement accepted, since each is done in the
  owner's name. The part of A3 by hand is still to do: install on a Linux machine; drive play, pause, seek, volume
  and state over the WebSocket; compare `position_sync` with the clock; and the three questions that end the reading
  above. Not found on the pages: audio quality settings, behaviour offline, several instances or accounts on one
  machine.

## R-16 Sonos local control

**Sources** – Sonos's "Connection Security" settings include a UPnP switch (on by default; Sonos calls the
protocol "unsupported") and an Authentication switch (off by default) –
support.sonos.com/en-us/article/adjust-connection-security-settings (undated; reported since mid-2025,
unconfirmed). Home Assistant states "UPnP must be enabled". One user report of an HTTP 403 on a local
service-registration call on firmware 95.0 (2026-05-26), without a vendor reply – en.community.sonos.com.

**Impact** – High if it materialises: Sonos is the reference speaker, and local control rests on a protocol the
vendor no longer supports and can switch off.

**Mitigation** – The Sonos plugin detects the setting and tells the user what to enable. Two control paths are
kept apart inside the plugin (UPnP for transport and queue; the local clip interface for announcements) so that
one can change without the other. A second output type (the node's own audio output, then a generic UPnP/DLNA
renderer) is delivered early, so "no device is special" (V-6) is tested by more than one implementation. The
hardware pipeline runs against current firmware nightly to notice changes.

## R-17 Plugin runtime standards are young

**Sources** – WASI 0.2.0 (2024-04-24), 0.3.0 (2026-06-11), 1.0 undated – wasi.dev/roadmap. Wasmtime 51.0.0:
Component Model and its async support at Tier 1 – docs.wasmtime.dev/stability-tiers.html. Guest tooling:
cargo-component idle since 2025 with the README pointing to the upstream `wasm32-wasip2` target; ComponentizeJS
"experimental".

**Impact** – Medium. The plugin contract could be frozen on an interface style that the ecosystem then leaves.

**Mitigation** – The contract is WIT, independent of a runtime; the choice between WASI 0.2 and 0.3 is made
before the freeze at milestone 0.7, after first-party plugins have exercised it in both hosting modes; the host
supports two major versions of the contract (ADR 0004).

## R-18 Scope of 1.0

**Sources** – `requirements.md` and V-5; decision Q-04.

**Impact** – High. See `roadmap.md`, which orders the work so that each release is usable and lists requirements
proposed for re-tagging.

## R-19 Agents and remote assistants

**Sources** – MCP revision 2026-07-28: stateless requests, authorisation optional and OAuth 2.1-based when used –
modelcontextprotocol.io/specification/2026-07-28. Claude connects to remote servers "from Anthropic's cloud
infrastructure" and needs a public endpoint – support.claude.com (custom connectors); ChatGPT needs a public
HTTPS endpoint or a tunnel, and custom servers are "web only" – help.openai.com; the Gemini command-line client
connects from the device – github.com/google-gemini/gemini-cli.

**Impact** – Medium. The scenario "an assistant on a phone" needs the node reachable from the internet, which the
owner ruled out as an unnecessary security risk (Q-09); the phone apps of Claude and ChatGPT therefore cannot
control Jukelet. The protocol itself changed incompatibly within a year.

**Mitigation** – 1.0 supports agents on the LAN only (stdio and Streamable HTTP); there is no tunnel recipe and
the node refuses requests from outside the local network (NF-SEC-8, threat model 4.10); a user on a phone uses
the WebUI. Agents authenticate with scoped tokens only, with no OAuth server on the node; a client that insists
on OAuth uses the stdio bridge. The MCP adapter is the only code that knows the revision (ADR 0007); privileged operations wait for
confirmation by a person on the LAN (ADR 0023).

---

## Review

This analysis is revisited at every milestone: sources are re-read, dates updated, and risks whose mitigation
was implemented are closed with a link to the test that shows it.
