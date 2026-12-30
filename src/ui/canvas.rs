//! Official Skydive-aligned Interactive Canvas Window Tool (`CanvasWindowWindows` / `DesktopCanvasStore`).
//!
//! Supports `canvas` and `canvas.list` protocol commands as well as user interactive drawing:
//! - Creates floating `.skydivecanvas` windows visible in screen capture (`WDA_NONE`) so both
//!   the user and the Skydive model can collaborate visually.
//! - Supports drawing strokes, rects, circles, labels, clearing, and saving copies (`*.skydivecanvas` + `.png`)
//!   into `%APPDATA%\OpenMohangDive\canvases\`.

use crate::core::settings::app_data_dir;
use crate::core::logx;
use crate::media::capture;
use crate::platform::win32;
use crate::ui::render::{
    blend_gdi_text, create_ui_font, delete_ui_font, draw_circle_aa, draw_colored_shadow_pill,
    draw_glass_pill,
    draw_ring_aa, draw_segment_aa_alpha, draw_stroke_pill_only, parse_skydive_color,
    present_layered_argb,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::ptr;
use std::sync::{Arc, Mutex, OnceLock};
use uuid::Uuid;

static CANVAS_MGR: OnceLock<Arc<CanvasManager>> = OnceLock::new();

pub fn canvas_manager() -> Arc<CanvasManager> {
    CANVAS_MGR
        .get_or_init(|| Arc::new(CanvasManager::new()))
        .clone()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CanvasStroke {
    pub color: (u8, u8, u8),
    pub width: f32,
    pub points: Vec<(f32, f32)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CanvasShape {
    pub kind: String, // "rect" | "circle" | "label"
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: (u8, u8, u8),
    pub text: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CanvasDoc {
    pub id: String,
    pub title: String,
    pub width: i32,
    pub height: i32,
    pub x: i32,
    pub y: i32,
    pub background: String,
    pub miniaturized: bool,
    pub strokes: Vec<CanvasStroke>,
    pub shapes: Vec<CanvasShape>,
    #[serde(skip)]
    pub revision: u64,
    #[serde(skip)]
    pub hwnd_raw: isize,
}

pub struct CanvasManager {
    docs: Mutex<HashMap<String, CanvasDoc>>,
}

impl CanvasManager {
    fn new() -> Self {
        Self {
            docs: Mutex::new(HashMap::new()),
        }
    }

    /// Returns official Skydive `canvas.list` payload (`{"canvases": [...]}`).
    pub fn list_json(&self) -> Value {
        let items: Vec<Value> = self
            .docs
            .lock()
            .ok()
            .map(|m| {
                m.values()
                    .map(|c| {
                        json!({
                            "id": c.id,
                            "title": c.title,
                            "rect": [c.x, c.y, c.width, c.height],
                            "background": c.background,
                            "miniaturized": c.miniaturized,
                            "stroke_count": c.strokes.len(),
                            "shape_count": c.shapes.len(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        json!({ "canvases": items })
    }

    pub fn open_or_update(&self, id: Option<&str>, title: Option<&str>, width: i32, height: i32, bg: Option<&str>) -> CanvasDoc {
        let cid = id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("canvas_{}", &Uuid::new_v4().simple().to_string()[..6]));
        let mut spawn_needed = false;
        let doc = {
            let mut g = self.docs.lock().unwrap();
            let entry = g.entry(cid.clone()).or_insert_with(|| {
                spawn_needed = true;
                CanvasDoc {
                    id: cid.clone(),
                    title: title
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Skydive Canvas")
                        .to_string(),
                    width: width.clamp(360, 1200),
                    height: height.clamp(260, 900),
                    x: 120,
                    y: 120,
                    background: bg.unwrap_or("#141923").to_string(),
                    miniaturized: false,
                    strokes: Vec::new(),
                    shapes: Vec::new(),
                    revision: 1,
                    hwnd_raw: 0,
                }
            });
            if let Some(t) = title.map(str::trim).filter(|s| !s.is_empty()) {
                entry.title = t.to_string();
            }
            if let Some(b) = bg.map(str::trim).filter(|s| !s.is_empty()) {
                entry.background = b.to_string();
            }
            entry.revision = entry.revision.wrapping_add(1);
            entry.clone()
        };
        if spawn_needed {
            let cid_clone = doc.id.clone();
            let _ = std::thread::Builder::new()
                .name(format!("canvas-{}", cid_clone))
                .spawn(move || run_canvas_window(cid_clone));
        }
        doc
    }

    pub fn apply_canvas_command(&self, cmd: &Value) -> Value {
        let action = cmd
            .get("action")
            .or_else(|| cmd.get("op"))
            .and_then(|v| v.as_str())
            .unwrap_or("open");
        let id = cmd.get("id").or_else(|| cmd.get("canvas_id")).and_then(|v| v.as_str());
        let title = cmd.get("title").and_then(|v| v.as_str());
        let w = cmd.get("width").and_then(|v| v.as_i64()).unwrap_or(620) as i32;
        let h = cmd.get("height").and_then(|v| v.as_i64()).unwrap_or(440) as i32;
        let bg = cmd.get("background").and_then(|v| v.as_str());

        if action == "close" {
            if let Some(cid) = id {
                self.close_canvas(cid);
                return json!({ "closed": cid });
            }
        }
        if action == "clear" {
            if let Some(cid) = id {
                self.clear_canvas(cid);
                return json!({ "cleared": cid });
            }
        }
        let doc = self.open_or_update(id, title, w, h, bg);
        // Optional inline label or stroke
        if let Some(txt) = cmd.get("text").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
            let x = cmd.get("x").and_then(|v| v.as_f64()).unwrap_or(40.0) as f32;
            let y = cmd.get("y").and_then(|v| v.as_f64()).unwrap_or(72.0) as f32;
            let col = parse_skydive_color(cmd.get("color").and_then(|v| v.as_str()), (241, 245, 249, 1.0));
            if let Ok(mut g) = self.docs.lock() {
                if let Some(d) = g.get_mut(&doc.id) {
                    d.shapes.push(CanvasShape {
                        kind: "label".to_string(),
                        x,
                        y,
                        w: 480.0,
                        h: 32.0,
                        color: (col.0, col.1, col.2),
                        text: Some(txt.trim().to_string()),
                    });
                    d.revision = d.revision.wrapping_add(1);
                }
            }
        }
        json!({ "id": doc.id, "title": doc.title, "rect": [doc.x, doc.y, doc.width, doc.height] })
    }

    pub fn clear_canvas(&self, id: &str) -> bool {
        if let Ok(mut g) = self.docs.lock() {
            if let Some(d) = g.get_mut(id) {
                d.strokes.clear();
                d.shapes.clear();
                d.revision = d.revision.wrapping_add(1);
                return true;
            }
        }
        false
    }

    pub fn close_canvas(&self, id: &str) -> bool {
        let hwnd = {
            let mut g = self.docs.lock().unwrap();
            g.remove(id).map(|d| d.hwnd_raw)
        };
        if let Some(raw) = hwnd {
            if raw != 0 {
                unsafe {
                    win32::PostMessageW(raw as win32::HWND, win32::WM_CLOSE, 0, 0);
                }
            }
            return true;
        }
        false
    }

    pub fn save_canvas_copy(&self, id: &str) -> Result<String, String> {
        let doc = self
            .docs
            .lock()
            .unwrap()
            .get(id)
            .cloned()
            .ok_or_else(|| format!("Canvas not found: {}", id))?;
        let dir = app_data_dir().join("canvases");
        fs::create_dir_all(&dir).map_err(|e| format!("Failed creating canvases dir: {}", e))?;
        let file = dir.join(format!("{}.skydivecanvas", doc.id));
        let json_str = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
        fs::write(&file, json_str).map_err(|e| e.to_string())?;
        logx::info("CANVAS", &format!("Saved canvas -> {}", file.display()));
        Ok(file.to_string_lossy().to_string())
    }
}

const CANVAS_HEADER_H: f32 = 42.0;
const CANVAS_TIMER_ID: usize = 77;

#[derive(Clone, Copy, PartialEq, Eq)]
enum CanvasHit {
    None,
    Drag,
    Save,
    Clear,
    Close,
    Board,
}

struct CanvasWinState {
    id: String,
    hwnd: win32::HWND,
    win_x: i32,
    win_y: i32,
    win_w: i32,
    win_h: i32,
    hover: CanvasHit,
    dragging: bool,
    drawing: bool,
    drag_cursor: win32::POINT,
    drag_win: win32::POINT,
    last_rev: u64,
    saved_flash: u32,
    font_title: win32::HFONT,
    font_btn: win32::HFONT,
    font_label: win32::HFONT,
    buf: Vec<u32>,
}

impl CanvasWinState {
    fn hit_test(&self, x: f32, y: f32) -> CanvasHit {
        let w = self.win_w as f32;
        if y <= CANVAS_HEADER_H + 6.0 {
            if x >= w - 36.0 && x <= w - 12.0 && y >= 10.0 && y <= 34.0 {
                return CanvasHit::Close;
            }
            if x >= w - 104.0 && x <= w - 44.0 && y >= 10.0 && y <= 34.0 {
                return CanvasHit::Clear;
            }
            if x >= w - 178.0 && x <= w - 110.0 && y >= 10.0 && y <= 34.0 {
                return CanvasHit::Save;
            }
            return CanvasHit::Drag;
        }
        if x >= 10.0 && x <= w - 10.0 && y > CANVAS_HEADER_H + 6.0 && y <= self.win_h as f32 - 10.0 {
            return CanvasHit::Board;
        }
        CanvasHit::None
    }

    fn render(&mut self) {
        let doc_opt = canvas_manager().docs.lock().ok().and_then(|m| m.get(&self.id).cloned());
        let Some(doc) = doc_opt else {
            return;
        };
        let w = self.win_w as usize;
        let h = self.win_h as usize;
        if self.buf.len() != w * h {
            self.buf.resize(w * h, 0);
        } else {
            self.buf.fill(0);
        }

        let bg = parse_skydive_color(Some(&doc.background), (20, 25, 35, 0.98));
        draw_colored_shadow_pill(&mut self.buf, w, h, 8.0, 8.0, (w - 16) as f32, (h - 16) as f32, 16.0, 4.0, 8.0, (4, 8, 16), 0.38);
        draw_glass_pill(
            &mut self.buf,
            w,
            h,
            8.0,
            8.0,
            (w - 16) as f32,
            (h - 16) as f32,
            16.0,
            (bg.0.saturating_add(8), bg.1.saturating_add(10), bg.2.saturating_add(14)),
            (bg.0, bg.1, bg.2),
            0.98,
            (72, 86, 112),
            1.2,
            Some((186, 214, 248)),
        );

        // Header divider
        draw_segment_aa_alpha(&mut self.buf, w, h, 10.0, CANVAS_HEADER_H + 6.0, (w - 10) as f32, CANVAS_HEADER_H + 6.0, 1.0, (66, 78, 102), 0.7);
        blend_gdi_text(
            &mut self.buf,
            w,
            h,
            self.font_title,
            &format!("{}  ·  .skydivecanvas", doc.title),
            win32::RECT { left: 22, top: 12, right: (w as i32) - 186, bottom: 42 },
            win32::DT_LEFT | win32::DT_VCENTER | win32::DT_SINGLELINE | win32::DT_END_ELLIPSIS | win32::DT_NOPREFIX,
            (241, 245, 249),
        );

        // Header buttons: Save, Clear, Close
        let fw = w as f32;
        let save_bg = if self.saved_flash > 0 { (16, 185, 129) } else if self.hover == CanvasHit::Save { (56, 189, 248) } else { (36, 46, 66) };
        draw_glass_pill(&mut self.buf, w, h, fw - 178.0, 14.0, 66.0, 24.0, 8.0, save_bg, save_bg, 0.96, (82, 102, 134), 0.8, None);
        blend_gdi_text(
            &mut self.buf, w, h, self.font_btn,
            if self.saved_flash > 0 { "已保存" } else { "保存" },
            win32::RECT { left: (fw - 178.0) as i32, top: 14, right: (fw - 112.0) as i32, bottom: 38 },
            win32::DT_CENTER | win32::DT_VCENTER | win32::DT_SINGLELINE | win32::DT_NOPREFIX,
            (241, 245, 249),
        );

        let clr_bg = if self.hover == CanvasHit::Clear { (58, 68, 90) } else { (36, 46, 66) };
        draw_glass_pill(&mut self.buf, w, h, fw - 104.0, 14.0, 56.0, 24.0, 8.0, clr_bg, clr_bg, 0.96, (82, 102, 134), 0.8, None);
        blend_gdi_text(
            &mut self.buf, w, h, self.font_btn, "清空",
            win32::RECT { left: (fw - 104.0) as i32, top: 14, right: (fw - 48.0) as i32, bottom: 38 },
            win32::DT_CENTER | win32::DT_VCENTER | win32::DT_SINGLELINE | win32::DT_NOPREFIX,
            (203, 213, 225),
        );

        let cls_bg = if self.hover == CanvasHit::Close { (225, 29, 72) } else { (44, 52, 70) };
        draw_circle_aa(&mut self.buf, w, h, fw - 26.0, 26.0, 11.0, cls_bg.0, cls_bg.1, cls_bg.2, 0.96);
        draw_segment_aa_alpha(&mut self.buf, w, h, fw - 30.0, 22.0, fw - 22.0, 30.0, 1.5, (241, 245, 249), 1.0);
        draw_segment_aa_alpha(&mut self.buf, w, h, fw - 22.0, 22.0, fw - 30.0, 30.0, 1.5, (241, 245, 249), 1.0);

        // Subtle grid dots on canvas board
        let mut gy = CANVAS_HEADER_H as usize + 24;
        while gy < h - 18 {
            let mut gx = 26usize;
            while gx < w - 18 {
                let idx = gy * w + gx;
                self.buf[idx] = crate::ui::render::blend_over(self.buf[idx], 148, 163, 184, 0.22);
                gx += 24;
            }
            gy += 24;
        }

        // Shapes
        for sh in &doc.shapes {
            match sh.kind.as_str() {
                "rect" => draw_stroke_pill_only(&mut self.buf, w, h, sh.x, sh.y, sh.w, sh.h, 6.0, sh.color, 2.2, 0.95),
                "circle" => draw_ring_aa(&mut self.buf, w, h, sh.x, sh.y, sh.w.max(4.0), 2.2, sh.color, 0.95),
                "label" => {
                    if let Some(ref t) = sh.text {
                        blend_gdi_text(
                            &mut self.buf, w, h, self.font_label, t,
                            win32::RECT { left: sh.x as i32, top: sh.y as i32, right: (sh.x + sh.w) as i32, bottom: (sh.y + sh.h) as i32 },
                            win32::DT_LEFT | win32::DT_VCENTER | win32::DT_SINGLELINE | win32::DT_NOPREFIX,
                            sh.color,
                        );
                    }
                }
                _ => {}
            }
        }

        // Strokes
        for st in &doc.strokes {
            for seg in st.points.windows(2) {
                draw_segment_aa_alpha(&mut self.buf, w, h, seg[0].0, seg[0].1, seg[1].0, seg[1].1, st.width, st.color, 0.96);
            }
        }

        present_layered_argb(self.hwnd, self.win_x, self.win_y, self.win_w, self.win_h, &self.buf);
        self.last_rev = doc.revision;
    }
}

fn run_canvas_window(id: String) {
    unsafe {
        let doc = match canvas_manager().docs.lock().ok().and_then(|m| m.get(&id).cloned()) {
            Some(d) => d,
            None => return,
        };
        let hinst = win32::GetModuleHandleW(ptr::null());
        let cls = win32::wide("OpenMohangDiveCanvasWindow");
        let wc = win32::WNDCLASSEXW {
            cbSize: std::mem::size_of::<win32::WNDCLASSEXW>() as u32,
            style: win32::CS_DBLCLKS,
            lpfnWndProc: Some(canvas_wnd_proc),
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

        let wtitle = win32::wide(&format!("{} — OpenMohangDive Canvas", doc.title));
        let hwnd = win32::CreateWindowExW(
            win32::WS_EX_LAYERED | win32::WS_EX_TOPMOST,
            cls.as_ptr(),
            wtitle.as_ptr(),
            win32::WS_POPUP | win32::WS_VISIBLE,
            doc.x,
            doc.y,
            doc.width,
            doc.height,
            ptr::null_mut(),
            ptr::null_mut(),
            hinst,
            ptr::null_mut(),
        );
        if hwnd.is_null() {
            return;
        }
        // Official Skydive: Canvas windows remain visible in capture (`WDA_NONE`)!
        win32::SetWindowDisplayAffinity(hwnd, win32::WDA_NONE);
        if let Ok(mut g) = canvas_manager().docs.lock() {
            if let Some(d) = g.get_mut(&id) {
                d.hwnd_raw = hwnd as isize;
            }
        }

        let mut st = Box::new(CanvasWinState {
            id: id.clone(),
            hwnd,
            win_x: doc.x,
            win_y: doc.y,
            win_w: doc.width,
            win_h: doc.height,
            hover: CanvasHit::None,
            dragging: false,
            drawing: false,
            drag_cursor: win32::POINT::default(),
            drag_win: win32::POINT::default(),
            last_rev: 0,
            saved_flash: 0,
            font_title: create_ui_font("Inter", 14.0, win32::FW_SEMIBOLD),
            font_btn: create_ui_font("Inter", 12.0, win32::FW_SEMIBOLD),
            font_label: create_ui_font("Inter", 16.0, win32::FW_NORMAL),
            buf: Vec::new(),
        });
        st.render();
        let raw_ptr = Box::into_raw(st);
        win32::SetWindowLongPtrW(hwnd, win32::GWLP_USERDATA, raw_ptr as isize);
        win32::SetTimer(hwnd, CANVAS_TIMER_ID, 60, ptr::null());
        win32::ShowWindow(hwnd, win32::SW_SHOW);

        let mut msg = win32::MSG::default();
        while win32::GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            win32::TranslateMessage(&msg);
            win32::DispatchMessageW(&msg);
        }

        if let Ok(mut g) = canvas_manager().docs.lock() {
            g.remove(&id);
        }
        let end_ptr = win32::GetWindowLongPtrW(hwnd, win32::GWLP_USERDATA) as *mut CanvasWinState;
        if !end_ptr.is_null() {
            let s = Box::from_raw(end_ptr);
            delete_ui_font(s.font_title);
            delete_ui_font(s.font_btn);
            delete_ui_font(s.font_label);
            win32::SetWindowLongPtrW(hwnd, win32::GWLP_USERDATA, 0);
        }
    }
}

unsafe extern "system" fn canvas_wnd_proc(
    hwnd: win32::HWND,
    msg: win32::UINT,
    wparam: win32::WPARAM,
    lparam: win32::LPARAM,
) -> win32::LRESULT {
    let ptr = win32::GetWindowLongPtrW(hwnd, win32::GWLP_USERDATA) as *mut CanvasWinState;
    if ptr.is_null() {
        return win32::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *ptr;
    match msg {
        win32::WM_TIMER if wparam == CANVAS_TIMER_ID => {
            let rev = canvas_manager()
                .docs
                .lock()
                .ok()
                .and_then(|m| m.get(&st.id).map(|d| d.revision))
                .unwrap_or(st.last_rev);
            let flash_changed = if st.saved_flash > 0 {
                st.saved_flash -= 1;
                st.saved_flash == 0
            } else {
                false
            };
            if rev != st.last_rev || flash_changed {
                st.render();
            }
            return 0;
        }
        win32::WM_MOUSEMOVE => {
            let x = (lparam & 0xFFFF) as i16 as f32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as f32;
            if st.dragging {
                let mut pt = win32::POINT::default();
                win32::GetCursorPos(&mut pt);
                st.win_x = st.drag_win.x + (pt.x - st.drag_cursor.x);
                st.win_y = st.drag_win.y + (pt.y - st.drag_cursor.y);
                win32::SetWindowPos(hwnd, win32::HWND_TOPMOST, st.win_x, st.win_y, 0, 0, win32::SWP_NOSIZE | win32::SWP_NOACTIVATE);
                if let Ok(mut g) = canvas_manager().docs.lock() {
                    if let Some(d) = g.get_mut(&st.id) {
                        d.x = st.win_x;
                        d.y = st.win_y;
                    }
                }
                return 0;
            }
            if st.drawing {
                if let Ok(mut g) = canvas_manager().docs.lock() {
                    if let Some(d) = g.get_mut(&st.id) {
                        if let Some(last) = d.strokes.last_mut() {
                            last.points.push((x, y));
                            d.revision = d.revision.wrapping_add(1);
                        }
                    }
                }
                st.render();
                return 0;
            }
            let hit = st.hit_test(x, y);
            if hit != st.hover {
                st.hover = hit;
                st.render();
            }
            return 0;
        }
        win32::WM_LBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as i16 as f32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as f32;
            match st.hit_test(x, y) {
                CanvasHit::Close => {
                    win32::PostMessageW(hwnd, win32::WM_CLOSE, 0, 0);
                }
                CanvasHit::Clear => {
                    canvas_manager().clear_canvas(&st.id);
                    st.render();
                }
                CanvasHit::Save => {
                    let _ = canvas_manager().save_canvas_copy(&st.id);
                    let png_path = app_data_dir()
                        .join("canvases")
                        .join(format!("{}.png", st.id));
                    let _ = capture::save_bgra_composited_png(
                        &png_path.to_string_lossy(),
                        &st.buf,
                        st.win_w as usize,
                        st.win_h as usize,
                        (20, 25, 35),
                    );
                    st.saved_flash = 25;
                    st.render();
                }
                CanvasHit::Drag => {
                    st.dragging = true;
                    win32::GetCursorPos(&mut st.drag_cursor);
                    st.drag_win = win32::POINT { x: st.win_x, y: st.win_y };
                    win32::SetCapture(hwnd);
                }
                CanvasHit::Board => {
                    st.drawing = true;
                    if let Ok(mut g) = canvas_manager().docs.lock() {
                        if let Some(d) = g.get_mut(&st.id) {
                            d.strokes.push(CanvasStroke {
                                color: (56, 189, 248),
                                width: 3.0,
                                points: vec![(x, y), (x + 0.5, y + 0.5)],
                            });
                            d.revision = d.revision.wrapping_add(1);
                        }
                    }
                    win32::SetCapture(hwnd);
                    st.render();
                }
                CanvasHit::None => {}
            }
            return 0;
        }
        win32::WM_LBUTTONUP => {
            if st.dragging || st.drawing {
                st.dragging = false;
                st.drawing = false;
                win32::ReleaseCapture();
            }
            return 0;
        }
        win32::WM_CLOSE => {
            win32::KillTimer(hwnd, CANVAS_TIMER_ID);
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
