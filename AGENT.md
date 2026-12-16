# agent — boucle de décision sans IA (branche feat/boucle-decision)

`src/bin/agent/` est un second binaire du crate. Il parle au serveur
desktop-observe (TCP, lignes JSON) et exécute des **objectifs** écrits en
JSON. Aucun modèle d'IA, aucune API payante : uniquement des règles en Rust.

    cargo build
    ./target/debug/desktop-observe &            # le serveur
    ./target/debug/agent goals/galculator-2475.json
    ./target/debug/agent goals/*.json --shots captures/ --report rapport.json
    ./target/debug/agent goals/compteur.json --trace   # voir chaque requête

Options : `--addr H:P` (ou `DESKTOP_OBSERVE_ADDR`), `--report F.json`
(rapport détaillé), `--shots DIR` (capture d'écran à la fin de chaque
objectif, via ImageMagick `import`), `--trace`. Code de sortie 0 si tout a réussi.

## La boucle, pour chaque étape

1. **Observer** : `observe` (fenêtre active + menus ouverts), puis
   `observe all_trees` si la cible n'y est pas, puis `find` côté serveur
   (lignes défilées hors champ, fenêtres en arrière-plan). On réobserve
   jusqu'au délai (`timeout_ms`, 6 s par défaut).
2. **Choisir la cible** (`matcher.rs`) : nom flou (identique 100, casse 90,
   accents/ponctuation 80, préfixe 60, contient 50, tous les mots 30), rôle
   avec alias, app, titre de fenêtre, `nth`. Bonus : visible avec une
   surface, dans un menu ouvert, dans la fenêtre active, actif. Si rien ne
   correspond, les cibles de repli `alternates` sont essayées.
3. **Choisir le moyen d'agir** (clic gauche) :
   AT-SPI d'abord → souris aux coordonnées → clavier (focus + Entrée/Espace).
   Exceptions écrites dans le code :
   - élément de menu ou libellé finissant par « … » : la souris d'abord
     (l'action AT-SPI qui ouvre une boîte modale gèle les apps GTK3) ;
   - élément sans surface à l'écran : AT-SPI, puis souris (le serveur
     ramène l'élément à l'écran), puis clavier ;
   - double clic, clic droit, appui long : souris seulement ;
   - cible dans une fenêtre en arrière-plan : la fenêtre est mise devant d'abord.
4. **Agir** par le serveur.
5. **Réobserver et vérifier** : la condition `expect` de l'étape, sinon la
   vérification par défaut (clic : « l'écran a changé » ; frappe dans un
   champ : le champ contient la fin du texte ; set_text : relecture du
   champ ; fenêtre : état relu ; open_app : nouvelle fenêtre ou fenêtre
   existante passée devant avec un autre titre).
6. **Réessayer** : moyen suivant, puis un nouveau tour (`retries`, 1 par
   défaut). `type` et `key` ne sont jamais rejoués sans `retries` explicite
   (texte en double).
7. **Rapport** : une ligne par étape avec chaque tentative (✓/✗, moyen,
   raison). Une étape ratée arrête l'objectif, sauf `"optional": true`.

## Étapes

| `do` | champs |
|---|---|
| `open_app` | `name` (entrée .desktop) et/ou `command`, `window` {`title`,`class`,`pid`}, `reuse` |
| `click`, `double_click`, `triple_click`, `right_click`, `middle_click`, `long_press` | `target`, `alternates`, `strategies` (forcer l'ordre), `ms` |
| `type` | `text`, `target` (facultatif) |
| `set_text` | `target`, `text` |
| `key` | `key` (`ctrl+s`, `Return`…), `repeat` |
| `menu` | `path` (`"File > Save As..."` ou tableau), `app` ; repli : clics successifs |
| `drag` | `from`, `to`, `steps`, `hold_ms` |
| `window` | `op` (activate, maximize, minimize, close, move_resize…), `window` |
| `wait` | `ms`, ou des conditions (voir `expect`) |
| `assert_text` | `contains`, `target` (sinon : tout le texte visible et le titre) |
| `assert_file` | `path`, `contains` |
| `run` | `command` : préparation de données de test (dossiers, fichiers) |
| `screenshot` | `path` |

Champs communs : `label`, `timeout_ms`, `retries`, `verify_ms`,
`optional`, `verify: "none"`, `expect`.

Conditions `expect` (toutes doivent être vraies) :
`{"window":"Save As"}`, `{"focused":"Calculator"}`, `{"window_gone":"Save As"}`,
`{"text":"2475"}`, `{"element":{cible}}`, `{"gone":{cible}}`,
`{"count":{"target":{cible},"min":2,"max":3}}`, `{"change":true}`.

Imprévus (`handlers`, au niveau de l'objectif) : quand une cible reste
introuvable ou qu'une condition attendue n'arrive pas, l'agent teste chaque
imprévu ; si sa condition `when` est vraie, il exécute son étape `then`
puis reprend. Exemple (vu pendant les tests : Mousepad relancé après un
arrêt brutal demande de restaurer la session) :

    "handlers": [{"name": "restauration de session Mousepad",
                  "when": {"text": "previous session did not end normally"},
                  "then": {"do": "click", "target": {"name": "No", "role": "button", "exact": true}}}]

Variables dans les chaînes : `${TS}` (horodatage du lancement),
`${GOAL_DIR}`, et toute variable d'environnement.

Exemple :

    {"name": "Galculator : 55 × 45 = 2475", "steps": [
      {"do": "open_app", "name": "Galculator", "window": {"class": "galculator"}, "reuse": true},
      {"do": "click", "target": {"name": "AC", "role": "button", "exact": true}, "verify": "none"},
      {"do": "click", "target": {"name": "5", "role": "button", "exact": true}},
      …
      {"do": "assert_text", "target": {"role": "text", "app": "galculator"}, "contains": "2475"}
    ]}

## Objectifs fournis (`goals/`) et résultats (16 décembre 2026, X11)

| fichier | ce qu'il prouve | résultat |
|---|---|---|
| `compteur.json` | clic flou « Incrementer », frappe unicode, relecture | RÉUSSI |
| `galculator-2475.json` | 55 × 45 = 2475 bouton par bouton | RÉUSSI |
| `mousepad-enregistrer.json` | nouvelle fenêtre, frappe, menu Fichier > Enregistrer sous, chemin, Enregistrer, fichier vérifié, fermeture | RÉUSSI |
| `thunar-glisser.json` | glisser rapport.txt dans classeur, fichier déplacé vérifié, double-clic dossier | RÉUSSI |
| `terminal-onglet.json` | commande, menu Fichier > Ouvrir un onglet (2 onglets), sortie, fermeture | RÉUSSI |
| `gtk4-calculatrice.json` | recherche d'app (App Finder), GNOME Calculator GTK4 : 12 × 12 = 144 | RÉUSSI |
| `banc-essai.json` | liste déroulante → « Bleu », ligne hors champ (repli AT-SPI → clavier), cible absente → cible de repli | RÉUSSI |

Captures : `/workspace/orelia-dev/desktop-observe-tests/agent-captures/`,
rapport détaillé : `/workspace/orelia-dev/desktop-observe-tests/agent-rapport-final.json`.

## Limites

- Testé sous X11 seulement ; Wayland non testé (le binaire agent ne dépend
  pas de la session, mais le serveur Wayland n'a pas les opérations de fenêtre).
- « L'écran a changé » est une vérification faible : pour une action sans
  effet visible, donner `expect` ou `verify: "none"`.
- Les objectifs sont des listes d'étapes fixes : pas de planification, pas
  de branches conditionnelles (hors cibles de repli et étapes facultatives).
