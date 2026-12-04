#!/usr/bin/env python3
"""Questions that need no playback: what the speaker knows of the Spotify service, and which read-only endpoints
of the Web API answer for the app of the credentials file.

    JUKELET_SPIKE_CREDENTIALS=... python3 readonly.py speaker
    JUKELET_SPIKE_CREDENTIALS=... python3 readonly.py api
    JUKELET_SPIKE_CREDENTIALS=... python3 readonly.py search "<words>" [track|album|playlist|episode]
"""

import re
import sys
import urllib.error
import urllib.request

from lib import SoapFault, Spotify, find_speaker, log


def speaker_services():
    speaker = find_speaker()
    listing = speaker.soap("MusicServices", "ListAvailableServices")
    descriptors = listing.get("AvailableServiceDescriptorList", "")
    types = listing.get("AvailableServiceTypeList", "").split(",")
    log(f"MusicServices: {len(re.findall('<Service ', descriptors))} services offered, type list of {len(types)}")
    for match in re.finditer(r"<Service ([^>]*)>", descriptors):
        attributes = dict(re.findall(r'(\w+)="([^"]*)"', match.group(1)))
        if "spotify" in attributes.get("Name", "").lower():
            service_id = int(attributes["Id"])
            log("Spotify in the list of services:", {key: attributes.get(key) for key in
                                                    ("Id", "Name", "Version", "Capabilities", "ContainerType")},
                "-> service type", service_id * 256 + 7,
                "| type among the speaker's types:", str(service_id * 256 + 7) in types)
            policy = re.search(r'<Policy ([^>]*)/>', descriptors[match.end():match.end() + 400])
            log("  policy:", policy.group(1) if policy else None)
    # Which services the household has added: the speaker does not say it in one documented call; these are tried.
    for variable in ("R_SvcAccounts", "UMTracking", "R_TrialZPSerial"):
        try:
            value = speaker.soap("SystemProperties", "GetString", {"VariableName": variable}).get("StringValue", "")
            log(f"SystemProperties.GetString({variable}): {len(value)} characters")
        except SoapFault as fault:
            log(f"SystemProperties.GetString({variable}): fault {fault.code}")
    for path in ("/status/accounts", "/status/securesettings"):
        try:
            with urllib.request.urlopen(speaker.base + path, timeout=5) as response:
                body = response.read().decode(errors="replace")
                accounts = re.findall(r'<Account Type="(\d+)"', body)
                log(f"GET {path}: HTTP {response.status}, {len(body)} bytes, account types: {accounts}")
        except urllib.error.HTTPError as error:
            log(f"GET {path}: HTTP {error.code}")
        except OSError as error:
            log(f"GET {path}: {error}")
    for action in ("GetSessionId",):
        for service_id in (9, 12):
            try:
                speaker.soap("MusicServices", action, {"ServiceId": service_id, "Username": ""})
                log(f"MusicServices.{action}(ServiceId={service_id}): answered")
            except SoapFault as fault:
                log(f"MusicServices.{action}(ServiceId={service_id}): fault {fault.code}")


def api():
    spotify = Spotify()
    status, me, _, _ = spotify.call("GET", "/me")
    log("  /me:", {key: (me or {}).get(key) for key in ("product", "country", "type")})
    status, found, _, _ = spotify.call("GET", "/search", {"q": "piano", "type": "track,artist,album,playlist",
                                                           "limit": 1}, quiet=True)
    artist = found["artists"]["items"][0]["id"]
    album = found["albums"]["items"][0]["id"]
    track = found["tracks"]["items"][0]["id"]
    log("  search result has fields popularity/available_markets on a track:",
        "popularity" in found["tracks"]["items"][0], "available_markets" in found["tracks"]["items"][0])
    probes = [
        ("search with limit=50", "/search", {"q": "piano", "type": "track", "limit": 50}),
        ("search with limit=11", "/search", {"q": "piano", "type": "track", "limit": 11}),
        ("search with limit=10", "/search", {"q": "piano", "type": "track", "limit": 10}),
        ("artist", f"/artists/{artist}", None),
        ("artist top tracks", f"/artists/{artist}/top-tracks", {"market": "from_token"}),
        ("artist albums", f"/artists/{artist}/albums", {"limit": 5}),
        ("related artists", f"/artists/{artist}/related-artists", None),
        ("several artists (batch)", "/artists", {"ids": artist}),
        ("several albums (batch)", "/albums", {"ids": album}),
        ("several tracks (batch)", "/tracks", {"ids": track}),
        ("album", f"/albums/{album}", None),
        ("track", f"/tracks/{track}", None),
        ("new releases", "/browse/new-releases", {"limit": 1}),
        ("browse categories", "/browse/categories", {"limit": 1}),
        ("featured playlists", "/browse/featured-playlists", {"limit": 1}),
        ("recommendations", "/recommendations", {"seed_artists": artist, "limit": 1}),
        ("audio features", f"/audio-features/{track}", None),
        ("own playlists", "/me/playlists", {"limit": 1}),
        ("saved albums", "/me/albums", {"limit": 1}),
        ("saved tracks", "/me/tracks", {"limit": 1}),
        ("followed artists", "/me/following", {"type": "artist", "limit": 1}),
        ("saved shows", "/me/shows", {"limit": 1}),
        ("saved audiobooks", "/me/audiobooks", {"limit": 1}),
        ("queue", "/me/player/queue", None),
        ("recently played", "/me/player/recently-played", {"limit": 1}),
    ]
    for name, path, query in probes:
        status, body, headers, took = spotify.call("GET", path, query, quiet=True)
        detail = ""
        if isinstance(body, dict):
            if "error" in body:
                detail = str(body["error"].get("message"))[:80]
            elif "tracks" in body and isinstance(body["tracks"], dict):
                detail = f"{len(body['tracks'].get('items', []))} items, limit {body['tracks'].get('limit')}"
            elif "tracks" in body and isinstance(body["tracks"], list):
                detail = f"{len(body['tracks'])} tracks"
            elif "popularity" in body:
                detail = "has popularity"
            elif "genres" in body:
                detail = "no popularity field"
        log(f"  {name}: HTTP {status} in {took * 1000:.0f} ms {detail}")
    log("status codes:", spotify.statuses, "requests:", spotify.requests)


def search(words, kind="track"):
    spotify = Spotify()
    status, found, _, _ = spotify.call("GET", "/search", {"q": words, "type": kind, "limit": 10})
    for item in (found or {}).get(kind + "s", {}).get("items", []):
        if not item:
            continue
        # The identifier is printed raw on purpose (stderr), for the operator to put into the environment.
        print(f"{item['uri']}\t{item.get('duration_ms')}\t{item.get('explicit')}\t{item['name'][:60]}",
              file=sys.stderr)


if __name__ == "__main__":
    if sys.argv[1] == "speaker":
        speaker_services()
    elif sys.argv[1] == "api":
        api()
    else:
        search(*sys.argv[2:4])
