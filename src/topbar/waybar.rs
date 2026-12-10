use crate::config::AppConfig;
use crate::i18n::{I18n, LanguagePreference};
use anyhow::{Context, Result};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn read_waybar_status(status_file: &Path) -> Result<String> {
    let preference = AppConfig::load()
        .map(|config| config.settings.general.language)
        .unwrap_or(LanguagePreference::Auto);
    let i18n = I18n::new(preference);

    if status_file.exists() {
        let content = std::fs::read_to_string(status_file)
            .with_context(|| format!("Failed to read status file: {:?}", status_file))?;
        let Ok(mut status) = serde_json::from_str::<serde_json::Value>(&content) else {
            return Ok(content);
        };
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let stale = status
            .get("updated_at_ms")
            .and_then(serde_json::Value::as_u64)
            .is_some_and(|updated| now_ms.saturating_sub(updated) > 6_000);
        if stale {
            if let Some(object) = status.as_object_mut() {
                object.insert("text".to_string(), serde_json::json!("🎵 YTM-RS"));
                object.insert(
                    "tooltip".to_string(),
                    serde_json::json!(format!("YTM-RS: {}", i18n.t("status.idle"))),
                );
                object.insert("running".to_string(), serde_json::json!(false));
                object.insert("daemon_running".to_string(), serde_json::json!(false));
                object.insert("tui_open".to_string(), serde_json::json!(false));
                object.insert("playing".to_string(), serde_json::json!(false));
                object.insert("paused".to_string(), serde_json::json!(false));
                object.insert("buffering".to_string(), serde_json::json!(false));
                object.insert("stopped".to_string(), serde_json::json!(true));
                object.insert("status".to_string(), serde_json::json!("stopped"));
                object.insert("class".to_string(), serde_json::json!("stopped"));
                object.insert("alt".to_string(), serde_json::json!("stopped"));
                object.insert("error".to_string(), serde_json::Value::Null);
            }
        }
        Ok(serde_json::to_string(&status)?)
    } else {
        let fallback = serde_json::json!({
            "text": "🎵 YTM-RS",
            "tooltip": format!("YTM-RS: {}", i18n.t("status.idle")),
            "class": "stopped",
            "alt": "stopped",
            "running": false,
            "daemon_running": false,
            "paused": false,
            "buffering": false,
            "status": "stopped",
            "stopped": true
        });
        Ok(serde_json::to_string(&fallback)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_status(tag: &str, content: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ytm-waybar-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("status.json");
        std::fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn missing_status_file_yields_the_idle_json_with_a_css_class() {
        let value: serde_json::Value = serde_json::from_str(
            &read_waybar_status(std::path::Path::new("/nonexistent/ytm/status.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(value["class"], "stopped");
        assert_eq!(value["alt"], "stopped");
        assert_eq!(value["daemon_running"], false);
    }

    #[test]
    fn stale_status_is_reset_to_idle_including_the_css_class() {
        let path = temp_status(
            "stale",
            r#"{"text":"▶ A - B","class":"playing","status":"playing","updated_at_ms":1,"playing":true}"#,
        );
        let value: serde_json::Value =
            serde_json::from_str(&read_waybar_status(&path).unwrap()).unwrap();
        assert_eq!(value["class"], "stopped");
        assert_eq!(value["playing"], false);
        assert_eq!(value["daemon_running"], false);
    }

    #[test]
    fn fresh_status_is_passed_through_unchanged() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let path = temp_status(
            "fresh",
            &format!(r#"{{"text":"▶ A - B","class":"playing","updated_at_ms":{now}}}"#),
        );
        let value: serde_json::Value =
            serde_json::from_str(&read_waybar_status(&path).unwrap()).unwrap();
        assert_eq!(value["class"], "playing");
        assert_eq!(value["text"], "▶ A - B");
    }
}
