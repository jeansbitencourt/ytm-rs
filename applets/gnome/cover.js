// SPDX-License-Identifier: MIT
//
// Asynchronous, bounded cover-art loader.
//
// * https:// URLs only (lib.isCoverUrlAllowed), also re-checked after redirects.
// * Size cap (COVER_MAX_BYTES), checked on Content-Length and while streaming.
// * Only one request in flight; a new one cancels the previous.
// * Small LRU cache by URL, plus a negative cache so a broken URL is not retried
//   on every state update.
// * destroy() aborts the session, cancels the request and drops the cache.

import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Soup from 'gi://Soup?version=3.0';

import {
    COVER_MAX_BYTES, COVER_CACHE_ENTRIES, LruCache, isCoverUrlAllowed,
} from './lib.js';

const CHUNK = 64 * 1024;
const TIMEOUT_SECONDS = 10;
const FAILED_LIMIT = 16;

export class CoverLoader {
    constructor() {
        this._cache = new LruCache(COVER_CACHE_ENTRIES);
        this._failed = new Set();
        this._session = null;
        this._cancellable = null;
        this._inflightUrl = null;
        this._destroyed = false;
    }

    /** Cached icon (Gio.Icon) or null. Never touches the network. */
    cached(url) {
        return this._cache.get(url) ?? null;
    }

    /**
     * Fetch `url` unless cached/failed/in flight. `callback(url, icon)` is called
     * once on success only. Safe to call on every state update.
     */
    fetch(url, callback) {
        if (this._destroyed || !isCoverUrlAllowed(url))
            return;
        if (this._cache.has(url) || this._failed.has(url) || this._inflightUrl === url)
            return;

        this._cancellable?.cancel();
        const cancellable = new Gio.Cancellable();
        this._cancellable = cancellable;
        this._inflightUrl = url;

        this._download(url, cancellable).then(bytes => {
            if (this._destroyed || cancellable.is_cancelled())
                return;
            this._inflightUrl = null;
            const icon = new Gio.BytesIcon({bytes});
            this._cache.set(url, icon);
            callback(url, icon);
        }).catch(() => {
            if (this._destroyed || cancellable.is_cancelled())
                return;
            this._inflightUrl = null;
            this._markFailed(url);
        });
    }

    /** Forget negative results (e.g. after the daemon reconnects). */
    resetFailures() {
        this._failed.clear();
    }

    destroy() {
        this._destroyed = true;
        this._cancellable?.cancel();
        this._cancellable = null;
        this._session?.abort();
        this._session = null;
        this._cache.clear();
        this._failed.clear();
        this._inflightUrl = null;
    }

    _markFailed(url) {
        if (this._failed.size >= FAILED_LIMIT)
            this._failed.delete(this._failed.values().next().value);
        this._failed.add(url);
    }

    async _download(url, cancellable) {
        if (!this._session) {
            this._session = new Soup.Session({
                timeout: TIMEOUT_SECONDS,
                idle_timeout: TIMEOUT_SECONDS,
                user_agent: 'ytm-rs-gnome-extension',
            });
        }
        const message = Soup.Message.new('GET', url);
        if (message === null)
            throw new Error('invalid url');

        const stream = await new Promise((resolve, reject) => {
            this._session.send_async(message, GLib.PRIORITY_LOW, cancellable, (session, res) => {
                try {
                    resolve(session.send_finish(res));
                } catch (e) {
                    reject(e);
                }
            });
        });

        try {
            if (message.get_status() !== Soup.Status.OK)
                throw new Error('http status');
            if (message.get_uri().get_scheme() !== 'https')
                throw new Error('downgraded to non-https');
            const headers = message.get_response_headers();
            const type = headers.get_content_type()?.[0] ?? '';
            if (!type.startsWith('image/'))
                throw new Error('not an image');
            const length = headers.get_content_length();
            if (length > COVER_MAX_BYTES)
                throw new Error('too large');

            const chunks = [];
            let total = 0;
            for (;;) {
                const bytes = await new Promise((resolve, reject) => {
                    stream.read_bytes_async(CHUNK, GLib.PRIORITY_LOW, cancellable, (s, res) => {
                        try {
                            resolve(s.read_bytes_finish(res));
                        } catch (e) {
                            reject(e);
                        }
                    });
                });
                const size = bytes.get_size();
                if (size === 0)
                    break;
                total += size;
                if (total > COVER_MAX_BYTES)
                    throw new Error('too large');
                chunks.push(bytes.toArray());
            }
            if (total === 0)
                throw new Error('empty');

            const all = new Uint8Array(total);
            let offset = 0;
            for (const chunk of chunks) {
                all.set(chunk, offset);
                offset += chunk.length;
            }
            return new GLib.Bytes(all);
        } finally {
            stream.close_async(GLib.PRIORITY_LOW, null, (s, res) => {
                try {
                    s.close_finish(res);
                } catch (_e) {
                    // ignore
                }
            });
        }
    }
}
