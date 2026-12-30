//! Custom-drawn native High-Risk Operation Audit & ClickPause Review Modal.
//!
//! Replaces crude Win95 `MessageBoxW` dialogs and brings full `ClickPausePillWindows` /
//! Guardian Safety Approval parity:
//! - Frosted glass layered card (auto-adapting to Dark Obsidian & Light Porcelain themes)
//! - Top risk accent bar + Vector Shield emblem + Risk Level badge + Source tag
//! - Action title, wrapped explanation, monospace command preview box, target coords badge
//! - Live animated countdown progress bar (clearly distinguishing timed vs explicit-approval mode)
//! - Interactive buttons + `Tab` / `Enter` / `Esc` shortcuts
//! - Automatically pairs with `overlay().set_confirm_ring(...)` when target `(X, Y)` is present
//! - Synchronizes live with `ReviewBroker` (so resolving via Web Panel closes the native modal immediately!)

use crate::core::safety::{AuditDecision, AuditSource, PendingReview, ReviewBroker, RiskLevel};
use crate::media::capture;
use crate::platform::win32;
use crate::ui::overlay::{overlay, ConfirmTargetRing};
use crate::ui::render::{
    blend_gdi_text, create_ui_font, delete_ui_font, dist, draw_circle_aa, draw_colored_shadow_pill,
    draw_glass_pill, draw_rounded_rect_aa, draw_segment_aa, draw_shield_icon,
    measure_wrapped_text_height, play_chime, present_layered_argb, ChimeKind, ThemePalette,
};
use std::collections::HashMap;
use std::ptr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const MODAL_LOGICAL_W: f32 = 504.0;
const MODAL_TIMER_ID: usize = 91;

fn compute_modal_layout(font_body: win32::HFONT, detail: &str, scale: f32) -> (f32, f32) {
    let card_w = MODAL_LOGICAL_W - 28.0;
    let text_w = card_w - 40.0;
    let body_h_px = measure_wrapped_text_height(font_body, detail, (text_w * scale).round() as i32);
    let body_h = (body_h_px as f32 / scale).clamp(24.0, 116.0);
    let logical_h = (272.0 + body_h).ceil();
    (body_h, logical_h)
}

static OPEN_MODALS: OnceLock<Mutex<HashMap<String, isize>>> = OnceLock::new();

fn modal_map() -> &'static Mutex<HashMap<String, isize>> {
    OPEN_MODALS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn is_review_modal_hwnd(hwnd: win32::HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    let raw = hwnd as isize;
    modal_map()
        .lock()
        .ok()
        .map(|m| m.values().any(|&h| h == raw))
        .unwrap_or(false)
}

/// Closes a native review modal window by review ID (safe to call from any thread).
pub fn dismiss_review_modal(review_id: &str) {
    if let Ok(mut m) = modal_map().lock() {
        if let Some(raw) = m.remove(review_id) {
            if raw != 0 {
                unsafe {
                    win32::PostMessageW(raw as win32::HWND, win32::WM_CLOSE, 0, 0);
                }
            }
        }
    }
    overlay().set_confirm_ring(None);
}

/// Spawns a non-blocking native High-Risk Review Modal on its own Win32 UI thread.
/// When the user clicks Allow / Trust / Deny or presses `Tab` / `Esc`, it resolves `broker`.
pub fn spawn_review_modal(
    review: PendingReview,
    broker: Arc<ReviewBroker>,
    theme_setting: String,
    sound_effects: bool,
) {
    play_chime(ChimeKind::Alert, sound_effects);
    if let Some((sx, sy)) = review.target_screen_xy {
        overlay().set_confirm_ring(Some(ConfirmTargetRing {
            screen_x: sx as f32,
            screen_y: sy as f32,
            label: review.action_label.clone(),
            started: Instant::now(),
            duration_ms: review.countdown_ms.unwrap_or(0),
            critical: matches!(review.risk_level, RiskLevel::Critical | RiskLevel::High),
        }));
    }
    let _ = std::thread::Builder::new()
        .name(format!("review-modal-{}", &review.id))
        .spawn(move || {
            run_review_modal_window(review, broker, &theme_setting);
        });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ModalHit {
    None,
    Drag,
    Allow,
    TrustSession,
    Deny,
    Close,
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

struct ModalState {
    hwnd: win32::HWND,
    review: PendingReview,
    broker: Arc<ReviewBroker>,
    palette: ThemePalette,
    scale: f32,
    logical_h: f32,
    win_w: i32,
    win_h: i32,
    win_x: i32,
    win_y: i32,
    started: Instant,
    hover: ModalHit,
    dragging: bool,
    drag_cursor: win32::POINT,
    drag_win: win32::POINT,
    tracking_leave: bool,
    resolved: bool,
    allow_rect: RectF,
    trust_rect: RectF,
    deny_rect: RectF,
    close_center: (f32, f32),
    font_title: win32::HFONT,
    font_body: win32::HFONT,
    font_badge: win32::HFONT,
    font_mono: win32::HFONT,
    font_btn: win32::HFONT,
    canvas: Vec<u32>,
}

impl ModalState {
    fn risk_accent(&self) -> (u8, u8, u8) {
        match self.review.risk_level {
            RiskLevel::Critical => (244, 63, 94),
            RiskLevel::High => (245, 158, 11),
            RiskLevel::Medium => (56, 189, 248),
            RiskLevel::Low => (52, 211, 153),
        }
    }

    fn source_label(&self) -> &'static str {
        match self.review.source {
            AuditSource::ServerConfirm => "Skydive 确认门",
            AuditSource::ServerSafety => "Guardian 安全审查",
            AuditSource::LocalGuard => "本地高危守卫",
            AuditSource::UiPreview => "高危审核预览",
        }
    }

    fn hit_test(&self, lx: f32, ly: f32) -> ModalHit {
        if dist(lx, ly, self.close_center.0, self.close_center.1) <= 13.0 {
            return ModalHit::Close;
        }
        if self.allow_rect.w > 0.0 && self.allow_rect.contains(lx, ly) {
            return ModalHit::Allow;
        }
        if self.trust_rect.w > 0.0 && self.trust_rect.contains(lx, ly) {
            return ModalHit::TrustSession;
        }
        if self.deny_rect.w > 0.0 && self.deny_rect.contains(lx, ly) {
            return ModalHit::Deny;
        }
        if lx >= 14.0 && lx <= MODAL_LOGICAL_W - 14.0 && ly >= 12.0 && ly <= self.logical_h - 14.0 {
            return ModalHit::Drag;
        }
        ModalHit::None
    }

    fn decide(&mut self, decision: AuditDecision) {
        if self.resolved {
            return;
        }
        self.resolved = true;
        let _ = self.broker.resolve(&self.review.id, decision, "native_modal");
        overlay().set_confirm_ring(None);
        unsafe {
            win32::PostMessageW(self.hwnd, win32::WM_CLOSE, 0, 0);
        }
    }

    fn render_into_canvas(&mut self) {
        let s = self.scale;
        let w = self.win_w as usize;
        let h = self.win_h as usize;
        if self.canvas.len() != w * h {
            self.canvas.resize(w * h, 0);
        } else {
            self.canvas.fill(0);
        }

        let pal = self.palette;
        let accent = self.risk_accent();
        let pad = 14.0f32;
        let card_x = pad;
        let card_y = 12.0f32;
        let card_w = MODAL_LOGICAL_W - pad * 2.0;
        let card_h = self.logical_h - 28.0;
        let card_r = 18.0f32;

        // 1. Deep elevation shadow + subtle risk halo
        draw_colored_shadow_pill(
            &mut self.canvas,
            w,
            h,
            card_x * s,
            card_y * s,
            card_w * s,
            card_h * s,
            card_r * s,
            5.0 * s,
            13.0 * s,
            pal.shadow_rgb,
            if pal.dark { 0.48 } else { 0.22 },
        );

        // 2. Frosted card container
        let border_col = if pal.dark {
            (
                ((pal.pill_border.0 as u16 + accent.0 as u16) / 2) as u8,
                ((pal.pill_border.1 as u16 + accent.1 as u16) / 2) as u8,
                ((pal.pill_border.2 as u16 + accent.2 as u16) / 2) as u8,
            )
        } else {
            pal.pill_border
        };
        draw_glass_pill(
            &mut self.canvas,
            w,
            h,
            card_x * s,
            card_y * s,
            card_w * s,
            card_h * s,
            card_r * s,
            pal.pill_bg_top,
            pal.pill_bg_bot,
            0.98,
            border_col,
            1.2 * s,
            Some(pal.pill_specular),
        );

        // 3. Top risk ribbon accent bar
        draw_rounded_rect_aa(
            &mut self.canvas,
            w,
            h,
            (card_x + card_w * 0.5) * s,
            (card_y + 3.0) * s,
            (card_w * 0.34) * s,
            2.0 * s,
            2.0 * s,
            accent.0,
            accent.1,
            accent.2,
            0.95,
        );

        // 4. Header: Shield icon + Risk pill + Source pill + Close button
        let sh_cx = card_x + 30.0;
        let sh_cy = card_y + 34.0;
        draw_circle_aa(
            &mut self.canvas,
            w,
            h,
            sh_cx * s,
            sh_cy * s,
            15.5 * s,
            accent.0,
            accent.1,
            accent.2,
            0.16,
        );
        draw_shield_icon(&mut self.canvas, w, h, sh_cx * s, sh_cy * s, 1.05 * s, accent, true);

        let badge_x = card_x + 54.0;
        let badge_y = card_y + 22.0;
        let badge_w = 104.0;
        let badge_h = 22.0;
        draw_glass_pill(
            &mut self.canvas,
            w,
            h,
            badge_x * s,
            badge_y * s,
            badge_w * s,
            badge_h * s,
            11.0 * s,
            accent,
            accent,
            if pal.dark { 0.22 } else { 0.16 },
            accent,
            0.8 * s,
            None,
        );
        blend_gdi_text(
            &mut self.canvas,
            w,
            h,
            self.font_badge,
            self.review.risk_level.label_zh(),
            win32::RECT {
                left: (badge_x * s).round() as i32,
                top: (badge_y * s).round() as i32,
                right: ((badge_x + badge_w) * s).round() as i32,
                bottom: ((badge_y + badge_h) * s).round() as i32,
            },
            win32::DT_CENTER | win32::DT_VCENTER | win32::DT_SINGLELINE | win32::DT_NOPREFIX,
            accent,
        );

        let src_x = badge_x + badge_w + 8.0;
        let src_w = 112.0;
        draw_glass_pill(
            &mut self.canvas,
            w,
            h,
            src_x * s,
            badge_y * s,
            src_w * s,
            badge_h * s,
            11.0 * s,
            pal.surface_btn,
            pal.surface_btn,
            0.95,
            pal.pill_border,
            0.7 * s,
            None,
        );
        let src_label = self.source_label();
        blend_gdi_text(
            &mut self.canvas,
            w,
            h,
            self.font_badge,
            src_label,
            win32::RECT {
                left: (src_x * s).round() as i32,
                top: (badge_y * s).round() as i32,
                right: ((src_x + src_w) * s).round() as i32,
                bottom: ((badge_y + badge_h) * s).round() as i32,
            },
            win32::DT_CENTER | win32::DT_VCENTER | win32::DT_SINGLELINE | win32::DT_NOPREFIX,
            pal.text_secondary,
        );

        let ccx = card_x + card_w - 24.0;
        let ccy = card_y + 31.0;
        self.close_center = (ccx, ccy);
        let close_bg = if self.hover == ModalHit::Close {
            pal.surface_btn_hover
        } else {
            pal.surface_btn
        };
        draw_circle_aa(&mut self.canvas, w, h, ccx * s, ccy * s, 11.5 * s, close_bg.0, close_bg.1, close_bg.2, 0.92);
        let xr = 3.8 * s;
        draw_segment_aa(&mut self.canvas, w, h, ccx * s - xr, ccy * s - xr, ccx * s + xr, ccy * s + xr, 1.4 * s, pal.text_secondary);
        draw_segment_aa(&mut self.canvas, w, h, ccx * s + xr, ccy * s - xr, ccx * s - xr, ccy * s + xr, 1.4 * s, pal.text_secondary);

        // 5. Title
        let text_x = card_x + 20.0;
        let text_w = card_w - 40.0;
        let mut cur_y = card_y + 56.0;
        blend_gdi_text(
            &mut self.canvas,
            w,
            h,
            self.font_title,
            &self.review.title,
            win32::RECT {
                left: (text_x * s).round() as i32,
                top: (cur_y * s).round() as i32,
                right: ((text_x + text_w) * s).round() as i32,
                bottom: ((cur_y + 26.0) * s).round() as i32,
            },
            win32::DT_LEFT | win32::DT_VCENTER | win32::DT_SINGLELINE | win32::DT_END_ELLIPSIS | win32::DT_NOPREFIX,
            pal.text_primary,
        );
        cur_y += 30.0;

        // 6. Wrapped detail body
        let body_h_px = measure_wrapped_text_height(self.font_body, &self.review.detail, (text_w * s).round() as i32);
        let body_h = (body_h_px as f32 / s).clamp(24.0, 116.0);
        blend_gdi_text(
            &mut self.canvas,
            w,
            h,
            self.font_body,
            &self.review.detail,
            win32::RECT {
                left: (text_x * s).round() as i32,
                top: (cur_y * s).round() as i32,
                right: ((text_x + text_w) * s).round() as i32,
                bottom: ((cur_y + body_h + 4.0) * s).round() as i32,
            },
            win32::DT_LEFT | win32::DT_WORDBREAK | win32::DT_NOPREFIX,
            pal.text_secondary,
        );
        cur_y += body_h + 12.0;

        // 7. Monospace command preview box
        let code_h = 36.0f32;
        let code_bg = if pal.dark { (12, 15, 22) } else { (235, 240, 248) };
        draw_glass_pill(
            &mut self.canvas,
            w,
            h,
            text_x * s,
            cur_y * s,
            text_w * s,
            code_h * s,
            10.0 * s,
            code_bg,
            code_bg,
            0.96,
            pal.pill_border,
            0.8 * s,
            None,
        );
        let preview_line = if let Some((fx, fy)) = self.review.target_frame_xy {
            format!("{}  ·  坐标 ({}, {})", self.review.command_preview, fx, fy)
        } else {
            self.review.command_preview.clone()
        };
        blend_gdi_text(
            &mut self.canvas,
            w,
            h,
            self.font_mono,
            &preview_line,
            win32::RECT {
                left: ((text_x + 12.0) * s).round() as i32,
                top: (cur_y * s).round() as i32,
                right: ((text_x + text_w - 12.0) * s).round() as i32,
                bottom: ((cur_y + code_h) * s).round() as i32,
            },
            win32::DT_LEFT | win32::DT_VCENTER | win32::DT_SINGLELINE | win32::DT_END_ELLIPSIS | win32::DT_NOPREFIX,
            if pal.dark { (165, 214, 255) } else { (28, 78, 148) },
        );
        cur_y += code_h + 14.0;

        // 8. Countdown / Explicit-approval status bar
        let bar_h = 5.0f32;
        let track_col = if pal.dark { (38, 46, 62) } else { (222, 229, 240) };
        draw_rounded_rect_aa(
            &mut self.canvas,
            w,
            h,
            (text_x + text_w * 0.5) * s,
            (cur_y + bar_h * 0.5) * s,
            (text_w * 0.5) * s,
            (bar_h * 0.5) * s,
            2.5 * s,
            track_col.0,
            track_col.1,
            track_col.2,
            1.0,
        );
        let status_note = if let Some(ms) = self.review.countdown_ms {
            let elapsed_ms = self.started.elapsed().as_millis() as u64;
            let rem_ms = ms.saturating_sub(elapsed_ms);
            let frac = (rem_ms as f32 / ms.max(1) as f32).clamp(0.0, 1.0);
            let fw = (text_w * frac).max(4.0);
            draw_rounded_rect_aa(
                &mut self.canvas,
                w,
                h,
                (text_x + fw * 0.5) * s,
                (cur_y + bar_h * 0.5) * s,
                (fw * 0.5) * s,
                (bar_h * 0.5) * s,
                2.5 * s,
                accent.0,
                accent.1,
                accent.2,
                0.95,
            );
            if self.review.require_explicit {
                format!("需人工显式审核（不会自动放行） · 快捷键 Tab 放行 / Esc 拦截")
            } else {
                format!(
                    "倒计时 {:.1}s 后继续 · 按 Tab 立即放行，按 Esc 取消拦截",
                    rem_ms as f32 / 1000.0
                )
            }
        } else {
            "严格人工审核 · 不会自动放行 · 按 Tab 放行 / Esc 拦截".to_string()
        };
        cur_y += 10.0;
        blend_gdi_text(
            &mut self.canvas,
            w,
            h,
            self.font_badge,
            &status_note,
            win32::RECT {
                left: (text_x * s).round() as i32,
                top: (cur_y * s).round() as i32,
                right: ((text_x + text_w) * s).round() as i32,
                bottom: ((cur_y + 18.0) * s).round() as i32,
            },
            win32::DT_LEFT | win32::DT_VCENTER | win32::DT_SINGLELINE | win32::DT_END_ELLIPSIS | win32::DT_NOPREFIX,
            pal.text_muted,
        );
        cur_y += 28.0;

        // Subtle separator line above action bar
        draw_segment_aa(
            &mut self.canvas,
            w,
            h,
            text_x * s,
            (cur_y - 9.0) * s,
            (text_x + text_w) * s,
            (cur_y - 9.0) * s,
            0.8 * s,
            if pal.dark { (44, 52, 68) } else { (222, 229, 240) },
        );

        // 9. Action Buttons Row
        let btn_h = 36.0f32;
        let show_trust = self.review.source == AuditSource::LocalGuard;
        let deny_w = 136.0f32;
        let allow_w = if self.review.alternative_label.is_some() { 166.0 } else { 142.0 };
        let trust_w = if show_trust { 94.0 } else { 0.0 };

        let allow_x = text_x + text_w - allow_w;
        let deny_x = allow_x - 10.0 - deny_w;
        self.allow_rect = RectF { x: allow_x, y: cur_y, w: allow_w, h: btn_h };
        self.deny_rect = RectF { x: deny_x, y: cur_y, w: deny_w, h: btn_h };
        self.trust_rect = if show_trust {
            RectF { x: text_x, y: cur_y, w: trust_w, h: btn_h }
        } else {
            RectF::default()
        };

        // Optional "Trust this session" button (left)
        if show_trust {
            let tbg = if self.hover == ModalHit::TrustSession {
                pal.surface_btn_hover
            } else {
                pal.surface_btn
            };
            draw_glass_pill(
                &mut self.canvas,
                w,
                h,
                self.trust_rect.x * s,
                self.trust_rect.y * s,
                self.trust_rect.w * s,
                self.trust_rect.h * s,
                10.0 * s,
                tbg,
                tbg,
                0.96,
                pal.pill_border,
                0.8 * s,
                None,
            );
            blend_gdi_text(
                &mut self.canvas,
                w,
                h,
                self.font_btn,
                "本轮信任",
                win32::RECT {
                    left: (self.trust_rect.x * s).round() as i32,
                    top: (self.trust_rect.y * s).round() as i32,
                    right: ((self.trust_rect.x + self.trust_rect.w) * s).round() as i32,
                    bottom: ((self.trust_rect.y + self.trust_rect.h) * s).round() as i32,
                },
                win32::DT_CENTER | win32::DT_VCENTER | win32::DT_SINGLELINE | win32::DT_NOPREFIX,
                pal.text_secondary,
            );
        }

        // Deny / Cancel button
        let dbg = if self.hover == ModalHit::Deny {
            (225, 29, 72)
        } else if pal.dark {
            (64, 26, 36)
        } else {
            (254, 226, 226)
        };
        let dfg = if self.hover == ModalHit::Deny {
            (255, 255, 255)
        } else if pal.dark {
            (253, 164, 175)
        } else {
            (185, 28, 28)
        };
        draw_glass_pill(
            &mut self.canvas,
            w,
            h,
            self.deny_rect.x * s,
            self.deny_rect.y * s,
            self.deny_rect.w * s,
            self.deny_rect.h * s,
            10.0 * s,
            dbg,
            dbg,
            0.98,
            (244, 63, 94),
            0.9 * s,
            None,
        );
        blend_gdi_text(
            &mut self.canvas,
            w,
            h,
            self.font_btn,
            &self.review.deny_label,
            win32::RECT {
                left: (self.deny_rect.x * s).round() as i32,
                top: (self.deny_rect.y * s).round() as i32,
                right: ((self.deny_rect.x + self.deny_rect.w) * s).round() as i32,
                bottom: ((self.deny_rect.y + self.deny_rect.h) * s).round() as i32,
            },
            win32::DT_CENTER | win32::DT_VCENTER | win32::DT_SINGLELINE | win32::DT_NOPREFIX,
            dfg,
        );

        // Allow / Continue button
        let abg = if self.hover == ModalHit::Allow {
            pal.accent_hover
        } else {
            pal.accent
        };
        draw_glass_pill(
            &mut self.canvas,
            w,
            h,
            self.allow_rect.x * s,
            self.allow_rect.y * s,
            self.allow_rect.w * s,
            self.allow_rect.h * s,
            10.0 * s,
            abg,
            abg,
            1.0,
            abg,
            0.0,
            Some((255, 255, 255)),
        );
        let allow_txt = self
            .review
            .alternative_label
            .as_deref()
            .unwrap_or(&self.review.allow_label);
        blend_gdi_text(
            &mut self.canvas,
            w,
            h,
            self.font_btn,
            allow_txt,
            win32::RECT {
                left: (self.allow_rect.x * s).round() as i32,
                top: (self.allow_rect.y * s).round() as i32,
                right: ((self.allow_rect.x + self.allow_rect.w) * s).round() as i32,
                bottom: ((self.allow_rect.y + self.allow_rect.h) * s).round() as i32,
            },
            win32::DT_CENTER | win32::DT_VCENTER | win32::DT_SINGLELINE | win32::DT_NOPREFIX,
            pal.accent_text,
        );
    }

    fn present(&mut self) {
        self.render_into_canvas();
        present_layered_argb(
            self.hwnd,
            self.win_x,
            self.win_y,
            self.win_w,
            self.win_h,
            &self.canvas,
        );
    }
}

/// Renders a high-DPI PNG screenshot of the High-Risk Audit Modal for visual inspection.
pub fn save_review_modal_preview_png(
    review: &PendingReview,
    theme_setting: &str,
    out_path: &str,
) -> Result<(), String> {
    win32::enable_dpi_awareness();
    let scale = 1.25f32;
    let pal = ThemePalette::resolve(theme_setting);
    let font_title = create_ui_font("Inter", 16.0 * scale, win32::FW_BOLD);
    let font_body = create_ui_font("Inter", 13.5 * scale, win32::FW_NORMAL);
    let font_badge = create_ui_font("Inter", 11.5 * scale, win32::FW_SEMIBOLD);
    let font_mono = create_ui_font("JetBrains Mono", 12.0 * scale, win32::FW_MEDIUM);
    let font_btn = create_ui_font("Inter", 13.0 * scale, win32::FW_SEMIBOLD);

    let (_body_h, logical_h) = compute_modal_layout(font_body, &review.detail, scale);
    let win_w = (MODAL_LOGICAL_W * scale).round() as i32;
    let win_h = (logical_h * scale).round() as i32;

    let mut st = ModalState {
        hwnd: ptr::null_mut(),
        review: review.clone(),
        broker: Arc::new(ReviewBroker::new()),
        palette: pal,
        scale,
        logical_h,
        win_w,
        win_h,
        win_x: 0,
        win_y: 0,
        started: Instant::now(),
        hover: ModalHit::None,
        dragging: false,
        drag_cursor: win32::POINT::default(),
        drag_win: win32::POINT::default(),
        tracking_leave: false,
        resolved: false,
        allow_rect: RectF::default(),
        trust_rect: RectF::default(),
        deny_rect: RectF::default(),
        close_center: (0.0, 0.0),
        font_title,
        font_body,
        font_badge,
        font_mono,
        font_btn,
        canvas: Vec::new(),
    };
    st.render_into_canvas();
    let bg = if pal.dark { (10, 14, 22) } else { (236, 241, 248) };
    let res = capture::save_bgra_composited_png(out_path, &st.canvas, win_w as usize, win_h as usize, bg);
    delete_ui_font(font_title);
    delete_ui_font(font_body);
    delete_ui_font(font_badge);
    delete_ui_font(font_mono);
    delete_ui_font(font_btn);
    res
}

fn run_review_modal_window(review: PendingReview, broker: Arc<ReviewBroker>, theme_setting: &str) {
    unsafe {
        let hinst = win32::GetModuleHandleW(ptr::null());
        let hdc = win32::GetDC(ptr::null_mut());
        let dpi = win32::GetDeviceCaps(hdc, win32::LOGPIXELSX).max(96);
        win32::ReleaseDC(ptr::null_mut(), hdc);
        let scale = (dpi as f32 / 96.0).clamp(1.0, 2.0);
        let pal = ThemePalette::resolve(theme_setting);

        let font_title = create_ui_font("Inter", 16.0 * scale, win32::FW_BOLD);
        let font_body = create_ui_font("Inter", 13.5 * scale, win32::FW_NORMAL);
        let font_badge = create_ui_font("Inter", 11.5 * scale, win32::FW_SEMIBOLD);
        let font_mono = create_ui_font("JetBrains Mono", 12.0 * scale, win32::FW_MEDIUM);
        let font_btn = create_ui_font("Inter", 13.0 * scale, win32::FW_SEMIBOLD);

        let (_body_h, logical_h) = compute_modal_layout(font_body, &review.detail, scale);
        let win_w = (MODAL_LOGICAL_W * scale).round() as i32;
        let win_h = (logical_h * scale).round() as i32;

        let scr_w = win32::GetSystemMetrics(win32::SM_CXSCREEN).max(800);
        let scr_h = win32::GetSystemMetrics(win32::SM_CYSCREEN).max(600);
        let (win_x, win_y) = if let Some((tx, ty)) = review.target_screen_xy {
            // Place smartly near target point without obscuring the target click reticle!
            let cand_x = if tx + win_w + 48 < scr_w {
                tx + 44
            } else {
                (tx - win_w - 44).max(16)
            };
            let cand_y = (ty - win_h / 2).clamp(24, (scr_h - win_h - 48).max(24));
            (cand_x, cand_y)
        } else {
            (((scr_w - win_w) / 2).max(20), ((scr_h - win_h) / 3).max(40))
        };

        let cls = win32::wide("OpenMohangDiveReviewModal");
        let wc = win32::WNDCLASSEXW {
            cbSize: std::mem::size_of::<win32::WNDCLASSEXW>() as u32,
            style: win32::CS_DBLCLKS,
            lpfnWndProc: Some(review_modal_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: ptr::null_mut(),
            hCursor: win32::LoadCursorW(ptr::null_mut(), win32::IDC_ARROW),
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: ptr::null_mut(),
        };
        win32::RegisterClassExW(&wc);

        let title = win32::wide("OpenMohangDive · 高危操作安全审核");
        let hwnd = win32::CreateWindowExW(
            win32::WS_EX_TOPMOST | win32::WS_EX_LAYERED | win32::WS_EX_TOOLWINDOW,
            cls.as_ptr(),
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
            return;
        }
        win32::SetWindowDisplayAffinity(hwnd, win32::WDA_EXCLUDEFROMCAPTURE);

        let rev_id = review.id.clone();
        if let Ok(mut m) = modal_map().lock() {
            m.insert(rev_id.clone(), hwnd as isize);
        }

        let mut st = Box::new(ModalState {
            hwnd,
            review,
            broker,
            palette: pal,
            scale,
            logical_h,
            win_w,
            win_h,
            win_x,
            win_y,
            started: Instant::now(),
            hover: ModalHit::None,
            dragging: false,
            drag_cursor: win32::POINT::default(),
            drag_win: win32::POINT::default(),
            tracking_leave: false,
            resolved: false,
            allow_rect: RectF::default(),
            trust_rect: RectF::default(),
            deny_rect: RectF::default(),
            close_center: (0.0, 0.0),
            font_title,
            font_body,
            font_badge,
            font_mono,
            font_btn,
            canvas: Vec::new(),
        });
        st.present();

        let ptr = Box::into_raw(st);
        win32::SetWindowLongPtrW(hwnd, win32::GWLP_USERDATA, ptr as isize);
        win32::SetTimer(hwnd, MODAL_TIMER_ID, 40, ptr::null());
        win32::ShowWindow(hwnd, win32::SW_SHOW);
        let _ = win32::SetForegroundWindow(hwnd);

        let mut msg = win32::MSG::default();
        while win32::GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            win32::TranslateMessage(&msg);
            win32::DispatchMessageW(&msg);
        }

        if let Ok(mut m) = modal_map().lock() {
            m.remove(&rev_id);
        }
        let raw = win32::GetWindowLongPtrW(hwnd, win32::GWLP_USERDATA) as *mut ModalState;
        if !raw.is_null() {
            let st_end = Box::from_raw(raw);
            delete_ui_font(st_end.font_title);
            delete_ui_font(st_end.font_body);
            delete_ui_font(st_end.font_badge);
            delete_ui_font(st_end.font_mono);
            delete_ui_font(st_end.font_btn);
            win32::SetWindowLongPtrW(hwnd, win32::GWLP_USERDATA, 0);
        }
        overlay().set_confirm_ring(None);
    }
}

unsafe extern "system" fn review_modal_wnd_proc(
    hwnd: win32::HWND,
    msg: win32::UINT,
    wparam: win32::WPARAM,
    lparam: win32::LPARAM,
) -> win32::LRESULT {
    let ptr = win32::GetWindowLongPtrW(hwnd, win32::GWLP_USERDATA) as *mut ModalState;
    if ptr.is_null() {
        return win32::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *ptr;

    match msg {
        win32::WM_TIMER if wparam == MODAL_TIMER_ID => {
            // Also poll Tab / Esc globally (official Skydive ClickPacing supports pressing Tab even unfocused!)
            if !st.resolved && st.started.elapsed() > Duration::from_millis(180) {
                if win32::is_escape_pressed() {
                    st.decide(AuditDecision::Cancelled);
                    return 0;
                }
                if win32::is_tab_pressed() {
                    let dec = if st.review.alternative_label.is_some() {
                        AuditDecision::AlternativeAccepted
                    } else {
                        AuditDecision::ApprovedOnce
                    };
                    st.decide(dec);
                    return 0;
                }
            }
            if st.review.countdown_ms.is_some() {
                st.present();
            }
            return 0;
        }
        win32::WM_KEYDOWN => {
            if wparam == win32::VK_ESCAPE {
                st.decide(AuditDecision::Cancelled);
                return 0;
            }
            if wparam == win32::VK_TAB || wparam == win32::VK_RETURN {
                let dec = if st.review.alternative_label.is_some() {
                    AuditDecision::AlternativeAccepted
                } else {
                    AuditDecision::ApprovedOnce
                };
                st.decide(dec);
                return 0;
            }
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
                st.win_x = st.drag_win.x + (pt.x - st.drag_cursor.x);
                st.win_y = st.drag_win.y + (pt.y - st.drag_cursor.y);
                win32::SetWindowPos(
                    hwnd,
                    win32::HWND_TOPMOST,
                    st.win_x,
                    st.win_y,
                    0,
                    0,
                    win32::SWP_NOSIZE | win32::SWP_NOACTIVATE,
                );
                return 0;
            }
            let lx = (lparam & 0xFFFF) as i16 as f32 / st.scale;
            let ly = ((lparam >> 16) & 0xFFFF) as i16 as f32 / st.scale;
            let hit = st.hit_test(lx, ly);
            if hit != st.hover {
                st.hover = hit;
                st.present();
            }
            let cur = match hit {
                ModalHit::Allow | ModalHit::Deny | ModalHit::TrustSession | ModalHit::Close => {
                    win32::IDC_HAND
                }
                _ => win32::IDC_ARROW,
            };
            win32::SetCursor(win32::LoadCursorW(ptr::null_mut(), cur));
            return 0;
        }
        win32::WM_MOUSELEAVE => {
            st.tracking_leave = false;
            if st.hover != ModalHit::None {
                st.hover = ModalHit::None;
                st.present();
            }
            return 0;
        }
        win32::WM_LBUTTONDOWN => {
            let lx = (lparam & 0xFFFF) as i16 as f32 / st.scale;
            let ly = ((lparam >> 16) & 0xFFFF) as i16 as f32 / st.scale;
            match st.hit_test(lx, ly) {
                ModalHit::Allow => {
                    let dec = if st.review.alternative_label.is_some() {
                        AuditDecision::AlternativeAccepted
                    } else {
                        AuditDecision::ApprovedOnce
                    };
                    st.decide(dec);
                }
                ModalHit::TrustSession => {
                    st.decide(AuditDecision::ApprovedSession);
                }
                ModalHit::Deny | ModalHit::Close => {
                    st.decide(AuditDecision::Denied);
                }
                ModalHit::Drag => {
                    st.dragging = true;
                    win32::GetCursorPos(&mut st.drag_cursor);
                    st.drag_win = win32::POINT { x: st.win_x, y: st.win_y };
                    win32::SetCapture(hwnd);
                }
                ModalHit::None => {}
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
        win32::WM_CLOSE => {
            win32::KillTimer(hwnd, MODAL_TIMER_ID);
            if !st.resolved {
                st.resolved = true;
                let _ = st
                    .broker
                    .resolve(&st.review.id, AuditDecision::Cancelled, "native_modal");
            }
            win32::DestroyWindow(hwnd);
            return 0;
        }
        win32::WM_DESTROY => {
            win32::PostQuitMessage(0);
            return 0;
        }
        _ => {}
    }

    win32::DefWindowProcW(hwnd, msg, wparam, lparam)
}
