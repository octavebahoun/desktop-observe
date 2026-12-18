#!/usr/bin/env bash
# Campagne de benchmark desktop-observe — commande unique.
#
#   benchmark/run.sh fast          reproduction de docs/benchmark.md (~10 min)
#   benchmark/run.sh full          campagne complète (~5 h, dont 2 × 30 min de soak)
#   benchmark/run.sh full --no-soak
#   benchmark/run.sh report        régénérer graphes + rapport depuis results/
#
# Chaque étape est journalisée dans benchmark/results/run.log ; une étape qui
# échoue n'arrête pas la campagne (elle est signalée au rapport).
set -uo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(dirname "$here")
mode=${1:-fast}
log="$here/results/run.log"
mkdir -p "$here/results"
"$here/setup.sh" > /dev/null
cache=${DOB_CACHE:-$HOME/.cache/desktop-observe-bench}
export E2E_WM="$cache/openbox-wrapper"

step() { # NOM COMMANDE...
  local name=$1; shift
  echo "=== $(date +%H:%M:%S) $name" | tee -a "$log"
  if "$@" >> "$log" 2>&1; then
    echo "--- OK   $name" | tee -a "$log"
  else
    echo "--- FAIL $name (rc=$?)" | tee -a "$log"
  fi
}

in_env() { # gnome|x11 SCRIPT [ARGS...]
  local env=$1; shift
  (cd "$root" && tests/e2e/session.sh "$env" python3 "$@")
}

"$here/env.sh" "$here/results" > /dev/null

case $mode in
fast)
  step "gnome bench.py (référence)" in_env gnome tests/e2e/bench.py
  step "x11 bench.py (référence)"   in_env x11   tests/e2e/bench.py
  ;;
full)
  reps=${REPS:-5}
  runs=${RUNS:-200}
  for i in $(seq 1 "$reps"); do
    step "gnome latence répétition $i/$reps" in_env gnome benchmark/tools_latency.py --runs "$runs" --tag "rep$i"
  done
  for i in $(seq 1 "$reps"); do
    step "x11 latence répétition $i/$reps"   in_env x11   benchmark/tools_latency.py --runs "$runs" --tag "rep$i"
  done
  step "exactitude gnome" in_env gnome benchmark/accuracy.py
  step "exactitude x11"   in_env x11   benchmark/accuracy.py
  step "ressources gnome" in_env gnome benchmark/resources.py
  step "ressources x11"   in_env x11   benchmark/resources.py
  step "concurrence gnome" in_env gnome benchmark/concurrency.py
  step "concurrence x11"   in_env x11   benchmark/concurrency.py
  step "app lente gnome" in_env gnome benchmark/slow_timeout.py
  step "app lente x11"   in_env x11   benchmark/slow_timeout.py
  step "extension GNOME activée"  in_env gnome benchmark/extension_cost.py
  step "extension GNOME témoin"   env E2E_EXT=off in_env gnome benchmark/extension_cost.py
  if [ "${2:-}" != --no-soak ]; then
    step "stabilité 30 min gnome" in_env gnome benchmark/soak.py --minutes 30
    step "stabilité 30 min x11"   in_env x11   benchmark/soak.py --minutes 30
  fi
  step "rapport" python3 benchmark/report.py
  ;;
report)
  python3 "$here/report.py"
  ;;
*)
  echo "usage : run.sh fast | full [--no-soak] | report" >&2
  exit 2
  ;;
esac
echo "terminé — voir $here/results/report.md"
