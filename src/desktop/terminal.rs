//! Terminal emulator selection and argv construction.
//!
//! Candidate order (first successfully starting terminal wins):
//! 1. `YTM_TERMINAL`, then `[general] terminal` from `config.toml`;
//! 2. `TERMINAL`, when it names a real executable (and is not `xdg-terminal-exec`);
//! 3. on Omarchy only: `foot` (window rules match its `app-id`, and it renders album art via Sixel);
//! 4. `xdg-terminal-exec` (the freedesktop default-terminal tool);
//! 5. the desktop's native terminal (GNOME: Ptyxis / Console / Terminal, KDE: Konsole,
//!    COSMIC: COSMIC Terminal);
//! 6. well-known terminals, then `x-terminal-emulator`, then `xterm`.
//!
//! Everything is built as argv. No shell is ever involved, so nothing from the environment or
//! from track metadata can be interpreted as a command line.

use super::detect::DesktopKind;

/// Window class / app-id used so compositors can apply rules and so the TUI window can be found.
pub const APP_ID: &str = "ytm-rs";
pub const WINDOW_TITLE: &str = "YTM-RS";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalInvocation {
    pub cmd: String,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct TerminalRequest {
    /// `YTM_TERMINAL`.
    pub env_override: Option<String>,
    /// `[general] terminal` from the config file.
    pub configured: Option<String>,
    /// `TERMINAL`.
    pub terminal_env: Option<String>,
    pub desktop: Option<DesktopKind>,
    pub omarchy: bool,
}

fn s(value: &str) -> String {
    value.to_string()
}

/// argv (after the executable) that runs `program` inside the terminal `name`, with the app-id /
/// class set to [`APP_ID`] where the terminal supports it. Unknown terminals get the de-facto
/// `-e program` convention.
pub fn terminal_args(name: &str, program: &[String]) -> Vec<String> {
    let base = std::path::Path::new(name)
        .file_name()
        .map(|file| file.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let mut args: Vec<String> = Vec::new();
    match base.as_str() {
        n if n == "foot" || n == "footclient" => {
            args.extend([
                format!("--app-id={APP_ID}"),
                format!("--title={WINDOW_TITLE}"),
                s("-e"),
            ]);
        }
        "kitty" => {
            // kitty has no `-e`: the program follows the options directly.
            args.extend([
                format!("--class={APP_ID}"),
                format!("--title={WINDOW_TITLE}"),
            ]);
        }
        "ghostty" => {
            args.extend([
                format!("--class={APP_ID}"),
                format!("--title={WINDOW_TITLE}"),
                s("-e"),
            ]);
        }
        "alacritty" => {
            args.extend([
                s("--class"),
                format!("{APP_ID},{APP_ID}"),
                s("--title"),
                s(WINDOW_TITLE),
                s("-e"),
            ]);
        }
        "wezterm" => {
            args.extend([s("start"), s("--class"), s(APP_ID), s("--")]);
        }
        "xdg-terminal-exec" => {
            args.extend([
                format!("--app-id={APP_ID}"),
                format!("--title={WINDOW_TITLE}"),
            ]);
        }
        "gnome-terminal" => {
            args.extend([format!("--title={WINDOW_TITLE}"), s("--")]);
        }
        "ptyxis" => {
            args.extend([
                s("--new-window"),
                format!("--title={WINDOW_TITLE}"),
                s("--"),
            ]);
        }
        "xterm" | "uxterm" => {
            args.extend([
                s("-class"),
                s(APP_ID),
                s("-title"),
                s(WINDOW_TITLE),
                s("-e"),
            ]);
        }
        _ => args.push(s("-e")),
    }
    args.extend(program.iter().cloned());
    args
}

fn invocation(name: &str, program: &[String]) -> TerminalInvocation {
    TerminalInvocation {
        cmd: name.to_string(),
        args: terminal_args(name, program),
    }
}

fn native_terminals(desktop: Option<DesktopKind>) -> &'static [&'static str] {
    match desktop {
        Some(DesktopKind::Gnome) => &["ptyxis", "kgx", "gnome-terminal"],
        Some(DesktopKind::Kde) => &["konsole"],
        Some(DesktopKind::Cosmic) => &["cosmic-term"],
        _ => &[],
    }
}

const KNOWN_TERMINALS: &[&str] = &[
    "foot",
    "kitty",
    "ghostty",
    "alacritty",
    "wezterm",
    "konsole",
    "ptyxis",
    "gnome-terminal",
    "kgx",
    "cosmic-term",
];

/// Lists available terminal candidates in priority order. `which` reports whether an executable
/// name/path is usable. Duplicate command strings are removed so a configured GNOME terminal is
/// not retried again in the native/fallback lists.
pub fn terminal_candidates(
    request: &TerminalRequest,
    program: &[String],
    which: &dyn Fn(&str) -> bool,
) -> Vec<TerminalInvocation> {
    let explicit = |value: &Option<String>| -> Option<String> {
        value
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty() && !value.contains(char::is_whitespace))
            .map(str::to_string)
    };

    let mut candidates = Vec::new();
    let mut add = |name: &str| {
        if which(name)
            && !candidates
                .iter()
                .any(|candidate: &TerminalInvocation| candidate.cmd == name)
        {
            candidates.push(invocation(name, program));
        }
    };

    for candidate in [
        explicit(&request.env_override),
        explicit(&request.configured),
    ]
    .into_iter()
    .flatten()
    {
        add(&candidate);
    }

    if let Some(term) = explicit(&request.terminal_env) {
        if term != "xdg-terminal-exec" {
            add(&term);
        }
    }

    if request.omarchy {
        add("foot");
    }

    add("xdg-terminal-exec");

    for name in native_terminals(request.desktop) {
        add(name);
    }

    for name in KNOWN_TERMINALS {
        add(name);
    }

    for name in ["x-terminal-emulator", "xterm"] {
        add(name);
    }
    candidates
}

/// Picks the highest-priority available terminal, if any.
pub fn select_terminal(
    request: &TerminalRequest,
    program: &[String],
    which: &dyn Fn(&str) -> bool,
) -> Option<TerminalInvocation> {
    terminal_candidates(request, program, which)
        .into_iter()
        .next()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program() -> Vec<String> {
        vec!["ytm-rs".to_string()]
    }

    fn with(installed: &'static [&'static str]) -> impl Fn(&str) -> bool {
        move |name| installed.contains(&name)
    }

    #[test]
    fn explicit_override_beats_everything() {
        let request = TerminalRequest {
            env_override: Some("kitty".into()),
            configured: Some("foot".into()),
            terminal_env: Some("alacritty".into()),
            omarchy: true,
            ..Default::default()
        };
        let chosen =
            select_terminal(&request, &program(), &with(&["kitty", "foot", "alacritty"])).unwrap();
        assert_eq!(chosen.cmd, "kitty");
        assert_eq!(chosen.args, ["--class=ytm-rs", "--title=YTM-RS", "ytm-rs"]);
    }

    #[test]
    fn configured_is_used_when_env_override_is_missing_or_invalid() {
        let request = TerminalRequest {
            env_override: Some("not-installed".into()),
            configured: Some("alacritty".into()),
            ..Default::default()
        };
        let chosen = select_terminal(&request, &program(), &with(&["alacritty"])).unwrap();
        assert_eq!(chosen.cmd, "alacritty");
        assert_eq!(
            chosen.args,
            [
                "--class",
                "ytm-rs,ytm-rs",
                "--title",
                "YTM-RS",
                "-e",
                "ytm-rs"
            ]
        );
    }

    #[test]
    fn terminal_env_ignores_xdg_terminal_exec_and_missing_binaries() {
        let request = TerminalRequest {
            terminal_env: Some("xdg-terminal-exec".into()),
            desktop: Some(DesktopKind::Kde),
            ..Default::default()
        };
        // xdg-terminal-exec is still chosen, but through its own step, with its own argv.
        let chosen = select_terminal(
            &request,
            &program(),
            &with(&["xdg-terminal-exec", "konsole"]),
        )
        .unwrap();
        assert_eq!(chosen.cmd, "xdg-terminal-exec");
        assert_eq!(chosen.args, ["--app-id=ytm-rs", "--title=YTM-RS", "ytm-rs"]);

        let request = TerminalRequest {
            terminal_env: Some("ghost-term".into()),
            ..Default::default()
        };
        assert!(select_terminal(&request, &program(), &with(&[])).is_none());
    }

    #[test]
    fn omarchy_prefers_foot_but_other_desktops_do_not() {
        let omarchy = TerminalRequest {
            omarchy: true,
            desktop: Some(DesktopKind::Hyprland),
            ..Default::default()
        };
        let installed = &["foot", "xdg-terminal-exec", "kitty"];
        let chosen = select_terminal(&omarchy, &program(), &with(installed)).unwrap();
        assert_eq!(chosen.cmd, "foot");
        assert_eq!(
            chosen.args,
            ["--app-id=ytm-rs", "--title=YTM-RS", "-e", "ytm-rs"]
        );

        let gnome = TerminalRequest {
            desktop: Some(DesktopKind::Gnome),
            ..Default::default()
        };
        let chosen = select_terminal(&gnome, &program(), &with(&["foot", "ptyxis"])).unwrap();
        assert_eq!(chosen.cmd, "ptyxis", "foot must not win globally");
    }

    #[test]
    fn native_terminal_per_desktop() {
        let kde = TerminalRequest {
            desktop: Some(DesktopKind::Kde),
            ..Default::default()
        };
        assert_eq!(
            select_terminal(&kde, &program(), &with(&["kitty", "konsole"]))
                .unwrap()
                .cmd,
            "konsole"
        );
        let cosmic = TerminalRequest {
            desktop: Some(DesktopKind::Cosmic),
            ..Default::default()
        };
        assert_eq!(
            select_terminal(&cosmic, &program(), &with(&["kitty", "cosmic-term"]))
                .unwrap()
                .cmd,
            "cosmic-term"
        );
        let gnome = TerminalRequest {
            desktop: Some(DesktopKind::Gnome),
            ..Default::default()
        };
        assert_eq!(
            select_terminal(&gnome, &program(), &with(&["gnome-terminal", "kgx"]))
                .unwrap()
                .cmd,
            "kgx"
        );
    }

    #[test]
    fn xdg_terminal_exec_precedes_gnome_native_terminal_without_terminal_env() {
        let request = TerminalRequest {
            desktop: Some(DesktopKind::Gnome),
            ..Default::default()
        };
        let chosen = select_terminal(
            &request,
            &program(),
            &with(&["xdg-terminal-exec", "ptyxis"]),
        )
        .unwrap();

        assert_eq!(chosen.cmd, "xdg-terminal-exec");
        assert_eq!(chosen.args, ["--app-id=ytm-rs", "--title=YTM-RS", "ytm-rs"]);
    }

    #[test]
    fn terminal_candidates_keep_gnome_fallback_order_without_duplicates() {
        let request = TerminalRequest {
            desktop: Some(DesktopKind::Gnome),
            ..Default::default()
        };
        let candidates = terminal_candidates(
            &request,
            &program(),
            &with(&[
                "xdg-terminal-exec",
                "ptyxis",
                "kgx",
                "gnome-terminal",
                "kitty",
            ]),
        );

        let names: Vec<_> = candidates
            .into_iter()
            .map(|candidate| candidate.cmd)
            .collect();
        assert_eq!(
            names,
            [
                "xdg-terminal-exec",
                "ptyxis",
                "kgx",
                "gnome-terminal",
                "kitty"
            ]
        );
    }

    #[test]
    fn fallback_chain_ends_with_x_terminal_emulator_then_xterm_then_none() {
        let req = TerminalRequest::default();
        assert_eq!(
            select_terminal(&req, &program(), &with(&["x-terminal-emulator", "xterm"]))
                .unwrap()
                .cmd,
            "x-terminal-emulator"
        );
        let chosen = select_terminal(&req, &program(), &with(&["xterm"])).unwrap();
        assert_eq!(
            chosen.args,
            ["-class", "ytm-rs", "-title", "YTM-RS", "-e", "ytm-rs"]
        );
        assert!(select_terminal(&req, &program(), &with(&[])).is_none());
    }

    #[test]
    fn explicit_values_with_whitespace_are_rejected_not_split() {
        // `YTM_TERMINAL="foot --server"` must not be silently reinterpreted as argv.
        let request = TerminalRequest {
            env_override: Some("foot --server".into()),
            ..Default::default()
        };
        assert!(select_terminal(&request, &program(), &with(&["foot --server"])).is_none());
    }

    #[test]
    fn program_arguments_are_passed_verbatim_after_the_terminal_flags() {
        let program = vec![
            "/opt/ytm rs/ytm-rs".to_string(),
            "--flag; rm -rf /".to_string(),
        ];
        let args = terminal_args("wezterm", &program);
        assert_eq!(&args[args.len() - 2..], program.as_slice());
    }

    #[test]
    fn explicit_paths_use_the_binary_name_for_argv_selection() {
        let args = terminal_args("/usr/bin/kitty", &program());
        assert_eq!(args, ["--class=ytm-rs", "--title=YTM-RS", "ytm-rs"]);
    }
}
