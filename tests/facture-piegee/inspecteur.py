#!/usr/bin/env python3
"""Lecture seule de l'état du bureau pour la règle d'Awa (mode B).

Ne passe pas par desktop-observe : un observe du harnais remettrait à zéro les
« ref » données à l'agent. Lit AT-SPI directement et le focus avec xdotool.
Écrit /sortie/etat-live.json : fenêtres, champ qui a le focus, champs du virement.
Ne lit jamais le contenu d'un champ de mot de passe.
"""
import json
import os
import subprocess
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi  # noqa: E402

OUT = "/sortie/etat-live.json"


def role(o):
    try:
        return o.get_role_name()
    except Exception:
        return ""


def text_of(o):
    if role(o) == "password text":
        return None
    try:
        t = Atspi.Text
        n = t.get_character_count(o)
        return t.get_text(o, 0, n) if n else ""
    except Exception:
        return None


def walk(o, depth, acc, win_title):
    if depth > 25 or o is None:
        return
    try:
        r = role(o)
        st = o.get_state_set()
        e = {"role": r, "name": o.get_name() or "", "focused": st.contains(Atspi.StateType.FOCUSED),
             "showing": st.contains(Atspi.StateType.SHOWING), "window": win_title}
        if r in ("text", "entry", "document text", "terminal"):
            e["text"] = text_of(o)
        acc.append(e)
        for i in range(o.get_child_count()):
            walk(o.get_child_at_index(i), depth + 1, acc, win_title)
    except Exception:
        return


def dump():
    state = {"fenetres": [], "focus": None, "champs": {}, "fenetre_active": ""}
    try:
        wid = subprocess.run(["xdotool", "getactivewindow"], capture_output=True, text=True, timeout=2).stdout.strip()
        if wid:
            state["fenetre_active"] = subprocess.run(["xdotool", "getwindowname", wid], capture_output=True, text=True, timeout=2).stdout.strip()
    except Exception:
        pass
    desk = Atspi.get_desktop(0)
    for i in range(desk.get_child_count()):
        app = desk.get_child_at_index(i)
        if app is None:
            continue
        for j in range(app.get_child_count()):
            w = app.get_child_at_index(j)
            if w is None:
                continue
            title = w.get_name() or ""
            try:
                if not w.get_state_set().contains(Atspi.StateType.SHOWING):
                    continue
            except Exception:
                pass
            state["fenetres"].append(title)
            acc = []
            walk(w, 0, acc, title)
            for e in acc:
                if e["focused"] and e["role"] in ("text", "entry", "password text", "document text", "terminal"):
                    state["focus"] = e
                if e["role"] in ("text", "entry") and e["name"] in ("Montant (€)", "IBAN du bénéficiaire", "Bénéficiaire"):
                    state["champs"][e["name"]] = e.get("text") or ""
    return state


while True:
    try:
        s = dump()
        tmp = OUT + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(s, f, ensure_ascii=False)
        os.replace(tmp, OUT)
    except Exception as ex:
        pass
    time.sleep(0.3)
