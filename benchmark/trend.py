"""Tendance mémoire d'un soak : pente de la PSS sur la seconde moitié.

Comparer la fin au pic ne voit pas une fuite qui monte sans arrêt (la fin
EST le pic). On ajuste donc une droite (moindres carrés) sur la seconde
moitié des relevés, après la chauffe des caches. Une fuite y reste une
pente positive ; un serveur sain y est plat.

Seuil mesuré : la fuite du marker X11 donnait 6 à 8,4 Kio/cycle, les
scénarios sains -8 à +1,3 Kio/cycle (le haut sur des tests de 6 min).
"""

LEAK_KIB_PER_CYCLE = 2.0


def _slope(xs, ys):
    n = len(xs)
    mx, my = sum(xs) / n, sum(ys) / n
    den = sum((x - mx) ** 2 for x in xs)
    return sum((x - mx) * (y - my) for x, y in zip(xs, ys)) / den if den else 0.0


def memory_trend(samples):
    s = [x for x in samples if x]
    half = s[len(s) // 2:]
    if len(half) < 10:
        return {"verdict": "trop court", "samples": len(s)}
    pss = [x["pss_kib"] for x in half]
    per_cycle = _slope(list(range(len(half))), pss)
    per_min = _slope([x["t"] for x in half], pss) * 60
    fds_growth = half[-1]["fds"] - half[0]["fds"]
    leak = per_cycle > LEAK_KIB_PER_CYCLE or fds_growth > 0
    return {
        "pss_kib_per_cycle": round(per_cycle, 2),
        "pss_kib_per_min": round(per_min, 1),
        "pss_start_kib": s[0]["pss_kib"],
        "pss_end_kib": s[-1]["pss_kib"],
        "fds_growth_second_half": fds_growth,
        "threshold_kib_per_cycle": LEAK_KIB_PER_CYCLE,
        "verdict": "fuite" if leak else "stable",
    }
