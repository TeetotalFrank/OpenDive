//! Pure-Rust 2D SDF premultiplied ARGB rasterizer, official Skydive Blossom/Waveform/Shield icons,
//! glass/gradient surfaces, theme palettes, multi-line GDI luminance text blender, and audio chimes.
//! Zero heavy graphics crate bloat; guarantees crisp alpha on high-DPI layered Win32 windows.

use crate::platform::win32;
use std::collections::HashMap;
use std::ptr;
use std::sync::{Mutex, OnceLock};

// Bundled open-source Apple-like typefaces (SIL OFL 1.1):
// - Inter v4.1 (open-source counterpart to Apple SF Pro)
// - JetBrains Mono (open-source counterpart to Apple SF Mono)
const INTER_REGULAR_TTF: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
const INTER_MEDIUM_TTF: &[u8] = include_bytes!("../../assets/fonts/Inter-Medium.ttf");
const INTER_SEMIBOLD_TTF: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");
const INTER_BOLD_TTF: &[u8] = include_bytes!("../../assets/fonts/Inter-Bold.ttf");
pub const INTER_VARIABLE_WOFF2: &[u8] = include_bytes!("../../assets/fonts/InterVariable.woff2");
pub const JB_MONO_REGULAR_TTF: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf");
pub const JB_MONO_MEDIUM_TTF: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono-Medium.ttf");

struct FontSystemInfo {
    cjk_regular: &'static str,
    cjk_medium: &'static str,
    cjk_medium_uses_weight: bool,
    bundled_loaded: usize,
}

static FONT_SYSTEM: OnceLock<FontSystemInfo> = OnceLock::new();
static PAIRED_CJK_FONTS: OnceLock<Mutex<HashMap<isize, isize>>> = OnceLock::new();

fn paired_font_map() -> &'static Mutex<HashMap<isize, isize>> {
    PAIRED_CJK_FONTS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Loads embedded open-source Inter & JetBrains Mono fonts into this Win32 process once
/// and probes the best installed Apple-like open-source CJK companion (PingFang / Noto Sans SC).
pub fn ensure_apple_fonts_loaded() -> &'static str {
    let info = FONT_SYSTEM.get_or_init(|| {
        let mut loaded = 0usize;
        for bytes in [
            INTER_REGULAR_TTF,
            INTER_MEDIUM_TTF,
            INTER_SEMIBOLD_TTF,
            INTER_BOLD_TTF,
            JB_MONO_REGULAR_TTF,
            JB_MONO_MEDIUM_TTF,
        ] {
            let mut n: win32::DWORD = 0;
            let h = unsafe {
                win32::AddFontMemResourceEx(
                    bytes.as_ptr() as *const std::ffi::c_void,
                    bytes.len() as win32::DWORD,
                    ptr::null_mut(),
                    &mut n,
                )
            };
            if !h.is_null() {
                loaded += n.max(1) as usize;
            }
        }

        // Prefer true Apple PingFang SC if installed, otherwise SIL OFL open-source Noto Sans SC
        // (思源黑体) / Source Han Sans SC / HarmonyOS Sans SC / MiSans / LXGW Neo XiHei.
        let candidates = [
            "PingFang SC",
            "Noto Sans SC",
            "Source Han Sans SC",
            "HarmonyOS Sans SC",
            "MiSans",
            "LXGW Neo XiHei",
            "Microsoft YaHei UI",
        ];
        let mut cjk_reg = "Microsoft YaHei UI";
        for cand in candidates {
            if win32::font_family_exists(cand) {
                cjk_reg = cand;
                break;
            }
        }
        let (cjk_med, med_uses_weight) = if cjk_reg == "Noto Sans SC"
            && win32::font_family_exists("Noto Sans SC Medium")
        {
            ("Noto Sans SC Medium", false)
        } else if cjk_reg == "PingFang SC" && win32::font_family_exists("PingFang SC Medium") {
            ("PingFang SC Medium", false)
        } else {
            (cjk_reg, true)
        };

        FontSystemInfo {
            cjk_regular: cjk_reg,
            cjk_medium: cjk_med,
            cjk_medium_uses_weight: med_uses_weight,
            bundled_loaded: loaded,
        }
    });
    let _ = info.bundled_loaded;
    info.cjk_regular
}

fn paired_cjk_for(font: win32::HFONT) -> Option<win32::HFONT> {
    if font.is_null() {
        return None;
    }
    paired_font_map()
        .lock()
        .ok()
        .and_then(|m| m.get(&(font as isize)).copied())
        .map(|raw| raw as win32::HFONT)
        .filter(|h| !h.is_null())
}

fn is_latin_ui_char(c: char) -> bool {
    c.is_ascii()
        || matches!(
            c,
            '\u{00A0}'..='\u{024F}'
                | '–'
                | '—'
                | '…'
                | '→'
                | '←'
                | '•'
                | '“'
                | '”'
                | '‘'
                | '’'
        )
}

fn split_font_runs(text: &str) -> Vec<(bool, &str)> {
    let mut runs = Vec::new();
    let mut start = 0usize;
    let mut cur_latin: Option<bool> = None;
    for (idx, ch) in text.char_indices() {
        let lat = is_latin_ui_char(ch);
        match cur_latin {
            None => {
                cur_latin = Some(lat);
                start = idx;
            }
            Some(prev) if prev != lat => {
                if idx > start {
                    runs.push((prev, &text[start..idx]));
                }
                cur_latin = Some(lat);
                start = idx;
            }
            _ => {}
        }
    }
    if let Some(prev) = cur_latin {
        if start < text.len() {
            runs.push((prev, &text[start..]));
        }
    }
    runs
}

unsafe fn measure_run_px(hdc: win32::HDC, font: win32::HFONT, s: &str) -> i32 {
    if s.is_empty() {
        return 0;
    }
    let u16s: Vec<u16> = s.encode_utf16().collect();
    win32::SelectObject(hdc, font);
    let mut sz = win32::SIZE::default();
    win32::GetTextExtentPoint32W(hdc, u16s.as_ptr(), u16s.len() as i32, &mut sz);
    sz.cx.max(0)
}

unsafe fn measure_dual_line_px(
    hdc: win32::HDC,
    primary: win32::HFONT,
    cjk: win32::HFONT,
    line: &str,
) -> i32 {
    let mut total = 0i32;
    for (is_lat, seg) in split_font_runs(line) {
        let f = if is_lat { primary } else { cjk };
        total += measure_run_px(hdc, f, seg);
    }
    total
}

unsafe fn wrap_dual_lines(
    hdc: win32::HDC,
    primary: win32::HFONT,
    cjk: win32::HFONT,
    text: &str,
    max_w: i32,
) -> Vec<String> {
    let max_w = max_w.max(24);
    let mut lines: Vec<String> = Vec::new();

    for para in text.split('\n') {
        if para.is_empty() {
            lines.push(String::new());
            continue;
        }
        // Tokenize into ASCII words (keeping trailing space) or individual CJK chars
        let mut tokens: Vec<String> = Vec::new();
        let mut buf = String::new();
        for ch in para.chars() {
            if is_latin_ui_char(ch) {
                if ch == ' ' {
                    buf.push(ch);
                    tokens.push(std::mem::take(&mut buf));
                } else {
                    buf.push(ch);
                }
            } else {
                if !buf.is_empty() {
                    tokens.push(std::mem::take(&mut buf));
                }
                tokens.push(ch.to_string());
            }
        }
        if !buf.is_empty() {
            tokens.push(buf);
        }

        let mut cur = String::new();
        let mut cur_w = 0i32;
        for tok in tokens {
            let tw = measure_dual_line_px(hdc, primary, cjk, &tok);
            if !cur.is_empty() && cur_w + tw > max_w {
                lines.push(cur.trim_end().to_string());
                cur.clear();
                cur_w = 0;
            }
            if cur.is_empty() && tw > max_w && tok.chars().count() > 1 {
                // Hard-break an overly long continuous token (e.g. long URL/path)
                for ch in tok.chars() {
                    let s = ch.to_string();
                    let cw = measure_dual_line_px(hdc, primary, cjk, &s);
                    if !cur.is_empty() && cur_w + cw > max_w {
                        lines.push(std::mem::take(&mut cur));
                        cur_w = 0;
                    }
                    cur.push(ch);
                    cur_w += cw;
                }
            } else {
                let piece = if cur.is_empty() { tok.trim_start() } else { tok.as_str() };
                let pw = if piece.len() == tok.len() {
                    tw
                } else {
                    measure_dual_line_px(hdc, primary, cjk, piece)
                };
                cur.push_str(piece);
                cur_w += pw;
            }
        }
        if !cur.is_empty() {
            lines.push(cur.trim_end().to_string());
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

unsafe fn truncate_dual_ellipsis(
    hdc: win32::HDC,
    primary: win32::HFONT,
    cjk: win32::HFONT,
    text: &str,
    max_w: i32,
) -> String {
    if measure_dual_line_px(hdc, primary, cjk, text) <= max_w {
        return text.to_string();
    }
    let ell = "...";
    let ell_w = measure_run_px(hdc, primary, ell);
    let budget = (max_w - ell_w).max(0);
    let mut out = String::new();
    let mut acc = 0i32;
    for ch in text.chars() {
        let mut tmp = [0u8; 4];
        let s = ch.encode_utf8(&mut tmp);
        let f = if is_latin_ui_char(ch) { primary } else { cjk };
        let cw = measure_run_px(hdc, f, s);
        if acc + cw > budget {
            break;
        }
        out.push(ch);
        acc += cw;
    }
    out.push_str(ell);
    out
}

unsafe fn draw_dual_line(
    hdc: win32::HDC,
    primary: win32::HFONT,
    cjk: win32::HFONT,
    tm_lat: &win32::TEXTMETRICW,
    tm_cjk: &win32::TEXTMETRICW,
    x_start: i32,
    y_top: i32,
    line: &str,
) {
    let base_ascent = tm_lat.tmAscent.max(tm_cjk.tmAscent);
    let y_lat = y_top + (base_ascent - tm_lat.tmAscent);
    let y_cjk = y_top + (base_ascent - tm_cjk.tmAscent);
    let mut x = x_start;
    for (is_lat, seg) in split_font_runs(line) {
        if seg.is_empty() {
            continue;
        }
        let (f, y) = if is_lat { (primary, y_lat) } else { (cjk, y_cjk) };
        let u16s: Vec<u16> = seg.encode_utf16().collect();
        win32::SelectObject(hdc, f);
        win32::TextOutW(hdc, x, y, u16s.as_ptr(), u16s.len() as i32);
        let mut sz = win32::SIZE::default();
        win32::GetTextExtentPoint32W(hdc, u16s.as_ptr(), u16s.len() as i32, &mut sz);
        x += sz.cx;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemePalette {
    pub dark: bool,
    pub pill_bg_top: (u8, u8, u8),
    pub pill_bg_bot: (u8, u8, u8),
    pub pill_alpha: f32,
    pub pill_border: (u8, u8, u8),
    pub pill_specular: (u8, u8, u8),
    pub text_primary: (u8, u8, u8),
    pub text_secondary: (u8, u8, u8),
    pub text_muted: (u8, u8, u8),
    pub surface_btn: (u8, u8, u8),
    pub surface_btn_hover: (u8, u8, u8),
    pub accent: (u8, u8, u8),
    pub accent_hover: (u8, u8, u8),
    pub accent_text: (u8, u8, u8),
    pub accent_soft_bg: (u8, u8, u8),
    pub stop_bg: (u8, u8, u8),
    pub stop_bg_hover: (u8, u8, u8),
    pub stop_glyph: (u8, u8, u8),
    pub edit_bg_bgr: u32,
    pub edit_fg_bgr: u32,
    pub shadow_rgb: (u8, u8, u8),
    pub shadow_alpha: f32,
}

impl ThemePalette {
    pub fn resolve(theme_setting: &str) -> Self {
        let dark = match theme_setting {
            "light" => false,
            "dark" => true,
            _ => win32::system_prefers_dark_mode(),
        };
        if dark {
            Self::dark()
        } else {
            Self::light()
        }
    }

    /// Midnight Obsidian Glass palette inspired by official Skydive `ComposerMaterial.xaml` Default theme.
    pub fn dark() -> Self {
        Self {
            dark: true,
            pill_bg_top: (26, 30, 39),
            pill_bg_bot: (18, 21, 28),
            pill_alpha: 0.96,
            pill_border: (66, 77, 98),
            pill_specular: (154, 186, 232),
            text_primary: (241, 245, 249),
            text_secondary: (176, 189, 208),
            text_muted: (122, 136, 158),
            surface_btn: (36, 42, 54),
            surface_btn_hover: (49, 58, 74),
            accent: (78, 178, 250),
            accent_hover: (110, 196, 255),
            accent_text: (12, 24, 38),
            accent_soft_bg: (27, 52, 82),
            stop_bg: (236, 238, 242),
            stop_bg_hover: (212, 216, 224),
            stop_glyph: (24, 26, 32),
            edit_bg_bgr: 0x001F_1A15, // RGB(21, 26, 31)
            edit_fg_bgr: 0x00F9_F5F1, // RGB(241, 245, 249)
            shadow_rgb: (4, 8, 16),
            shadow_alpha: 0.36,
        }
    }

    /// Porcelain Mist Light palette inspired by official Skydive `ComposerMaterial.xaml` Light theme.
    pub fn light() -> Self {
        Self {
            dark: false,
            pill_bg_top: (253, 254, 255),
            pill_bg_bot: (243, 246, 251),
            pill_alpha: 0.97,
            pill_border: (206, 216, 230),
            pill_specular: (255, 255, 255),
            text_primary: (18, 26, 38),
            text_secondary: (84, 96, 114),
            text_muted: (128, 140, 158),
            surface_btn: (236, 240, 247),
            surface_btn_hover: (224, 231, 242),
            accent: (28, 108, 206),
            accent_hover: (21, 88, 172),
            accent_text: (255, 255, 255),
            accent_soft_bg: (224, 239, 255),
            stop_bg: (30, 34, 42),
            stop_bg_hover: (52, 58, 70),
            stop_glyph: (255, 255, 255),
            edit_bg_bgr: 0x00FC_FAFB, // RGB(251, 250, 252)
            edit_fg_bgr: 0x0026_1A12, // RGB(18, 26, 38)
            shadow_rgb: (15, 23, 42),
            shadow_alpha: 0.16,
        }
    }
}

#[inline]
pub fn dist(ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    ((ax - bx) * (ax - bx) + (ay - by) * (ay - by)).sqrt()
}

#[inline]
pub fn sd_rounded_box(px: f32, py: f32, bx: f32, by: f32, r: f32) -> f32 {
    let qx = px.abs() - bx + r;
    let qy = py.abs() - by + r;
    let mx = qx.max(0.0);
    let my = qy.max(0.0);
    (mx * mx + my * my).sqrt() + qx.max(qy).min(0.0) - r
}

#[inline]
pub fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay).max(1e-6)).clamp(0.0, 1.0);
    let dx = pax - bax * h;
    let dy = pay - bay * h;
    (dx * dx + dy * dy).sqrt()
}

#[inline]
pub fn lerp_rgb(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
    let u = t.clamp(0.0, 1.0);
    (
        (a.0 as f32 + (b.0 as f32 - a.0 as f32) * u).round().clamp(0.0, 255.0) as u8,
        (a.1 as f32 + (b.1 as f32 - a.1 as f32) * u).round().clamp(0.0, 255.0) as u8,
        (a.2 as f32 + (b.2 as f32 - a.2 as f32) * u).round().clamp(0.0, 255.0) as u8,
    )
}

#[inline]
pub fn blend_over(dst: u32, r: u8, g: u8, b: u8, a: f32) -> u32 {
    if a <= 0.001 {
        return dst;
    }
    let sa = a.clamp(0.0, 1.0);
    let inv = 1.0 - sa;
    let da = ((dst >> 24) & 0xFF) as f32 / 255.0;
    let dr = ((dst >> 16) & 0xFF) as f32;
    let dg = ((dst >> 8) & 0xFF) as f32;
    let db = (dst & 0xFF) as f32;

    let oa = (sa + da * inv).clamp(0.0, 1.0);
    let or = (r as f32 * sa + dr * inv).clamp(0.0, 255.0) as u32;
    let og = (g as f32 * sa + dg * inv).clamp(0.0, 255.0) as u32;
    let ob = (b as f32 * sa + db * inv).clamp(0.0, 255.0) as u32;
    let oai = (oa * 255.0).round() as u32;
    (oai << 24) | (or << 16) | (og << 8) | ob
}

#[allow(clippy::too_many_arguments)]
#[allow(dead_code)]
pub fn draw_shadow_pill(
    buf: &mut [u32],
    w: usize,
    h: usize,
    x: f32,
    y: f32,
    pw: f32,
    ph: f32,
    r: f32,
    dy_off: f32,
    blur: f32,
    max_alpha: f32,
) {
    draw_colored_shadow_pill(buf, w, h, x, y, pw, ph, r, dy_off, blur, (15, 23, 42), max_alpha);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_colored_shadow_pill(
    buf: &mut [u32],
    w: usize,
    h: usize,
    x: f32,
    y: f32,
    pw: f32,
    ph: f32,
    r: f32,
    dy_off: f32,
    blur: f32,
    col: (u8, u8, u8),
    max_alpha: f32,
) {
    let cx = x + pw * 0.5;
    let cy = y + ph * 0.5 + dy_off;
    let bx = pw * 0.5;
    let by = ph * 0.5;
    let x0 = (x - blur).floor().max(0.0) as usize;
    let y0 = (y + dy_off - blur).floor().max(0.0) as usize;
    let x1 = (x + pw + blur).ceil().min(w as f32) as usize;
    let y1 = (y + ph + dy_off + blur).ceil().min(h as f32) as usize;

    for yy in y0..y1 {
        let py = yy as f32 + 0.5 - cy;
        for xx in x0..x1 {
            let px = xx as f32 + 0.5 - cx;
            let d = sd_rounded_box(px, py, bx, by, r);
            if d < blur {
                let t = (1.0 - (d / blur).max(0.0)).clamp(0.0, 1.0);
                let a = t * t * t * max_alpha;
                let idx = yy * w + xx;
                buf[idx] = blend_over(buf[idx], col.0, col.1, col.2, a);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[allow(dead_code)]
pub fn draw_fill_stroke_pill(
    buf: &mut [u32],
    w: usize,
    h: usize,
    x: f32,
    y: f32,
    pw: f32,
    ph: f32,
    r: f32,
    fill: (u8, u8, u8),
    stroke: (u8, u8, u8),
    stroke_w: f32,
) {
    draw_glass_pill(buf, w, h, x, y, pw, ph, r, fill, fill, 1.0, stroke, stroke_w, None);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_glass_pill(
    buf: &mut [u32],
    w: usize,
    h: usize,
    x: f32,
    y: f32,
    pw: f32,
    ph: f32,
    r: f32,
    fill_top: (u8, u8, u8),
    fill_bot: (u8, u8, u8),
    fill_alpha: f32,
    stroke: (u8, u8, u8),
    stroke_w: f32,
    top_specular: Option<(u8, u8, u8)>,
) {
    let cx = x + pw * 0.5;
    let cy = y + ph * 0.5;
    let bx = pw * 0.5;
    let by = ph * 0.5;
    let x0 = (x - stroke_w - 2.0).floor().max(0.0) as usize;
    let y0 = (y - stroke_w - 2.0).floor().max(0.0) as usize;
    let x1 = (x + pw + stroke_w + 2.0).ceil().min(w as f32) as usize;
    let y1 = (y + ph + stroke_w + 2.0).ceil().min(h as f32) as usize;

    for yy in y0..y1 {
        let py = yy as f32 + 0.5 - cy;
        let vt = ((yy as f32 - y) / ph.max(1.0)).clamp(0.0, 1.0);
        let fill = lerp_rgb(fill_top, fill_bot, vt);
        for xx in x0..x1 {
            let px = xx as f32 + 0.5 - cx;
            let d = sd_rounded_box(px, py, bx, by, r);
            let outer_a = (0.5 - d).clamp(0.0, 1.0);
            if outer_a <= 0.001 {
                continue;
            }
            let idx = yy * w + xx;
            if stroke_w > 0.01 {
                let inner_d = d + stroke_w;
                let fill_a = (0.5 - inner_d).clamp(0.0, 1.0);
                let border_a = (outer_a - fill_a).clamp(0.0, 1.0);
                let mut px_col = buf[idx];
                if fill_a > 0.001 {
                    px_col = blend_over(px_col, fill.0, fill.1, fill.2, fill_a * fill_alpha);
                }
                if border_a > 0.001 {
                    let b_col = if let Some(spec) = top_specular {
                        let sheen = (1.0 - vt * 2.1).clamp(0.0, 1.0) * 0.45;
                        lerp_rgb(stroke, spec, sheen)
                    } else {
                        stroke
                    };
                    px_col = blend_over(px_col, b_col.0, b_col.1, b_col.2, border_a * 0.92);
                }
                buf[idx] = px_col;
            } else {
                buf[idx] = blend_over(buf[idx], fill.0, fill.1, fill.2, outer_a * fill_alpha);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_stroke_pill_only(
    buf: &mut [u32],
    w: usize,
    h: usize,
    x: f32,
    y: f32,
    pw: f32,
    ph: f32,
    r: f32,
    stroke: (u8, u8, u8),
    stroke_w: f32,
    alpha: f32,
) {
    let cx = x + pw * 0.5;
    let cy = y + ph * 0.5;
    let bx = pw * 0.5;
    let by = ph * 0.5;
    let half_sw = stroke_w * 0.5;
    let x0 = (x - stroke_w - 2.0).floor().max(0.0) as usize;
    let y0 = (y - stroke_w - 2.0).floor().max(0.0) as usize;
    let x1 = (x + pw + stroke_w + 2.0).ceil().min(w as f32) as usize;
    let y1 = (y + ph + stroke_w + 2.0).ceil().min(h as f32) as usize;
    for yy in y0..y1 {
        let py = yy as f32 + 0.5 - cy;
        for xx in x0..x1 {
            let px = xx as f32 + 0.5 - cx;
            let d = sd_rounded_box(px, py, bx, by, r).abs() - half_sw;
            let cov = (0.5 - d).clamp(0.0, 1.0) * alpha;
            if cov > 0.001 {
                let idx = yy * w + xx;
                buf[idx] = blend_over(buf[idx], stroke.0, stroke.1, stroke.2, cov);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_submission_glow(
    buf: &mut [u32],
    w: usize,
    h: usize,
    cx: f32,
    y: f32,
    half_w: f32,
    thick: f32,
    col: (u8, u8, u8),
    phase: f32,
    alpha: f32,
) {
    let x0 = (cx - half_w - 2.0).floor().max(0.0) as usize;
    let x1 = (cx + half_w + 2.0).ceil().min(w as f32) as usize;
    let y0 = (y - thick - 1.0).floor().max(0.0) as usize;
    let y1 = (y + thick + 1.0).ceil().min(h as f32) as usize;
    for yy in y0..y1 {
        let dy = ((yy as f32 + 0.5) - y).abs();
        let vy = (1.0 - dy / thick.max(0.5)).clamp(0.0, 1.0);
        if vy <= 0.001 {
            continue;
        }
        for xx in x0..x1 {
            let nx = ((xx as f32 + 0.5 - cx) / half_w.max(1.0)).clamp(-1.0, 1.0);
            let env = (1.0 - nx * nx).max(0.0);
            let shimmer = 0.65 + 0.35 * ((nx * 3.14 - phase).cos());
            let a = env * env * vy * shimmer * alpha;
            if a > 0.002 {
                let idx = yy * w + xx;
                buf[idx] = blend_over(buf[idx], col.0, col.1, col.2, a);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_circle_aa(
    buf: &mut [u32],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    r: f32,
    cr: u8,
    cg: u8,
    cb: u8,
    alpha: f32,
) {
    let x0 = (cx - r - 2.0).floor().max(0.0) as usize;
    let y0 = (cy - r - 2.0).floor().max(0.0) as usize;
    let x1 = (cx + r + 2.0).ceil().min(w as f32) as usize;
    let y1 = (cy + r + 2.0).ceil().min(h as f32) as usize;
    for yy in y0..y1 {
        let dy = yy as f32 + 0.5 - cy;
        for xx in x0..x1 {
            let dx = xx as f32 + 0.5 - cx;
            let d = (dx * dx + dy * dy).sqrt() - r;
            let cov = (0.5 - d).clamp(0.0, 1.0) * alpha;
            if cov > 0.001 {
                let idx = yy * w + xx;
                buf[idx] = blend_over(buf[idx], cr, cg, cb, cov);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_ring_aa(
    buf: &mut [u32],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    r: f32,
    thick: f32,
    col: (u8, u8, u8),
    alpha: f32,
) {
    let x0 = (cx - r - thick - 2.0).floor().max(0.0) as usize;
    let y0 = (cy - r - thick - 2.0).floor().max(0.0) as usize;
    let x1 = (cx + r + thick + 2.0).ceil().min(w as f32) as usize;
    let y1 = (cy + r + thick + 2.0).ceil().min(h as f32) as usize;
    let half = thick * 0.5;
    for yy in y0..y1 {
        let dy = yy as f32 + 0.5 - cy;
        for xx in x0..x1 {
            let dx = xx as f32 + 0.5 - cx;
            let d = ((dx * dx + dy * dy).sqrt() - r).abs() - half;
            let cov = (0.5 - d).clamp(0.0, 1.0) * alpha;
            if cov > 0.001 {
                let idx = yy * w + xx;
                buf[idx] = blend_over(buf[idx], col.0, col.1, col.2, cov);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_arc_aa(
    buf: &mut [u32],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    r: f32,
    thick: f32,
    start_rad: f32,
    sweep_rad: f32,
    col: (u8, u8, u8),
    alpha: f32,
) {
    if sweep_rad.abs() < 0.001 {
        return;
    }
    if sweep_rad.abs() >= std::f32::consts::TAU - 0.001 {
        draw_ring_aa(buf, w, h, cx, cy, r, thick, col, alpha);
        return;
    }
    let x0 = (cx - r - thick - 2.0).floor().max(0.0) as usize;
    let y0 = (cy - r - thick - 2.0).floor().max(0.0) as usize;
    let x1 = (cx + r + thick + 2.0).ceil().min(w as f32) as usize;
    let y1 = (cy + r + thick + 2.0).ceil().min(h as f32) as usize;
    let half = thick * 0.5;
    let tau = std::f32::consts::TAU;
    let (s0, sw) = if sweep_rad >= 0.0 {
        (start_rad, sweep_rad)
    } else {
        (start_rad + sweep_rad, -sweep_rad)
    };
    for yy in y0..y1 {
        let dy = yy as f32 + 0.5 - cy;
        for xx in x0..x1 {
            let dx = xx as f32 + 0.5 - cx;
            let rad = (dx * dx + dy * dy).sqrt();
            let rd = (rad - r).abs() - half;
            let ring_cov = (0.5 - rd).clamp(0.0, 1.0);
            if ring_cov <= 0.001 {
                continue;
            }
            let a = (dy.atan2(dx) - s0).rem_euclid(tau);
            if a <= sw {
                let idx = yy * w + xx;
                buf[idx] = blend_over(buf[idx], col.0, col.1, col.2, ring_cov * alpha);
            }
        }
    }
}

/// 程序 logo，已缩放到浮窗需要的尺寸；像素为未预乘的 `0xAARRGGBB`。
pub struct LogoBitmap {
    size: usize,
    pixels: Vec<u32>,
}

/// 图标资源中最大一档的边长
const LOGO_SOURCE_SIZE: usize = 256;

impl LogoBitmap {
    /// 从程序图标资源加载并缩放到 `size` 像素；失败时返回 `None`。
    pub fn load(size: usize) -> Option<Self> {
        let n = LOGO_SOURCE_SIZE;
        let mut src = vec![0u32; n * n];
        let mut copied = 0;
        unsafe {
            let icon = win32::load_app_icon(n as i32);
            if icon.is_null() {
                return None;
            }
            let mut info: win32::ICONINFO = std::mem::zeroed();
            if win32::GetIconInfo(icon, &mut info) != 0 {
                let mut bmi = win32::BITMAPINFO::default();
                bmi.bmiHeader.biSize = std::mem::size_of::<win32::BITMAPINFOHEADER>() as u32;
                bmi.bmiHeader.biWidth = n as i32;
                bmi.bmiHeader.biHeight = -(n as i32);
                bmi.bmiHeader.biPlanes = 1;
                bmi.bmiHeader.biBitCount = 32;
                bmi.bmiHeader.biCompression = win32::BI_RGB;
                let hdc = win32::GetDC(ptr::null_mut());
                copied = win32::GetDIBits(
                    hdc,
                    info.hbmColor,
                    0,
                    n as u32,
                    src.as_mut_ptr() as *mut _,
                    &mut bmi,
                    win32::DIB_RGB_COLORS,
                );
                win32::ReleaseDC(ptr::null_mut(), hdc);
                win32::DeleteObject(info.hbmColor);
                win32::DeleteObject(info.hbmMask);
            }
            win32::DestroyIcon(icon);
        }
        (size > 0 && copied == n as i32).then(|| Self {
            size,
            pixels: downscale_argb(&src, n, size),
        })
    }
}

/// 面积平均缩小正方形图像；颜色按透明度加权，避免边缘发黑。
fn downscale_argb(src: &[u32], n: usize, size: usize) -> Vec<u32> {
    let step = n as f32 / size as f32;
    let overlap = |i: usize, lo: f32, hi: f32| ((i + 1) as f32).min(hi) - (i as f32).max(lo);
    let mut out = Vec::with_capacity(size * size);
    for y in 0..size {
        let (y0, y1) = (y as f32 * step, ((y + 1) as f32 * step).min(n as f32));
        for x in 0..size {
            let (x0, x1) = (x as f32 * step, ((x + 1) as f32 * step).min(n as f32));
            let (mut area, mut alpha, mut rgb) = (0.0f32, 0.0f32, [0.0f32; 3]);
            for sy in y0 as usize..(y1.ceil() as usize).min(n) {
                for sx in x0 as usize..(x1.ceil() as usize).min(n) {
                    let cover = overlap(sy, y0, y1).max(0.0) * overlap(sx, x0, x1).max(0.0);
                    let px = src[sy * n + sx];
                    let a = cover * (px >> 24) as f32;
                    area += cover;
                    alpha += a;
                    for (sum, shift) in rgb.iter_mut().zip([16, 8, 0]) {
                        *sum += a * ((px >> shift) & 0xFF) as f32;
                    }
                }
            }
            if alpha <= 0.0 {
                out.push(0);
                continue;
            }
            let [r, g, b] = rgb.map(|sum| (sum / alpha).round().min(255.0) as u32);
            let a = (alpha / area).round().min(255.0) as u32;
            out.push((a << 24) | (r << 16) | (g << 8) | b);
        }
    }
    out
}

/// 以 `(cx, cy)` 为中心绘制 logo；`energy` 越大，背后的光晕越明显。
pub fn draw_logo(
    buf: &mut [u32],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    logo: &LogoBitmap,
    energy: f32,
) {
    let e = energy.clamp(0.0, 1.0);
    let half = logo.size as f32 * 0.5;
    if e > 0.05 {
        draw_circle_aa(buf, w, h, cx, cy, half * 1.32, 78, 196, 252, 0.16 * e);
    }
    let left = (cx - half).round() as i32;
    let top = (cy - half).round() as i32;
    for (i, &px) in logo.pixels.iter().enumerate() {
        let x = left + (i % logo.size) as i32;
        let y = top + (i / logo.size) as i32;
        if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
            continue;
        }
        let idx = y as usize * w + x as usize;
        let (r, g, b) = ((px >> 16) as u8, (px >> 8) as u8, px as u8);
        buf[idx] = blend_over(buf[idx], r, g, b, (px >> 24) as f32 / 255.0);
    }
}

/// Official Skydive 4-bar live audio waveform (`Skydive.xaml` `Bar0..Bar3`).
#[allow(clippy::too_many_arguments)]
pub fn draw_waveform_bars(
    buf: &mut [u32],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    s: f32,
    level: f32,
    tick: u32,
    col: (u8, u8, u8),
) {
    let lvl = level.clamp(0.05, 1.0);
    let t = tick as f32 * 0.34;
    let offsets = [-4.5f32, -1.5, 1.5, 4.5];
    let phases = [0.0f32, 1.4, 2.6, 0.8];
    for i in 0..4 {
        let wave = 0.45 + 0.55 * (t + phases[i]).sin().abs();
        let half_h = (2.2 + 5.6 * lvl * wave) * s;
        draw_rounded_rect_aa(
            buf,
            w,
            h,
            cx + offsets[i] * s,
            cy,
            0.95 * s,
            half_h,
            0.95 * s,
            col.0,
            col.1,
            col.2,
            1.0,
        );
    }
}

/// Crisp vector shield emblem (with optional exclamation mark) for Safety / High-Risk Audit popups.
#[allow(clippy::too_many_arguments)]
pub fn draw_shield_icon(
    buf: &mut [u32],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    s: f32,
    col: (u8, u8, u8),
    exclamation: bool,
) {
    let hw = 6.5 * s;
    let hh = 7.8 * s;
    let x0 = (cx - hw - 3.0).floor().max(0.0) as usize;
    let y0 = (cy - hh - 3.0).floor().max(0.0) as usize;
    let x1 = (cx + hw + 3.0).ceil().min(w as f32) as usize;
    let y1 = (cy + hh + 3.0).ceil().min(h as f32) as usize;
    let stroke = 1.45 * s;
    for yy in y0..y1 {
        let dy = yy as f32 + 0.5 - cy;
        for xx in x0..x1 {
            let dx = (xx as f32 + 0.5 - cx).abs();
            // Tapered shield contour
            let top_y = -hh + 1.4 * s * (dx / hw).min(1.0);
            let width_at_y = if dy < 0.5 * s {
                hw
            } else {
                let t = ((dy - 0.5 * s) / (hh - 0.5 * s)).clamp(0.0, 1.0);
                hw * (1.0 - t * t)
            };
            let d_side = dx - width_at_y;
            let d_top = top_y - dy;
            let d_bot = dy - hh;
            let d = d_side.max(d_top).max(d_bot);
            let fill_cov = (0.5 - d).clamp(0.0, 1.0);
            let rim_cov = (0.5 - (d.abs() - stroke * 0.5)).clamp(0.0, 1.0);
            if fill_cov > 0.001 || rim_cov > 0.001 {
                let idx = yy * w + xx;
                let mut px = buf[idx];
                if fill_cov > 0.001 {
                    px = blend_over(px, col.0, col.1, col.2, fill_cov * 0.22);
                }
                if rim_cov > 0.001 {
                    px = blend_over(px, col.0, col.1, col.2, rim_cov);
                }
                buf[idx] = px;
            }
        }
    }
    if exclamation {
        draw_segment_aa(buf, w, h, cx, cy - 3.4 * s, cx, cy + 0.8 * s, 1.6 * s, col);
        draw_circle_aa(buf, w, h, cx, cy + 3.4 * s, 1.05 * s, col.0, col.1, col.2, 1.0);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_rounded_rect_aa(
    buf: &mut [u32],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    half_w: f32,
    half_h: f32,
    r: f32,
    cr: u8,
    cg: u8,
    cb: u8,
    alpha: f32,
) {
    let x0 = (cx - half_w - 2.0).floor().max(0.0) as usize;
    let y0 = (cy - half_h - 2.0).floor().max(0.0) as usize;
    let x1 = (cx + half_w + 2.0).ceil().min(w as f32) as usize;
    let y1 = (cy + half_h + 2.0).ceil().min(h as f32) as usize;
    for yy in y0..y1 {
        let py = yy as f32 + 0.5 - cy;
        for xx in x0..x1 {
            let px = xx as f32 + 0.5 - cx;
            let d = sd_rounded_box(px, py, half_w, half_h, r);
            let cov = (0.5 - d).clamp(0.0, 1.0) * alpha;
            if cov > 0.001 {
                let idx = yy * w + xx;
                buf[idx] = blend_over(buf[idx], cr, cg, cb, cov);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_segment_aa(
    buf: &mut [u32],
    w: usize,
    h: usize,
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    thickness: f32,
    col: (u8, u8, u8),
) {
    draw_segment_aa_alpha(buf, w, h, ax, ay, bx, by, thickness, col, 1.0);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_segment_aa_alpha(
    buf: &mut [u32],
    w: usize,
    h: usize,
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    thickness: f32,
    col: (u8, u8, u8),
    alpha: f32,
) {
    let r = thickness * 0.5;
    let x0 = (ax.min(bx) - r - 2.0).floor().max(0.0) as usize;
    let y0 = (ay.min(by) - r - 2.0).floor().max(0.0) as usize;
    let x1 = (ax.max(bx) + r + 2.0).ceil().min(w as f32) as usize;
    let y1 = (ay.max(by) + r + 2.0).ceil().min(h as f32) as usize;
    for yy in y0..y1 {
        let py = yy as f32 + 0.5;
        for xx in x0..x1 {
            let px = xx as f32 + 0.5;
            let d = sd_segment(px, py, ax, ay, bx, by) - r;
            let cov = (0.5 - d).clamp(0.0, 1.0) * alpha;
            if cov > 0.001 {
                let idx = yy * w + xx;
                buf[idx] = blend_over(buf[idx], col.0, col.1, col.2, cov);
            }
        }
    }
}

pub fn draw_play_triangle(
    buf: &mut [u32],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    size: f32,
    col: (u8, u8, u8),
) {
    let p0 = (cx - size * 0.55, cy - size * 0.85);
    let p1 = (cx - size * 0.55, cy + size * 0.85);
    let p2 = (cx + size * 0.85, cy);
    let x0 = (p0.0 - 2.0).floor().max(0.0) as usize;
    let y0 = (p0.1 - 2.0).floor().max(0.0) as usize;
    let x1 = (p2.0 + 2.0).ceil().min(w as f32) as usize;
    let y1 = (p1.1 + 2.0).ceil().min(h as f32) as usize;

    for yy in y0..y1 {
        let py = yy as f32 + 0.5;
        for xx in x0..x1 {
            let px = xx as f32 + 0.5;
            let d0 = sd_segment(px, py, p0.0, p0.1, p1.0, p1.1);
            let d1 = sd_segment(px, py, p1.0, p1.1, p2.0, p2.1);
            let d2 = sd_segment(px, py, p2.0, p2.1, p0.0, p0.1);
            let c0 = (p1.0 - p0.0) * (py - p0.1) - (p1.1 - p0.1) * (px - p0.0);
            let c1 = (p2.0 - p1.0) * (py - p1.1) - (p2.1 - p1.1) * (px - p1.0);
            let c2 = (p0.0 - p2.0) * (py - p2.1) - (p0.1 - p2.1) * (px - p2.0);
            let inside =
                (c0 <= 0.0 && c1 <= 0.0 && c2 <= 0.0) || (c0 >= 0.0 && c1 >= 0.0 && c2 >= 0.0);
            let sd = if inside {
                -d0.min(d1).min(d2)
            } else {
                d0.min(d1).min(d2)
            };
            let cov = (0.5 - (sd - 0.8)).clamp(0.0, 1.0);
            if cov > 0.001 {
                let idx = yy * w + xx;
                buf[idx] = blend_over(buf[idx], col.0, col.1, col.2, cov);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_mic_icon(
    buf: &mut [u32],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    s: f32,
    col: (u8, u8, u8),
    muted: bool,
) {
    draw_rounded_rect_aa(
        buf,
        w,
        h,
        cx,
        cy - 2.0 * s,
        2.5 * s,
        4.6 * s,
        2.5 * s,
        col.0,
        col.1,
        col.2,
        1.0,
    );
    let r = 5.0 * s;
    let cy_arc = cy - 0.8 * s;
    let thick = 1.4 * s;
    let x0 = (cx - r - 2.0 * s).floor().max(0.0) as usize;
    let y0 = (cy_arc - 1.0 * s).floor().max(0.0) as usize;
    let x1 = (cx + r + 2.0 * s).ceil().min(w as f32) as usize;
    let y1 = (cy_arc + r + 2.0 * s).ceil().min(h as f32) as usize;
    for yy in y0..y1 {
        let dy = yy as f32 + 0.5 - cy_arc;
        if dy < 0.0 {
            continue;
        }
        for xx in x0..x1 {
            let dx = xx as f32 + 0.5 - cx;
            let d = ((dx * dx + dy * dy).sqrt() - r).abs() - thick * 0.5;
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov > 0.001 {
                let idx = yy * w + xx;
                buf[idx] = blend_over(buf[idx], col.0, col.1, col.2, cov);
            }
        }
    }
    draw_segment_aa(buf, w, h, cx, cy + 4.2 * s, cx, cy + 7.0 * s, 1.4 * s, col);
    draw_segment_aa(
        buf,
        w,
        h,
        cx - 2.8 * s,
        cy + 7.0 * s,
        cx + 2.8 * s,
        cy + 7.0 * s,
        1.4 * s,
        col,
    );
    if muted {
        draw_segment_aa(
            buf,
            w,
            h,
            cx - 6.5 * s,
            cy - 6.5 * s,
            cx + 6.5 * s,
            cy + 6.5 * s,
            1.65 * s,
            (239, 98, 108),
        );
    }
}

pub fn draw_sliders_icon(
    buf: &mut [u32],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    s: f32,
    col: (u8, u8, u8),
) {
    let hw = 6.0 * s;
    let lw = 1.3 * s;
    let dy = 3.6 * s;
    draw_segment_aa(buf, w, h, cx - hw, cy - dy, cx + hw, cy - dy, lw, col);
    draw_circle_aa(buf, w, h, cx - 2.1 * s, cy - dy, 1.8 * s, col.0, col.1, col.2, 1.0);

    draw_segment_aa(buf, w, h, cx - hw, cy, cx + hw, cy, lw, col);
    draw_circle_aa(buf, w, h, cx + 2.3 * s, cy, 1.8 * s, col.0, col.1, col.2, 1.0);

    draw_segment_aa(buf, w, h, cx - hw, cy + dy, cx + hw, cy + dy, lw, col);
    draw_circle_aa(buf, w, h, cx - 1.1 * s, cy + dy, 1.8 * s, col.0, col.1, col.2, 1.0);
}

pub fn draw_wifi_alert_icon(buf: &mut [u32], w: usize, h: usize, cx: f32, cy: f32, s: f32) {
    let base_y = cy + 5.6 * s;
    let col = (248, 113, 113);
    let radii = [3.5 * s, 6.6 * s, 9.6 * s];
    let thick = 1.45 * s;
    let max_r = 11.5 * s;
    let x0 = (cx - max_r).floor().max(0.0) as usize;
    let y0 = (base_y - max_r).floor().max(0.0) as usize;
    let x1 = (cx + max_r).ceil().min(w as f32) as usize;
    let y1 = (base_y + 3.0 * s).ceil().min(h as f32) as usize;

    for yy in y0..y1 {
        let dy = yy as f32 + 0.5 - base_y;
        for xx in x0..x1 {
            let dx = xx as f32 + 0.5 - cx;
            if dy > -0.5 * s || dx.abs() > (-dy) * 1.1 {
                continue;
            }
            if dx.abs() < 2.2 * s && dy < -2.6 * s {
                continue;
            }
            let rad = (dx * dx + dy * dy).sqrt();
            let mut min_d = 999.0f32;
            for &ar in &radii {
                min_d = min_d.min((rad - ar).abs());
            }
            let cov = (0.5 - (min_d - thick * 0.5)).clamp(0.0, 1.0);
            if cov > 0.001 {
                let idx = yy * w + xx;
                buf[idx] = blend_over(buf[idx], col.0, col.1, col.2, cov);
            }
        }
    }
    draw_segment_aa(buf, w, h, cx, base_y - 8.0 * s, cx, base_y - 3.6 * s, 1.5 * s, (252, 165, 165));
    draw_circle_aa(buf, w, h, cx, base_y - 0.8 * s, 1.1 * s, 252, 165, 165, 1.0);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_spinner_arc(
    buf: &mut [u32],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    r: f32,
    thick: f32,
    angle: f32,
) {
    let x0 = (cx - r - 2.0).floor().max(0.0) as usize;
    let y0 = (cy - r - 2.0).floor().max(0.0) as usize;
    let x1 = (cx + r + 2.0).ceil().min(w as f32) as usize;
    let y1 = (cy + r + 2.0).ceil().min(h as f32) as usize;
    for yy in y0..y1 {
        let dy = yy as f32 + 0.5 - cy;
        for xx in x0..x1 {
            let dx = xx as f32 + 0.5 - cx;
            let rad = (dx * dx + dy * dy).sqrt();
            let d = (rad - r).abs() - thick * 0.5;
            let ring = (0.5 - d).clamp(0.0, 1.0);
            if ring <= 0.001 {
                continue;
            }
            let a = dy.atan2(dx) - angle;
            let norm = (a.rem_euclid(std::f32::consts::TAU)) / std::f32::consts::TAU;
            let idx = yy * w + xx;
            let mut px = blend_over(buf[idx], 148, 163, 184, ring * 0.35);
            if norm < 0.42 {
                let fade = 1.0 - (norm / 0.42) * 0.25;
                px = blend_over(px, 78, 178, 250, ring * fade);
            }
            buf[idx] = px;
        }
    }
}

/// Parses all official Skydive named colors (`black`, `blue`, `cyan`, `gray`, `green`, `orange`,
/// `primary`, `purple`, `red`, `secondary`, `white`, `yellow`) AND `#RRGGBB` / `#RRGGBBAA`.
pub fn parse_skydive_color(raw: Option<&str>, fallback: (u8, u8, u8, f32)) -> (u8, u8, u8, f32) {
    let Some(s) = raw.map(str::trim).filter(|x| !x.is_empty()) else {
        return fallback;
    };
    if let Some(hex) = s.strip_prefix('#') {
        if hex.len() == 6 {
            if let (Ok(r), Ok(g), Ok(b)) = (
                u8::from_str_radix(&hex[0..2], 16),
                u8::from_str_radix(&hex[2..4], 16),
                u8::from_str_radix(&hex[4..6], 16),
            ) {
                return (r, g, b, fallback.3);
            }
        } else if hex.len() == 8 {
            if let (Ok(r), Ok(g), Ok(b), Ok(a)) = (
                u8::from_str_radix(&hex[0..2], 16),
                u8::from_str_radix(&hex[2..4], 16),
                u8::from_str_radix(&hex[4..6], 16),
                u8::from_str_radix(&hex[6..8], 16),
            ) {
                return (r, g, b, a as f32 / 255.0);
            }
        }
    }
    match s.to_ascii_lowercase().as_str() {
        "black" => (18, 22, 28, fallback.3),
        "white" => (250, 252, 255, fallback.3),
        "red" | "coral" => (244, 63, 94, fallback.3),
        "orange" => (249, 115, 22, fallback.3),
        "yellow" | "amber" => (250, 204, 21, fallback.3),
        "green" => (16, 185, 129, fallback.3),
        "cyan" | "teal" => (34, 211, 238, fallback.3),
        "blue" | "primary" => (56, 189, 248, fallback.3),
        "purple" | "violet" => (168, 85, 247, fallback.3),
        "gray" | "grey" | "secondary" => (148, 163, 184, fallback.3),
        _ => fallback,
    }
}

pub fn measure_text_width(font: win32::HFONT, text: &str) -> i32 {
    if text.is_empty() {
        return 0;
    }
    unsafe {
        let hdc_screen = win32::GetDC(ptr::null_mut());
        let hdc_mem = win32::CreateCompatibleDC(hdc_screen);
        let old = win32::SelectObject(hdc_mem, font);
        let width = if let Some(cjk) = paired_cjk_for(font) {
            measure_dual_line_px(hdc_mem, font, cjk, text)
        } else {
            let mut r = win32::RECT::default();
            let wtext = win32::wide(text);
            win32::DrawTextW(
                hdc_mem,
                wtext.as_ptr(),
                -1,
                &mut r,
                win32::DT_CALCRECT | win32::DT_SINGLELINE | win32::DT_NOPREFIX,
            );
            (r.right - r.left).max(0)
        };
        win32::SelectObject(hdc_mem, old);
        win32::DeleteDC(hdc_mem);
        win32::ReleaseDC(ptr::null_mut(), hdc_screen);
        width
    }
}

pub fn measure_wrapped_text_height(font: win32::HFONT, text: &str, max_width_px: i32) -> i32 {
    if text.is_empty() || max_width_px <= 4 {
        return 0;
    }
    unsafe {
        let hdc_screen = win32::GetDC(ptr::null_mut());
        let hdc_mem = win32::CreateCompatibleDC(hdc_screen);
        let old = win32::SelectObject(hdc_mem, font);
        let height = if let Some(cjk) = paired_cjk_for(font) {
            let mut tm_lat = win32::TEXTMETRICW::default();
            let mut tm_cjk = win32::TEXTMETRICW::default();
            win32::SelectObject(hdc_mem, font);
            win32::GetTextMetricsW(hdc_mem, &mut tm_lat);
            win32::SelectObject(hdc_mem, cjk);
            win32::GetTextMetricsW(hdc_mem, &mut tm_cjk);
            let line_h = tm_lat.tmHeight.max(tm_cjk.tmHeight).max(14);
            let line_step = ((line_h as f32) * 1.18).round() as i32;
            let lines = wrap_dual_lines(hdc_mem, font, cjk, text, max_width_px);
            let n = lines.len().max(1) as i32;
            (line_h + (n - 1) * line_step).max(16)
        } else {
            let mut r = win32::RECT {
                left: 0,
                top: 0,
                right: max_width_px,
                bottom: 0,
            };
            let wtext = win32::wide(text);
            win32::DrawTextW(
                hdc_mem,
                wtext.as_ptr(),
                -1,
                &mut r,
                win32::DT_CALCRECT | win32::DT_WORDBREAK | win32::DT_NOPREFIX,
            );
            (r.bottom - r.top).max(16)
        };
        win32::SelectObject(hdc_mem, old);
        win32::DeleteDC(hdc_mem);
        win32::ReleaseDC(ptr::null_mut(), hdc_screen);
        height
    }
}

#[allow(clippy::too_many_arguments)]
pub fn blend_gdi_text(
    buf: &mut [u32],
    w: usize,
    h: usize,
    font: win32::HFONT,
    text: &str,
    rect: win32::RECT,
    fmt: win32::UINT,
    color: (u8, u8, u8),
) {
    blend_gdi_text_alpha(buf, w, h, font, text, rect, fmt, color, 1.0);
}

#[allow(clippy::too_many_arguments)]
pub fn blend_gdi_text_alpha(
    buf: &mut [u32],
    w: usize,
    h: usize,
    font: win32::HFONT,
    text: &str,
    rect: win32::RECT,
    fmt: win32::UINT,
    color: (u8, u8, u8),
    alpha: f32,
) {
    let rw = (rect.right - rect.left).max(0) as usize;
    let rh = (rect.bottom - rect.top).max(0) as usize;
    if rw == 0 || rh == 0 || text.is_empty() || alpha <= 0.01 {
        return;
    }
    unsafe {
        let hdc_screen = win32::GetDC(ptr::null_mut());
        let hdc_mem = win32::CreateCompatibleDC(hdc_screen);
        let mut bmi = win32::BITMAPINFO::default();
        bmi.bmiHeader.biSize = std::mem::size_of::<win32::BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = rw as i32;
        bmi.bmiHeader.biHeight = -(rh as i32);
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = win32::BI_RGB;

        let mut bits: *mut std::ffi::c_void = ptr::null_mut();
        let hbm = win32::CreateDIBSection(
            hdc_mem,
            &bmi,
            win32::DIB_RGB_COLORS,
            &mut bits,
            ptr::null_mut(),
            0,
        );
        if !hbm.is_null() && !bits.is_null() {
            ptr::write_bytes(bits as *mut u8, 0, rw * rh * 4);
            let old_bm = win32::SelectObject(hdc_mem, hbm);
            let old_fn = win32::SelectObject(hdc_mem, font);
            win32::SetBkMode(hdc_mem, win32::TRANSPARENT);
            win32::SetTextColor(hdc_mem, 0x00FF_FFFF);
            if let Some(cjk) = paired_cjk_for(font) {
                let mut tm_lat = win32::TEXTMETRICW::default();
                let mut tm_cjk = win32::TEXTMETRICW::default();
                win32::SelectObject(hdc_mem, font);
                win32::GetTextMetricsW(hdc_mem, &mut tm_lat);
                win32::SelectObject(hdc_mem, cjk);
                win32::GetTextMetricsW(hdc_mem, &mut tm_cjk);
                let line_h = tm_lat.tmHeight.max(tm_cjk.tmHeight).max(12);
                let is_wrap = (fmt & win32::DT_WORDBREAK) != 0 && (fmt & win32::DT_SINGLELINE) == 0;
                let is_center = (fmt & win32::DT_CENTER) != 0;
                let is_right = (fmt & win32::DT_RIGHT) != 0;
                let is_vcenter = (fmt & win32::DT_VCENTER) != 0;
                let is_ellipsis = (fmt & win32::DT_END_ELLIPSIS) != 0;

                if is_wrap {
                    let lines = wrap_dual_lines(hdc_mem, font, cjk, text, rw as i32);
                    let line_step = ((line_h as f32) * 1.18).round() as i32;
                    let mut y = 0i32;
                    for line in lines {
                        if y >= rh as i32 {
                            break;
                        }
                        let lw = measure_dual_line_px(hdc_mem, font, cjk, &line);
                        let x = if is_center {
                            ((rw as i32 - lw) / 2).max(0)
                        } else if is_right {
                            (rw as i32 - lw).max(0)
                        } else {
                            0
                        };
                        draw_dual_line(hdc_mem, font, cjk, &tm_lat, &tm_cjk, x, y, &line);
                        y += line_step;
                    }
                } else {
                    let line = if is_ellipsis {
                        truncate_dual_ellipsis(hdc_mem, font, cjk, text, rw as i32)
                    } else {
                        text.to_string()
                    };
                    let lw = measure_dual_line_px(hdc_mem, font, cjk, &line);
                    let x = if is_center {
                        ((rw as i32 - lw) / 2).max(0)
                    } else if is_right {
                        (rw as i32 - lw).max(0)
                    } else {
                        0
                    };
                    let y = if is_vcenter {
                        ((rh as i32 - line_h) / 2).max(0)
                    } else {
                        0
                    };
                    draw_dual_line(hdc_mem, font, cjk, &tm_lat, &tm_cjk, x, y, &line);
                }
            } else {
                let mut local_r = win32::RECT {
                    left: 0,
                    top: 0,
                    right: rw as i32,
                    bottom: rh as i32,
                };
                let wtext = win32::wide(text);
                win32::DrawTextW(hdc_mem, wtext.as_ptr(), -1, &mut local_r, fmt);
            }

            let mask = std::slice::from_raw_parts(bits as *const u32, rw * rh);
            for yy in 0..rh {
                let dy = rect.top + yy as i32;
                if dy < 0 || dy >= h as i32 {
                    continue;
                }
                for xx in 0..rw {
                    let dx = rect.left + xx as i32;
                    if dx < 0 || dx >= w as i32 {
                        continue;
                    }
                    let m = mask[yy * rw + xx];
                    let mr = (m >> 16) & 0xFF;
                    let mg = (m >> 8) & 0xFF;
                    let mb = m & 0xFF;
                    let cov = (mr.max(mg).max(mb) as f32 / 255.0) * alpha;
                    if cov > 0.01 {
                        let idx = dy as usize * w + dx as usize;
                        buf[idx] = blend_over(buf[idx], color.0, color.1, color.2, cov);
                    }
                }
            }
            win32::SelectObject(hdc_mem, old_fn);
            win32::SelectObject(hdc_mem, old_bm);
            win32::DeleteObject(hbm);
        }
        win32::DeleteDC(hdc_mem);
        win32::ReleaseDC(ptr::null_mut(), hdc_screen);
    }
}

pub fn present_layered_argb(
    hwnd: win32::HWND,
    win_x: i32,
    win_y: i32,
    win_w: i32,
    win_h: i32,
    canvas: &[u32],
) {
    if hwnd.is_null() || win_w <= 0 || win_h <= 0 || canvas.len() != (win_w as usize * win_h as usize) {
        return;
    }
    unsafe {
        let hdc_screen = win32::GetDC(ptr::null_mut());
        let hdc_mem = win32::CreateCompatibleDC(hdc_screen);
        let mut bmi = win32::BITMAPINFO::default();
        bmi.bmiHeader.biSize = std::mem::size_of::<win32::BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = win_w;
        bmi.bmiHeader.biHeight = -win_h;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = win32::BI_RGB;

        let mut bits: *mut std::ffi::c_void = ptr::null_mut();
        let hbm = win32::CreateDIBSection(
            hdc_mem,
            &bmi,
            win32::DIB_RGB_COLORS,
            &mut bits,
            ptr::null_mut(),
            0,
        );
        if !hbm.is_null() && !bits.is_null() {
            ptr::copy_nonoverlapping(canvas.as_ptr(), bits as *mut u32, canvas.len());
            let old = win32::SelectObject(hdc_mem, hbm);
            let pt_dst = win32::POINT { x: win_x, y: win_y };
            let sz = win32::SIZE { cx: win_w, cy: win_h };
            let pt_src = win32::POINT { x: 0, y: 0 };
            let blend = win32::BLENDFUNCTION {
                BlendOp: win32::AC_SRC_OVER,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: win32::AC_SRC_ALPHA,
            };
            win32::UpdateLayeredWindow(
                hwnd,
                hdc_screen,
                &pt_dst,
                &sz,
                hdc_mem,
                &pt_src,
                0,
                &blend,
                win32::ULW_ALPHA,
            );
            win32::SelectObject(hdc_mem, old);
            win32::DeleteObject(hbm);
        }
        win32::DeleteDC(hdc_mem);
        win32::ReleaseDC(ptr::null_mut(), hdc_screen);
    }
}

fn create_raw_font(face: &str, px_height: f32, weight: i32) -> win32::HFONT {
    let wface = win32::wide(face);
    unsafe {
        win32::CreateFontW(
            -(px_height.round() as i32),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            win32::DEFAULT_CHARSET,
            0,
            0,
            win32::ANTIALIASED_QUALITY,
            0,
            wface.as_ptr(),
        )
    }
}

fn create_cjk_companion_font(px_height: f32, weight: i32) -> win32::HFONT {
    let _ = ensure_apple_fonts_loaded();
    let info = FONT_SYSTEM.get().unwrap();
    // Optical harmonization: CJK ideographs match Apple SF Pro + PingFang proportion at ~0.95x
    let cjk_px = (px_height * 0.95).max(10.0);
    if weight >= win32::FW_BOLD {
        create_raw_font(info.cjk_regular, cjk_px, win32::FW_BOLD)
    } else if weight >= win32::FW_MEDIUM {
        if info.cjk_medium_uses_weight {
            create_raw_font(info.cjk_medium, cjk_px, weight)
        } else {
            create_raw_font(info.cjk_medium, cjk_px, win32::FW_NORMAL)
        }
    } else {
        create_raw_font(info.cjk_regular, cjk_px, win32::FW_NORMAL)
    }
}

/// Creates a Win32 font for single-HFONT native controls (EDIT / COMBOBOX / BUTTON)
/// using our resolved open-source Apple-like CJK typeface (PingFang SC / Noto Sans SC).
pub fn create_cjk_control_font(px_height: f32, weight: i32) -> win32::HFONT {
    let _ = ensure_apple_fonts_loaded();
    let info = FONT_SYSTEM.get().unwrap();
    if weight >= win32::FW_BOLD {
        create_raw_font(info.cjk_regular, px_height, win32::FW_BOLD)
    } else if weight >= win32::FW_MEDIUM {
        if info.cjk_medium_uses_weight {
            create_raw_font(info.cjk_medium, px_height, weight)
        } else {
            create_raw_font(info.cjk_medium, px_height, win32::FW_NORMAL)
        }
    } else {
        create_raw_font(info.cjk_regular, px_height, win32::FW_NORMAL)
    }
}

/// Creates an open-source Apple-like UI font:
/// - Sans (`"Inter"`, `"SF Pro"`, `"Segoe UI"`, `"sans"`): bundled Inter v4.1 + paired CJK (Noto Sans SC / PingFang SC)
/// - Mono (`"JetBrains Mono"`, `"SF Mono"`, `"Cascadia Mono"`, `"mono"`): bundled JetBrains Mono + paired CJK
pub fn create_ui_font(face: &str, px_height: f32, weight: i32) -> win32::HFONT {
    let _ = ensure_apple_fonts_loaded();
    let lower = face.trim().to_ascii_lowercase();
    let (primary, attach_cjk) = match lower.as_str() {
        "" | "sans" | "inter" | "sf pro" | "sf pro display" | "sf pro text" | "segoe ui" => {
            let h = if weight >= win32::FW_BOLD {
                create_raw_font("Inter", px_height, win32::FW_BOLD)
            } else if weight >= win32::FW_SEMIBOLD {
                create_raw_font("Inter SemiBold", px_height, win32::FW_NORMAL)
            } else if weight >= win32::FW_MEDIUM {
                create_raw_font("Inter Medium", px_height, win32::FW_NORMAL)
            } else {
                create_raw_font("Inter", px_height, win32::FW_NORMAL)
            };
            (h, true)
        }
        "mono" | "jetbrains mono" | "sf mono" | "cascadia mono" => {
            let h = if weight >= win32::FW_MEDIUM {
                create_raw_font("JetBrains Mono Medium", px_height, win32::FW_NORMAL)
            } else {
                create_raw_font("JetBrains Mono", px_height, win32::FW_NORMAL)
            };
            (h, true)
        }
        _ => (create_raw_font(face, px_height, weight), false),
    };

    if attach_cjk && !primary.is_null() {
        let cjk = create_cjk_companion_font(px_height, weight);
        if !cjk.is_null() {
            if let Ok(mut map) = paired_font_map().lock() {
                map.insert(primary as isize, cjk as isize);
            }
        }
    }
    primary
}

/// Deletes an HFONT created by `create_ui_font` along with its paired CJK HFONT.
pub fn delete_ui_font(font: win32::HFONT) {
    if font.is_null() {
        return;
    }
    let cjk = paired_font_map()
        .lock()
        .ok()
        .and_then(|mut m| m.remove(&(font as isize)))
        .map(|raw| raw as win32::HFONT);
    unsafe {
        if let Some(c) = cjk {
            if !c.is_null() {
                win32::DeleteObject(c);
            }
        }
        win32::DeleteObject(font);
    }
}

#[derive(Clone, Copy)]
pub enum ChimeKind {
    Start,
    Stop,
    Alert,
}

/// Plays a gentle synthesized soft bell chime in memory (non-blocking, zero external audio assets).
pub fn play_chime(kind: ChimeKind, enabled: bool) {
    if !enabled {
        return;
    }
    let wav = build_chime_wav(kind);
    std::thread::spawn(move || unsafe {
        // Keep buffer alive for playback (~260ms)
        let _ = win32::PlaySoundW(
            wav.as_ptr() as *const u16,
            ptr::null_mut(),
            win32::SND_MEMORY | win32::SND_ASYNC | win32::SND_NODEFAULT,
        );
        std::thread::sleep(std::time::Duration::from_millis(320));
    });
}

fn build_chime_wav(kind: ChimeKind) -> Vec<u8> {
    let sr = 22_050u32;
    let dur_ms = match kind {
        ChimeKind::Start => 200u32,
        ChimeKind::Stop => 180u32,
        ChimeKind::Alert => 240u32,
    };
    let n = (sr * dur_ms / 1000) as usize;
    let mut wav = Vec::with_capacity(44 + n * 2);
    let data_bytes = (n * 2) as u32;
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&sr.to_le_bytes());
    wav.extend_from_slice(&(sr * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());

    let (f0, f1) = match kind {
        ChimeKind::Start => (587.33f32, 880.0f32), // D5 -> A5 uplifting
        ChimeKind::Stop => (659.25f32, 440.0f32),  // E5 -> A4 soft resolve
        ChimeKind::Alert => (783.99f32, 523.25f32), // G5 -> C5 clear alert
    };
    for i in 0..n {
        let t = i as f32 / sr as f32;
        let p = i as f32 / n as f32;
        let freq = if p < 0.45 { f0 } else { f1 };
        let env = ((p * 22.0).min(1.0)) * (1.0 - p).powf(1.8);
        let sample = (std::f32::consts::TAU * freq * t).sin() * env * 0.18;
        let s16 = (sample * 32767.0).clamp(-32767.0, 32767.0) as i16;
        wav.extend_from_slice(&s16.to_le_bytes());
    }
    wav
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logo_loads_from_exe_and_keeps_shape() {
        for size in [29, 58] {
            let logo = LogoBitmap::load(size).expect("程序图标资源");
            assert_eq!(logo.pixels.len(), size * size);
            assert!(logo.pixels[0] >> 24 < 64, "圆角外应接近透明");
            assert_eq!(logo.pixels[size * size / 2 + size / 2] >> 24, 255);
        }
    }

    #[test]
    fn downscale_weights_color_by_alpha() {
        // 一半不透明红、一半全透明绿：颜色仍是红，透明度减半
        assert_eq!(downscale_argb(&[0xFFFF_0000, 0x0000_FF00, 0xFFFF_0000, 0x0000_FF00], 2, 1), [0x80FF_0000]);
    }

    #[test]
    fn bundled_apple_like_fonts_load_and_split_runs() {
        let cjk = ensure_apple_fonts_loaded();
        assert!(!cjk.is_empty());
        assert!(FONT_SYSTEM.get().unwrap().bundled_loaded >= 6);

        let f_reg = create_ui_font("Inter", 14.0, win32::FW_NORMAL);
        let f_semi = create_ui_font("Inter", 14.0, win32::FW_SEMIBOLD);
        let f_mono = create_ui_font("JetBrains Mono", 13.0, win32::FW_MEDIUM);
        assert_eq!(win32::resolved_font_face(f_reg), "Inter");
        assert_eq!(win32::resolved_font_face(f_semi), "Inter SemiBold");
        assert_eq!(win32::resolved_font_face(f_mono), "JetBrains Mono Medium");
        let cjk_pair = paired_cjk_for(f_semi).expect("paired CJK font");
        assert!(!win32::resolved_font_face(cjk_pair).is_empty());

        let runs = split_font_runs("Control computer · 输入或说出指令 (Tab)");
        assert_eq!(
            runs,
            vec![
                (true, "Control computer · "),
                (false, "输入或说出指令"),
                (true, " (Tab)"),
            ]
        );

        assert!(measure_text_width(f_semi, "放行继续 (Tab)") > 20);
        delete_ui_font(f_reg);
        delete_ui_font(f_semi);
        delete_ui_font(f_mono);
        assert!(paired_cjk_for(f_semi).is_none());
    }
}
