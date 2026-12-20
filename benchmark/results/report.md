# Benchmark desktop-observe — 2026-12-18 07:12:09 +0100

Matériel : Intel(R) Core(TM) i5-6200U CPU @ 2.30GHz (4 cœurs logiques), "Ubuntu"
 "26.04.1 LTS (Resolute Raccoon)"
, noyau `7.0.0-48-generic`.
Charge au démarrage : loadavg 1.5, 1.6, 1.9.
Commit testé : `1e77cf5d516b4867f02783f80078a2911bcc4966` — binaire release `--locked`.
perf : perf_event_paranoid=4 (perf stat indisponible sans privilège → CPU par ticks /proc).
cgroup v2 : délégation indisponible, mesures par processus.
Openbox local (extrait de .deb, sans sudo) : wrapper.

## Latence : médiane (médiane de 5 répétitions, échauffement exclu)

Charge enregistrée au début de chaque répétition : gnome : loadavg 1.8, 3.6, 3.0, 3.0, 2.7 par répétition ; x11 : loadavg 3.7, 5.6, 2.6, 2.2, 2.0 par répétition.

| `observe_cold` | 114.6 ms (p95 123.3 ms, p99 148.5 ms, n=1000) | 151.7 ms (p95 160.0 ms, p99 162.2 ms, n=1000) |
| `observe_warm` | 4.2 ms (p95 5.7 ms, p99 7.1 ms, n=1000) | 6.8 ms (p95 8.4 ms, p99 9.9 ms, n=1000) |
| `observe_expired` | 115.0 ms (p95 125.8 ms, p99 129.3 ms, n=165) | 153.1 ms (p95 162.0 ms, p99 199.2 ms, n=165) |
| `python_atspi_walk` | 122.7 ms (p95 131.5 ms, p99 132.9 ms, n=165) | 150.4 ms (p95 159.3 ms, p99 159.9 ms, n=165) |
| `find_exact` | 152.0 ms (p95 160.6 ms, p99 173.4 ms, n=1000) | 145.1 ms (p95 152.0 ms, p99 157.0 ms, n=1000) |
| `find_fuzzy` | 152.1 ms (p95 161.7 ms, p99 178.0 ms, n=1000) | 144.3 ms (p95 154.5 ms, p99 158.7 ms, n=1000) |
| `find_absent` | 120.0 ms (p95 156.0 ms, p99 156.0 ms, n=100) | 115.1 ms (p95 153.6 ms, p99 153.6 ms, n=100) |
| `click_by_name` | 551.5 ms (p95 553.7 ms, p99 554.5 ms, n=165) | 621.9 ms (p95 623.1 ms, p99 623.3 ms, n=165) |
| `loop_observe_act_observe` | 550.0 ms (p95 568.3 ms, p99 574.3 ms, n=165) | 621.8 ms (p95 633.9 ms, p99 660.0 ms, n=165) |
| `ping` | 0.1 ms (p95 0.3 ms, p99 0.4 ms, n=4000) | 0.1 ms (p95 0.2 ms, p99 0.2 ms, n=4000) |
| `detect` | 0.8 ms (p95 1.2 ms, p99 2.2 ms, n=1000) | 0.9 ms (p95 1.3 ms, p99 2.4 ms, n=1000) |

## Surcoût MCP (stdio) par rapport à TCP direct

- gnome, `observe` : TCP 123.3 ms, MCP 125.9 ms, surcoût 2.6 ms (sérialisation/désérialisation client ≈ 0.4 ms).
- gnome, `find` : TCP 165.7 ms, MCP 165.6 ms, surcoût -0.1 ms (sérialisation/désérialisation client ≈ 0.4 ms).
- x11, `observe` : TCP 159.8 ms, MCP 160.4 ms, surcoût 0.6 ms (sérialisation/désérialisation client ≈ 0.1 ms).
- x11, `find` : TCP 152.5 ms, MCP 152.6 ms, surcoût 0.1 ms (sérialisation/désérialisation client ≈ 0.1 ms).

## Graphes

![latency-core.png](latency-core.png)
![mcp-overhead.png](mcp-overhead.png)

## Volume de réponse

| échantillon | octets JSON | tokens (tiktoken o200k_base) |
|---|---|---|
| gnome-calculator-observe | 6441 | 1962 |
| gnome-testbench-observe | 34479 | 10827 |
| x11-calculator-observe | 8830 | 2739 |
| x11-testbench-observe | 6138 | 1893 |

![resources-clients.png](resources-clients.png)

![tree-size.png](tree-size.png)

| rows | éléments renvoyés | tronqué | observe froid (médiane) |
|---|---|---|---|
| 50 | 74 | False | 35.2 ms |
| 150 | 174 | False | 89.99 ms |
| 250 | 250 | True | 206.42 ms |
| 400 | 250 | True | 535.4 ms |
| 800 | 250 | True | 1802.43 ms |
| 1600 | 250 | True | 5855.48 ms |

## Exactitude — gnome

| vérification | réussite |
|---|---|
| click_effect | 20/20 (100 %) |
| type_effect | 20/20 (100 %) |
| focus_effect | 20/20 (100 %) |
| activate_effect | 20/20 (100 %) |
| scroll_effect | 20/20 (100 %) |
| geometry_refs | 20/20 (100 %) |
| cache_external_focus | 10/10 (100 %) |

Délai clic : acquittement 614 ms, effet dans l'app 614 ms (médiane).

## Exactitude — x11

| vérification | réussite |
|---|---|
| click_effect | 20/20 (100 %) |
| type_effect | 20/20 (100 %) |
| focus_effect | 20/20 (100 %) |
| activate_effect | 20/20 (100 %) |
| scroll_effect | 20/20 (100 %) |
| geometry_refs | 20/20 (100 %) |
| cache_external_focus | 10/10 (100 %) |

Délai clic : acquittement 668 ms, effet dans l'app 668 ms (médiane).

## Concurrence — gnome

| clients | médiane (ms) | p95 (ms) |
|---|---|---|
| 1 | 2.73 | 3.5 |
| 5 | 13.27 | 15.78 |
| 10 | 26.76 | 30.31 |

| scénario | RAM serveur (RSS, MiB) | CPU serveur (% cœur, moy.) | threads | fd |
|---|---|---|---|---|
| idle_0_client | 6.52 | 0.07 | 7.0 | 13.0 |
| observe_1_clients | 10.04 | 12.18 | 7.0 | 14.7 |
| observe_5_clients | 10.27 | 13.17 | 7.0 | 14.9 |
| observe_10_clients | 10.28 | 9.81 | 7.0 | 14.9 |
| load_find_observe_10 | 10.38 | 14.49 | 7.0 | 15.0 |

## Concurrence — x11

| clients | médiane (ms) | p95 (ms) |
|---|---|---|
| 1 | 1.68 | 2.23 |
| 5 | 8.05 | 9.76 |
| 10 | 16.29 | 19.15 |

| scénario | RAM serveur (RSS, MiB) | CPU serveur (% cœur, moy.) | threads | fd |
|---|---|---|---|---|
| idle_0_client | 6.52 | 0.0 | 5.0 | 11.0 |
| observe_1_clients | 10.01 | 14.15 | 5.0 | 13.0 |
| observe_5_clients | 10.19 | 14.79 | 5.0 | 13.3 |
| observe_10_clients | 10.2 | 11.79 | 5.0 | 13.1 |
| load_find_observe_10 | 10.29 | 20.67 | 5.0 | 12.9 |

xdotool (X11) : 15 processus sur 10 s, 9699 ms cumulés observés.

## App lente AT-SPI — gnome

observe app saine : 12 ms ; pendant le gel : 1504, 1503, 1503, 13, 5, 175 ms ; autre fenêtre pendant le gel : 209 ms ; récupération : 14 ms.

## Stabilité 30 min — gnome

824 observe, 1585 act, 63 apps ouvertes, 0 erreurs. RSS : départ 9 MiB, pic 11 MiB, fin 10 MiB. fd : 13 → 14 (pic 14).

PSS 6.8 → 8.0 MiB ; pente sur la seconde moitié : -0.82 Kio/cycle (-23 Kio/min), seuil 2.0 Kio/cycle → **stable**.

Binaire de ce soak : commit `d49d656` — soak lancé avant le commit, sur un arbre src/ identique (l'en-tête vaut pour les autres mesures).

## App lente AT-SPI — x11

observe app saine : 13 ms ; pendant le gel : 1208, 6, 6, 8, 7, 6 ms ; autre fenêtre pendant le gel : 152 ms ; récupération : 12 ms.

## Stabilité 30 min — x11

680 observe, 1300 act, 60 apps ouvertes, 0 erreurs. RSS : départ 9 MiB, pic 10 MiB, fin 9 MiB. fd : 11 → 12 (pic 12).

PSS 6.7 → 7.1 MiB ; pente sur la seconde moitié : +0.24 Kio/cycle (+5 Kio/min), seuil 2.0 Kio/cycle → **stable**.

Binaire de ce soak : commit `d49d656` — soak lancé avant le commit, sur un arbre src/ identique (l'en-tête vaut pour les autres mesures).

## Extension GNOME

gnome-shell PSS : extension activée 130 MiB, désactivée 132 MiB → écart -2 MiB : en dessous du bruit entre deux sessions (~±2 MiB). Le coût de l'extension (un simple relais D-Bus) n'est pas mesurable à cette résolution ; la RAM totale de GNOME Shell n'est pas attribuée au module.

## Changement de fenêtre — gnome

observe juste après un vrai changement de fenêtre : +0 s 112.5 ms, +0,3 s 113.6 ms, +0,8 s 109.6 ms.
activate sur la fenêtre **déjà** en focus puis observe immédiat : 1708, 1137, 133, 136 ms (l'acquittement d'act est immédiat, l'effet visible de l'activation traîne : attendre ~1 s avant de relire).

## Changement de fenêtre — x11

observe juste après un vrai changement de fenêtre : +0 s 148.5 ms, +0,3 s 149.0 ms, +0,8 s 145.8 ms.

## Points chauds observés (GTK 3, par médiane)

**gnome** : wait_disappear 3363 ms, act_menu 1230 ms, act_click 614 ms, click_by_name 552 ms, loop_observe_act_observe 550 ms, wait_timeout 420 ms, wait_appearance_total 328 ms, act_type 254 ms
**x11** : wait_disappear 3248 ms, act_menu 1365 ms, act_activate 668 ms, act_click 668 ms, click_by_name 622 ms, loop_observe_act_observe 622 ms, click_by_coords 622 ms, wait_timeout 407 ms

## Référence historique (docs/benchmark.md, 17 décembre 2026)

Même machine (i5-6200U), mêmes fixtures, 50 essais : observe GTK 3 GNOME 106 ms (p95 127), X11 144 ms (p95 159) ; boucle observe→clic→observe GNOME 514 ms, X11 669 ms. Reproduction actuelle à charge faible (loadavg 1,8–3,6) : observe GNOME 115 ms, X11 152 ms — du même ordre que la référence. La reproduction `fast` faite à charge élevée (loadavg 4–6) donnait 187/228 ms : la charge machine déplace les chiffres bruts, seul le protocole est commun.

## Optimisations proposées (par impact mesuré)

1. **Observe après `act window activate` sur la fenêtre déjà en focus (~1,1–1,7 s, GNOME)** : l'acquittement d'act est immédiat mais l'effet traîne ; détecter « déjà en focus » et sauter la remontée, ou attendre l'effet avant d'acquitter, gagnerait ~1,5 s par boucle sur ce motif.
2. **`act menu` (~1,2–1,4 s)** : l'opération la plus lente mesurée ; le parcours du menu passe par des aller-retours AT-SPI successifs. Un chemin dédié X11 (clic direct sur la géométrie du menu) ou moins de stabilisation entre les clics est à évaluer.
3. **`act click` (~550–620 ms)** : dominé par les pauses de stabilisation anti-double-clic ; une stabilisation conditionnelle (arrêt dès que l'app accuse le clic) serait à mesurer avant/après.
4. **Rien d'autre de significatif** : TCP≈MCP, sérialisation ~0,5 ms, mémo de 2 s efficace (observe chaud 4–7 ms), RAM sur 30 min : gnome stable (-0.8 Kio/cycle), x11 stable (+0.2 Kio/cycle), lecture Python AT-SPI ≈ observe (le coût est dans AT-SPI/D-Bus lui-même, pas dans le parcours du serveur).

Tests non exécutables : fixture Electron absente de la machine (pas de binaire electron), capture `import` faite en X11 seulement, perf stat/flamegraph indisponibles sans privilège (paranoid=4), cgroup v2 sans délégation.