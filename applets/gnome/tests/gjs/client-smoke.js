// Smoke test of client.js against a fake daemon on a private session bus.
// Run: dbus-run-session -- gjs -m tests/gjs/client-smoke.js   (see ../../build.sh check)
//
// Real GLib/Gio/D-Bus code paths; no GNOME Shell involved.

import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import System from 'system';

import {YtmClient} from '../../client.js';
import {BUS_NAME, OBJECT_PATH, PRIVATE_IFACE, MPRIS_NAME, MPRIS_PATH, MPRIS_PLAYER_IFACE}
    from '../../lib.js';

const XML = `<node>
  <interface name="${PRIVATE_IFACE}">
    <method name="GetState"><arg name="state" type="a{sv}" direction="out"/></method>
    <method name="ToggleLike"/>
    <method name="OpenTui"/>
    <method name="SetVolume"><arg name="percent" type="u" direction="in"/></method>
    <signal name="StateChanged"><arg name="revision" type="t"/><arg name="state" type="a{sv}"/></signal>
  </interface>
  <interface name="${MPRIS_PLAYER_IFACE}">
    <method name="PlayPause"/><method name="Next"/><method name="Previous"/><method name="Stop"/>
    <method name="SetPosition"><arg name="id" type="o" direction="in"/><arg name="pos" type="x" direction="in"/></method>
    <signal name="Seeked"><arg name="pos" type="x"/></signal>
  </interface>
</node>`;

let failures = 0;
function check(cond, msg) {
    if (cond) {
        print(`ok   ${msg}`);
    } else {
        failures++;
        print(`FAIL ${msg}`);
    }
}

function sleep(ms) {
    return new Promise(resolve => GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, () => {
        resolve();
        return GLib.SOURCE_REMOVE;
    }));
}

async function waitFor(cond, ms = 5000) {
    const end = GLib.get_monotonic_time() + ms * 1000;
    while (!cond()) {
        if (GLib.get_monotonic_time() > end)
            return false;
        await sleep(20);
    }
    return true;
}

// ---- fake daemon on its own connection ------------------------------------------------

const address = GLib.getenv('DBUS_SESSION_BUS_ADDRESS');
const daemonConn = Gio.DBusConnection.new_for_address_sync(
    address,
    Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION,
    null, null);
const nodeInfo = Gio.DBusNodeInfo.new_for_xml(XML);

const fake = {
    calls: [],
    getStateCalls: 0,
    failGetState: 0,
    revision: 5,
    status: 'playing',
    nameIds: [],
    regIds: [],
};

function dict(extra = {}) {
    const v = (t, x) => new GLib.Variant(t, x);
    return {
        schema_version: v('u', 1),
        revision: v('t', fake.revision),
        status: v('s', fake.status),
        track_id: v('s', 'abc-1'),
        title: v('s', 'Fake <b>Title</b>‮'),
        artist: v('s', 'Fake Artist'),
        cover_url: v('s', 'https://i.ytimg.com/vi/abc/hq.jpg'),
        position_ms: v('x', 10_000),
        duration_ms: v('x', 200_000),
        volume_percent: v('u', 60),
        liked: v('s', 'not_liked'),
        tui_open: v('b', false),
        capabilities: v('as', ['play_pause', 'next', 'seek', 'volume', 'like', 'open_tui']),
        ...extra,
    };
}

function methodCall(_conn, _sender, _path, iface, method, params, invocation) {
    fake.calls.push([iface, method, params.print(true)]);
    if (method === 'GetState') {
        fake.getStateCalls++;
        if (fake.failGetState > 0) {
            fake.failGetState--;
            invocation.return_dbus_error(`${PRIVATE_IFACE.replace('.Player1', '')}.Error.Failed`, 'nope');
            return;
        }
        invocation.return_value(new GLib.Variant('(a{sv})', [dict()]));
        return;
    }
    invocation.return_value(null);
}

function emitState(revision, status) {
    fake.revision = revision;
    fake.status = status;
    daemonConn.emit_signal(null, OBJECT_PATH, PRIVATE_IFACE, 'StateChanged',
        new GLib.Variant('(ta{sv})', [revision, dict()]));
}

function daemonUp() {
    fake.regIds.push(daemonConn.register_object(
        OBJECT_PATH, nodeInfo.lookup_interface(PRIVATE_IFACE), methodCall, null, null));
    fake.regIds.push(daemonConn.register_object(
        MPRIS_PATH, nodeInfo.lookup_interface(MPRIS_PLAYER_IFACE), methodCall, null, null));
    fake.nameIds.push(Gio.bus_own_name_on_connection(
        daemonConn, BUS_NAME, Gio.BusNameOwnerFlags.NONE, null, null));
    fake.nameIds.push(Gio.bus_own_name_on_connection(
        daemonConn, MPRIS_NAME, Gio.BusNameOwnerFlags.NONE, null, null));
}

function daemonDown() {
    for (const id of fake.nameIds)
        Gio.bus_unown_name(id);
    for (const id of fake.regIds)
        daemonConn.unregister_object(id);
    fake.nameIds = [];
    fake.regIds = [];
}

// ---- scenario ---------------------------------------------------------------------------------

const events = [];
const client = new YtmClient(state => events.push(state));

// 1. Offline first (name not owned).
client.start();
client.start(); // idempotent
check(await waitFor(() => events.length >= 1), 'receives an initial callback');
check(events[0] === null && !client.online, 'daemon absent => offline (null)');

// 2. Daemon appears, GetState fails twice first => backoff retry, then success.
fake.failGetState = 2;
const t0 = GLib.get_monotonic_time();
daemonUp();
check(await waitFor(() => client.online, 8000), 'comes online after failing GetState (backoff retries)');
const elapsedMs = (GLib.get_monotonic_time() - t0) / 1000;
check(fake.getStateCalls === 3, `GetState attempted 3 times (got ${fake.getStateCalls})`);
check(elapsedMs >= 1300 && elapsedMs < 4000, `backoff ~0.5s + ~1s observed (${Math.round(elapsedMs)} ms)`);
let s = client.state;
check(s.revision === 5 && s.status === 'playing', 'snapshot decoded (revision 5, playing)');
check(s.title === 'Fake <b>Title</b>', 'title sanitised (bidi stripped), markup left as text');
check(s.trackId === 'abc-1' && s.durationMs === 200000 && s.volume === 60, 'track/duration/volume decoded');
check(s.capabilities.includes('seek'), 'capabilities decoded');

// 3. Position interpolation (monotonic, only while playing).
const p0 = client.positionMs();
await sleep(300);
const p1 = client.positionMs();
check(p1 - p0 >= 250 && p1 - p0 < 800, `position advances while playing (+${Math.round(p1 - p0)} ms)`);

// 4. Revision filtering via real signals.
const before = events.length;
emitState(4, 'paused');
await sleep(150);
check(events.length === before, 'StateChanged with older revision dropped');
emitState(5, 'paused');
await sleep(150);
check(events.length === before, 'StateChanged with equal revision dropped');
emitState(6, 'paused');
check(await waitFor(() => client.state.revision === 6), 'newer revision accepted');
check(client.state.status === 'paused', 'status updated to paused');
const q0 = client.positionMs();
await sleep(300);
check(client.positionMs() === q0, 'position frozen while paused');

// 5. Commands.
fake.calls.length = 0;
await client.playPause();
await client.next();
await client.previous();
await client.stopPlayback();
await client.setPosition('abc-1', 12.5 * 1000);
await client.toggleLike();
await client.openTui();
await client.setVolume(250); // clamped client-side
const log = fake.calls.map(c => `${c[1]} ${c[2]}`);
check(log.includes('PlayPause ()') && log.includes('Next ()') && log.includes('Previous ()') &&
    log.includes('Stop ()'), 'MPRIS transport calls reach the daemon');
check(log.some(l => l.startsWith('SetPosition') && l.includes('/track/abc_2d1') && l.includes('12500000')),
    `SetPosition uses encoded track path and microseconds (${log.find(l => l.startsWith('SetPosition'))})`);
check(log.includes('ToggleLike ()') && log.includes('OpenTui ()'), 'private API calls reach the daemon');
check(log.some(l => l.startsWith('SetVolume') && l.includes('100')), 'SetVolume clamped to 100');

// 6. Seeked => one re-anchoring GetState (equal revision accepted).
const gs = fake.getStateCalls;
daemonConn.emit_signal(null, MPRIS_PATH, MPRIS_PLAYER_IFACE, 'Seeked', new GLib.Variant('(x)', [5000]));
check(await waitFor(() => fake.getStateCalls === gs + 1), 'Seeked triggers exactly one GetState');

// 7. Daemon restarts: offline, then revision resets to 1 and is accepted.
daemonDown();
check(await waitFor(() => !client.online && events.at(-1) === null), 'daemon exit => offline');
check(client.state === null && client.positionMs() === 0, 'state cleared when offline');
fake.revision = 1;
fake.status = 'playing';
daemonUp();
check(await waitFor(() => client.online && client.state.revision === 1), 'restarted daemon (revision 1) accepted');

// 8. Commands while offline fail loudly, no autostart.
daemonDown();
await waitFor(() => !client.online);
let failed = false;
try {
    await client.playPause();
} catch (_e) {
    failed = true;
}
check(failed, 'command while offline rejects (NO_AUTO_START, no hang)');

// 9. stop(): everything released, no callbacks afterwards.
daemonUp();
await waitFor(() => client.online);
const count = events.length;
client.stop();
client.stop(); // idempotent
check(client._watchId === 0 && client._retryId === 0 && client._connection === null,
    'stop() released watch/timer/connection');
emitState(99, 'paused');
daemonDown();
await sleep(300);
check(events.length === count, 'no callbacks after stop()');
let rejected = false;
try {
    await client.next();
} catch (_e) {
    rejected = true;
}
check(rejected, 'commands rejected after stop()');

// 10. start() again after stop() works (enable/disable/enable).
const events2 = [];
const client2 = new YtmClient(st => events2.push(st));
client2.start();
client2.stop();
client2.start();
check(await waitFor(() => events2.length >= 1), 'start/stop/start cycle works');
client2.stop();

print(failures === 0 ? 'ALL OK' : `${failures} FAILURE(S)`);
System.exit(failures === 0 ? 0 : 1);
