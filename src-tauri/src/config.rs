use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SearchModePolicy {
    #[default]
    Isolated,
    Hybrid,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FileSearchBackend {
    #[default]
    Builtin,
    Everything,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub hotkey: String,
    pub file_prefix: String,
    pub search_mode_policy: SearchModePolicy,
    pub autostart: bool,
    pub theme: ThemeMode,
    pub text_color: String,
    pub accent_color: String,
    pub highlight_match: bool,
    pub idle_recycle_minutes: u32,
    pub custom_scan_dirs: Vec<String>,
    pub everything_path: Option<String>,
    pub auto_start_everything: bool,
    pub show_recent_apps: bool,
    pub file_search_backend: FileSearchBackend,
    pub ntfs_recycle_with_idle: bool,
    pub demote_system_noise: bool,
    pub file_pinyin_search: bool,
    pub show_mascot: bool,
    pub show_mascot_bubble: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            hotkey: "Alt+Space".to_string(),
            file_prefix: "f ".to_string(),
            search_mode_policy: SearchModePolicy::Isolated,
            autostart: false,
            theme: ThemeMode::System,
            text_color: "auto".to_string(),
            accent_color: "#4f7df3".to_string(),
            highlight_match: true,
            idle_recycle_minutes: 10,
            custom_scan_dirs: Vec::new(),
            everything_path: None,
            auto_start_everything: false,
            show_recent_apps: true,
            file_search_backend: FileSearchBackend::Builtin,
            ntfs_recycle_with_idle: true,
            demote_system_noise: true,
            file_pinyin_search: true,
            show_mascot: true,
            show_mascot_bubble: true,
        }
    }
}

pub fn is_valid_hex_color(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.len() == 7
        && trimmed.starts_with('#')
        && trimmed[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn sanitize_appearance_colors(cfg: &mut AppConfig) {
    let tc = cfg.text_color.trim();
    cfg.text_color = if tc.eq_ignore_ascii_case("auto") || !is_valid_hex_color(tc) {
        "auto".to_string()
    } else {
        tc.to_ascii_lowercase()
    };

    let ac = cfg.accent_color.trim();
    cfg.accent_color = if is_valid_hex_color(ac) {
        ac.to_ascii_lowercase()
    } else {
        "#4f7df3".to_string()
    };
}

pub fn config_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("Miru")
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(config_dir);
    base.join("Miru")
}

pub fn icons_dir() -> PathBuf {
    data_dir().join("icons")
}

pub fn config_file_path() -> PathBuf {
    config_dir().join("config.json")
}

pub fn load_config() -> AppConfig {
    let path = config_file_path();
    match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str::<AppConfig>(&text).unwrap_or_default(),
        Err(_) => AppConfig::default(),
    }
}

pub fn save_config(cfg: &AppConfig) -> Result<(), String> {
    let dir = config_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("创建配置目录失败: {e}"))?;
    let json = serde_json::to_string_pretty(cfg).map_err(|e| format!("序列化配置失败: {e}"))?;
    let tmp = dir.join("config.json.tmp");
    fs::write(&tmp, json).map_err(|e| format!("写入临时配置失败: {e}"))?;
    fs::rename(&tmp, config_file_path()).map_err(|e| format!("保存配置失败: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_config_deserializes_with_appearance_defaults() {
        let legacy_json = r#"{
            "hotkey": "Alt+Space",
            "file_prefix": "f ",
            "search_mode_policy": "isolated",
            "autostart": false,
            "theme": "system",
            "idle_recycle_minutes": 10,
            "custom_scan_dirs": [],
            "everything_path": null,
            "auto_start_everything": false,
            "show_recent_apps": true
        }"#;
        let mut cfg: AppConfig = serde_json::from_str(legacy_json).expect("deserialize legacy");
        assert_eq!(cfg.text_color, "auto");
        assert_eq!(cfg.accent_color, "#4f7df3");
        assert!(cfg.highlight_match);
        assert_eq!(cfg.file_search_backend, FileSearchBackend::Builtin);
        assert!(cfg.ntfs_recycle_with_idle);
        assert!(cfg.demote_system_noise);
        assert!(cfg.file_pinyin_search);
        assert!(cfg.show_mascot);
        assert!(cfg.show_mascot_bubble);

        cfg.text_color = "#FFFFFF".to_string();
        cfg.accent_color = "bad-hex".to_string();
        sanitize_appearance_colors(&mut cfg);
        assert_eq!(cfg.text_color, "#ffffff");
        assert_eq!(cfg.accent_color, "#4f7df3");
    }
}
