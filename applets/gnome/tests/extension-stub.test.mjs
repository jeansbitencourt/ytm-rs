// Drives extension.js against in-memory fakes (tests/stubs/world.mjs) to catch
// runtime mistakes and, above all, leaks in disable(). Run with:
//   node --test tests/*.test.mjs
// This is NOT a GNOME Shell test.
import test from 'node:test';
import assert from 'node:assert/strict';

// Install the loader hooks (gi:// and resource:// -> fakes) before loading extension.js.
await import('./stubs/register.mjs');
const {gi, world, resetWorld} = await import('./stubs/world.mjs');
import {normalizeSnapshot} from '../lib.js';

const {default: YtmRsExtension} = await import('../extension.js');

const snap = patch => normalizeSnapshot({
    schema_version: 1, revision: 1, status: 'playing', track_id: 'abc', title: 'Song',
    artist: 'Artist', album: 'Album', cover_url: 'https://i.ytimg.com/vi/x/hq.jpg',
    position_ms: 1000, duration_ms: 100000, volume_percent: 50, liked: 'not_liked',
    capabilities: ['play_pause', 'next', 'previous', 'stop', 'seek', 'volume', 'like', 'open_tui'],
    ...patch,
});

const tick = () => new Promise(resolve => setImmediate(resolve));

function runTimers(namePart) {
    for (const [id, t] of [...world.timers]) {
        if (t.name.includes(namePart)) {
            const keep = t.fn();
            if (keep === false)
                world.timers.delete(id);
        }
    }
}

function assertClean(label) {
    assert.deepEqual([...world.timers.values()].map(t => t.name), [], `${label}: timers left`);
    assert.equal(world.handlers.size, 0, `${label}: ${world.handlers.size} signal handlers left`);
}

test('enable() is idempotent and starts offline; disable() releases everything', async () => {
    resetWorld();
    const ext = new YtmRsExtension();
    ext.enable();
    ext.enable();
    assert.equal(world.statusArea.size, 1);
    const ind = ext._indicator;
    assert.equal(ind.menu.items[0].children[0].children[1].orientation, gi.Clutter.Orientation.VERTICAL,
        'header text box uses the Clutter vertical orientation');
    assert.ok(ind.classes.has('ytmrs-state-offline'), 'offline class');
    assert.match(ind.accessible_name, /^T\(YTM-RS: %s\)$|YTM-RS/);
    assert.equal(ind._openItem.sensitive !== false, true);
    assert.ok(world.timers.size === 0, 'no timers while offline');

    ext.disable();
    assert.equal(ind.destroyed, true);
    assert.equal(ext._indicator, null);
    assert.equal(ext._client, null);
    assert.equal(ext._cover, null);
    assertClean('after disable');
    ext.disable(); // idempotent
    assertClean('after second disable');

    // enable/disable/enable cycle
    ext.enable();
    assert.equal(world.statusArea.size, 1);
    ext.disable();
    assertClean('after re-enable + disable');
});

test('states, plain-text rendering, seek gating, ticker lifecycle', async () => {
    resetWorld();
    const ext = new YtmRsExtension();
    ext.enable();
    const ind = ext._indicator;

    ext._onState(snap({title: '<b>x</b> & ‮evil', status: 'playing'}));
    assert.ok(ind.classes.has('ytmrs-state-playing'));
    assert.ok(!ind.classes.has('ytmrs-state-offline'));
    assert.equal(ind._titleLabel.text, '<b>x</b> & evil'); // set_text, bidi stripped
    assert.equal(ind._titleLabel.clutter_text.use_markup, false);
    assert.equal(ind._albumLabel.text, 'Album');
    assert.ok(ind.accessible_name.includes('<b>x</b>'));
    assert.equal(ind._progress.reactive, true);
    assert.equal(ind._playButton.child.icon_name, 'media-playback-pause-symbolic');

    // Cover request issued once, not on each update.
    const sent = () => ext._cover._session?.sent.length ?? 0;
    ext._onState(snap({revision: 2}));
    ext._onState(snap({revision: 3}));
    assert.equal(sent(), 1, 'three updates, one cover request (the fake never completes it)');
    assert.equal(ext._cover._inflightUrl, 'https://i.ytimg.com/vi/x/hq.jpg');

    // No seek capability => read-only progress.
    ext._onState(snap({revision: 4, capabilities: ['play_pause']}));
    assert.equal(ind._progress.reactive, false);
    assert.ok(ind._progress.classes.has('ytmrs-progress-readonly'));
    assert.ok(ind._nextButton.classes.has('ytmrs-disabled'));
    assert.equal(ind._nextButton.reactive, false);
    ext._onState(snap({revision: 5}));
    assert.equal(ind._progress.reactive, true);

    // Ticker only while playing AND menu open.
    assert.equal([...world.timers.values()].filter(t => t.name.includes('tick')).length, 0);
    ind.menu.open();
    assert.equal([...world.timers.values()].filter(t => t.name.includes('tick')).length, 1);
    runTimers('tick'); // runs without throwing
    ext._onState(snap({revision: 6, status: 'paused'}));
    assert.ok(ind.classes.has('ytmrs-state-paused'));
    assert.equal([...world.timers.values()].filter(t => t.name.includes('tick')).length, 0,
        'ticker stops when paused');
    ext._onState(snap({revision: 7, status: 'playing'}));
    assert.equal([...world.timers.values()].filter(t => t.name.includes('tick')).length, 1);
    ind.menu.close();
    assert.equal([...world.timers.values()].filter(t => t.name.includes('tick')).length, 0,
        'ticker stops when the menu closes');

    for (const [status, extra, cls] of [
        ['buffering', {}, 'buffering'],
        ['stopped', {}, 'idle'],
        ['playing', {error_code: 'playback_error', error_message: 'boom'}, 'error'],
    ]) {
        ext._onState(snap({revision: 20 + cls.length, status, ...extra}));
        assert.ok(ind.classes.has(`ytmrs-state-${cls}`), cls);
    }
    assert.equal(ind._detailLabel.text, 'boom');

    ext._onState(null);
    assert.ok(ind.classes.has('ytmrs-state-offline'));
    assert.equal(ind._seekDragging, false);
    ext.disable();
    assertClean('after states');
});

test('controls: failures are reported, nothing throws, timers cleaned', async () => {
    resetWorld();
    const ext = new YtmRsExtension();
    ext.enable();
    const ind = ext._indicator;
    ext._onState(snap({}));

    // Client is not connected in the fake world => promises reject => flash.
    ind._playButton.emit('clicked');
    await tick();
    assert.equal(ind._detailLabel.text, 'T(The command failed.)');
    assert.equal([...world.timers.values()].filter(t => t.name.includes('flash')).length, 1);

    // Debounced volume.
    ind._volumeSlider.value = 0.8;
    assert.equal(ind._volumeLabel.text, '80%');
    assert.equal([...world.timers.values()].filter(t => t.name.includes('debounce')).length, 1);
    ind._volumeSlider.value = 0.9; // restarts the debounce instead of stacking timers
    assert.equal([...world.timers.values()].filter(t => t.name.includes('debounce')).length, 1);
    runTimers('debounce');
    await tick();

    // Programmatic updates do not echo back as user input.
    const timersBefore = world.timers.size;
    ext._onState(snap({revision: 50, volume_percent: 10}));
    assert.equal(world.timers.size, timersBefore + 0, 'state update must not schedule commands');

    // Seek on drag-end.
    ind._progress.emit('drag-begin');
    ind._progress.value = 0.5;
    assert.equal([...world.timers.values()].filter(t => t.name.includes('debounce')).length, 0,
        'no commit while dragging');
    ind._progress.emit('drag-end');

    ext.disable(); // with pending flash/debounce timers
    assertClean('after controls');
});

test('Open TUI offline runs plain argv [ytm-rs, launch] once (cooldown), never a shell', async () => {
    resetWorld();
    const ext = new YtmRsExtension();
    ext.enable();
    ext._onState(null);
    ext._indicator._openItem.activateAction();
    ext._indicator._openItem.activateAction(); // double click ignored
    assert.equal(world.spawned.length, 1);
    assert.deepEqual(world.spawned[0].argv, ['ytm-rs', 'launch']);
    assert.equal([...world.timers.values()].filter(t => t.name.includes('cooldown')).length, 1);
    runTimers('cooldown');
    ext._indicator._openItem.activateAction();
    assert.equal(world.spawned.length, 2);

    // Hostile metadata never reaches argv.
    ext._onState(snap({title: '$(touch /tmp/pwn); rm -rf ~'}));
    ext._indicator._openItem.activateAction();
    for (const s of world.spawned)
        assert.deepEqual(s.argv, ['ytm-rs', 'launch']);
    ext.disable();
    assertClean('after open tui');
});
