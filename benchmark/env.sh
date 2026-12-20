#!/usr/bin/env bash
# Enregistre matériel, noyau, versions des outils et charge, en JSON.
# Usage : env.sh [répertoire de sortie]
set -euo pipefail

out=${1:-$(dirname "$0")/results}
mkdir -p "$out"
f="$out/env.json"

python3 - "$f" <<'EOF'
import json, os, platform, socket, subprocess, sys, time

def sh(*a):
    try:
        return subprocess.run(a, capture_output=True, text=True, timeout=20).stdout.strip()
    except Exception:
        return ""

cpu = [l for l in open("/proc/cpuinfo").read().splitlines() if l.startswith("model name")]
mem = sh("free", "-m")
env = {
    "when": time.strftime("%Y-%m-%d %H:%M:%S %z"),
    "host": socket.gethostname(),
    "uname": sh("uname", "-a"),
    "os_release": {k: v for k, v in
                   (l.split("=", 1) for l in open("/etc/os-release") if "=" in l)
                   if k in ("NAME", "VERSION", "VERSION_ID")},
    "cpu": cpu[0].split(":", 1)[1].strip() if cpu else "inconnu",
    "cores": os.cpu_count(),
    "loadavg": os.getloadavg(),
    "mem_mb": mem,
    "perf_event_paranoid": sh("cat", "/proc/sys/kernel/perf_event_paranoid"),
    "cgroup_v2": os.path.isdir("/sys/fs/cgroup") and
                 os.path.isfile("/sys/fs/cgroup/cgroup.controllers"),
    "cgroup_writable": os.access("/sys/fs/cgroup", os.W_OK),
    "rustc": sh("rustc", "--version"),
    "cargo": sh("cargo", "--version"),
    "gnome_shell": sh("gnome-shell", "--version"),
    "python": platform.python_version(),
    "commit": sh("git", "rev-parse", "HEAD"),
    "built_binary": sh("stat", "-c", "%s bytes, %y",
                       sh("git", "rev-parse", "--show-toplevel") + "/target/release/desktop-observe"),
    "tools": {t: sh("sh", "-c", f"command -v {t}") for t in
              ("Xvfb", "openbox", "xdotool", "perf", "import", "dbus-run-session",
               "gdbus", "xprop", "fusermount3")},
}
json.dump(env, open(sys.argv[1], "w"), indent=2, ensure_ascii=False)
print("env.json écrit")
EOF
