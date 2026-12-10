//! Single-instance guarantees for the daemon.
//!
//! * `daemon.lock` — held (advisory `flock`) by the running daemon for its whole life. A second
//!   daemon fails to take it and exits without touching the first one's socket; a socket is only
//!   considered *stale* when nobody holds this lock.
//! * `spawn.lock` — held briefly by whoever is starting a daemon, so simultaneous clicks/clients
//!   start exactly one.

use anyhow::{Context, Result};
use std::fs::{File, OpenOptions};
use std::path::Path;

use crate::config::AppConfig;

pub struct InstanceLock {
    _file: File,
}

fn open_lock_file(path: &Path) -> Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .mode(0o600)
        // Never follow a symlink planted at the lock path.
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
        .open(path)
        .with_context(|| format!("Could not open lock file {}", path.display()))
}

fn try_lock_at(path: &Path) -> Result<Option<InstanceLock>> {
    let file = open_lock_file(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(InstanceLock { _file: file })),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(error)) => {
            Err(error).with_context(|| format!("Could not lock {}", path.display()))
        }
    }
}

/// Takes the daemon instance lock. `Ok(None)` means another daemon is alive.
pub fn acquire_instance_lock(config: &AppConfig) -> Result<Option<InstanceLock>> {
    try_lock_at(&config.runtime_dir.join("daemon.lock"))
}

/// Whether a live daemon currently holds the instance lock.
pub fn daemon_lock_held(config: &AppConfig) -> bool {
    match try_lock_at(&config.runtime_dir.join("daemon.lock")) {
        Ok(Some(_released_on_drop)) => false,
        Ok(None) => true,
        Err(_) => false,
    }
}

/// Serialises daemon start-up between concurrent callers. Waits up to `wait`.
pub async fn acquire_spawn_lock(
    config: &AppConfig,
    wait: std::time::Duration,
) -> Result<Option<InstanceLock>> {
    let path = config.runtime_dir.join("spawn.lock");
    let deadline = std::time::Instant::now() + wait;
    loop {
        if let Some(lock) = try_lock_at(&path)? {
            return Ok(Some(lock));
        }
        if std::time::Instant::now() >= deadline {
            return Ok(None);
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ytm-lock-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn second_holder_is_refused_until_the_first_drops() {
        let dir = temp_dir("a");
        let path = dir.join("daemon.lock");
        let first = try_lock_at(&path).unwrap();
        assert!(first.is_some());
        assert!(
            try_lock_at(&path).unwrap().is_none(),
            "second daemon must not start"
        );
        drop(first);
        assert!(
            try_lock_at(&path).unwrap().is_some(),
            "lock is released when the holder dies"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn symlinked_lock_path_is_rejected() {
        let dir = temp_dir("b");
        let target = dir.join("victim");
        std::fs::write(&target, "x").unwrap();
        let link = dir.join("daemon.lock");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(try_lock_at(&link).is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "x");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn spawn_lock_waits_then_gives_up() {
        let dir = temp_dir("c");
        let path = dir.join("spawn.lock");
        let held = try_lock_at(&path).unwrap().unwrap();
        // Same helper path as acquire_spawn_lock, with a tiny timeout.
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(120);
        let mut got = false;
        while std::time::Instant::now() < deadline {
            if try_lock_at(&path).unwrap().is_some() {
                got = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert!(!got);
        drop(held);
        std::fs::remove_dir_all(&dir).ok();
    }
}
