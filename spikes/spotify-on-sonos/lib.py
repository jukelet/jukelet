"""Helpers of the check of row A2 of plan-0.4.md: a Sonos speaker over UPnP and Spotify's Web API.

Throwaway evidence, not built on. Only the standard library is used. Nothing secret is in this file: the client
identifier, its secret, the tokens and the name of the speaker's room are read from the file that
JUKELET_SPIKE_CREDENTIALS names, and everything that is printed goes through `redact`, so that a log can be read
without learning an address, a speaker's identifier, a device of the account or an item of the catalogue.
"""

import base64
import html
import http.server
import json
import os
import re
import socket
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import xml.etree.ElementTree as ET

API = "https://api.spotify.com/v1"
TOKEN_URL = "https://accounts.spotify.com/api/token"
T0 = time.monotonic()


# ---------------------------------------------------------------- printing

_REDACTIONS = [
    (re.compile(r"\b\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3}\b"), "<ip>"),
    (re.compile(r"RINCON_[0-9A-F]{12,}"), "<udn>"),
    (re.compile(r"(spotify(?::|%3a|%3A)(?:track|album|playlist|episode|show|artist|user)(?::|%3a|%3A))[A-Za-z0-9]+"),
     r"\1<id>"),
    (re.compile(r"\b[0-9a-f]{40}\b"), "<device>"),
    (re.compile(r"(open\.spotify\.com/[a-z]+/)[A-Za-z0-9]+"), r"\1<id>"),
    (re.compile(r"(api\.spotify\.com/v1/[a-z]+/)[A-Za-z0-9]{22}"), r"\1<id>"),
    (re.compile(r"(i\.scdn\.co/image/)[0-9a-f]+"), r"\1<id>"),
    (re.compile(r"(sn=)\d+"), r"\1<n>"),
    (re.compile(r"(SA_RINCON\d+_)[^<&\s\"]+"), r"\1<account>"),
]


def redact(text):
    text = str(text)
    for pattern, replacement in _REDACTIONS:
        text = pattern.sub(replacement, text)
    return text


def log(*parts):
    """One line with the seconds since the program started, redacted."""
    print(f"[{time.monotonic() - T0:8.3f}] " + redact(" ".join(str(p) for p in parts)), flush=True)


# ---------------------------------------------------------------- credentials and the Web API

def credentials_path():
    path = os.environ.get("JUKELET_SPIKE_CREDENTIALS")
    if not path:
        raise SystemExit("set JUKELET_SPIKE_CREDENTIALS to the credentials file (see README.md)")
    return path


def load_credentials():
    with open(credentials_path(), encoding="utf-8") as file:
        return json.load(file)


def save_credentials(credentials):
    path = credentials_path()
    fd = os.open(path + ".new", os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8") as file:
        json.dump(credentials, file, indent=1)
    os.replace(path + ".new", path)


class Spotify:
    """The Web API with the token of the credentials file. Counts requests and keeps every status code."""

    def __init__(self):
        self.credentials = load_credentials()
        self.statuses = {}
        self.requests = 0
        self.rotated = False

    def token(self):
        token = self.credentials["token"]
        if token.get("expires_at", 0) - time.time() > 120:
            return token["access_token"]
        basic = base64.b64encode(
            f"{self.credentials['client_id']}:{self.credentials['client_secret']}".encode()
        ).decode()
        body = urllib.parse.urlencode(
            {"grant_type": "refresh_token", "refresh_token": token["refresh_token"]}
        ).encode()
        request = urllib.request.Request(
            TOKEN_URL, data=body,
            headers={"Authorization": f"Basic {basic}", "Content-Type": "application/x-www-form-urlencoded"},
        )
        with urllib.request.urlopen(request, timeout=15) as response:
            new = json.load(response)
        returned = new.get("refresh_token")
        if returned and returned != token["refresh_token"]:
            # The service rotated the refresh token: whoever shares it must be given the new one.
            self.rotated = True
            log("TOKEN: the refresh answered with a NEW refresh token (rotation)")
        else:
            log("TOKEN: refreshed; the refresh token stays", "(none returned)" if not returned else "(same returned)")
        new.setdefault("refresh_token", token["refresh_token"])
        new["expires_at"] = int(time.time()) + int(new["expires_in"])
        new.setdefault("scope", token.get("scope"))
        self.credentials["token"] = new
        if self.rotated:
            self.credentials["rotated"] = True
        save_credentials(self.credentials)
        return new["access_token"]

    def call(self, method, path, query=None, body=None, quiet=False):
        """Returns (status, parsed body or None, headers, seconds)."""
        url = API + path
        if query:
            url += "?" + urllib.parse.urlencode(query)
        data = json.dumps(body).encode() if body is not None else (b"" if method in ("PUT", "POST") else None)
        request = urllib.request.Request(url, data=data, method=method, headers={
            "Authorization": f"Bearer {self.token()}", "Content-Type": "application/json",
        })
        started = time.monotonic()
        try:
            with urllib.request.urlopen(request, timeout=15) as response:
                status, headers, raw = response.status, dict(response.headers), response.read()
        except urllib.error.HTTPError as error:
            status, headers, raw = error.code, dict(error.headers), error.read()
        took = time.monotonic() - started
        self.requests += 1
        self.statuses[status] = self.statuses.get(status, 0) + 1
        parsed = None
        if raw:
            try:
                parsed = json.loads(raw)
            except ValueError:
                parsed = {"raw": raw[:200].decode(errors="replace")}
        if status == 429 or "Retry-After" in headers:
            log(f"RATE LIMIT: {method} {path} -> {status}, Retry-After {headers.get('Retry-After')}")
        if not quiet:
            log(f"{method} {path} -> {status} in {took * 1000:.0f} ms")
        return status, parsed, headers, took

    def player(self, quiet=True):
        """A reading of `GET /me/player`, flattened, with the local clock at the answer."""
        status, body, _, took = self.call("GET", "/me/player", {"additional_types": "episode"}, quiet=quiet)
        now = time.time()
        if status != 200 or not body:
            return {"status": status, "took": took, "at": now}
        item = body.get("item") or {}
        device = body.get("device") or {}
        return {
            "status": status, "took": took, "at": now,
            "is_playing": body.get("is_playing"), "progress_ms": body.get("progress_ms"),
            "timestamp": body.get("timestamp"), "item": item.get("uri"), "item_name": item.get("name"),
            "duration_ms": item.get("duration_ms"),
            "context": (body.get("context") or {}).get("uri"),
            "device_name": device.get("name"), "device_id": device.get("id"), "device_type": device.get("type"),
            "device_active": device.get("is_active"), "device_volume": device.get("volume_percent"),
            "supports_volume": device.get("supports_volume"), "restricted": device.get("is_restricted"),
            "currently_playing_type": body.get("currently_playing_type"),
            "disallows": sorted((body.get("actions") or {}).get("disallows", {}).keys()),
        }

    def devices(self):
        status, body, _, _ = self.call("GET", "/me/player/devices", quiet=True)
        return status, (body or {}).get("devices", [])


def brief_player(reading):
    if reading.get("status") != 200:
        return f"player: HTTP {reading.get('status')}"
    return (
        f"player: playing={reading['is_playing']} progress={reading['progress_ms']} item={reading['item']} "
        f"context={reading['context']} device={reading['device_type']}/"
        f"{'speaker' if reading.get('is_speaker') else 'device'} active={reading['device_active']} "
        f"vol={reading['device_volume']} ts_age={(reading['at'] * 1000 - (reading['timestamp'] or 0)) / 1000:.1f}s"
    )


# ---------------------------------------------------------------- the speaker over UPnP

SERVICES = {
    "AVTransport": "/MediaRenderer/AVTransport/Control",
    "RenderingControl": "/MediaRenderer/RenderingControl/Control",
    "GroupRenderingControl": "/MediaRenderer/GroupRenderingControl/Control",
    "ZoneGroupTopology": "/ZoneGroupTopology/Control",
    "ContentDirectory": "/MediaServer/ContentDirectory/Control",
    "MusicServices": "/MusicServices/Control",
    "SystemProperties": "/SystemProperties/Control",
    "DeviceProperties": "/DeviceProperties/Control",
    "Queue": "/MediaRenderer/Queue/Control",
}
EVENT_PATHS = {
    "AVTransport": "/MediaRenderer/AVTransport/Event",
    "RenderingControl": "/MediaRenderer/RenderingControl/Event",
    "Queue": "/MediaRenderer/Queue/Event",
    "ZoneGroupTopology": "/ZoneGroupTopology/Event",
}


class SoapFault(Exception):
    def __init__(self, status, code, body):
        super().__init__(f"UPnP fault: HTTP {status}, errorCode {code}")
        self.status, self.code, self.body = status, code, body


def discover(room=None, timeout=3.0):
    """Sonos speakers by SSDP; returns the address of the one whose room has the name, or all of them."""
    message = (
        "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\n"
        "ST: urn:schemas-upnp-org:device:ZonePlayer:1\r\n\r\n"
    ).encode()
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM, socket.IPPROTO_UDP)
    sock.settimeout(0.5)
    found = {}
    deadline = time.monotonic() + timeout
    for _ in range(2):
        sock.sendto(message, ("239.255.255.250", 1900))
    while time.monotonic() < deadline:
        try:
            _, (address, _) = sock.recvfrom(2048)
        except socket.timeout:
            continue
        if address in found:
            continue
        try:
            found[address] = Speaker(address).room()
        except OSError:
            continue
        if room and found[address] == room:
            return address
    if room:
        raise SystemExit("the speaker of the credentials file was not found by SSDP")
    return found


def find_speaker():
    address = os.environ.get("JUKELET_SPIKE_SPEAKER")
    if address:
        return Speaker(address)
    return Speaker(discover(load_credentials().get("speaker_name")))


def _text(element, name):
    for node in element.iter():
        if node.tag.split("}")[-1] == name:
            return node.text or ""
    return None


class Speaker:
    def __init__(self, address):
        self.address = address
        self.base = f"http://{address}:1400"

    def soap(self, service, action, arguments=None, version=1):
        urn = f"urn:schemas-upnp-org:service:{service}:{version}"
        if service == "Queue":
            urn = f"urn:schemas-sonos-com:service:{service}:{version}"
        inner = "".join(
            f"<{key}>{html.escape(str(value), quote=False)}</{key}>" for key, value in (arguments or {}).items()
        )
        envelope = (
            '<?xml version="1.0" encoding="utf-8"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" '
            's:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/"><s:Body>'
            f'<u:{action} xmlns:u="{urn}">{inner}</u:{action}></s:Body></s:Envelope>'
        ).encode()
        request = urllib.request.Request(self.base + SERVICES[service], data=envelope, headers={
            "Content-Type": 'text/xml; charset="utf-8"', "SOAPACTION": f'"{urn}#{action}"',
        })
        try:
            with urllib.request.urlopen(request, timeout=10) as response:
                raw = response.read()
        except urllib.error.HTTPError as error:
            raw = error.read()
            code = re.search(rb"<errorCode>(\d+)</errorCode>", raw)
            raise SoapFault(error.code, code.group(1).decode() if code else "?", raw.decode(errors="replace"))
        root = ET.fromstring(raw)
        result = {}
        for node in root.iter():
            if node.tag.split("}")[-1] == action + "Response":
                for child in node:
                    result[child.tag.split("}")[-1]] = child.text or ""
        return result

    def room(self):
        return self.soap("DeviceProperties", "GetZoneAttributes").get("CurrentZoneName")

    # transport
    def transport(self):
        return self.soap("AVTransport", "GetTransportInfo", {"InstanceID": 0}).get("CurrentTransportState")

    def position(self):
        """(track number, RelTime in seconds, duration in seconds, track URI, metadata) from GetPositionInfo."""
        info = self.soap("AVTransport", "GetPositionInfo", {"InstanceID": 0})
        return {
            "track": info.get("Track"), "rel": hms(info.get("RelTime")), "rel_raw": info.get("RelTime"),
            "duration": hms(info.get("TrackDuration")), "uri": info.get("TrackURI") or "",
            "meta": info.get("TrackMetaData") or "",
        }

    def media(self):
        info = self.soap("AVTransport", "GetMediaInfo", {"InstanceID": 0})
        return {"uri": info.get("CurrentURI") or "", "meta": info.get("CurrentURIMetaData") or "",
                "tracks": info.get("NrTracks")}

    def play(self):
        return self.soap("AVTransport", "Play", {"InstanceID": 0, "Speed": 1})

    def pause(self):
        return self.soap("AVTransport", "Pause", {"InstanceID": 0})

    def stop(self):
        return self.soap("AVTransport", "Stop", {"InstanceID": 0})

    def seek(self, seconds):
        target = f"{int(seconds) // 3600}:{int(seconds) % 3600 // 60:02d}:{int(seconds) % 60:02d}"
        return self.soap("AVTransport", "Seek", {"InstanceID": 0, "Unit": "REL_TIME", "Target": target})

    def seek_track(self, number):
        return self.soap("AVTransport", "Seek", {"InstanceID": 0, "Unit": "TRACK_NR", "Target": number})

    def set_uri(self, uri, metadata=""):
        return self.soap("AVTransport", "SetAVTransportURI",
                         {"InstanceID": 0, "CurrentURI": uri, "CurrentURIMetaData": metadata})

    def actions(self):
        return self.soap("AVTransport", "GetCurrentTransportActions", {"InstanceID": 0}).get("Actions")

    def play_mode(self):
        return self.soap("AVTransport", "GetTransportSettings", {"InstanceID": 0}).get("PlayMode")

    # volume
    def volume(self):
        return int(self.soap("RenderingControl", "GetVolume", {"InstanceID": 0, "Channel": "Master"})["CurrentVolume"])

    def set_volume(self, volume):
        return self.soap("RenderingControl", "SetVolume",
                         {"InstanceID": 0, "Channel": "Master", "DesiredVolume": int(volume)})

    def mute(self):
        return self.soap("RenderingControl", "GetMute", {"InstanceID": 0, "Channel": "Master"})["CurrentMute"]

    # queue
    def queue(self, start=0, count=200):
        result = self.soap("ContentDirectory", "Browse", {
            "ObjectID": "Q:0", "BrowseFlag": "BrowseDirectChildren", "Filter": "*",
            "StartingIndex": start, "RequestedCount": count, "SortCriteria": "",
        })
        return int(result.get("TotalMatches", 0)), result.get("Result", "")

    def clear_queue(self):
        return self.soap("AVTransport", "RemoveAllTracksFromQueue", {"InstanceID": 0})

    def enqueue(self, uri, metadata, position=0, as_next=0):
        return self.soap("AVTransport", "AddURIToQueue", {
            "InstanceID": 0, "EnqueuedURI": uri, "EnqueuedURIMetaData": metadata,
            "DesiredFirstTrackNumberEnqueued": position, "EnqueueAsNext": as_next,
        })

    def udn(self):
        with urllib.request.urlopen(self.base + "/xml/device_description.xml", timeout=10) as response:
            return re.search(rb"<UDN>uuid:([^<]+)</UDN>", response.read()).group(1).decode()

    def description(self):
        with urllib.request.urlopen(self.base + "/xml/device_description.xml", timeout=10) as response:
            raw = response.read().decode(errors="replace")
        pick = lambda tag: (re.search(f"<{tag}>([^<]*)</{tag}>", raw) or [None, None])[1]
        return {key: pick(key) for key in ("modelName", "modelNumber", "softwareVersion", "displayVersion",
                                           "apiVersion", "swGen")}

    def group(self):
        """(coordinator UDN, list of member UDNs) of the group this speaker is in."""
        state = self.soap("ZoneGroupTopology", "GetZoneGroupState").get("ZoneGroupState", "")
        own = self.udn()
        root = ET.fromstring(state)
        for group in root.iter("ZoneGroup"):
            members = [member.get("UUID") for member in group.iter("ZoneGroupMember")]
            if own in members:
                return group.get("Coordinator"), members
        return None, []

    def summary(self):
        position, media = self.position(), self.media()
        return {
            "state": self.transport(), "volume": self.volume(), "mute": self.mute(),
            "media_uri": media["uri"], "track_uri": position["uri"], "track": position["track"],
            "rel": position["rel_raw"], "tracks": media["tracks"],
        }


def hms(value):
    if not value or ":" not in value or value == "NOT_IMPLEMENTED":
        return None
    parts = value.split(":")
    try:
        return int(parts[0]) * 3600 + int(parts[1]) * 60 + float(parts[2])
    except ValueError:
        return None


def brief_speaker(summary):
    return (f"speaker: {summary['state']} vol={summary['volume']} mute={summary['mute']} track={summary['track']}/"
            f"{summary['tracks']} rel={summary['rel']} media={summary['media_uri'][:90]} "
            f"trackuri={summary['track_uri'][:110]}")


# ---------------------------------------------------------------- the forms a Sonos speaker takes for Spotify

# The forms that controllers send, as SoCo's share-link plugin has them (github.com/SoCo/SoCo, MIT). The service
# number is the speaker's type of the Spotify service: 2311 in most regions, 3079 where the region's service is
# the other one. The descriptor names no account: the speaker fills in the account it has for the service.
FORMS = {
    "track": ("", "00032020", "object.item.audioItem.musicTrack"),
    "episode": ("", "00032020", "object.item.audioItem.musicTrack"),
    "album": ("x-rincon-cpcontainer:1004206c", "1004206c", "object.container.album.musicAlbum"),
    "playlist": ("x-rincon-cpcontainer:1006206c", "1006206c", "object.container.playlistContainer"),
    "show": ("x-rincon-cpcontainer:1006206c", "1006206c", "object.container.playlistContainer"),
}


def sonos_form(spotify_uri, service_type=2311, title=""):
    """(URI to enqueue, DIDL metadata) for `spotify:<kind>:<id>`."""
    kind = spotify_uri.split(":")[1]
    prefix, key, upnp_class = FORMS[kind]
    encoded = urllib.parse.quote(spotify_uri, safe="").replace("%3A", "%3a")
    metadata = (
        '<DIDL-Lite xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:upnp="urn:schemas-upnp-org:metadata-1-0/upnp/" '
        'xmlns:r="urn:schemas-rinconnetworks-com:metadata-1-0/" xmlns="urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/">'
        f'<item id="{key}{encoded}" parentID="-1" restricted="true"><dc:title>{html.escape(title)}</dc:title>'
        f"<upnp:class>{upnp_class}</upnp:class>"
        '<desc id="cdudn" nameSpace="urn:schemas-rinconnetworks-com:metadata-1-0/">'
        f"SA_RINCON{service_type}_X_#Svc{service_type}-0-Token</desc></item></DIDL-Lite>"
    )
    return prefix + encoded, metadata


# ---------------------------------------------------------------- UPnP events

class Events:
    """Subscribes to the speaker's services and logs every notification with what changed in it."""

    def __init__(self, speaker, services=("AVTransport", "RenderingControl", "Queue")):
        self.speaker = speaker
        self.records = []
        self.sids = {}
        events = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_NOTIFY(self):
                length = int(self.headers.get("Content-Length", 0))
                body = self.rfile.read(length).decode(errors="replace")
                self.send_response(200)
                self.end_headers()
                events.received(self.path.strip("/"), body)

            def log_message(self, *_):
                pass

        probe = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        probe.connect((speaker.address, 1400))
        self.local = probe.getsockname()[0]
        probe.close()
        self.server = http.server.ThreadingHTTPServer((self.local, 0), Handler)
        self.port = self.server.server_address[1]
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        for service in services:
            request = urllib.request.Request(speaker.base + EVENT_PATHS[service], method="SUBSCRIBE", headers={
                "CALLBACK": f"<http://{self.local}:{self.port}/{service}>", "NT": "upnp:event",
                "TIMEOUT": "Second-1800",
            })
            with urllib.request.urlopen(request, timeout=10) as response:
                self.sids[service] = response.headers.get("SID")

    def received(self, service, body):
        at = time.monotonic() - T0
        fields = {}
        match = re.search(r"<LastChange>(.*?)</LastChange>", body, re.S)
        if match:
            inner = html.unescape(match.group(1))
            for name, value in re.findall(r'<(?:\w+:)?(\w+)(?: channel="Master")? val="([^"]*)"', inner):
                fields.setdefault(name, html.unescape(value))
        else:
            for name, value in re.findall(r"<(\w+)>([^<]*)</\1>", body):
                fields[name] = html.unescape(value)[:200]
        self.records.append((at, service, fields))
        keep = ("TransportState", "CurrentTrackURI", "AVTransportURI", "CurrentTrack", "NumberOfTracks",
                "CurrentPlayMode", "Volume", "Mute", "CurrentTransportActions", "TransportStatus",
                "EnqueuedTransportURI", "UpdateID", "RelativeTimePosition", "CurrentTrackDuration",
                "TransportErrorDescription", "TransportErrorURI", "NextTrackURI")
        shown = {key: value[:120] for key, value in fields.items() if key in keep}
        title = re.search(r"<dc:title>([^<]*)</dc:title>", fields.get("CurrentTrackMetaData", ""))
        if title:
            shown["title"] = "<title>"
        log(f"EVENT {service}: {shown} (fields: {len(fields)})")

    def close(self):
        for service, sid in self.sids.items():
            try:
                request = urllib.request.Request(self.speaker.base + EVENT_PATHS[service], method="UNSUBSCRIBE",
                                                 headers={"SID": sid})
                urllib.request.urlopen(request, timeout=5).close()
            except OSError:
                pass
        self.server.shutdown()


# ---------------------------------------------------------------- waiting and guarding

MAX_VOLUME = 5


def guard_volume(speaker):
    """The check never lets the speaker be louder than MAX_VOLUME while it may sound."""
    volume = speaker.volume()
    if volume > MAX_VOLUME:
        speaker.set_volume(MAX_VOLUME)
        log(f"volume lowered from {volume} to {MAX_VOLUME}")
    return volume


def wait_state(speaker, wanted, timeout=20.0, interval=0.05):
    """Seconds until the speaker reports one of the wanted transport states, or None."""
    started = time.monotonic()
    seen = []
    while time.monotonic() - started < timeout:
        state = speaker.transport()
        if not seen or seen[-1][1] != state:
            seen.append((round(time.monotonic() - started, 2), state))
        if state in wanted:
            return time.monotonic() - started, seen
        time.sleep(interval)
    return None, seen
