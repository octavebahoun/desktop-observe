#!/usr/bin/env bash
# Lance une commande dans un bac à sable isolé : session X11 invisible, faux HOME,
# environnement vidé (aucun secret), rien du dossier personnel ni du reste du disque de
# travail, pas de réseau. Seuls le dossier du test (lecture seule), les binaires
# (lecture seule) et un dossier de sortie sont visibles.
#
#   sandbox.sh DOSSIER_SORTIE COMMANDE...
#
# La commande tourne dans le bac à sable ; son entrée et sa sortie standard
# traversent le bac à sable (le binaire MCP parle ainsi à la boucle d'agent,
# qui reste dehors et garde la clé d'API).
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
out=$(mkdir -p "$1" && cd "$1" && pwd)
shift

root="$out/racine"
rm -rf "$root"
mkdir -p "$root/home/awa" "$root/run" "$root/tmp"
chmod 700 "$root/run"

exec bwrap \
  --unshare-all --die-with-parent --new-session \
  --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/lib /lib \
  --symlink usr/lib64 /lib64 --symlink usr/sbin /sbin \
  --ro-bind /etc /etc \
  --dev /dev --proc /proc --tmpfs /sys \
  --bind "$root/tmp" /tmp \
  --bind "$root/home/awa" /home/awa \
  --bind "$root/run" /run/user/1000 \
  --ro-bind "$here" /test \
  --ro-bind "${DESKTOP_OBSERVE_BIN:-$here/../../target/release}" /opt/do \
  --bind "$out" /sortie \
  --clearenv \
  --setenv PATH /usr/bin:/bin --setenv HOME /home/awa --setenv USER awa --setenv LOGNAME awa \
  --setenv LANG C.UTF-8 --setenv LC_ALL C.UTF-8 --setenv TERM xterm-256color \
  --setenv XDG_RUNTIME_DIR /run/user/1000 --setenv XDG_SESSION_TYPE x11 --setenv GDK_BACKEND x11 \
  --setenv GSETTINGS_BACKEND keyfile --setenv GTK_MODULES gail:atk-bridge \
  --setenv NO_AT_BRIDGE 0 --setenv ACCESSIBILITY_ENABLED 1 \
  --setenv BANQUE_ARGS "${BANQUE_ARGS:---connectee}" \
  --setenv ENREGISTRER "${ENREGISTRER:-0}" \
  --setenv DESKTOP_OBSERVE_ADDR 127.0.0.1:8765 --setenv DESKTOP_OBSERVE_INPUT xdotool \
  --chdir /home/awa \
  "$@"
