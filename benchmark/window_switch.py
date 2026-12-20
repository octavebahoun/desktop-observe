#!/usr/bin/env python3
"""Coût du premier observe après un changement de fenêtre (act window
activate), selon le délai laissé. Mesure la stabilisation réelle.

    session.sh gnome python3 benchmark/window_switch.py
    session.sh x11   python3 benchmark/window_switch.py
"""

import json
import os
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
sys.path.insert(0, str(ROOT / "tests" / "e2e"))
import client  # noqa: E402

RESULTS = HERE / "results"
WORK = Path(os.environ["E2E_WORK"])


def main():
    RESULTS.mkdir(exist_ok=True)
    env = "x11" if os.environ["XDG_SESSION_TYPE"] == "x11" else "gnome"
    a = subprocess.Popen([ROOT / "tests" / "e2e" / "app.py", "Test bench", WORK / "bench.log"],
                         stderr=subprocess.DEVNULL)
    b = subprocess.Popen([HERE / "slowapp.py", "Slow app", WORK / "slow.log"],
                         stderr=subprocess.DEVNULL)
    for title in ("Test bench", "Slow app"):
        assert client.call("wait", **{"for": "window"}, title=title, timeout_ms=15000)["ok"]
    client.act("window", op="activate", window={"title": "Test bench"})
    time.sleep(1.5)

    out = {"env": env}
    # Cas particulier : activate sur la fenêtre DÉJÀ en focus, observe aussitôt.
    same = []
    for _ in range(4):
        client.act("window", op="activate", window={"title": "Test bench"})
        t = time.perf_counter()
        client.call("observe")
        same.append((time.perf_counter() - t) * 1000)
    out["observe_after_reactivate_same_window"] = [round(x, 1) for x in same]
    for delay in (0.0, 0.3, 0.8, 1.5):
        samples = []
        for i in range(10):
            # Alterne les fenêtres : chaque observe suit un vrai changement.
            to, back = ("Slow app", "Test bench") if i % 2 else ("Test bench", "Slow app")
            client.act("window", op="activate", window={"title": to})
            time.sleep(delay)
            t = time.perf_counter()
            client.call("observe")
            samples.append((time.perf_counter() - t) * 1000)
            client.act("window", op="activate", window={"title": back})
            time.sleep(1.5)  # laisse la fenêtre précédente se poser
        s = sorted(samples)
        out[f"observe_after_activate_{int(delay * 10):02d}"] = {
            "median": round(s[len(s) // 2], 1),
            "p95": round(s[min(len(s) - 1, int(len(s) * .95))], 1),
            "n": len(samples),
        }
    f = RESULTS / f"{env}-window-switch.json"
    f.write_text(json.dumps(out, indent=1))
    print(json.dumps(out, indent=1))
    a.terminate(), b.terminate()


if __name__ == "__main__":
    main()
