#!/usr/bin/env python3
"""GTK 3 window with one of each widget. It writes what it receives to a log,
so the tests check what the app saw, not what the server says it did.

    app.py TITLE LOG_FILE [ROWS]
"""

import sys

import gi

gi.require_version("Gdk", "3.0")
gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, Gtk  # noqa: E402

TITLE, LOG = sys.argv[1], open(sys.argv[2], "a", buffering=1, encoding="utf-8")
ROWS = int(sys.argv[3]) if len(sys.argv) > 3 else 200
CLICKS = {"button-press": "press", "2button-press": "double", "3button-press": "triple"}


def log(*words):
    print(*words, file=LOG)


def named(widget, name):
    widget.get_accessible().set_name(name)
    return widget


def mods(event):
    held = {"ctrl": Gdk.ModifierType.CONTROL_MASK, "shift": Gdk.ModifierType.SHIFT_MASK}
    return "+".join(name for name, mask in held.items() if event.state & mask) or "none"


def menu_bar():
    def item(label, *children):
        it = Gtk.MenuItem(label=label)
        if children:
            menu = Gtk.Menu()
            for child in children:
                menu.append(child)
            it.set_submenu(menu)
        else:
            it.connect("activate", lambda _: log("menu", label))
        return it

    bar = Gtk.MenuBar()
    bar.append(item("File", item("Save As..."), item("Export", item("PDF"))))
    return bar


def counter():
    box, label, total = Gtk.Box(spacing=8), Gtk.Label(label="Count: 0"), [0]

    def add(_):
        total[0] += 1
        label.set_text(f"Count: {total[0]}")
        log("count", total[0])

    button = Gtk.Button(label="Add one")
    button.connect("clicked", add)
    box.add(button)
    box.add(label)
    return box


def fields():
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
    entry = named(Gtk.Entry(), "Name")
    entry.connect("changed", lambda e: log("name", e.get_text()))
    entry.connect("focus-in-event", lambda *_: log("focus name"))
    notes = named(Gtk.TextView(), "Notes")
    notes.set_size_request(-1, 70)
    text = notes.get_buffer()
    text.set_text("first line\nsecond line")

    def marked(buffer, _where, mark):
        if bounds := buffer.get_selection_bounds():
            log("selected", buffer.get_text(*bounds, False))
        elif mark.get_name() == "insert":
            log("caret", buffer.get_property("cursor-position"))

    text.connect("mark-set", marked)
    option = Gtk.CheckButton(label="Option")
    option.connect("toggled", lambda c: log("option", c.get_active()))
    volume = named(Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 0, 100, 1), "Volume")
    volume.connect("value-changed", lambda s: log("volume", int(s.get_value())))
    color = named(Gtk.ComboBoxText(), "Color")
    for name in ("Red", "Green", "Blue"):
        color.append_text(name)
    color.connect("changed", lambda c: log("color", c.get_active_text()))
    for widget in (entry, notes, option, volume, color):
        box.add(widget)
    return box


def pad():
    """A wide button that reports raw mouse events, with their position."""
    b = Gtk.Button(label="Pad")
    b.set_size_request(380, 130)
    b.add_events(Gdk.EventMask.POINTER_MOTION_MASK)

    def press(_, e):
        log(CLICKS[e.type.value_nick], e.button, f"at {int(e.x)},{int(e.y)}", "mods", mods(e), "time", e.time)

    b.connect("button-press-event", press)
    b.connect("button-release-event", lambda _, e: log("release", e.button, f"at {int(e.x)},{int(e.y)}", "time", e.time))
    b.connect("motion-notify-event", lambda _, e: log(f"motion {int(e.x)},{int(e.y)}"))
    return b


def drag_and_drop():
    box, source, target = Gtk.Box(spacing=120), Gtk.Button(label="Parcel"), Gtk.Button(label="Mailbox")
    source.drag_source_set(Gdk.ModifierType.BUTTON1_MASK, [], Gdk.DragAction.COPY)
    source.drag_source_add_text_targets()
    source.connect("drag-data-get", lambda _w, _c, data, _i, _t: data.set_text("parcel", -1))
    target.drag_dest_set(Gtk.DestDefaults.ALL, [], Gdk.DragAction.COPY)
    target.drag_dest_add_text_targets()
    target.connect("drag-data-received", lambda _w, _c, _x, _y, data, _i, _t: log("dropped", data.get_text()))
    box.add(source)
    box.add(target)
    return box


def log_scrolling(adjustment, back, forth):
    last = [0]

    def moved(a):
        log("scrolled", forth if a.get_value() > last[0] else back)
        last[0] = a.get_value()

    adjustment.connect("value-changed", moved)


def rows():
    store = Gtk.ListStore(str)
    for i in range(1, ROWS + 1):
        store.append([f"Row {i:03}"])
    view = Gtk.TreeView(model=store, headers_visible=False)
    column = Gtk.TreeViewColumn("Row", Gtk.CellRendererText(), text=0)
    column.set_min_width(700)  # wide enough to scroll sideways
    view.append_column(column)

    def chosen(selection):
        model, it = selection.get_selected()
        if it:
            log("row", model[it][0])

    view.get_selection().connect("changed", chosen)
    scrolled = Gtk.ScrolledWindow()
    log_scrolling(scrolled.get_vadjustment(), "up", "down")
    log_scrolling(scrolled.get_hadjustment(), "left", "right")
    scrolled.add(view)
    return scrolled


def tabs():
    book = Gtk.Notebook()
    for name in ("First", "Second"):
        book.append_page(Gtk.Label(label=f"{name} page"), Gtk.Label(label=name))
    book.connect("switch-page", lambda b, page, _n: log("tab", b.get_tab_label_text(page)))
    return book


def key(_, event):
    log("key", mods(event), Gdk.keyval_name(event.keyval))


window = Gtk.Window(title=TITLE)
window.set_default_size(840, 560)
left, right, columns, main = (Gtk.Box(orientation=o, spacing=8) for o in (1, 1, 0, 1))
for widget in (counter(), fields(), tabs()):
    left.add(widget)
for widget in (pad(), drag_and_drop()):
    right.add(widget)
right.pack_start(rows(), True, True, 0)
columns.pack_start(left, True, True, 0)
columns.pack_start(right, True, True, 0)
main.add(menu_bar())
main.pack_start(columns, True, True, 0)
window.add(main)
window.connect("key-press-event", key)
window.connect("destroy", Gtk.main_quit)
window.show_all()
Gtk.main()
