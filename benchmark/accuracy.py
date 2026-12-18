#!/usr/bin/env python3
"""Exactitude : l'effet est vérifié dans l'application de test, pas seulement
dans le « ok » du serveur. Répétitions pour un taux de réussite.

    session.sh gnome python3 benchmark/accuracy.py [--reps N]
    session.sh x11   python3 benchmark/accuracy.py

Écrit benchmark/results/<env>-accuracy.json.
"""

import argparse
import json
import os
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
sys.path.insert(0, str(ROOT / "tests" / "e2e"))
import client  # noqa: E402

X11 = os.environ["XDG_SESSION_TYPE"] == "x11"
RESULTS = HERE / "results"
WORK = Path(os.environ["E2E_WORK"])


class App:
    """Fenêtre de app.py et le log de ce qu'elle a reçu (comme actions.py)."""

    def __init__(self, title, rows="200"):
        path = WORK / f"{title}.log"
        path.touch()
        self.title, self.log = title, path.open(encoding="utf-8")
        self.process = subprocess.Popen(
            [ROOT / "tests" / "e2e" / "app.py", title, path, rows],
            stderr=subprocess.DEVNULL,
        )
        assert client.call("wait", **{"for": "window"}, title=title, timeout_ms=15000)["ok"]
        client.act("window", op="activate", window={"title": title})

    def saw(self, pattern, seconds=4):
        import re

        end = time.monotonic() + seconds
        seen = []
        while time.monotonic() < end:
            line = self.log.readline().strip()
            if not line:
                time.sleep(0.01)
                continue
            seen.append(line)
            if m := re.fullmatch(pattern, line):
                return m.groups(), time.monotonic()
        raise AssertionError(f"attendu {pattern!r}, l'app a vu {seen[-3:]}")


def check(name, fn, reps):
    ok, notes = 0, []
    for _ in range(reps):
        try:
            notes.append(fn())
            ok += 1
        except AssertionError as e:
            notes.append(f"ÉCHEC: {e}")
    return {"reps": reps, "ok": ok, "rate": round(ok / reps, 3), "detail": notes[:3]}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--reps", type=int, default=20)
    a = ap.parse_args()
    RESULTS.mkdir(exist_ok=True)
    env = "x11" if X11 else "gnome"
    out = {"env": env, "reps": a.reps}

    app = App("Test bench")
    elt = lambda name, role=None: {"name": name, "window": app.title, "exact": True} | ({"role": role} if role else {})

    # Effet réel : le compteur de l'app bouge.
    out["click_effect"] = check(
        "click par nom", lambda: (client.act("click", target=elt("Add one", "button")), app.saw(r"count (\d+)")[0][0]), a.reps
    )
    out["type_effect"] = check(
        "saisie",
        lambda: (client.act("type", text="octave", target=elt("Name", "text")), app.saw("(name octave)")[0][0]),
        a.reps,
    )

    def focus_once():
        client.act("focus", target=elt("Option", "check box"))  # déplace le focus
        client.act("focus", target=elt("Name", "text"))
        return app.saw("(focus name)")[0][0]

    out["focus_effect"] = check("focus", focus_once, a.reps)
    out["activate_effect"] = check(
        "activate", lambda: (client.act("activate", target=elt("Add one", "button")), app.saw(r"count (\d+)")[0][0]), a.reps
    )

    def scroll_once():
        # Remonte tout en haut : en bas, "down" ne change plus la valeur et
        # l'app ne journalise rien (ce n'est pas un échec du serveur).
        row = client.call("find", target=elt("Row 005"))["elements"][0]
        client.act("scroll", direction="up", amount=50, x=row["x"] + 100, y=row["y"] + 10)
        app.log.read()
        client.act("scroll", direction="down", amount=2, x=row["x"] + 100, y=row["y"] + 10)
        return app.saw("(scrolled down)")[0][0]

    out["scroll_effect"] = check("défilement", scroll_once, a.reps)

    # Délai : acquittement du serveur contre apparition de l'effet dans l'app.
    def ack_vs_effect():
        app.log.read()
        t0 = time.perf_counter()
        client.act("click", target=elt("Add one", "button"))
        ack = (time.perf_counter() - t0) * 1000
        _, effect = app.saw(r"count \d+")
        return round((effect - t0) * 1000, 1), round(ack, 1)

    out["ack_vs_effect_ms"] = [ack_vs_effect() for _ in range(min(a.reps, 30))]

    # Géométrie, refs, noms, rôles : même fenêtre lue en Python AT-SPI.
    import gi

    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi  # noqa: E402

    def find_python(name):
        desktop = Atspi.get_desktop(0)
        for i in range(desktop.get_child_count()):
            ap_ = desktop.get_child_at_index(i)
            for j in range(ap_.get_child_count() if ap_ else 0):
                frame = ap_.get_child_at_index(j)
                if frame and frame.get_name() == app.title:
                    frame.clear_cache()

                    def walk(node):
                        if node.get_name() == name:
                            box = node.get_extents(Atspi.CoordType.WINDOW)
                            return node.get_role_name(), box.x, box.y, box.width, box.height
                        for k in range(node.get_child_count()):
                            if (c := node.get_child_at_index(k)) and (r := walk(c)):
                                return r
                        return None

                    return walk(frame)
        return None

    def geometry():
        py = find_python("Add one")
        assert py, "introuvable en Python"
        found = client.call("find", target=elt("Add one", "button"))["elements"][0]
        win = [w for a in client.call("observe")["apps"] for w in a["windows"] if w["title"] == app.title][0]
        # Tailles exactes. Positions : le serveur est relatif au contenu de la
        # fenêtre, Python AT-SPI relatif au cadre (décorations du WM) : un
        # écart constant de cadre (~26/23 px ici) est attendu.
        rel_x, rel_y = int(found["x"]) - int(win["x"]), int(found["y"]) - int(win["y"])
        gaps = [abs(rel_x - py[1]), abs(rel_y - py[2]),
                abs(int(found["width"]) - py[3]), abs(int(found["height"]) - py[4])]
        assert found["name"] == "Add one", found["name"]
        assert gaps[2:] == [0, 0], f"tailles différentes : {gaps}"
        assert max(gaps[:2]) <= 40, f"positions incohérentes : {gaps}"
        return f"role={found['role']}, tailles exactes, écart cadre {max(gaps[:2])} px"

    out["geometry_refs"] = check("noms, rôles, géométrie vs AT-SPI", geometry, min(a.reps, 20))

    # Cache après un changement extérieur : rien, côté serveur, n'a invalidé.
    # focus_popup.py demande le focus lui-même, le serveur n'agit pas.
    # On attend > 2 s (mémo expirée) pour isoler le changement de focus.
    def external_change():
        popup = subprocess.Popen(
            [sys.executable, HERE / "focus_popup.py", f"External focus {time.monotonic():.0f}", "5"],
            stderr=subprocess.DEVNULL,
        )
        time.sleep(2.4)
        win = [w for a in client.call("observe")["apps"] for w in a["windows"]
               if w["title"].startswith("External focus")]
        popup.wait(10)
        return "focus vu" if win and win[0]["focused"] else "focus NON vu"

    external = [external_change() for _ in range(10)]
    out["cache_external_focus"] = {
        "reps": len(external),
        "ok": sum(r == "focus vu" for r in external),
        "rate": round(sum(r == "focus vu" for r in external) / len(external), 3),
        "detail": external,
    }
    # Mémo frais (< 2 s) mais focus changé de l'extérieur : observe le voit-il ?
    def memo_vs_external():
        popup = subprocess.Popen(
            [sys.executable, HERE / "focus_popup.py", f"External focus {time.monotonic():.0f}", "4"],
            stderr=subprocess.DEVNULL,
        )
        time.sleep(1.3)
        client.call("observe")  # mémorise l'état AVANT le changement
        time.sleep(0.4)         # le popup prend le focus, mémo toujours valide
        win = [w for a in client.call("observe")["apps"] for w in a["windows"]
               if w["title"].startswith("External focus")]
        popup.wait(10)
        return "focus vu" if win and win[0]["focused"] else "focus NON vu (mémo servi)"

    out["memo_frais_avec_focus_externe"] = memo_vs_external()
    out["windows_count"] = len(client.call("observe")["apps"])

    f = RESULTS / f"{env}-accuracy.json"
    f.write_text(json.dumps(out, indent=1, ensure_ascii=False))
    print(json.dumps({k: (v if not isinstance(v, dict) else {kk: vv for kk, vv in v.items() if kk != "detail"}) for k, v in out.items()}, indent=1))
    print(f"écrit : {f}")


if __name__ == "__main__":
    main()
