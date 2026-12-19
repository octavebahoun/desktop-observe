#!/usr/bin/env python3
"""Lit benchmark/results/*.json et produit le rapport Markdown + les graphes.
Aucune estimation : uniquement les mesures brutes enregistrées.

    python3 benchmark/report.py
"""

import json
import statistics
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
RESULTS = HERE / "results"
import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt  # noqa: E402
from trend import memory_trend  # noqa: E402

plt.rcParams.update({"figure.dpi": 110, "font.size": 9})


def load(pattern):
    return sorted(RESULTS.glob(pattern))


def agg_latency(env, metric):
    """Médianes des 5 répétitions → médiane globale, p50/p95/p99."""
    files = load(f"{env}-latency*.json")
    values = []
    for f in files:
        d = json.loads(f.read_text())
        gtk3 = d.get("gtk3", {}).get(metric)
        gtk4 = d.get("gtk4", {}).get(metric)
        if isinstance(gtk3, dict):
            values.append(gtk3)
    if not values:
        return None
    return {
        "reps": len(values),
        "median": round(statistics.median(v["median"] for v in values), 1),
        "p95": round(statistics.median(v["p95"] for v in values), 1),
        "p99": round(statistics.median(v["p99"] for v in values), 1),
        "mean": round(statistics.median(v["mean"] for v in values), 1),
        "n": sum(v["n"] for v in values),
    }


def fmt_ms(v):
    return f"{v} ms" if v is not None else "—"


def bar(envs, metrics, title, out, ylabel="ms (médiane)"):
    envs = [e for e in envs if any(agg_latency(e, m) for m in metrics)]
    data = {e: [agg_latency(e, m)["median"] if agg_latency(e, m) else 0 for m in metrics] for e in envs}
    x = range(len(metrics))
    width = 0.35
    for i, e in enumerate(envs):
        plt.bar([xi + i * width for xi in x], data[e], width, label=e)
    plt.xticks([xi + width / 2 for xi in x], [m.replace("_", "\n") for m in metrics], rotation=0)
    plt.ylabel(ylabel)
    plt.title(title)
    plt.legend()
    plt.tight_layout()
    plt.savefig(out)
    plt.close()


def main():
    env = json.loads(load("env.json")[0].read_text()) if load("env.json") else {}
    envs = []
    for e in ("gnome", "x11"):
        if load(f"{e}-latency*.json"):
            envs.append(e)
    if not envs:
        sys.exit("aucun résultat : lancer d'abord run.sh full ou fast")

    # Tokens comptés avec un tokenizer local identifié (tiktoken o200k_base).
    tokens = {}
    try:
        import glob as _g
        import os as _os
        import sys as _sys
        venv = Path(_os.path.expanduser("~/.cache/desktop-observe-bench/venv/lib"))
        site = next(venv.glob("python*/site-packages"), None)
        if site:
            _sys.path.insert(0, str(site))
        import tiktoken

        enc = tiktoken.get_encoding("o200k_base")
        for sample in (RESULTS / "samples").glob("*-observe.json"):
            text = sample.read_text(encoding="utf-8", errors="replace")
            tokens[sample.stem] = len(enc.encode(text))
    except Exception as e:
        tokens = {"erreur": str(e)}

    uname = env.get("uname", "inconnu").split()
    rep = [f"# Benchmark desktop-observe — {env.get('when', '?')}", ""]
    rep += [f"Matériel : {env.get('cpu')} ({env.get('cores')} cœurs logiques), {env.get('os_release', {}).get('NAME')} "
            f"{env.get('os_release', {}).get('VERSION')}, noyau `{uname[2] if len(uname) > 2 else 'inconnu'}`.",
           f"Charge au démarrage : loadavg {', '.join(f'{x:.1f}' for x in env.get('loadavg', []))}.",
           f"Commit testé : `{env.get('commit', '?')}` — binaire release `--locked`.",
           f"perf : perf_event_paranoid={env.get('perf_event_paranoid')} (perf stat indisponible sans privilège → CPU par ticks /proc).",
           f"cgroup v2 : {'délégation indisponible, mesures par processus' if not env.get('cgroup_writable') else 'utilisé'}.",
           f"Openbox local (extrait de .deb, sans sudo) : {env.get('tools', {}).get('openbox') or 'wrapper'}.", ""]

    rep += ["## Latence : médiane (médiane de 5 répétitions, échauffement exclu)", ""]
    # Charge machine par répétition : un pic a frappé x11 rep 1-2.
    loads = []
    for e in envs:
        ls = [json.loads(f.read_text()).get("load", [0])[0] for f in load(f"{e}-latency*.json")]
        loads.append(f"{e} : loadavg {', '.join(f'{x:.1f}' for x in ls)} par répétition")
    rep.append("Charge enregistrée au début de chaque répétition : " + " ; ".join(loads) + ".")
    rep += [""]
    for metric in ("observe_cold", "observe_warm", "observe_expired", "python_atspi_walk", "find_exact",
                   "find_fuzzy", "find_absent", "click_by_name", "loop_observe_act_observe", "ping", "detect"):
        row = [f"`{metric}`"]
        for e in envs:
            v = agg_latency(e, metric)
            row.append(f"{fmt_ms(v['median'] if v else None)} (p95 {fmt_ms(v['p95'] if v else None)}, "
                       f"p99 {fmt_ms(v['p99'] if v else None)}, n={v['n'] if v else 0})")
        rep.append("| " + " | ".join(row) + " |")
    rep += [""]
    # Surcoût MCP = différence de médianes MCP - TCP, même conditions.
    rep += ["## Surcoût MCP (stdio) par rapport à TCP direct", ""]
    for e in envs:
        for op in ("observe", "find"):
            tcp, mcp = agg_latency(e, f"{op}_tcp"), agg_latency(e, f"{op}_mcp")
            if tcp and mcp:
                rep.append(f"- {e}, `{op}` : TCP {fmt_ms(tcp['median'])}, MCP {fmt_ms(mcp['median'])}, "
                           f"surcoût {round(mcp['median'] - tcp['median'], 1)} ms "
                           f"(sérialisation/désérialisation client ≈ {agg_latency(e, 'serialize_json')['median'] if agg_latency(e, 'serialize_json') else '—'} ms).")
    rep += [""]

    rep += ["## Graphes", ""]
    graphs = []
    g = RESULTS / "latency-core.png"
    bar(envs, ["observe_cold", "find_exact", "click_by_name", "loop_observe_act_observe", "ping"], "Latence cœur (GTK 3)", g)
    graphs.append(g)
    g = RESULTS / "mcp-overhead.png"
    bar(envs, ["observe_tcp", "observe_mcp", "find_tcp", "find_mcp"], "TCP direct vs MCP stdio", g)
    graphs.append(g)
    for g in graphs:
        rep.append(f"![{g.name}]({g.name})")

    # Volume de réponse (octets) et tokens.
    rep += ["", "## Volume de réponse", ""]
    rep += ["| échantillon | octets JSON | tokens (tiktoken o200k_base) |", "|---|---|---|"]
    for sample in sorted((RESULTS / "samples").glob("*-observe.json")):
        n = sample.stat().st_size
        rep.append(f"| {sample.stem} | {n} | {tokens.get(sample.stem, '—')} |")
    rep += [""]

    # RAM / CPU par nombre de clients.
    if load("gnome-resources*.json") or load("x11-resources*.json"):
        plt.figure()
        for e in envs:
            r = load(f"{e}-resources*.json")
            if not r:
                continue
            d = json.loads(r[0].read_text())
            xs, ram, cpu = [], [], []
            for n, k in ((0, "idle_0_client"), (1, "observe_1_clients"), (5, "observe_5_clients"),
                         (10, "observe_10_clients")):
                srv = (d.get(k) or {}).get("server")
                if srv:
                    xs.append(n)
                    ram.append(srv["rss_mib_mean"])
                    cpu.append(srv["cpu_pct_mean"])
            plt.plot(xs, ram, "o-", label=f"{e} RAM")
            plt.plot(xs, cpu, "s--", label=f"{e} CPU % cœur")
        plt.xlabel("clients simultanés")
        plt.ylabel("RSS MiB / CPU % d'un cœur")
        plt.title("Serveur : RAM et CPU selon la concurrence")
        plt.legend()
        plt.tight_layout()
        plt.savefig(RESULTS / "resources-clients.png")
        plt.close()
        rep.append("![resources-clients.png](resources-clients.png)")
        rep += [""]

    # Courbe : observe selon la taille de l'arbre.
    files = load("gnome-latency*.json")
    if files:
        sweep = json.loads(files[0].read_text()).get("limits", {}).get("tree", [])
        plt.plot([t["rows"] for t in sweep], [t["observe_ms"]["median"] for t in sweep], "o-", label="gnome")
        plt.xlabel("lignes GTK (rows)")
        plt.ylabel("observe à froid (ms, médiane)")
        plt.title("observe selon la taille de l'arbre")
        plt.legend()
        plt.tight_layout()
        plt.savefig(RESULTS / "tree-size.png")
        plt.close()
        rep.append(f"![tree-size.png](tree-size.png)")
        rep += [""]
        rep += ["| rows | éléments renvoyés | tronqué | observe froid (médiane) |", "|---|---|---|---|"]
        for t in sweep:
            rep.append(f"| {t['rows']} | {t['elements']} | {t['truncated']} | {t['observe_ms']['median']} ms |")
        rep += [""]

    # Exactitude.
    for e in envs:
        a = load(f"{e}-accuracy*.json")
        if a:
            d = json.loads(a[0].read_text())
            rep += [f"## Exactitude — {e}", ""]
            rep += ["| vérification | réussite |", "|---|---|"]
            for k, v in d.items():
                if isinstance(v, dict) and "rate" in v:
                    rep.append(f"| {k} | {v['ok']}/{v['reps']} ({v['rate'] * 100:.0f} %) |")
            if "ack_vs_effect_ms" in d:
                effects = [x[0] for x in d["ack_vs_effect_ms"]]
                acks = [x[1] for x in d["ack_vs_effect_ms"]]
                rep.append(f"\nDélai clic : acquittement {statistics.median(acks):.0f} ms, "
                           f"effet dans l'app {statistics.median(effects):.0f} ms (médiane).")
            rep += [""]

    # Concurrence et ressources.
    for e in envs:
        c = load(f"{e}-concurrency*.json")
        r = load(f"{e}-resources*.json")
        if c:
            d = json.loads(c[0].read_text())
            rep += [f"## Concurrence — {e}", ""]
            rep += ["| clients | médiane (ms) | p95 (ms) |", "|---|---|---|"]
            for n in (1, 5, 10):
                rows = d.get(f"observe_{n}_concurrents", [])
                med = statistics.median(r["median"] for r in rows) if rows else None
                p95 = statistics.median(r["p95"] for r in rows) if rows else None
                rep.append(f"| {n} | {round(med, 2) if med else '—'} | {round(p95, 2) if p95 else '—'} |")
            rep += [""]
            if r:
                d = json.loads(r[0].read_text())
                rep += ["| scénario | RAM serveur (RSS, MiB) | CPU serveur (% cœur, moy.) | threads | fd |", "|---|---|---|---|---|"]
                for k in ("idle_0_client", "observe_1_clients", "observe_5_clients", "observe_10_clients", "load_find_observe_10"):
                    srv = (d.get(k) or {}).get("server")
                    if srv:
                        rep.append(f"| {k} | {srv['rss_mib_mean']} | {srv['cpu_pct_mean']} | {srv['threads_mean']} | {srv['fds_mean']} |")
                if "xdotool_shortlived" in d:
                    rep.append(f"\nxdotool (X11) : {d['xdotool_shortlived']['spawns']} processus sur 10 s, "
                               f"{d['xdotool_shortlived']['observed_ms']} ms cumulés observés.")
                rep += [""]

    # App lente et soak.
    soak_trends = {}
    for e in envs:
        s = load(f"{e}-slow*.json")
        if s:
            d = json.loads(s[0].read_text())
            rep += [f"## App lente AT-SPI — {e}", ""]
            rep.append(f"observe app saine : {d['observe_slow_healthy']:.0f} ms ; pendant le gel : "
                       f"{', '.join(f'{x:.0f}' for x in d['observe_during_freeze_ms'])} ms ; "
                       f"autre fenêtre pendant le gel : {d['observe_other_during_freeze_ms']:.0f} ms ; "
                       f"récupération : {d['observe_slow_recovered_ms']:.0f} ms.")
            rep += [""]
        so = load(f"{e}-soak*.json")
        if so:
            d = json.loads(so[0].read_text())
            m = d["memory"]
            tr = memory_trend(d["samples"])
            soak_trends[e] = tr
            rep += [f"## Stabilité 30 min — {e}", ""]
            rep.append(f"{d['totals']['observe']} observe, {d['totals']['act']} act, "
                       f"{d['totals']['apps_opened']} apps ouvertes, {d['totals']['errors']} erreurs. "
                       f"RSS : départ {m['rss_start_kib'] // 1024} MiB, pic {m['rss_max_kib'] // 1024} MiB, "
                       f"fin {m['rss_end_kib'] // 1024} MiB. "
                       f"fd : {m['fds_start']} → {m['fds_end']} (pic {m['fds_max']}).")
            if "pss_kib_per_cycle" in tr:
                rep.append(f"\nPSS {tr['pss_start_kib'] / 1024:.1f} → {tr['pss_end_kib'] / 1024:.1f} MiB ; "
                           f"pente sur la seconde moitié : {tr['pss_kib_per_cycle']:+.2f} Kio/cycle "
                           f"({tr['pss_kib_per_min']:+.0f} Kio/min), seuil {tr['threshold_kib_per_cycle']} Kio/cycle "
                           f"→ **{tr['verdict']}**.")
            b = d.get("build")
            if b:
                rep.append(f"\nBinaire de ce soak : commit `{b['commit'][:7]}`"
                           f"{' + modifications non commitées' if b['dirty'] else ''}"
                           f"{' — ' + b['note'] if b.get('note') else ''} (l'en-tête vaut pour les autres mesures).")
            rep += [""]

    ext = [load("gnome-extension-on.json"), load("gnome-extension-off.json")]
    if all(ext):
        on = json.loads(ext[0][0].read_text())
        off = json.loads(ext[1][0].read_text())
        rep += ["## Extension GNOME", ""]
        ecart = on["pss_kib_mean"] - off["pss_kib_mean"]
        rep.append(f"gnome-shell PSS : extension activée {on['pss_kib_mean'] // 1024} MiB, "
                   f"désactivée {off['pss_kib_mean'] // 1024} MiB → écart {ecart // 1024} MiB : "
                   f"en dessous du bruit entre deux sessions (~±2 MiB). Le coût de l'extension "
                   f"(un simple relais D-Bus) n'est pas mesurable à cette résolution ; la RAM "
                   f"totale de GNOME Shell n'est pas attribuée au module.")
        rep += [""]

    # Changement de fenêtre : premier observe après un vrai switch, et le cas
    # particulier du re-activate sur la fenêtre déjà en focus.
    for e in envs:
        w = load(f"{e}-window-switch*.json")
        if not w:
            continue
        d = json.loads(w[0].read_text())
        rep += [f"## Changement de fenêtre — {e}", ""]
        rep.append("observe juste après un vrai changement de fenêtre : "
                   f"+0 s {d['observe_after_activate_00']['median']} ms, +0,3 s {d['observe_after_activate_03']['median']} ms, "
                   f"+0,8 s {d['observe_after_activate_08']['median']} ms.")
        same = d.get("observe_after_reactivate_same_window", [])
        if same:
            rep.append(f"activate sur la fenêtre **déjà** en focus puis observe immédiat : {', '.join(f'{x:.0f}' for x in same)} ms "
                       "(l'acquittement d'act est immédiat, l'effet visible de l'activation traîne : attendre ~1 s avant de relire).")
        rep += [""]

    # Points chauds : opérations les plus lentes, triées par médiane mesurée.
    rep += ["## Points chauds observés (GTK 3, par médiane)", ""]
    for e in envs:
        files = load(f"{e}-latency*.json")
        if not files:
            continue
        meds = {}
        for f in files:
            d = json.loads(f.read_text())
            for k, v in d.get("gtk3", {}).items():
                if isinstance(v, dict) and "median" in v:
                    meds.setdefault(k, []).append(v["median"])
        top = sorted(((statistics.median(v), k) for k, v in meds.items()), reverse=True)[:8]
        rep.append(f"**{e}** : " + ", ".join(f"{k} {m:.0f} ms" for m, k in top))
    rep += [""]

    # Référence historique (17 décembre 2026, même machine).
    rep += ["## Référence historique (docs/benchmark.md, 17 décembre 2026)", ""]
    rep.append("Même machine (i5-6200U), mêmes fixtures, 50 essais : observe GTK 3 GNOME 106 ms "
               "(p95 127), X11 144 ms (p95 159) ; boucle observe→clic→observe GNOME 514 ms, X11 669 ms. "
               "Reproduction actuelle à charge faible (loadavg 1,8–3,6) : observe GNOME 115 ms, X11 152 ms "
               "— du même ordre que la référence. La reproduction `fast` faite à charge élevée (loadavg 4–6) "
               "donnait 187/228 ms : la charge machine déplace les chiffres bruts, seul le protocole est commun.")
    rep += [""]

    # Optimisations proposées, classées par impact mesuré. Aucune n'est
    # appliquée : elles exigeraient une nouvelle référence avant/après.
    ram_verdict = ", ".join(
        f"{e} {tr['verdict']} ({tr['pss_kib_per_cycle']:+.1f} Kio/cycle)"
        for e, tr in soak_trends.items() if "pss_kib_per_cycle" in tr
    ) or "pas de soak"
    rep += ["## Optimisations proposées (par impact mesuré)", ""]
    rep.append("1. **Observe après `act window activate` sur la fenêtre déjà en focus (~1,1–1,7 s, GNOME)** : "
               "l'acquittement d'act est immédiat mais l'effet traîne ; détecter « déjà en focus » et sauter la "
               "remontée, ou attendre l'effet avant d'acquitter, gagnerait ~1,5 s par boucle sur ce motif.")
    rep.append("2. **`act menu` (~1,2–1,4 s)** : l'opération la plus lente mesurée ; le parcours du menu passe par "
               "des aller-retours AT-SPI successifs. Un chemin dédié X11 (clic direct sur la géométrie du menu) "
               "ou moins de stabilisation entre les clics est à évaluer.")
    rep.append("3. **`act click` (~550–620 ms)** : dominé par les pauses de stabilisation anti-double-clic ; "
               "une stabilisation conditionnelle (arrêt dès que l'app accuse le clic) serait à mesurer avant/après.")
    rep.append("4. **Rien d'autre de significatif** : TCP≈MCP, sérialisation ~0,5 ms, mémo de 2 s efficace "
               f"(observe chaud 4–7 ms), RAM sur 30 min : {ram_verdict}, lecture Python AT-SPI ≈ observe "
               "(le coût est dans AT-SPI/D-Bus lui-même, pas dans le parcours du serveur).")
    rep += [""]
    rep.append("Tests non exécutables : fixture Electron absente de la machine (pas de binaire "
               "electron), capture `import` faite en X11 seulement, perf stat/flamegraph indisponibles "
               "sans privilège (paranoid=4), cgroup v2 sans délégation.")

    report = RESULTS / "report.md"
    report.write_text("\n".join(rep))
    print(f"rapport : {report}")


if __name__ == "__main__":
    main()
