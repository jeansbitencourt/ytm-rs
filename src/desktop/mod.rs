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

/// Path of the running executable, tolerant of in-place upgrades.
///
/// After the installer replaces `~/.local/bin/ytm-rs`, an already running process sees its own
/// executable as `".../ytm-rs (deleted)"`. Use the same path without that suffix, which now holds
/// the upgraded binary, so a running TUI can still restart the daemon after an upgrade.
pub fn current_exe_path() -> std::io::Result<std::path::PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(strip_deleted_suffix(exe))
}

fn strip_deleted_suffix(exe: std::path::PathBuf) -> std::path::PathBuf {
    const SUFFIX: &str = " (deleted)";
    if let Some(text) = exe.to_str() {
        if let Some(stripped) = text.strip_suffix(SUFFIX) {
            let candidate = std::path::PathBuf::from(stripped);
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    exe
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleted_suffix_is_stripped_only_when_the_replacement_exists() {
        let dir = std::env::temp_dir().join(format!("ytm-exe-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("ytm-rs");
        std::fs::write(&exe, "x").unwrap();
        let deleted = std::path::PathBuf::from(format!("{} (deleted)", exe.display()));
        assert_eq!(strip_deleted_suffix(deleted), exe);

        std::fs::remove_file(&exe).unwrap();
        let gone = std::path::PathBuf::from(format!("{} (deleted)", exe.display()));
        assert_eq!(
            strip_deleted_suffix(gone.clone()),
            gone,
            "no replacement: keep as is"
        );
        let plain = dir.join("plain");
        assert_eq!(strip_deleted_suffix(plain.clone()), plain);
        std::fs::remove_dir_all(&dir).ok();
    }
}
