#!/usr/bin/env python3
"""Campagne de 30 minutes : observations, changements de focus, actions,
ouvertures et fermetures d'applications. Échantillonne RAM, descripteurs et
threads du serveur. Juge la mémoire sur la pente de la PSS (voir trend.py).

    session.sh gnome python3 benchmark/soak.py [--minutes 30]
"""

import argparse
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
from trend import memory_trend  # noqa: E402

WORK = Path(os.environ["E2E_WORK"])
RESULTS = HERE / "results"


def server_pid():
    for pid in os.listdir("/proc"):
        if not pid.isdigit():
            continue
        try:
            if Path(f"/proc/{pid}/comm").read_text().strip() != "desktop-observe":
                continue
            if f"E2E_WORK={WORK}".encode() in Path(f"/proc/{pid}/environ").read_bytes():
                return int(pid)
        except OSError:
            pass
    raise RuntimeError("serveur introuvable")


def build():
    """Commit du code testé ; dirty si src/ ou Cargo diffèrent de ce commit."""
    git = ["git", "-C", str(ROOT)]
    try:
        commit = subprocess.check_output(git + ["rev-parse", "HEAD"], text=True).strip()
        dirty = bool(subprocess.check_output(
            git + ["status", "--porcelain", "--", "src", "Cargo.toml", "Cargo.lock"], text=True).strip())
        return {"commit": commit, "dirty": dirty}
    except (OSError, subprocess.CalledProcessError):
        return None


def snapshot(pid):
    try:
        status = Path(f"/proc/{pid}/status").read_text()
        rss = next(int(l.split()[1]) for l in status.splitlines() if l.startswith("VmRSS"))
        smaps = Path(f"/proc/{pid}/smaps_rollup").read_text()
        pss = next(int(l.split()[1]) for l in smaps.splitlines() if l.startswith("Pss:"))
        fds = len(os.listdir(f"/proc/{pid}/fd"))
        threads = len(os.listdir(f"/proc/{pid}/task"))
        return {"t": round(time.monotonic(), 1), "rss_kib": rss, "pss_kib": pss, "fds": fds, "threads": threads}
    except OSError:
        return None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--minutes", type=int, default=30)
    a = ap.parse_args()
    RESULTS.mkdir(exist_ok=True)
    env = "x11" if os.environ["XDG_SESSION_TYPE"] == "x11" else "gnome"
    pid = server_pid()
    out = {"env": env, "build": build(), "samples": [], "events": [], "errors": []}
    # Fenêtre de travail présente pendant toute la campagne.
    bench = subprocess.Popen([ROOT / "tests" / "e2e" / "app.py", "Test bench", WORK / "bench.log"],
                             stderr=subprocess.DEVNULL)
    assert client.call("wait", **{"for": "window"}, title="Test bench", timeout_ms=15000)["ok"]
    client.act("window", op="activate", window={"title": "Test bench"})
    start = time.monotonic()
    end = start + a.minutes * 60
    app_gen = 0
    n_obs = n_act = n_open = 0

    while time.monotonic() < end:
        cycle = time.monotonic()
        try:
            client.call("observe"); n_obs += 1
            client.act("key", key="shift"); n_act += 1
            # Changement de fenêtre : on ouvre une app toutes les ~30 s,
            # sinon on réactive la fenêtre de test existante.
            if (cycle - start) % 30 < 3:
                app = subprocess.Popen([ROOT / "tests" / "e2e" / "app.py", f"Soak {app_gen}", WORK / f"soak{app_gen}.log"],
                                       stderr=subprocess.DEVNULL)
                if client.call("wait", **{"for": "window"}, title=f"Soak {app_gen}", timeout_ms=15000)["ok"]:
                    client.act("window", op="activate", window={"title": f"Soak {app_gen}"})
                    n_open += 1
                time.sleep(0.6)
                app.terminate()
                app_gen += 1
            else:
                client.act("window", op="activate", window={"title": "Test bench"})
                client.call("observe")
                client.act("click", target={"name": "Add one", "window": "Test bench", "exact": True})
                n_act += 1
            out["events"].append({"t": round(cycle, 1), "obs": n_obs, "act": n_act})
        except Exception as e:
            out["errors"].append({"t": round(cycle, 1), "error": str(e)[:120]})
        time.sleep(1.5)
        out["samples"].append(snapshot(pid))

    out["final"] = snapshot(pid)
    out["totals"] = {"observe": n_obs, "act": n_act, "apps_opened": n_open, "errors": len(out["errors"])}
    rss = [s["rss_kib"] for s in out["samples"] if s]
    fds = [s["fds"] for s in out["samples"] if s]
    out["memory"] = {
        "rss_start_kib": rss[0], "rss_max_kib": max(rss), "rss_end_kib": rss[-1],
        "fds_start": fds[0], "fds_max": max(fds), "fds_end": fds[-1],
        "threads_end": out["final"]["threads"] if out["final"] else None,
        "trend": memory_trend(out["samples"]),
    }
    f = RESULTS / f"{env}-soak.json"
    f.write_text(json.dumps(out, indent=1))
    print(f"écrit : {f}")
    print(json.dumps({k: v for k, v in out.items() if k != "samples"}, indent=1))


if __name__ == "__main__":
    main()
