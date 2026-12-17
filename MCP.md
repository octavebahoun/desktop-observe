# Serveur MCP (`src/bin/desktop-observe-mcp/`)

Donne le bureau à un agent IA (Claude, Jarvis…) sous forme de quatre outils.
C'est un traducteur : MCP sur stdin/stdout ↔ serveur desktop-observe en TCP.

    cargo build --release
    ./target/release/desktop-observe &        # le serveur doit tourner
    claude mcp add desktop-observe -- "$PWD/target/release/desktop-observe-mcp"

| outil | rôle |
|---|---|
| `observe` | fenêtres ouvertes + éléments de la fenêtre en focus |
| `find` | chercher un élément, même hors champ |
| `wait` | attendre une fenêtre, un élément, un texte |
| `act` | agir : focus d'une fenêtre, clic, frappe, menu, ouverture d'app… |

Travailler dans une app qui n'a pas le focus :
`observe` → `act {"action":"window","op":"activate","window":{"id":…}}` → `observe` → `act` → `observe`.

- Champs des outils = champs de `PROTOCOLE.md`, sans `type`.
- `DESKTOP_OBSERVE_ADDR` : adresse du serveur (défaut `127.0.0.1:8765`).
- Une connexion TCP par appel : un agent inactif ne bloque pas les autres clients.
- Garder la confirmation de l'agent sur `act` : il peut tout faire, y compris
  taper dans un terminal.
- `window` : toutes les opérations sous X11, seulement `activate` sous GNOME Wayland.
