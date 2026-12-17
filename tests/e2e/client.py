"""Talk to the desktop-observe server: one JSON line per request."""

import json
import os
import socket
import sys

HOST, PORT = os.environ.get("DESKTOP_OBSERVE_ADDR", "127.0.0.1:8765").rsplit(":", 1)


def call(type, **fields):
    with socket.create_connection((HOST, int(PORT)), 5) as s:
        s.settimeout(60)
        s.sendall((json.dumps({"type": type, **fields}) + "\n").encode())
        return json.loads(s.makefile(encoding="utf-8").readline())


def act(action, **fields):
    reply = call("act", action=action, **fields)
    if not reply["ok"]:
        raise AssertionError(f"{action}: {reply['error']}")
    return reply


if __name__ == "__main__":
    print(json.dumps(call(sys.argv[1]), ensure_ascii=False, indent=2))
