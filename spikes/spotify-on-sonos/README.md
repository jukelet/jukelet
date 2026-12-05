# spotify-on-sonos

Throwaway evidence for row A2 of `docs/plan-0.4.md` (D88): how a Spotify item is played on a Sonos speaker through
the speaker's own Spotify service, started over UPnP ("path S"), and through Spotify Connect with the speaker as a
device of the account, started through the Web API ("path C"); how the position is read on each; what each side
reports when the other takes the speaker over; whether a paused item comes back at its position. It is not built
on. What it found is in section 4 of the plan.

**State on 2026-12-05**: the phases of path S (`s-start`, `s-seek`, `s-pause`, `s-forms`) were run against the
reference speaker, and `observe.py` read a session that the Spotify app had started. The phases of path C
(`c-start`, `c-pause`, `c-volume`, `takeover-c`, `takeover-s`, `cross`) have never run: the Web API refuses every
command for this speaker ("Restricted device"), so they have nothing to start. They stay for a speaker that the
Web API does control.

Only the standard library of Python is used. Nothing secret is in these files, and everything they print is
redacted: addresses, the speaker's identifier, the account's devices and the identifiers of items do not appear in
a log.

## What it needs

- `JUKELET_SPIKE_CREDENTIALS`: a JSON file outside the repository, readable by its owner only:

  ```json
  {"client_id": "…", "client_secret": "…", "speaker_name": "<the room of the speaker>",
   "token": {"access_token": "…", "refresh_token": "…", "expires_at": 0, "scope": "…"}}
  ```

  The token is one of the authorisation code flow with the scopes `user-read-playback-state` and
  `user-modify-playback-state`. The check renews the access token and writes it back to this file. Should the
  service answer a renewal with a new refresh token, the file gets `"rotated": true` and a line is printed: whoever
  shares that token must then be given the new one.
- `JUKELET_SPIKE_ITEMS`: a JSON file with the items to play, with the keys `track`, `track2`, `album`, `playlist`
  and `episode` and values such as `spotify:track:…`. Choose quiet ones; they are played.
- `JUKELET_SPIKE_SPEAKER` (optional): the speaker's address. Without it the speaker is found by SSDP and the room
  name of the credentials file.
- `JUKELET_SPIKE_VOLUME` (optional, default 2): the volume of the run. The check never goes above 5 and sets the
  volume back if anything raises it.
- `JUKELET_SPIKE_SAMPLE` (optional, default 62): for how many seconds a phase samples the position.
- `JUKELET_SPIKE_SERVICE_TYPE` (optional, default 2311): the speaker's type of the Spotify service, which
  `readonly.py speaker` prints.

## Running it

```text
python3 state.py [--save-queue FILE]   # reads the speaker and the account, changes nothing
python3 readonly.py speaker            # what the speaker knows of the Spotify service
python3 readonly.py api                # status codes of read-only endpoints for this app
python3 readonly.py search "<words>" [track|album|playlist|episode]
python3 measure.py <phase>             # see the top of measure.py for the phases
python3 observe.py SECONDS             # reads both sides once a second, sends the speaker no command
```

Every phase of `measure.py` **makes sound and replaces the speaker's queue**: ask the owner of the speaker first,
save the queue with `state.py --save-queue`, and put the volume back afterwards. A phase refuses to start when the
speaker plays something that is not one of the check's items, or when the speaker is grouped with others.
