# desktop-observe — résumé de la séance (15–16 décembre 2026)

Un serveur local en Rust qui expose le bureau Linux à un agent IA en JSON texte,
sans captures d'écran ni traitement d'image : Playwright, mais pour le bureau.

## L'idée de départ

- Piloter le PC d'un utilisateur depuis un LLM local, comme Playwright pilote un
  navigateur, mais pour tout le bureau.
- Linux d'abord, Windows dans environ un an, quand l'app Linux sera finie.
- Le protocole imaginé : l'agent envoie `observe` (lire l'écran en texte),
  puis `act` (agir), puis `observe` encore, en boucle.
- Premier besoin concret : réutiliser ce serveur dans « Jarvis », l'assistant
  local de l'auteur.

## Ce qui a été proposé au fil de la séance

- `observe` doit renvoyer plus que les fenêtres : focus et visibilité, arbre
  d'accessibilité, contexte dynamique (curseur de l'agent, dernière action).
- Une extension GNOME Shell en JavaScript exposant Mutter en D-Bus
  (`global.display.get_focus_window()`), plus fiable que les titres de fenêtres.
- Forcer le cache AT-SPI des apps Electron, ou les sélectionner par
  accessibilité quand le cache est vide.
- Ne parcourir que les nœuds utiles plutôt que tout l'arbre.
- Parcours parallèle par sous-arbres pour accélérer.
- Coordonnées individuelles des éléments (`x, y, width, height`).
- Clic droit, appui long, glisser-déposer, et ouverture d'apps par la recherche
  du bureau, le tout sans l'humain.
- ydotool/uinput comme injection universelle, avec la question de la
  distribution : comment un autre utilisateur installe ça via le `.deb` de Jarvis ?

## Décisions prises

- Rust natif partout (D-Bus bas niveau), pas de Python dans le serveur.
- Code modulaire, un fichier par responsabilité, pour toujours.
- Les éléments d'accessibilité ne sont extraits que pour la fenêtre en focus :
  rapide d'abord, l'agent planifie observe-act-observe.
- Chrome exclu de l'extraction : l'agent a déjà une extension DOM pour lui.
- Cache mémoire des parcours côté serveur : résultat gardé 2 secondes, vidé
  après chaque action (`click`, `type`, `key`, `focus`, `activate`, glisser…).
- Le marqueur visuel de l'agent est une fenêtre X11 rendue traversable aux
  clics (forme d'entrée vide), pour ne jamais avaler un clic à sa place.
- Pour les apps Wayland natives : pas de clic souris synthétique possible,
  donc activation des boutons par nom via l'interface Action d'AT-SPI,
  et frappe clavier quand l'app a une surface XWayland (Electron).
- ydotool traité comme dépendance **optionnelle** du serveur : présent =
  injection complète, absent = repli xdotool/activation. Pour un `.deb`,
  ydotool en dépendance paquet + règle udev livrée dans le paquet, jamais
  de téléchargement de binaire au lancement.

## Ce qui est construit

- `src/main.rs` : serveur TCP `127.0.0.1:8765`, lignes JSON :
  `{"type":"observe"}`, `{"type":"act","action":…}`, `{"type":"detect"}`.
- `src/observe_wayland.rs` : observe Wayland en 3 phases parallèles
  (apps AT-SPI, fenêtres Mutter, arbre de la fenêtre en focus).
- `src/observe_x11.rs` : observe X11 minimal.
- `src/tree.rs` : extraction d'arbre élaguée (rôles interactifs + textes
  nommés, cellules de tableau nommées, plafonds 3000 visités / 250 éléments),
  via cache AT-SPI quand il est riche, sinon parcours parallèle par
  sous-arbres, plus les rectangles écran des éléments gardés.
- `src/focus_gnome.rs` : client D-Bus de l'extension
  `org.desktop_observe.Focus` (fenêtres, focus, géométrie, workspace, moniteur).
- `extensions/desktop-observe-focus@local/extension.js` : l'extension GNOME,
  installée et active (3e version, gelée : tout changement de JS coûte une
  reconnexion de session).
- `src/act.rs` : actions `move`, `click` (bouton 1/2/3), `long_press`,
  `drag`, `type`, `key`, `focus` (par nom), `activate` (par nom, avec
  `press_action` optionnel, ex. `showContextMenu`), backend ydotool si le
  démon répond sinon xdotool, délai de 80 ms entre l'appui et le relâchement
  des touches (requis pour la touche Super).
- `src/agent_state.rs` : curseur propre de l'agent + dernière action,
  injectés dans chaque `observe`.
- `src/marker.rs` + `src/marker/` : petit curseur animé qui suit la position
  de l'agent (fenêtre X11 transparente, voir `PROTOCOLE.md`).
- `src/detect.rs`, `src/filter.rs`, `src/join_all.rs`, `src/json.rs` :
  détection de session, filtrage des apps système, `join_all` maison
  (futures-lite n'en a pas), échappement JSON.

## Tests réussis

- Premiers pas en GUI : calculatrice `55×45 = 2475` ; Fichiers →
  Téléchargements → Telegram Desktop → Black20Clover2 → clic droit sur
  `1.mp4` → VLC (apps forcées en X11 pour xdotool à l'époque).
- `observe` enrichi : focus fiable par pid Mutter, arbre de la fenêtre en
  focus (Grok Bot 213 éléments, VS Code 206, terminal 17–18).
- Vitesses mesurées : terminal ~25 ms (cache AT-SPI), observes répétés
  Electron ~150 ms grâce à la mémoire serveur (premier tour ~1,6 s).
- Coordonnées par élément : tous les éléments gardés ont un rectangle ;
  repère = extents fenêtre + position Mutter (petit décalage +10 px noté
  sur Grok, bordure de fenêtre).
- Envois réels dans Grok Bot : texte tapé via le serveur, bouton
  « Envoyer le message » pressé par le serveur (action `press`),
  marqueur sur le centre du bouton.
- Menu contextuel Grok : `showContextMenu` sur « Rouf », puis clic serveur
  sur « Épingler » (action `select`), vérifié par « Désépingler », puis
  restauré. Bug d'accents JSON (`\u00c9` non décodé) trouvé et corrigé.
- Clic souris classique réussi dans Chrome GPT (« cc » envoyé) parce que
  Chrome tourne en XWayland.
- ydotool installé sur la machine : paquet Ubuntu, règle udev système
  (`80-uinput.rules`, groupe `input`), utilisateur ajouté au groupe,
  démon démarré via `sg input`. La touche Super maintenue ouvre bien les
  activités, et la recherche « fichiers » via le serveur a ouvert Fichiers.

## Tests ratés et limites découvertes

- Cache AT-SPI des apps Electron : squelette quasi vide (11 items Grok,
  17 VS Code) chez les deux, drapeau `--force-renderer-accessibility` ou pas.
  Aucune méthode `SetCacheMask` exposée par ces apps ; les enregistrements
  d'événements façon Orca ne remplissent rien non plus.
- Recherche côté app (`Collection.GetMatches`) : interface présente chez
  Electron mais renvoie 0 référence en 1 ms dans les deux ordres de champs
  testés — implémentation creuse.
- Parcours parallèle par sous-arbres : aucun gain net (Grok ~1237 ms contre
  ~1120 ms avant, VS Code ~1380 ms mesuré mélangé contre 1628 ms). Le goulot
  est la réponse nœud par nœud de Chromium, sérialisée côté bus AT-SPI.
  Le `25 ms` un temps attribué à Grok venait du terminal revenu en focus.
- Clic souris xdotool/XWayland : n'atteint pas les apps Wayland natives
  (boutons « Learn » et « Envoyer » de Grok inchangés après clic, plusieurs
  fois). Le marqueur qui « cliquait au mauvais endroit » a d'abord été
  soupçonné, puis rendu traversable ; le vrai mur est le routage Wayland.
- Clavier xdotool : n'atteint pas les apps Gtk4 Wayland pures (Fichiers :
  `Ctrl+F` et les flèches sans effet). Il fonctionne sur les apps Electron.
- Menus contextuels Gtk4 (Fichiers) : entrées sans noms dans l'arbre
  d'accessibilité, `GetAccessibleAtPoint` renvoie `None` partout.
- Glisser-déposer Fichiers : la souris injectée ne bouge rien ; le
  couper-coller clavier non plus via xdotool. Les cellules de la grille
  n'exposent que l'action `listitem.scroll-to` (pas d'ouverture par
  accessibilité), mais la sélection par `select_child` sur la grille marche.

## Point d'arrêt actuel

Le glisser-déposer dans Fichiers via ydotool. Le démon répond, les
coordonnées absolues sont bien des pixels (tir en `(50,50)` confirmé à
l'œil dans le coin haut-gauche), mais le tir sur le centre de la cellule
« Downloads » `(1039, 120)` a raté sa cible : l'échelle absolue du démon
(qui interroge la taille d'écran via XWayland) ne correspond pas aux
coordonnées logiques Mutter. Calibration à mesurer avec l'œil de
l'utilisateur, puis facteur appliqué dans le backend, puis fin de la démo :
glisser le PDF de `Téléchargements/test` vers `dossier recevant`.

## Reste à faire

1. Calibrer l'échelle absolue ydotool (mesure œil sur quelques points,
   facteur dans le backend, vérification par double-clic sur une cellule).
2. Finir la démo glisser-déposer Fichiers (souris ydotool, repli clavier
   couper-coller déjà écrit dans `/tmp/drag_test.py` et `/tmp/desktop_demo3.py`).
3. Rendre ydotool proprement optionnel : détection au démarrage exposée
   dans `detect`, script d'installation pour les clones, et variante
   `.deb` (dépendance paquet + règle udev + groupe `input` + reconnexion).
4. Nettoyage : un warning `private_interfaces` subsiste, le marqueur ne
   doit plus sauter en `(0,0)` après un redémarrage sur action sans
   coordonnées (taper/touche).
5. Vérifier les coordonnées sur VS Code en focus (prouvées sur Grok et
   le terminal seulement).

## Commandes utiles

- Compiler : `cargo build --manifest-path /home/precieux/desktop-observe/Cargo.toml`
- Lancer le serveur :
  `setsid -f sh -c 'exec env DESKTOP_OBSERVE_PROFILE=1 /home/precieux/desktop-observe/target/debug/desktop-observe' >>/tmp/desktop-observe.log 2>&1`
- Parler au serveur : TCP `127.0.0.1:8765`, une ligne JSON par requête,
  réponse sur une ligne.
- Journal de profil : `/tmp/desktop-observe.log` (phases, `[tree]`, `[activate]`).

## Nuit du 16 décembre : outil X11 complet (branche `feat/outil-x11`)

- Observe X11 complet (fenêtres EWMH, focus, arbre AT-SPI avec coordonnées écran,
  popups, texte), et toutes les actions vérifiées sur ce bureau : clics, double/triple,
  droit, milieu, appui long, glisser réel, molette, saisie unicode native (XTEST),
  touches, focus/activate, menus, set_text, sélection de texte, listes hors champ,
  combos, curseurs, onglets, ouverture d'apps, gestion des fenêtres, GTK4.
- Protocole complet, exemples JSON, résultats et limites : voir `PROTOCOLE.md`.
- Avertissement `private_interfaces` corrigé ; le marqueur ne saute plus en (0,0).


## Boucle de décision sans IA (branche `feat/boucle-decision`)

- Binaire `agent` (`src/bin/agent/`) : objectifs en JSON (`goals/`), boucle
  observer → cibler → choisir le moyen (AT-SPI, souris, clavier) → agir →
  vérifier → réessayer, imprévus, rapport par étape. Voir `AGENT.md`.
