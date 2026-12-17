# desktop-observe — protocole (branche feat/outil-x11)

Serveur local : TCP `127.0.0.1:8765` (`DESKTOP_OBSERVE_ADDR` pour changer).
Une requête JSON **sur une seule ligne** → une réponse JSON sur une ligne.
Une ligne qui n'est pas du JSON ferme la connexion (sécurité : bloque les requêtes HTTP des pages web).
Plusieurs requêtes possibles sur la même connexion. Les retours à la ligne
dans un texte s'écrivent `\n` (échappés), jamais en brut.

    echo '{"type":"ping"}' | nc -q1 127.0.0.1 8765

## Requêtes

| type | rôle |
|---|---|
| `ping` | test de vie → `{"type":"pong"}` |
| `detect` | session (x11/wayland), gestionnaire de fenêtres, écran, backend d'entrée, bus AT-SPI |
| `observe` | état du bureau en texte (route X11 ou Wayland selon la session) |
| `observe_x11` / `observe_wayland` | forcer une route |
| `find` | chercher des éléments (avec actions, texte, valeur, sélection) |
| `wait` | attendre une fenêtre / un focus / un élément / un texte, ou sa disparition |
| `act` | agir (souris, clavier, AT-SPI, menus, apps, fenêtres) |

## observe (X11)

    {"type":"observe"}
    {"type":"observe","window_id":35651587}     // arbre d'une autre fenêtre
    {"type":"observe","all_trees":true}          // arbre de toutes les fenêtres visibles
    {"type":"observe","text_max":0}              // sans le contenu texte

Réponse (abrégée) :

    {"type":"observation","source":"x11","screen":{"width":1920,"height":1200},
     "workspace":0,"focused_window":{"id":31457283,"title":"galculator","app":"galculator","pid":1520,"class":"Galculator"},
     "apps":[{"app":"galculator","pid":1520,"windows":[
        {"id":31457283,"title":"galculator","focused":true,"x":794,"y":415,"width":331,"height":352,
         "minimized":false,"maximized":false,"workspace":0,"type":"normal","accessible":true,
         "elements":[{"ref":4,"name":"5","role":"push button","x":850,"y":610,"width":48,"height":33,
                      "showing":true,"sensitive":true,"focused":false,"checked":false,"depth":9}]}]}],
     "agent_cursor":{"x":874,"y":626},"unresponsive_apps":[],"elapsed_ms":60}

- Fenêtres : liste EWMH, de la plus haute à la plus basse, groupées par app.
- Éléments : seulement la fenêtre en focus (sauf `window_id`/`all_trees`),
  arbre élagué (rôles interactifs + textes nommés), coordonnées **écran**.
- Les sous-arbres invisibles et les lignes de liste défilées hors champ sont omis.
- Menus/listes déroulantes ouverts de l'app en focus : fenêtre avec `"popup":true`.
- `ref` : numéro à réutiliser dans `target` jusqu'au prochain observe/find.
- `text` : contenu des zones texte / terminaux (fin du terminal), coupé à `text_max`.
- Chrome est exclu des arbres (il a son extension DOM), mais sa fenêtre reste listée.

## Cible (`target`)

Partout où un élément est attendu :

    "target": {"ref": 12}
    "target": {"name": "Save", "role": "button", "app": "mousepad"}
    "target": {"contains": "rapport", "role": "table cell", "nth": 0}
    "target": {"name": "Rouge", "exact": true, "window": "Banc", "showing": true}

- `name` : correspondance floue (exacte > casse > accents/ponctuation > préfixe > contient > tous les mots).
- `contains` : sous-chaîne ; `role` avec alias (`button`≈`push button`, `text`≈`entry`/`text box`, `item`, `cell`, `tab`…).
- `app`, `window` (titre), `nth`, `exact`, `showing`, `focused_only`.
- Recherche : app en focus d'abord, puis les autres, puis les popups cachés.
- Un `ref` périmé est re-résolu par rôle + nom + app.
- Ancre de visée : `"anchor":"center|left|right|top|bottom"`, `"dx"`, `"dy"`.

## Actions (`{"type":"act","action":…}`)

Souris (coordonnées `x,y` ou `target`) :

    {"type":"act","action":"move","x":500,"y":300}
    {"type":"act","action":"click","target":{"name":"Incrémenter"}}
    {"type":"act","action":"click","x":900,"y":600,"button":1,"count":1,"modifiers":["ctrl"]}
    {"type":"act","action":"double_click","target":{"name":"dossier-cible"}}
    {"type":"act","action":"triple_click","x":700,"y":446}
    {"type":"act","action":"right_click","target":{"name":"archives"}}
    {"type":"act","action":"middle_click","x":700,"y":446}
    {"type":"act","action":"long_press","target":{"name":"Appui long"},"ms":900}
    {"type":"act","action":"drag","x1":645,"y1":428,"x2":735,"y2":428}
    {"type":"act","action":"drag","from":{"name":"rapport.txt"},"to":{"name":"dossier-cible"},"steps":20,"hold_ms":300}
    {"type":"act","action":"scroll","target":{"name":"Élément 008"},"direction":"down","amount":5}

Clavier :

    {"type":"act","action":"type","text":"Élodie × 2 😀\nligne 2"}
    {"type":"act","action":"type","text":"calcul","target":{"role":"text","app":"xfce4-appfinder"}}
    {"type":"act","action":"key","key":"ctrl+s"}
    {"type":"act","action":"key","key":"Down","repeat":3}
    {"type":"act","action":"key_down","key":"shift"}   /   "key_up"

Accessibilité (sans souris) :

    {"type":"act","action":"focus","target":{"name":"Incrémenter"}}
    {"type":"act","action":"activate","target":{"name":"Save","role":"button"}}
    {"type":"act","action":"press","target":{"name":"archives"},"press_action":"activate"}
    {"type":"act","action":"set_text","target":{"role":"text"},"text":"/chemin/fichier.txt"}
    {"type":"act","action":"insert_text","target":{"role":"text"},"text":"ajout","position":-1}
    {"type":"act","action":"select_text","target":{"role":"text"},"start":0,"end":8}
    {"type":"act","action":"caret","target":{"role":"text"},"offset":-1}
    {"type":"act","action":"select","target":{"name":"Onglet 2","role":"page tab"}}
    {"type":"act","action":"set_value","target":{"role":"slider"},"value":75}
    {"type":"act","action":"scroll_to","target":{"name":"Élément 150"}}

- `activate`/`press` : `strategy` = `auto` (défaut), `atspi` ou `pointer`.
  En `auto`, un élément visible et non recouvert reçoit un vrai clic (voir limites),
  sinon l'action AT-SPI. Pour GTK4 sous X11 : AT-SPI d'abord.
- Un élément hors champ (liste défilée) est ramené à l'écran avant un clic
  (ScrollTo, sinon prise de focus, puis attente de la fin du défilement animé).

Menus, apps, fenêtres :

    {"type":"act","action":"menu","path":"File > Save As...","app":"mousepad"}
    {"type":"act","action":"menu","path":["Fichier","Ouvrir un onglet"],"step_ms":350}
    {"type":"act","action":"open_app","name":"Mousepad","wait":true,"timeout_ms":8000}
    {"type":"act","action":"open_app","command":"thunar /tmp","wait":true}
    {"type":"act","action":"window","op":"maximize","window":{"class":"mousepad"}}
    {"type":"act","action":"window","op":"move_resize","window":{"title":"Banc"},"x":100,"y":80,"width":800,"height":600}
    {"type":"act","action":"window","op":"workspace","workspace":1,"window":{"title":"Compteur"}}
    {"type":"act","action":"window","op":"switch_workspace","workspace":0}

- `menu` : chaque niveau est cherché dans le sous-menu précédent ; en cas
  d'échec, Échap referme les niveaux ouverts et la réponse liste les entrées disponibles.
- `window.op` : activate/focus/raise, close, minimize, maximize, unmaximize/restore,
  fullscreen, unfullscreen, above, unabove, move/resize/move_resize, workspace, switch_workspace.
  Fenêtre par `id`, `title`, `class` ou `pid` (défaut : la fenêtre active).

Chaque réponse `act_result` contient `ok`, l'élément visé, la stratégie
utilisée et `agent_cursor`.

## find et wait

    {"type":"find","target":{"role":"text","app":"mousepad"},"limit":5}
    → {"type":"found","count":1,"elements":[{"ref":0,"role":"text","text":"…","caret":62,
        "selection":[{"start":0,"end":10,"text":"Première l"}],"actions":[],"x":641,"y":418,…}]}

    {"type":"wait","for":"window","title":"Calculator","timeout_ms":10000}
    {"type":"wait","for":"focus","title":"Save As"}
    {"type":"wait","for":"element","target":{"name":"Save"},"timeout_ms":3000}
    {"type":"wait","for":"text","target":{"role":"terminal"},"contains":"BONJOUR"}
    {"type":"wait","for":"window","title":"Save As","gone":true}
    {"type":"wait","ms":500}

## Variables d'environnement

- `DESKTOP_OBSERVE_ADDR` : adresse d'écoute.
- `DESKTOP_OBSERVE_SESSION` : forcer `x11` ou `wayland`.
- `DESKTOP_OBSERVE_INPUT` : forcer `xdotool`, `gnome` ou `ydotool`.
- `DESKTOP_OBSERVE_CALL_TIMEOUT_MS` : délai max d'un appel AT-SPI (1500).
- `DESKTOP_OBSERVE_MARKER=0` : sans marqueur visuel (voir plus bas).
- `DESKTOP_OBSERVE_GTK4_INSET` : bordure GTK4 (12 px).
- `DESKTOP_OBSERVE_PROFILE=1` : temps par requête dans les logs.

## Marqueur visuel

Petit curseur rose qui montre où l'agent agit. Il ne bouge pas la vraie souris
et laisse passer tous les clics.

| effet | l'agent… |
|---|---|
| glisse en semant des étoiles | va vers un élément |
| cœurs et anneau | clique ou active |
| bulle « … » | tape du texte ou une touche |
| yeux fermés, « zz » | n'a rien fait depuis 8 s (disparaît après 60 s) |

Code : `src/marker.rs` (fenêtre X11), `src/marker/scene.rs` (animation),
`src/marker/art.rs` (dessin). Immobile, il ne consomme rien.

## Résultats des tests X11 (16 décembre 2026, Xvfb + xfwm4, Debian 13)

Captures dans `/workspace/orelia-dev/desktop-observe-tests/`.

| scénario | résultat | capture |
|---|---|---|
| Compteur GTK : clic + activate « Incrémenter », saisie unicode, set_text | OK | 01-compteur.png |
| Mousepad : open_app, saisie accents + emoji, menu Fichier > Enregistrer sous, chemin, Enregistrer | OK (fichier écrit) | 02, 03, 05-mousepad-saved.png |
| Galculator : AC 5 5 × 4 5 = → 2475 | OK | 06-galculator-2475.png |
| Thunar : double-clic dossier, glisser fichier → dossier (coords et ancres), menu contextuel, renommer | OK | 07, 08-thunar-drag, 09, 10-thunar-renamed.png |
| Terminal : saisie de commande, attente du texte, menu « Fichier > Ouvrir un onglet » | OK | 11-terminal-newtab.png |
| Fenêtres : activer, max/restaurer, plein écran, déplacer/redimensionner, minimiser, espace de travail | OK | 12-window-mgmt.png |
| Banc d'essai : appui long 901 ms, clic droit, case à cocher, spin 42, curseur 75, glisser-déposer, onglet, molette | OK | 13-banc.png |
| Liste : clic sur « Élément 150 » et 199 hors champ, double-clic ligne, combo → « Bleu » | OK | 14-banc-list.png |
| Mousepad : sélection par glisser, triple-clic ligne, select_text + ctrl+c, caret fin + ctrl+v | OK | 15-mousepad-select-drag.png |
| App Finder : taper « calcul », double-clic → GNOME Calculator (GTK4) lancé | OK | 16-gtk4-calc.png |
| GNOME Calculator (GTK4) : 6×7= par clics souris, 12+30= par AT-SPI, set_text « 100/4 » + Entrée → 25 | OK | 17, 18-gtk4-calc.png |

## Limites connues

- **Wayland : `observe` et `window activate` testés** (17 décembre 2026, GNOME Shell 50.1
  headless isolé, deux apps GTK3).
- **Souris et clavier sous GNOME Wayland** : par l'extension (`input_gnome.rs`), testés
  dans le même GNOME isolé, en AZERTY, sur GTK3, GTK4 et une app X11 (XWayland) : clics,
  glisser, molette, appui long, raccourcis, texte. Position mesurée aussi sur Chrome.
  ydotool ne sert plus que sans l'extension : il tape en QWERTY et passe par le coin
  haut gauche de l'écran, ce qui ouvre la vue Activités si le coin actif est allumé.
- Texte dans une app X11 sous Wayland : seulement les caractères de la disposition
  clavier (« É » devient « é » en AZERTY, les emojis sont perdus).
  Les anciennes fonctions Wayland `activate_by_name`/`focus_by_name` sont remplacées
  par la résolution générique de `target.rs`. La correction du nom AT-SPI (cache :
  `short_name` = nom, `name` = description) touche aussi Wayland.
- GTK3 : l'action AT-SPI d'un élément qui ouvre une boîte modale (« Enregistrer sous »)
  gèle l'accessibilité de l'app jusqu'à sa fermeture. D'où la stratégie `auto`
  (vrai clic), le délai max par appel et la mise à l'écart 20 s des apps gelées
  (`unresponsive_apps`).
- GTK4 sous X11 : pas de coordonnées écran côté GTK ; position calculée depuis la
  fenêtre (`_GTK_FRAME_EXTENTS` + 12 px). Les boutons de la barre de titre GTK4
  sont décalés de quelques px par GTK : on passe par AT-SPI pour eux.
- `window` sous Wayland : `activate` seulement, GNOME seulement, par l'extension
  `desktop-observe-focus@local` (`ActivateWindow`). Les autres `op` sont X11 (EWMH).
- L'extension et le serveur vont ensemble : la signature de `GetWindows` a changé
  (ajout de `id`, `focused` et de l'origine de la zone de l'app). Après mise à jour de l'extension, se reconnecter.
- Ordre des éléments = ordre des enfants GTK (une grille peut apparaître à l'envers).
- `ref` = 18446744073709551615 (usize::MAX) si l'élément n'a pas de référence (rare).
