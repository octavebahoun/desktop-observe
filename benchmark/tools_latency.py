#!/usr/bin/env python3
"""Matrice complète des latences, en mode complet.

    session.sh gnome python3 benchmark/tools_latency.py [--runs N] [--quick]
    session.sh x11   python3 benchmark/tools_latency.py

Écrit benchmark/results/<env>-latency.json (échantillons bruts, ms,
horloge monotone perf_counter). Mode --quick : 1/5 des effectifs, pour valider
le script sans remplacer les mesures du mode complet.

Chaque lecture chronométrée suit un `nudge` (touche shift) pour vider la
mémoire de 2 s du serveur, sauf quand le cache est justement ce qu'on mesure.
"""

import argparse
import json
import os
import socket
import statistics
import subprocess
import sys
import time
from pathlib import Path

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi  # noqa: E402

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
sys.path.insert(0, str(ROOT / "tests" / "e2e"))
import client  # noqa: E402

X11 = os.environ["XDG_SESSION_TYPE"] == "x11"
HOST, PORT = os.environ["DESKTOP_OBSERVE_ADDR"].split(":")
RESULTS = HERE / "results"
WORK = Path(os.environ["E2E_WORK"])


def raw(**request):
    with socket.create_connection((HOST, int(PORT))) as s:
        s.sendall(json.dumps(request).encode() + b"\n")
        return s.makefile("rb").readline()


def call(**request):
    with socket.create_connection((HOST, int(PORT))) as s:
        s.settimeout(60)
        s.sendall(json.dumps(request).encode() + b"\n")
        return json.loads(s.makefile(encoding="utf-8").readline())


def act(action, **fields):
    reply = call(type="act", action=action, **fields)
    if not reply["ok"]:
        raise AssertionError(f"{action}: {reply['error']}")
    return reply


class Mcp:
    """Serveur MCP sur stdio, une connexion persistante (comme bench.py)."""

    def __init__(self):
        bin = Path(os.environ["E2E_BIN"])
        self.p = subprocess.Popen(
            [bin / "desktop-observe-mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE
        )
        self.ask("initialize", protocolVersion="2025-06-18", capabilities={},
                 clientInfo={"name": "bench", "version": "2"})
        self.ask("notifications/initialized")

    def ask(self, method, **params):
        self.p.stdin.write(
            json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).encode()
            + b"\n"
        )
        self.p.stdin.flush()
        return self.p.stdout.readline()


def measure(f, runs, before=None):
    """Échantillons bruts en ms, horloge monotone, échauffement exclu."""
    for _ in range(3):
        f()
    times = []
    for _ in range(runs):
        if before:
            before()
        start = time.perf_counter()
        f()
        times.append((time.perf_counter() - start) * 1000)
    return times


def pct(samples, p):
    s = sorted(samples)
    return s[min(len(s) - 1, int(len(s) * p))]


def summarize(samples):
    if not samples:
        return None
    return {
        "n": len(samples),
        "min": round(min(samples), 2),
        "median": round(statistics.median(samples), 2),
        "mean": round(statistics.fmean(samples), 2),
        "p50": round(pct(samples, 0.50), 2),
        "p95": round(pct(samples, 0.95), 2),
        "p99": round(pct(samples, 0.99), 2),
        "max": round(max(samples), 2),
        "p99_unreliable": len(samples) < 100,
    }


def nudge():
    act("key", key="shift")


def observe():
    return raw(type="observe")


def elements(title):
    seen = [w for a in json.loads(observe())["apps"] for w in a["windows"] if w["title"] == title]
    assert seen and seen[0]["focused"], f"{title} n'est pas en focus"
    return len(seen[0]["elements"])


def window(title, buttons):
    act("window", op="activate", window={"title": title})
    target = {"name": buttons[0], "role": "button", "window": title, "exact": True}
    assert call(type="wait", **{"for": "element"}, target=target, timeout_ms=15000)["ok"]
    nudge()
    return elements(title)


def python_atspi(title):
    """Même fenêtre lue avec la bibliothèque AT-SPI habituelle, un nœud après
    l'autre : nom, rôle, états, géométrie. Sortie plus pauvre que observe."""

    def walk(node):
        states = node.get_state_set()
        if not states.contains(Atspi.StateType.SHOWING):
            return 0
        box = node.get_extents(Atspi.CoordType.WINDOW)
        count = 1
        for i in range(node.get_child_count()):
            if child := node.get_child_at_index(i):
                count += walk(child)
        return count

    desktop = Atspi.get_desktop(0)
    found = 0
    for i in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(i)
        for j in range(app.get_child_count() if app else 0):
            frame = app.get_child_at_index(j)
            if frame and frame.get_name() == title:
                frame.clear_cache()
                found = walk(frame)
    assert found, f"{title} introuvable en Python AT-SPI"
    return found


def collect_window(title, buttons, runs):
    """Matrice observe/find/act/boucle sur une fenêtre."""
    size = window(title, buttons)
    out = {"elements": size}
    out["observe_cold"] = measure(observe, runs, nudge)
    out["observe_warm"] = measure(observe, runs)
    out["observe_expired"] = measure(observe, max(5, runs // 6),
                                     before=lambda: time.sleep(2.05))
    out["python_atspi_walk"] = measure(lambda: python_atspi(title), max(10, runs // 6), nudge)
    out["find_exact"] = measure(lambda: raw(type="find", target={"name": buttons[0], "role": "button", "window": title, "exact": True}), runs, nudge)
    out["find_fuzzy"] = measure(lambda: raw(type="find", target={"name": buttons[0].lower(), "role": "button", "window": title}), runs, nudge)
    out["find_absent"] = measure(lambda: raw(type="find", target={"name": "zz-introuvable-zz", "window": title}), max(10, runs // 10), nudge)
    out["click_by_name"] = measure(lambda: act("click", target={"name": buttons[0], "role": "button", "window": title, "exact": True}), max(10, runs // 6), nudge)
    if X11 and title == "Test bench":
        pad = call(type="find", target={"name": "Pad", "role": "button", "window": title, "exact": True})["elements"][0]
        out["click_by_coords"] = measure(lambda: act("click", x=pad["x"] + 40, y=pad["y"] + 30), max(10, runs // 6), nudge)

    def step():
        observe()
        act("click", target={"name": buttons[0], "role": "button", "window": title, "exact": True})
        observe()

    out["loop_observe_act_observe"] = measure(step, max(10, runs // 6), nudge)

    # Échantillon d'une réponse pour le volume (octets / JSON / tokens).
    reply = observe()
    out["response_bytes"] = len(reply)
    out["response_json_bytes"] = len(json.dumps(json.loads(reply), ensure_ascii=False).encode())
    fnd = raw(type="find", target={"name": buttons[0], "window": title, "exact": True})
    out["find_response_bytes"] = len(fnd)
    samples = RESULTS / "samples"
    samples.mkdir(exist_ok=True)
    env = "x11" if X11 else "gnome"
    slug = "testbench" if title == "Test bench" else "calculator"
    (samples / f"{env}-{slug}-observe.json").write_bytes(reply)
    (samples / f"{env}-{slug}-find.json").write_bytes(fnd)
    return out


def wait_matrix(title, text_target=None, trigger=None):
    """Délai entre le changement réel (application de test) et la détection.
    Le volet texte (apparition/disparition) n'existe que si l'app a un champ
    texte : la GTK 4 calculatrice n'en a pas de nommable, on s'y limite aux
    attentes d'élément et au timeout."""
    out = {}
    out["wait_present"] = measure(
        lambda: call(type="wait", **{"for": "element"}, target={"name": "Add one" if title == "Test bench" else "=", "window": title, "exact": True}, timeout_ms=5000), 50
    )
    out["wait_timeout"] = measure(
        lambda: call(type="wait", **{"for": "element"}, target={"name": "zz-jamais", "window": title}, timeout_ms=300)["ok"], 20
    )
    if text_target is None:
        return out
    pause = {"for": "text", "target": text_target, "contains": "cycle", "timeout_ms": 3000}

    def appearance():
        trigger()
        return call(type="wait", **pause)["ok"]

    out["wait_appearance_total"] = measure(appearance, 15)
    out["wait_appearance_detect"] = measure(
        lambda: call(type="wait", **pause)["ok"], 15, before=trigger
    )

    def disappear():
        act("set_text", target=text_target, text="gone")
        return not call(type="wait", **pause)["ok"]

    out["wait_disappear"] = measure(disappear, 10)
    return out


def act_matrix(title):
    """Act : acquittement du serveur ; l'effet réel est vérifié dans
    accuracy.py. La calculatrice n'a ni champ texte, ni case, ni menu :
    ces actions ne sont mesurées que sur l'app de test."""
    out = {}
    tgt = lambda name, role: {"name": name, "role": role, "window": title, "exact": True}
    main = "Add one" if title == "Test bench" else "1"
    out["act_focus"] = measure(lambda: act("focus", target=tgt(main, "button")), 50)
    out["act_activate"] = measure(lambda: act("activate", target=tgt(main, "button")), 50)
    out["act_window_activate"] = measure(lambda: act("window", op="activate", window={"title": title}), 50)
    out["act_key"] = measure(lambda: act("key", key="shift"), 50)
    out["act_scroll"] = measure(lambda: act("scroll", direction="down", amount=1, target=tgt(main, "button")), 30)
    out["act_click"] = measure(lambda: act("click", target=tgt(main, "button")), 30)
    if title == "Test bench":
        out["act_type"] = measure(lambda: act("type", text="abc", target=tgt("Name", "text")), 30)
        out["act_menu"] = measure(lambda: act("menu", path=["File", "Export", "PDF"]), 20)
    return out


def mcp_vs_tcp(title, runs):
    """Même résultat, mêmes conditions : TCP direct contre MCP sur stdio."""
    out = {}
    mcp = Mcp()

    def mcp_observe():
        mcp.ask("tools/call", name="observe", arguments={})

    def mcp_find():
        mcp.ask("tools/call", name="find", arguments={"target": {"name": "Add one", "window": title, "exact": True}})

    out["observe_tcp"] = measure(observe, runs, nudge)
    out["observe_mcp"] = measure(mcp_observe, runs, nudge)
    out["find_tcp"] = measure(lambda: raw(type="find", target={"name": "Add one", "window": title, "exact": True}), runs, nudge)
    out["find_mcp"] = measure(mcp_find, runs, nudge)
    mcp.p.kill()

    # Sérialisation côté client, sur la vraie charge utile.
    payload = json.loads(observe())
    body = json.dumps(payload).encode()
    out["serialize_json"] = measure(lambda: json.dumps(payload), runs)
    out["parse_json"] = measure(lambda: json.loads(body), runs)
    return out


def limits_sweep():
    """Plafonds documentés : 3000 nœuds visités, 250 éléments, mémoire 2 s."""
    out = {"tree": []}
    rows = [50, 150, 250, 400, 800, 1600]
    if QUICK:
        rows = [50, 400, 1600]
    for r in rows:
        app = subprocess.Popen([HERE.parent / "tests" / "e2e" / "app.py", f"Tree {r}", WORK / f"tree{r}.log", str(r)],
                               stderr=subprocess.DEVNULL)
        assert call(type="wait", **{"for": "window"}, title=f"Tree {r}", timeout_ms=15000)["ok"]
        act("window", op="activate", window={"title": f"Tree {r}"})
        nudge()
        reply = json.loads(observe())
        win = [w for a in reply["apps"] for w in a["windows"] if w["title"] == f"Tree {r}"][0]
        times = measure(observe, 10, nudge)
        out["tree"].append({
            "rows": r,
            "elements": len(win["elements"]),
            "truncated": win.get("truncated"),
            "observe_ms": summarize(times),
        })
        app.terminate()
        app.wait(5)
    return out


def run(title, buttons, runs):
    nudge()
    print(f"### {title}", flush=True)
    result = {}
    result["elements"] = window(title, buttons)
    result["ping"] = measure(lambda: raw(type="ping"), runs * 4)
    result["detect"] = measure(lambda: raw(type="detect"), runs)
    result.update(collect_window(title, buttons, runs))
    if title == "Test bench":
        name_target = {"name": "Name", "role": "text", "window": title, "exact": True}
        result.update(wait_matrix(title, text_target=name_target,
                                  trigger=lambda: act("set_text", target=name_target, text=f"cycle-{time.monotonic():.3f}")))
    else:
        result.update(wait_matrix(title))
    result.update(act_matrix(title))
    result.update(mcp_vs_tcp(title, runs))
    for name, samples in result.items():
        if isinstance(samples, list):
            result[name] = summarize(samples)
    return result


def main():
    global QUICK
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=200)
    ap.add_argument("--tag", default="", help="suffixe du fichier (répétitions)")
    ap.add_argument("--quick", action="store_true")
    a = ap.parse_args()
    QUICK = a.quick
    RUNS = a.runs
    if QUICK:
        RUNS = max(5, RUNS // 5)

    RESULTS.mkdir(exist_ok=True)
    env = "x11" if X11 else "gnome"
    app = subprocess.Popen([HERE.parent / "tests" / "e2e" / "app.py", "Test bench", WORK / "bench.log"],
                           stderr=subprocess.DEVNULL)
    assert call(type="wait", **{"for": "window"}, title="Test bench", timeout_ms=15000)["ok"]

    report = {
        "env": env,
        "runs": RUNS,
        "load": os.getloadavg(),
        "started": time.strftime("%Y-%m-%d %H:%M:%S"),
        "gtk3": run("Test bench", ["Add one", "Pad"], RUNS),
    }
    act("open_app", name="Calculator")
    assert call(type="wait", **{"for": "window"}, title="Calculator", timeout_ms=15000)["ok"]
    report["gtk4"] = run("Calculator", ["1", "2"], RUNS)
    report["limits"] = limits_sweep()

    f = RESULTS / (f"{env}-latency-{a.tag}.json" if a.tag else f"{env}-latency.json")
    f.write_text(json.dumps(report, indent=1, ensure_ascii=False))
    print(f"écrit : {f}", flush=True)


if __name__ == "__main__":
    main()
