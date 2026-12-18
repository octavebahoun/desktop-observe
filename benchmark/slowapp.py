#!/usr/bin/env python3
"""Application de test qui gèle 8 secondes : bloque la boucle principale.
Sert à mesurer le coût d'une app lente sur AT-SPI (délai de 1,5 s par appel
puis mise à l'écart, cf. ARCHITECTURE.md).

    slowapp.py TITLE LOG [SECONDS]
"""

import sys
import time

import gi

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk  # noqa: E402

TITLE, LOG = sys.argv[1], open(sys.argv[2], "a", buffering=1, encoding="utf-8")
FREEZE = float(sys.argv[3]) if len(sys.argv) > 3 else 8.0


def freeze(_):
    print("freeze start", flush=True, file=LOG)
    end = time.monotonic() + FREEZE
    while time.monotonic() < end:  # boucle principale bloquée : AT-SPI ne répond plus
        pass
    print("freeze end", flush=True, file=LOG)


w = Gtk.Window(title=TITLE)
w.set_default_size(400, 200)
box = Gtk.Box(spacing=8)
b = Gtk.Button(label="Freeze me")
b.connect("clicked", freeze)
label = Gtk.Label(label="ready")
box.add(b)
box.add(label)
w.add(box)
w.show_all()
Gtk.main()
