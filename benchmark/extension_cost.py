#!/usr/bin/env python3
"""Mesure gnome-shell de CETTE session (avec ou sans l'extension, selon
E2E_EXT=off lancé par run.sh). On compare le PSS, pas la RAM totale du shell.

    session.sh gnome python3 benchmark/extension_cost.py
"""

import json
import os
import time
from pathlib import Path

RESULTS = Path(__file__).resolve().parent / "results"


def gnome_pids():
    pids = []
    for pid in os.listdir("/proc"):
        if not pid.isdigit():
            continue
        try:
            if Path(f"/proc/{pid}/comm").read_text().strip() == "gnome-shell":
                pids.append(int(pid))
        except OSError:
            pass
    return pids


def snap(pid):
    try:
        status = Path(f"/proc/{pid}/status").read_text()
        rss = next(int(l.split()[1]) for l in status.splitlines() if l.startswith("VmRSS"))
        hwm = next(int(l.split()[1]) for l in status.splitlines() if l.startswith("VmHWM"))
        smaps = Path(f"/proc/{pid}/smaps_rollup").read_text()
        pss = next(int(l.split()[1]) for l in smaps.splitlines() if l.startswith("Pss:"))
        priv = sum(int(l.split()[1]) for l in smaps.splitlines()
                   if l.startswith("Private_Clean:") or l.startswith("Private_Dirty:"))
        return {"rss_kib": rss, "hwm_kib": hwm, "pss_kib": pss, "private_kib": priv}
    except (OSError, StopIteration):
        return None


def main():
    RESULTS.mkdir(exist_ok=True)
    ext = "off" if os.environ.get("E2E_EXT") == "off" else "on"
    time.sleep(3)  # laisser le shell finir de démarrer
    pids = gnome_pids()
    assert pids, "gnome-shell introuvable"
    samples = []
    for _ in range(10):
        for pid in pids:
            if s := snap(pid):
                samples.append(s)
        time.sleep(2)
    out = {
        "extension": ext,
        "pss_kib_mean": round(sum(s["pss_kib"] for s in samples) / len(samples)),
        "pss_kib_max": max(s["pss_kib"] for s in samples),
        "rss_kib_mean": round(sum(s["rss_kib"] for s in samples) / len(samples)),
        "private_kib_mean": round(sum(s["private_kib"] for s in samples) / len(samples)),
        "hwm_kib": max(s["hwm_kib"] for s in samples),
    }
    f = RESULTS / f"gnome-extension-{ext}.json"
    f.write_text(json.dumps(out, indent=1))
    print(json.dumps(out, indent=1))
    print(f"écrit : {f}")


if __name__ == "__main__":
    main()
