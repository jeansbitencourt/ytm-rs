//! Desktop integration layer.
//!
//! Everything that depends on the graphical session lives here so the core (TUI, daemon,
//! `ytm-rs ctl`) stays desktop independent:
//!
//! * [`detect`] — which desktop/session is active and which integration it maps to,
//! * [`terminal`] — which terminal emulator to use and how to build its argv,
//! * [`launch`] — open/focus the TUI with explicit outcomes,
//! * [`snapshot`] — the public, sanitised player snapshot shared by every D-Bus client,
//! * [`dbus`] / [`mpris`] — the session-bus service (private API + MPRIS2).

pub mod dbus;
pub mod detect;
pub mod launch;
pub mod mpris;
pub mod snapshot;
pub mod terminal;

/// Whether `cmd` is an executable file, either given as a path or found in `PATH`.
pub fn which(cmd: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let is_exec = |path: &std::path::Path| {
        path.metadata()
            .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    };
    if cmd.contains('/') {
        return is_exec(std::path::Path::new(cmd));
    }
    std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).any(|dir| is_exec(&dir.join(cmd))))
        .unwrap_or(false)
}
