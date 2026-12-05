#!/usr/bin/env python3
"""The measurements of row A2 of plan-0.4.md. Every phase makes sound on the speaker: see README.md first.

    JUKELET_SPIKE_CREDENTIALS=... JUKELET_SPIKE_ITEMS=... python3 measure.py <phase> [options]

Phases (each leaves the speaker paused or stopped, at the volume it set, never above lib.MAX_VOLUME):
    s-start      path S: a track through the speaker's own service; start time, position for 60 s, seek
    s-seek       path S: start a track, then Seek to 90 s while it plays
    s-pause N    path S: pause what s-start left, wait N seconds, resume, compare the position
    s-forms      path S: which forms the speaker takes (track, album, playlist, episode; queue and direct URI)
    c-start      path C: the same track through the Web API on the speaker as a Connect device
    c-pause N    path C: pause, wait N seconds, resume
    c-volume     path C: volume through the Web API against volume over UPnP
    takeover-c   Connect started over an item that path S plays
    takeover-s   path S started over an item that Connect plays
    cross        pause and resume of each path through the other path's interface
    stop         pause or stop whatever the check left playing

JUKELET_SPIKE_ITEMS names a JSON file {"track": "spotify:track:…", "track2": …, "album": …, "playlist": …,
"episode": …}; JUKELET_SPIKE_VOLUME (default 2) is the volume of the run, at most lib.MAX_VOLUME.
"""

import json
import os
import sys
import threading
import time

import lib
from lib import Events, SoapFault, Spotify, brief_player, brief_speaker, find_speaker, log, sonos_form, wait_state

VOLUME = min(int(os.environ.get("JUKELET_SPIKE_VOLUME", "2")), lib.MAX_VOLUME)
SERVICE_TYPE = int(os.environ.get("JUKELET_SPIKE_SERVICE_TYPE", "2311"))
# How long the position is sampled for its drift, in seconds: short where someone is by the speaker.
LONG = int(os.environ.get("JUKELET_SPIKE_SAMPLE", "62"))


def items():
    with open(os.environ["JUKELET_SPIKE_ITEMS"], encoding="utf-8") as file:
        return json.load(file)


class Run:
    def __init__(self, expect_ours=False):
        self.speaker = find_speaker()
        self.spotify = Spotify()
        self.items = items()
        self.udn = self.speaker.udn()
        self.stopping = False
        coordinator, members = self.speaker.group()
        if coordinator != self.udn or len(members) != 1:
            raise SystemExit("the speaker is grouped with others: the check does not touch groups")
        summary = self.speaker.summary()
        log("before:", brief_speaker(summary))
        ours = any(value.split(":")[-1] in summary["track_uri"] for value in self.items.values())
        if summary["state"] in ("PLAYING", "TRANSITIONING") and not ours:
            raise SystemExit("the speaker plays something that is not the check's: someone listens; nothing done")
        if expect_ours and not ours:
            raise SystemExit("the speaker does not hold the check's item: run the start phase first")
        self.speaker.set_volume(VOLUME)
        self.events = Events(self.speaker)
        threading.Thread(target=self._watch_volume, daemon=True).start()

    def _watch_volume(self):
        """Whatever a service does to the volume, it does not stay above the ceiling of the check."""
        while not self.stopping:
            try:
                volume = self.speaker.volume()
                if volume > lib.MAX_VOLUME:
                    self.speaker.set_volume(VOLUME)
                    log(f"WATCHDOG: volume was {volume}, set back to {VOLUME}")
            except OSError:
                pass
            time.sleep(0.4)

    def device(self, wait=0.0):
        """The speaker among the account's Connect devices, or None."""
        deadline = time.monotonic() + wait
        while True:
            status, devices = self.spotify.devices()
            for device in devices:
                if device.get("name") == self.spotify.credentials.get("speaker_name"):
                    return device
            if time.monotonic() >= deadline:
                log(f"devices: HTTP {status}, {len(devices)} device(s), the speaker is not among them")
                return None
            time.sleep(1.0)

    def player(self):
        reading = self.spotify.player()
        reading["is_speaker"] = reading.get("device_name") == self.spotify.credentials.get("speaker_name")
        return reading

    def both(self, label):
        log(f"{label}:", brief_speaker(self.speaker.summary()))
        log(f"{label}:", brief_player(self.player()))

    def finish(self, leave="pause"):
        try:
            state = self.speaker.transport()
            if state in ("PLAYING", "TRANSITIONING"):
                try:
                    self.speaker.pause() if leave == "pause" else self.speaker.stop()
                except SoapFault as fault:
                    log(f"pause refused ({fault.code}); stopping")
                    self.speaker.stop()
            time.sleep(1.0)
            self.both("after")
        finally:
            self.stopping = True
            self.events.close()
            log("web api status codes:", self.spotify.statuses, "requests:", self.spotify.requests,
                "| events received:", len(self.events.records))


# ---------------------------------------------------------------- position sampling

def sample(run, seconds, api_every=1.0, upnp_every=0.1, label=""):
    """Reads the position over UPnP and through the Web API for a while; returns the raw samples."""
    upnp, api = [], []
    started = time.monotonic()
    next_api = started
    while time.monotonic() - started < seconds:
        before = time.monotonic()
        position = run.speaker.position()
        after = time.monotonic()
        upnp.append({"t": (before + after) / 2 - started, "rtt": after - before, "rel": position["rel"],
                     "track": position["track"]})
        if api_every and time.monotonic() >= next_api:
            next_api += api_every
            before_wall, before = time.time(), time.monotonic()
            reading = run.player()
            after = time.monotonic()
            api.append({"t": (before + after) / 2 - started, "rtt": after - before, "status": reading["status"],
                        "progress": reading.get("progress_ms"), "playing": reading.get("is_playing"),
                        "timestamp": reading.get("timestamp"), "wall_ms": (before_wall + (after - before) / 2) * 1000,
                        "is_speaker": reading.get("is_speaker")})
        time.sleep(max(0.0, upnp_every - (time.monotonic() - before)))
    report(upnp, api, label)
    return upnp, api


def fit(points):
    """Least squares y = a + b x; returns (a, b, largest residual)."""
    n = len(points)
    if n < 2:
        return None
    mean_x = sum(x for x, _ in points) / n
    mean_y = sum(y for _, y in points) / n
    spread = sum((x - mean_x) ** 2 for x, _ in points)
    if spread == 0:
        return None
    slope = sum((x - mean_x) * (y - mean_y) for x, y in points) / spread
    intercept = mean_y - slope * mean_x
    worst = max(abs(y - (intercept + slope * x)) for x, y in points)
    return intercept, slope, worst


def report(upnp, api, label):
    values = [s["rel"] for s in upnp if s["rel"] is not None]
    steps = sorted({round(b - a, 3) for a, b in zip(values, values[1:]) if b != a})
    rtts = sorted(s["rtt"] for s in upnp)
    log(f"{label} UPnP: {len(upnp)} readings, round trip median {rtts[len(rtts) // 2] * 1000:.0f} ms, "
        f"max {rtts[-1] * 1000:.0f} ms; distinct steps of RelTime (s): {steps[:8]}")
    # The instant RelTime changes to k is when the position is k: between two readings, so known to half their gap.
    ticks = []
    for previous, current in zip(upnp, upnp[1:]):
        if previous["rel"] is not None and current["rel"] is not None and current["rel"] == previous["rel"] + 1:
            ticks.append(((previous["t"] + current["t"]) / 2, current["rel"], (current["t"] - previous["t"]) / 2))
    line = fit([(t, rel) for t, rel, _ in ticks])
    if line:
        intercept, slope, worst = line
        span = ticks[-1][0] - ticks[0][0]
        log(f"{label} UPnP: {len(ticks)} changes of a second over {span:.1f} s; position = {intercept:.3f} + "
            f"{slope:.5f} * t; drift {(slope - 1) * span * 1000:+.0f} ms over the span; largest deviation of a "
            f"change from the line {worst * 1000:.0f} ms (a change is known to ±{max(u for _, _, u in ticks) * 1000:.0f} ms)")
    good = [s for s in api if s["status"] == 200 and s["progress"] is not None]
    if good:
        rtts = sorted(s["rtt"] for s in good)
        log(f"{label} Web API: {len(good)} of {len(api)} readings with a position; round trip median "
            f"{rtts[len(rtts) // 2] * 1000:.0f} ms, max {rtts[-1] * 1000:.0f} ms; playing: "
            f"{sorted({s['playing'] for s in good})}; on the speaker: {sorted({s['is_speaker'] for s in good})}")
        ends = sorted({s["progress"] % 1000 for s in good})
        log(f"{label} Web API: progress_ms modulo 1000 takes {len(ends)} values in {len(good)} readings "
            f"(e.g. {ends[:6]}); distinct `timestamp` values: {len({s['timestamp'] for s in good})}")
        repeats = sum(1 for a, b in zip(good, good[1:]) if a["progress"] == b["progress"])
        log(f"{label} Web API: {repeats} reading(s) repeated the progress of the one before")
        line = fit([(s["t"], s["progress"] / 1000) for s in good])
        if line:
            intercept, slope, worst = line
            span = good[-1]["t"] - good[0]["t"]
            log(f"{label} Web API: position = {intercept:.3f} + {slope:.5f} * t; drift "
                f"{(slope - 1) * span * 1000:+.0f} ms over {span:.1f} s; largest deviation of a reading from the "
                f"line {worst * 1000:.0f} ms")
            upnp_line = fit([(t, rel) for t, rel, _ in ticks])
            if upnp_line:
                middle = span / 2
                difference = (intercept + slope * middle) - (upnp_line[0] + upnp_line[1] * middle)
                log(f"{label} Web API minus UPnP at the middle of the span: {difference * 1000:+.0f} ms")
        ages = [(s["wall_ms"] - s["timestamp"]) / 1000 for s in good if s["timestamp"]]
        if ages:
            log(f"{label} Web API: age of `timestamp` at the reading: {min(ages):.1f} to {max(ages):.1f} s")
    elif api:
        log(f"{label} Web API: no reading had a position; statuses {sorted({s['status'] for s in api})}")


def wait_advancing(run, timeout=20.0):
    """Seconds until RelTime has changed twice (the item really runs), and the position then."""
    started = time.monotonic()
    first = None
    changes = 0
    while time.monotonic() - started < timeout:
        rel = run.speaker.position()["rel"]
        if rel is not None:
            if first is None:
                first = rel
            elif rel != first:
                changes += 1
                first = rel
                if changes == 2:
                    return time.monotonic() - started, rel
        time.sleep(0.05)
    return None, first


def wait_api(run, wanted_playing, timeout=20.0, interval=0.3, item=None):
    """Seconds until GET /me/player reports the wanted `is_playing` (and the item, if given)."""
    started = time.monotonic()
    last = None
    while time.monotonic() - started < timeout:
        last = run.player()
        if last.get("status") == 200 and last.get("is_playing") == wanted_playing and (
                item is None or last.get("item") == item):
            return time.monotonic() - started, last
        time.sleep(interval)
    return None, last


# ---------------------------------------------------------------- path S

def queue_start(run, spotify_uri, position=None):
    """Clears the queue, enqueues the item in the speaker's form, points the transport at the queue and plays."""
    started = time.monotonic()
    run.speaker.clear_queue()
    uri, metadata = sonos_form(spotify_uri, SERVICE_TYPE)
    added = run.speaker.enqueue(uri, metadata)
    log("AddURIToQueue:", added)
    run.speaker.set_uri(f"x-rincon-queue:{run.udn}#0")
    run.speaker.seek_track(1)
    if position:
        try:
            run.speaker.seek(position)
            log(f"Seek to {position} s before Play: accepted")
        except SoapFault as fault:
            log(f"Seek to {position} s before Play: fault {fault.code}")
    run.speaker.play()
    commands = time.monotonic() - started
    return started, commands


def s_start():
    run = Run()
    try:
        run.both("idle")
        log("the speaker among the Connect devices while idle:", run.device() is not None)
        started, commands = queue_start(run, run.items["track"])
        playing, seen = wait_state(run.speaker, ("PLAYING",))
        log(f"S START: commands took {commands:.2f} s; PLAYING {None if playing is None else round(commands + playing, 2)} s "
            f"after the first command; states seen after Play: {seen}")
        advancing, rel = wait_advancing(run)
        log(f"S START: position advancing (two changes) {time.monotonic() - started:.2f} s after the first command, "
            f"at RelTime {rel}")
        run.both("S playing")
        log("the speaker among the Connect devices while S plays:", run.device() is not None)
        log("transport actions:", run.speaker.actions())
        sample(run, LONG, api_every=2.0, label="S 60s")

        log("--- seek to 150 s while playing")
        before = time.monotonic()
        run.speaker.seek(150)
        took = time.monotonic() - before
        for _ in range(60):
            position = run.speaker.position()
            if position["rel"] is not None and position["rel"] >= 150:
                break
            time.sleep(0.05)
        log(f"S SEEK: call returned in {took * 1000:.0f} ms; RelTime {position['rel_raw']} after "
            f"{(time.monotonic() - before) * 1000:.0f} ms; state {run.speaker.transport()}")
        sample(run, 6, api_every=2.0, label="S after seek")
        run.speaker.pause()
        time.sleep(1)

        log("--- start again at a position: enqueue, Seek to 90 s, then Play")
        started, commands = queue_start(run, run.items["track"], position=90)
        playing, seen = wait_state(run.speaker, ("PLAYING",))
        first = run.speaker.position()["rel_raw"]
        trace = []
        probe = time.monotonic()
        while time.monotonic() - probe < 4:
            trace.append(run.speaker.position()["rel"])
            time.sleep(0.1)
        log(f"S START AT 90: PLAYING {None if playing is None else round(commands + playing, 2)} s after the first "
            f"command; first RelTime {first}; RelTime over the next 4 s: {sorted(set(trace))}")
        try:
            run.speaker.pause()
        except SoapFault as fault:
            log(f"Pause after the start at a position: fault {fault.code} (the speaker did not play)")
        time.sleep(1)

        log("--- start again at a position: Play first, then Seek to 90 s")
        started, commands = queue_start(run, run.items["track"])
        playing, seen = wait_state(run.speaker, ("PLAYING",))
        try:
            run.speaker.seek(90)
        except SoapFault as fault:
            log(f"Seek right after Play: fault {fault.code}")
        trace = []
        probe = time.monotonic()
        while time.monotonic() - probe < 4:
            trace.append(run.speaker.position()["rel"])
            time.sleep(0.1)
        log(f"S PLAY THEN SEEK: RelTime over the next 4 s: {sorted(set(trace))}; seek sent "
            f"{time.monotonic() - started - 4:.2f} s after the first command")
    finally:
        run.finish()


def s_seek():
    """Path S: Play first, then Seek to 90 s, the way a start at a position works if a seek before Play does not."""
    run = Run()
    try:
        started, commands = queue_start(run, run.items["track"])
        playing, seen = wait_state(run.speaker, ("PLAYING",))
        sought = time.monotonic()
        try:
            run.speaker.seek(90)
        except SoapFault as fault:
            log(f"Seek right after Play: fault {fault.code}")
        trace = []
        while time.monotonic() - sought < 5:
            trace.append((round(time.monotonic() - sought, 2), run.speaker.transport(), run.speaker.position()["rel"]))
            time.sleep(0.1)
        changes = [trace[0]] + [now for before, now in zip(trace, trace[1:]) if now[1:] != before[1:]]
        log(f"S PLAY THEN SEEK: PLAYING {None if playing is None else round(commands + playing, 2)} s after the first "
            f"command, seek sent {sought - started:.2f} s after it; state and RelTime after the seek: {changes}")
        run.speaker.pause()
    finally:
        run.finish()


def s_pause(seconds):
    run = Run(expect_ours=True)
    try:
        if run.speaker.transport() != "PLAYING":
            run.speaker.play()
            wait_state(run.speaker, ("PLAYING",))
            wait_advancing(run)
        time.sleep(3)
        run.speaker.pause()
        wait_state(run.speaker, ("PAUSED_PLAYBACK",))
        time.sleep(0.5)
        paused = run.speaker.position()
        log(f"S PAUSE: paused at RelTime {paused['rel_raw']}, track {paused['track']}")
        run.both("S paused")
        waited = time.monotonic()
        while time.monotonic() - waited < seconds:
            time.sleep(min(30, seconds - (time.monotonic() - waited)))
            summary = run.speaker.summary()
            log(f"  {time.monotonic() - waited:.0f} s into the pause: {summary['state']} rel={summary['rel']} "
                f"web api: HTTP {run.player()['status']}; among devices: {run.device() is not None}")
        before = run.speaker.position()
        started = time.monotonic()
        run.speaker.play()
        playing, seen = wait_state(run.speaker, ("PLAYING",))
        first = run.speaker.position()
        advancing, rel = wait_advancing(run)
        log(f"S RESUME after {seconds} s: before Play RelTime {before['rel_raw']}; PLAYING after "
            f"{None if playing is None else round(playing, 2)} s (states {seen}); first RelTime {first['rel_raw']} "
            f"track {first['track']}; advancing after {time.monotonic() - started:.2f} s at {rel}; "
            f"paused at {paused['rel_raw']}")
        run.both("S resumed")
    finally:
        run.finish()


def s_forms():
    run = Run()
    try:
        for kind in ("track", "album", "playlist", "episode"):
            run.speaker.clear_queue()
            uri, metadata = sonos_form(run.items[kind], SERVICE_TYPE)
            try:
                before = time.monotonic()
                added = run.speaker.enqueue(uri, metadata)
                total, didl = run.speaker.queue(0, 3)
                first_uri = (lib.re.search(r"<res[^>]*>([^<]*)</res>", didl) or [None, ""])[1]
                log(f"FORM {kind} into the queue: accepted in {(time.monotonic() - before) * 1000:.0f} ms, {added}; "
                    f"queue holds {total}; first item's URI: {lib.html.unescape(first_uri)[:120]}")
            except SoapFault as fault:
                log(f"FORM {kind} into the queue: fault {fault.code}")
                continue
            if kind in ("album", "episode", "playlist"):
                started = time.monotonic()
                run.speaker.set_uri(f"x-rincon-queue:{run.udn}#0")
                run.speaker.seek_track(1)
                run.speaker.play()
                playing, seen = wait_state(run.speaker, ("PLAYING",), timeout=15)
                advancing, rel = wait_advancing(run, timeout=10)
                log(f"FORM {kind}: PLAYING after {None if playing is None else round(time.monotonic() - started, 2)} "
                    f"s; advancing: {advancing is not None}; states {seen}")
                run.both(f"FORM {kind}")
                position = run.speaker.position()
                log(f"FORM {kind}: duration reported {position['duration']} s; metadata has a title: "
                    f"{'<dc:title>' in position['meta']}; has album art: {'albumArtURI' in position['meta']}")
                if kind == "episode":
                    run.speaker.seek(600)
                    time.sleep(1.5)
                    log(f"FORM episode: after Seek to 600 s RelTime {run.speaker.position()['rel_raw']}")
                run.speaker.pause()
                time.sleep(1)

        log("--- a track as the transport URI itself, without the queue")
        run.speaker.clear_queue()
        encoded = lib.urllib.parse.quote(run.items["track"], safe="").replace("%3A", "%3a")
        _, metadata = sonos_form(run.items["track"], SERVICE_TYPE)
        serial = os.environ.get("JUKELET_SPIKE_ACCOUNT_SERIAL")
        candidates = [f"x-sonos-spotify:{encoded}?sid={SERVICE_TYPE // 256}&flags=8224"]
        if serial:
            candidates.append(candidates[0] + f"&sn={serial}")
        for candidate in candidates:
            for with_metadata in (True, False):
                try:
                    started = time.monotonic()
                    run.speaker.set_uri(candidate, metadata if with_metadata else "")
                    run.speaker.play()
                    playing, seen = wait_state(run.speaker, ("PLAYING", "STOPPED"), timeout=10)
                    advancing, rel = wait_advancing(run, timeout=6)
                    log(f"DIRECT URI (sn given: {'sn=' in candidate}, metadata: {with_metadata}): states {seen}; "
                        f"advancing: {advancing is not None}")
                    run.both("DIRECT")
                    run.speaker.pause() if run.speaker.transport() == "PLAYING" else None
                except SoapFault as fault:
                    log(f"DIRECT URI (sn given: {'sn=' in candidate}, metadata: {with_metadata}): fault {fault.code}")
                time.sleep(1)
    finally:
        run.finish()
        run.speaker.clear_queue()


# ---------------------------------------------------------------- path C

def connect_play(run, device_id, uri=None, position_ms=None, context=None):
    body = {}
    if uri:
        body["uris"] = [uri]
    if context:
        body["context_uri"] = context
    if position_ms is not None:
        body["position_ms"] = position_ms
    return run.spotify.call("PUT", "/me/player/play", {"device_id": device_id} if device_id else None,
                            body or None)


def c_start():
    run = Run()
    try:
        run.both("idle")
        device = run.device()
        log("C: the speaker among the Connect devices before anything:", device is not None,
            {key: (device or {}).get(key) for key in ("type", "is_active", "is_restricted", "supports_volume",
                                                      "volume_percent")})
        device_id = (device or {}).get("id") or run.spotify.credentials.get("speaker_device_id")
        if not device_id:
            raise SystemExit("the speaker is not a device of the account and no earlier identifier is stored")
        if device and run.spotify.credentials.get("speaker_device_id") != device["id"]:
            log("C: device identifier differs from the stored one:",
                run.spotify.credentials.get("speaker_device_id") is not None)
            run.spotify.credentials["speaker_device_id"] = device["id"]
            lib.save_credentials(run.spotify.credentials)

        started = time.monotonic()
        status, body, headers, took = connect_play(run, device_id, run.items["track"], position_ms=30000)
        log(f"C START: PUT /me/player/play (position_ms 30000) -> {status} in {took * 1000:.0f} ms {body or ''}")
        if status not in (200, 202, 204):
            return
        playing, seen = wait_state(run.speaker, ("PLAYING",), timeout=25)
        log(f"C START: speaker PLAYING {None if playing is None else round(time.monotonic() - started, 2)} s after "
            f"the request; states {seen}")
        api_playing, reading = wait_api(run, True, item=run.items["track"])
        log(f"C START: Web API is_playing with the item {None if api_playing is None else round(time.monotonic() - started, 2)}"
            f" s after the request; progress then {reading.get('progress_ms')}")
        advancing, rel = wait_advancing(run)
        log(f"C START: UPnP position advancing {time.monotonic() - started:.2f} s after the request at RelTime {rel}")
        run.both("C playing")
        media, position = run.speaker.media(), run.speaker.position()
        log("C: media URI:", media["uri"][:120], "| tracks:", media["tracks"], "| track URI:", position["uri"][:120])
        log("C: UPnP metadata has title:", "<dc:title>" in position["meta"], "album art:",
            "albumArtURI" in position["meta"], "duration:", position["duration"], "| actions:", run.speaker.actions())
        log("C: queue of the speaker holds", run.speaker.queue(0, 1)[0], "item(s)")
        sample(run, LONG, api_every=1.0, label="C 60s")

        log("--- seek through the Web API to 150 s")
        before = time.monotonic()
        status, body, _, took = run.spotify.call("PUT", "/me/player/seek", {"position_ms": 150000,
                                                                              "device_id": device_id})
        for _ in range(100):
            position = run.speaker.position()
            if position["rel"] is not None and position["rel"] >= 150:
                break
            time.sleep(0.05)
        log(f"C SEEK: -> {status} in {took * 1000:.0f} ms; UPnP RelTime {position['rel_raw']} after "
            f"{(time.monotonic() - before) * 1000:.0f} ms")
        for _ in range(4):
            reading = run.player()
            log(f"  Web API progress {reading.get('progress_ms')} {(time.monotonic() - before):.2f} s after the seek; "
                f"UPnP {run.speaker.position()['rel_raw']}")
            time.sleep(0.7)
        log("--- seek over UPnP to 100 s while Connect plays")
        try:
            run.speaker.seek(100)
            time.sleep(1.5)
            log(f"C UPnP SEEK: accepted; UPnP RelTime {run.speaker.position()['rel_raw']}; Web API progress "
                f"{run.player().get('progress_ms')}")
        except SoapFault as fault:
            log(f"C UPnP SEEK: fault {fault.code}")
        status, _, _, took = run.spotify.call("PUT", "/me/player/pause", {"device_id": device_id})
        paused, seen = wait_state(run.speaker, ("PAUSED_PLAYBACK", "STOPPED"), timeout=10)
        log(f"C PAUSE through the Web API -> {status}; speaker {seen} after {paused} s")
    finally:
        run.finish()


def c_pause(seconds):
    run = Run(expect_ours=False)
    try:
        device_id = run.spotify.credentials.get("speaker_device_id")
        reading = run.player()
        log("C PAUSE: before:", brief_player(reading))
        if not reading.get("is_playing"):
            status, body, _, _ = connect_play(run, device_id)
            log(f"C: resume to begin with -> {status} {body or ''}")
            if status == 404 or status == 403 or status >= 500:
                status, body, _, _ = connect_play(run, device_id, run.items["track"], position_ms=40000)
                log(f"C: started anew -> {status} {body or ''}")
            wait_state(run.speaker, ("PLAYING",))
            wait_advancing(run)
        time.sleep(3)
        status, _, _, took = run.spotify.call("PUT", "/me/player/pause", {"device_id": device_id})
        paused_after, seen = wait_state(run.speaker, ("PAUSED_PLAYBACK", "STOPPED"), timeout=10)
        time.sleep(1.0)
        paused = run.player()
        paused_upnp = run.speaker.position()
        log(f"C PAUSE -> {status} in {took * 1000:.0f} ms; speaker {seen}; paused at Web API progress "
            f"{paused.get('progress_ms')}, UPnP RelTime {paused_upnp['rel_raw']}")
        waited = time.monotonic()
        while time.monotonic() - waited < seconds:
            time.sleep(min(30, seconds - (time.monotonic() - waited)))
            reading = run.player()
            summary = run.speaker.summary()
            device = run.device()
            log(f"  {time.monotonic() - waited:.0f} s into the pause: Web API HTTP {reading['status']} "
                f"progress={reading.get('progress_ms')} on the speaker={reading.get('is_speaker')}; among devices: "
                f"{device is not None} active={(device or {}).get('is_active')}; speaker {summary['state']} "
                f"rel={summary['rel']} media={summary['media_uri'][:40]}")
        before = run.player()
        started = time.monotonic()
        status, body, _, took = connect_play(run, None)
        log(f"C RESUME after {seconds} s without device_id -> {status} in {took * 1000:.0f} ms {body or ''}")
        if status not in (200, 202, 204):
            status, body, _, took = connect_play(run, device_id)
            log(f"C RESUME with device_id -> {status} in {took * 1000:.0f} ms {body or ''}")
        playing, seen = wait_state(run.speaker, ("PLAYING",), timeout=20)
        api_playing, reading = wait_api(run, True)
        first = run.speaker.position()
        log(f"C RESUME: speaker PLAYING after {None if playing is None else round(playing, 2)} s (states {seen}); "
            f"Web API is_playing after {None if api_playing is None else round(time.monotonic() - started, 2)} s at "
            f"progress {reading.get('progress_ms')}; UPnP RelTime {first['rel_raw']}; paused at "
            f"{paused.get('progress_ms')}; before resume the Web API said {before.get('progress_ms')}")
        time.sleep(3)
        run.both("C resumed")
        status, _, _, _ = run.spotify.call("PUT", "/me/player/pause", {"device_id": device_id})
        wait_state(run.speaker, ("PAUSED_PLAYBACK", "STOPPED"), timeout=10)
    finally:
        run.finish()


def c_volume():
    run = Run()
    try:
        device_id = run.spotify.credentials.get("speaker_device_id")
        log("volume now: UPnP", run.speaker.volume(), "| Web API device:", (run.device() or {}).get("volume_percent"))
        for target in (4, 3):
            before = time.monotonic()
            status, body, _, took = run.spotify.call("PUT", "/me/player/volume",
                                                     {"volume_percent": target, "device_id": device_id})
            seen = None
            for _ in range(60):
                seen = run.speaker.volume()
                if seen == target:
                    break
                time.sleep(0.05)
            log(f"VOLUME through the Web API to {target} -> {status} {body or ''}; UPnP reads {seen} after "
                f"{(time.monotonic() - before) * 1000:.0f} ms")
        for target in (4, VOLUME):
            run.speaker.set_volume(target)
            before = time.monotonic()
            reported = None
            while time.monotonic() - before < 8:
                reported = (run.device() or {}).get("volume_percent")
                if reported == target:
                    break
                time.sleep(0.5)
            log(f"VOLUME over UPnP to {target}: the Web API device reports {reported} after "
                f"{time.monotonic() - before:.1f} s")
    finally:
        run.finish()


# ---------------------------------------------------------------- takeover

def watch(run, seconds, label, every=1.0):
    started = time.monotonic()
    last = None
    while time.monotonic() - started < seconds:
        summary = run.speaker.summary()
        reading = run.player()
        line = (f"{summary['state']} media={summary['media_uri'][:28]} track={summary['track_uri'][:60]} "
                f"rel={summary['rel']} | api {reading['status']} playing={reading.get('is_playing')} "
                f"item={reading.get('item')} on the speaker={reading.get('is_speaker')} "
                f"context={reading.get('context')}")
        if lib.redact(line.replace(str(summary['rel']), "")) != last:
            log(f"  {label} +{time.monotonic() - started:.1f}s: {line}")
            last = lib.redact(line.replace(str(summary['rel']), ""))
        time.sleep(every)


def takeover_c():
    """Path S plays; then someone starts another item on the speaker through Connect."""
    run = Run()
    try:
        device_id = run.spotify.credentials.get("speaker_device_id")
        queue_start(run, run.items["track"])
        wait_state(run.speaker, ("PLAYING",))
        wait_advancing(run)
        watch(run, 5, "S playing")
        log("--- now Connect starts another track on the speaker")
        mark = len(run.events.records)
        started = time.monotonic()
        status, body, _, took = connect_play(run, device_id, run.items["track2"])
        log(f"TAKEOVER by Connect -> {status} in {took * 1000:.0f} ms {body or ''}")
        watch(run, 12, "after Connect took over", every=0.5)
        first = next((at for at, service, fields in run.events.records[mark:]
                      if service == "AVTransport" and ("AVTransportURI" in fields or "CurrentTrackURI" in fields)),
                     None)
        log(f"TAKEOVER by Connect: first UPnP event with a new URI "
            f"{None if first is None else round(first - (started - lib.T0), 2)} s after the request")
        log("queue of the speaker now holds", run.speaker.queue(0, 1)[0], "item(s); actions:", run.speaker.actions())
    finally:
        run.finish()


def takeover_s():
    """Connect plays; then someone starts another item through the speaker's own service over UPnP."""
    run = Run()
    try:
        device_id = run.spotify.credentials.get("speaker_device_id")
        status, body, _, _ = connect_play(run, device_id, run.items["track2"], position_ms=20000)
        log(f"Connect start -> {status} {body or ''}")
        wait_state(run.speaker, ("PLAYING",), timeout=25)
        wait_api(run, True)
        watch(run, 5, "Connect playing")
        log("--- now path S starts another track over UPnP")
        mark = len(run.events.records)
        started = time.monotonic()
        queue_start(run, run.items["track"])
        watch(run, 20, "after S took over", every=0.5)
        log("events after the takeover:", len(run.events.records) - mark)
        log("the speaker among the Connect devices now:", run.device() is not None)
    finally:
        run.finish()


def cross():
    """What each interface can do to a session the other one started."""
    run = Run()
    try:
        device_id = run.spotify.credentials.get("speaker_device_id")
        log("--- Connect plays; pause and resume over UPnP")
        status, body, _, _ = connect_play(run, device_id, run.items["track"], position_ms=20000)
        log(f"Connect start -> {status} {body or ''}")
        wait_state(run.speaker, ("PLAYING",), timeout=25)
        wait_api(run, True)
        time.sleep(3)
        started = time.monotonic()
        run.speaker.pause()
        took, reading = wait_api(run, False, timeout=15)
        log(f"UPnP Pause on a Connect session: Web API is_playing false after {took} s; progress "
            f"{reading.get('progress_ms')}; UPnP {run.speaker.summary()['state']} rel={run.speaker.position()['rel_raw']}")
        time.sleep(3)
        run.speaker.play()
        took, reading = wait_api(run, True, timeout=15)
        log(f"UPnP Play on a paused Connect session: Web API is_playing true after {took} s; progress "
            f"{reading.get('progress_ms')}; UPnP {run.speaker.summary()['state']} rel={run.speaker.position()['rel_raw']}")
        time.sleep(3)
        run.speaker.pause()
        time.sleep(2)

        log("--- path S plays; what the Web API sees and may do")
        queue_start(run, run.items["track"])
        wait_state(run.speaker, ("PLAYING",))
        wait_advancing(run)
        time.sleep(4)
        run.both("S playing")
        for name, method, path, query in (
            ("pause", "PUT", "/me/player/pause", None),
            ("pause with device_id", "PUT", "/me/player/pause", {"device_id": device_id}),
        ):
            status, body, _, _ = run.spotify.call(method, path, query)
            time.sleep(1.5)
            log(f"Web API {name} on an S session -> {status} {body or ''}; speaker {run.speaker.transport()}")
        if run.speaker.transport() != "PLAYING":
            status, body, _, _ = connect_play(run, None)
            time.sleep(2)
            log(f"Web API resume on an S session -> {status} {body or ''}; speaker {run.speaker.transport()}")
            run.both("S after Web API resume")
    finally:
        run.finish()


def stop():
    speaker = find_speaker()
    state = speaker.transport()
    if state in ("PLAYING", "TRANSITIONING"):
        try:
            speaker.pause()
        except SoapFault:
            speaker.stop()
    time.sleep(1)
    log(brief_speaker(speaker.summary()))


if __name__ == "__main__":
    phase = sys.argv[1] if len(sys.argv) > 1 else ""
    if phase == "s-start":
        s_start()
    elif phase == "s-seek":
        s_seek()
    elif phase == "s-pause":
        s_pause(int(sys.argv[2]))
    elif phase == "s-forms":
        s_forms()
    elif phase == "c-start":
        c_start()
    elif phase == "c-pause":
        c_pause(int(sys.argv[2]))
    elif phase == "c-volume":
        c_volume()
    elif phase == "takeover-c":
        takeover_c()
    elif phase == "takeover-s":
        takeover_s()
    elif phase == "cross":
        cross()
    elif phase == "stop":
        stop()
    else:
        raise SystemExit(__doc__)
