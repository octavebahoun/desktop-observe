# Benchmark desktop-observe

Campagne de performances, complémentaire de `docs/benchmark.md` (référence du
17 décembre 2026). Ne réécrit pas le serveur : tout est mesuré de l'extérieur,
dans les sessions invisibles de `tests/e2e/session.sh`.

## Commande unique

```sh
benchmark/run.sh fast          # reproduction de docs/benchmark.md, ~12 min
benchmark/run.sh full          # campagne complète, ~5 h (5 répétitions, soak 2 × 30 min)
benchmark/run.sh full --no-soak
benchmark/run.sh report        # régénérer graphes + rapport depuis results/
```

`setup.sh` (appelé par `run.sh`) installe sans sudo ce qui manque :
openbox local (extraits .deb dans `~/.cache/desktop-observe-bench`) pour la
session X11, et un venv avec `tiktoken` (comptage de tokens local, modèle
`o200k_base` identifié). Rien n'est écrit hors de ce cache et du dossier
`benchmark/results/`.

## Ce qui est mesuré

| script | mesure |
|---|---|
| `tools_latency.py` | matrice observe/find/wait/act/boucle, cache (chaud, expiré), ping/detect, TCP vs MCP stdio, sérialisation, lecture Python AT-SPI de référence, volume des réponses, plafonds (3000 nœuds, 250 éléments, 2 s) |
| `accuracy.py` | effets vérifiés dans l'application de test (clic, saisie, focus, activate, défilement), noms/rôles/géométrie vs AT-SPI, focus extérieur et mémo |
| `resources.py` | RSS/PSS/privée/pic (smaps_rollup), CPU user/sys normalisé par cœur, threads, fd, changements de contexte ; serveur seul puis 1/5/10 clients, charge continue |
| `concurrency.py` | latence vue par N clients simultanés, attentes longues, mutations pendant les lectures |
| `slow_timeout.py` | app qui gèle sa boucle principale : coût du délai, mise à l'écart, retour à la normale |
| `window_switch.py` | premier observe après un changement de fenêtre, selon le délai laissé |
| `soak.py` | campagne de 30 min (observations, focus, actions, apps) + pente mémoire (`trend.py`, fuite au-delà de 2 Kio/cycle) |
| `extension_cost.py` | gnome-shell PSS avec/sans l'extension GNOME (session témoin `E2E_EXT=off`) |

## Protocole

- Horloge monotone (`perf_counter`), échauffement exclu, échantillons bruts
  (ms) enregistrés dans `results/*.json` ; min/médiane/p50/p95/p99/moyenne/max
  calculés au rapport, percentiles signalés peu fiables sous 100 échantillons.
- Mode complet : 5 répétitions indépendantes (une session neuve par
  répétition), ≥ 1000 appels cumulés pour les opérations courtes, 30 s pour les
  charges continues, effectifs adaptés aux opérations lentes.
- Charge machine enregistrée au début de chaque fichier de résultats.
- `perf stat`/flamegraph indisponibles sans privilège (`perf_event_paranoid=4`)
  → CPU par ticks `/proc/<pid>/stat`, documenté. cgroup v2 sans délégation →
  mesures par processus, les PSS ne comptent jamais deux fois le même PID.
- L'extension GNOME est comparée à une session témoin identique, extension
  désactivée : on ne prête pas la RAM totale de GNOME Shell au module.

## Limites connues de l'environnement de test

- Sessions virtuelles (gnome-shell `--headless`, Xvfb) : pas représentatives de
  toutes les sessions graphiques réelles.
- Fixture Electron non exécutable ici (aucun binaire electron sur la machine).
- `open_app`/Calculator dépendent de l'application installée.
- La machine héberge le vrai bureau de l'utilisateur : la charge varie d'un
  essai à l'autre et est consignée ; les chiffres bruts ne se comparent pas à
  `docs/benchmark.md` sans tenir compte de cette charge.
