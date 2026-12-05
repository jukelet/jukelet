#!/usr/bin/env python3
"""Watches the speaker and the account for a while without sending the speaker a command: for a session that
somebody starts from the Spotify app, which the check cannot start itself.

    JUKELET_SPIKE_CREDENTIALS=... python3 observe.py SECONDS

Logs what the speaker reports over UPnP (state, URIs, position, the fields of its events) beside what the Web API
reports (the player and the list of devices), whenever either changes. Should the speaker appear among the
account's devices, its identifier is kept in the credentials file for the Connect phases of measure.py.
"""

import sys
import time

import lib
from lib import Events, Spotify, find_speaker, log


def main():
    seconds = float(sys.argv[1]) if len(sys.argv) > 1 else 30.0
    speaker = find_speaker()
    spotify = Spotify()
    name = spotify.credentials.get("speaker_name")
    events = Events(speaker)
    started = time.monotonic()
    last = None
    try:
        while time.monotonic() - started < seconds:
            summary = speaker.summary()
            position = speaker.position()
            reading = spotify.player()
            status, devices = spotify.devices()
            device = next((device for device in devices if device.get("name") == name), None)
            if device and spotify.credentials.get("speaker_device_id") != device.get("id"):
                log("the speaker is a device of the account; an identifier was stored before:",
                    spotify.credentials.get("speaker_device_id") is not None)
                spotify.credentials["speaker_device_id"] = device["id"]
                lib.save_credentials(spotify.credentials)
            on_speaker = reading.get("device_name") == name
            listed = None if device is None else {key: device.get(key) for key in (
                "type", "is_active", "is_restricted", "supports_volume", "volume_percent")}
            line = (f"upnp {summary['state']} vol={summary['volume']} media={summary['media_uri'][:40]} "
                    f"track={summary['track_uri'][:70]} dur={position['duration']} tracks={position['track']} "
                    f"title={'<dc:title>' in position['meta']} | api {reading['status']} "
                    f"playing={reading.get('is_playing')} item={reading.get('item')} "
                    f"context={reading.get('context')} type={reading.get('currently_playing_type')} "
                    f"on the speaker={on_speaker} device={reading.get('device_type')} "
                    f"vol={reading.get('device_volume')} disallows={reading.get('disallows')} | "
                    f"devices {status}: {len(devices)}, the speaker listed: {listed}")
            if lib.redact(line) != last:
                log(f"+{time.monotonic() - started:.1f}s rel={summary['rel']} progress={reading.get('progress_ms')}: {line}")
                last = lib.redact(line)
            elif reading.get("progress_ms") is not None and position["rel"] is not None:
                log(f"+{time.monotonic() - started:.1f}s rel={position['rel']} progress={reading['progress_ms']} "
                    f"ts_age={(reading['at'] * 1000 - (reading['timestamp'] or 0)) / 1000:.1f}s "
                    f"api-upnp={reading['progress_ms'] / 1000 - position['rel']:+.2f}s")
            time.sleep(1.0)
    finally:
        events.close()


if __name__ == "__main__":
    main()
