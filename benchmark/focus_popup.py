#!/usr/bin/env python3
"""Fenêtre qui demande le focus toute seule, sans passer par le serveur.
Sert à vérifier que observe voit un changement de focus extérieur (cache)."""

import sys
import time

import gi

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk  # noqa: E402

TITLE = sys.argv[1] if len(sys.argv) > 1 else "External focus"
HOLD = float(sys.argv[2]) if len(sys.argv) > 2 else 3.0

w = Gtk.Window(title=TITLE)
w.set_default_size(300, 120)
w.show_all()
time.sleep(0.8)
w.present()  # l'application elle-même : rien ne passe par desktop-observe
end = time.monotonic() + HOLD
while time.monotonic() < end:
    Gtk.main_iteration_do(False)
    time.sleep(0.05)
