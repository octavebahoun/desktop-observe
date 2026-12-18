#!/usr/bin/env python3
"""Concurrence : latence vue par N clients simultanés (repos et charge),
lectures concurrentes, attentes longues, mutations pendant des lectures.

    session.sh gnome python3 benchmark/concurrency.py
    session.sh x11   python3 benchmark/concurrency.py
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

WORKER = r"""
import client, json, os, statistics, sys, time
n, kind, seconds = int(sys.argv[1]), sys.argv[2], float(sys.argv[3])
times = []
end = time.monotonic() + seconds
while time.monotonic() < end:
    t = time.perf_counter()
    if kind == "observe":
        client.call("observe")
    elif kind == "wait":
        client.call("wait", **{"for": "element", "target": {"name": "Add one", "window": "Test bench", "exact": True}, "timeout_ms": 5000})
    times.append((time.perf_counter() - t) * 1000)
print(json.dumps({"n": n, "kind": kind, "count": len(times),
                  "median": round(statistics.median(times), 2),
                  "p95": round(sorted(times)[int(len(times) * .95)], 2),
                  "samples": times}))
"""


def scale(kind, clients, seconds):
    procs = [subprocess.Popen([sys.executable, "-c", WORKER, str(clients), kind, str(seconds)],
                              cwd=ROOT / "tests" / "e2e", stdout=subprocess.PIPE)
             for _ in range(clients)]
    results = [json.loads(p.stdout.read()) for p in procs]
    return results


def main():
    RESULTS.mkdir(exist_ok=True)
    env = "x11" if os.environ["XDG_SESSION_TYPE"] == "x11" else "gnome"
    out = {"env": env}

    # Référence : 1 client seul.
    out["base_1"] = scale("observe", 1, 15)
    for n in (1, 5, 10):
        out[f"observe_{n}_concurrents"] = scale("observe", n, 20)
    # Attentes longues + lecteurs en parallèle.
    out["long_wait_and_readers"] = scale("wait", 1, 20) + scale("observe", 5, 20)
    # Mutations pendant les lectures : sérialisées par le protocole (une
    # connexion par appel) ; on compte les conflits/erreurs.
    procs = [subprocess.Popen([sys.executable, "-c", r"""
import json, time
import client
errs = 0
end = time.monotonic() + 20
while time.monotonic() < end:
    try:
        client.act("key", key="shift")
    except Exception:
        errs += 1
    client.call("observe")
print(json.dumps({"key_errors": errs}))
"""], cwd=ROOT / "tests" / "e2e", stdout=subprocess.PIPE) for _ in range(5)]
    out["mutations_avec_lecteurs"] = [json.loads(p.stdout.read()) for p in procs]

    f = RESULTS / f"{env}-concurrency.json"
    f.write_text(json.dumps(out, indent=1))
    print(f"écrit : {f}")
    for k in ("base_1", "observe_1_concurrents", "observe_5_concurrents", "observe_10_concurrents"):
        print(k, [(r["median"], r["p95"]) for r in out[k]])


if __name__ == "__main__":
    main()
