use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_SCRATCH: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let id = NEXT_SCRATCH.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("ytm-rs-desktop-launch-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn bin(&self) -> PathBuf {
        let path = self.0.join("bin");
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn prepare_session(&self, path: &Path) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ytm-rs"));
        command
            .env_clear()
            .env("PATH", path)
            .env("HOME", self.path().join("home"))
            .env("XDG_CONFIG_HOME", self.path().join("config"))
            .env("XDG_CACHE_HOME", self.path().join("cache"))
            .env("XDG_CURRENT_DESKTOP", "GNOME")
            .env("WAYLAND_DISPLAY", "wayland-test")
            // Do not send a test notification to the developer's desktop session.
            .env(
                "DBUS_SESSION_BUS_ADDRESS",
                "unix:path=/ytm-rs-test-no-session-bus",
            )
            .args(["launch", "--new-window"]);
        command
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn install_fake_ptyxis(bin: &Path, exit_code: i32, capture: &Path) {
    let script = bin.join("ptyxis");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" >{capture}\nexit {exit_code}\n",
            capture = shell_quote(capture)
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(script, fs::Permissions::from_mode(0o755)).unwrap();
}

fn install_fake_setsid(bin: &Path) {
    let script = bin.join("setsid");
    let real_setsid = std::env::var_os("PATH")
        .into_iter()
        .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .map(|dir| dir.join("setsid"))
        .find(|path| path.is_file());
    let body = real_setsid.map_or_else(
        || "#!/bin/sh\nexec \"$@\"\n".to_string(),
        |path| format!("#!/bin/sh\nexec {} \"$@\"\n", shell_quote(&path)),
    );
    fs::write(&script, body).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(script, fs::Permissions::from_mode(0o755)).unwrap();
}

fn shell_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

fn output(command: &mut Command) -> Output {
    command.output().unwrap()
}

#[test]
fn launch_uses_gnome_terminal_from_session_path_without_terminal_env() {
    let scratch = Scratch::new();
    let bin = scratch.bin();
    let capture = scratch.path().join("terminal-args");
    install_fake_ptyxis(&bin, 0, &capture);

    let result = output(&mut scratch.prepare_session(&bin));
    assert!(
        result.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let args: Vec<_> = fs::read_to_string(capture)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(
        args,
        [
            "--new-window",
            "--title=YTM-RS",
            "--",
            env!("CARGO_BIN_EXE_ytm-rs")
        ]
    );
}

#[test]
fn launch_reports_terminal_that_exits_with_startup_error() {
    let scratch = Scratch::new();
    let bin = scratch.bin();
    let capture = scratch.path().join("terminal-args");
    install_fake_ptyxis(&bin, 42, &capture);
    install_fake_setsid(&bin);

    let result = output(&mut scratch.prepare_session(&bin));
    assert_eq!(result.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("terminal ptyxis exited during startup"),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        capture.is_file(),
        "the GNOME session PATH terminal was selected"
    );
}

#[test]
fn launch_reports_when_gnome_session_path_has_no_terminal() {
    let scratch = Scratch::new();
    let bin = scratch.bin();

    let result = output(&mut scratch.prepare_session(&bin));
    assert_eq!(result.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("no terminal emulator found"),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
}
