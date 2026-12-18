#!/usr/bin/env python3
"""App lente sur AT-SPI : coût du timeout, mise à l'écart, retour à la
normale, et effet sur les autres fenêtres.

    session.sh gnome python3 benchmark/slow_timeout.py
    session.sh x11   python3 benchmark/slow_timeout.py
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

WORK = Path(os.environ["E2E_WORK"])
RESULTS = HERE / "results"


def timeit(f):
    t = time.perf_counter()
    r = f()
    return (time.perf_counter() - t) * 1000, r


def main():
    RESULTS.mkdir(exist_ok=True)
    env = "x11" if os.environ["XDG_SESSION_TYPE"] == "x11" else "gnome"
    slow = subprocess.Popen([HERE / "slowapp.py", "Slow app", WORK / "slow.log"],
                            stderr=subprocess.DEVNULL)
    assert client.call("wait", **{"for": "window"}, title="Slow app", timeout_ms=15000)["ok"]
    other = subprocess.Popen([ROOT / "tests" / "e2e" / "app.py", "Test bench", WORK / "bench.log"],
                             stderr=subprocess.DEVNULL)
    assert client.call("wait", **{"for": "window"}, title="Test bench", timeout_ms=15000)["ok"]
    client.act("window", op="activate", window={"title": "Test bench"})

    out = {"env": env}

    # Échauffement : les premiers observe après activation d'une fenêtre sont
    # lents (stabilisation du WM, cf. window_switch.py), on ne les mesure pas.
    client.act("window", op="activate", window={"title": "Slow app"})
    client.call("observe")
    time.sleep(0.8)
    client.act("window", op="activate", window={"title": "Test bench"})
    client.call("observe")
    time.sleep(0.8)

    # Référence : app saine, au premier plan, lecture chaude.
    client.act("window", op="activate", window={"title": "Slow app"})
    time.sleep(0.8)
    out["observe_slow_healthy"] = timeit(lambda: client.call("observe"))[0]
    client.act("window", op="activate", window={"title": "Test bench"})
    time.sleep(0.8)
    out["observe_other_healthy"] = timeit(lambda: client.call("observe"))[0]

    # Gèle : on clique (via le serveur) sur le bouton qui bloque la boucle,
    # puis on remet l'app gelée au premier plan : observe doit la lire.
    client.act("window", op="activate", window={"title": "Slow app"})
    t_click, _ = timeit(lambda: client.act("click", target={"name": "Freeze me", "window": "Slow app", "exact": True}))
    out["click_freeze_ms"] = round(t_click, 1)
    time.sleep(0.5)

    # Appels pendant le gel : le serveur doit limiter (1,5 s), pas bloquer 8 s.
    calls = []
    for i in range(6):
        t, _ = timeit(lambda: client.call("observe"))
        calls.append(round(t, 1))
        time.sleep(1.2)
    out["observe_during_freeze_ms"] = calls

    # Effet sur l'autre fenêtre pendant le gel.
    client.act("window", op="activate", window={"title": "Test bench"})
    out["observe_other_during_freeze_ms"] = round(timeit(lambda: client.call("observe"))[0], 1)

    # Après le gel : retour à la normale (la mise à l'écart dure 20 s).
    client.act("window", op="activate", window={"title": "Slow app"})
    time.sleep(9)  # le gel dure 8 s
    out["observe_slow_after_ms"] = round(timeit(lambda: client.call("observe"))[0], 1)
    time.sleep(12)  # fin de la mise à l'écart de 20 s
    out["observe_slow_recovered_ms"] = round(timeit(lambda: client.call("observe"))[0], 1)
    client.act("window", op="activate", window={"title": "Test bench"})
    out["observe_other_recovered_ms"] = round(timeit(lambda: client.call("observe"))[0], 1)

    slow.terminate(), other.terminate()
    f = RESULTS / f"{env}-slow.json"
    f.write_text(json.dumps(out, indent=1))
    print(json.dumps(out, indent=1))
    print(f"écrit : {f}")


if __name__ == "__main__":
    main()
