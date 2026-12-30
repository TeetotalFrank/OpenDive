//! 运行时设置（`settings.json`）、数据目录与进程内共享状态。

use crate::core::safety::ReviewBroker;
use crate::core::vfs::VfsStore;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// sub2api 平台地址；为空时使用默认值（环境变量优先，见 `net::sub2api`）
    pub platform_url: Option<String>,
    /// sub2api 平台 API Key（明文保存在本机 `settings.json`）
    pub platform_api_key: Option<String>,
    pub model: String,
    pub reasoning: String,
    pub fps: u32,
    pub enable_mic: bool,
    pub proxy_override: Option<String>,
    pub panel_port: u16,
    pub debug_mode: bool,
    pub debug_dir: Option<String>,
    /// "platform" | "webrtc_lora" | "custom_lora"
    pub backend_mode: String,
    pub lora_endpoint: Option<String>,
    pub lora_api_key: Option<String>,
    pub lora_max_steps: u32,
    pub lora_step_delay_ms: u64,
    /// UI theme: "auto" | "dark" | "light"
    pub theme: String,
    /// High-risk audit guard policy: "high_risk" | "strict" | "server_only"
    pub safety_policy: String,
    /// Require explicit Tab/Click approval on `computer.confirm` instead of auto-elapsing timer
    pub confirm_explicit: bool,
    /// Global launcher hotkey: "ctrl+alt+space" | "ctrl+shift+space" | "ctrl+space" | "none"
    pub launcher_hotkey: String,
    /// Play subtle audio chimes on start / stop / high-risk audit alert
    pub sound_effects: bool,
    /// Render visual click-ripples & CUA pointer overlay during remote execution
    pub show_cua_cursor: bool,
    /// Render DrawingScene & RasterInk annotations on screen
    pub show_annotations: bool,
    /// Allow screen annotations to remain visible in capture (`WDA_NONE`, matching official Skydive)
    pub annotations_in_capture: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            platform_url: None,
            platform_api_key: None,
            model: "sd-fast".to_string(),
            reasoning: "low".to_string(),
            fps: 8,
            enable_mic: true,
            proxy_override: None,
            panel_port: 17891,
            debug_mode: true,
            debug_dir: None,
            backend_mode: "platform".to_string(),
            lora_endpoint: None,
            lora_api_key: None,
            lora_max_steps: 20,
            lora_step_delay_ms: 650,
            theme: "dark".to_string(),
            safety_policy: "high_risk".to_string(),
            confirm_explicit: false,
            launcher_hotkey: "ctrl+alt+space".to_string(),
            sound_effects: true,
            show_cua_cursor: true,
            show_annotations: true,
            annotations_in_capture: true,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct LiveSessionStatus {
    pub state: String,
    /// 当前会话接入的后端（平台主机名或自建后端标识）
    pub backend: Option<String>,
    pub session_id: Option<String>,
    pub rtt_ms: f64,
    pub last_action: Option<String>,
}

pub struct SettingsStore {
    data_dir: PathBuf,
    settings: AppSettings,
}

pub struct SharedAppState {
    pub store: Mutex<SettingsStore>,
    pub live: Mutex<LiveSessionStatus>,
    pub panel_url: Mutex<Option<String>>,
    pub vfs: Mutex<VfsStore>,
    pub reviews: Arc<ReviewBroker>,
    pub ui_actions: Mutex<VecDeque<String>>,
}

impl SharedAppState {
    pub fn load_or_init() -> Self {
        let store = SettingsStore::load_or_init();
        let vfs = VfsStore::load_from_dir(store.data_dir().to_path_buf());
        Self {
            store: Mutex::new(store),
            live: Mutex::new(LiveSessionStatus {
                state: "Idle".to_string(),
                ..Default::default()
            }),
            panel_url: Mutex::new(None),
            vfs: Mutex::new(vfs),
            reviews: Arc::new(ReviewBroker::new()),
            ui_actions: Mutex::new(VecDeque::new()),
        }
    }

    pub fn push_ui_action(&self, action: impl Into<String>) {
        if let Ok(mut q) = self.ui_actions.lock() {
            if q.len() < 32 {
                q.push_back(action.into());
            }
        }
    }

    pub fn drain_ui_actions(&self) -> Vec<String> {
        if let Ok(mut q) = self.ui_actions.lock() {
            q.drain(..).collect()
        } else {
            Vec::new()
        }
    }

    pub fn set_live_status(&self, state: &str, backend: Option<String>, sid: Option<String>) {
        if let Ok(mut g) = self.live.lock() {
            g.state = state.to_string();
            if backend.is_some() {
                g.backend = backend;
            }
            if sid.is_some() {
                g.session_id = sid;
            }
            if state == "Idle" || state == "Stopped" || state == "Done" {
                g.rtt_ms = 0.0;
            }
        }
    }

    pub fn update_live_metrics(&self, rtt_ms: Option<f64>, action: Option<String>) {
        if let Ok(mut g) = self.live.lock() {
            if let Some(r) = rtt_ms {
                g.rtt_ms = r;
            }
            if let Some(a) = action {
                g.last_action = Some(a);
            }
        }
    }

    pub fn panel_url(&self) -> Option<String> {
        self.panel_url.lock().ok().and_then(|g| g.clone())
    }
}

pub fn app_data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("OPENMOHANGDIVE_HOME") {
        let trimmed = dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.trim().is_empty() {
            return PathBuf::from(appdata).join("OpenMohangDive");
        }
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        return PathBuf::from(profile).join(".openmohangdive");
    }
    PathBuf::from(".openmohangdive")
}

/// 去掉首尾空白；空字符串视为未设置。
fn non_empty(value: Option<String>) -> Option<String> {
    value
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

impl SettingsStore {
    pub fn load_or_init() -> Self {
        Self::load_from_dir(app_data_dir())
    }

    pub fn load_from_dir(data_dir: PathBuf) -> Self {
        let path = data_dir.join("settings.json");
        let settings = match fs::read_to_string(&path) {
            // 记事本等工具保存的 UTF-8 文件可能带 BOM，serde_json 不接受
            Ok(raw) => match serde_json::from_str(raw.trim_start_matches('\u{feff}')) {
                Ok(s) => s,
                Err(e) => {
                    crate::core::logx::warn(
                        "APP",
                        &format!(
                            "settings.json 解析失败，本次使用默认设置（{}，第 {} 行）",
                            path.display(),
                            e.line()
                        ),
                    );
                    AppSettings::default()
                }
            },
            Err(_) => AppSettings::default(),
        };
        Self { data_dir, settings }
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn settings(&self) -> AppSettings {
        self.settings.clone()
    }

    /// 归一化并持久化设置。`platform_api_key` 为空表示保留已保存的 Key。
    pub fn update_settings(&mut self, mut next: AppSettings) -> Result<AppSettings, String> {
        next.fps = next.fps.clamp(1, 30);
        if !matches!(
            next.reasoning.as_str(),
            "none" | "minimal" | "xlow" | "low" | "medium" | "high" | "xhigh" | "max"
        ) {
            next.reasoning = "low".to_string();
        }
        if !matches!(next.theme.as_str(), "auto" | "dark" | "light") {
            next.theme = "dark".to_string();
        }
        if !matches!(
            next.safety_policy.as_str(),
            "high_risk" | "strict" | "server_only"
        ) {
            next.safety_policy = "high_risk".to_string();
        }
        if !matches!(
            next.launcher_hotkey.as_str(),
            "ctrl+alt+space" | "ctrl+shift+space" | "ctrl+space" | "none"
        ) {
            next.launcher_hotkey = "ctrl+alt+space".to_string();
        }
        if next.model.trim().is_empty() {
            next.model = "sd-fast".to_string();
        }
        next.platform_url = non_empty(next.platform_url);
        next.platform_api_key =
            non_empty(next.platform_api_key).or_else(|| self.settings.platform_api_key.clone());
        next.proxy_override = non_empty(next.proxy_override);
        next.debug_dir = non_empty(next.debug_dir);
        if !matches!(
            next.backend_mode.as_str(),
            "platform" | "webrtc_lora" | "custom_lora"
        ) {
            next.backend_mode = "platform".to_string();
        }
        next.lora_endpoint = non_empty(next.lora_endpoint)
            .map(|s| s.trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty());
        next.lora_api_key = non_empty(next.lora_api_key);
        next.lora_max_steps = next.lora_max_steps.clamp(1, 100);
        next.lora_step_delay_ms = next.lora_step_delay_ms.clamp(100, 10_000);
        if next.panel_port == 0 {
            next.panel_port = self.settings.panel_port;
        }
        self.settings = next;
        self.save_settings()?;
        Ok(self.settings.clone())
    }

    fn save_settings(&self) -> Result<(), String> {
        fs::create_dir_all(&self.data_dir).map_err(|e| {
            format!(
                "Failed creating data dir {}: {}",
                self.data_dir.display(),
                e
            )
        })?;
        let json_str = serde_json::to_string_pretty(&self.settings)
            .map_err(|e| format!("Serialize settings failed: {}", e))?;
        fs::write(self.data_dir.join("settings.json"), json_str)
            .map_err(|e| format!("Write settings.json failed: {}", e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store() -> (SettingsStore, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "openmohangdive_settings_test_{}",
            uuid::Uuid::new_v4().simple()
        ));
        (SettingsStore::load_from_dir(dir.clone()), dir)
    }

    #[test]
    fn blank_platform_key_keeps_saved_key() {
        let (mut store, dir) = temp_store();
        let mut s = store.settings();
        s.platform_api_key = Some(" sk-test ".to_string());
        store.update_settings(s).unwrap();

        let mut s = store.settings();
        s.platform_api_key = None;
        assert_eq!(
            store
                .update_settings(s)
                .unwrap()
                .platform_api_key
                .as_deref(),
            Some("sk-test")
        );
        assert_eq!(
            SettingsStore::load_from_dir(dir.clone())
                .settings()
                .platform_api_key
                .as_deref(),
            Some("sk-test")
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn loads_hand_edited_partial_file_with_bom_and_legacy_fields() {
        let (_, dir) = temp_store();
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("settings.json"),
            "\u{feff}{\"platform_url\":\"https://example.invalid\",\"platform_api_key\":\"sk-x\",\"strategy\":\"failover\"}",
        )
        .unwrap();
        let s = SettingsStore::load_from_dir(dir.clone()).settings();
        assert_eq!(s.platform_url.as_deref(), Some("https://example.invalid"));
        assert_eq!(s.platform_api_key.as_deref(), Some("sk-x"));
        assert_eq!(s.backend_mode, "platform");
        let _ = fs::remove_dir_all(dir);
    }
}
