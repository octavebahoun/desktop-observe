#!/usr/bin/env bash
# Run a command in an invisible desktop, with desktop-observe already started.
#
#   session.sh gnome COMMAND...   GNOME Shell on Wayland, with the extension of this checkout
#   session.sh x11 COMMAND...     Xvfb and openbox
#
# Your own desktop is never touched: the session has its own home, runtime
# directory, D-Bus buses, screen and port. Logs stay in $E2E_LOGS if you set it.
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(dirname "$(dirname "$here")")

if [ "${1:-}" != --inside ]; then
  bin=${CARGO_TARGET_DIR:-$root/target}/release
  [ -x "$bin/desktop-observe" ] || { echo "build first: cargo build --release" >&2; exit 2; }
  logs=${E2E_LOGS:-}
  work=$(mktemp -d "${TMPDIR:-/tmp}/do-e2e.XXXXXX")
  clean() {
    # Services of the session outlive it, and write or mount folders there.
    for _ in $(seq 20); do
      left=$(grep -lsz "^E2E_WORK=$work$" /proc/[0-9]*/environ | cut -d/ -f3) || break
      kill $left 2> /dev/null || true
      sleep 0.2
    done
    for m in doc gvfs; do fusermount3 -uq "$work/run/$m" || true; done
    rm -rf "$work"
  }
  trap clean EXIT
  mkdir -p "$work/home" "${logs:=$work}"
  mkdir -m 700 "$work/run"
  # The runtime directory must be set before dbus-run-session: the services
  # it starts inherit it, and would break the accessibility of your session.
  env -i PATH="$PATH" TERM="${TERM:-dumb}" USER="$(id -un)" LANG=C.UTF-8 \
    HOME="$work/home" XDG_RUNTIME_DIR="$work/run" E2E_WORK="$work" E2E_BIN="$bin" \
    E2E_LOGS="$logs" E2E_SIZE="${E2E_SIZE:-1280x720}" E2E_WM="${E2E_WM:-openbox}" \
    E2E_EXT="${E2E_EXT:-on}" E2E_WRAP="${E2E_WRAP:-}" \
    DESKTOP_OBSERVE_ADDR="127.0.0.1:${E2E_PORT:-18765}" GSETTINGS_BACKEND=keyfile \
    dbus-run-session -- bash "${BASH_SOURCE[0]}" --inside "$@" 3>&1 4>&2 > "$logs/services.log" 2>&1
  exit
fi

kind=$2
shift 2
exec >&3 2>&4 # the services of the session keep writing to services.log
trap 'kill $(jobs -p) 2> /dev/null || true' EXIT

wait_for() { # SECONDS COMMAND...
  local end=$((SECONDS + $1))
  shift
  until "$@" > /dev/null 2>&1; do
    [ $SECONDS -lt $end ] || { echo "timeout: $*" >&2; tail -n 20 "$E2E_LOGS"/*.log >&2; exit 1; }
    sleep 0.2
  done
}

case $kind in
gnome)
  # An empty system bus: no login manager, network or power service to reach.
  export DBUS_SYSTEM_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/system_bus"
  dbus-daemon --session --nofork --address="$DBUS_SYSTEM_BUS_ADDRESS" 2> /dev/null &
  [ -d /tmp/.X11-unix ] || mkdir -m 1777 /tmp/.X11-unix
  mkdir -p "$HOME/.local/share/gnome-shell"
  cp -r "$root/extensions" "$HOME/.local/share/gnome-shell/"
  # E2E_EXT=off : session témoin sans extension, pour comparer son coût dans GNOME Shell.
  if [ "${E2E_EXT:-on}" = off ]; then
    gsettings set org.gnome.shell enabled-extensions "[]"
  else
    gsettings set org.gnome.shell enabled-extensions "['desktop-observe-focus@local']"
  fi
  gsettings set org.gnome.shell welcome-dialog-last-shown-version 999
  export XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=GNOME WAYLAND_DISPLAY=e2e
  gnome-shell --headless --wayland-display=e2e --virtual-monitor "$E2E_SIZE" > "$E2E_LOGS/shell.log" 2>&1 &
  if [ "${E2E_EXT:-on}" = off ]; then
    # Session témoin sans extension : on attend le shell lui-même.
    wait_for 40 gdbus call --session --dest org.gnome.Shell \
      --object-path /org/gnome/Shell --method org.freedesktop.DBus.Properties.Get \
      org.gnome.Shell ShellVersion > /dev/null
  else
    wait_for 40 gdbus call --session --dest org.desktop_observe.Focus \
      --object-path /org/desktop_observe/Focus --method org.desktop_observe.Focus.GetWindows
  fi
  DISPLAY=$(grep -aom1 'X11 display :[0-9]*' "$E2E_LOGS/shell.log" | grep -o ':.*')
  XAUTHORITY=$(echo "$XDG_RUNTIME_DIR"/.mutter-Xwaylandauth.*)
  # Never ydotool: it would move the mouse of your real desktop.
  export DISPLAY XAUTHORITY DESKTOP_OBSERVE_INPUT=gnome
  ;;
x11)
  export XDG_SESSION_TYPE=x11 GDK_BACKEND=x11 DESKTOP_OBSERVE_INPUT=xdotool
  exec 3> "$E2E_WORK/display"
  Xvfb -displayfd 3 -screen 0 "${E2E_SIZE}x24" -nolisten tcp 2> "$E2E_LOGS/xvfb.log" &
  wait_for 10 test -s "$E2E_WORK/display"
  DISPLAY=:$(cat "$E2E_WORK/display")
  export DISPLAY
  "$E2E_WM" > "$E2E_LOGS/wm.log" 2>&1 &
  wait_for 10 sh -c 'xprop -root _NET_SUPPORTING_WM_CHECK | grep -q "window id"'
  ;;
*)
  echo "usage: session.sh gnome|x11 COMMAND..." >&2
  exit 2
  ;;
esac

# E2E_WRAP: optional command prefix for the server (e.g. "heaptrack -o FILE").
$E2E_WRAP "$E2E_BIN/desktop-observe" 2> "$E2E_LOGS/server.log" &
wait_for 10 python3 "$here/client.py" ping
"$@"
