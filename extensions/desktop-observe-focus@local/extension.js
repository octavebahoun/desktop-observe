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
      <arg type="a(tssiiiiibbii)" direction="out" name="windows"/>
    </method>
    <method name="ActivateWindow">
      <arg type="t" direction="in" name="id"/>
      <arg type="b" direction="out" name="found"/>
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
