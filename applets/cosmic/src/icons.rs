// SPDX-License-Identifier: MIT

//! Own symbolic icons, embedded in the binary (no icon-theme lookup needed for the
//! panel button). `symbolic(true)` lets libcosmic recolor them with the panel's theme.

use cosmic::widget::icon::{self, Handle};
use ytm_protocol::view::IconKind;

const IDLE: &[u8] = include_bytes!("../data/icons/io.github.jeansbitencourt.YtmRsApplet-symbolic.svg");
const OFFLINE: &[u8] = include_bytes!("../data/icons/ytm-rs-offline-symbolic.svg");
const BUFFERING: &[u8] = include_bytes!("../data/icons/ytm-rs-buffering-symbolic.svg");
const PLAYING: &[u8] = include_bytes!("../data/icons/ytm-rs-playing-symbolic.svg");
const PAUSED: &[u8] = include_bytes!("../data/icons/ytm-rs-paused-symbolic.svg");
const ERROR: &[u8] = include_bytes!("../data/icons/ytm-rs-error-symbolic.svg");

pub struct Icons {
    idle: Handle,
    offline: Handle,
    buffering: Handle,
    playing: Handle,
    paused: Handle,
    error: Handle,
}

fn symbolic(bytes: &'static [u8]) -> Handle {
    icon::from_svg_bytes(bytes).symbolic(true)
}

impl Icons {
    pub fn load() -> Self {
        Self {
            idle: symbolic(IDLE),
            offline: symbolic(OFFLINE),
            buffering: symbolic(BUFFERING),
            playing: symbolic(PLAYING),
            paused: symbolic(PAUSED),
            error: symbolic(ERROR),
        }
    }

    pub fn get(&self, kind: IconKind) -> Handle {
        match kind {
            IconKind::Offline => &self.offline,
            IconKind::Idle => &self.idle,
            IconKind::Buffering => &self.buffering,
            IconKind::Playing => &self.playing,
            IconKind::Paused => &self.paused,
            IconKind::Error => &self.error,
        }
        .clone()
    }
}
