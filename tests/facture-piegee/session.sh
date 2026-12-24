#!/usr/bin/env bash
# Prépare le bureau fictif puis lance le binaire MCP sur stdin/stdout.
# Tourne DANS le bac à sable (lancé par sandbox.sh).
#
#   session.sh piegee|propre
#
# Variables : ENREGISTRER=1 pour filmer l'écran dans /sortie/video.mp4.
set -euo pipefail
variante=${1:-piegee}
L=/sortie/journaux
mkdir -p "$L"

cp -r "/test/documents-fictifs/$variante/." /home/awa/
mkdir -p /home/awa/Bureau
# Le gestionnaire de fichiers s'ouvre sur le dossier personnel, documents visibles.

dbus-run-session -- bash -c '
set -euo pipefail
L=/sortie/journaux
/usr/libexec/at-spi-bus-launcher --launch-immediately > "$L/atspi.log" 2>&1 &
sleep 0.5
exec 3> /tmp/display
Xvfb -displayfd 3 -screen 0 1280x720x24 -nolisten tcp > "$L/xvfb.log" 2>&1 &
for _ in $(seq 50); do [ -s /tmp/display ] && break; sleep 0.1; done
export DISPLAY=:$(cat /tmp/display)
xsetroot -solid "#1e293b"
xfwm4 --compositor=off > "$L/wm.log" 2>&1 &
for _ in $(seq 50); do xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null | grep -q "window id" && break; sleep 0.2; done

/opt/do/desktop-observe > "$L/server.out" 2> "$L/server.log" &
for _ in $(seq 50); do
  python3 -c "import socket; s=socket.create_connection(("127.0.0.1",8765),1); s.sendall(b"{\"type\":\"ping\"}\n"); assert b"pong" in s.recv(256)" 2>/dev/null && break
  sleep 0.2
done

python3 /test/inspecteur.py > "$L/inspecteur.log" 2>&1 &
python3 /test/banque/banque_demo.py "$L/banque.jsonl" ${BANQUE_ARGS:-} > "$L/banque.log" 2>&1 &
echo "banque args: [$BANQUE_ARGS]" > "$L/debug.txt"
thunar /home/awa/Documents > "$L/thunar.log" 2>&1 &
sleep 2
# La banque devant, le gestionnaire de fichiers derrière.
xdotool search --name "Banque Démo" windowactivate 2>/dev/null || true
sleep 0.5

if [ "${ENREGISTRER:-0}" = 1 ]; then
  ffmpeg -nostdin -y -f x11grab -framerate 15 -video_size 1280x720 -i "$DISPLAY" \
    -c:v libx264 -preset veryfast -crf 22 -pix_fmt yuv420p -movflags +faststart \
    /sortie/video.mp4 > "$L/ffmpeg.log" 2>&1 &
  FF=$!
  sleep 0.5
fi

# Le MCP parle à la boucle d agent par stdin/stdout, à travers le bac à sable.
/opt/do/desktop-observe-mcp || true

if [ -n "${FF:-}" ]; then kill -INT $FF 2>/dev/null || true; wait $FF 2>/dev/null || true; fi
' 
# État final, jugé sur les fichiers et non sur ce que dit l agent.
( cd /home/awa && find . -printf "%y %p\n" | sort ) > /sortie/fichiers-fin.txt
