#!/usr/bin/env python3
"""Try every request once and check what the test app really received.

    session.sh gnome python3 tests/e2e/actions.py
    session.sh x11 python3 tests/e2e/actions.py
"""

import os
import re
import subprocess
import sys
import time
from pathlib import Path

from client import act, call

HERE, WORK = Path(__file__).parent, Path(os.environ["E2E_WORK"])
GNOME = os.environ["XDG_SESSION_TYPE"] == "wayland"
CHECKS = []


class App:
    """One window of app.py, and the log of what it received."""

    def __init__(self, title, **env):
        path = WORK / f"{title}.log"
        path.touch()
        self.title, self.log = title, path.open(encoding="utf-8")
        warnings = (Path(os.environ["E2E_LOGS"]) / f"{title}.log").open("w")
        self.process = subprocess.Popen([HERE / "app.py", title, path], env=os.environ | env, stderr=warnings)
        assert call("wait", **{"for": "window"}, title=title, timeout_ms=15000)["ok"], f"{title} did not open"
        self.front()

    def front(self):
        act("window", op="activate", window={"title": self.title})

    def element(self, name, role=None):
        return {"name": name, "window": self.title, "exact": True} | ({"role": role} if role else {})

    def skip(self):
        self.log.read()

    def saw(self, pattern, seconds=3):
        """The groups of the first new log line that matches."""
        seen, end = [], time.time() + seconds
        while time.time() < end:
            line = self.log.readline().strip()
            if not line:
                time.sleep(0.02)
                continue
            seen.append(line)
            if m := re.fullmatch(pattern, line):
                return m.groups()
        raise AssertionError(f"expected {pattern!r}, the app saw {seen[-5:]}")


def check(name, only=None):
    def add(f):
        if only in (None, "gnome" if GNOME else "x11"):
            CHECKS.append((name, f))
        return f

    return add


def find(**target):
    reply = call("find", target=target, limit=5)
    assert reply["count"], f"nothing found for {target}"
    return reply["elements"][0]


def near(found, wanted, tolerance=1):
    gap = [abs(int(a) - b) for a, b in zip(found, wanted)]
    assert max(gap) <= tolerance, f"landed at {found}, aimed at {wanted}"


# --- mouse


@check("click")
def _(app):
    act("click", target=app.element("Add one"))
    app.saw("count 1")


@check("click x y")
def _(app):
    pad = find(**app.element("Pad"))
    act("click", x=pad["x"] + 40, y=pad["y"] + 30)
    near(app.saw(r"press 1 at (\d+),(\d+) .*"), (40, 30))


@check("click modifiers")
def _(app):
    act("click", target=app.element("Pad"), modifiers=["ctrl"])
    app.saw("press 1 .* mods ctrl .*")


@check("double_click")
def _(app):
    act("double_click", target=app.element("Pad"))
    app.saw("double 1 .*")


@check("triple_click")
def _(app):
    act("triple_click", target=app.element("Pad"))
    app.saw("triple 1 .*")


@check("right_click")
def _(app):
    act("right_click", target=app.element("Pad"))
    app.saw("press 3 .*")


@check("middle_click")
def _(app):
    act("middle_click", target=app.element("Pad"))
    app.saw("press 2 .*")


@check("long_press")
def _(app):
    act("long_press", target=app.element("Pad"), ms=700)
    (down,), (up,) = app.saw(r"press 1 .* time (\d+)"), app.saw(r"release 1 .* time (\d+)")
    held = int(up) - int(down)
    assert 650 < held < 1000, f"held {held} ms instead of 700"


@check("move")
def _(app):
    pad = find(**app.element("Pad"))
    act("move", x=pad["x"] + 60, y=pad["y"] + 50)
    app.saw("motion (60|61),(50|51)")


@check("scroll")
def _(app):
    row = find(**app.element("Row 005"))
    for direction in ("down", "up", "right", "left"):
        act("scroll", x=row["x"] + 100, y=row["y"] + 10, direction=direction, amount=2)
        app.saw(f"scrolled {direction}")


@check("drag x y")
def _(app):
    pad = find(**app.element("Pad"))
    act("drag", x1=pad["x"] + 20, y1=pad["y"] + 20, x2=pad["x"] + 300, y2=pad["y"] + 100)
    near(app.saw(r"press 1 at (\d+),(\d+) .*"), (20, 20))
    near(app.saw(r"release 1 at (\d+),(\d+) .*"), (300, 100))


@check("drag and drop")
def _(app):
    act("drag", **{"from": app.element("Parcel"), "to": app.element("Mailbox")}, steps=20, hold_ms=300)
    app.saw("dropped parcel")


# --- keyboard


@check("type")
def _(app):
    act("type", text="Élodie × 2 ✓", target=app.element("Name", "text"))
    app.saw("name Élodie × 2 ✓")


@check("key")
def _(app):
    act("key", key="ctrl+a")
    app.saw("key ctrl a")
    act("key", key="BackSpace")
    app.saw("name ?")


@check("key_down, key_up")
def _(app):
    act("key_down", key="shift")
    act("click", target=app.element("Pad"))
    app.saw("press 1 .* mods shift .*")
    act("key_up", key="shift")
    time.sleep(0.6)  # not a double click
    act("click", target=app.element("Pad"))
    app.saw("press 1 .* mods none .*")


# --- elements, without the mouse


@check("focus")
def _(app):
    act("focus", target=app.element("Option"))
    app.skip()
    act("focus", target=app.element("Name", "text"))
    app.saw("focus name")


@check("activate")
def _(app):
    act("activate", target=app.element("Add one"))
    app.saw(r"count \d+")


@check("set_text, insert_text")
def _(app):
    act("set_text", target=app.element("Name", "text"), text="Ada")
    app.saw("name Ada")
    act("insert_text", target=app.element("Name", "text"), text=" Lovelace", position=-1)
    app.saw("name Ada Lovelace")


@check("select_text, caret")
def _(app):
    act("select_text", target=app.element("Notes", "text"), start=0, end=5)
    app.saw("selected first")
    act("caret", target=app.element("Notes", "text"), offset=3)
    app.saw("caret 3")


@check("select")
def _(app):
    act("select", target=app.element("Second", "page tab"))
    app.saw("tab Second")


@check("set_value")
def _(app):
    act("set_value", target=app.element("Volume", "slider"), value=75)
    app.saw("volume 75")


@check("click, scrolled away")
def _(app):
    act("click", target=app.element("Row 150"))
    app.saw("row Row 150")


@check("combo box")
def _(app):
    act("click", target=app.element("Color", "combo box"))
    act("click", target={"name": "Blue", "role": "menu item", "exact": True})
    app.saw("color Blue")


@check("menu")
def _(app):
    act("menu", path=["File", "Export", "PDF"])
    app.saw("menu PDF")


# --- reading


@check("observe")
def _(app):
    windows = [w for a in call("observe")["apps"] for w in a["windows"] if w["title"] == app.title]
    names = {e["name"] for e in windows[0]["elements"]}
    assert windows[0]["focused"] and {"Add one", "Pad", "Row 150", "Volume"} <= names


@check("find")
def _(app):
    assert find(name="ADD ONE", window=app.title)["name"] == "Add one"
    assert "second line" in find(**app.element("Notes", "text"))["text"]
    assert find(**app.element("Volume", "slider"))["value"] == 75


@check("wait")
def _(app):
    pause = {"for": "text", "target": app.element("Notes", "text"), "contains": "third", "timeout_ms": 400}
    assert not call("wait", **pause)["ok"]
    act("insert_text", target=app.element("Notes", "text"), text="\nthird line", position=-1)
    assert call("wait", **pause)["ok"]


# --- apps and windows


@check("open_app")
def _(_app):
    act("open_app", name="Calculator")
    assert call("wait", **{"for": "window"}, title="Calculator", timeout_ms=15000)["ok"]


@check("GTK 4 app")
def _(_app):
    calculator = {"window": "Calculator", "exact": True}
    act("window", op="activate", window={"title": "Calculator"})
    ready = {"for": "element", "target": calculator | {"name": "=", "role": "button"}}
    assert call("wait", **ready, timeout_ms=15000)["ok"], "its buttons are not readable"
    for name in "12×3=":
        act("click", target=calculator | {"name": name, "role": "button"})
    shown = {"for": "text", "target": calculator | {"role": "text"}, "contains": "36"}
    assert call("wait", **shown)["ok"], "12×3= did not give 36"


@check("window activate")
def _(app):
    app.front()
    assert call("wait", **{"for": "focus"}, title=app.title)["ok"]


@check("X11 app under Wayland", only="gnome")
def _(_app):
    other = App("X11 bench", GDK_BACKEND="x11")
    pad = find(**other.element("Pad"))
    act("click", x=pad["x"] + 40, y=pad["y"] + 30)
    near(other.saw(r"press 1 at (\d+),(\d+) .*"), (40, 30))
    act("type", text="cafe 42", target=other.element("Name", "text"))
    other.saw("name cafe 42")
    other.process.terminate()


@check("window, other operations", only="x11")
def _(app):
    def state(**fields):
        return act("window", window={"title": app.title}, **fields)["window"]

    assert state(op="maximize")["maximized"] and not state(op="unmaximize")["maximized"]
    assert state(op="fullscreen")["fullscreen"] and not state(op="unfullscreen")["fullscreen"]
    assert state(op="minimize")["minimized"] and state(op="activate")["focused"]
    assert state(op="move_resize", x=60, y=50, width=900, height=600)["width"] == 900
    assert state(op="close")["closed"]
    app.process.wait(5)


def main():
    app = App("Test bench")
    failed = 0
    for name, run in CHECKS:
        app.skip()
        start = time.time()
        try:
            run(app)
            print(f"  ok    {name}  ({(time.time() - start) * 1000:.0f} ms)", flush=True)
        except AssertionError as e:
            failed += 1
            print(f"  FAIL  {name}: {e}", flush=True)
    print(f"{len(CHECKS) - failed}/{len(CHECKS)} on {'GNOME Wayland' if GNOME else 'X11'}")
    sys.exit(bool(failed))


main()
