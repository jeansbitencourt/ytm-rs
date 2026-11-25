import test from 'node:test';
import assert from 'node:assert/strict';

import {
    sanitizeText, format, formatTime, isCoverUrlAllowed, LruCache, normalizeSnapshot,
    shouldAcceptRevision, interpolatePosition, needsTicker, progressFraction,
    backoffDelayMs, trackObjectPath, deriveView, BACKOFF_MAX_MS,
} from '../lib.js';

const base = {
    schema_version: 1, revision: 5, status: 'playing', track_id: 'dQw4w9WgXcQ',
    title: 'Song', artist: 'Artist', album: 'Album', cover_url: 'https://i.ytimg.com/vi/x/hq.jpg',
    position_ms: 1000, duration_ms: 200000, volume_percent: 70, liked: 'liked', tui_open: true,
    capabilities: ['play_pause', 'next', 'previous', 'stop', 'seek', 'volume', 'like', 'open_tui'],
};

test('formatTime', () => {
    assert.equal(formatTime(0), '00:00');
    assert.equal(formatTime(61_000), '01:01');
    assert.equal(formatTime(59_999), '00:59');
    assert.equal(formatTime(3_600_000), '1:00:00');
    assert.equal(formatTime(3_723_000), '1:02:03');
    assert.equal(formatTime(-5), '00:00');
    assert.equal(formatTime(NaN), '00:00');
    assert.equal(formatTime(undefined), '00:00');
});

test('format replaces %s in order and tolerates missing args', () => {
    assert.equal(format('YTM-RS: %s', 'Playing'), 'YTM-RS: Playing');
    assert.equal(format('%s / %s', 'a', 'b'), 'a / b');
    assert.equal(format('%s / %s', 'a'), 'a / ');
});

test('sanitizeText truncates, strips controls and bidi tricks, never adds markup', () => {
    assert.equal(sanitizeText(42, 10), '');
    assert.equal(sanitizeText(null, 10), '');
    assert.equal(sanitizeText('  a\n\tb\r\n  c  ', 50), 'a b c');
    assert.equal(sanitizeText('a\u0000b\u001bc\u007f', 50), 'abc');
    assert.equal(sanitizeText('evil‮gnp.exe‬', 50), 'evilgnp.exe');
    assert.equal(sanitizeText('zero​width﻿', 50), 'zerowidth');
    const long = 'x'.repeat(500);
    const out = sanitizeText(long, 120);
    assert.equal(Array.from(out).length, 120);
    assert.ok(out.endsWith('…'));
    // Markup is passed through untouched (rendered as plain text by the UI), not interpreted.
    assert.equal(sanitizeText('<b>bold</b> & <span>', 50), '<b>bold</b> & <span>');
    // Code points, not UTF-16 units: no lone surrogates.
    const emoji = '\u{1F3B5}'.repeat(10);
    const cut = sanitizeText(emoji, 5);
    assert.equal(Array.from(cut).length, 5);
    assert.doesNotMatch(cut, /[\uD800-\uDBFF](?![\uDC00-\uDFFF])/);
});

test('isCoverUrlAllowed accepts only plain https URLs to DNS hosts', () => {
    const ok = [
        'https://i.ytimg.com/vi/abc/hqdefault.jpg',
        'https://lh3.googleusercontent.com/abc=w512-h512',
        'https://example.com:8443/x?y=1#z',
        'https://example.com',
    ];
    for (const u of ok)
        assert.equal(isCoverUrlAllowed(u), true, u);

    const bad = [
        'http://i.ytimg.com/x.jpg',
        'ftp://example.com/x',
        'file:///etc/passwd',
        'javascript:alert(1)',
        'data:image/png;base64,AAAA',
        '//example.com/x',
        'https://',
        'https:///x',
        'https://user@example.com/x',
        'https://user:pw@example.com/x',
        'https://localhost/x',
        'https://foo.localhost/x',
        'https://printer.local/x',
        'https://127.0.0.1/x',
        'https://10.0.0.5/x',
        'https://[::1]/x',
        'https://example.com:99999/x',
        'https://example.com:abc/x',
        'https://exa mple.com/x',
        'https://example.com/a b',
        'https://example.com/\u0000',
        'https://example.com\\@evil.com/',
        'https://-bad.example.com/',
        `https://example.com/${'a'.repeat(3000)}`,
        '',
        null,
        undefined,
        5,
        {},
    ];
    for (const u of bad)
        assert.equal(isCoverUrlAllowed(u), false, String(u));
});

test('LruCache is bounded and evicts least recently used', () => {
    const c = new LruCache(2);
    c.set('a', 1);
    c.set('b', 2);
    assert.equal(c.get('a'), 1); // a becomes most recent
    c.set('c', 3); // evicts b
    assert.equal(c.has('b'), false);
    assert.equal(c.get('a'), 1);
    assert.equal(c.get('c'), 3);
    assert.equal(c.size, 2);
    c.clear();
    assert.equal(c.size, 0);
});

test('normalizeSnapshot maps the contract keys', () => {
    const s = normalizeSnapshot(base);
    assert.equal(s.revision, 5);
    assert.equal(s.status, 'playing');
    assert.equal(s.trackId, 'dQw4w9WgXcQ');
    assert.equal(s.title, 'Song');
    assert.equal(s.durationMs, 200000);
    assert.equal(s.volume, 70);
    assert.equal(s.liked, 'liked');
    assert.equal(s.tuiOpen, true);
    assert.equal(s.coverUrl, 'https://i.ytimg.com/vi/x/hq.jpg');
    assert.equal(s.errorCode, null);
    assert.ok(s.capabilities.includes('seek'));
});

test('normalizeSnapshot handles absent optional keys and hostile values', () => {
    const s = normalizeSnapshot({revision: 1, status: 'stopped', volume_percent: 250});
    assert.equal(s.title, null);
    assert.equal(s.album, null);
    assert.equal(s.durationMs, null);
    assert.equal(s.coverUrl, null);
    assert.equal(s.volume, 100);
    assert.equal(s.liked, 'unknown');
    assert.deepEqual(s.capabilities, []);

    const h = normalizeSnapshot({
        ...base,
        status: 'exploding',
        liked: 'maybe',
        cover_url: 'http://insecure/x.jpg',
        title: `evil‮${'t'.repeat(1000)}`,
        capabilities: ['seek', 'rm_rf', 'seek', 7],
        position_ms: -10,
        duration_ms: -1,
        volume_percent: -5,
        error_code: 'weird',
        error_message: 'x'.repeat(1000),
    });
    assert.equal(h.status, 'stopped');
    assert.equal(h.liked, 'unknown');
    assert.equal(h.coverUrl, null);
    assert.equal(Array.from(h.title).length, 120);
    assert.deepEqual(h.capabilities, ['seek']);
    assert.equal(h.positionMs, 0);
    assert.equal(h.durationMs, null);
    assert.equal(h.volume, 0);
    assert.equal(h.errorCode, null);
    assert.equal(Array.from(h.errorMessage).length, 200);
});

test('normalizeSnapshot rejects unusable input and other schema versions', () => {
    assert.equal(normalizeSnapshot(null), null);
    assert.equal(normalizeSnapshot('x'), null);
    assert.equal(normalizeSnapshot([]), null);
    assert.equal(normalizeSnapshot({status: 'playing'}), null); // no revision
    assert.equal(normalizeSnapshot({...base, schema_version: 2}), null);
    assert.notEqual(normalizeSnapshot({...base, schema_version: 1}), null);
    assert.notEqual(normalizeSnapshot({...base, schema_version: undefined}), null);
});

test('shouldAcceptRevision drops old and equal revisions, accepts after resync', () => {
    assert.equal(shouldAcceptRevision(null, 1), true); // first sync / daemon restarted
    assert.equal(shouldAcceptRevision(5, 6), true);
    assert.equal(shouldAcceptRevision(5, 5), false);
    assert.equal(shouldAcceptRevision(5, 4), false);
    assert.equal(shouldAcceptRevision(5, 5, true), true); // explicit re-anchor
    assert.equal(shouldAcceptRevision(5, 4, true), false);
    assert.equal(shouldAcceptRevision(5, NaN), false);
    assert.equal(shouldAcceptRevision(5, undefined), false);
});

test('interpolatePosition advances only while playing, clamps to duration', () => {
    const common = {positionMs: 10_000, durationMs: 60_000, receivedAtUs: 1_000_000};
    assert.equal(interpolatePosition({...common, status: 'playing', nowUs: 3_500_000}), 12_500);
    assert.equal(interpolatePosition({...common, status: 'paused', nowUs: 9_000_000}), 10_000);
    assert.equal(interpolatePosition({...common, status: 'stopped', nowUs: 9_000_000}), 10_000);
    assert.equal(interpolatePosition({...common, status: 'buffering', nowUs: 9_000_000}), 10_000);
    assert.equal(interpolatePosition({...common, status: 'playing', nowUs: 500_000_000}), 60_000);
    // Unknown duration: no clamp.
    assert.equal(interpolatePosition({
        status: 'playing', positionMs: 0, durationMs: null, receivedAtUs: 0, nowUs: 5_000_000,
    }), 5_000);
    // Clock going backwards never rewinds below the anchor.
    assert.equal(interpolatePosition({...common, status: 'playing', nowUs: 0}), 10_000);
    assert.equal(interpolatePosition({
        status: 'playing', positionMs: NaN, durationMs: null, receivedAtUs: 0, nowUs: 0,
    }), 0);
});

test('needsTicker: wake up only for playing + open menu', () => {
    assert.equal(needsTicker('playing', true), true);
    assert.equal(needsTicker('playing', false), false);
    for (const ui of ['offline', 'idle', 'buffering', 'paused', 'error'])
        assert.equal(needsTicker(ui, true), false, ui);
});

test('progressFraction', () => {
    assert.equal(progressFraction(50, 100), 0.5);
    assert.equal(progressFraction(500, 100), 1);
    assert.equal(progressFraction(-5, 100), 0);
    assert.equal(progressFraction(5, null), 0);
    assert.equal(progressFraction(5, 0), 0);
});

test('backoffDelayMs grows 0.5s -> 30s and is capped', () => {
    assert.deepEqual([0, 1, 2, 3, 4, 5, 6, 7].map(n => backoffDelayMs(n)),
        [500, 1000, 2000, 4000, 8000, 16000, 30000, 30000]);
    assert.equal(backoffDelayMs(1000), BACKOFF_MAX_MS);
    assert.equal(backoffDelayMs(-3), 500);
    assert.equal(backoffDelayMs(0, () => 1), 600); // +20% jitter
    assert.equal(backoffDelayMs(6, () => 1), BACKOFF_MAX_MS);
    assert.equal(backoffDelayMs(0, () => 5), 600); // jitter input clamped
});

test('trackObjectPath encodes non-alphanumeric bytes as _xx', () => {
    assert.equal(trackObjectPath('dQw4w9WgXcQ'),
        '/io/github/jeansbitencourt/YtmRs/track/dQw4w9WgXcQ');
    assert.equal(trackObjectPath('ab-c_d'),
        '/io/github/jeansbitencourt/YtmRs/track/ab_2dc_5fd');
    assert.equal(trackObjectPath('é'), '/io/github/jeansbitencourt/YtmRs/track/_c3_a9');
    assert.equal(trackObjectPath(''), null);
    assert.equal(trackObjectPath(null), null);
});

test('deriveView: offline', () => {
    const v = deriveView(null);
    assert.equal(v.ui, 'offline');
    assert.equal(v.online, false);
    assert.equal(v.can.openTui, true);
    for (const k of ['playPause', 'next', 'previous', 'stop', 'seek', 'volume', 'like'])
        assert.equal(v.can[k], false, k);
});

test('deriveView: one UI state per snapshot status / error', () => {
    const ui = patch => deriveView(normalizeSnapshot({...base, ...patch})).ui;
    assert.equal(ui({status: 'playing'}), 'playing');
    assert.equal(ui({status: 'paused'}), 'paused');
    assert.equal(ui({status: 'buffering'}), 'buffering');
    assert.equal(ui({status: 'stopped'}), 'idle');
    assert.equal(ui({status: 'playing', error_code: 'playback_error'}), 'error');
    // error_message alone (e.g. a like failure) is not a playback error.
    assert.equal(ui({status: 'playing', error_message: 'like failed'}), 'playing');
});

test('deriveView: seek only with capability, track and known duration', () => {
    const seek = patch => deriveView(normalizeSnapshot({...base, ...patch})).can.seek;
    assert.equal(seek({}), true);
    assert.equal(seek({capabilities: ['play_pause']}), false);
    assert.equal(seek({duration_ms: undefined}), false);
    assert.equal(seek({track_id: undefined}), false);
});

test('deriveView: like disabled without capability/track or when unavailable', () => {
    const like = patch => deriveView(normalizeSnapshot({...base, ...patch})).can.like;
    assert.equal(like({}), true);
    assert.equal(like({liked: 'unavailable'}), false);
    assert.equal(like({capabilities: ['play_pause']}), false);
    assert.equal(like({track_id: undefined, title: undefined, liked: 'unknown'}), false);
});
