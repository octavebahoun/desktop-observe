# desktop-observe

Un agent IA utilise le bureau Linux **en texte** : pas de captures d'écran, pas de
modèle d'image. Comme Playwright, mais pour tout le bureau.

**Il n'y a pas d'IA dedans** : c'est toi qui branches ton agent, avec le [serveur MCP](./MCP.md) fourni.

*English version: [README.md](./README.md).*

<p align="center">
  <img src="docs/demo.gif" width="900" alt="Un agent écrit une liste de courses, l'enregistre, la range dans un nouveau dossier, la renomme, change un réglage, utilise le terminal et la calculatrice.">
</p>

<p align="center"><em>Vraie session sous X11, sans coupe et à la vraie vitesse. À gauche le bureau, à droite les requêtes et réponses.</em></p>

L'agent lit les fenêtres, boutons, champs et menus en JSON, agit sur l'un d'eux par
son nom, puis relit pour vérifier l'effet. Le serveur est en Rust ; un serveur MCP
est fourni.

## Démarrer

Il faut Rust 1.89 ou plus, et une session X11 ou GNOME 50 (Wayland).

```sh
git clone https://github.com/octavebahoun/desktop-observe
cd desktop-observe
cargo build --release
```

- **X11** : installer `xdotool`.
- **GNOME sous Wayland** : installer l'extension, se reconnecter, puis l'activer.

  ```sh
  mkdir -p ~/.local/share/gnome-shell/extensions
  cp -r extensions/desktop-observe-focus@local ~/.local/share/gnome-shell/extensions/
  gnome-extensions enable desktop-observe-focus@local   # après la reconnexion
  ```

Lancer le serveur, puis le donner à l'agent :

```sh
./target/release/desktop-observe &
claude mcp add desktop-observe -- "$PWD/target/release/desktop-observe-mcp"
```

## Actions

| | actions |
|---|---|
| Souris | `move` `click` `double_click` `triple_click` `right_click` `middle_click` `long_press` `drag` `scroll` |
| Clavier | `type` `key` `key_down` `key_up` |
| Élément, sans la souris | `activate` `focus` `set_text` `insert_text` `select_text` `caret` `select` `set_value` `scroll_to` |
| Menus et apps | `menu` `open_app` |
| Fenêtres | `window` : activer, fermer, réduire, agrandir, plein écran, déplacer, redimensionner, espace de travail… |

Tous les champs, avec des exemples : [PROTOCOLE.md](./PROTOCOLE.md).

## Où ça marche

| | X11 | GNOME 50, Wayland | autres bureaux Wayland |
|---|---|---|---|
| lire fenêtres et éléments | oui | oui | non testé |
| souris et clavier | oui, `xdotool` | oui, l'extension | `ydotool`, non testé |
| mettre une fenêtre devant | oui | oui | non |
| autres opérations de fenêtre | oui | non | non |

Limites à connaître :

- Une app est lisible si son arbre d'accessibilité l'est. GTK : bien. Electron : plus
  lent. Menus des apps GTK 4 : entrées sans nom.
- Sous Wayland, `observe` ne donne ni `ref` ni texte : viser par le nom, ou passer par `find`.
- L'intérieur de Chrome est exclu exprès : prendre un outil de navigateur.

## Vitesse

Médiane de 50 mesures sur un i5-6200U, sous GNOME :

| | calculatrice GTK 4 | grande fenêtre GTK 3 |
|---|---|---|
| `observe` | **15 ms** | **106 ms** |
| même fenêtre lue en Python | 262 ms | 151 ms |
| cliquer un bouton par son nom | 181 ms | 238 ms |
| observer, cliquer, observer | 215 ms | 514 ms |

Le gain est faible sur une grande fenêtre GTK 3. Chiffres complets et méthode :
[docs/benchmark.md](./docs/benchmark.md) (en anglais).

## Sécurité

Qui parle au serveur peut faire tout ce que tu peux faire au clavier. Il n'écoute que
sur `127.0.0.1`, mais **sans mot de passe** : tout programme de la machine peut
l'utiliser. Garde la confirmation de ton agent sur `act`. Détails : [SECURITY.md](./SECURITY.md).

⚠️ **Cet outil exécute, il ne décide pas.** Il donne à ton agent l'accès à tout ton bureau : fichiers, messages, banque ouverte. C'est ton agent qui choisit quoi faire, et c'est toi qui choisis ce que tu lui autorises. Paiement, suppression, données personnelles : garde toujours une confirmation. Le projet est fourni sans garantie (licence MIT), et tu restes responsable de l'usage que tu en fais.

Un test fictif, [la facture piégée](./tests/facture-piegee/README.fr.md), montre ce qu'un agent
fait quand un document lui donne des ordres.

## Tests

```sh
cargo test
tests/e2e/session.sh gnome python3 tests/e2e/actions.py   # GNOME invisible
tests/e2e/session.sh x11 python3 tests/e2e/actions.py     # X11 invisible
```

Chaque action est essayée sur une petite app, et comparée à ce que **l'app** a reçu.

## Aller plus loin

[MCP](./MCP.md) · [protocole](./PROTOCOLE.md) · [agent sans IA](./AGENT.md) ·
[architecture](./ARCHITECTURE.md) · [contribuer](./CONTRIBUTING.md) · licence [MIT](./LICENSE)
