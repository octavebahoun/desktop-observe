#!/usr/bin/env bash
# Prépare les outils manquants, sans sudo : openbox local (X11) et un venv
# avec tiktoken (comptage de tokens local). Idempotent, ne touche qu'à
# $CACHE (défaut ~/.cache/desktop-observe-bench).
set -euo pipefail

CACHE=${DOB_CACHE:-$HOME/.cache/desktop-observe-bench}
mkdir -p "$CACHE"

venv_python="$CACHE/venv/bin/python"
if [ ! -x "$venv_python" ]; then
  python3 -m venv "$CACHE/venv"
  "$CACHE/venv/bin/pip" install --quiet tiktoken
fi

need_wm=0
command -v openbox > /dev/null || need_wm=1
wrapper="$CACHE/openbox-wrapper"

if [ "$need_wm" = 1 ] && [ ! -x "$wrapper" ]; then
  dir="$CACHE/openbox"
  mkdir -p "$dir" && cd "$dir"
  for p in openbox libobrender32 libobt2 libstartup-notification0 libimlib2t64; do
    if ! apt-get download "$p" > /dev/null 2>&1; then
      echo "setup: impossible de télécharger $p (réseau ?)" >&2
      exit 2
    fi
    for deb in "$p"*.deb; do dpkg-deb -x "$deb" .; done
  done

  mkdir -p "$CACHE/ob-themes/themes/Minimal/openbox-3" "$CACHE/ob-cfg/openbox"
  cat > "$CACHE/ob-themes/themes/Minimal/openbox-3/themerc" <<'EOF'
[window]
border.width: 1
border.color: #000000
padding.width: 1
titlebar.height: 20
[window.active]
border.color: #ff0000
[window.inactive]
border.color: #888888
EOF
  cat > "$CACHE/ob-cfg/openbox/rc.xml" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<openbox_config xmlns="http://openbox.org/3.4/rc">
  <theme><name>Minimal</name></theme>
</openbox_config>
EOF
  cat > "$wrapper" <<EOF
#!/bin/sh
export LD_LIBRARY_PATH=$dir/usr/lib/x86_64-linux-gnu
export XDG_CONFIG_HOME=$CACHE/ob-cfg
export XDG_DATA_DIRS=\${XDG_DATA_DIRS:-/usr/share}:$dir/usr/share:$CACHE/ob-themes
exec $dir/usr/bin/openbox "\$@"
EOF
  chmod +x "$wrapper"
fi

echo "openbox-wrapper: $wrapper"
echo "venv python:      $venv_python"
"$venv_python" -c 'import tiktoken; tiktoken.get_encoding("o200k_base"); print("tiktoken: ok")'
