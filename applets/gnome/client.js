// SPDX-License-Identifier: MIT
//
// Asynchronous D-Bus client for the YTM-RS daemon (private API + MPRIS).
//
// Implements the client algorithm of docs/desktop/dbus-api.md:
//   1. watch the well-known name (no owner => offline),
//   2. on appearance call GetState() and remember `revision`,
//   3. drop StateChanged with an older/equal revision,
//   4. retry with exponential backoff (never a tight poll),
//   5. expose a monotonic-clock position interpolation.
//
// Nothing here blocks the shell main loop: every D-Bus call is asynchronous, uses
// NO_AUTO_START (the extension must never start the daemon) and a short timeout.
// stop() releases every watcher, subscription, timer and cancellable.

import Gio from 'gi://Gio';
import GLib from 'gi://GLib';

import {
    BUS_NAME, OBJECT_PATH, PRIVATE_IFACE,
    MPRIS_NAME, MPRIS_PATH, MPRIS_PLAYER_IFACE,
    normalizeSnapshot, shouldAcceptRevision, interpolatePosition,
    backoffDelayMs, trackObjectPath,
} from './lib.js';

const CALL_TIMEOUT_MS = 3000;
const CALL_FLAGS = Gio.DBusCallFlags.NO_AUTO_START;

export class YtmClient {
    /**
     * @param {(state: object|null) => void} onChange called with the normalised
     *        snapshot, or null when the daemon is offline.
     */
    constructor(onChange) {
        this._onChange = onChange;
        this._started = false;
        this._generation = 0;
        this._resetRuntime();
    }

    _resetRuntime() {
        this._cancellable = null;
        this._fetchCancellable = null;
        this._connection = null;
        this._watchId = 0;
        this._subscriptionIds = [];
        this._retryId = 0;
        this._attempt = 0;
        this._online = false;
        this._state = null;
        this._revision = null;
        this._receivedAtUs = 0;
    }

    get online() {
        return this._online && this._state !== null;
    }

    get state() {
        return this._state;
    }

    /** Idempotent. */
    start() {
        if (this._started)
            return;
        this._started = true;
        this._generation++;
        this._cancellable = new Gio.Cancellable();
        this._attempt = 0;
        this._connect();
    }

    /** Idempotent. Releases everything; no callback fires afterwards. */
    stop() {
        if (!this._started)
            return;
        this._started = false;
        this._generation++;

        this._clearRetry();
        this._fetchCancellable?.cancel();
        this._cancellable?.cancel();

        if (this._connection) {
            for (const id of this._subscriptionIds)
                this._connection.signal_unsubscribe(id);
        }
        if (this._watchId)
            Gio.bus_unwatch_name(this._watchId);

        this._resetRuntime();
    }

    /** Current position in ms, interpolated with the monotonic clock. */
    positionMs() {
        if (this._state === null)
            return 0;
        return interpolatePosition({
            status: this._state.status,
            positionMs: this._state.positionMs,
            durationMs: this._state.durationMs,
            receivedAtUs: this._receivedAtUs,
            nowUs: GLib.get_monotonic_time(),
        });
    }

    /** Ask the daemon for a fresh snapshot (re-anchors the position). */
    refresh() {
        if (this._started && this._online)
            this._fetchState(true);
    }

    // -- connection / watching ------------------------------------------------

    _connect() {
        const generation = this._generation;
        Gio.bus_get(Gio.BusType.SESSION, this._cancellable, (_source, res) => {
            if (generation !== this._generation)
                return;
            let connection;
            try {
                connection = Gio.bus_get_finish(res);
            } catch (e) {
                if (!e.matches?.(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED))
                    this._scheduleRetry(() => this._connect());
                return;
            }
            this._connection = connection;
            this._subscribe(connection);
        });
    }

    _subscribe(connection) {
        const ids = this._subscriptionIds;
        ids.push(connection.signal_subscribe(
            BUS_NAME, PRIVATE_IFACE, 'StateChanged', OBJECT_PATH, null,
            Gio.DBusSignalFlags.NONE, (_c, _sender, _path, _iface, _signal, params) => {
                this._onStateChanged(params);
            }));
        ids.push(connection.signal_subscribe(
            MPRIS_NAME, MPRIS_PLAYER_IFACE, 'Seeked', MPRIS_PATH, null,
            Gio.DBusSignalFlags.NONE, () => {
                // Position jumped: re-anchor the interpolation. One call, no polling.
                this.refresh();
            }));

        this._watchId = Gio.bus_watch_name_on_connection(
            connection, BUS_NAME, Gio.BusNameWatcherFlags.NONE,
            () => this._onNameAppeared(),
            () => this._onNameVanished());
    }

    _onNameAppeared() {
        this._clearRetry();
        this._attempt = 0;
        this._online = true;
        this._revision = null; // a restarted daemon starts again at revision 1
        this._fetchState(false);
    }

    _onNameVanished() {
        this._clearRetry();
        this._fetchCancellable?.cancel();
        this._fetchCancellable = null;
        this._online = false;
        this._state = null;
        this._revision = null;
        this._emit(null);
    }

    // -- state ------------------------------------------------------------------

    _fetchState(allowEqual) {
        if (!this._connection)
            return;
        this._fetchCancellable?.cancel();
        const cancellable = new Gio.Cancellable();
        this._fetchCancellable = cancellable;
        const generation = this._generation;

        this._connection.call(
            BUS_NAME, OBJECT_PATH, PRIVATE_IFACE, 'GetState', null,
            new GLib.VariantType('(a{sv})'), CALL_FLAGS, CALL_TIMEOUT_MS, cancellable,
            (connection, res) => {
                if (generation !== this._generation || cancellable.is_cancelled())
                    return;
                let snapshot = null;
                try {
                    const reply = connection.call_finish(res);
                    snapshot = normalizeSnapshot(reply.get_child_value(0).recursiveUnpack());
                } catch (_e) {
                    snapshot = null;
                }
                if (snapshot === null) {
                    // Daemon is registering/starting, or speaks another schema.
                    if (this._online)
                        this._scheduleRetry(() => this._fetchState(allowEqual));
                    return;
                }
                this._attempt = 0;
                this._apply(snapshot, allowEqual);
            });
    }

    _onStateChanged(params) {
        let snapshot = null;
        try {
            const [revision, dict] = params.recursiveUnpack();
            snapshot = normalizeSnapshot({...dict, revision});
        } catch (_e) {
            snapshot = null;
        }
        if (snapshot === null)
            return;
        this._online = true;
        this._apply(snapshot, false);
    }

    _apply(snapshot, allowEqual) {
        if (!shouldAcceptRevision(this._revision, snapshot.revision, allowEqual))
            return;
        this._revision = snapshot.revision;
        this._state = snapshot;
        this._receivedAtUs = GLib.get_monotonic_time();
        this._emit(snapshot);
    }

    _emit(state) {
        if (this._started)
            this._onChange(state);
    }

    // -- backoff ----------------------------------------------------------------

    _scheduleRetry(fn) {
        if (this._retryId || !this._started)
            return;
        const delay = backoffDelayMs(this._attempt++, Math.random);
        const generation = this._generation;
        this._retryId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, delay, () => {
            this._retryId = 0;
            if (generation === this._generation)
                fn();
            return GLib.SOURCE_REMOVE;
        });
        GLib.Source.set_name_by_id(this._retryId, '[ytm-rs@jeansbitencourt.github.io] retry');
    }

    _clearRetry() {
        if (this._retryId) {
            GLib.Source.remove(this._retryId);
            this._retryId = 0;
        }
    }

    // -- commands (all async, all fail loudly through the returned Promise) -------

    _call(name, path, iface, method, parameters) {
        return new Promise((resolve, reject) => {
            if (!this._started || !this._connection) {
                reject(new Error('not connected'));
                return;
            }
            this._connection.call(
                name, path, iface, method, parameters, null, CALL_FLAGS, CALL_TIMEOUT_MS,
                this._cancellable, (connection, res) => {
                    try {
                        resolve(connection.call_finish(res));
                    } catch (e) {
                        reject(e);
                    }
                });
        });
    }

    _mpris(method, parameters = null) {
        return this._call(MPRIS_NAME, MPRIS_PATH, MPRIS_PLAYER_IFACE, method, parameters);
    }

    _private(method, parameters = null) {
        return this._call(BUS_NAME, OBJECT_PATH, PRIVATE_IFACE, method, parameters);
    }

    playPause() {
        return this._mpris('PlayPause');
    }

    next() {
        return this._mpris('Next');
    }

    previous() {
        return this._mpris('Previous');
    }

    stopPlayback() {
        return this._mpris('Stop');
    }

    /** Absolute seek; the daemon rejects it when `trackId` is no longer current. */
    setPosition(trackId, positionMs) {
        const path = trackObjectPath(trackId);
        if (path === null)
            return Promise.reject(new Error('no track'));
        const micros = Math.max(0, Math.round(positionMs * 1000));
        return this._mpris('SetPosition', new GLib.Variant('(ox)', [path, micros]));
    }

    toggleLike() {
        return this._private('ToggleLike');
    }

    openTui() {
        return this._private('OpenTui');
    }

    setVolume(percent) {
        const value = Math.max(0, Math.min(100, Math.round(percent)));
        return this._private('SetVolume', new GLib.Variant('(u)', [value]));
    }
}

/** Short remote error name (e.g. "QueueFull") or null. */
export function remoteErrorKind(error) {
    try {
        const remote = Gio.DBusError.get_remote_error(error);
        if (typeof remote === 'string' && remote.length > 0)
            return remote.split('.').pop();
    } catch (_e) {
        // not a remote D-Bus error
    }
    return null;
}
