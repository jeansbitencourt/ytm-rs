// SPDX-License-Identifier: MIT

use std::time::{Duration, Instant};

use cosmic::iced::platform_specific::shell::wayland::commands::popup::{destroy_popup, get_popup};
use cosmic::iced::{Alignment, ContentFit, Length, Limits, Subscription, window::Id};
use cosmic::prelude::*;
use cosmic::widget;
use cosmic::widget::image::Handle as ImageHandle;
use ytm_protocol::cover::{CoverCache, Entry};
use ytm_protocol::mpris::{CommandError, seek_target_ms};
use ytm_protocol::session::{Session, UpdateOutcome};
use ytm_protocol::snapshot::{Capability, Liked, Snapshot, volume_from_slider};
use ytm_protocol::view::{
    LabelKey, ViewState, format_time, like_enabled, seek_enabled, view_state,
};

use crate::dbus::{self, Command, Event};
use crate::icons::Icons;
use crate::{cover, fl, launch};

const COVER_SIZE: f32 = 72.0;

/// A slider the user is manipulating (or has just released and awaits the daemon's echo).
#[derive(Debug, Clone, Copy)]
struct Slide {
    value: f32,
    dragging: bool,
}

pub struct AppModel {
    core: cosmic::Core,
    popup: Option<Id>,
    icons: Icons,
    session: Session,
    /// Monotonic "now" for interpolation; refreshed by ticks and on every snapshot.
    now: Instant,
    conn: Option<zbus::Connection>,
    covers: CoverCache<ImageHandle>,
    cover_in_flight: Option<String>,
    seek: Option<Slide>,
    volume: Option<Slide>,
    last_error: Option<CommandError>,
    protocol_error: bool,
}

#[derive(Debug, Clone)]
pub enum Message {
    TogglePopup,
    PopupClosed(Id),
    Surface(cosmic::surface::Action<Message>),
    Dbus(Event),
    Tick(Instant),
    Run(Command),
    CommandDone(Result<(), CommandError>),
    OpenTui,
    OpenTuiDone(Result<(), CommandError>),
    SeekChanged(f32),
    SeekReleased,
    VolumeChanged(f32),
    VolumeReleased,
    CoverLoaded(String, Option<Vec<u8>>),
}

fn label(key: LabelKey) -> String {
    match key {
        LabelKey::Offline => fl!("state-offline"),
        LabelKey::Connecting => fl!("state-connecting"),
        LabelKey::Idle => fl!("state-idle"),
        LabelKey::Buffering => fl!("state-buffering"),
        LabelKey::Playing => fl!("state-playing"),
        LabelKey::Paused => fl!("state-paused"),
        LabelKey::Error => fl!("state-error"),
    }
}

fn error_text(err: CommandError) -> String {
    match err {
        CommandError::Unavailable => fl!("err-unavailable"),
        CommandError::QueueFull => fl!("err-queue-full"),
        CommandError::Failed => fl!("err-failed"),
        CommandError::Other => fl!("err-other"),
    }
}

impl AppModel {
    fn snapshot(&self) -> Option<&Snapshot> {
        self.session.snapshot()
    }

    fn run(&self, cmd: Command) -> Task<cosmic::Action<Message>> {
        let Some(conn) = self.conn.clone() else {
            return cosmic::task::message(Message::CommandDone(Err(CommandError::Other)));
        };
        cosmic::task::future(async move { Message::CommandDone(dbus::execute(conn, cmd).await) })
    }

    /// Fetches the current cover if (and only if) it is not cached/known and nothing is in
    /// flight. One download at a time; failures are negatively cached per URL.
    fn fetch_cover_if_needed(&mut self) -> Task<cosmic::Action<Message>> {
        let Some(url) = self.snapshot().and_then(|s| s.cover_url.clone()) else {
            return Task::none();
        };
        // `get` also marks it as recently used.
        if self.covers.get(&url).is_some() || self.cover_in_flight.is_some() {
            return Task::none();
        }
        self.cover_in_flight = Some(url.clone());
        cosmic::task::future(async move {
            let data = cover::fetch(url.clone()).await;
            Message::CoverLoaded(url, data)
        })
    }

    fn tooltip(&self) -> String {
        let state = view_state(&self.session);
        let mut text = format!("YTM-RS · {}", label(state.label()));
        if let Some(s) = self.snapshot()
            && matches!(state, ViewState::Playing | ViewState::Paused | ViewState::Buffering)
            && let Some(title) = &s.title
        {
            text.push_str(" · ");
            text.push_str(title);
            if let Some(artist) = &s.artist {
                text.push_str(" — ");
                text.push_str(artist);
            }
        }
        text
    }

    /// Online: ask the daemon (private API `OpenTui`); if it refuses, fall back to
    /// `ytm-rs launch`. Offline: `ytm-rs launch` directly (never starts playback).
    fn open_tui(&self) -> Task<cosmic::Action<Message>> {
        let can_ipc = self.conn.is_some()
            && self
                .snapshot()
                .is_some_and(|s| s.capabilities.contains(Capability::OpenTui));
        if can_ipc {
            let conn = self.conn.clone().expect("checked above");
            cosmic::task::future(async move {
                Message::OpenTuiDone(dbus::execute(conn, Command::OpenTui).await)
            })
        } else {
            self.launch_fallback()
        }
    }

    fn launch_fallback(&self) -> Task<cosmic::Action<Message>> {
        if launch::launch_tui().is_err() {
            return cosmic::task::message(Message::CommandDone(Err(CommandError::Failed)));
        }
        Task::none()
    }

    fn icon_button<'a>(
        &self,
        name: &'static str,
        tip: String,
        msg: Option<Message>,
    ) -> Element<'a, Message> {
        widget::button::icon(widget::icon::from_name(name).symbolic(true))
            .tooltip(tip.clone())
            .name(tip)
            .on_press_maybe(msg)
            .into()
    }
}

impl cosmic::Application for AppModel {
    type Executor = cosmic::executor::Default;
    type Flags = ();
    type Message = Message;

    const APP_ID: &'static str = "io.github.jeansbitencourt.YtmRsApplet";

    fn core(&self) -> &cosmic::Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut cosmic::Core {
        &mut self.core
    }

    fn init(core: cosmic::Core, _flags: Self::Flags) -> (Self, Task<cosmic::Action<Self::Message>>) {
        let app = AppModel {
            core,
            popup: None,
            icons: Icons::load(),
            session: Session::new(),
            now: Instant::now(),
            conn: None,
            covers: CoverCache::default(),
            cover_in_flight: None,
            seek: None,
            volume: None,
            last_error: None,
            protocol_error: false,
        };
        (app, Task::none())
    }

    fn on_close_requested(&self, id: Id) -> Option<Message> {
        Some(Message::PopupClosed(id))
    }

    /// Panel button: icon per state + tooltip.
    fn view(&self) -> Element<'_, Self::Message> {
        let state = view_state(&self.session);
        let button = self
            .core
            .applet
            .icon_button_from_handle(self.icons.get(state.icon()))
            .on_press(Message::TogglePopup);
        self.core
            .applet
            .applet_tooltip::<Message>(
                button,
                self.tooltip(),
                self.popup.is_some(),
                Message::Surface,
                None,
            )
            .into()
    }

    fn view_window(&self, _id: Id) -> Element<'_, Self::Message> {
        let sp = cosmic::theme::spacing();
        let state = view_state(&self.session);
        let mut col = widget::Column::new().spacing(sp.space_xs).padding(sp.space_s);

        let snap = self.snapshot();

        // Header: cover + texts.
        let cover: Element<'_, Message> = match snap
            .and_then(|s| s.cover_url.as_ref())
            .and_then(|u| self.covers.peek(u))
        {
            Some(Entry::Ready(h)) => widget::image(h.clone())
                .width(Length::Fixed(COVER_SIZE))
                .height(Length::Fixed(COVER_SIZE))
                .content_fit(ContentFit::Cover)
                .into(),
            _ => widget::container(
                widget::icon(self.icons.get(state.icon())).size(40),
            )
            .width(Length::Fixed(COVER_SIZE))
            .height(Length::Fixed(COVER_SIZE))
            .center(Length::Fixed(COVER_SIZE))
            .into(),
        };

        let title = snap
            .and_then(|s| s.title.clone())
            .unwrap_or_else(|| fl!("no-track"));
        let mut texts = widget::Column::new().spacing(2).width(Length::Fill);
        texts = texts.push(widget::text::heading(title));
        if let Some(artist) = snap.and_then(|s| s.artist.clone()) {
            texts = texts.push(widget::text::body(artist));
        }
        if let Some(album) = snap.and_then(|s| s.album.clone()) {
            texts = texts.push(widget::text::caption(album));
        }
        texts = texts.push(widget::text::caption(label(state.label())));

        col = col.push(
            widget::Row::new()
                .spacing(sp.space_s)
                .align_y(Alignment::Center)
                .push(cover)
                .push(texts),
        );

        if self.protocol_error {
            col = col.push(widget::text::caption(fl!("protocol-error")));
        }

        let Some(snap) = snap else {
            // Offline / connecting: only the action that makes sense.
            if self.session.is_offline() {
                col = col.push(widget::text::caption(fl!("offline-hint")));
            }
            col = col.push(
                widget::button::standard(fl!("open-tui")).on_press(Message::OpenTui),
            );
            if let Some(err) = self.last_error {
                col = col.push(widget::text::caption(error_text(err)));
            }
            return self.core.applet.popup_container(col).into();
        };

        // Progress.
        let position = self.session.position_ms(self.now);
        if let Some(duration) = snap.duration_ms {
            let fraction = self.session.progress(self.now).unwrap_or(0.0);
            let bar: Element<'_, Message> = if seek_enabled(snap) && snap.track_id.is_some() {
                let value = self.seek.map_or(fraction, |s| s.value);
                widget::slider(0.0..=1.0, value, Message::SeekChanged)
                    .step(0.001_f32)
                    .on_release(Message::SeekReleased)
                    .into()
            } else {
                widget::progress_bar::determinate_linear(fraction).into()
            };
            let shown = self.seek.filter(|s| s.dragging).map_or(position, |s| {
                seek_target_ms(s.value, duration)
            });
            col = col.push(
                widget::Row::new()
                    .spacing(sp.space_xs)
                    .align_y(Alignment::Center)
                    .push(widget::text::caption(format_time(shown)))
                    .push(bar)
                    .push(widget::text::caption(format_time(duration))),
            );
        } else if snap.has_track() {
            col = col.push(widget::text::caption(format_time(position)));
        }

        // Transport + like.
        let caps = snap.capabilities;
        let playing = state == ViewState::Playing;
        let liked = snap.liked == Liked::Liked;
        let controls = widget::Row::new()
            .spacing(sp.space_xs)
            .align_y(Alignment::Center)
            .push(self.icon_button(
                "media-skip-backward-symbolic",
                fl!("previous"),
                caps.contains(Capability::Previous)
                    .then_some(Message::Run(Command::Previous)),
            ))
            .push(self.icon_button(
                if playing {
                    "media-playback-pause-symbolic"
                } else {
                    "media-playback-start-symbolic"
                },
                if playing { fl!("pause") } else { fl!("play") },
                caps.contains(Capability::PlayPause)
                    .then_some(Message::Run(Command::PlayPause)),
            ))
            .push(self.icon_button(
                "media-skip-forward-symbolic",
                fl!("next"),
                caps.contains(Capability::Next)
                    .then_some(Message::Run(Command::Next)),
            ))
            .push(self.icon_button(
                if liked { "starred-symbolic" } else { "non-starred-symbolic" },
                if liked { fl!("unlike") } else { fl!("like") },
                like_enabled(snap).then_some(Message::Run(Command::ToggleLike)),
            ));
        col = col.push(
            widget::container(controls)
                .width(Length::Fill)
                .align_x(Alignment::Center),
        );

        // Volume (only when the daemon advertises it).
        if caps.contains(Capability::Volume) {
            let value = self
                .volume
                .map_or(snap.volume_percent as f32, |s| s.value);
            col = col.push(
                widget::Row::new()
                    .spacing(sp.space_xs)
                    .align_y(Alignment::Center)
                    .push(widget::icon::from_name("audio-volume-high-symbolic").size(16))
                    .push(
                        widget::slider(0.0..=100.0, value, Message::VolumeChanged)
                            .step(1.0_f32)
                            .on_release(Message::VolumeReleased),
                    )
                    .push(widget::text::caption(format!("{}%", volume_from_slider(value)))),
            );
        }

        // Error from the daemon (already sanitised; shown as plain text).
        if let Some(msg) = &snap.error_message {
            col = col.push(widget::text::caption(msg.clone()));
        }
        if let Some(err) = self.last_error {
            col = col.push(widget::text::caption(error_text(err)));
        }

        // Actions.
        col = col.push(
            widget::Row::new()
                .spacing(sp.space_xs)
                .push(widget::button::standard(fl!("open-tui")).on_press(Message::OpenTui))
                .push(
                    widget::button::destructive(fl!("stop")).on_press_maybe(
                        caps.contains(Capability::Stop)
                            .then_some(Message::Run(Command::Stop)),
                    ),
                ),
        );

        self.core.applet.popup_container(col).into()
    }

    fn subscription(&self) -> Subscription<Self::Message> {
        let mut subs = vec![dbus::subscription().map(Message::Dbus)];
        // The only periodic wake-up: while the popup is visible AND audio is playing.
        if self.popup.is_some() && self.session.is_ticking() {
            subs.push(cosmic::iced::time::every(Duration::from_millis(500)).map(Message::Tick));
        }
        Subscription::batch(subs)
    }

    fn update(&mut self, message: Self::Message) -> Task<cosmic::Action<Self::Message>> {
        match message {
            Message::Surface(a) => {
                return cosmic::task::message(cosmic::Action::Surface(a));
            }
            Message::TogglePopup => {
                return if let Some(p) = self.popup.take() {
                    destroy_popup(p)
                } else {
                    self.now = Instant::now();
                    self.last_error = None;
                    let new_id = Id::unique();
                    self.popup.replace(new_id);
                    let mut popup_settings = self.core.applet.get_popup_settings(
                        self.core.main_window_id().unwrap(),
                        new_id,
                        None,
                        None,
                        None,
                    );
                    popup_settings.positioner.size_limits = Limits::NONE
                        .max_width(372.0)
                        .min_width(300.0)
                        .min_height(120.0)
                        .max_height(1080.0);
                    get_popup(popup_settings)
                };
            }
            Message::PopupClosed(id) => {
                if self.popup.as_ref() == Some(&id) {
                    self.popup = None;
                    self.seek = None;
                    self.volume = None;
                }
            }
            Message::Tick(now) => self.now = now,
            Message::Dbus(event) => return self.on_dbus(event),
            Message::Run(cmd) => return self.run(cmd),
            Message::OpenTui => return self.open_tui(),
            Message::OpenTuiDone(Ok(())) => self.last_error = None,
            Message::OpenTuiDone(Err(_)) => return self.launch_fallback(),
            Message::CommandDone(result) => match result {
                Ok(()) => self.last_error = None,
                Err(err) => {
                    self.last_error = Some(err);
                    self.seek = None;
                    self.volume = None;
                }
            },
            Message::SeekChanged(v) => self.seek = Some(Slide { value: v, dragging: true }),
            Message::SeekReleased => {
                if let Some(slide) = self.seek.as_mut() {
                    slide.dragging = false;
                    let value = slide.value;
                    let target = self.snapshot().and_then(|s| {
                        Some((s.track_id.clone()?, seek_target_ms(value, s.duration_ms?)))
                    });
                    if let Some((video_id, position_ms)) = target {
                        return self.run(Command::SetPosition { video_id, position_ms });
                    }
                    self.seek = None;
                }
            }
            Message::VolumeChanged(v) => self.volume = Some(Slide { value: v, dragging: true }),
            Message::VolumeReleased => {
                if let Some(slide) = self.volume.as_mut() {
                    slide.dragging = false;
                    let percent = volume_from_slider(slide.value);
                    return self.run(Command::SetVolume(percent));
                }
            }
            Message::CoverLoaded(url, data) => {
                if self.cover_in_flight.as_deref() == Some(url.as_str()) {
                    self.cover_in_flight = None;
                }
                match data {
                    Some(bytes) => {
                        let size = bytes.len();
                        self.covers
                            .insert_ready(&url, ImageHandle::from_bytes(bytes), size);
                    }
                    None => self.covers.insert_failed(&url),
                }
                // The track may have changed while downloading.
                return self.fetch_cover_if_needed();
            }
        }
        Task::none()
    }

    fn style(&self) -> Option<cosmic::iced::theme::Style> {
        Some(cosmic::applet::style())
    }
}

impl AppModel {
    fn on_dbus(&mut self, event: Event) -> Task<cosmic::Action<Message>> {
        match event {
            Event::BusConnected(conn) => self.conn = Some(conn),
            Event::BusLost => {
                self.conn = None;
                self.go_offline();
            }
            Event::Offline => self.go_offline(),
            Event::Connecting => {
                self.session.begin_session();
                self.protocol_error = false;
            }
            Event::Incompatible => self.protocol_error = true,
            Event::Snapshot(snapshot) => {
                self.now = Instant::now();
                if self.session.apply_snapshot(*snapshot, self.now) == UpdateOutcome::Applied {
                    self.protocol_error = false;
                    // Drop optimistic slider values once the daemon has spoken,
                    // unless the user is still dragging.
                    if self.seek.is_some_and(|s| !s.dragging) {
                        self.seek = None;
                    }
                    if self.volume.is_some_and(|s| !s.dragging) {
                        self.volume = None;
                    }
                    return self.fetch_cover_if_needed();
                }
            }
        }
        Task::none()
    }

    fn go_offline(&mut self) {
        self.session.set_offline();
        self.seek = None;
        self.volume = None;
    }
}
