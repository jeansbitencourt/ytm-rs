// SPDX-License-Identifier: MIT

//! YTM-RS COSMIC panel applet (EXPERIMENTAL).
//!
//! Talks only to the daemon over the session bus (private API + MPRIS). It never runs
//! MPV and never touches cookies or authentication.

mod app;
mod cover;
mod dbus;
mod i18n;
mod icons;
mod launch;

fn main() -> cosmic::iced::Result {
    let requested_languages = i18n_embed::DesktopLanguageRequester::requested_languages();
    i18n::init(&requested_languages);
    cosmic::applet::run::<app::AppModel>(())
}
