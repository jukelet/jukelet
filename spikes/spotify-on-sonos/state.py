#!/usr/bin/env python3
"""Reads the speaker and the account without changing either: the first and the last step of every run.

    JUKELET_SPIKE_CREDENTIALS=... python3 state.py [--save-queue FILE]
"""

import json
import os
import sys

from lib import Spotify, brief_speaker, find_speaker, log


def main():
    speaker = find_speaker()
    log("speaker found:", speaker.room() and "<the room of the credentials file>", speaker.description())
    coordinator, members = speaker.group()
    log(f"group: {len(members)} member(s); this speaker is the coordinator: {coordinator == speaker.udn()}")
    summary = speaker.summary()
    log(brief_speaker(summary))
    log("play mode:", speaker.play_mode(), "actions:", speaker.actions())
    total, didl = speaker.queue()
    log(f"queue: {total} item(s)")
    if "--save-queue" in sys.argv:
        path = sys.argv[sys.argv.index("--save-queue") + 1]
        fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(fd, "w", encoding="utf-8") as file:
            json.dump({"summary": summary, "media": speaker.media(), "position": speaker.position(),
                       "play_mode": speaker.play_mode(), "queue_total": total, "queue_didl": didl}, file)
        log("state and queue saved")

    spotify = Spotify()
    reading = spotify.player(quiet=False)
    log("GET /me/player:", {key: value for key, value in reading.items() if key not in ("item_name", "device_name")})
    status, devices = spotify.devices()
    log(f"GET /me/player/devices -> {status}: {len(devices)} device(s)")
    name = spotify.credentials.get("speaker_name")
    for device in devices:
        log("  device:", "THE SPEAKER" if device.get("name") == name else "another device",
            {key: device.get(key) for key in ("type", "is_active", "is_restricted", "is_private_session",
                                              "supports_volume", "volume_percent")})


if __name__ == "__main__":
    main()
