// The script API Mixxx gives controller mappings (`engine`, `midi` / `controller`, `console`,
// `ColorMapper`), built on rekordcraft's natives in `__n`. Behaviour follows Mixxx's
// ControllerScriptInterfaceLegacy, ControllerJSProxy and ColorMapper (GPL-2.0-or-later).
(function (global) {
    "use strict";
    var n = global.__n;
    delete global.__n;

    function str(v) {
        if (typeof v === "string") return v;
        if (v instanceof Error) return v.stack ? v.message + "\n" + v.stack : String(v);
        if (typeof v === "object" && v !== null) {
            try {
                return JSON.stringify(v);
            } catch (e) {
                return String(v);
            }
        }
        return String(v);
    }
    function join(args) {
        return Array.prototype.map.call(args, str).join(" ");
    }
    function report(e, where) {
        var msg = e instanceof Error ? e.name + ": " + e.message : "Uncaught exception: " + str(e);
        if (where) msg = where + ": " + msg;
        if (e && e.stack) msg += "\n" + e.stack;
        n.log(3, msg);
    }
    function num(v) {
        return typeof v === "number" ? v : Number(v);
    }

    // console --------------------------------------------------------------------------
    var counts = {};
    var times = {};
    global.console = {
        log: function () { n.log(1, join(arguments)); },
        debug: function () { n.log(0, join(arguments)); },
        info: function () { n.log(1, join(arguments)); },
        warn: function () { n.log(2, join(arguments)); },
        error: function () { n.log(3, join(arguments)); },
        exception: function () { n.log(3, join(arguments)); },
        trace: function () { n.log(1, join(arguments) + "\n" + new Error().stack); },
        assert: function (cond) {
            if (!cond) n.log(3, "Assertion failed: " + join(Array.prototype.slice.call(arguments, 1)));
        },
        count: function (label) {
            label = label === undefined ? "default" : String(label);
            counts[label] = (counts[label] || 0) + 1;
            n.log(0, label + ": " + counts[label]);
        },
        time: function (label) { times[label === undefined ? "default" : label] = n.now(); },
        timeEnd: function (label) {
            label = label === undefined ? "default" : label;
            if (label in times) {
                n.log(0, label + ": " + (n.now() - times[label]) + "ms");
                delete times[label];
            }
        },
        profile: function () {},
        profileEnd: function () {},
    };

    // Connections ----------------------------------------------------------------------
    var conns = {}; // "group,item" -> [connection]
    var nextId = 1;

    function Connection(group, name, callback) {
        this.group = group;
        this.name = name;
        this.callback = callback;
        this.id = "{" + (nextId++).toString(16).padStart(8, "0") + "-0000-4000-8000-000000000000}";
        this.isConnected = true;
    }
    Connection.prototype.disconnect = function () {
        var key = this.group + "," + this.name;
        var list = conns[key];
        if (!this.isConnected || !list) return false;
        var i = list.indexOf(this);
        if (i < 0) return false;
        list.splice(i, 1);
        this.isConnected = false;
        if (list.length === 0) {
            delete conns[key];
            n.unwatch(key);
        }
        return true;
    };
    Connection.prototype.trigger = function () {
        if (!this.isConnected) return;
        try {
            this.callback(n.get(this.group, this.name), this.group, this.name);
        } catch (e) {
            report(e, "connection (" + this.group + ", " + this.name + ")");
        }
    };

    function connect(group, name, callback) {
        group = String(group);
        name = String(name);
        if (!n.exists(group, name)) {
            n.log(2, "script tried to connect to ControlObject (" + group + ", " + name + ") which is non-existent.");
            return undefined;
        }
        if (typeof callback !== "function") {
            n.log(2, "Tried to connect (" + group + ", " + name + ") to an invalid callback. Make sure that your code contains no syntax errors.");
            return undefined;
        }
        var key = group + "," + name;
        var c = new Connection(group, name, callback);
        if (!conns[key]) {
            conns[key] = [];
            n.watch(key, group, name);
        }
        conns[key].push(c);
        return c;
    }

    // Called by the host for each control that changed since the last call.
    global.__dispatch = function (key, value) {
        var list = conns[key];
        if (!list) return;
        list = list.slice();
        for (var i = 0; i < list.length; i++) {
            var c = list[i];
            if (!c.isConnected) continue;
            try {
                c.callback(value, c.group, c.name);
            } catch (e) {
                report(e, "connection (" + c.group + ", " + c.name + ")");
            }
        }
    };

    // Timers ---------------------------------------------------------------------------
    var timers = {};
    var nextTimer = 1;

    global.__tick = function (now) {
        var next = Infinity;
        var ids = Object.keys(timers);
        for (var i = 0; i < ids.length; i++) {
            var t = timers[ids[i]];
            if (!t) continue;
            if (t.due <= now) {
                if (t.oneShot) {
                    delete timers[ids[i]];
                } else {
                    t.due = Math.max(t.due + t.ms, now + 1);
                }
                try {
                    t.cb();
                } catch (e) {
                    report(e, "timer " + ids[i]);
                }
            }
        }
        for (var id in timers) next = Math.min(next, timers[id].due);
        return next === Infinity ? -1 : next;
    };

    // engine ---------------------------------------------------------------------------
    var engine = {
        getSetting: function (name) {
            if (!name) {
                n.log(2, "getSetting called with empty name string, returning undefined");
                return undefined;
            }
            return n.setting(String(name));
        },
        getValue: function (group, name) { return n.get(String(group), String(name)); },
        setValue: function (group, name, value) { n.set(String(group), String(name), num(value)); },
        getParameter: function (group, name) { return n.getParam(String(group), String(name)); },
        setParameter: function (group, name, value) { n.setParam(String(group), String(name), num(value)); },
        getParameterForValue: function (group, name, value) {
            return n.paramFor(String(group), String(name), num(value));
        },
        reset: function (group, name) { n.reset(String(group), String(name)); },
        getDefaultValue: function (group, name) { return n.defaultValue(String(group), String(name)); },
        getDefaultParameter: function (group, name) { return n.defaultParam(String(group), String(name)); },
        makeConnection: function (group, name, callback) { return connect(group, name, callback); },
        makeUnbufferedConnection: function (group, name, callback) { return connect(group, name, callback); },
        connectControl: function (group, name, callback, disconnect) {
            n.log(0, "Script tried to connect to (" + group + ", " + name + ") using `connectControl` which is deprecated. Use `makeConnection` instead!");
            group = String(group);
            name = String(name);
            if (callback instanceof Connection) {
                callback.disconnect();
                return false;
            }
            var fn = callback;
            if (typeof callback === "string") {
                try {
                    fn = (0, eval)(callback);
                } catch (e) {
                    report(e, "engine.connectControl");
                    return false;
                }
                if (typeof fn !== "function") {
                    n.log(3, "Invalid connection callback provided to engine.connectControl.");
                    return false;
                }
                var existing = conns[group + "," + name];
                if (existing && existing.length && !disconnect) return existing[0];
            }
            if (disconnect) {
                var list = (conns[group + "," + name] || []).slice();
                for (var i = 0; i < list.length; i++) {
                    if (list[i].callback === fn) list[i].disconnect();
                }
                return true;
            }
            return connect(group, name, fn);
        },
        trigger: function (group, name) {
            group = String(group);
            name = String(name);
            if (!n.exists(group, name)) {
                n.log(2, "Script tried to trigger (" + group + ", " + name + ") which is non-existent.");
                return;
            }
            n.trigger(group + "," + name);
        },
        log: function (message) {
            n.log(2, "`engine.log` is deprecated. Use `console.log` instead!");
            n.log(1, str(message));
        },
        beginTimer: function (ms, callback, oneShot) {
            if (typeof callback === "string") {
                n.log(2, "passed a string to `engine.beginTimer`, please pass a function instead!");
                var code = callback;
                callback = function () { return (0, eval)(code); };
            } else if (typeof callback !== "function") {
                throw new Error("Invalid timer callback provided to engine.beginTimer. Valid callbacks are strings and functions. Make sure that your code contains no syntax errors.");
            }
            ms = Math.trunc(num(ms)) || 0;
            if (ms < 20) ms = 20;
            var id = nextTimer++;
            timers[id] = { cb: callback, ms: ms, oneShot: !!oneShot, due: n.now() + ms };
            n.timerAdded(timers[id].due);
            return id;
        },
        stopTimer: function (id) {
            if (!(id in timers)) {
                n.log(2, 'Tried to kill Timer "' + id + '" that does not exist');
                return;
            }
            delete timers[id];
        },
        scratchEnable: function (deck, intervalsPerRev, rpm, alpha, beta, ramp) {
            n.scratchEnable(num(deck), num(intervalsPerRev), num(rpm), num(alpha) || 0, num(beta) || 0, ramp === undefined ? true : !!ramp);
        },
        scratchTick: function (deck, interval) { n.scratchTick(num(deck), Math.trunc(num(interval))); },
        scratchDisable: function (deck, ramp) { n.scratchDisable(num(deck), ramp === undefined ? true : !!ramp); },
        isScratching: function (deck) { return n.get("[Channel" + Math.trunc(num(deck)) + "]", "scratch2_enable") > 0; },
        softTakeover: function (group, name, enable) { n.softTakeover(String(group), String(name), !!enable); },
        softTakeoverIgnoreNextValue: function (group, name) { n.softTakeoverIgnoreNext(String(group), String(name)); },
        brake: function (deck, activate, factor, rate) {
            n.brake(num(deck), !!activate, factor === undefined ? 1.0 : num(factor), rate === undefined ? 1.0 : num(rate));
        },
        spinback: function (deck, activate, factor, rate) {
            n.brake(num(deck), !!activate, -(factor === undefined ? 1.8 : num(factor)), rate === undefined ? -10.0 : num(rate));
        },
        softStart: function (deck, activate, factor) {
            n.softStart(num(deck), !!activate, factor === undefined ? 1.0 : num(factor));
        },
    };
    global.engine = engine;

    // midi / controller ----------------------------------------------------------------
    function bytes(data, length) {
        var len = data && data.length !== undefined ? data.length : 0;
        length = length === undefined ? 0 : Math.trunc(num(length));
        if (!length || length > len) length = len;
        var out = new Array(length);
        for (var i = 0; i < length; i++) out[i] = num(data[i]) & 0xff;
        return out;
    }

    var handlers = {}; // midi key -> [callback]
    function InputHandler(key, callback) {
        this.key = key;
        this.callback = callback;
    }
    InputHandler.prototype.disconnect = function () {
        var list = handlers[this.key];
        if (!list) return false;
        var i = list.indexOf(this);
        if (i < 0) return false;
        list.splice(i, 1);
        if (!list.length) {
            delete handlers[this.key];
            n.removeHandler(this.key);
        }
        return true;
    };

    global.__handle = function (key, channel, control, value, status) {
        var list = (handlers[key] || []).slice();
        for (var i = 0; i < list.length; i++) {
            try {
                list[i].callback(channel, control, value, status);
            } catch (e) {
                report(e, "MIDI input handler");
            }
        }
    };

    var midi = {
        sendShortMsg: function (status, byte1, byte2) {
            n.send([num(status) & 0xff, num(byte1) & 0xff, num(byte2) & 0xff]);
        },
        send: function (data, length) { n.send(bytes(data, length)); },
        sendSysexMsg: function (data, length) { n.send(bytes(data, length)); },
        makeInputHandler: function (status, midino, callback) {
            if (typeof callback !== "function") {
                throw new Error("Passed a non-callable to midi.makeInputHandler. Please pass a function instead.");
            }
            status = Math.trunc(num(status));
            midino = Math.trunc(num(midino));
            if (status < 0x80 || midino > 0x7f) {
                throw new Error("Invalid status or control passed to midi.makeInputHandler. Please pass status >= 0x80 and control <= 0x7F. status=" + status + ",control=" + midino);
            }
            var key = n.addHandler(status, midino);
            if (key < 0) {
                n.log(2, "Ignoring anonymous JS function for status=" + status + ",control=" + midino + " because a previous XML binding exists");
                return undefined;
            }
            var h = new InputHandler(key, callback);
            (handlers[key] = handlers[key] || []).push(h);
            return h;
        },
        // HID and bulk controllers' output, for mappings that call it on any controller.
        sendOutputReport: function (reportId, data) { n.send(bytes(data)); },
        sendFeatureReport: function (reportId, data) {},
        getInputReport: function () { return new ArrayBuffer(0); },
        getFeatureReport: function () { return new ArrayBuffer(0); },
    };
    if (n.protocol() !== "midi") {
        // HID: reports go out with their report ID first (Mixxx's HidControllerJSProxy).
        var lastReports = {};
        midi.send = function (data, length, reportID) {
            n.send([num(reportID === undefined ? 0 : reportID) & 0xff].concat(bytes(data, length)));
        };
        midi.sendOutputReport = function (reportID, data, resendUnchanged) {
            var id = num(reportID) & 0xff;
            var b = bytes(data);
            var s = b.join(",");
            if (!resendUnchanged && lastReports[id] === s) return;
            lastReports[id] = s;
            n.send([id].concat(b));
        };
        midi.sendFeatureReport = function (reportID, data) {
            n.feature([num(reportID) & 0xff].concat(bytes(data)));
        };
        midi.getInputReport = function (reportID) {
            return new Uint8Array(n.getReport(false, num(reportID) & 0xff)).buffer;
        };
        midi.getFeatureReport = function (reportID) {
            return new Uint8Array(n.getReport(true, num(reportID) & 0xff)).buffer;
        };
    }
    global.midi = midi;
    global.controller = midi;

    // Script bindings (`<key>` of a script-binding control) -----------------------------
    var wrapped = {};
    global.__binding = function (code, channel, control, value, status, group) {
        var fn = wrapped[code];
        if (fn === undefined) {
            try {
                fn = (0, eval)("(function (arg1,arg2,arg3,arg4,arg5) { (" + code + ")(arg1,arg2,arg3,arg4,arg5); })");
            } catch (e) {
                fn = null;
                report(e, code);
            }
            wrapped[code] = fn;
        }
        if (!fn) return;
        try {
            fn(channel, control, value, status, group);
        } catch (e) {
            report(e, code);
        }
    };

    // init / shutdown / incomingData on each script's function prefix.
    global.__callPrefix = function (prefix, fn, args) {
        var obj = global[prefix];
        if (obj === null || (typeof obj !== "object" && typeof obj !== "function")) return true;
        var f = obj[fn];
        if (typeof f !== "function") return true;
        try {
            f.apply(obj, args);
            return true;
        } catch (e) {
            report(e, prefix + "." + fn);
            return false;
        }
    };
    global.__incoming = function (prefixes, data) {
        var u = new Uint8Array(data);
        for (var i = 0; i < prefixes.length; i++) {
            var f;
            try {
                f = global[prefixes[i]].incomingData;
                f(u, u.length);
            } catch (e) {
                report(e, prefixes[i] + ".incomingData");
            }
        }
    };
    global.__report = report;

    // ColorMapper ----------------------------------------------------------------------
    function distance(a, b) {
        var ar = (a >> 16) & 0xff, ag = (a >> 8) & 0xff, ab = a & 0xff;
        var br = (b >> 16) & 0xff, bg = (b >> 8) & 0xff, bb = b & 0xff;
        var mean = Math.trunc((ar + br) / 2);
        var dr = ar - br, dg = ag - bg, db = ab - bb;
        return Math.sqrt((((512 + mean) * dr * dr) >> 8) + 4 * dg * dg + (((767 - mean) * db * db) >> 8));
    }
    function ColorMapper(available) {
        if (!(this instanceof ColorMapper)) throw new TypeError("ColorMapper must be called with new");
        this._colors = [];
        this._values = {};
        this._cache = {};
        var keys = Object.keys(available || {});
        for (var i = 0; i < keys.length; i++) {
            var rgb = Number(keys[i]) >>> 0;
            if (!(rgb in this._values)) this._colors.push(rgb);
            this._values[rgb] = available[keys[i]];
        }
        this._colors.sort(function (a, b) { return a - b; });
        if (!this._colors.length) throw new Error("Empty color mapping");
    }
    ColorMapper.prototype._nearest = function (color) {
        color = (num(color) >>> 0) & 0xffffff;
        if (color in this._cache) return this._cache[color];
        var best = color, bestD = Infinity;
        for (var i = 0; i < this._colors.length; i++) {
            var d = distance(color, this._colors[i]);
            if (d < bestD) {
                bestD = d;
                best = this._colors[i];
            }
        }
        this._cache[color] = best;
        return best;
    };
    ColorMapper.prototype.getNearestColor = function (color) {
        var c = this._nearest(color);
        return { red: (c >> 16) & 0xff, green: (c >> 8) & 0xff, blue: c & 0xff };
    };
    ColorMapper.prototype.getValueForNearestColor = function (color) {
        return this._values[this._nearest(color)];
    };
    global.ColorMapper = ColorMapper;
})(globalThis);
