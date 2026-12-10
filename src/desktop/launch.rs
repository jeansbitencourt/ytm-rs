//! Opening and focusing the TUI.
//!
//! Launching, activating and hiding are different things and Wayland does not offer a universal
//! "focus that window" call, so the result is explicit ([`LaunchOutcome`]) and nothing here tries
//! to bypass compositor restrictions: focus is only attempted where the compositor offers a
//! supported API (Hyprland via `hyprctl`).

use super::detect::{detect_current, DesktopKind};
use super::terminal::{
    terminal_candidates, TerminalInvocation, TerminalRequest, APP_ID, WINDOW_TITLE,
};
use super::which;
use crate::config::AppConfig;
use serde_json::Value;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchOutcome {
    /// A new terminal window running the TUI was started.
    Opened,
    /// An existing TUI window was focused.
    Focused,
    /// A TUI is already open but this desktop offers no supported way to focus it.
    AlreadyOpen,
    /// Nothing can be done here (no graphical session).
    Unsupported(String),
    Failed(String),
}

impl LaunchOutcome {
    pub fn is_failure(&self) -> bool {
        matches!(self, Self::Failed(_) | Self::Unsupported(_))
    }

    /// Message for stderr; `None` when the outcome needs no explanation.
    pub fn message(&self) -> Option<String> {
        match self {
            Self::Opened | Self::Focused => None,
            Self::AlreadyOpen => Some(
                "YTM-RS is already open, but this desktop does not allow focusing it from here. \
                 Use `ytm-rs launch --new-window` to open another window."
                    .to_string(),
            ),
            Self::Unsupported(reason) => Some(format!("Cannot open the TUI: {reason}")),
            Self::Failed(reason) => Some(format!("Failed to open the TUI: {reason}")),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct LaunchOptions {
    /// Skip focusing/"already open" detection and always open a new window.
    pub new_window: bool,
}

/// `true` when `status.json` was written recently and reports an open TUI.
pub fn tui_open_from_status(status_file: &Path) -> bool {
    let Ok(content) = std::fs::read_to_string(status_file) else {
        return false;
    };
    tui_open_from_status_json(&content, now_ms())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub(crate) fn tui_open_from_status_json(content: &str, now_ms: u64) -> bool {
    let Ok(status) = serde_json::from_str::<Value>(content) else {
        return false;
    };
    let fresh = status
        .get("updated_at_ms")
        .and_then(Value::as_u64)
        .is_some_and(|updated| now_ms.saturating_sub(updated) <= 6_000);
    fresh
        && status
            .get("tui_open")
            .and_then(Value::as_bool)
            .unwrap_or(false)
}

pub fn open_tui(config: &AppConfig, options: LaunchOptions) -> LaunchOutcome {
    let detection = detect_current();
    if detection.desktop == DesktopKind::Headless {
        return LaunchOutcome::Unsupported("no graphical session was detected".to_string());
    }

    if !options.new_window {
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() && which("hyprctl") {
            if let Some((address, monitor)) = find_hyprland_window() {
                if focus_hyprland_window(&address, monitor) {
                    return LaunchOutcome::Focused;
                }
            }
        } else if tui_open_from_status(&config.status_file) {
            return LaunchOutcome::AlreadyOpen;
        }
    }

    spawn_terminal_window(config, detection.desktop, detection.omarchy)
}

fn program_argv() -> Vec<String> {
    // Prefer the exact binary that is running so a launcher started by the desktop does not
    // depend on `PATH` containing ~/.local/bin; fall back to the plain name.
    let exe = super::current_exe_path()
        .ok()
        .filter(|path| path.is_file())
        .map(|path| path.to_string_lossy().into_owned());
    vec![exe.unwrap_or_else(|| "ytm-rs".to_string())]
}

fn spawn_terminal_window(config: &AppConfig, desktop: DesktopKind, omarchy: bool) -> LaunchOutcome {
    let request = TerminalRequest {
        env_override: std::env::var("YTM_TERMINAL").ok(),
        configured: config.settings.general.terminal.clone(),
        terminal_env: std::env::var("TERMINAL").ok(),
        desktop: Some(desktop),
        omarchy,
    };
    let terminals = terminal_candidates(&request, &program_argv(), &which);
    if terminals.is_empty() {
        return LaunchOutcome::Failed(
            "no terminal emulator found in the session PATH; set YTM_TERMINAL or [general] terminal in config.toml; tried: none (no available terminal executable)".to_string(),
        );
    }

    let mut failures = Vec::new();
    for terminal in terminals {
        match try_terminal_window(&terminal, desktop) {
            Ok(()) => return LaunchOutcome::Opened,
            Err(reason) => failures.push(format!("{} ({reason})", terminal.cmd)),
        }
    }

    LaunchOutcome::Failed(format!(
        "all terminal launch attempts failed; tried: {}",
        failures.join("; ")
    ))
}

fn try_terminal_window(terminal: &TerminalInvocation, desktop: DesktopKind) -> Result<(), String> {
    // On Hyprland sessions managed by uwsm, the app must be started through `uwsm-app` so it
    // lands in the right systemd scope (this is what Omarchy has always done).
    let use_uwsm = desktop == DesktopKind::Hyprland && which("uwsm-app");
    let use_setsid = which("setsid");

    // Keep `setsid` in the foreground until exec: `setsid -f` reports its fork as successful
    // even when the actual terminal immediately rejects its arguments.
    let mut command = if use_setsid {
        let mut command = Command::new("setsid");
        if use_uwsm {
            command.args(["uwsm-app", "--"]);
        }
        command.arg(&terminal.cmd);
        command
    } else if use_uwsm {
        let mut command = Command::new("uwsm-app");
        command.arg("--").arg(&terminal.cmd);
        command
    } else {
        Command::new(&terminal.cmd)
    };
    command
        .args(&terminal.args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    if !use_setsid {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }

    match command.spawn() {
        Ok(mut child) => match wait_for_terminal_start(&mut child) {
            Ok(()) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                Ok(())
            }
            Err(reason) => Err(reason),
        },
        Err(error) => Err(format!("could not start: {error}")),
    }
}

/// Catch terminal launchers that start successfully but reject our argv immediately. In
/// particular, desktop app-menu launches have no terminal stderr to make such failures visible.
fn wait_for_terminal_start(child: &mut std::process::Child) -> Result<(), String> {
    const STARTUP_GRACE: Duration = Duration::from_millis(400);
    const POLL_INTERVAL: Duration = Duration::from_millis(20);
    let started = Instant::now();

    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(format!("exited during startup with {status}")),
            Ok(None) if started.elapsed() >= STARTUP_GRACE => return Ok(()),
            Ok(None) => std::thread::sleep(POLL_INTERVAL),
            Err(error) => return Err(format!("could not check startup status: {error}")),
        }
    }
}

/// Finds the YTM-RS window in `hyprctl clients -j` output: `(address, monitor)`.
pub(crate) fn find_window_in_clients(clients: &Value) -> Option<(String, Option<i64>)> {
    clients.as_array()?.iter().find_map(|client| {
        let field = |name: &str| client.get(name).and_then(Value::as_str).unwrap_or("");
        let matches = field("class") == APP_ID
            || field("initialClass") == APP_ID
            || field("title") == WINDOW_TITLE
            || field("initialTitle") == WINDOW_TITLE;
        if !matches {
            return None;
        }
        let address = client.get("address").and_then(Value::as_str)?;
        // The address ends up inside a Lua string; accept only what Hyprland actually emits.
        if !address
            .strip_prefix("0x")
            .is_some_and(|hex| !hex.is_empty() && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
        {
            return None;
        }
        Some((
            address.to_string(),
            client.get("monitor").and_then(Value::as_i64),
        ))
    })
}

fn find_hyprland_window() -> Option<(String, Option<i64>)> {
    let output = Command::new("hyprctl")
        .args(["clients", "-j"])
        .output()
        .ok()?;
    let clients = serde_json::from_slice::<Value>(&output.stdout).ok()?;
    find_window_in_clients(&clients)
}

pub(crate) fn hyprland_focus_script(address: &str, monitor: Option<i64>) -> String {
    match monitor {
        Some(monitor) => format!(
            "hl.dispatch(hl.dsp.focus({{ monitor = '{monitor}' }})); hl.dispatch(hl.dsp.focus({{ window = 'address:{address}' }}))"
        ),
        None => format!("hl.dispatch(hl.dsp.focus({{ window = 'address:{address}' }}))"),
    }
}

fn focus_hyprland_window(address: &str, monitor: Option<i64>) -> bool {
    Command::new("hyprctl")
        .args(["eval", &hyprland_focus_script(address, monitor)])
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn finds_window_by_class_or_title() {
        let clients = json!([
            {"class": "firefox", "title": "x", "address": "0x1"},
            {"class": "ytm-rs", "title": "foo", "address": "0xabc", "monitor": 1}
        ]);
        assert_eq!(
            find_window_in_clients(&clients),
            Some(("0xabc".into(), Some(1)))
        );
        let by_title = json!([{"class": "foot", "initialTitle": "YTM-RS", "address": "0x2f"}]);
        assert_eq!(
            find_window_in_clients(&by_title),
            Some(("0x2f".into(), None))
        );
        assert_eq!(find_window_in_clients(&json!([])), None);
        assert_eq!(find_window_in_clients(&json!({"not": "an array"})), None);
    }

    #[test]
    fn rejects_addresses_that_could_break_out_of_the_lua_string() {
        let clients = json!([{"class": "ytm-rs", "address": "0x1'); os.execute('x"}]);
        assert_eq!(find_window_in_clients(&clients), None);
        let clients = json!([{"class": "ytm-rs", "address": "abc"}]);
        assert_eq!(find_window_in_clients(&clients), None);
    }

    #[test]
    fn focus_script_keeps_the_existing_hyprland_lua_dispatch() {
        assert_eq!(
            hyprland_focus_script("0xabc", Some(2)),
            "hl.dispatch(hl.dsp.focus({ monitor = '2' })); hl.dispatch(hl.dsp.focus({ window = 'address:0xabc' }))"
        );
        assert_eq!(
            hyprland_focus_script("0xabc", None),
            "hl.dispatch(hl.dsp.focus({ window = 'address:0xabc' }))"
        );
    }

    #[test]
    fn status_json_open_detection_requires_fresh_data() {
        let status = r#"{"tui_open": true, "updated_at_ms": 10000}"#;
        assert!(tui_open_from_status_json(status, 12_000));
        assert!(
            !tui_open_from_status_json(status, 20_000),
            "stale status must not count"
        );
        assert!(!tui_open_from_status_json(
            r#"{"tui_open": false, "updated_at_ms": 10000}"#,
            10_500
        ));
        assert!(!tui_open_from_status_json("not json", 0));
        assert!(!tui_open_from_status_json(r#"{"tui_open": true}"#, 0));
    }

    #[test]
    fn outcomes_explain_themselves_only_when_needed() {
        assert!(LaunchOutcome::Opened.message().is_none());
        assert!(LaunchOutcome::Focused.message().is_none());
        assert!(LaunchOutcome::AlreadyOpen
            .message()
            .unwrap()
            .contains("--new-window"));
        assert!(LaunchOutcome::Failed("x".into()).is_failure());
        assert!(!LaunchOutcome::AlreadyOpen.is_failure());
    }
}
