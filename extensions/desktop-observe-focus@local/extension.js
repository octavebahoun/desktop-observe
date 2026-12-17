import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const BUS_NAME = 'org.desktop_observe.Focus';
const OBJECT_PATH = '/org/desktop_observe/Focus';

const WINDOW_TYPES = [
    Meta.WindowType.NORMAL,
    Meta.WindowType.DIALOG,
    Meta.WindowType.MODAL_DIALOG,
];

const CORNERS_OFF_MS = 200;

const INTERFACE_XML = `
<node>
  <interface name="org.desktop_observe.Focus">
    <method name="GetFocusedWindow">
      <arg type="s" direction="out" name="app"/>
      <arg type="s" direction="out" name="title"/>
      <arg type="i" direction="out" name="pid"/>
      <arg type="b" direction="out" name="focused"/>
    </method>
    <method name="GetWindows">
      <arg type="a(tssiiiiibbiiii)" direction="out" name="windows"/>
    </method>
    <method name="ActivateWindow">
      <arg type="t" direction="in" name="id"/>
      <arg type="b" direction="out" name="found"/>
    </method>
    <method name="MovePointer">
      <arg type="i" direction="in" name="x"/>
      <arg type="i" direction="in" name="y"/>
    </method>
    <method name="Button">
      <arg type="u" direction="in" name="button"/>
      <arg type="b" direction="in" name="pressed"/>
    </method>
    <method name="Scroll">
      <arg type="u" direction="in" name="direction"/>
    </method>
    <method name="Key">
      <arg type="u" direction="in" name="keysym"/>
      <arg type="b" direction="in" name="pressed"/>
    </method>
    <method name="TypeText">
      <arg type="s" direction="in" name="text"/>
    </method>
    <signal name="FocusChanged">
      <arg type="s" name="app"/>
      <arg type="s" name="title"/>
      <arg type="i" name="pid"/>
    </signal>
  </interface>
</node>`;

class FocusService {
    constructor() {
        this._exported = Gio.DBusExportedObject.wrapJSObject(INTERFACE_XML, this);
        this._conn = null;
        this._busId = 0;
        this._cached = this._read();
    }

    _appOf(w) {
        let app = '';
        try {
            const info = Shell.AppSystem.get_default().lookup_app(w.get_wm_class());
            if (info)
                app = info.get_id();
        } catch (e) {
        }
        if (!app)
            app = w.get_wm_class() ?? '';
        return app;
    }

    _read() {
        const w = global.display.get_focus_window();
        if (!w)
            return ['', '', -1, false];
        return [this._appOf(w), w.get_title() ?? '', w.get_pid(), true];
    }

    _windowTuple(w) {
        const rect = w.get_frame_rect();
        // What the app itself draws: its own shadow, not GNOME's title bar.
        const client = w.frame_rect_to_client_rect(rect);
        const ws = w.get_workspace();
        return [
            w.get_id(),
            this._appOf(w),
            w.get_title() ?? '',
            w.get_pid(),
            rect.x, rect.y, rect.width, rect.height,
            w.minimized,
            w.has_focus(),
            ws ? ws.index() : -1,
            w.get_monitor(),
            client.x, client.y,
        ];
    }

    // Application windows only: no menus, tooltips, docks or desktop.
    _windows() {
        return global.get_window_actors()
            .map(a => a.get_meta_window())
            .filter(w => w && WINDOW_TYPES.includes(w.get_window_type()));
    }

    GetWindows() {
        return this._windows().map(w => this._windowTuple(w));
    }

    // Keyboard focus + front, on the window's workspace. False when the
    // window no longer exists.
    ActivateWindow(id) {
        const w = this._windows().find(win => win.get_id() === id);
        if (!w)
            return false;
        Main.activateWindow(w);
        return true;
    }

    // Input: virtual devices inside GNOME, so positions are the ones of
    // GetWindows and keysyms follow the user's keyboard layout. Timing
    // and gestures are the server's job.
    MovePointer(x, y) {
        // A jump starting near a hot corner is held back by its barrier
        // and opens the overview: take the barriers off meanwhile. The
        // input thread moves the pointer later, hence the delay.
        if (this._cornersId)
            GLib.source_remove(this._cornersId);
        else
            Main.layoutManager.hotCorners.forEach(c => c?.setBarrierSize(0));
        this._pointer.notify_absolute_motion(GLib.get_monotonic_time(), x, y);
        this._cornersId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, CORNERS_OFF_MS, () => {
            this._restoreCorners();
            return GLib.SOURCE_REMOVE;
        });
    }

    _restoreCorners() {
        this._cornersId = 0;
        for (const c of Main.layoutManager.hotCorners.filter(c => c)) {
            c.setBarrierSize(Main.layoutManager.panelBox.height);
            c._pressureBarrier._isTriggered = false; // its "left" event is lost
        }
    }

    Button(button, pressed) {
        this._pointer.notify_button(GLib.get_monotonic_time(), button,
            pressed ? Clutter.ButtonState.PRESSED : Clutter.ButtonState.RELEASED);
    }

    Scroll(direction) {
        this._pointer.notify_discrete_scroll(GLib.get_monotonic_time(),
            direction, Clutter.ScrollSource.WHEEL);
    }

    Key(keysym, pressed) {
        this._keyboard.notify_keyval(GLib.get_monotonic_time(), keysym,
            pressed ? Clutter.KeyState.PRESSED : Clutter.KeyState.RELEASED);
    }

    // Like GNOME's on-screen keyboard: any character through the input
    // method, else (X11 apps) key by key, limited to the layout.
    TypeText(text) {
        if (Main.inputMethod.currentFocus) {
            Main.inputMethod.commit(text);
            return;
        }
        for (const c of text) {
            const keysym = Clutter.unicode_to_keysym(c.codePointAt(0));
            this.Key(keysym, true);
            this.Key(keysym, false);
        }
    }

    _onFocus() {
        this._cached = this._read();
        const [app, title, pid] = this._cached;
        this._exported.emit_signal('FocusChanged',
            new GLib.Variant('(ssi)', [app, title, pid]));
    }

    GetFocusedWindow() {
        return this._cached;
    }

    start(display) {
        const seat = global.stage.context.get_backend().get_default_seat();
        this._pointer = seat.create_virtual_device(Clutter.InputDeviceType.POINTER_DEVICE);
        this._keyboard = seat.create_virtual_device(Clutter.InputDeviceType.KEYBOARD_DEVICE);
        this._conn = Gio.bus_get_sync(Gio.BusType.SESSION, null);
        this._busId = Gio.bus_own_name_on_connection(
            this._conn, BUS_NAME, Gio.BusNameOwnerFlags.NONE,
            conn => {
                this._exported.export(conn, OBJECT_PATH);
            },
            () => {});
        this._focusId = display.connect('focus-window', () => this._onFocus());
    }

    stop(display) {
        if (this._focusId)
            display.disconnect(this._focusId);
        this._focusId = 0;
        if (this._cornersId) {
            GLib.source_remove(this._cornersId);
            this._restoreCorners();
        }
        this._pointer = null;
        this._keyboard = null;
        if (this._conn) {
            this._exported.unexport();
            if (typeof Gio.bus_unown_name === 'function')
                Gio.bus_unown_name(this._busId);
            // Ne jamais fermer _conn : c'est la connexion D-Bus partagee de tout
            // GNOME Shell. La fermer au verrouillage laisse l'ecran noir.
            this._conn = null;
        }
    }
}

export default class DesktopObserveFocusExtension extends Extension {
    enable() {
        this._service = new FocusService();
        this._service.start(global.display);
    }

    disable() {
        this._service?.stop(global.display);
        this._service = null;
    }
}
