//! Desktop and session detection.
//!
//! Detection is a pure function of a [`SessionEnv`] snapshot plus a [`Probe`] that answers
//! "is this process running for the current user?". That keeps the rules testable with fixtures
//! (`tests/fixtures/detection.tsv`, shared with the shell installer's own tests).
//!
//! Rules (see the integration plan, section 7.2):
//! * the distribution never decides the applet, only the session does;
//! * the desktop is *not* inferred from installed packages;
//! * conflicting evidence yields [`DesktopKind::Ambiguous`] and therefore no panel integration;
//! * a lone `~/.config/omarchy` is not enough to call a session Omarchy.

use serde::Serialize;
use std::fs;
use std::os::unix::fs::MetadataExt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    Wayland,
    X11,
    Tty,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DesktopKind {
    Gnome,
    Kde,
    Cosmic,
    Hyprland,
    /// A graphical session of a desktop without a dedicated integration.
    Other,
    /// SSH / TTY / no verifiable graphical session.
    Headless,
    /// Conflicting evidence between sessions.
    Ambiguous,
}

/// What the installer and the launcher should treat as "the" integration for the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Integration {
    Omarchy,
    Waybar,
    Gnome,
    Kde,
    Cosmic,
    None,
}

impl Integration {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Omarchy => "omarchy",
            Self::Waybar => "waybar",
            Self::Gnome => "gnome",
            Self::Kde => "kde",
            Self::Cosmic => "cosmic",
            Self::None => "none",
        }
    }
}

/// Environment variables relevant to detection.
#[derive(Debug, Clone, Default)]
pub struct SessionEnv {
    pub xdg_current_desktop: String,
    pub xdg_session_desktop: String,
    pub desktop_session: String,
    pub xdg_session_type: String,
    pub hyprland_signature: bool,
    pub wayland_display: bool,
    pub display: bool,
    pub ssh: bool,
}

impl SessionEnv {
    pub fn from_process_env() -> Self {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Self {
        let get = |key: &str| lookup(key).unwrap_or_default();
        let set = |key: &str| lookup(key).is_some_and(|value| !value.is_empty());
        Self {
            xdg_current_desktop: get("XDG_CURRENT_DESKTOP"),
            xdg_session_desktop: get("XDG_SESSION_DESKTOP"),
            desktop_session: get("DESKTOP_SESSION"),
            xdg_session_type: get("XDG_SESSION_TYPE"),
            hyprland_signature: set("HYPRLAND_INSTANCE_SIGNATURE"),
            wayland_display: set("WAYLAND_DISPLAY"),
            display: set("DISPLAY"),
            ssh: set("SSH_CONNECTION") || set("SSH_TTY"),
        }
    }
}

/// Answers questions about processes of the current user.
pub trait Probe {
    fn process_running(&self, name: &str) -> bool;
    /// An Omarchy Shell (Quickshell started with an Omarchy config) is running.
    fn omarchy_shell_running(&self) -> bool;
}

/// Reads `/proc`, restricted to processes owned by the current user.
pub struct ProcProbe;

impl ProcProbe {
    fn own_processes() -> impl Iterator<Item = (String, Vec<u8>)> {
        let own_uid = fs::metadata("/proc/self").map(|meta| meta.uid()).ok();
        let entries = fs::read_dir("/proc").into_iter().flatten().flatten();
        entries.filter_map(move |entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.is_empty() || !name.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let path = entry.path();
            if own_uid != fs::metadata(&path).map(|meta| meta.uid()).ok() {
                return None;
            }
            let comm = fs::read_to_string(path.join("comm")).ok()?;
            let cmdline = fs::read(path.join("cmdline")).unwrap_or_default();
            Some((comm.trim().to_string(), cmdline))
        })
    }
}

impl Probe for ProcProbe {
    fn process_running(&self, name: &str) -> bool {
        Self::own_processes().any(|(comm, _)| comm == name)
    }

    fn omarchy_shell_running(&self) -> bool {
        Self::own_processes().any(|(comm, cmdline)| {
            comm == "quickshell"
                && String::from_utf8_lossy(&cmdline)
                    .to_ascii_lowercase()
                    .contains("omarchy")
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Detection {
    pub desktop: DesktopKind,
    pub session: SessionKind,
    pub omarchy: bool,
    pub waybar_running: bool,
    pub integration: Integration,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Family {
    Gnome,
    Kde,
    Cosmic,
    Hyprland,
    Other,
}

/// Maps one `XDG_*`/`DESKTOP_SESSION` token to a desktop family. `None` means "qualifier or
/// unknown token": it carries no evidence (e.g. `ubuntu`, `pop`).
fn classify_token(raw: &str) -> Option<Family> {
    let token = raw.trim().to_ascii_lowercase();
    match token.as_str() {
        "" | "ubuntu" | "pop" | "fedora" | "default" | "x-generic" => None,
        "gnome" | "gnome-xorg" | "gnome-wayland" | "gnome-classic" | "gnome-flashback" => {
            Some(Family::Gnome)
        }
        "kde" | "plasma" | "plasmax11" | "plasmawayland" | "plasma-wayland" => Some(Family::Kde),
        "cosmic" => Some(Family::Cosmic),
        "hyprland" | "omarchy" => Some(Family::Hyprland),
        "x-cinnamon" | "cinnamon" | "xfce" | "mate" | "lxqt" | "lxde" | "budgie" | "pantheon"
        | "deepin" | "unity" | "sway" | "niri" | "river" | "i3" | "bspwm" | "enlightenment"
        | "openbox" | "awesome" | "qtile" | "labwc" | "wayfire" => Some(Family::Other),
        _ => None,
    }
}

pub fn detect(env: &SessionEnv, probe: &dyn Probe) -> Detection {
    let mut reasons = Vec::new();

    let session = if env.wayland_display || env.xdg_session_type.eq_ignore_ascii_case("wayland") {
        SessionKind::Wayland
    } else if env.display || env.xdg_session_type.eq_ignore_ascii_case("x11") {
        SessionKind::X11
    } else if env.xdg_session_type.eq_ignore_ascii_case("tty") {
        SessionKind::Tty
    } else {
        SessionKind::Unknown
    };

    let mut families: Vec<Family> = Vec::new();
    for source in [
        env.xdg_current_desktop.as_str(),
        env.xdg_session_desktop.as_str(),
        env.desktop_session.as_str(),
    ] {
        for token in source.split(':') {
            if let Some(family) = classify_token(token) {
                if !families.contains(&family) {
                    families.push(family);
                }
            }
        }
    }
    if env.hyprland_signature && !families.contains(&Family::Hyprland) {
        families.push(Family::Hyprland);
    }
    let any_desktop_hint = !env.xdg_current_desktop.is_empty()
        || !env.xdg_session_desktop.is_empty()
        || !env.desktop_session.is_empty()
        || env.hyprland_signature;

    let has_display = env.wayland_display || env.display;
    let graphical = has_display && !(env.ssh && !any_desktop_hint);

    let desktop = if !graphical {
        reasons
            .push("no verifiable graphical session (no display, or SSH without a desktop)".into());
        DesktopKind::Headless
    } else {
        // `Other` next to GNOME is how Budgie/Unity advertise themselves: not a conflict.
        let mut distinct: Vec<Family> = families.clone();
        if distinct.contains(&Family::Other) {
            distinct.retain(|family| *family == Family::Other);
        }
        match distinct.as_slice() {
            [] => {
                reasons.push("graphical session without a recognisable desktop token".into());
                DesktopKind::Other
            }
            [Family::Gnome] => DesktopKind::Gnome,
            [Family::Kde] => DesktopKind::Kde,
            [Family::Cosmic] => DesktopKind::Cosmic,
            [Family::Hyprland] => DesktopKind::Hyprland,
            [Family::Other] => DesktopKind::Other,
            _ => {
                reasons.push(format!("conflicting desktop evidence: {families:?}"));
                DesktopKind::Ambiguous
            }
        }
    };

    let omarchy = desktop == DesktopKind::Hyprland
        && (env.desktop_session.eq_ignore_ascii_case("omarchy")
            || env.xdg_session_desktop.eq_ignore_ascii_case("omarchy")
            || probe.omarchy_shell_running());
    if omarchy {
        reasons.push("Hyprland session with Omarchy evidence".into());
    }

    let waybar_running = matches!(desktop, DesktopKind::Hyprland | DesktopKind::Other)
        && probe.process_running("waybar");

    let integration = match desktop {
        DesktopKind::Hyprland if omarchy => Integration::Omarchy,
        DesktopKind::Gnome => Integration::Gnome,
        DesktopKind::Kde => Integration::Kde,
        DesktopKind::Cosmic => Integration::Cosmic,
        DesktopKind::Hyprland | DesktopKind::Other if waybar_running => Integration::Waybar,
        _ => Integration::None,
    };
    if desktop == DesktopKind::Hyprland && !omarchy && !waybar_running {
        reasons
            .push("Hyprland without a supported bar: core + MPRIS only (Waybar available)".into());
    }

    Detection {
        desktop,
        session,
        omarchy,
        waybar_running,
        integration,
        reasons,
    }
}

pub fn detect_current() -> Detection {
    detect(&SessionEnv::from_process_env(), &ProcProbe)
}

/// Check used by the theme/language providers: is the Omarchy integration the active one?
///
/// Callers sit on hot paths (the TUI refreshes the language every tick, the daemon every status
/// write) while a detection may scan `/proc`, so the answer is cached for a short time.
pub fn is_omarchy_session() -> bool {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static CACHE: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    const TTL: Duration = Duration::from_secs(30);

    let mut cache = CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((at, value)) = *cache {
        if at.elapsed() < TTL {
            return value;
        }
    }
    let value = detect_current().omarchy;
    *cache = Some((Instant::now(), value));
    value
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    pub struct FakeProbe {
        pub procs: Vec<String>,
        pub omarchy_shell: bool,
    }

    impl Probe for FakeProbe {
        fn process_running(&self, name: &str) -> bool {
            self.procs.iter().any(|proc| proc == name)
        }
        fn omarchy_shell_running(&self) -> bool {
            self.omarchy_shell
        }
    }

    /// Parses `tests/fixtures/detection.tsv`: `name \t env \t procs \t desktop \t integration`.
    pub struct Fixture {
        pub name: String,
        pub env: BTreeMap<String, String>,
        pub procs: Vec<String>,
        pub desktop: String,
        pub integration: String,
    }

    pub fn fixtures() -> Vec<Fixture> {
        include_str!("../../tests/fixtures/detection.tsv")
            .lines()
            .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
            .map(|line| {
                let cols: Vec<&str> = line.split('\t').collect();
                assert_eq!(cols.len(), 5, "bad fixture line: {line}");
                let env = cols[1]
                    .split_whitespace()
                    .filter(|pair| *pair != "-")
                    .map(|pair| {
                        let (key, value) = pair.split_once('=').expect("KEY=VALUE");
                        (key.to_string(), value.to_string())
                    })
                    .collect();
                let procs = cols[2]
                    .split(',')
                    .filter(|proc| !proc.is_empty() && *proc != "-")
                    .map(str::to_string)
                    .collect();
                Fixture {
                    name: cols[0].into(),
                    env,
                    procs,
                    desktop: cols[3].into(),
                    integration: cols[4].into(),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;
    use std::collections::BTreeMap;

    fn run(env: &BTreeMap<String, String>, procs: &[String]) -> Detection {
        let session = SessionEnv::from_lookup(|key| env.get(key).cloned());
        let probe = FakeProbe {
            procs: procs.to_vec(),
            omarchy_shell: procs.iter().any(|proc| proc == "omarchy-shell"),
        };
        detect(&session, &probe)
    }

    #[test]
    fn shared_fixtures_match_expected_integration() {
        let fixtures = fixtures();
        assert!(fixtures.len() >= 15, "fixtures went missing");
        for fixture in fixtures {
            let result = run(&fixture.env, &fixture.procs);
            let desktop_json = serde_json::to_value(result.desktop).unwrap();
            assert_eq!(
                desktop_json,
                fixture.desktop.as_str(),
                "desktop for fixture {}",
                fixture.name
            );
            assert_eq!(
                result.integration.as_str(),
                fixture.integration,
                "integration for fixture {}",
                fixture.name
            );
        }
    }

    #[test]
    fn isolated_omarchy_config_dir_is_not_evidence() {
        // Only an unrelated Hyprland session: no DESKTOP_SESSION=omarchy, no Omarchy shell.
        let env: BTreeMap<_, _> = [
            ("XDG_CURRENT_DESKTOP", "Hyprland"),
            ("HYPRLAND_INSTANCE_SIGNATURE", "abc"),
            ("WAYLAND_DISPLAY", "wayland-1"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let result = run(&env, &[]);
        assert!(!result.omarchy);
        assert_eq!(result.integration, Integration::None);
    }

    #[test]
    fn real_probe_does_not_panic() {
        let _ = detect_current();
    }
}
