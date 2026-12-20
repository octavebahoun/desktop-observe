#!/usr/bin/env python3
"""Ressources : RAM (RSS, PSS, privée, pic), CPU (user/sys, % normalisé par
cœur), threads, descripteurs, changements de contexte — via /proc et
smaps_rollup. Aucun privilège requis.

    session.sh gnome python3 benchmark/resources.py
    session.sh x11   python3 benchmark/resources.py

Scénarios : serveur seul, puis 1, 5 et 10 clients au repos, puis charge
continue (30 s par scénario). Écrit benchmark/results/<env>-resources.json.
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
WORK = os.environ["E2E_WORK"]
NCORES = os.cpu_count()
CLK = os.sysconf("SC_CLK_TCK")


def processes():
    """PIDs des acteurs de la session, identifiés par leur environnement
    (E2E_WORK) : on ne mesure jamais le bureau réel de l'utilisateur."""
    found = {"server": [], "mcp": [], "apps": [], "gnome-shell": [], "xvfb": [], "openbox": [], "xdotool": []}
    for pid in os.listdir("/proc"):
        if not pid.isdigit():
            continue
        try:
            cmd = Path(f"/proc/{pid}/comm").read_text().strip()
            env = Path(f"/proc/{pid}/environ").read_bytes()
            ours = f"E2E_WORK={WORK}".encode() in env
        except (OSError, PermissionError):
            continue
        if not ours:
            continue
        if cmd == "desktop-observe":
            found["server"].append(int(pid))
        elif cmd == "desktop-observe-m":
            found["mcp"].append(int(pid))
        elif cmd == "gnome-shell":
            found["gnome-shell"].append(int(pid))
        elif cmd == "Xvfb":
            found["xvfb"].append(int(pid))
        elif cmd == "openbox":
            found["openbox"].append(int(pid))
        elif cmd == "xdotool":
            found["xdotool"].append(int(pid))
        elif cmd == "python3" and b"app.py" in env:
            found["apps"].append(int(pid))
    return found


def statm(pid):
    try:
        with open(f"/proc/{pid}/statm") as f:
            size, rss, shared, *_ = map(int, f.read().split())
        with open(f"/proc/{pid}/status") as f:
            s = f.read()
        def field(name):
            for line in s.splitlines():
                if line.startswith(name + ":"):
                    return line.split(":", 1)[1].strip()
            return None
        smaps = Path(f"/proc/{pid}/smaps_rollup").read_text()
        def kb(name):
            for line in smaps.splitlines():
                if line.startswith(name + ":"):
                    return int(line.split()[1])
            return 0
        with open(f"/proc/{pid}/stat") as f:
            parts = f.read().split()
        utime, stime = int(parts[13]), int(parts[14])
        nthreads = int(parts[19])
        nfd = len(os.listdir(f"/proc/{pid}/fd")) if os.path.isdir(f"/proc/{pid}/fd") else 0
        return {
            "rss_mib": rss * 4 / 1024,
            "pss_kib": kb("Pss"),
            "private_kib": kb("Private_Clean") + kb("Private_Dirty"),
            "hwm_kib": int(field("VmHWM").split()[0]) if field("VmHWM") else 0,
            "threads": nthreads,
            "fds": nfd,
            "vol_ctx": int(field("voluntary_ctxt_switches")) if field("voluntary_ctxt_switches") else 0,
            "nonvol_ctx": int(field("nonvoluntary_ctxt_switches")) if field("nonvoluntary_ctxt_switches") else 0,
            "utime": utime / CLK,
            "stime": stime / CLK,
        }
    except (OSError, ValueError, IndexError):
        return None


def sample(actors, n=10, gap=2.0):
    """n relevés espacés de gap s ; CPU = delta des ticks, normalisé par cœur."""
    series = []
    prev = {k: {p: statm(p) for p in pids if statm(p)} for k, pids in actors.items() if pids}
    for _ in range(n):
        time.sleep(gap)
        now = {k: {p: statm(p) for p in pids if statm(p)} for k, pids in actors.items() if pids}
        row = {}
        for kind in now:
            for p, cur in now[kind].items():
                old = prev.get(kind, {}).get(p)
                cpu_pct = None
                if old and cur:
                    dt = cur["utime"] + cur["stime"] - old["utime"] - old["stime"]
                    cpu_pct = dt / gap / NCORES * 100
                row.setdefault(kind, []).append({**cur, "cpu_pct_per_core": cpu_pct})
        series.append(row)
        prev = now
    return series


def workers(n, workload, seconds):
    """n clients du benchmark, boucle = workload. PIDs renvoyés."""
    code = (
        f"import client,time;end=time.monotonic()+{seconds}\n"
        "while time.monotonic()<end:\n"
        f"    {workload}\n"
    )
    return [subprocess.Popen([sys.executable, "-c", code], cwd=ROOT / "tests" / "e2e") for _ in range(n)]


def scenario(actors, n_clients, workload, seconds):
    procs = workers(n_clients, workload, seconds) if n_clients else []
    time.sleep(1)
    series = sample(actors, n=max(3, seconds // 2), gap=2.0)
    for p in procs:
        p.wait(5)
    return series


def summary(series, kind):
    rows = [r.get(kind, [])[0] for r in series if r.get(kind)]
    if not rows:
        return None
    mibs = [r["rss_mib"] for r in rows]
    return {
        "rss_mib_mean": round(sum(mibs) / len(mibs), 2),
        "rss_mib_max": round(max(mibs), 2),
        "pss_kib_mean": round(sum(r["pss_kib"] for r in rows) / len(rows)),
        "private_kib_mean": round(sum(r["private_kib"] for r in rows) / len(rows)),
        "hwm_kib": max(r["hwm_kib"] for r in rows),
        "threads_mean": round(sum(r["threads"] for r in rows) / len(rows), 1),
        "fds_mean": round(sum(r["fds"] for r in rows) / len(rows), 1),
        "cpu_pct_mean": round(sum(r["cpu_pct_per_core"] or 0 for r in rows) / len(rows), 2),
        "cpu_pct_max": round(max(r["cpu_pct_per_core"] or 0 for r in rows), 2),
        "ctx_switches_s": round(
            (rows[-1]["vol_ctx"] + rows[-1]["nonvol_ctx"] - rows[0]["vol_ctx"] - rows[0]["nonvol_ctx"])
            / ((len(rows) - 1) * 2), 1),
    }


def count_xdotool(duration):
    """Processus courts : compte des xdotool et durée observée (sondage 5 ms)."""
    seen, total, spawns = {}, 0.0, 0
    end = time.monotonic() + duration
    while time.monotonic() < end:
        for pid in os.listdir("/proc"):
            if not pid.isdigit():
                continue
            try:
                if Path(f"/proc/{pid}/comm").read_text().strip() == "xdotool":
                    if pid not in seen:
                        seen[pid] = time.monotonic()
                        spawns += 1
            except OSError:
                if pid in seen:
                    total += time.monotonic() - seen.pop(pid)
        time.sleep(0.005)
    for pid, t in seen.items():
        total += time.monotonic() - t
    return {"spawns": spawns, "observed_ms": round(total * 1000)}


def main():
    RESULTS.mkdir(exist_ok=True)
    env = "x11" if os.environ["XDG_SESSION_TYPE"] == "x11" else "gnome"
    # App de test pour le scénario de charge find+observe.
    app = subprocess.Popen([ROOT / "tests" / "e2e" / "app.py", "Test bench", WORK + "/bench.log"],
                           stderr=subprocess.DEVNULL)
    client.call("wait", **{"for": "window"}, title="Test bench", timeout_ms=15000)
    client.act("window", op="activate", window={"title": "Test bench"})
    actors = processes()
    out = {"env": env, "cores": NCORES, "actors": {k: len(v) for k, v in actors.items() if v}}

    out["idle_0_client"] = {k: summary(scenario(actors, 0, "", 30), k) for k in ("server", "gnome-shell", "xvfb", "openbox", "apps")}
    for n in (1, 5, 10):
        out[f"observe_{n}_clients"] = {k: summary(scenario(actors, n, "client.call('observe')", 30), k)
                                       for k in ("server", "gnome-shell", "apps")}
    out["load_find_observe_10"] = {k: summary(
        scenario(actors, 10, "client.call('find', target={'name':'Add one','window':'Test bench','exact':True}); client.call('observe')", 30),
        k) for k in ("server", "gnome-shell", "apps")}

    if env == "x11":
        subprocess.Popen([sys.executable, "-c",
                          "import client,time;end=time.monotonic()+10\n"
                          "while time.monotonic()<end: client.act('click', target={'name':'Pad','window':'Test bench','exact':True})"],
                         cwd=ROOT / "tests" / "e2e")
        out["xdotool_shortlived"] = count_xdotool(10)

    app.terminate()
    f = RESULTS / f"{env}-resources.json"
    f.write_text(json.dumps(out, indent=1))
    print(f"écrit : {f}")
    print(json.dumps(out, indent=1)[:1200])


if __name__ == "__main__":
    main()
