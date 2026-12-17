# Architecture

    agent IA ── MCP (stdio) ── desktop-observe-mcp ─┐
    script, Jarvis, agent ──────────────────────────┴─ TCP 127.0.0.1:8765 ── desktop-observe
                                                                               ├─ AT-SPI (D-Bus) : lire, activer
                                                                               ├─ X11 : xdotool, XTEST, EWMH
                                                                               └─ extension GNOME (D-Bus) : Wayland

## Choix durables

- **Texte, pas d'images** : l'arbre d'accessibilité (AT-SPI) donne noms, rôles et positions.
- **Fenêtre en focus seulement** : lire toutes les apps serait trop lent. L'agent change
  de fenêtre, puis relit.
- **Arbre élagué** : rôles interactifs et textes nommés, 3000 nœuds visités et 250 éléments au plus.
- **Mémoire de 2 s** : un arbre relu aussitôt ne coûte rien ; elle est vidée après chaque action.
- **Extension GNOME** : sous Wayland, seul GNOME Shell connaît la place des fenêtres et peut
  bouger la souris. Changer son JavaScript oblige à se reconnecter, donc elle reste petite.
- **Chrome exclu** : un agent a déjà de meilleurs outils pour les pages web.
- **Apps gelées** : délai de 1,5 s par appel, puis mise à l'écart pendant 20 s.

## Où chercher dans `src/`

| fichier | rôle |
|---|---|
| `main.rs` | serveur TCP, une ligne JSON par requête |
| `observe_x11.rs`, `observe_wayland.rs` | `observe` |
| `tree.rs`, `filter.rs` | lecture et élagage de l'arbre |
| `query.rs` | `find` et `wait` |
| `target.rs`, `text_match.rs`, `registry.rs` | trouver l'élément visé ; les `ref` |
| `act.rs` | toutes les actions |
| `element_act.rs`, `menu.rs`, `launch.rs` | agir par AT-SPI, menus, ouverture d'apps |
| `window_act.rs`, `window_wayland.rs`, `x11_windows.rs` | fenêtres |
| `input.rs`, `input_gnome.rs`, `x11_type.rs` | souris et clavier |
| `focus_gnome.rs` | client de l'extension GNOME |
| `marker.rs`, `marker/` | petit curseur qui montre où l'agent agit |
| `bin/desktop-observe-mcp/` | serveur MCP ([MCP.md](./MCP.md)) |
| `bin/agent/` | objectifs en JSON, sans IA ([AGENT.md](./AGENT.md)) |
