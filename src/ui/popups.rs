//! Native Win32 popup dialogs matching official `Skydive.exe` (`TaskNotes.xaml` & `Feedback.xaml`):
//! - `open_task_notes_window`: Keep-on-top Task Notes & Local VFS Memory viewer/editor with
//!   high-risk confirmation before resetting memory (`confirmingMemoryReset`).
//! - `open_feedback_window`: Session diagnostics & Feedback submission window with recent session
//!   dropdown, copyable Session ID, Worked Well / Needs Improvement toggle, and local archive.

use crate::core::settings::SharedAppState;
use crate::core::safety::{
    make_review_id, AuditDecision, AuditSource, PendingReview, RiskLevel,
};
use crate::platform::win32;
use crate::ui::render::{create_cjk_control_font, create_ui_font, delete_ui_font};
use std::ptr;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static NOTES_HWND: AtomicIsize = AtomicIsize::new(0);
static FEEDBACK_HWND: AtomicIsize = AtomicIsize::new(0);

pub fn is_popup_hwnd(hwnd: win32::HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    let h = hwnd as isize;
    let n = NOTES_HWND.load(Ordering::Acquire);
    let f = FEEDBACK_HWND.load(Ordering::Acquire);
    (n != 0 && h == n) || (f != 0 && h == f)
}

// ============================================================================
// 1. Task Notes & VFS Memory Popup (`TaskNotes.xaml` parity)
// ============================================================================

const ID_NOTES_PIN: usize = 2001;
const ID_NOTES_COMBO: usize = 2002;
const ID_NOTES_EDIT: usize = 2003;
const ID_NOTES_SAVE: usize = 2004;
const ID_NOTES_REFRESH: usize = 2005;
const ID_NOTES_RESET: usize = 2006;
const ID_NOTES_STATUS: usize = 2007;

struct NotesState {
    shared: Arc<SharedAppState>,
    hwnd: win32::HWND,
    combo_hwnd: win32::HWND,
    edit_hwnd: win32::HWND,
    pin_hwnd: win32::HWND,
    status_hwnd: win32::HWND,
    files: Vec<String>,
    current_path: Option<String>,
    font_ui: win32::HFONT,
    font_mono: win32::HFONT,
    bg_brush: win32::HBRUSH,
}

impl NotesState {
    fn reload_files(&mut self) {
        let list: Vec<String> = self
            .shared
            .vfs
            .lock()
            .map(|v| v.list_files(None).into_iter().map(|m| m.path).collect())
            .unwrap_or_default();
        self.files = list;
        unsafe {
            win32::SendMessageW(self.combo_hwnd, win32::CB_RESETCONTENT, 0, 0);
            for path in &self.files {
                let w = win32::wide(path);
                win32::SendMessageW(self.combo_hwnd, win32::CB_ADDSTRING, 0, w.as_ptr() as isize);
            }
            let sel = self
                .current_path
                .as_ref()
                .and_then(|cur| self.files.iter().position(|p| p == cur))
                .unwrap_or(0);
            if !self.files.is_empty() {
                win32::SendMessageW(self.combo_hwnd, win32::CB_SETCURSEL, sel, 0);
                let chosen = self.files[sel].clone();
                self.load_path(&chosen);
            } else {
                self.current_path = None;
                let empty = win32::wide("");
                win32::SetWindowTextW(self.edit_hwnd, empty.as_ptr());
            }
        }
    }

    fn load_path(&mut self, path: &str) {
        self.current_path = Some(path.to_string());
        let body = self
            .shared
            .vfs
            .lock()
            .ok()
            .and_then(|v| v.read_file(path).ok())
            .map(|e| e.contents.replace('\n', "\r\n"))
            .unwrap_or_default();
        unsafe {
            let w = win32::wide(&body);
            win32::SetWindowTextW(self.edit_hwnd, w.as_ptr());
            let st = win32::wide(&format!("VFS 文件: {}", path));
            win32::SetWindowTextW(self.status_hwnd, st.as_ptr());
        }
    }

    fn save_current(&mut self) {
        let Some(ref path) = self.current_path else {
            return;
        };
        let mut buf = vec![0u16; 65536];
        let n = unsafe { win32::GetWindowTextW(self.edit_hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        let text = if n > 0 {
            String::from_utf16_lossy(&buf[..n as usize]).replace("\r\n", "\n")
        } else {
            String::new()
        };
        let res = self.shared.vfs.lock().unwrap().write_file(path, text);
        let msg = match res {
            Ok(f) => format!("✓ 已保存 {} ({} bytes)", f.path, f.contents.len()),
            Err(e) => format!("保存失败: {}", e),
        };
        unsafe {
            let w = win32::wide(&msg);
            win32::SetWindowTextW(self.status_hwnd, w.as_ptr());
        }
    }

    fn request_reset_memory(&self) {
        let shared = self.shared.clone();
        let hwnd_raw = self.hwnd as isize;
        std::thread::spawn(move || {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let rev = PendingReview {
                id: make_review_id("mem_reset"),
                source: AuditSource::LocalGuard,
                risk_level: RiskLevel::High,
                title: "高危操作确认 · 清空全部任务记忆与笔记".to_string(),
                action_label: "重置本地 VFS 记忆".to_string(),
                detail: "该操作将清空 memory.md 及全部 task*/notes.md 任务笔记（保留 preferences.md），且无法撤销。".to_string(),
                command_preview: "vfs.reset_memory()".to_string(),
                target_frame_xy: None,
                target_screen_xy: None,
                countdown_ms: None,
                require_explicit: true,
                allow_label: "确认清空 (Tab)".to_string(),
                deny_label: "取消 (Esc)".to_string(),
                alternative_label: None,
                created_unix: now,
            };
            let dec = shared
                .reviews
                .request_blocking(rev, Duration::from_secs(60), || false);
            if dec == AuditDecision::ApprovedOnce || dec == AuditDecision::ApprovedSession {
                if let Ok(mut vfs) = shared.vfs.lock() {
                    let _ = vfs.reset_memory();
                }
                if hwnd_raw != 0 {
                    unsafe {
                        win32::PostMessageW(
                            hwnd_raw as win32::HWND,
                            win32::WM_COMMAND,
                            ID_NOTES_REFRESH,
                            0,
                        );
                    }
                }
            }
        });
    }
}

pub fn open_task_notes_window(shared: Arc<SharedAppState>) {
    let existing = NOTES_HWND.load(Ordering::Acquire);
    if existing != 0 {
        unsafe {
            let hw = existing as win32::HWND;
            win32::ShowWindow(hw, win32::SW_RESTORE);
            let _ = win32::SetForegroundWindow(hw);
        }
        return;
    }
    let _ = std::thread::Builder::new()
        .name("openmohangdive-task-notes".to_string())
        .spawn(move || run_task_notes_loop(shared));
}

fn run_task_notes_loop(shared: Arc<SharedAppState>) {
    unsafe {
        let hinst = win32::GetModuleHandleW(ptr::null());
        let cls = win32::wide("OpenMohangDiveTaskNotesWindow");
        let wc = win32::WNDCLASSEXW {
            cbSize: std::mem::size_of::<win32::WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(notes_wnd_proc),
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

        let w = 560;
        let h = 470;
        let scr_w = win32::GetSystemMetrics(win32::SM_CXSCREEN).max(800);
        let scr_h = win32::GetSystemMetrics(win32::SM_CYSCREEN).max(600);
        let title = win32::wide("OpenMohangDive · 任务笔记与 VFS 记忆 (Task Notes)");
        let hwnd = win32::CreateWindowExW(
            win32::WS_EX_TOPMOST,
            cls.as_ptr(),
            title.as_ptr(),
            win32::WS_OVERLAPPEDWINDOW | win32::WS_VISIBLE,
            ((scr_w - w) / 2).max(20),
            ((scr_h - h) / 2).max(20),
            w,
            h,
            ptr::null_mut(),
            ptr::null_mut(),
            hinst,
            ptr::null_mut(),
        );
        if hwnd.is_null() {
            return;
        }
        NOTES_HWND.store(hwnd as isize, Ordering::Release);

        let font_ui = create_cjk_control_font(14.0, win32::FW_NORMAL);
        let font_mono = create_ui_font("JetBrains Mono", 13.5, win32::FW_NORMAL);
        let bg_brush = win32::CreateSolidBrush(0x001E_1814);

        let mk = |c: &str, text: &str, style: u32, x: i32, y: i32, cw: i32, ch: i32, id: usize| {
            let wc = win32::wide(c);
            let wt = win32::wide(text);
            let child = win32::CreateWindowExW(
                0,
                wc.as_ptr(),
                wt.as_ptr(),
                win32::WS_CHILD | win32::WS_VISIBLE | style,
                x,
                y,
                cw,
                ch,
                hwnd,
                id as win32::HMENU,
                hinst,
                ptr::null_mut(),
            );
            win32::use_classic_theme(child);
            win32::SendMessageW(child, win32::WM_SETFONT, font_ui as usize, 1);
            child
        };

        let combo_hwnd = mk(
            "COMBOBOX",
            "",
            win32::CBS_DROPDOWNLIST | win32::CBS_HASSTRINGS | win32::WS_VSCROLL | win32::WS_TABSTOP,
            16,
            14,
            320,
            240,
            ID_NOTES_COMBO,
        );
        let pin_hwnd = mk(
            "BUTTON",
            "窗口置顶",
            win32::BS_AUTOCHECKBOX | win32::WS_TABSTOP,
            350,
            16,
            88,
            24,
            ID_NOTES_PIN,
        );
        win32::SendMessageW(pin_hwnd, win32::BM_SETCHECK, win32::BST_CHECKED, 0);
        let _refresh_btn = mk("BUTTON", "刷新", win32::BS_PUSHBUTTON, 448, 13, 84, 28, ID_NOTES_REFRESH);

        let edit_hwnd = mk(
            "EDIT",
            "",
            win32::ES_MULTILINE
                | win32::ES_AUTOVSCROLL
                | win32::ES_WANTRETURN
                | win32::WS_VSCROLL
                | win32::WS_BORDER
                | win32::WS_TABSTOP,
            16,
            52,
            516,
            322,
            ID_NOTES_EDIT,
        );
        win32::SendMessageW(edit_hwnd, win32::WM_SETFONT, font_mono as usize, 1);

        let status_hwnd = mk("STATIC", "VFS 就绪", 0, 16, 388, 290, 24, ID_NOTES_STATUS);
        let _reset_btn = mk("BUTTON", "清空记忆…", win32::BS_PUSHBUTTON, 326, 384, 96, 30, ID_NOTES_RESET);
        let _save_btn = mk("BUTTON", "保存修改", win32::BS_PUSHBUTTON, 434, 384, 98, 30, ID_NOTES_SAVE);

        let mut st = Box::new(NotesState {
            shared,
            hwnd,
            combo_hwnd,
            edit_hwnd,
            pin_hwnd,
            status_hwnd,
            files: Vec::new(),
            current_path: None,
            font_ui,
            font_mono,
            bg_brush,
        });
        st.reload_files();
        let raw_ptr = Box::into_raw(st);
        win32::SetWindowLongPtrW(hwnd, win32::GWLP_USERDATA, raw_ptr as isize);
        win32::ShowWindow(hwnd, win32::SW_SHOW);

        let mut msg = win32::MSG::default();
        while win32::GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            win32::TranslateMessage(&msg);
            win32::DispatchMessageW(&msg);
        }

        NOTES_HWND.store(0, Ordering::Release);
        let end = win32::GetWindowLongPtrW(hwnd, win32::GWLP_USERDATA) as *mut NotesState;
        if !end.is_null() {
            let s = Box::from_raw(end);
            delete_ui_font(s.font_ui);
            delete_ui_font(s.font_mono);
            win32::DeleteObject(s.bg_brush);
            win32::SetWindowLongPtrW(hwnd, win32::GWLP_USERDATA, 0);
        }
    }
}

unsafe extern "system" fn notes_wnd_proc(
    hwnd: win32::HWND,
    msg: win32::UINT,
    wparam: win32::WPARAM,
    lparam: win32::LPARAM,
) -> win32::LRESULT {
    let ptr = win32::GetWindowLongPtrW(hwnd, win32::GWLP_USERDATA) as *mut NotesState;
    if ptr.is_null() {
        return win32::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *ptr;
    match msg {
        win32::WM_PAINT => {
            let mut ps = std::mem::zeroed::<win32::PAINTSTRUCT>();
            let hdc = win32::BeginPaint(hwnd, &mut ps);
            let mut rc = win32::RECT::default();
            win32::GetClientRect(hwnd, &mut rc);
            win32::FillRect(hdc, &rc, st.bg_brush);
            win32::EndPaint(hwnd, &ps);
            return 0;
        }
        win32::WM_CTLCOLORSTATIC | win32::WM_CTLCOLORBTN => {
            let hdc = wparam as win32::HDC;
            win32::SetTextColor(hdc, 0x00F1_E8E0);
            win32::SetBkColor(hdc, 0x001E_1814);
            return st.bg_brush as isize;
        }
        win32::WM_SIZE => {
            let mut rc = win32::RECT::default();
            win32::GetClientRect(hwnd, &mut rc);
            let cw = (rc.right - rc.left).max(380);
            let ch = (rc.bottom - rc.top).max(260);
            win32::MoveWindow(st.edit_hwnd, 16, 52, cw - 32, ch - 110, 1);
            win32::MoveWindow(st.status_hwnd, 16, ch - 44, (cw - 240).max(100), 24, 1);
            return 0;
        }
        win32::WM_COMMAND => {
            let id = wparam & 0xFFFF;
            let code = ((wparam >> 16) & 0xFFFF) as u16;
            match id {
                ID_NOTES_COMBO if code == win32::CBN_SELCHANGE => {
                    let idx = win32::SendMessageW(st.combo_hwnd, win32::CB_GETCURSEL, 0, 0);
                    if idx >= 0 && (idx as usize) < st.files.len() {
                        let p = st.files[idx as usize].clone();
                        st.load_path(&p);
                    }
                }
                ID_NOTES_PIN => {
                    let checked = win32::SendMessageW(st.pin_hwnd, win32::BM_GETCHECK, 0, 0) as usize
                        == win32::BST_CHECKED;
                    let after = if checked {
                        win32::HWND_TOPMOST
                    } else {
                        win32::HWND_NOTOPMOST
                    };
                    win32::SetWindowPos(
                        hwnd,
                        after,
                        0,
                        0,
                        0,
                        0,
                        win32::SWP_NOMOVE | win32::SWP_NOSIZE | win32::SWP_NOACTIVATE,
                    );
                }
                ID_NOTES_REFRESH => st.reload_files(),
                ID_NOTES_SAVE => st.save_current(),
                ID_NOTES_RESET => st.request_reset_memory(),
                _ => {}
            }
            return 0;
        }
        win32::WM_CLOSE => {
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

// ============================================================================
// 2. Session Feedback & Diagnostics Popup (`Feedback.xaml` parity)
// ============================================================================

const ID_FB_SESSION: usize = 3001;
const ID_FB_COPY: usize = 3002;
const ID_FB_GOOD: usize = 3003;
const ID_FB_BAD: usize = 3004;
const ID_FB_NOTE: usize = 3005;
const ID_FB_SEND: usize = 3006;
const ID_FB_CANCEL: usize = 3007;
const ID_FB_STATUS: usize = 3008;

struct FeedbackState {
    shared: Arc<SharedAppState>,
    #[allow(dead_code)]
    hwnd: win32::HWND,
    session_combo: win32::HWND,
    good_btn: win32::HWND,
    bad_btn: win32::HWND,
    note_edit: win32::HWND,
    status_lbl: win32::HWND,
    session_ids: Vec<String>,
    rating: String,
    font_ui: win32::HFONT,
    bg_brush: win32::HBRUSH,
}

impl FeedbackState {
    fn selected_session_id(&self) -> String {
        let idx = unsafe { win32::SendMessageW(self.session_combo, win32::CB_GETCURSEL, 0, 0) };
        if idx >= 0 && (idx as usize) < self.session_ids.len() {
            self.session_ids[idx as usize].clone()
        } else {
            self.session_ids
                .first()
                .cloned()
                .unwrap_or_else(|| "local".to_string())
        }
    }

    fn set_status(&self, txt: &str) {
        unsafe {
            let w = win32::wide(txt);
            win32::SetWindowTextW(self.status_lbl, w.as_ptr());
        }
    }
}

pub fn open_feedback_window(shared: Arc<SharedAppState>) {
    let existing = FEEDBACK_HWND.load(Ordering::Acquire);
    if existing != 0 {
        unsafe {
            let hw = existing as win32::HWND;
            win32::ShowWindow(hw, win32::SW_RESTORE);
            let _ = win32::SetForegroundWindow(hw);
        }
        return;
    }
    let _ = std::thread::Builder::new()
        .name("openmohangdive-feedback".to_string())
        .spawn(move || run_feedback_loop(shared));
}

fn run_feedback_loop(shared: Arc<SharedAppState>) {
    unsafe {
        let hinst = win32::GetModuleHandleW(ptr::null());
        let cls = win32::wide("OpenMohangDiveFeedbackWindow");
        let wc = win32::WNDCLASSEXW {
            cbSize: std::mem::size_of::<win32::WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(feedback_wnd_proc),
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

        let w = 490;
        let h = 400;
        let scr_w = win32::GetSystemMetrics(win32::SM_CXSCREEN).max(800);
        let scr_h = win32::GetSystemMetrics(win32::SM_CYSCREEN).max(600);
        let title = win32::wide("OpenMohangDive · 提交会话反馈 (Feedback for Skydive)");
        let hwnd = win32::CreateWindowExW(
            win32::WS_EX_TOPMOST,
            cls.as_ptr(),
            title.as_ptr(),
            win32::WS_OVERLAPPEDWINDOW | win32::WS_VISIBLE,
            ((scr_w - w) / 2).max(20),
            ((scr_h - h) / 2).max(20),
            w,
            h,
            ptr::null_mut(),
            ptr::null_mut(),
            hinst,
            ptr::null_mut(),
        );
        if hwnd.is_null() {
            return;
        }
        FEEDBACK_HWND.store(hwnd as isize, Ordering::Release);

        let font_ui = create_cjk_control_font(14.0, win32::FW_NORMAL);
        let bg_brush = win32::CreateSolidBrush(0x001E_1814);

        let mk = |c: &str, text: &str, style: u32, x: i32, y: i32, cw: i32, ch: i32, id: usize| {
            let wc = win32::wide(c);
            let wt = win32::wide(text);
            let child = win32::CreateWindowExW(
                0,
                wc.as_ptr(),
                wt.as_ptr(),
                win32::WS_CHILD | win32::WS_VISIBLE | style,
                x,
                y,
                cw,
                ch,
                hwnd,
                id as win32::HMENU,
                hinst,
                ptr::null_mut(),
            );
            win32::use_classic_theme(child);
            win32::SendMessageW(child, win32::WM_SETFONT, font_ui as usize, 1);
            child
        };

        let _h1 = mk("STATIC", "发生了什么？（必填）", 0, 18, 14, 300, 22, 0);
        let note_edit = mk(
            "EDIT",
            "",
            win32::ES_MULTILINE
                | win32::ES_AUTOVSCROLL
                | win32::ES_WANTRETURN
                | win32::WS_VSCROLL
                | win32::WS_BORDER
                | win32::WS_TABSTOP,
            18,
            40,
            436,
            132,
            ID_FB_NOTE,
        );

        let good_btn = mk("BUTTON", "✓ 效果很好 (Worked well)", win32::BS_PUSHBUTTON, 18, 184, 212, 34, ID_FB_GOOD);
        let bad_btn = mk("BUTTON", "✕ 需要改进 (Needs improvement)", win32::BS_PUSHBUTTON, 242, 184, 212, 34, ID_FB_BAD);

        let _h2 = mk("STATIC", "关联会话 (Session ID)", 0, 18, 232, 220, 22, 0);
        let session_combo = mk(
            "COMBOBOX",
            "",
            win32::CBS_DROPDOWNLIST | win32::CBS_HASSTRINGS | win32::WS_VSCROLL,
            18,
            258,
            344,
            200,
            ID_FB_SESSION,
        );
        let _copy_btn = mk("BUTTON", "复制 ID", win32::BS_PUSHBUTTON, 370, 256, 84, 28, ID_FB_COPY);

        let status_lbl = mk("STATIC", "仅保存在本地诊断归档，不会附带音视频。", 0, 18, 300, 436, 22, ID_FB_STATUS);
        let _cancel_btn = mk("BUTTON", "取消", win32::BS_PUSHBUTTON, 254, 326, 92, 32, ID_FB_CANCEL);
        let _send_btn = mk("BUTTON", "保存反馈", win32::BS_PUSHBUTTON, 356, 326, 98, 32, ID_FB_SEND);

        let mut session_ids = Vec::new();
        if let Ok(vfs) = shared.vfs.lock() {
            for s in vfs.recent_sessions() {
                session_ids.push(s.session_id.clone());
                let label = format!("{} · {}", s.session_id, s.prompt.chars().take(28).collect::<String>());
                let wlabel = win32::wide(&label);
                win32::SendMessageW(session_combo, win32::CB_ADDSTRING, 0, wlabel.as_ptr() as isize);
            }
        }
        if session_ids.is_empty() {
            session_ids.push("local".to_string());
            let wlabel = win32::wide("(暂无历史会话 · local)");
            win32::SendMessageW(session_combo, win32::CB_ADDSTRING, 0, wlabel.as_ptr() as isize);
        }
        win32::SendMessageW(session_combo, win32::CB_SETCURSEL, 0, 0);

        let st = Box::new(FeedbackState {
            shared,
            hwnd,
            session_combo,
            good_btn,
            bad_btn,
            note_edit,
            status_lbl,
            session_ids,
            rating: "good".to_string(),
            font_ui,
            bg_brush,
        });
        let raw_ptr = Box::into_raw(st);
        win32::SetWindowLongPtrW(hwnd, win32::GWLP_USERDATA, raw_ptr as isize);
        win32::ShowWindow(hwnd, win32::SW_SHOW);

        let mut msg = win32::MSG::default();
        while win32::GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            win32::TranslateMessage(&msg);
            win32::DispatchMessageW(&msg);
        }

        FEEDBACK_HWND.store(0, Ordering::Release);
        let end = win32::GetWindowLongPtrW(hwnd, win32::GWLP_USERDATA) as *mut FeedbackState;
        if !end.is_null() {
            let s = Box::from_raw(end);
            delete_ui_font(s.font_ui);
            win32::DeleteObject(s.bg_brush);
            win32::SetWindowLongPtrW(hwnd, win32::GWLP_USERDATA, 0);
        }
    }
}

unsafe extern "system" fn feedback_wnd_proc(
    hwnd: win32::HWND,
    msg: win32::UINT,
    wparam: win32::WPARAM,
    lparam: win32::LPARAM,
) -> win32::LRESULT {
    let ptr = win32::GetWindowLongPtrW(hwnd, win32::GWLP_USERDATA) as *mut FeedbackState;
    if ptr.is_null() {
        return win32::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *ptr;
    match msg {
        win32::WM_PAINT => {
            let mut ps = std::mem::zeroed::<win32::PAINTSTRUCT>();
            let hdc = win32::BeginPaint(hwnd, &mut ps);
            let mut rc = win32::RECT::default();
            win32::GetClientRect(hwnd, &mut rc);
            win32::FillRect(hdc, &rc, st.bg_brush);
            win32::EndPaint(hwnd, &ps);
            return 0;
        }
        win32::WM_CTLCOLORSTATIC | win32::WM_CTLCOLORBTN => {
            let hdc = wparam as win32::HDC;
            win32::SetTextColor(hdc, 0x00F1_E8E0);
            win32::SetBkColor(hdc, 0x001E_1814);
            return st.bg_brush as isize;
        }
        win32::WM_COMMAND => {
            let id = wparam & 0xFFFF;
            match id {
                ID_FB_GOOD => {
                    st.rating = "good".to_string();
                    let g = win32::wide("★ 效果很好 (已选)");
                    let b = win32::wide("✕ 需要改进");
                    win32::SetWindowTextW(st.good_btn, g.as_ptr());
                    win32::SetWindowTextW(st.bad_btn, b.as_ptr());
                }
                ID_FB_BAD => {
                    st.rating = "bad".to_string();
                    let g = win32::wide("✓ 效果很好");
                    let b = win32::wide("★ 需要改进 (已选)");
                    win32::SetWindowTextW(st.good_btn, g.as_ptr());
                    win32::SetWindowTextW(st.bad_btn, b.as_ptr());
                }
                ID_FB_COPY => {
                    let sid = st.selected_session_id();
                    if win32::copy_text_to_clipboard(&sid) {
                        st.set_status(&format!("✓ 已复制 Session ID: {}", sid));
                    }
                }
                ID_FB_CANCEL => {
                    win32::PostMessageW(hwnd, win32::WM_CLOSE, 0, 0);
                }
                ID_FB_SEND => {
                    let mut buf = vec![0u16; 8192];
                    let n = win32::GetWindowTextW(st.note_edit, buf.as_mut_ptr(), buf.len() as i32);
                    let note = if n > 0 {
                        String::from_utf16_lossy(&buf[..n as usize]).trim().to_string()
                    } else {
                        String::new()
                    };
                    let sid = st.selected_session_id();
                    let res = st
                        .shared
                        .vfs
                        .lock()
                        .unwrap()
                        .submit_feedback(sid, st.rating.clone(), note);
                    match res {
                        Ok(entry) => {
                            st.set_status(&format!("✓ 反馈已保存 ({})，感谢帮助改进 OpenMohangDive！", entry.id));
                        }
                        Err(e) => {
                            st.set_status(&format!("✕ {}", e));
                        }
                    }
                }
                _ => {}
            }
            return 0;
        }
        win32::WM_CLOSE => {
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
