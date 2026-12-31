//! Redesigned Skydive-aligned Floating Composer Capsule, NoticePill / TaskPill stack,
//! Context Menu, System Tray icon, Global Launcher Hotkey, and Native Popup Coordinator.
//!
//! Aligns with official `Skydive.exe` (`Skydive.xaml`, `ComposerMaterial.xaml`, `NoticePill.xaml`,
//! `TaskPill.xaml`, `TaskWorkingTitle.xaml`, `ClickPausePillWindows`, `TaskNotes.xaml`, `Feedback.xaml`):
//! - Frosted Midnight Obsidian Dark & Porcelain Mist Light themes (`ThemePalette`)
//! - Animated 6-petal Blossom orb emblem + Submission Glow shimmer bar
//! - Inline clickable Reasoning Effort chip (`Low` / `Med` / `High` / `XHi`)
//! - 4-bar animated live microphone waveform (`Bar0..Bar3`)
//! - Official `NoticePill` (Safety Checking, Dark Safety Blocked verdict with red `blocked` tag,
//!   Connection Error + Retry) AND `TaskPill` (shimmer working title + `Esc` keycap hint + Notes quick button)
//! - Official Context Menu + System Tray + Global Launcher Hotkey (`Ctrl+Alt+Space` / `Ctrl+Shift+Space` / `Ctrl+Space`)
//! - Live hooks connecting `ReviewBroker` to `review_modal::spawn_review_modal`

pub mod canvas;
pub mod overlay;
pub mod popups;
pub mod render;
pub mod review_modal;

use crate::core::settings::SharedAppState;
use crate::core::logx;
use crate::core::safety::build_preview_audit_review;
use crate::core::session::{self, SessionConfig, SessionHandle, UiEvent};
use crate::media::capture;
use crate::net::sub2api;
use crate::platform::{permission, win32};
use crate::web;
use render::{
    blend_gdi_text, blend_gdi_text_alpha, create_cjk_control_font, create_ui_font, delete_ui_font,
    dist, draw_circle_aa,
    draw_colored_shadow_pill, draw_glass_pill, draw_logo, draw_mic_icon, draw_play_triangle,
    draw_rounded_rect_aa, draw_segment_aa, draw_shield_icon, draw_sliders_icon, draw_spinner_arc,
    draw_submission_glow, draw_waveform_bars, draw_wifi_alert_icon, measure_text_width,
    play_chime, present_layered_argb, sd_rounded_box, ChimeKind, LogoBitmap, ThemePalette,
};
use std::process::Command;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc;

static PILL_HWND_RAW: AtomicIsize = AtomicIsize::new(0);
static EDIT_HWND_RAW: AtomicIsize = AtomicIsize::new(0);
static LAST_EXTERNAL_FG_HWND: AtomicIsize = AtomicIsize::new(0);

pub fn is_own_hwnd(hwnd: win32::HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    if overlay::is_overlay_hwnd(hwnd)
        || review_modal::is_review_modal_hwnd(hwnd)
        || popups::is_popup_hwnd(hwnd)
    {
        return true;
    }
    let h = hwnd as isize;
    let pill = PILL_HWND_RAW.load(Ordering::Acquire);
    let edit = EDIT_HWND_RAW.load(Ordering::Acquire);
    if (pill != 0 && h == pill) || (edit != 0 && h == edit) {
        return true;
    }
    let mut pid: win32::DWORD = 0;
    unsafe {
        win32::GetWindowThreadProcessId(hwnd, &mut pid);
        pid != 0 && pid == win32::GetCurrentProcessId()
    }
}

pub fn last_external_foreground_hwnd() -> Option<win32::HWND> {
    let raw = LAST_EXTERNAL_FG_HWND.load(Ordering::Acquire);
    if raw != 0 {
        let hw = raw as win32::HWND;
        if unsafe { win32::IsWindowVisible(hw) } != 0 && !is_own_hwnd(hw) {
            return Some(hw);
        }
    }
    None
}

pub fn restore_external_foreground() {
    unsafe {
        let fg = win32::GetForegroundWindow();
        if !fg.is_null() && !is_own_hwnd(fg) {
            return;
        }
        if let Some(ext) = last_external_foreground_hwnd() {
            let _ = win32::BringWindowToTop(ext);
            let _ = win32::SetForegroundWindow(ext);
        }
    }
}

pub fn set_pill_click_through(passthrough: bool) {
    for slot in [&PILL_HWND_RAW, &EDIT_HWND_RAW] {
        let raw = slot.load(Ordering::Acquire);
        if raw != 0 {
            let hw = raw as win32::HWND;
            unsafe {
                let ex = win32::GetWindowLongPtrW(hw, win32::GWL_EXSTYLE);
                let next = if passthrough {
                    ex | (win32::WS_EX_TRANSPARENT as isize) | (win32::WS_EX_LAYERED as isize)
                } else {
                    ex & !(win32::WS_EX_TRANSPARENT as isize)
                };
                if next != ex {
                    win32::SetWindowLongPtrW(hw, win32::GWL_EXSTYLE, next);
                    let _ = win32::SetWindowPos(
                        hw,
                        ptr::null_mut(),
                        0,
                        0,
                        0,
                        0,
                        win32::SWP_NOMOVE
                            | win32::SWP_NOSIZE
                            | win32::SWP_NOZORDER
                            | win32::SWP_NOACTIVATE
                            | win32::SWP_FRAMECHANGED,
                    );
                }
            }
        }
    }
}

// Upgraded atmospheric floating capsule geometry (logical px)
const LOGICAL_W: f32 = 548.0;
const LOGICAL_H: f32 = 148.0;

const TOP_X: f32 = 24.0;
const TOP_Y: f32 = 16.0;
const TOP_W: f32 = 500.0;
const TOP_H: f32 = 58.0;
const TOP_R: f32 = 29.0;

const BLOSSOM_CX: f32 = 54.0;
const BLOSSOM_CY: f32 = 45.0;
const BLOSSOM_R: f32 = 14.5;

const EDIT_X: f32 = 78.0;
const EDIT_Y: f32 = 33.0;
const EDIT_W: f32 = 252.0;
const EDIT_H: f32 = 25.0;

const REASON_X: f32 = 338.0;
const REASON_Y: f32 = 32.0;
const REASON_W: f32 = 44.0;
const REASON_H: f32 = 26.0;

const MENU_CX: f32 = 403.0;
const MENU_CY: f32 = 45.0;
const MENU_R: f32 = 15.0;

const MIC_CX: f32 = 441.0;
const MIC_CY: f32 = 45.0;
const MIC_R: f32 = 16.0;

const ACT_CX: f32 = 487.0;
const ACT_CY: f32 = 45.0;
const ACT_R: f32 = 19.0;

const CLOSE_CX: f32 = 519.0;
const CLOSE_CY: f32 = 20.0;
const CLOSE_R: f32 = 11.0;

const BOT_Y: f32 = 84.0;
const BOT_H: f32 = 40.0;
const BOT_R: f32 = 20.0;

const TIMER_ID: usize = 1;
const SMOKE_TIMER_ID: usize = 2;
const HOTKEY_ID: i32 = 0x5344;
const WM_TRAY_ICON: win32::UINT = win32::WM_APP + 41;

// Context menu command IDs
const CMD_REASON_LOW: usize = 101;
const CMD_REASON_MED: usize = 102;
const CMD_REASON_HIGH: usize = 103;
const CMD_REASON_XHIGH: usize = 104;
const CMD_SAFETY_HIGH: usize = 111;
const CMD_SAFETY_STRICT: usize = 112;
const CMD_SAFETY_SERVER: usize = 113;
const CMD_THEME_DARK: usize = 121;
const CMD_THEME_LIGHT: usize = 122;
const CMD_THEME_AUTO: usize = 123;
const CMD_OPEN_NOTES: usize = 131;
const CMD_OPEN_CANVAS: usize = 132;
const CMD_CLEAR_ANNOTATIONS: usize = 133;
const CMD_TEST_AUDIT: usize = 134;
const CMD_OPEN_FEEDBACK: usize = 135;
const CMD_OPEN_PANEL: usize = 136;
const CMD_OPEN_LOGS: usize = 137;
const CMD_PLATFORM_KEY: usize = 138;

const EDIT_CUE: &str = "Control computer · 输入或说出指令";
const KEY_CUE: &str = "粘贴平台 Key，按回车保存";
const MSG_KEY_PROMPT: &str = "没有平台 Key 可点右侧获取，按 Esc 取消";
const MSG_KEY_REQUIRED: &str = "还没有平台 Key？点右侧获取";
const MSG_MIC_BLOCKED: &str = "麦克风未授权，允许后才能语音，打字不受影响";
/// 每隔多少个界面刷新周期（45 ms）检查一次授权和 Key 是否已就绪
const SETUP_POLL_TICKS: u32 = 22;
/// `EDIT` 控件的掩码字符消息
const EM_SETPASSWORDCHAR: win32::UINT = 0x00CC;
const CMD_QUIT: usize = 199;

#[derive(Clone, Debug)]
pub struct UiOptions {
    pub model: Option<String>,
    pub reasoning: Option<String>,
    pub fps: Option<u32>,
    pub force_no_mic: bool,
    pub initial_prompt: String,
    pub window_title: Option<String>,
    pub smoke_ui_ms: Option<u64>,
    pub ui_screenshot: Option<String>,
    pub preview_error: Option<String>,
    pub preview_state: Option<String>,
    pub preview_theme: Option<String>,
    pub open_panel_on_start: bool,
    pub panel_port: Option<u16>,
    pub debug_mode: bool,
    pub debug_dir: Option<String>,
    pub backend_mode: Option<String>,
    pub lora_endpoint: Option<String>,
    pub lora_api_key: Option<String>,
    pub lora_max_steps: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
enum NoticeStyle {
    Neutral,
    Connecting,
    LiveTask,
    SafetyChecking,
    SafetyBlocked,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
enum UiPhase {
    Idle,
    Connecting(String),
    Live {
        status: String,
        working_title: String,
        action: String,
        ai_message: String,
        rtt_ms: f64,
        safety_checking: bool,
        safety_blocked: Option<String>,
    },
    /// 麦克风被系统隐私设置禁止，等待用户去设置或跳过
    NeedMic,
    /// 正在填写平台 API Key；`required` 表示目前没有可用的 Key
    NeedKey { message: String, required: bool },
    /// 一次性的本地提示（不带操作按钮）
    Info(String),
    Finished(String),
    Error(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    None,
    Drag,
    Blossom,
    Reasoning,
    Menu,
    Mic,
    Action,
    Close,
    NoticeAction,
    NoticeDismiss,
    StatusBar,
}

#[derive(Clone, Copy, Default)]
struct RectF {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl RectF {
    fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

/// 开始会话前还没准备好的一项
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SetupStep {
    Key,
    Microphone,
    Ready,
}

/// 先填平台 API Key，再处理麦克风授权。
fn next_setup_step(key_missing: bool, mic_blocked: bool) -> SetupStep {
    if key_missing {
        SetupStep::Key
    } else if mic_blocked {
        SetupStep::Microphone
    } else {
        SetupStep::Ready
    }
}

/// 没有可用的 Key 时不能退出填写；会话进行中例外，输入框要留给纠偏指令。
fn can_leave_key_entry(session_active: bool, key_missing: bool) -> bool {
    session_active || !key_missing
}

struct AppState {
    hwnd: win32::HWND,
    edit_hwnd: win32::HWND,
    orig_edit_proc: win32::WNDPROC,
    edit_bg_brush: win32::HBRUSH,
    edit_ctrl_font: win32::HFONT,
    edit_font: win32::HFONT,
    text_font: win32::HFONT,
    badge_font: win32::HFONT,
    btn_font: win32::HFONT,
    /// 浮窗左侧的 logo；资源加载失败时不绘制
    logo: Option<LogoBitmap>,
    palette: ThemePalette,
    theme_setting: String,
    hotkey_setting: String,
    tray_added: bool,
    scale: f32,
    win_w: i32,
    win_h: i32,
    win_x: i32,
    win_y: i32,

    opts: UiOptions,
    shared: Arc<SharedAppState>,
    phase: UiPhase,
    last_prompt: String,
    mic_enabled: Arc<AtomicBool>,
    mic_level: Arc<AtomicU32>,
    session: Option<SessionHandle>,
    ui_rx: Option<mpsc::UnboundedReceiver<UiEvent>>,
    rt: tokio::runtime::Runtime,

    hover: Hit,
    dragging: bool,
    drag_start_cursor: win32::POINT,
    drag_start_win: win32::POINT,
    tracking_leave: bool,
    anim_tick: u32,
    edit_focused: bool,
    /// 输入框当前用于填写平台 API Key，而不是任务指令
    key_entry: bool,
    /// 填写 Key 之前输入框里的任务，填完或取消后放回
    key_draft: String,
    /// 用户已选择不开麦克风，不再主动提示
    mic_prompt_skipped: bool,

    status_rect: RectF,
    notice_action_rect: RectF,
    notice_dismiss_rect: RectF,
    dirty: bool,
    canvas: Vec<u32>,
}

impl AppState {
    fn is_active(&self) -> bool {
        matches!(self.phase, UiPhase::Connecting(_) | UiPhase::Live { .. })
    }

    fn px(&self, logical: f32) -> i32 {
        (logical * self.scale).round() as i32
    }

    fn current_reasoning(&self) -> String {
        self.opts
            .reasoning
            .clone()
            .unwrap_or_else(|| self.shared.store.lock().unwrap().settings().reasoning)
    }

    fn reasoning_short_label(&self) -> &'static str {
        match self.current_reasoning().as_str() {
            "none" | "minimal" => "Min",
            "xlow" => "XLo",
            "medium" => "Med",
            "high" => "High",
            "xhigh" | "max" => "XHi",
            _ => "Low",
        }
    }

    fn apply_theme(&mut self, theme: &str) {
        let next_pal = ThemePalette::resolve(theme);
        if next_pal != self.palette || self.theme_setting != theme {
            self.palette = next_pal;
            self.theme_setting = theme.to_string();
            unsafe {
                win32::DeleteObject(self.edit_bg_brush);
                self.edit_bg_brush = win32::CreateSolidBrush(next_pal.edit_bg_bgr);
                win32::InvalidateRect(self.edit_hwnd, ptr::null(), 1);
            }
            self.dirty = true;
        }
    }

    fn apply_hotkey(&mut self, hotkey: &str) {
        if self.hotkey_setting == hotkey || self.opts.smoke_ui_ms.is_some() {
            return;
        }
        unsafe {
            let _ = win32::UnregisterHotKey(self.hwnd, HOTKEY_ID);
            let mods = match hotkey {
                "ctrl+space" => Some(win32::MOD_CONTROL | win32::MOD_NOREPEAT),
                "ctrl+shift+space" => Some(win32::MOD_CONTROL | win32::MOD_SHIFT | win32::MOD_NOREPEAT),
                "ctrl+alt+space" => Some(win32::MOD_CONTROL | win32::MOD_ALT | win32::MOD_NOREPEAT),
                _ => None,
            };
            if let Some(m) = mods {
                let ok = win32::RegisterHotKey(self.hwnd, HOTKEY_ID, m, win32::VK_SPACE);
                logx::info("UI", &format!("Global hotkey '{}' registered={}", hotkey, ok != 0));
            }
        }
        self.hotkey_setting = hotkey.to_string();
    }

    fn notice_display(&self) -> Option<(NoticeStyle, String, Option<&'static str>, bool)> {
        match &self.phase {
            UiPhase::Idle => None,
            UiPhase::Connecting(msg) => Some((NoticeStyle::Connecting, msg.clone(), None, false)),
            UiPhase::Live {
                status,
                working_title,
                action,
                ai_message,
                rtt_ms,
                safety_checking,
                safety_blocked,
            } => {
                if *safety_checking {
                    return Some((
                        NoticeStyle::SafetyChecking,
                        "正在进行高危安全审核 (Checking safety)…".to_string(),
                        None,
                        false,
                    ));
                }
                if let Some(ref blocked) = safety_blocked {
                    return Some((
                        NoticeStyle::SafetyBlocked,
                        blocked.clone(),
                        Some("审核"),
                        true,
                    ));
                }
                if !ai_message.is_empty() {
                    return Some((NoticeStyle::LiveTask, ai_message.clone(), Some("笔记"), false));
                }
                if !working_title.is_empty() {
                    let txt = if *rtt_ms > 0.5 {
                        format!("{} · {:.0}ms", working_title, rtt_ms)
                    } else {
                        working_title.clone()
                    };
                    return Some((NoticeStyle::LiveTask, txt, Some("笔记"), false));
                }
                let mut s = if *rtt_ms > 0.5 {
                    format!("Live · {:.0}ms", rtt_ms)
                } else {
                    status.clone()
                };
                if !action.is_empty() {
                    s.push_str(" · ");
                    s.push_str(action);
                }
                Some((NoticeStyle::LiveTask, s, Some("笔记"), false))
            }
            UiPhase::NeedMic => Some((
                NoticeStyle::Neutral,
                MSG_MIC_BLOCKED.to_string(),
                Some("去设置"),
                true,
            )),
            UiPhase::NeedKey { message, .. } => {
                Some((NoticeStyle::Neutral, message.clone(), Some("去获取"), false))
            }
            UiPhase::Info(msg) => Some((NoticeStyle::Neutral, msg.clone(), None, true)),
            UiPhase::Finished(msg) => Some((NoticeStyle::Neutral, msg.clone(), Some("反馈"), true)),
            UiPhase::Error(msg) => Some((NoticeStyle::Error, shorten_error(msg), Some("Retry"), false)),
        }
    }

    fn hit_test(&self, lx: f32, ly: f32) -> Hit {
        if dist(lx, ly, CLOSE_CX, CLOSE_CY) <= CLOSE_R + 2.0 {
            return Hit::Close;
        }
        if dist(lx, ly, ACT_CX, ACT_CY) <= ACT_R + 1.0 {
            return Hit::Action;
        }
        if dist(lx, ly, MIC_CX, MIC_CY) <= MIC_R + 1.0 {
            return Hit::Mic;
        }
        if dist(lx, ly, MENU_CX, MENU_CY) <= MENU_R + 1.0 {
            return Hit::Menu;
        }
        if lx >= REASON_X && lx <= REASON_X + REASON_W && ly >= REASON_Y && ly <= REASON_Y + REASON_H {
            return Hit::Reasoning;
        }
        if dist(lx, ly, BLOSSOM_CX, BLOSSOM_CY) <= BLOSSOM_R + 3.0 {
            return Hit::Blossom;
        }
        if self.notice_dismiss_rect.w > 0.0 && self.notice_dismiss_rect.contains(lx, ly) {
            return Hit::NoticeDismiss;
        }
        if self.notice_action_rect.w > 0.0 && self.notice_action_rect.contains(lx, ly) {
            return Hit::NoticeAction;
        }
        if self.status_rect.w > 0.0 && self.status_rect.contains(lx, ly) {
            return Hit::StatusBar;
        }
        if sd_rounded_box(
            lx - (TOP_X + TOP_W * 0.5),
            ly - (TOP_Y + TOP_H * 0.5),
            TOP_W * 0.5,
            TOP_H * 0.5,
            TOP_R,
        ) <= 0.0
        {
            return Hit::Drag;
        }
        Hit::None
    }

    fn read_edit_text(&self) -> String {
        unsafe {
            let mut buf = [0u16; 1024];
            let n = win32::GetWindowTextW(self.edit_hwnd, buf.as_mut_ptr(), buf.len() as i32);
            if n <= 0 {
                return String::new();
            }
            String::from_utf16_lossy(&buf[..n as usize])
                .trim()
                .to_string()
        }
    }

    fn set_edit_text(&self, text: &str) {
        unsafe {
            let text = win32::wide(text);
            win32::SetWindowTextW(self.edit_hwnd, text.as_ptr());
        }
    }

    fn clear_edit_text(&self) {
        self.set_edit_text("");
    }

    fn set_edit_mode(&mut self, key_entry: bool) {
        self.key_entry = key_entry;
        self.clear_edit_text();
        let cue = win32::wide(if key_entry { KEY_CUE } else { EDIT_CUE });
        unsafe {
            let mask = if key_entry { '•' as usize } else { 0 };
            win32::SendMessageW(self.edit_hwnd, EM_SETPASSWORDCHAR, mask, 0);
            win32::SendMessageW(self.edit_hwnd, win32::EM_SETCUEBANNER, 1, cue.as_ptr() as isize);
            win32::InvalidateRect(self.edit_hwnd, ptr::null(), 1);
        }
    }

    /// 在浮窗里提示一句话；会话进行中只更新动作文字，不打断当前状态。
    fn show_info(&mut self, message: &str) {
        match &mut self.phase {
            UiPhase::Live { action, ai_message, .. } => {
                ai_message.clear();
                *action = message.to_string();
            }
            UiPhase::Connecting(_) => {}
            _ => self.phase = UiPhase::Info(message.to_string()),
        }
        self.dirty = true;
        self.render();
    }

    /// 当前后端需要平台 API Key，但还没有可用的。
    fn key_missing(&self) -> bool {
        let settings = self.shared.store.lock().unwrap().settings();
        let backend = self
            .opts
            .backend_mode
            .as_deref()
            .unwrap_or(&settings.backend_mode);
        !matches!(backend, "custom_lora" | "webrtc_lora") && sub2api::needs_api_key(&settings)
    }

    /// 用户想用麦克风，但系统隐私设置不允许。
    fn mic_blocked(&self) -> bool {
        self.mic_enabled.load(Ordering::Relaxed) && permission::microphone_blocked()
    }

    fn prompt_microphone(&mut self) {
        logx::warn("UI", "Microphone access is denied by Windows privacy settings");
        self.phase = UiPhase::NeedMic;
        self.dirty = true;
        self.render();
    }

    /// 依次检查平台 API Key 和系统授权，提示第一项没准备好的。
    fn run_setup_checks(&mut self) {
        if self.is_active() {
            return;
        }
        let mic_blocked = !self.mic_prompt_skipped && self.mic_blocked();
        match next_setup_step(self.key_missing(), mic_blocked) {
            SetupStep::Key => {
                let draft = self.read_edit_text();
                self.begin_key_entry(draft);
            }
            SetupStep::Microphone => self.prompt_microphone(),
            SetupStep::Ready => {}
        }
    }

    /// 开始会话前的检查；没准备好时给出引导并返回 `false`，任务文字会保留。
    fn ready_to_start(&mut self, prompt: &str) -> bool {
        // 有文字任务时没有麦克风也能进行，只在纯语音开始时拦下
        let mic_blocked = prompt.is_empty() && !self.mic_prompt_skipped && self.mic_blocked();
        match next_setup_step(self.key_missing(), mic_blocked) {
            SetupStep::Key => self.begin_key_entry(prompt.to_string()),
            SetupStep::Microphone => self.prompt_microphone(),
            SetupStep::Ready => return true,
        }
        false
    }

    /// 用户可能刚在系统设置里打开了开关，或在 Web 面板里填好了 Key。
    fn poll_setup(&mut self) {
        match self.phase {
            UiPhase::NeedMic if !self.mic_blocked() => {
                self.show_info("麦克风已允许，可以开始了");
                self.run_setup_checks();
            }
            // 用户正在输入时不打断
            UiPhase::NeedKey { required: true, .. }
                if self.read_edit_text().is_empty() && !self.key_missing() =>
            {
                self.end_key_entry();
                self.show_info("平台已就绪，可以开始了");
                self.run_setup_checks();
            }
            _ => {}
        }
    }

    /// 跳过麦克风授权，继续检查下一项。
    fn skip_microphone(&mut self) {
        self.mic_prompt_skipped = true;
        self.phase = UiPhase::Idle;
        self.dirty = true;
        self.run_setup_checks();
        self.render();
    }

    fn open_microphone_settings(&mut self) {
        if let Err(e) = permission::open_microphone_settings() {
            logx::warn("UI", &format!("Failed opening microphone settings: {}", e));
            self.show_info("打不开系统设置，请手动前往：隐私 > 麦克风");
        }
    }

    /// 打开平台网站，让用户获取 API Key。
    fn open_key_page(&mut self) {
        let settings = self.shared.store.lock().unwrap().settings();
        let opened = sub2api::site_url(&settings).and_then(|url| permission::open_web_page(&url));
        if let Err(e) = opened {
            logx::warn("UI", &format!("Failed opening platform site: {}", e));
            self.show_key_prompt("打不开平台网站，请手动用浏览器访问");
        }
    }

    /// 填写 Key 期间的提示；会话进行中只更新动作文字。
    fn show_key_prompt(&mut self, message: &str) {
        if self.is_active() {
            self.show_info(message);
            return;
        }
        self.phase = UiPhase::NeedKey {
            message: message.to_string(),
            required: self.key_missing(),
        };
        self.dirty = true;
        self.render();
    }

    /// 把输入框切换为填写平台 API Key；`draft` 是要保留的任务文字。
    fn begin_key_entry(&mut self, draft: String) {
        // 已在填写时输入框里是 Key，不能当成任务保存
        if !self.key_entry {
            self.key_draft = draft;
            self.set_edit_mode(true);
        }
        unsafe {
            let _ = win32::SetForegroundWindow(self.edit_hwnd);
            win32::SetFocus(self.edit_hwnd);
        }
        self.show_key_prompt(if self.key_missing() {
            MSG_KEY_REQUIRED
        } else {
            MSG_KEY_PROMPT
        });
    }

    /// 恢复为任务输入框，并放回之前的任务文字。
    fn end_key_entry(&mut self) {
        self.set_edit_mode(false);
        let draft = std::mem::take(&mut self.key_draft);
        self.set_edit_text(&draft);
    }

    /// 点击滑块按钮：进入或退出平台 API Key 填写模式。
    fn toggle_key_entry(&mut self) {
        if self.key_entry && can_leave_key_entry(self.is_active(), self.key_missing()) {
            self.cancel_key_entry();
            return;
        }
        let draft = self.read_edit_text();
        self.begin_key_entry(draft);
    }

    /// 取消填写；还没有可用的 Key 时只清空输入，继续引导。
    fn cancel_key_entry(&mut self) {
        if !can_leave_key_entry(self.is_active(), self.key_missing()) {
            self.clear_edit_text();
            self.begin_key_entry(String::new());
            return;
        }
        self.end_key_entry();
        if matches!(self.phase, UiPhase::Info(_) | UiPhase::NeedKey { .. }) {
            self.phase = UiPhase::Idle;
        }
        self.dirty = true;
        self.render();
    }

    fn submit_key_entry(&mut self) {
        let text = self.read_edit_text();
        if text.is_empty() {
            self.cancel_key_entry();
            return;
        }
        let saved = sub2api::validate_api_key(&text).and_then(|key| {
            let mut store = self
                .shared
                .store
                .lock()
                .map_err(|_| "保存 API Key 失败".to_string())?;
            let mut s = store.settings();
            s.platform_api_key = Some(key);
            store.update_settings(s).map(|_| ())
        });
        match saved {
            Ok(()) => {
                self.end_key_entry();
                logx::info("UI", "Platform API key saved from floating window");
                self.show_info(if sub2api::env_value(sub2api::ENV_PLATFORM_KEY).is_some() {
                    "已保存，但环境变量中的 Key 优先生效"
                } else {
                    "平台 API Key 已保存"
                });
                self.run_setup_checks();
            }
            Err(e) => {
                logx::warn("UI", &format!("Saving platform API key failed: {}", e));
                self.show_key_prompt(&e);
            }
        }
    }

    fn cycle_reasoning(&mut self) {
        let cur = self.current_reasoning();
        let next = match cur.as_str() {
            "low" => "medium",
            "medium" => "high",
            "high" => "xhigh",
            _ => "low",
        };
        self.set_reasoning(next);
    }

    fn set_reasoning(&mut self, level: &str) {
        self.opts.reasoning = Some(level.to_string());
        if let Ok(mut store) = self.shared.store.lock() {
            let mut s = store.settings();
            s.reasoning = level.to_string();
            let _ = store.update_settings(s);
        }
        self.dirty = true;
        self.render();
    }

    fn set_safety_policy(&mut self, policy: &str) {
        if let Ok(mut store) = self.shared.store.lock() {
            let mut s = store.settings();
            s.safety_policy = policy.to_string();
            let _ = store.update_settings(s);
        }
        self.dirty = true;
        self.render();
    }

    fn set_theme_setting(&mut self, theme: &str) {
        if let Ok(mut store) = self.shared.store.lock() {
            let mut s = store.settings();
            s.theme = theme.to_string();
            let _ = store.update_settings(s);
        }
        self.apply_theme(theme);
        self.render();
    }

    fn trigger_preview_audit(&self) {
        let review = build_preview_audit_review();
        let _ = self.shared.reviews.post_async_review(review);
    }

    fn show_context_menu(&mut self, sx: i32, sy: i32) {
        let settings = self.shared.store.lock().unwrap().settings();
        let reasoning = self.current_reasoning();
        unsafe {
            let menu = win32::CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            let add = |id: usize, label: &str, checked: bool| {
                let w = win32::wide(label);
                let flags = win32::MF_STRING | if checked { win32::MF_CHECKED } else { 0 };
                win32::AppendMenuW(menu, flags, id, w.as_ptr());
            };
            let sep = || {
                win32::AppendMenuW(menu, win32::MF_SEPARATOR, 0, ptr::null());
            };

            add(CMD_REASON_LOW, "推理强度: Low（极速）", reasoning == "low");
            add(CMD_REASON_MED, "推理强度: Medium（均衡）", reasoning == "medium");
            add(CMD_REASON_HIGH, "推理强度: High（深度）", reasoning == "high");
            add(CMD_REASON_XHIGH, "推理强度: XHigh（极限）", reasoning == "xhigh" || reasoning == "max");
            sep();
            add(CMD_SAFETY_HIGH, "安全审核: 高危操作弹窗审核（推荐）", settings.safety_policy == "high_risk");
            add(CMD_SAFETY_STRICT, "安全审核: 严格全量审核", settings.safety_policy == "strict");
            add(CMD_SAFETY_SERVER, "安全审核: 仅服务端 Confirm", settings.safety_policy == "server_only");
            sep();
            add(CMD_THEME_DARK, "外观主题: 暗夜玻璃 (Dark)", settings.theme == "dark");
            add(CMD_THEME_LIGHT, "外观主题: 瓷白通透 (Light)", settings.theme == "light");
            add(CMD_THEME_AUTO, "外观主题: 跟随 Windows 系统", settings.theme == "auto");
            sep();
            add(CMD_OPEN_NOTES, "任务笔记与 VFS 记忆 (Task Notes)…", false);
            add(CMD_OPEN_CANVAS, "打开协作画布 (Skydive Canvas)…", false);
            add(CMD_CLEAR_ANNOTATIONS, "清除全部屏幕标注 (Clear Annotations)", false);
            add(CMD_TEST_AUDIT, "预览高危操作审核弹窗…", false);
            add(CMD_OPEN_FEEDBACK, "提交会话反馈 (Feedback)…", false);
            sep();
            add(CMD_PLATFORM_KEY, "填写平台 API Key…", false);
            add(CMD_OPEN_PANEL, "打开 Web 管理控制台 (Settings)…", false);
            add(CMD_OPEN_LOGS, "查看本地脱敏诊断日志…", false);
            sep();
            add(CMD_QUIT, "退出 OpenMohangDive", false);

            let _ = win32::SetForegroundWindow(self.hwnd);
            let cmd = win32::TrackPopupMenu(
                menu,
                win32::TPM_LEFTALIGN | win32::TPM_RETURNCMD | win32::TPM_NONOTIFY | win32::TPM_RIGHTBUTTON,
                sx,
                sy,
                0,
                self.hwnd,
                ptr::null(),
            ) as usize;
            win32::DestroyMenu(menu);

            match cmd {
                CMD_REASON_LOW => self.set_reasoning("low"),
                CMD_REASON_MED => self.set_reasoning("medium"),
                CMD_REASON_HIGH => self.set_reasoning("high"),
                CMD_REASON_XHIGH => self.set_reasoning("xhigh"),
                CMD_SAFETY_HIGH => self.set_safety_policy("high_risk"),
                CMD_SAFETY_STRICT => self.set_safety_policy("strict"),
                CMD_SAFETY_SERVER => self.set_safety_policy("server_only"),
                CMD_THEME_DARK => self.set_theme_setting("dark"),
                CMD_THEME_LIGHT => self.set_theme_setting("light"),
                CMD_THEME_AUTO => self.set_theme_setting("auto"),
                CMD_OPEN_NOTES => popups::open_task_notes_window(self.shared.clone()),
                CMD_OPEN_CANVAS => {
                    canvas::canvas_manager().open_or_update(None, Some("Skydive Canvas"), 620, 440, None);
                }
                CMD_CLEAR_ANNOTATIONS => overlay::overlay().clear_annotations(),
                CMD_TEST_AUDIT => self.trigger_preview_audit(),
                CMD_OPEN_FEEDBACK => popups::open_feedback_window(self.shared.clone()),
                CMD_PLATFORM_KEY => {
                    if !self.key_entry {
                        self.toggle_key_entry();
                    }
                }
                CMD_OPEN_PANEL => self.on_open_panel(),
                CMD_OPEN_LOGS => {
                    let _ = Command::new("notepad.exe").arg(logx::log_path()).spawn();
                }
                CMD_QUIT => {
                    win32::PostMessageW(self.hwnd, win32::WM_CLOSE, 0, 0);
                }
                _ => {}
            }
        }
    }

    fn start_session(&mut self, prompt: String) {
        self.stop_session_internal();
        self.last_prompt = prompt.clone();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let mic_enabled = self.mic_enabled.clone();
        let mic_level = self.mic_level.clone();
        let (steer_tx, steer_rx) = mpsc::unbounded_channel();
        let (ui_tx, ui_rx) = mpsc::unbounded_channel();

        let settings = self.shared.store.lock().unwrap().settings();
        play_chime(ChimeKind::Start, settings.sound_effects);
        overlay::overlay().configure(
            settings.show_annotations,
            settings.annotations_in_capture,
            settings.show_cua_cursor,
        );
        self.shared.reviews.clear_session_bypasses();

        let backend_mode = self
            .opts
            .backend_mode
            .clone()
            .unwrap_or(settings.backend_mode);
        let connecting_label = match backend_mode.as_str() {
            "webrtc_lora" => "正在连接 WebRTC LoRA…".to_string(),
            "custom_lora" => "正在连接 G4 LoRA…".to_string(),
            _ => "正在连接平台…".to_string(),
        };
        let cfg = SessionConfig {
            prompt,
            model: self.opts.model.clone().unwrap_or(settings.model),
            reasoning: self.opts.reasoning.clone().unwrap_or(settings.reasoning),
            fps: self.opts.fps.unwrap_or(settings.fps).clamp(1, 30),
            width: 1280,
            height: 720,
            window_title: self.opts.window_title.clone(),
            proof_file: None,
            save_frame: None,
            timeout_secs: None,
            enable_mic: !self.opts.force_no_mic && settings.enable_mic,
            proxy_override: settings.proxy_override,
            debug_mode: self.opts.debug_mode || settings.debug_mode,
            debug_dir: self.opts.debug_dir.clone().or(settings.debug_dir),
            backend_mode,
            lora_endpoint: self.opts.lora_endpoint.clone().or(settings.lora_endpoint),
            lora_api_key: self.opts.lora_api_key.clone().or(settings.lora_api_key),
            lora_max_steps: self.opts.lora_max_steps.unwrap_or(settings.lora_max_steps),
            lora_step_delay_ms: settings.lora_step_delay_ms,
            audio_file: None,
            interactive: true,
        };

        self.session = Some(SessionHandle {
            stop_flag: stop_flag.clone(),
            steer_tx,
        });
        self.ui_rx = Some(ui_rx);
        self.phase = UiPhase::Connecting(connecting_label);
        self.dirty = true;

        let shared = self.shared.clone();
        self.rt.spawn(async move {
            let _ = session::run_session(
                cfg,
                shared,
                stop_flag,
                mic_enabled,
                mic_level,
                steer_rx,
                ui_tx,
            )
            .await;
        });
        self.render();
    }

    fn on_open_panel(&self) {
        if let Some(url) = self.shared.panel_url() {
            logx::info("UI", &format!("Opening management panel: {}", url));
            web::open_in_browser(&url);
        }
    }

    fn stop_session_internal(&mut self) {
        if let Some(sess) = self.session.take() {
            sess.stop();
            let sound = self.shared.store.lock().map(|s| s.settings().sound_effects).unwrap_or(false);
            play_chime(ChimeKind::Stop, sound);
        }
        self.shared.reviews.cancel_all("session_stopped");
        overlay::overlay().set_confirm_ring(None);
        self.ui_rx = None;
        self.mic_level.store(0.0f32.to_bits(), Ordering::Relaxed);
    }

    fn on_submit(&mut self) {
        if self.key_entry {
            self.submit_key_entry();
            return;
        }
        let text = self.read_edit_text();
        if self.is_active() {
            if !text.is_empty() {
                if let Some(sess) = &self.session {
                    sess.steer(text);
                    self.clear_edit_text();
                }
            }
            restore_external_foreground();
        } else {
            if !self.ready_to_start(&text) {
                return;
            }
            if !text.is_empty() {
                self.clear_edit_text();
            }
            restore_external_foreground();
            self.start_session(text);
        }
    }

    fn on_action_button(&mut self) {
        if self.is_active() {
            self.stop_session_internal();
            self.phase = UiPhase::Finished("已停止会话".to_string());
            self.dirty = true;
            self.render();
        } else {
            if self.key_entry {
                self.submit_key_entry();
                return;
            }
            let text = self.read_edit_text();
            if !self.ready_to_start(&text) {
                return;
            }
            if !text.is_empty() {
                self.clear_edit_text();
            }
            self.start_session(text);
        }
    }

    fn on_retry(&mut self) {
        let prompt = self.last_prompt.clone();
        if self.ready_to_start(&prompt) {
            self.start_session(prompt);
        }
    }

    fn on_toggle_mic(&mut self) {
        let next = !self.mic_enabled.load(Ordering::Relaxed);
        self.mic_enabled.store(next, Ordering::Relaxed);
        if !next {
            self.mic_level.store(0.0f32.to_bits(), Ordering::Relaxed);
        }
        logx::info("UI", &format!("Microphone {}", if next { "ON" } else { "MUTED" }));
        if next && self.mic_blocked() {
            if self.is_active() {
                self.show_info(MSG_MIC_BLOCKED);
            } else if !self.key_entry {
                // 用户主动开麦，重新提示
                self.mic_prompt_skipped = false;
                self.prompt_microphone();
            }
        } else if !next && matches!(self.phase, UiPhase::NeedMic) {
            self.phase = UiPhase::Idle;
            self.run_setup_checks();
        }
        self.dirty = true;
        self.render();
    }

    fn poll_events(&mut self) {
        // Sync runtime settings changes from Web Control Panel (theme, hotkey, overlay)
        if self.anim_tick % 10 == 0 {
            let maybe_s = self.shared.store.lock().ok().map(|store| store.settings());
            if let Some(s) = maybe_s {
                if self.opts.preview_theme.is_none() {
                    self.apply_theme(&s.theme);
                }
                self.apply_hotkey(&s.launcher_hotkey);
                overlay::overlay().configure(
                    s.show_annotations,
                    s.annotations_in_capture,
                    s.show_cua_cursor,
                );
            }
        }

        if self.anim_tick % SETUP_POLL_TICKS == 0 {
            self.poll_setup();
        }

        // Handle UI actions dispatched from Web Control Panel
        for act in self.shared.drain_ui_actions() {
            match act.as_str() {
                "open_notes" => popups::open_task_notes_window(self.shared.clone()),
                "open_canvas" => {
                    canvas::canvas_manager().open_or_update(None, Some("Skydive Canvas"), 620, 440, None);
                }
                "open_feedback" => popups::open_feedback_window(self.shared.clone()),
                "clear_annotations" => overlay::overlay().clear_annotations(),
                "test_audit" => self.trigger_preview_audit(),
                "stop_session" => {
                    if self.is_active() {
                        self.on_action_button();
                    }
                }
                _ => {}
            }
        }

        let mut drained = Vec::new();
        if let Some(rx) = &mut self.ui_rx {
            while let Ok(ev) = rx.try_recv() {
                drained.push(ev);
            }
        }
        for ev in drained {
            match ev {
                UiEvent::Connecting(msg) => {
                    self.phase = UiPhase::Connecting(msg);
                    self.dirty = true;
                }
                UiEvent::Live { status, .. } => {
                    self.phase = UiPhase::Live {
                        status,
                        working_title: String::new(),
                        action: String::new(),
                        ai_message: String::new(),
                        rtt_ms: 0.0,
                        safety_checking: false,
                        safety_blocked: None,
                    };
                    self.dirty = true;
                }
                UiEvent::TaskLabel(lbl) => {
                    if let UiPhase::Live { working_title, .. } = &mut self.phase {
                        *working_title = lbl;
                        self.dirty = true;
                    }
                }
                UiEvent::SafetyChecking(active) => {
                    if let UiPhase::Live {
                        safety_checking,
                        safety_blocked,
                        ..
                    } = &mut self.phase
                    {
                        *safety_checking = active;
                        if active {
                            *safety_blocked = None;
                        }
                        self.dirty = true;
                    }
                }
                UiEvent::SafetyBlocked(reason) => {
                    if let UiPhase::Live {
                        safety_checking,
                        safety_blocked,
                        ..
                    } = &mut self.phase
                    {
                        *safety_checking = false;
                        *safety_blocked = Some(reason);
                        self.dirty = true;
                    }
                }
                UiEvent::ActionUpdate(act) => {
                    if let UiPhase::Live {
                        action,
                        ai_message,
                        safety_checking,
                        ..
                    } = &mut self.phase
                    {
                        *safety_checking = false;
                        if !act.starts_with("move(") {
                            ai_message.clear();
                        }
                        *action = act;
                        self.dirty = true;
                    }
                }
                UiEvent::AiMessage(msg) => {
                    if let UiPhase::Live { ai_message, .. } = &mut self.phase {
                        *ai_message = msg;
                        self.dirty = true;
                    }
                }
                UiEvent::TerminalNotice { message, received } => {
                    if let UiPhase::Live {
                        safety_checking,
                        safety_blocked,
                        action,
                        ..
                    } = &mut self.phase
                    {
                        *safety_checking = false;
                        *safety_blocked = Some(message);
                        *action = "安全策略已拦截".to_string();
                        self.dirty = true;
                        self.render();
                        received.store(true, Ordering::Release);
                    }
                }
                UiEvent::Stats { rtt_ms: rtt, .. } => {
                    if let UiPhase::Live { rtt_ms, .. } = &mut self.phase {
                        *rtt_ms = rtt;
                        self.dirty = true;
                    }
                }
                UiEvent::Finished(msg) => {
                    self.session = None;
                    self.ui_rx = None;
                    self.phase = UiPhase::Finished(msg);
                    self.dirty = true;
                }
                UiEvent::Error(msg) => {
                    self.session = None;
                    self.ui_rx = None;
                    self.phase = UiPhase::Error(msg);
                    self.dirty = true;
                }
            }
        }
    }

    fn sync_edit_position(&self) {
        unsafe {
            win32::SetWindowPos(
                self.edit_hwnd,
                win32::HWND_TOPMOST,
                self.win_x + self.px(EDIT_X),
                self.win_y + self.px(EDIT_Y),
                self.px(EDIT_W),
                self.px(EDIT_H),
                win32::SWP_NOACTIVATE | win32::SWP_SHOWWINDOW,
            );
        }
    }

    fn render(&mut self) {
        let w = self.win_w as usize;
        let h = self.win_h as usize;
        if self.canvas.len() != w * h {
            self.canvas.resize(w * h, 0);
        } else {
            self.canvas.fill(0);
        }

        let s = self.scale;
        let pal = self.palette;
        let mic_on = self.mic_enabled.load(Ordering::Relaxed);
        let mic_lvl = f32::from_bits(self.mic_level.load(Ordering::Relaxed)).clamp(0.0, 1.0);
        let active = self.is_active();

        // ------------------------------------------------------------------
        // 1. Bottom Dynamic Pill (`NoticePill` / `TaskPill` parity!)
        // ------------------------------------------------------------------
        let notice_opt = self.notice_display();
        let mut status_rect = RectF::default();
        let mut action_rect = RectF::default();
        let mut dismiss_rect = RectF::default();

        if let Some((ref style, ref text, act_label, can_dismiss)) = notice_opt {
            let act_w = if act_label.is_some() { 58.0 } else { 0.0 };
            let dis_w = if can_dismiss { 24.0 } else { 0.0 };
            let esc_w = if *style == NoticeStyle::LiveTask { 54.0 } else { 0.0 };
            let icon_w = if *style == NoticeStyle::SafetyBlocked { 94.0 } else { 36.0 };
            let right_pad = 12.0;
            let max_pill_w = TOP_W;
            let reserved = icon_w + esc_w + act_w + dis_w + right_pad + 14.0;
            let max_text_w = (max_pill_w - reserved).max(80.0);

            let measured_w_px = measure_text_width(self.text_font, text);
            let text_w = (measured_w_px as f32 / s).min(max_text_w).max(74.0);
            let pill_w = (reserved + text_w).min(max_pill_w);
            let pill_x = TOP_X + (TOP_W - pill_w) * 0.5;

            status_rect = RectF {
                x: pill_x,
                y: BOT_Y,
                w: pill_w,
                h: BOT_H,
            };

            let (bg_top, bg_bot, border_col, fg_col) = match style {
                NoticeStyle::SafetyBlocked => (
                    (46, 36, 40),
                    (32, 26, 30),
                    (239, 98, 108),
                    (244, 244, 246),
                ),
                NoticeStyle::SafetyChecking => (
                    (26, 34, 48),
                    (20, 26, 38),
                    (78, 178, 250),
                    (236, 242, 250),
                ),
                NoticeStyle::Error => {
                    if pal.dark {
                        ((44, 28, 34), (32, 21, 26), (190, 68, 78), (252, 224, 226))
                    } else {
                        ((255, 247, 247), (254, 238, 238), (242, 162, 168), (127, 29, 29))
                    }
                }
                _ => (pal.pill_bg_top, pal.pill_bg_bot, pal.pill_border, pal.text_primary),
            };

            draw_colored_shadow_pill(
                &mut self.canvas,
                w,
                h,
                pill_x * s,
                BOT_Y * s,
                pill_w * s,
                BOT_H * s,
                BOT_R * s,
                3.5 * s,
                9.0 * s,
                pal.shadow_rgb,
                pal.shadow_alpha * 0.85,
            );
            draw_glass_pill(
                &mut self.canvas,
                w,
                h,
                pill_x * s,
                BOT_Y * s,
                pill_w * s,
                BOT_H * s,
                BOT_R * s,
                bg_top,
                bg_bot,
                0.96,
                border_col,
                1.05 * s,
                Some(pal.pill_specular),
            );

            // Left icon / verdict badge
            let icx = (pill_x + 20.0) * s;
            let icy = (BOT_Y + BOT_H * 0.5) * s;
            match style {
                NoticeStyle::Error => draw_wifi_alert_icon(&mut self.canvas, w, h, icx, icy, 0.95 * s),
                NoticeStyle::Connecting => {
                    let angle = (self.anim_tick as f32) * 0.34;
                    draw_spinner_arc(&mut self.canvas, w, h, icx, icy, 6.2 * s, 1.9 * s, angle);
                }
                NoticeStyle::SafetyChecking => {
                    draw_shield_icon(&mut self.canvas, w, h, icx, icy, 0.9 * s, (78, 178, 250), false);
                }
                NoticeStyle::SafetyBlocked => {
                    draw_shield_icon(&mut self.canvas, w, h, icx, icy, 0.9 * s, (255, 132, 135), true);
                    // Official NoticePill red bold "blocked" / "已拦截" tag!
                    let tag_x = pill_x + 34.0;
                    let tag_y = BOT_Y + 9.0;
                    let tag_w = 54.0;
                    draw_glass_pill(
                        &mut self.canvas,
                        w,
                        h,
                        tag_x * s,
                        tag_y * s,
                        tag_w * s,
                        22.0 * s,
                        11.0 * s,
                        (244, 63, 94),
                        (225, 29, 72),
                        0.28,
                        (255, 132, 135),
                        0.75 * s,
                        None,
                    );
                    blend_gdi_text(
                        &mut self.canvas,
                        w,
                        h,
                        self.badge_font,
                        "已拦截",
                        win32::RECT {
                            left: (tag_x * s).round() as i32,
                            top: (tag_y * s).round() as i32,
                            right: ((tag_x + tag_w) * s).round() as i32,
                            bottom: ((tag_y + 22.0) * s).round() as i32,
                        },
                        win32::DT_CENTER | win32::DT_VCENTER | win32::DT_SINGLELINE | win32::DT_NOPREFIX,
                        (255, 158, 162),
                    );
                }
                NoticeStyle::LiveTask => {
                    let pulse = 0.5 + 0.5 * ((self.anim_tick as f32) * 0.22).sin();
                    draw_circle_aa(&mut self.canvas, w, h, icx, icy, (5.8 + pulse * 1.8) * s, 52, 211, 153, 0.26);
                    draw_circle_aa(&mut self.canvas, w, h, icx, icy, 4.0 * s, 52, 211, 153, 1.0);
                }
                NoticeStyle::Neutral => {
                    draw_circle_aa(&mut self.canvas, w, h, icx, icy, 4.0 * s, 148, 163, 184, 0.95);
                }
            }

            // Text with subtle shimmer wave on LiveTask (`TaskWorkingTitle.xaml` homage)
            let tx0 = pill_x + icon_w + 2.0;
            let text_alpha = if *style == NoticeStyle::LiveTask {
                0.84 + 0.16 * ((self.anim_tick as f32) * 0.14).sin()
            } else {
                1.0
            };
            blend_gdi_text_alpha(
                &mut self.canvas,
                w,
                h,
                self.text_font,
                text,
                win32::RECT {
                    left: (tx0 * s).round() as i32,
                    top: (BOT_Y * s).round() as i32,
                    right: ((tx0 + text_w + 2.0) * s).round() as i32,
                    bottom: ((BOT_Y + BOT_H) * s).round() as i32,
                },
                win32::DT_LEFT | win32::DT_VCENTER | win32::DT_SINGLELINE | win32::DT_END_ELLIPSIS | win32::DT_NOPREFIX,
                fg_col,
                text_alpha,
            );

            // Right-aligned chips inside NoticePill / TaskPill
            let mut cur_right = pill_x + pill_w - right_pad;

            if can_dismiss {
                let dsz = 20.0;
                cur_right -= dsz;
                dismiss_rect = RectF {
                    x: cur_right,
                    y: BOT_Y + (BOT_H - dsz) * 0.5,
                    w: dsz,
                    h: dsz,
                };
                let dcx = (dismiss_rect.x + dsz * 0.5) * s;
                let dcy = (dismiss_rect.y + dsz * 0.5) * s;
                if self.hover == Hit::NoticeDismiss {
                    draw_circle_aa(&mut self.canvas, w, h, dcx, dcy, 9.5 * s, 148, 163, 184, 0.25);
                }
                let xr = 3.2 * s;
                draw_segment_aa(&mut self.canvas, w, h, dcx - xr, dcy - xr, dcx + xr, dcy + xr, 1.3 * s, pal.text_secondary);
                draw_segment_aa(&mut self.canvas, w, h, dcx + xr, dcy - xr, dcx - xr, dcy + xr, 1.3 * s, pal.text_secondary);
                cur_right -= 6.0;
            }

            if let Some(albl) = act_label {
                let bh = 24.0;
                let bw = 54.0;
                cur_right -= bw;
                let by = BOT_Y + (BOT_H - bh) * 0.5;
                action_rect = RectF { x: cur_right, y: by, w: bw, h: bh };
                let is_primary = matches!(style, NoticeStyle::Error | NoticeStyle::SafetyBlocked)
                    || matches!(self.phase, UiPhase::NeedMic | UiPhase::NeedKey { .. });
                let (bg, fg) = if is_primary {
                    (
                        if self.hover == Hit::NoticeAction { pal.accent_hover } else { pal.accent },
                        pal.accent_text,
                    )
                } else {
                    (
                        if self.hover == Hit::NoticeAction { pal.surface_btn_hover } else { pal.surface_btn },
                        pal.text_primary,
                    )
                };
                draw_glass_pill(
                    &mut self.canvas,
                    w,
                    h,
                    cur_right * s,
                    by * s,
                    bw * s,
                    bh * s,
                    12.0 * s,
                    bg,
                    bg,
                    1.0,
                    pal.pill_border,
                    if is_primary { 0.0 } else { 0.7 * s },
                    None,
                );
                blend_gdi_text(
                    &mut self.canvas,
                    w,
                    h,
                    self.btn_font,
                    albl,
                    win32::RECT {
                        left: (cur_right * s).round() as i32,
                        top: (by * s).round() as i32,
                        right: ((cur_right + bw) * s).round() as i32,
                        bottom: ((by + bh) * s).round() as i32,
                    },
                    win32::DT_CENTER | win32::DT_VCENTER | win32::DT_SINGLELINE | win32::DT_NOPREFIX,
                    fg,
                );
                cur_right -= 6.0;
            }

            // Official Skydive `Esc` keycap hint in LiveTask pill
            if *style == NoticeStyle::LiveTask {
                let kw = 46.0;
                let kh = 20.0;
                cur_right -= kw;
                let ky = BOT_Y + (BOT_H - kh) * 0.5;
                draw_glass_pill(
                    &mut self.canvas,
                    w,
                    h,
                    cur_right * s,
                    ky * s,
                    kw * s,
                    kh * s,
                    6.0 * s,
                    pal.surface_btn,
                    pal.surface_btn,
                    0.9,
                    pal.pill_border,
                    0.7 * s,
                    None,
                );
                blend_gdi_text(
                    &mut self.canvas,
                    w,
                    h,
                    self.badge_font,
                    "Esc 停",
                    win32::RECT {
                        left: (cur_right * s).round() as i32,
                        top: (ky * s).round() as i32,
                        right: ((cur_right + kw) * s).round() as i32,
                        bottom: ((ky + kh) * s).round() as i32,
                    },
                    win32::DT_CENTER | win32::DT_VCENTER | win32::DT_SINGLELINE | win32::DT_NOPREFIX,
                    pal.text_muted,
                );
            }
        }
        self.status_rect = status_rect;
        self.notice_action_rect = action_rect;
        self.notice_dismiss_rect = dismiss_rect;

        // ------------------------------------------------------------------
        // 2. Top Floating Composer Capsule (Frosted Glass + Specular Rim + Glow)
        // ------------------------------------------------------------------
        draw_colored_shadow_pill(
            &mut self.canvas,
            w,
            h,
            TOP_X * s,
            TOP_Y * s,
            TOP_W * s,
            TOP_H * s,
            TOP_R * s,
            5.0 * s,
            13.0 * s,
            pal.shadow_rgb,
            pal.shadow_alpha,
        );

        let rim_border = if active || self.edit_focused {
            pal.accent
        } else {
            pal.pill_border
        };
        draw_glass_pill(
            &mut self.canvas,
            w,
            h,
            TOP_X * s,
            TOP_Y * s,
            TOP_W * s,
            TOP_H * s,
            TOP_R * s,
            pal.pill_bg_top,
            pal.pill_bg_bot,
            pal.pill_alpha,
            rim_border,
            if active || self.edit_focused { 1.35 * s } else { 1.1 * s },
            Some(pal.pill_specular),
        );

        // Bottom SubmissionGlow shimmer bar when Connecting or Live (`Skydive.xaml` `SubmissionGlow`)
        if active {
            let phase = self.anim_tick as f32 * 0.16;
            draw_submission_glow(
                &mut self.canvas,
                w,
                h,
                (TOP_X + TOP_W * 0.5) * s,
                (TOP_Y + TOP_H - 1.5) * s,
                110.0 * s,
                2.4 * s,
                (125, 211, 252),
                phase,
                0.78,
            );
        }

        // 2.1 左侧 logo，会话进行中光晕随音量变亮
        let logo_energy = if active {
            (0.75 + mic_lvl * 0.25).min(1.0)
        } else if self.hover == Hit::Blossom {
            0.55
        } else {
            0.22
        };
        if let Some(logo) = &self.logo {
            draw_logo(&mut self.canvas, w, h, BLOSSOM_CX * s, BLOSSOM_CY * s, logo, logo_energy);
        }

        // 2.2 Inline Reasoning Effort Chip (`Low` / `Med` / `High` / `XHi`)
        let r_bg = if self.hover == Hit::Reasoning {
            pal.surface_btn_hover
        } else {
            pal.surface_btn
        };
        let r_fg = if self.hover == Hit::Reasoning {
            pal.accent
        } else {
            pal.text_secondary
        };
        draw_glass_pill(
            &mut self.canvas,
            w,
            h,
            REASON_X * s,
            REASON_Y * s,
            REASON_W * s,
            REASON_H * s,
            13.0 * s,
            r_bg,
            r_bg,
            0.96,
            pal.pill_border,
            0.8 * s,
            None,
        );
        let reason_lbl = self.reasoning_short_label();
        blend_gdi_text(
            &mut self.canvas,
            w,
            h,
            self.badge_font,
            reason_lbl,
            win32::RECT {
                left: (REASON_X * s).round() as i32,
                top: (REASON_Y * s).round() as i32,
                right: ((REASON_X + REASON_W) * s).round() as i32,
                bottom: ((REASON_Y + REASON_H) * s).round() as i32,
            },
            win32::DT_CENTER | win32::DT_VCENTER | win32::DT_SINGLELINE | win32::DT_NOPREFIX,
            r_fg,
        );

        // 2.3 Menu / Settings Sliders button
        let m_bg = if self.hover == Hit::Menu {
            pal.surface_btn_hover
        } else {
            pal.surface_btn
        };
        let m_fg = if self.hover == Hit::Menu {
            pal.accent
        } else {
            pal.text_secondary
        };
        draw_circle_aa(&mut self.canvas, w, h, MENU_CX * s, MENU_CY * s, MENU_R * s, m_bg.0, m_bg.1, m_bg.2, 0.96);
        draw_sliders_icon(&mut self.canvas, w, h, MENU_CX * s, MENU_CY * s, 0.95 * s, m_fg);

        // 2.4 Mic button with 4-bar animated waveform when speaking
        let mcx = MIC_CX * s;
        let mcy = MIC_CY * s;
        if mic_on && active && mic_lvl > 0.03 {
            draw_circle_aa(
                &mut self.canvas,
                w,
                h,
                mcx,
                mcy,
                (MIC_R + 2.0 + mic_lvl * 5.0) * s,
                pal.accent.0,
                pal.accent.1,
                pal.accent.2,
                0.20 + mic_lvl * 0.22,
            );
        }
        let mic_bg = if mic_on {
            if self.hover == Hit::Mic { pal.surface_btn_hover } else { pal.accent_soft_bg }
        } else if self.hover == Hit::Mic {
            pal.surface_btn_hover
        } else {
            pal.surface_btn
        };
        let mic_fg = if mic_on { pal.accent } else { pal.text_muted };
        draw_circle_aa(&mut self.canvas, w, h, mcx, mcy, MIC_R * s, mic_bg.0, mic_bg.1, mic_bg.2, 0.98);
        if mic_on && active && mic_lvl > 0.04 {
            draw_waveform_bars(&mut self.canvas, w, h, mcx, mcy, s, mic_lvl, self.anim_tick, mic_fg);
        } else {
            draw_mic_icon(&mut self.canvas, w, h, mcx, mcy, 0.95 * s, mic_fg, !mic_on);
        }

        // 2.5 Primary Start / Stop Action Button
        let acx = ACT_CX * s;
        let acy = ACT_CY * s;
        if active {
            let stop_bg = if self.hover == Hit::Action {
                pal.stop_bg_hover
            } else {
                pal.stop_bg
            };
            draw_circle_aa(&mut self.canvas, w, h, acx, acy, ACT_R * s, stop_bg.0, stop_bg.1, stop_bg.2, 1.0);
            draw_rounded_rect_aa(
                &mut self.canvas,
                w,
                h,
                acx,
                acy,
                5.8 * s,
                5.8 * s,
                2.0 * s,
                pal.stop_glyph.0,
                pal.stop_glyph.1,
                pal.stop_glyph.2,
                1.0,
            );
        } else {
            let play_bg = if self.hover == Hit::Action {
                pal.accent_hover
            } else {
                pal.accent
            };
            draw_circle_aa(&mut self.canvas, w, h, acx, acy, ACT_R * s, play_bg.0, play_bg.1, play_bg.2, 1.0);
            draw_play_triangle(&mut self.canvas, w, h, acx + 1.0 * s, acy, 6.4 * s, pal.accent_text);
        }

        // 2.6 Refined corner × Close button (sleek dark/light floating chip)
        let ccx = CLOSE_CX * s;
        let ccy = CLOSE_CY * s;
        let close_bg = if self.hover == Hit::Close {
            (225, 29, 72)
        } else {
            pal.pill_bg_top
        };
        let close_fg = if self.hover == Hit::Close {
            (255, 255, 255)
        } else {
            pal.text_secondary
        };
        draw_colored_shadow_pill(
            &mut self.canvas,
            w,
            h,
            (CLOSE_CX - CLOSE_R) * s,
            (CLOSE_CY - CLOSE_R) * s,
            CLOSE_R * 2.0 * s,
            CLOSE_R * 2.0 * s,
            CLOSE_R * s,
            1.5 * s,
            4.5 * s,
            pal.shadow_rgb,
            pal.shadow_alpha * 0.7,
        );
        draw_glass_pill(
            &mut self.canvas,
            w,
            h,
            (CLOSE_CX - CLOSE_R) * s,
            (CLOSE_CY - CLOSE_R) * s,
            CLOSE_R * 2.0 * s,
            CLOSE_R * 2.0 * s,
            CLOSE_R * s,
            close_bg,
            close_bg,
            0.98,
            if self.hover == Hit::Close { (244, 63, 94) } else { pal.pill_border },
            1.0 * s,
            None,
        );
        let xr = 3.5 * s;
        draw_segment_aa(&mut self.canvas, w, h, ccx - xr, ccy - xr, ccx + xr, ccy + xr, 1.4 * s, close_fg);
        draw_segment_aa(&mut self.canvas, w, h, ccx + xr, ccy - xr, ccx - xr, ccy + xr, 1.4 * s, close_fg);

        present_layered_argb(
            self.hwnd,
            self.win_x,
            self.win_y,
            self.win_w,
            self.win_h,
            &self.canvas,
        );
        self.dirty = false;
    }

    fn save_ui_screenshot(&self, path: &str) {
        let w = self.win_w as usize;
        let h = self.win_h as usize;
        let mut comp = self.canvas.clone();
        let edit_r = win32::RECT {
            left: self.px(EDIT_X),
            top: self.px(EDIT_Y),
            right: self.px(EDIT_X + EDIT_W),
            bottom: self.px(EDIT_Y + EDIT_H),
        };
        let prompt = self.read_edit_text();
        let (label, col) = if self.key_entry {
            // 填写中的 Key 不能出现在截图里
            (KEY_CUE, self.palette.text_muted)
        } else if prompt.is_empty() {
            (EDIT_CUE, self.palette.text_muted)
        } else {
            (prompt.as_str(), self.palette.text_primary)
        };
        blend_gdi_text(
            &mut comp,
            w,
            h,
            self.edit_font,
            label,
            edit_r,
            win32::DT_LEFT | win32::DT_VCENTER | win32::DT_SINGLELINE | win32::DT_END_ELLIPSIS | win32::DT_NOPREFIX,
            col,
        );
        let bg = if self.palette.dark { (11, 15, 25) } else { (236, 241, 248) };
        match capture::save_bgra_composited_png(path, &comp, w, h, bg) {
            Ok(_) => logx::info("UI", &format!("Saved UI screenshot -> {}", path)),
            Err(e) => logx::warn("UI", &format!("Failed saving UI screenshot: {}", e)),
        }
    }

    fn install_tray_icon(&mut self) {
        if self.opts.smoke_ui_ms.is_some() || self.tray_added {
            return;
        }
        unsafe {
            let mut nid = win32::NOTIFYICONDATAW::default();
            nid.hWnd = self.hwnd;
            nid.uID = 1;
            nid.uFlags = win32::NIF_MESSAGE | win32::NIF_ICON | win32::NIF_TIP;
            nid.uCallbackMessage = WM_TRAY_ICON;
            let app_icon = win32::load_app_icon(win32::GetSystemMetrics(win32::SM_CXSMICON));
            nid.hIcon = if app_icon.is_null() {
                logx::warn("UI", "App icon resource missing; using the system default for the tray");
                win32::LoadIconW(ptr::null_mut(), win32::IDI_APPLICATION)
            } else {
                app_icon
            };
            let tip = win32::wide("OpenMohangDive · Skydive AI 桌面助手（右键菜单）");
            let n = tip.len().min(nid.szTip.len() - 1);
            nid.szTip[..n].copy_from_slice(&tip[..n]);
            if win32::Shell_NotifyIconW(win32::NIM_ADD, &nid) != 0 {
                self.tray_added = true;
            }
            // 托盘会保留自己的副本
            if !app_icon.is_null() {
                win32::DestroyIcon(app_icon);
            }
        }
    }

    fn remove_tray_icon(&mut self) {
        if !self.tray_added {
            return;
        }
        unsafe {
            let mut nid = win32::NOTIFYICONDATAW::default();
            nid.hWnd = self.hwnd;
            nid.uID = 1;
            let _ = win32::Shell_NotifyIconW(win32::NIM_DELETE, &nid);
        }
        self.tray_added = false;
    }
}

pub fn run_floating_ui(opts: UiOptions, shared: Arc<SharedAppState>) -> i32 {
    win32::enable_dpi_awareness();
    unsafe {
        let hinst = win32::GetModuleHandleW(ptr::null());
        let hdc = win32::GetDC(ptr::null_mut());
        let dpi = win32::GetDeviceCaps(hdc, win32::LOGPIXELSX).max(96);
        win32::ReleaseDC(ptr::null_mut(), hdc);
        let scale = (dpi as f32 / 96.0).clamp(1.0, 2.0);

        let win_w = (LOGICAL_W * scale).round() as i32;
        let win_h = (LOGICAL_H * scale).round() as i32;
        let scr_w = win32::GetSystemMetrics(win32::SM_CXSCREEN).max(800);
        let win_x = ((scr_w - win_w) / 2).max(20);
        let win_y = (32.0 * scale).round() as i32;

        let init_settings = shared.store.lock().unwrap().settings();
        let theme_setting = opts
            .preview_theme
            .clone()
            .unwrap_or_else(|| init_settings.theme.clone());
        let palette = ThemePalette::resolve(&theme_setting);

        let class_name = win32::wide("OpenMohangDiveFloatingPill");
        let wc = win32::WNDCLASSEXW {
            cbSize: std::mem::size_of::<win32::WNDCLASSEXW>() as u32,
            style: win32::CS_DBLCLKS,
            lpfnWndProc: Some(main_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: ptr::null_mut(),
            hCursor: win32::LoadCursorW(ptr::null_mut(), win32::IDC_ARROW),
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: ptr::null_mut(),
        };
        win32::RegisterClassExW(&wc);

        let title = win32::wide("OpenMohangDive");
        let hwnd = win32::CreateWindowExW(
            win32::WS_EX_TOPMOST
                | win32::WS_EX_LAYERED
                | win32::WS_EX_TOOLWINDOW
                | win32::WS_EX_NOACTIVATE,
            class_name.as_ptr(),
            title.as_ptr(),
            win32::WS_POPUP | win32::WS_VISIBLE,
            win_x,
            win_y,
            win_w,
            win_h,
            ptr::null_mut(),
            ptr::null_mut(),
            hinst,
            ptr::null_mut(),
        );
        if hwnd.is_null() {
            logx::error("UI", "Failed creating floating pill window");
            return 1;
        }
        win32::SetWindowDisplayAffinity(hwnd, win32::WDA_EXCLUDEFROMCAPTURE);

        let edit_class = win32::wide("EDIT");
        let edit_hwnd = win32::CreateWindowExW(
            win32::WS_EX_TOPMOST | win32::WS_EX_TOOLWINDOW | win32::WS_EX_LAYERED,
            edit_class.as_ptr(),
            ptr::null(),
            win32::WS_POPUP | win32::WS_VISIBLE | win32::ES_LEFT | win32::ES_AUTOHSCROLL,
            win_x + (EDIT_X * scale).round() as i32,
            win_y + (EDIT_Y * scale).round() as i32,
            (EDIT_W * scale).round() as i32,
            (EDIT_H * scale).round() as i32,
            hwnd,
            ptr::null_mut(),
            hinst,
            ptr::null_mut(),
        );
        win32::SetLayeredWindowAttributes(edit_hwnd, 0, 255, win32::LWA_ALPHA);
        win32::SetWindowDisplayAffinity(edit_hwnd, win32::WDA_EXCLUDEFROMCAPTURE);
        PILL_HWND_RAW.store(hwnd as isize, Ordering::Release);
        EDIT_HWND_RAW.store(edit_hwnd as isize, Ordering::Release);

        let edit_ctrl_font = create_cjk_control_font(15.0 * scale, win32::FW_NORMAL);
        let edit_font = create_ui_font("Inter", 15.0 * scale, win32::FW_NORMAL);
        let text_font = create_ui_font("Inter", 13.0 * scale, win32::FW_MEDIUM);
        let badge_font = create_ui_font("Inter", 11.2 * scale, win32::FW_SEMIBOLD);
        let btn_font = create_ui_font("Inter", 12.0 * scale, win32::FW_SEMIBOLD);

        win32::SendMessageW(edit_hwnd, win32::WM_SETFONT, edit_ctrl_font as usize, 1);
        let cue = win32::wide(EDIT_CUE);
        win32::SendMessageW(edit_hwnd, win32::EM_SETCUEBANNER, 1, cue.as_ptr() as isize);
        if !opts.initial_prompt.is_empty() {
            let init_w = win32::wide(&opts.initial_prompt);
            win32::SetWindowTextW(edit_hwnd, init_w.as_ptr());
        }

        let orig_proc_raw = win32::SetWindowLongPtrW(
            edit_hwnd,
            win32::GWLP_WNDPROC,
            edit_subclass_proc as *const () as isize,
        );
        let orig_edit_proc: win32::WNDPROC = if orig_proc_raw != 0 {
            Some(std::mem::transmute::<
                isize,
                unsafe extern "system" fn(
                    win32::HWND,
                    win32::UINT,
                    win32::WPARAM,
                    win32::LPARAM,
                ) -> win32::LRESULT,
            >(orig_proc_raw))
        } else {
            None
        };

        let rt = match tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
        {
            Ok(r) => r,
            Err(e) => {
                logx::error("UI", &format!("Failed starting Tokio runtime: {}", e));
                return 1;
            }
        };

        let panel_port = opts.panel_port.unwrap_or(init_settings.panel_port);
        let init_mic = !opts.force_no_mic && init_settings.enable_mic;

        // Wire live native High-Risk Audit Modal hooks into ReviewBroker!
        if opts.smoke_ui_ms.is_none() {
            let shared_hook = shared.clone();
            shared.reviews.install_ui_hooks(
                Arc::new(move |rev| {
                    let (theme, sound) = shared_hook
                        .store
                        .lock()
                        .map(|s| {
                            let st = s.settings();
                            (st.theme, st.sound_effects)
                        })
                        .unwrap_or_else(|_| ("dark".to_string(), true));
                    review_modal::spawn_review_modal(
                        rev,
                        shared_hook.reviews.clone(),
                        theme,
                        sound,
                    );
                }),
                Arc::new(|rev_id| {
                    review_modal::dismiss_review_modal(rev_id);
                }),
            );

            match rt.block_on(web::start_panel_server(shared.clone(), panel_port)) {
                Ok(url) => {
                    if opts.open_panel_on_start {
                        web::open_in_browser(&url);
                    }
                }
                Err(e) => {
                    logx::warn("WEB", &format!("Failed starting panel server: {}", e));
                }
            }
        }

        let phase = if let Some(ref err_msg) = opts.preview_error {
            UiPhase::Error(err_msg.clone())
        } else {
            match opts.preview_state.as_deref() {
                Some("live") => UiPhase::Live {
                    status: "Live · Skydive".to_string(),
                    working_title: "正在分析屏幕并准备执行任务".to_string(),
                    action: "click(640,360)".to_string(),
                    ai_message: String::new(),
                    rtt_ms: 42.0,
                    safety_checking: false,
                    safety_blocked: None,
                },
                Some("safety") => UiPhase::Live {
                    status: "Live · Skydive".to_string(),
                    working_title: String::new(),
                    action: String::new(),
                    ai_message: String::new(),
                    rtt_ms: 48.0,
                    safety_checking: false,
                    safety_blocked: Some("高危删除操作需要人工审核，当前未执行".to_string()),
                },
                Some("checking") => UiPhase::Live {
                    status: "Live".to_string(),
                    working_title: String::new(),
                    action: String::new(),
                    ai_message: String::new(),
                    rtt_ms: 48.0,
                    safety_checking: true,
                    safety_blocked: None,
                },
                Some("mic") => UiPhase::NeedMic,
                Some("key") => UiPhase::NeedKey {
                    message: MSG_KEY_REQUIRED.to_string(),
                    required: false,
                },
                _ => UiPhase::Idle,
            }
        };

        let previewing = opts.smoke_ui_ms.is_some()
            || opts.ui_screenshot.is_some()
            || opts.preview_error.is_some()
            || opts.preview_state.is_some();
        let key_entry = opts.preview_state.as_deref() == Some("key");

        let logo = LogoBitmap::load((BLOSSOM_R * 2.0 * scale).round() as usize);
        if logo.is_none() {
            logx::warn("UI", "Failed loading the logo from app resources");
        }

        let mut state = Box::new(AppState {
            hwnd,
            edit_hwnd,
            orig_edit_proc,
            edit_bg_brush: win32::CreateSolidBrush(palette.edit_bg_bgr),
            edit_ctrl_font,
            edit_font,
            text_font,
            badge_font,
            btn_font,
            logo,
            palette,
            theme_setting,
            hotkey_setting: String::new(),
            tray_added: false,
            scale,
            win_w,
            win_h,
            win_x,
            win_y,
            mic_enabled: Arc::new(AtomicBool::new(init_mic)),
            mic_level: Arc::new(AtomicU32::new(0.0f32.to_bits())),
            last_prompt: opts.initial_prompt.clone(),
            opts,
            shared,
            phase,
            session: None,
            ui_rx: None,
            rt,
            hover: Hit::None,
            dragging: false,
            drag_start_cursor: win32::POINT::default(),
            drag_start_win: win32::POINT::default(),
            tracking_leave: false,
            anim_tick: 0,
            edit_focused: false,
            key_entry,
            key_draft: String::new(),
            mic_prompt_skipped: false,
            status_rect: RectF::default(),
            notice_action_rect: RectF::default(),
            notice_dismiss_rect: RectF::default(),
            dirty: true,
            canvas: Vec::new(),
        });

        state.install_tray_icon();
        state.apply_hotkey(&init_settings.launcher_hotkey);
        state.render();
        state.sync_edit_position();
        if let Some(ref shot_path) = state.opts.ui_screenshot.clone() {
            state.save_ui_screenshot(shot_path);
        }

        let state_ptr = Box::into_raw(state);
        win32::SetWindowLongPtrW(hwnd, win32::GWLP_USERDATA, state_ptr as isize);
        win32::SetWindowLongPtrW(edit_hwnd, win32::GWLP_USERDATA, state_ptr as isize);

        win32::SetTimer(hwnd, TIMER_ID, 45, ptr::null());
        if let Some(ms) = (*state_ptr).opts.smoke_ui_ms {
            win32::SetTimer(hwnd, SMOKE_TIMER_ID, ms.max(100) as u32, ptr::null());
        }

        win32::ShowWindow(hwnd, win32::SW_SHOWNOACTIVATE);
        win32::ShowWindow(edit_hwnd, win32::SW_SHOWNOACTIVATE);
        logx::info(
            "UI",
            &format!(
                "Floating capsule ready ({}x{} px @ {:.0}% DPI, pos={},{}). Click sliders to enter the platform API key; right-click for tools.",
                win_w,
                win_h,
                scale * 100.0,
                win_x,
                win_y
            ),
        );

        if !previewing {
            (*state_ptr).run_setup_checks();
        }

        let mut msg = win32::MSG::default();
        while win32::GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            win32::TranslateMessage(&msg);
            win32::DispatchMessageW(&msg);
        }

        let ptr_after = win32::GetWindowLongPtrW(hwnd, win32::GWLP_USERDATA) as *mut AppState;
        if !ptr_after.is_null() {
            let mut st = Box::from_raw(ptr_after);
            st.remove_tray_icon();
            let _ = win32::UnregisterHotKey(hwnd, HOTKEY_ID);
            st.stop_session_internal();
            win32::DeleteObject(st.edit_bg_brush);
            delete_ui_font(st.edit_ctrl_font);
            delete_ui_font(st.edit_font);
            delete_ui_font(st.text_font);
            delete_ui_font(st.badge_font);
            delete_ui_font(st.btn_font);
            win32::SetWindowLongPtrW(hwnd, win32::GWLP_USERDATA, 0);
        }
        0
    }
}

unsafe extern "system" fn edit_subclass_proc(
    hwnd: win32::HWND,
    msg: win32::UINT,
    wparam: win32::WPARAM,
    lparam: win32::LPARAM,
) -> win32::LRESULT {
    let ptr = win32::GetWindowLongPtrW(hwnd, win32::GWLP_USERDATA) as *mut AppState;
    if ptr.is_null() {
        return win32::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *ptr;
    match msg {
        win32::WM_SETFOCUS => {
            st.edit_focused = true;
            st.dirty = true;
        }
        0x0008 => {
            // WM_KILLFOCUS
            st.edit_focused = false;
            st.dirty = true;
        }
        win32::WM_KEYDOWN => {
            if wparam == win32::VK_RETURN {
                st.on_submit();
                return 0;
            }
            if wparam == win32::VK_ESCAPE {
                if st.key_entry {
                    st.cancel_key_entry();
                } else if !st.read_edit_text().is_empty() {
                    st.clear_edit_text();
                } else if st.is_active() {
                    st.on_action_button();
                }
                return 0;
            }
        }
        win32::WM_CHAR if wparam == win32::VK_RETURN => {
            return 0;
        }
        win32::WM_RBUTTONUP if !st.key_entry => {
            let mut pt = win32::POINT::default();
            win32::GetCursorPos(&mut pt);
            st.show_context_menu(pt.x, pt.y);
            return 0;
        }
        _ => {}
    }
    win32::CallWindowProcW(st.orig_edit_proc, hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn main_wnd_proc(
    hwnd: win32::HWND,
    msg: win32::UINT,
    wparam: win32::WPARAM,
    lparam: win32::LPARAM,
) -> win32::LRESULT {
    let ptr = win32::GetWindowLongPtrW(hwnd, win32::GWLP_USERDATA) as *mut AppState;
    if ptr.is_null() {
        return win32::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *ptr;

    match msg {
        win32::WM_HOTKEY if wparam as i32 == HOTKEY_ID => {
            win32::ShowWindow(hwnd, win32::SW_SHOW);
            win32::ShowWindow(st.edit_hwnd, win32::SW_SHOW);
            let _ = win32::SetForegroundWindow(st.edit_hwnd);
            win32::SetFocus(st.edit_hwnd);
            return 0;
        }
        WM_TRAY_ICON => {
            let ev = (lparam & 0xFFFF) as u32;
            if ev == win32::WM_LBUTTONUP {
                win32::ShowWindow(hwnd, win32::SW_SHOW);
                win32::ShowWindow(st.edit_hwnd, win32::SW_SHOW);
                let _ = win32::SetForegroundWindow(st.edit_hwnd);
                win32::SetFocus(st.edit_hwnd);
            } else if ev == win32::WM_RBUTTONUP {
                let mut pt = win32::POINT::default();
                win32::GetCursorPos(&mut pt);
                st.show_context_menu(pt.x, pt.y);
            }
            return 0;
        }
        win32::WM_MOUSEACTIVATE => {
            return win32::MA_NOACTIVATE;
        }
        win32::WM_NCHITTEST => {
            let mut pt = win32::POINT {
                x: (lparam & 0xFFFF) as i16 as i32,
                y: ((lparam >> 16) & 0xFFFF) as i16 as i32,
            };
            win32::ScreenToClient(hwnd, &mut pt);
            let lx = pt.x as f32 / st.scale;
            let ly = pt.y as f32 / st.scale;
            if st.hit_test(lx, ly) == Hit::None {
                return win32::HTTRANSPARENT;
            }
            return win32::HTCLIENT;
        }
        win32::WM_CTLCOLOREDIT => {
            let hdc = wparam as win32::HDC;
            win32::SetTextColor(hdc, st.palette.edit_fg_bgr);
            win32::SetBkColor(hdc, st.palette.edit_bg_bgr);
            return st.edit_bg_brush as isize;
        }
        win32::WM_TIMER => {
            if wparam == SMOKE_TIMER_ID {
                win32::KillTimer(hwnd, SMOKE_TIMER_ID);
                win32::PostMessageW(hwnd, win32::WM_CLOSE, 0, 0);
                return 0;
            }
            let fg = win32::GetForegroundWindow();
            if !fg.is_null() && !is_own_hwnd(fg) {
                LAST_EXTERNAL_FG_HWND.store(fg as isize, Ordering::Release);
            }
            st.poll_events();
            st.anim_tick = st.anim_tick.wrapping_add(1);
            let need_anim = matches!(st.phase, UiPhase::Connecting(_) | UiPhase::Live { .. })
                || (st.anim_tick % 3 == 0);
            if st.dirty || need_anim {
                st.render();
            }
            return 0;
        }
        win32::WM_MOUSEMOVE => {
            if !st.tracking_leave {
                let mut tme = win32::TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<win32::TRACKMOUSEEVENT>() as u32,
                    dwFlags: win32::TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                win32::TrackMouseEvent(&mut tme);
                st.tracking_leave = true;
            }
            if st.dragging {
                let mut pt = win32::POINT::default();
                win32::GetCursorPos(&mut pt);
                st.win_x = st.drag_start_win.x + (pt.x - st.drag_start_cursor.x);
                st.win_y = st.drag_start_win.y + (pt.y - st.drag_start_cursor.y);
                win32::SetWindowPos(
                    hwnd,
                    win32::HWND_TOPMOST,
                    st.win_x,
                    st.win_y,
                    0,
                    0,
                    win32::SWP_NOSIZE | win32::SWP_NOACTIVATE,
                );
                st.sync_edit_position();
                return 0;
            }
            let lx = (lparam & 0xFFFF) as i16 as f32 / st.scale;
            let ly = ((lparam >> 16) & 0xFFFF) as i16 as f32 / st.scale;
            let hit = st.hit_test(lx, ly);
            if hit != st.hover {
                st.hover = hit;
                st.render();
            }
            let cursor = match hit {
                Hit::Blossom
                | Hit::Reasoning
                | Hit::Menu
                | Hit::Mic
                | Hit::Action
                | Hit::Close
                | Hit::NoticeAction
                | Hit::NoticeDismiss => win32::IDC_HAND,
                _ => win32::IDC_ARROW,
            };
            win32::SetCursor(win32::LoadCursorW(ptr::null_mut(), cursor));
            return 0;
        }
        win32::WM_MOUSELEAVE => {
            st.tracking_leave = false;
            if st.hover != Hit::None {
                st.hover = Hit::None;
                st.render();
            }
            return 0;
        }
        win32::WM_LBUTTONDOWN => {
            let lx = (lparam & 0xFFFF) as i16 as f32 / st.scale;
            let ly = ((lparam >> 16) & 0xFFFF) as i16 as f32 / st.scale;
            match st.hit_test(lx, ly) {
                Hit::Close => {
                    win32::PostMessageW(hwnd, win32::WM_CLOSE, 0, 0);
                }
                Hit::Action => st.on_action_button(),
                Hit::Blossom => st.on_open_panel(),
                Hit::Reasoning => st.cycle_reasoning(),
                Hit::Menu => st.toggle_key_entry(),
                Hit::Mic => st.on_toggle_mic(),
                Hit::NoticeDismiss if matches!(st.phase, UiPhase::NeedMic) => st.skip_microphone(),
                Hit::NoticeDismiss => {
                    match &mut st.phase {
                        UiPhase::Live { safety_blocked, .. } => {
                            *safety_blocked = None;
                        }
                        UiPhase::Finished(_) | UiPhase::Info(_) => {
                            st.phase = UiPhase::Idle;
                        }
                        _ => {}
                    }
                    st.dirty = true;
                    st.render();
                }
                Hit::NoticeAction => match &st.phase {
                    UiPhase::Error(_) => st.on_retry(),
                    UiPhase::NeedMic => st.open_microphone_settings(),
                    UiPhase::NeedKey { .. } => st.open_key_page(),
                    UiPhase::Live { safety_blocked: Some(_), .. } => {
                        st.on_open_panel();
                    }
                    UiPhase::Live { .. } => {
                        popups::open_task_notes_window(st.shared.clone());
                    }
                    UiPhase::Finished(_) => {
                        popups::open_feedback_window(st.shared.clone());
                    }
                    _ => {}
                },
                Hit::Drag | Hit::StatusBar => {
                    st.dragging = true;
                    win32::GetCursorPos(&mut st.drag_start_cursor);
                    st.drag_start_win = win32::POINT {
                        x: st.win_x,
                        y: st.win_y,
                    };
                    win32::SetCapture(hwnd);
                }
                Hit::None => {}
            }
            return 0;
        }
        win32::WM_LBUTTONUP => {
            if st.dragging {
                st.dragging = false;
                win32::ReleaseCapture();
            }
            return 0;
        }
        win32::WM_RBUTTONUP => {
            let mut pt = win32::POINT::default();
            win32::GetCursorPos(&mut pt);
            st.show_context_menu(pt.x, pt.y);
            return 0;
        }
        win32::WM_LBUTTONDBLCLK => {
            let lx = (lparam & 0xFFFF) as i16 as f32 / st.scale;
            let ly = ((lparam >> 16) & 0xFFFF) as i16 as f32 / st.scale;
            if st.hit_test(lx, ly) == Hit::StatusBar {
                let _ = Command::new("notepad.exe").arg(logx::log_path()).spawn();
            }
            return 0;
        }
        win32::WM_CLOSE => {
            win32::KillTimer(hwnd, TIMER_ID);
            st.remove_tray_icon();
            let _ = win32::UnregisterHotKey(hwnd, HOTKEY_ID);
            st.stop_session_internal();
            if !st.edit_hwnd.is_null() {
                win32::DestroyWindow(st.edit_hwnd);
                st.edit_hwnd = ptr::null_mut();
            }
            win32::DestroyWindow(hwnd);
            return 0;
        }
        win32::WM_DESTROY => {
            PILL_HWND_RAW.store(0, Ordering::Release);
            EDIT_HWND_RAW.store(0, Ordering::Release);
            win32::PostQuitMessage(0);
            return 0;
        }
        _ => {}
    }

    win32::DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn shorten_error(msg: &str) -> String {
    let first_line = msg.lines().next().unwrap_or(msg).trim();
    if first_line.chars().count() > 44 {
        let mut s: String = first_line.chars().take(42).collect();
        s.push('…');
        s
    } else {
        first_line.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_asks_for_key_before_microphone() {
        assert_eq!(next_setup_step(true, true), SetupStep::Key);
        assert_eq!(next_setup_step(true, false), SetupStep::Key);
        assert_eq!(next_setup_step(false, true), SetupStep::Microphone);
        assert_eq!(next_setup_step(false, false), SetupStep::Ready);
    }

    #[test]
    fn key_entry_stays_open_until_key_is_available() {
        assert!(!can_leave_key_entry(false, true));
        assert!(can_leave_key_entry(false, false));
        assert!(can_leave_key_entry(true, true));
    }

    /// 清单里缺少 Common Controls v6 时，系统会拒绝设置灰字提示。
    #[test]
    fn edit_control_accepts_cue_text() {
        unsafe {
            let class = win32::wide("EDIT");
            let cue = win32::wide(KEY_CUE);
            let hwnd = win32::CreateWindowExW(
                0,
                class.as_ptr(),
                ptr::null(),
                win32::WS_POPUP,
                0,
                0,
                252,
                25,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            );
            assert!(!hwnd.is_null());
            let ok = win32::SendMessageW(hwnd, win32::EM_SETCUEBANNER, 1, cue.as_ptr() as isize);
            win32::DestroyWindow(hwnd);
            assert_ne!(ok, 0);
        }
    }
}
