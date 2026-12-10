// SPDX-License-Identifier: MIT
//
// YTM-RS GNOME Shell extension (GJS / ESM, GNOME Shell 45+ extension API).
//
// EXPERIMENTAL: written against the documented ESM extension API but NOT yet
// tested in a real GNOME Shell session. See README.md.
//
// Architecture:
//   lib.js       pure logic (unit-tested with node)
//   client.js    async D-Bus client (private API + MPRIS)
//   cover.js     bounded async cover loader
//   extension.js UI (this file): PanelMenu.Button + PopupMenu

import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import Pango from 'gi://Pango';
import St from 'gi://St';

import {Extension, gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';
import {Slider} from 'resource:///org/gnome/shell/ui/slider.js';

import {YtmClient, remoteErrorKind} from './client.js';
import {CoverLoader} from './cover.js';
import {
    UI_STATES, deriveView, format, formatTime, needsTicker, progressFraction,
} from './lib.js';

const SOURCE_PREFIX = '[ytm-rs@jeansbitencourt.github.io]';
const PLACEHOLDER_ICON = 'audio-x-generic-symbolic';
const COVER_SIZE = 64;

const STATE_ICONS = {
    offline: ['audio-x-generic-symbolic'],
    idle: ['audio-x-generic-symbolic'],
    buffering: ['content-loading-symbolic', 'audio-x-generic-symbolic'],
    playing: ['media-playback-start-symbolic', 'audio-x-generic-symbolic'],
    paused: ['media-playback-pause-symbolic', 'audio-x-generic-symbolic'],
    error: ['dialog-warning-symbolic', 'audio-x-generic-symbolic'],
};

function stateLabel(ui) {
    switch (ui) {
    case 'offline': return _('Offline');
    case 'buffering': return _('Buffering…');
    case 'playing': return _('Playing');
    case 'paused': return _('Paused');
    case 'error': return _('Playback error');
    default: return _('Idle');
    }
}

function volumeIconName(percent) {
    if (percent <= 0)
        return 'audio-volume-muted-symbolic';
    if (percent < 34)
        return 'audio-volume-low-symbolic';
    if (percent < 67)
        return 'audio-volume-medium-symbolic';
    return 'audio-volume-high-symbolic';
}

function plainLabel(styleClass) {
    const label = new St.Label({style_class: styleClass, x_expand: true});
    label.clutter_text.use_markup = false; // metadata is untrusted: never markup
    label.clutter_text.ellipsize = Pango.EllipsizeMode.END;
    return label;
}

const Indicator = GObject.registerClass(
class YtmRsIndicator extends PanelMenu.Button {
    /**
     * @param {string} name accessible/menu name
     * @param {object} actions callbacks provided by the extension
     */
    _init(name, actions) {
        super._init(0.5, name, false);

        this._actions = actions;
        this._view = deriveView(null);
        this._handlers = [];
        this._destroyed = false;
        this._syncing = false;
        this._tickId = 0;
        this._flashId = 0;
        this._volumeTimerId = 0;
        this._seekTimerId = 0;
        this._volumeDragging = false;
        this._seekDragging = false;
        this._volumeLockUntilUs = 0;
        this._seekLockUntilUs = 0;
        this._coverUrl = null;
        this._coverIcon = null;
        this._flashText = null;

        this.add_style_class_name('ytmrs-button');

        this._icon = new St.Icon({style_class: 'system-status-icon ytmrs-icon'});
        this.add_child(this._icon);

        this._buildMenu();
        this._connect(this.menu, 'open-state-changed', (_menu, open) => this._onMenuOpen(open));

        this.update(this._view, null);
    }

    // -- construction -----------------------------------------------------------

    _connect(object, signal, callback) {
        this._handlers.push([object, object.connect(signal, callback)]);
    }

    _buildMenu() {
        // Header: cover + texts
        const header = new PopupMenu.PopupBaseMenuItem({reactive: false, can_focus: false});
        const headerBox = new St.BoxLayout({style_class: 'ytmrs-header', x_expand: true});

        this._coverBin = new St.Bin({style_class: 'ytmrs-cover', y_align: Clutter.ActorAlign.START});
        this._coverIconWidget = new St.Icon({icon_name: PLACEHOLDER_ICON, icon_size: COVER_SIZE});
        this._coverBin.set_child(this._coverIconWidget);
        headerBox.add_child(this._coverBin);

        const texts = new St.BoxLayout({
            style_class: 'ytmrs-texts',
            orientation: Clutter.Orientation.VERTICAL,
            x_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._titleLabel = plainLabel('ytmrs-title');
        this._artistLabel = plainLabel('ytmrs-artist');
        this._albumLabel = plainLabel('ytmrs-album');
        this._statusLabel = plainLabel('ytmrs-status');
        this._detailLabel = plainLabel('ytmrs-detail');
        for (const label of [this._titleLabel, this._artistLabel, this._albumLabel,
            this._statusLabel, this._detailLabel])
            texts.add_child(label);
        headerBox.add_child(texts);
        header.add_child(headerBox);
        this.menu.addMenuItem(header);

        // Progress
        const progressItem = new PopupMenu.PopupBaseMenuItem({activate: false});
        this._elapsedLabel = new St.Label({style_class: 'ytmrs-time', y_align: Clutter.ActorAlign.CENTER});
        this._durationLabel = new St.Label({style_class: 'ytmrs-time', y_align: Clutter.ActorAlign.CENTER});
        this._progress = new Slider(0);
        this._progress.add_style_class_name('ytmrs-progress');
        this._progress.x_expand = true;
        this._progress.accessible_name = _('Position');
        progressItem.add_child(this._elapsedLabel);
        progressItem.add_child(this._progress);
        progressItem.add_child(this._durationLabel);
        this._forwardKeys(progressItem, this._progress);
        this.menu.addMenuItem(progressItem);
        this._connect(this._progress, 'notify::value', () => this._onSeekValue());
        this._connect(this._progress, 'drag-begin', () => {
            this._seekDragging = true;
        });
        this._connect(this._progress, 'drag-end', () => {
            this._seekDragging = false;
            this._commitSeek();
        });

        // Transport controls
        const controls = new PopupMenu.PopupBaseMenuItem({reactive: false, can_focus: false});
        const controlsBox = new St.BoxLayout({
            style_class: 'ytmrs-controls',
            x_expand: true,
            x_align: Clutter.ActorAlign.CENTER,
        });
        this._prevButton = this._controlButton('media-skip-backward-symbolic', _('Previous'),
            () => this._actions.previous());
        this._playButton = this._controlButton('media-playback-start-symbolic', _('Play'),
            () => this._actions.playPause());
        this._nextButton = this._controlButton('media-skip-forward-symbolic', _('Next'),
            () => this._actions.next());
        this._likeButton = this._controlButton('non-starred-symbolic', _('Add to favorites'),
            () => this._actions.toggleLike());
        for (const button of [this._prevButton, this._playButton, this._nextButton, this._likeButton])
            controlsBox.add_child(button);
        controls.add_child(controlsBox);
        this.menu.addMenuItem(controls);

        // Volume
        const volumeItem = new PopupMenu.PopupBaseMenuItem({activate: false});
        this._volumeIcon = new St.Icon({
            icon_name: 'audio-volume-high-symbolic',
            style_class: 'popup-menu-icon',
        });
        this._volumeSlider = new Slider(0);
        this._volumeSlider.x_expand = true;
        this._volumeSlider.accessible_name = _('Volume');
        this._volumeLabel = new St.Label({style_class: 'ytmrs-time', y_align: Clutter.ActorAlign.CENTER});
        volumeItem.add_child(this._volumeIcon);
        volumeItem.add_child(this._volumeSlider);
        volumeItem.add_child(this._volumeLabel);
        this._forwardKeys(volumeItem, this._volumeSlider);
        this.menu.addMenuItem(volumeItem);
        this._connect(this._volumeSlider, 'notify::value', () => this._onVolumeValue());
        this._connect(this._volumeSlider, 'drag-begin', () => {
            this._volumeDragging = true;
        });
        this._connect(this._volumeSlider, 'drag-end', () => {
            this._volumeDragging = false;
            this._commitVolume();
        });

        this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());

        this._openItem = this.menu.addAction(_('Open YTM-RS'), () => this._actions.openTui());
        this._stopItem = this.menu.addAction(_('Stop playback'), () => this._actions.stop());
    }

    _controlButton(iconName, accessibleName, onClick) {
        const button = new St.Button({
            style_class: 'message-media-control ytmrs-control',
            can_focus: true,
            reactive: true,
            track_hover: true,
            accessible_name: accessibleName,
            child: new St.Icon({icon_name: iconName, icon_size: 16}),
        });
        this._connect(button, 'clicked', () => {
            if (button.reactive)
                onClick();
        });
        return button;
    }

    // Slider inside a non-activatable menu item: route keyboard input to it
    // (same approach the shell used for its own volume menu).
    _forwardKeys(item, slider) {
        this._connect(item, 'key-press-event', (_actor, event) => slider.emit('key-press-event', event));
    }

    _setEnabled(button, enabled) {
        button.reactive = enabled;
        button.can_focus = enabled;
        if (enabled)
            button.remove_style_class_name('ytmrs-disabled');
        else
            button.add_style_class_name('ytmrs-disabled');
    }

    _setSlider(slider, value) {
        this._syncing = true;
        try {
            slider.value = Math.max(0, Math.min(1, value));
        } finally {
            this._syncing = false;
        }
    }

    _setText(label, text) {
        const value = text ?? '';
        label.set_text(value); // plain text; never set_markup
        label.visible = value !== '';
    }

    // -- public API --------------------------------------------------------------

    /**
     * @param {object} view lib.deriveView() result
     * @param {Gio.Icon|null} coverIcon cached cover for view.coverUrl, if any
     */
    update(view, coverIcon) {
        if (this._destroyed)
            return;
        this._view = view;

        for (const ui of UI_STATES) {
            if (ui === view.ui) {
                this.add_style_class_name(`ytmrs-state-${ui}`);
            } else {
                this.remove_style_class_name(`ytmrs-state-${ui}`);
            }
        }
        this._icon.gicon = Gio.ThemedIcon.new_from_names(STATE_ICONS[view.ui]);

        // Texts (plain)
        const noTrack = view.title === null;
        this._setText(this._titleLabel, view.title ??
            (view.online ? _('Nothing playing') : _('YTM-RS is not running')));
        this._setText(this._artistLabel, view.artist ??
            (noTrack && !view.online ? _('Open YTM-RS to start the player.') : ''));
        this._setText(this._albumLabel, view.album);
        this._setText(this._statusLabel, stateLabel(view.ui));
        this._updateDetail();

        // Accessible name (acts as tooltip text for assistive technologies)
        let summary = stateLabel(view.ui);
        if (view.title !== null)
            summary += view.artist !== null ? `, ${view.title} — ${view.artist}` : `, ${view.title}`;
        this.accessible_name = format(_('YTM-RS: %s'), summary);

        // Cover: only touch the widget when the URL actually changed
        if (view.coverUrl !== this._coverUrl) {
            this._coverUrl = view.coverUrl;
            this._coverIcon = coverIcon;
            this._applyCover();
        } else if (coverIcon && !this._coverIcon) {
            this._coverIcon = coverIcon;
            this._applyCover();
        }

        // Controls
        const playing = view.ui === 'playing' || view.ui === 'buffering';
        this._playButton.child.icon_name = playing
            ? 'media-playback-pause-symbolic' : 'media-playback-start-symbolic';
        this._playButton.accessible_name = playing ? _('Pause') : _('Play');
        this._setEnabled(this._prevButton, view.can.previous);
        this._setEnabled(this._playButton, view.can.playPause);
        this._setEnabled(this._nextButton, view.can.next);

        const liked = view.liked === 'liked';
        this._likeButton.child.icon_name = liked ? 'starred-symbolic' : 'non-starred-symbolic';
        this._likeButton.accessible_name = liked ? _('Remove from favorites') : _('Add to favorites');
        this._setEnabled(this._likeButton, view.can.like);
        if (liked)
            this._likeButton.add_style_class_name('ytmrs-liked');
        else
            this._likeButton.remove_style_class_name('ytmrs-liked');

        this._stopItem.setSensitive(view.can.stop);

        // Seek only when the daemon advertises it; otherwise a read-only bar.
        this._progress.reactive = view.can.seek;
        this._progress.can_focus = view.can.seek;
        if (view.can.seek)
            this._progress.remove_style_class_name('ytmrs-progress-readonly');
        else
            this._progress.add_style_class_name('ytmrs-progress-readonly');

        // Volume
        this._volumeSlider.reactive = view.can.volume;
        this._volumeSlider.can_focus = view.can.volume;
        if (view.volume !== null && !this._volumeDragging &&
            GLib.get_monotonic_time() >= this._volumeLockUntilUs) {
            this._setSlider(this._volumeSlider, view.volume / 100);
            this._volumeIcon.icon_name = volumeIconName(view.volume);
            this._volumeLabel.set_text(`${view.volume}%`);
        }

        this._renderProgress();
        this._syncTicker();
    }

    /** A cover finished loading for `url`. */
    setCover(url, icon) {
        if (this._destroyed || url !== this._coverUrl)
            return;
        this._coverIcon = icon;
        this._applyCover();
    }

    /** Transient message (command failed, etc.), shown in the header for a few seconds. */
    flash(text) {
        if (this._destroyed)
            return;
        this._flashText = text;
        this._updateDetail();
        if (this._flashId)
            GLib.Source.remove(this._flashId);
        this._flashId = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, 4, () => {
            this._flashId = 0;
            this._flashText = null;
            if (!this._destroyed)
                this._updateDetail();
            return GLib.SOURCE_REMOVE;
        });
        GLib.Source.set_name_by_id(this._flashId, `${SOURCE_PREFIX} flash`);
    }

    // -- rendering helpers ---------------------------------------------------------

    _updateDetail() {
        const text = this._flashText ?? this._view.errorText;
        this._setText(this._detailLabel, text);
    }

    _applyCover() {
        if (this._coverIcon) {
            this._coverIconWidget.gicon = this._coverIcon;
            this._coverIconWidget.icon_size = COVER_SIZE;
            this._coverBin.remove_style_class_name('ytmrs-cover-placeholder');
        } else {
            this._coverIconWidget.gicon = Gio.ThemedIcon.new(PLACEHOLDER_ICON);
            this._coverIconWidget.icon_size = COVER_SIZE;
            this._coverBin.add_style_class_name('ytmrs-cover-placeholder');
        }
    }

    _renderProgress() {
        if (this._destroyed || this._seekDragging)
            return;
        if (GLib.get_monotonic_time() < this._seekLockUntilUs)
            return;
        const view = this._view;
        const position = view.online ? this._actions.position() : 0;
        this._elapsedLabel.set_text(formatTime(position));
        this._durationLabel.set_text(view.durationMs !== null ? formatTime(view.durationMs) : '--:--');
        this._setSlider(this._progress, progressFraction(position, view.durationMs));
    }

    _onMenuOpen(open) {
        if (open) {
            // Re-anchor once per opening; covers suspend/resume drift. No polling.
            this._actions.refresh();
            this._renderProgress();
        }
        this._syncTicker();
    }

    _syncTicker() {
        const need = needsTicker(this._view.ui, this.menu.isOpen);
        if (need && !this._tickId) {
            this._tickId = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, 1, () => {
                this._renderProgress();
                return GLib.SOURCE_CONTINUE;
            });
            GLib.Source.set_name_by_id(this._tickId, `${SOURCE_PREFIX} progress tick`);
        } else if (!need && this._tickId) {
            GLib.Source.remove(this._tickId);
            this._tickId = 0;
        }
    }

    // -- user input ------------------------------------------------------------------

    _onVolumeValue() {
        if (this._syncing || this._destroyed)
            return;
        const percent = Math.round(this._volumeSlider.value * 100);
        this._volumeLabel.set_text(`${percent}%`);
        this._volumeIcon.icon_name = volumeIconName(percent);
        this._volumeLockUntilUs = GLib.get_monotonic_time() + 700 * 1000;
        if (this._volumeDragging)
            return; // committed on drag-end
        this._debounce('_volumeTimerId', 150, () => this._commitVolume());
    }

    _commitVolume() {
        this._clearTimer('_volumeTimerId');
        if (this._destroyed || !this._view.can.volume)
            return;
        this._volumeLockUntilUs = GLib.get_monotonic_time() + 700 * 1000;
        this._actions.setVolume(Math.round(this._volumeSlider.value * 100));
    }

    _onSeekValue() {
        if (this._syncing || this._destroyed || !this._view.can.seek)
            return;
        const duration = this._view.durationMs;
        if (duration !== null)
            this._elapsedLabel.set_text(formatTime(this._progress.value * duration));
        if (this._seekDragging)
            return; // committed on drag-end
        this._debounce('_seekTimerId', 250, () => this._commitSeek());
    }

    _commitSeek() {
        this._clearTimer('_seekTimerId');
        const view = this._view;
        if (this._destroyed || !view.can.seek || view.durationMs === null)
            return;
        this._seekLockUntilUs = GLib.get_monotonic_time() + 800 * 1000;
        this._actions.seek(view.trackId, this._progress.value * view.durationMs);
    }

    _debounce(field, ms, callback) {
        this._clearTimer(field);
        this[field] = GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, () => {
            this[field] = 0;
            callback();
            return GLib.SOURCE_REMOVE;
        });
        GLib.Source.set_name_by_id(this[field], `${SOURCE_PREFIX} debounce`);
    }

    _clearTimer(field) {
        if (this[field]) {
            GLib.Source.remove(this[field]);
            this[field] = 0;
        }
    }

    // -- teardown ----------------------------------------------------------------------

    destroy() {
        if (this._destroyed)
            return;
        this._destroyed = true;

        for (const field of ['_tickId', '_flashId', '_volumeTimerId', '_seekTimerId'])
            this._clearTimer(field);

        for (const [object, id] of this._handlers) {
            try {
                object.disconnect(id);
            } catch (_e) {
                // already gone
            }
        }
        this._handlers = [];
        this._actions = null;
        this._coverIcon = null;
        this._view = null;

        super.destroy();
    }
});

export default class YtmRsExtension extends Extension {
    enable() {
        if (this._indicator)
            return; // idempotent

        this._cancellable = new Gio.Cancellable();
        this._view = deriveView(null);
        this._launchCooldownId = 0;

        this._cover = new CoverLoader();
        this._client = new YtmClient(state => this._onState(state));
        this._indicator = new Indicator(this.metadata.name ?? 'YTM-RS', {
            playPause: () => this._run(this._client.playPause()),
            next: () => this._run(this._client.next()),
            previous: () => this._run(this._client.previous()),
            stop: () => this._run(this._client.stopPlayback()),
            toggleLike: () => this._run(this._client.toggleLike()),
            setVolume: percent => this._run(this._client.setVolume(percent)),
            seek: (trackId, ms) => this._run(this._client.setPosition(trackId, ms)),
            openTui: () => this._openTui(),
            position: () => this._client.positionMs(),
            refresh: () => this._client.refresh(),
        });
        Main.panel.addToStatusArea(this.uuid, this._indicator);

        this._client.start();
    }

    disable() {
        this._cancellable?.cancel();
        this._cancellable = null;

        if (this._launchCooldownId) {
            GLib.Source.remove(this._launchCooldownId);
            this._launchCooldownId = 0;
        }

        this._client?.stop();
        this._client = null;

        this._cover?.destroy();
        this._cover = null;

        this._indicator?.destroy();
        this._indicator = null;

        this._view = null;
    }

    // -- state ---------------------------------------------------------------------------

    _onState(state) {
        if (!this._indicator)
            return;
        const wasOnline = this._view?.online === true;
        this._view = deriveView(state);
        const view = this._view;

        if (view.online && !wasOnline)
            this._cover.resetFailures();

        let icon = null;
        if (view.coverUrl) {
            icon = this._cover.cached(view.coverUrl);
            if (!icon) {
                this._cover.fetch(view.coverUrl, (url, loaded) => {
                    this._indicator?.setCover(url, loaded);
                });
            }
        }
        this._indicator.update(view, icon);
    }

    // -- commands --------------------------------------------------------------------------

    _run(promise) {
        promise.catch(error => this._reportError(error));
    }

    _reportError(error) {
        if (!this._indicator)
            return;
        if (error instanceof GLib.Error &&
            error.matches(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED))
            return;
        switch (remoteErrorKind(error)) {
        case 'QueueFull':
            this._indicator.flash(_('YTM-RS is busy, try again.'));
            break;
        case 'Unavailable':
            this._indicator.flash(_('Not available right now.'));
            break;
        default:
            this._indicator.flash(_('The command failed.'));
        }
    }

    _openTui() {
        const state = this._client?.state;
        // Online with the API: let the daemon launch it. Otherwise (offline, or the
        // call fails) run `ytm-rs launch`, which never starts playback.
        if (this._client?.online && state?.capabilities.includes('open_tui')) {
            this._client.openTui().catch(error => {
                if (error instanceof GLib.Error &&
                    error.matches(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED))
                    return;
                this._launchProcess();
            });
            return;
        }
        this._launchProcess();
    }

    // Plain argv, no shell, no metadata anywhere near the command line.
    _launchProcess() {
        if (this._launchCooldownId || !this._indicator)
            return; // ignore double clicks while the launcher is starting

        const flags = Gio.SubprocessFlags.STDOUT_SILENCE | Gio.SubprocessFlags.STDERR_SILENCE;
        let process = null;
        try {
            process = Gio.Subprocess.new(['ytm-rs', 'launch'], flags);
        } catch (_e) {
            // The shell's PATH may lack ~/.local/bin; try the per-user install location.
            try {
                const local = GLib.build_filenamev([GLib.get_home_dir(), '.local', 'bin', 'ytm-rs']);
                process = Gio.Subprocess.new([local, 'launch'], flags);
            } catch (_e2) {
                this._indicator.flash(_('Could not start YTM-RS. Is it installed?'));
                return;
            }
        }

        process.wait_check_async(this._cancellable, (proc, res) => {
            try {
                proc.wait_check_finish(res);
            } catch (e) {
                if (e instanceof GLib.Error && e.matches(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED))
                    return;
                this._indicator?.flash(_('Could not start YTM-RS.'));
            }
        });

        this._launchCooldownId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 1500, () => {
            this._launchCooldownId = 0;
            return GLib.SOURCE_REMOVE;
        });
        GLib.Source.set_name_by_id(this._launchCooldownId, `${SOURCE_PREFIX} launch cooldown`);
    }
}
