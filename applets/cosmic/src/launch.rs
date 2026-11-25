// SPDX-License-Identifier: MIT

//! Opening the TUI when the daemon is not on the bus.

use std::process::{Command, Stdio};

/// Runs `ytm-rs launch` (argv, no shell). That subcommand opens the TUI in a terminal and
/// does NOT start playback. The child is reaped in a detached thread to avoid zombies.
pub fn launch_tui() -> std::io::Result<()> {
    let mut child = Command::new("ytm-rs")
        .arg("launch")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
