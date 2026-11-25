// SPDX-License-Identifier: MIT
//
// Pure logic for the YTM-RS GNOME Shell extension.
//
// This module MUST NOT import anything (no gi://, no resource://) so that it can
// be unit-tested with plain `node --test` (see tests/). Everything that touches
// GLib/Gio/St lives in client.js, cover.js and extension.js.

export const BUS_NAME = 'io.github.jeansbitencourt.YtmRs';
export const OBJECT_PATH = '/io/github/jeansbitencourt/YtmRs';
export const PRIVATE_IFACE = 'io.github.jeansbitencourt.YtmRs.Player1';
export const MPRIS_NAME = 'org.mpris.MediaPlayer2.ytmrs';
export const MPRIS_PATH = '/org/mpris/MediaPlayer2';
export const MPRIS_PLAYER_IFACE = 'org.mpris.MediaPlayer2.Player';
export const SCHEMA_VERSION = 1;

export const STATUSES = ['stopped', 'buffering', 'playing', 'paused'];
export const LIKED_VALUES = ['unknown', 'unavailable', 'liked', 'not_liked'];
export const KNOWN_CAPABILITIES = [
    'play_pause', 'next', 'previous', 'stop', 'seek', 'volume', 'like', 'open_tui',
];
export const ERROR_CODES = ['playback_error', 'video_error'];

export const LIMITS = Object.freeze({
    title: 120,
    artist: 100,
    album: 100,
    errorMessage: 200,
    trackId: 64,
    coverUrl: 2048,
});

// Reconnect backoff (client algorithm, step 4 of docs/desktop/dbus-api.md).
export const BACKOFF_BASE_MS = 500;
export const BACKOFF_MAX_MS = 30000;

export const COVER_MAX_BYTES = 2 * 1024 * 1024;
export const COVER_CACHE_ENTRIES = 6;

// ---------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------

// C0/C1 controls, bidi overrides/isolates, zero-width and BOM characters. Metadata
// is untrusted: none of these may reach the panel (spoofing / layout tricks).
// eslint-disable-next-line no-control-regex
const INVISIBLE_RE = /[\u0000-\u0008\u000B\u000C\u000E-\u001F\u007F-\u009F؜​-‏‪-‮⁠-⁤⁦-⁩﻿]/g;
const SPACE_RE = /[\s ]+/g;

/**
 * Turn an untrusted value into a short single-line plain string.
 * Never returns markup-escaped text: callers must render it as plain text
 * (St.Label.set_text with use_markup=false).
 *
 * @param {unknown} value
 * @param {number} max maximum length in Unicode code points (ellipsis included)
 * @returns {string}
 */
export function sanitizeText(value, max) {
    if (typeof value !== 'string')
        return '';
    let text = value.replace(INVISIBLE_RE, '').replace(SPACE_RE, ' ').trim();
    const chars = Array.from(text);
    if (chars.length > max)
        text = `${chars.slice(0, Math.max(0, max - 1)).join('').trimEnd()}…`;
    return text;
}

/**
 * Minimal printf-style helper for translated strings: replaces each `%s` in order.
 * (Avoids depending on `imports.format`, which is legacy.)
 *
 * @param {string} template
 * @param {...unknown} args
 * @returns {string}
 */
export function format(template, ...args) {
    let i = 0;
    return String(template).replace(/%s/g, () => (i < args.length ? String(args[i++]) : ''));
}

/** mm:ss, or h:mm:ss from one hour up. Accepts milliseconds. */
export function formatTime(ms) {
    const n = Number(ms);
    const total = Number.isFinite(n) ? Math.max(0, Math.floor(n / 1000)) : 0;
    const h = Math.floor(total / 3600);
    const m = Math.floor((total % 3600) / 60);
    const s = total % 60;
    const two = x => (x < 10 ? `0${x}` : `${x}`);
    return h > 0 ? `${h}:${two(m)}:${two(s)}` : `${two(m)}:${two(s)}`;
}

// ---------------------------------------------------------------------------
// Cover URLs
// ---------------------------------------------------------------------------

/**
 * Only `https://` URLs with a real DNS host are accepted. Rejects userinfo
 * (`https://evil@host`), whitespace/control characters, localhost and IP literals
 * (the shell must not be steered to loopback or LAN services by metadata).
 *
 * @param {unknown} url
 * @returns {boolean}
 */
export function isCoverUrlAllowed(url) {
    if (typeof url !== 'string' || url.length === 0 || url.length > LIMITS.coverUrl)
        return false;
    // eslint-disable-next-line no-control-regex
    if (/[\u0000- \u007F-\u009F\\]/.test(url))
        return false;
    const m = /^https:\/\/([^/?#]*)(?:[/?#].*)?$/.exec(url);
    if (!m)
        return false;
    const authority = m[1];
    if (authority === '' || authority.includes('@') || authority.startsWith('['))
        return false;
    const colon = authority.lastIndexOf(':');
    let host = authority;
    if (colon !== -1) {
        const port = authority.slice(colon + 1);
        if (!/^\d{1,5}$/.test(port) || Number(port) > 65535)
            return false;
        host = authority.slice(0, colon);
    }
    host = host.toLowerCase().replace(/\.$/, '');
    if (!/^[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)+$/.test(host))
        return false; // also rejects single-label names such as "localhost"
    if (/^\d+(\.\d+)*$/.test(host))
        return false; // IPv4-looking
    if (host.endsWith('.localhost') || host.endsWith('.local') || host.endsWith('.internal'))
        return false;
    return true;
}

/** Small insertion-ordered LRU used for cover icons. */
export class LruCache {
    constructor(limit) {
        this._limit = Math.max(1, limit | 0);
        this._map = new Map();
    }

    get size() {
        return this._map.size;
    }

    has(key) {
        return this._map.has(key);
    }

    get(key) {
        if (!this._map.has(key))
            return undefined;
        const value = this._map.get(key);
        this._map.delete(key);
        this._map.set(key, value);
        return value;
    }

    set(key, value) {
        this._map.delete(key);
        this._map.set(key, value);
        while (this._map.size > this._limit) {
            const oldest = this._map.keys().next().value;
            this._map.delete(oldest);
        }
    }

    clear() {
        this._map.clear();
    }
}

// ---------------------------------------------------------------------------
// Snapshot handling
// ---------------------------------------------------------------------------

function asNumber(value) {
    const n = typeof value === 'bigint' ? Number(value) : value;
    return typeof n === 'number' && Number.isFinite(n) ? n : null;
}

function optionalText(value, max) {
    const text = sanitizeText(value, max);
    return text === '' ? null : text;
}

/**
 * Validate and normalise a fully unpacked `a{sv}` snapshot (see the contract).
 * Unknown keys are ignored (additive schema changes), invalid values are dropped.
 * Returns null when the input is not a usable snapshot (not an object, or a
 * different major schema version).
 *
 * @param {unknown} raw
 * @returns {object|null}
 */
export function normalizeSnapshot(raw) {
    if (raw === null || typeof raw !== 'object' || Array.isArray(raw))
        return null;

    const schema = asNumber(raw.schema_version);
    if (schema !== null && schema !== SCHEMA_VERSION)
        return null;

    const revision = asNumber(raw.revision);
    if (revision === null || revision < 0)
        return null;

    const status = STATUSES.includes(raw.status) ? raw.status : 'stopped';

    const position = asNumber(raw.position_ms);
    const duration = asNumber(raw.duration_ms);
    const volume = asNumber(raw.volume_percent);

    const caps = Array.isArray(raw.capabilities)
        ? [...new Set(raw.capabilities.filter(c => KNOWN_CAPABILITIES.includes(c)))]
        : [];

    const trackId = typeof raw.track_id === 'string' && raw.track_id.length > 0 &&
        raw.track_id.length <= LIMITS.trackId ? raw.track_id : null;

    const coverUrl = isCoverUrlAllowed(raw.cover_url) ? raw.cover_url : null;

    return {
        revision,
        status,
        trackId,
        title: optionalText(raw.title, LIMITS.title),
        artist: optionalText(raw.artist, LIMITS.artist),
        album: optionalText(raw.album, LIMITS.album),
        coverUrl,
        positionMs: position !== null && position > 0 ? position : 0,
        durationMs: duration !== null && duration > 0 ? duration : null,
        volume: volume === null ? null : Math.max(0, Math.min(100, Math.round(volume))),
        liked: LIKED_VALUES.includes(raw.liked) ? raw.liked : 'unknown',
        tuiOpen: raw.tui_open === true,
        capabilities: caps,
        errorCode: ERROR_CODES.includes(raw.error_code) ? raw.error_code : null,
        errorMessage: optionalText(raw.error_message, LIMITS.errorMessage),
    };
}

/**
 * Revision filter (client algorithm, step 3). `current` is null right after a
 * (re)sync, which accepts anything: a daemon restart resets revisions to 1.
 *
 * @param {number|null} current revision we hold
 * @param {number} incoming revision received
 * @param {boolean} [allowEqual] true for an explicit re-anchoring GetState()
 * @returns {boolean}
 */
export function shouldAcceptRevision(current, incoming, allowEqual = false) {
    if (typeof incoming !== 'number' || !Number.isFinite(incoming))
        return false;
    if (current === null || current === undefined)
        return true;
    return allowEqual ? incoming >= current : incoming > current;
}

// ---------------------------------------------------------------------------
// Progress interpolation
// ---------------------------------------------------------------------------

/**
 * Current position in ms. Only advances while `playing`; clamped to the duration.
 * Times are monotonic microseconds (GLib.get_monotonic_time()).
 */
export function interpolatePosition({status, positionMs, durationMs, receivedAtUs, nowUs}) {
    let pos = Number.isFinite(positionMs) && positionMs > 0 ? positionMs : 0;
    if (status === 'playing' && Number.isFinite(receivedAtUs) && Number.isFinite(nowUs) &&
        nowUs > receivedAtUs)
        pos += (nowUs - receivedAtUs) / 1000;
    if (Number.isFinite(durationMs) && durationMs > 0)
        pos = Math.min(pos, durationMs);
    return Math.max(0, pos);
}

/**
 * The 1 Hz UI timer is only needed while progress is visible AND moving.
 * Nothing wakes up while paused/stopped/offline or with the menu closed.
 */
export function needsTicker(ui, menuOpen) {
    return ui === 'playing' && menuOpen === true;
}

/** 0..1 progress fraction (0 when the duration is unknown). */
export function progressFraction(positionMs, durationMs) {
    if (!(durationMs > 0))
        return 0;
    return Math.max(0, Math.min(1, positionMs / durationMs));
}

// ---------------------------------------------------------------------------
// Backoff
// ---------------------------------------------------------------------------

/**
 * Exponential backoff 0.5 s -> 30 s. `random` (0..1) adds up to +20% jitter and
 * is injectable for tests.
 *
 * @param {number} attempt 0-based failed attempts so far
 * @param {() => number} [random]
 */
export function backoffDelayMs(attempt, random = () => 0) {
    const n = Math.max(0, Math.min(attempt | 0, 30));
    const base = Math.min(BACKOFF_MAX_MS, BACKOFF_BASE_MS * 2 ** n);
    const jitter = base * 0.2 * Math.max(0, Math.min(1, random()));
    return Math.min(BACKOFF_MAX_MS, Math.round(base + jitter));
}

// ---------------------------------------------------------------------------
// MPRIS
// ---------------------------------------------------------------------------

/**
 * MPRIS `TrackId` object path used by the daemon:
 * `/io/github/jeansbitencourt/YtmRs/track/<id>` where every UTF-8 byte of the id
 * outside [A-Za-z0-9] becomes `_xx` (lowercase hex). Returns null without an id.
 */
export function trackObjectPath(trackId) {
    if (typeof trackId !== 'string' || trackId.length === 0)
        return null;
    let out = '';
    for (const byte of new TextEncoder().encode(trackId)) {
        const isAlnum = (byte >= 0x30 && byte <= 0x39) ||
            (byte >= 0x41 && byte <= 0x5a) || (byte >= 0x61 && byte <= 0x7a);
        out += isAlnum ? String.fromCharCode(byte) : `_${byte.toString(16).padStart(2, '0')}`;
    }
    return `${OBJECT_PATH}/track/${out}`;
}

// ---------------------------------------------------------------------------
// View model
// ---------------------------------------------------------------------------

export const UI_STATES = ['offline', 'idle', 'buffering', 'playing', 'paused', 'error'];

/**
 * Derive everything the UI needs from a normalised snapshot (or null = offline).
 * Pure: the same input always yields the same view.
 */
export function deriveView(state) {
    if (state === null || state === undefined) {
        return {
            ui: 'offline',
            online: false,
            title: null,
            artist: null,
            album: null,
            coverUrl: null,
            trackId: null,
            positionMs: 0,
            durationMs: null,
            volume: null,
            liked: 'unavailable',
            tuiOpen: false,
            errorText: null,
            can: {
                playPause: false, next: false, previous: false, stop: false,
                seek: false, volume: false, like: false, openTui: true,
            },
        };
    }

    let ui;
    if (state.errorCode !== null)
        ui = 'error';
    else if (state.status === 'playing')
        ui = 'playing';
    else if (state.status === 'paused')
        ui = 'paused';
    else if (state.status === 'buffering')
        ui = 'buffering';
    else
        ui = 'idle';

    const has = cap => state.capabilities.includes(cap);
    const hasTrack = state.trackId !== null || state.title !== null;

    return {
        ui,
        online: true,
        title: state.title,
        artist: state.artist,
        album: state.album,
        coverUrl: state.coverUrl,
        trackId: state.trackId,
        positionMs: state.positionMs,
        durationMs: state.durationMs,
        volume: state.volume,
        liked: state.liked,
        tuiOpen: state.tuiOpen,
        errorText: state.errorMessage,
        can: {
            playPause: has('play_pause'),
            next: has('next'),
            previous: has('previous'),
            stop: has('stop'),
            seek: has('seek') && state.trackId !== null && state.durationMs !== null,
            volume: has('volume'),
            like: has('like') && hasTrack && state.liked !== 'unavailable',
            openTui: true, // falls back to `ytm-rs launch` when the API is unavailable
        },
    };
}
