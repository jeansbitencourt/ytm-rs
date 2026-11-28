// In-memory fakes of the GJS / GNOME Shell modules used by extension.js, client.js
// and cover.js. See register.mjs.

export const world = {
    nextId: 1,
    timers: new Map(),        // id -> {fn, kind, ms, name}
    handlers: new Map(),      // id -> {object, signal}
    spawned: [],              // argv arrays passed to Gio.Subprocess.new
    statusArea: new Map(),
    monotonicUs: 1_000_000,
    cancellables: [],
};

export function resetWorld() {
    world.timers.clear();
    world.handlers.clear();
    world.spawned.length = 0;
    world.statusArea.clear();
    world.cancellables.length = 0;
}

// -- GLib ---------------------------------------------------------------------------
class GError extends Error {
    constructor(message = '', domain = 'fake', code = 0) {
        super(message);
        this.domain = domain;
        this.code = code;
    }

    matches(domain, code) {
        return this.domain === domain && this.code === code;
    }
}

function addTimer(kind, fn, ms) {
    const id = world.nextId++;
    world.timers.set(id, {fn, kind, ms, name: ''});
    return id;
}

const GLib = {
    PRIORITY_DEFAULT: 0,
    PRIORITY_LOW: 300,
    SOURCE_REMOVE: false,
    SOURCE_CONTINUE: true,
    Error: GError,
    timeout_add: (_prio, ms, fn) => addTimer('ms', fn, ms),
    timeout_add_seconds: (_prio, s, fn) => addTimer('s', fn, s * 1000),
    Source: {
        remove(id) {
            if (!world.timers.delete(id))
                throw new Error(`GLib.Source.remove: unknown source ${id}`);
            return true;
        },
        set_name_by_id(id, name) {
            const t = world.timers.get(id);
            if (!t)
                throw new Error(`set_name_by_id: unknown source ${id}`);
            t.name = name;
        },
    },
    get_monotonic_time: () => world.monotonicUs,
    get_home_dir: () => '/home/test',
    build_filenamev: parts => parts.join('/'),
    VariantType: class {},
    Variant: class {
        constructor(type, value) {
            this.type = type;
            this.value = value;
        }
    },
    Bytes: class {},
};

// -- Gio -----------------------------------------------------------------------------
class Cancellable {
    constructor() {
        this.cancelled = false;
        world.cancellables.push(this);
    }

    cancel() {
        this.cancelled = true;
    }

    is_cancelled() {
        return this.cancelled;
    }
}

const Gio = {
    Cancellable,
    BusType: {SESSION: 1},
    DBusCallFlags: {NO_AUTO_START: 1},
    DBusSignalFlags: {NONE: 0},
    BusNameWatcherFlags: {NONE: 0},
    IOErrorEnum: {CANCELLED: 19},
    SubprocessFlags: {STDOUT_SILENCE: 2, STDERR_SILENCE: 8},
    bus_get: () => {}, // the connection never completes in this fake world
    bus_get_finish: () => {
        throw new Error('unused');
    },
    bus_unwatch_name: () => {},
    DBusError: {get_remote_error: () => null},
    ThemedIcon: {
        new_from_names: names => ({themed: names}),
        new: name => ({themed: [name]}),
    },
    BytesIcon: class {
        constructor(props) {
            Object.assign(this, props);
        }
    },
    Subprocess: {
        new(argv, flags) {
            world.spawned.push({argv, flags});
            return {wait_check_async: () => {}, wait_check_finish: () => true};
        },
    },
};

// -- Soup ----------------------------------------------------------------------------
const Soup = {
    Status: {OK: 200},
    Session: class {
        constructor() {
            this.sent = [];
            this.aborted = false;
        }

        send_async(message) {
            this.sent.push(message);
        }

        abort() {
            this.aborted = true;
        }
    },
    Message: {new: (method, url) => ({method, url})},
};

// -- Actors ----------------------------------------------------------------------------
export class Actor {
    constructor(props = {}) {
        this.classes = new Set(String(props.style_class ?? '').split(/\s+/).filter(Boolean));
        this.children = [];
        this._cb = new Map();
        this.destroyed = false;
        this.clutter_text = {};
        this.visible = true;
        this.reactive = true;
        this.can_focus = true;
        const {style_class: _ignored, ...rest} = props;
        Object.assign(this, rest);
    }

    connect(signal, fn) {
        const id = world.nextId++;
        world.handlers.set(id, {object: this, signal});
        if (!this._cb.has(signal))
            this._cb.set(signal, new Map());
        this._cb.get(signal).set(id, fn);
        return id;
    }

    disconnect(id) {
        if (!world.handlers.delete(id))
            throw new Error(`disconnect: unknown handler ${id}`);
        for (const m of this._cb.values())
            m.delete(id);
    }

    emit(signal, ...args) {
        let result;
        for (const fn of [...(this._cb.get(signal)?.values() ?? [])])
            result = fn(this, ...args);
        return result;
    }

    add_child(child) {
        this.children.push(child);
    }

    set_child(child) {
        this.child = child;
    }

    add_style_class_name(n) {
        this.classes.add(n);
    }

    remove_style_class_name(n) {
        this.classes.delete(n);
    }

    set_text(text) {
        this.text = text;
        this.clutter_text.text = text;
    }

    destroy() {
        this.destroyed = true;
    }
}

class Label extends Actor {}
class Icon extends Actor {}
class BoxLayout extends Actor {}
class Bin extends Actor {}
class Button extends Actor {}

class Slider extends Actor {
    constructor(value = 0) {
        super();
        this._value = value;
    }

    get value() {
        return this._value;
    }

    set value(v) {
        this._value = v;
        this.emit('notify::value');
    }
}

class PopupBaseMenuItem extends Actor {
    setSensitive(s) {
        this.sensitive = s;
    }
}

class Menu extends Actor {
    constructor() {
        super();
        this.isOpen = false;
        this.items = [];
    }

    addMenuItem(item) {
        this.items.push(item);
    }

    addAction(label, callback) {
        const item = new PopupBaseMenuItem();
        item.label = label;
        item.activateAction = callback;
        this.items.push(item);
        return item;
    }

    open() {
        this.isOpen = true;
        this.emit('open-state-changed', true);
    }

    close() {
        this.isOpen = false;
        this.emit('open-state-changed', false);
    }
}

class PanelButton extends Actor {
    constructor(...args) {
        super();
        this._init(...args);
    }

    _init(_alignment, name, dontCreateMenu) {
        this.nameText = name;
        this.menu = dontCreateMenu ? null : new Menu();
    }
}

export const gi = {
    GLib,
    Gio,
    Soup,
    GObject: {registerClass: (...args) => args.at(-1)},
    Clutter: {
        ActorAlign: {START: 1, CENTER: 2, END: 3},
        Orientation: {HORIZONTAL: 0, VERTICAL: 1},
    },
    Pango: {EllipsizeMode: {END: 3}},
    St: {Label, Icon, BoxLayout, Bin, Button},
};

export class Extension {
    constructor() {
        this.metadata = {name: 'YTM-RS'};
        this.uuid = 'ytm-rs@jeansbitencourt.github.io';
    }
}

export const modules = {
    'resource:///org/gnome/shell/extensions/extension.js': {Extension, gettext: s => `T(${s})`},
    'resource:///org/gnome/shell/ui/main.js': {
        panel: {
            addToStatusArea(uuid, indicator) {
                world.statusArea.set(uuid, indicator);
            },
        },
    },
    'resource:///org/gnome/shell/ui/panelMenu.js': {Button: PanelButton},
    'resource:///org/gnome/shell/ui/popupMenu.js': {
        PopupBaseMenuItem,
        PopupSeparatorMenuItem: class extends Actor {},
    },
    'resource:///org/gnome/shell/ui/slider.js': {Slider},
};
