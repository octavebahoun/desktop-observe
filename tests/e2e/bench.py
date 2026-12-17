#!/usr/bin/env python3
"""Time one step of an agent, next to two usual ways of reading the same window.

    session.sh gnome python3 tests/e2e/bench.py [RUNS]
    session.sh x11 python3 tests/e2e/bench.py [RUNS]

Each timed read follows a key press, as in a real loop: the server then reads
the window again instead of answering from its 2-second memory. Clicks go to two
buttons in turn: on the same spot, the server waits so as not to double-click.
"""

import itertools
import json
import os
import shutil
import socket
import statistics
import subprocess
import sys
import time
from pathlib import Path

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi  # noqa: E402

from client import act, call  # noqa: E402

RUNS = int(sys.argv[1]) if len(sys.argv) > 1 else 50
HERE, WORK, BIN = Path(__file__).parent, Path(os.environ["E2E_WORK"]), Path(os.environ["E2E_BIN"])
X11 = os.environ["XDG_SESSION_TYPE"] == "x11"
HOST, PORT = os.environ["DESKTOP_OBSERVE_ADDR"].split(":")


def raw(**request):
    """The answer as bytes, over a new connection like the MCP server does."""
    with socket.create_connection((HOST, int(PORT))) as s:
        s.sendall(json.dumps(request).encode() + b"\n")
        return s.makefile("rb").readline()


class Mcp:
    def __init__(self):
        self.p = subprocess.Popen([BIN / "desktop-observe-mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.ask("initialize", protocolVersion="2025-06-18", capabilities={}, clientInfo={"name": "bench", "version": "1"})

    def ask(self, method, **params):
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).encode() + b"\n")
        self.p.stdin.flush()
        return self.p.stdout.readline()

    def observe(self):
        return self.ask("tools/call", name="observe", arguments={})


def python_atspi(title):
    """Name, role, states and place of what is on screen, one node after another."""
    desktop, found = Atspi.get_desktop(0), []

    def walk(node):
        states = node.get_state_set()
        if not states.contains(Atspi.StateType.SHOWING):
            return
        box = node.get_extents(Atspi.CoordType.WINDOW)
        found.append([node.get_name(), node.get_role_name(), box.x, box.y, box.width, box.height])
        for i in range(node.get_child_count()):
            if child := node.get_child_at_index(i):
                walk(child)

    for i in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(i)
        for j in range(app.get_child_count() if app else 0):
            frame = app.get_child_at_index(j)
            if frame and frame.get_name() == title:
                frame.clear_cache()
                walk(frame)
    assert found, f"{title} not found with Python"
    return json.dumps(found).encode()


def screenshot():
    return subprocess.run(["import", "-window", "root", "png:-"], check=True, capture_output=True).stdout


def measure(label, f, before=None):
    times, size = [], 0
    for _ in range(RUNS):
        if before:
            before()
        start = time.perf_counter()
        size = len(f() or b"")
        times.append((time.perf_counter() - start) * 1000)
    times.sort()
    p95 = times[min(len(times) - 1, int(len(times) * 0.95))]
    kb = f"{size / 1000:.1f} kB" if size else ""
    print(f"| {label} | {statistics.median(times):.0f} ms | {p95:.0f} ms | {kb} |", flush=True)


def elements(title):
    seen = [w for a in json.loads(raw(type="observe"))["apps"] for w in a["windows"] if w["title"] == title]
    assert seen and seen[0]["focused"], f"{title} is not focused"
    return len(seen[0]["elements"])


def nudge():
    act("key", key="shift")


def window(title, label, *buttons):
    act("window", op="activate", window={"title": title})
    targets = [{"name": b, "role": "button", "window": title, "exact": True} for b in buttons]
    assert call("wait", **{"for": "element"}, target=targets[0], timeout_ms=15000)["ok"]
    turn = itertools.cycle(targets)
    nudge()
    print(f"\n{label}, {elements(title)} elements\n\n| | median | p95 | answer |\n|---|---|---|---|")
    mcp = Mcp()
    measure("observe", lambda: raw(type="observe"), nudge)
    measure("observe, through MCP", mcp.observe, nudge)
    mcp.p.kill()
    measure("same window read in Python (AT-SPI)", lambda: python_atspi(title), nudge)
    if X11 and shutil.which("import"):
        measure("screenshot of the screen (not yet understood)", screenshot, nudge)
    measure("find one button", lambda: raw(type="find", target=next(turn)), nudge)
    measure("click a button by name", lambda: act("click", target=next(turn)) and None, nudge)

    def step():
        raw(type="observe")
        act("click", target=next(turn))
        return raw(type="observe")

    measure("whole step: observe, click, observe", step, nudge)
    measure("observe again, nothing done since", lambda: raw(type="observe"))


app = subprocess.Popen([HERE / "app.py", "Test bench", WORK / "bench.log"], stderr=subprocess.DEVNULL)
assert call("wait", **{"for": "window"}, title="Test bench", timeout_ms=15000)["ok"]
print(f"{'X11' if X11 else 'GNOME on Wayland'}, {RUNS} runs each, load {os.getloadavg()[0]:.1f}")
window("Test bench", "GTK 3 test app", "Add one", "Pad")
act("open_app", name="Calculator")
assert call("wait", **{"for": "window"}, title="Calculator", timeout_ms=15000)["ok"]
window("Calculator", "GTK 4 calculator", "1", "2")
pid = subprocess.run(["pgrep", "-xu", str(os.getuid()), "desktop-observe"], capture_output=True, text=True).stdout.split()
for p in pid:
    if f"E2E_WORK={WORK}".encode() in Path(f"/proc/{p}/environ").read_bytes():
        rss = next(line for line in Path(f"/proc/{p}/status").read_text().splitlines() if line.startswith("VmRSS"))
        print(f"\nserver: {int(rss.split()[1]) / 1000:.0f} MB of memory, {(BIN / 'desktop-observe').stat().st_size / 1e6:.1f} MB on disk")
