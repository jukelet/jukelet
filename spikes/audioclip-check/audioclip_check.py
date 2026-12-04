#!/usr/bin/env python3
"""Hardware check of row D1 of plan-0.3.md (D40): does a Sonos speaker answer the local `audioClip` interface?

Throwaway evidence, not built on. The interface is the speaker's local WebSocket API on port 1443, which is not in
Sonos's public documentation; the key it asks for is not part of this repository and is given in the environment
(SONOS_API_KEY), so that whether and with which key the plugin uses it stays the owner's choice (D40).

Usage:
    SONOS_API_KEY=... python3 -I audioclip_check.py <speaker-address> [clip-url [volume]]

Without a clip URL it only asks for the household and the groups and prints the player's capabilities (no sound).
With one it asks the speaker to play the clip over whatever plays, and prints every message for 15 seconds.
Only the standard library is used: a minimal WebSocket client over TLS (the speaker's certificate is self-signed).
"""

import base64
import json
import os
import socket
import ssl
import struct
import sys
import time

PROTOCOL = "v1.api.smartspeaker.audio"


def connect(host, key):
    context = ssl.create_default_context()
    context.check_hostname = False
    context.verify_mode = ssl.CERT_NONE
    raw = socket.create_connection((host, 1443), timeout=5)
    sock = context.wrap_socket(raw, server_hostname=host)
    nonce = base64.b64encode(os.urandom(16)).decode()
    request = (
        f"GET /websocket/api HTTP/1.1\r\nHost: {host}:1443\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
        f"Sec-WebSocket-Key: {nonce}\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: {PROTOCOL}\r\n"
        f"X-Sonos-Api-Key: {key}\r\n\r\n"
    )
    sock.sendall(request.encode())
    head = b""
    while b"\r\n\r\n" not in head:
        chunk = sock.recv(1)
        if not chunk:
            break
        head += chunk
    status = head.split(b"\r\n", 1)[0].decode(errors="replace")
    print(f"handshake: {status}")
    if " 101 " not in status:
        print(head.decode(errors="replace"))
        sys.exit(1)
    return sock


def send(sock, message):
    data = json.dumps(message).encode()
    mask = os.urandom(4)
    header = bytes([0x81])
    if len(data) < 126:
        header += bytes([0x80 | len(data)])
    else:
        header += bytes([0x80 | 126]) + struct.pack(">H", len(data))
    sock.sendall(header + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(data)))
    print(f">> {json.dumps(message)}")


def pong(sock, payload):
    mask = os.urandom(4)
    sock.sendall(bytes([0x8A, 0x80 | len(payload)]) + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(payload)))


def receive(sock, timeout):
    sock.settimeout(timeout)

    def exactly(n):
        data = b""
        while len(data) < n:
            chunk = sock.recv(n - len(data))
            if not chunk:
                raise ConnectionError("closed")
            data += chunk
        return data

    # A message may come in several frames, and control frames (ping, pong) may come between them.
    message = b""
    while True:
        first, second = exactly(2)
        length = second & 0x7F
        if length == 126:
            length = struct.unpack(">H", exactly(2))[0]
        elif length == 127:
            length = struct.unpack(">Q", exactly(8))[0]
        payload = exactly(length)
        opcode = first & 0x0F
        if opcode == 0x8:
            raise ConnectionError(f"closed by the speaker: {payload!r}")
        if opcode == 0x9:
            pong(sock, payload)
            continue
        if opcode == 0xA:
            continue
        message += payload
        if first & 0x80:
            break
    text = message.decode(errors="replace")
    print(f"<< {text}")
    return json.loads(text)


def main():
    host = sys.argv[1]
    clip = sys.argv[2] if len(sys.argv) > 2 else None
    volume = int(sys.argv[3]) if len(sys.argv) > 3 else None
    key = os.environ["SONOS_API_KEY"]
    sock = connect(host, key)
    # An empty command is refused, but the answer names the household.
    send(sock, [{}, {}])
    household = receive(sock, 5)[0].get("householdId")
    send(sock, [{"namespace": "groups:1", "command": "getGroups", "householdId": household}, {}])
    groups = receive(sock, 5)
    players = groups[1].get("players", [])
    player = next((p for p in players if f"//{host}:" in p.get("websocketUrl", "")), None)
    if player is None:
        print("the speaker is not among the players of its groups")
        sys.exit(1)
    print(f"player: {player.get('name')}, capabilities: {player.get('capabilities')}, "
          f"software: {player.get('softwareVersion')}, api: {player.get('apiVersion')}")
    if clip is None:
        return
    options = {"name": "Jukelet check", "appId": "org.jukelet.check", "streamUrl": clip}
    if volume is not None:
        options["volume"] = volume
    asked = time.monotonic()
    send(sock, [{"namespace": "audioClip:1", "command": "loadAudioClip", "playerId": player["id"]}, options])
    until = asked + 15
    while time.monotonic() < until:
        try:
            receive(sock, max(0.1, until - time.monotonic()))
            print(f"   at {time.monotonic() - asked:.3f} s after the request")
        except socket.timeout:
            break


if __name__ == "__main__":
    main()
