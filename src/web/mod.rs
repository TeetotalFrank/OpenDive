//! Zero-dependency embedded local HTTP/1.1 Management Panel server (`127.0.0.1`).
//! Provides platform access settings, runtime settings, VFS / review tools, and redacted log inspection.

use crate::core::logx;
use crate::core::safety::{build_preview_audit_review, AuditDecision};
use crate::core::settings::{AppSettings, SharedAppState};
use crate::net::{lora, sub2api};
use crate::ui;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const PANEL_HTML: &str = include_str!("panel.html");
const LOGO_SVG: &[u8] = include_bytes!("../../assets/logo/openmohangdive.svg");
const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;

pub async fn start_panel_server(
    state: Arc<SharedAppState>,
    preferred_port: u16,
) -> Result<String, String> {
    let listener = match TcpListener::bind(("127.0.0.1", preferred_port)).await {
        Ok(l) => l,
        Err(_) => TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|e| format!("Failed binding local management server: {}", e))?,
    };
    let port = listener
        .local_addr()
        .map_err(|e| format!("Failed reading listener address: {}", e))?
        .port();
    let url = format!("http://127.0.0.1:{}", port);
    if let Ok(mut g) = state.panel_url.lock() {
        *g = Some(url.clone());
    }
    logx::info("WEB", &format!("Management panel listening at {}", url));

    let state_loop = state.clone();
    tokio::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((stream, _addr)) => {
                    let st = state_loop.clone();
                    tokio::spawn(async move {
                        let _ = handle_connection(stream, st).await;
                    });
                }
                Err(e) => {
                    logx::warn("WEB", &format!("Accept error: {}", e));
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
            }
        }
    });

    Ok(url)
}

pub fn open_in_browser(url: &str) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    if let Err(e) = std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    {
        logx::error("WEB", &format!("Failed opening browser for {}: {}", url, e));
    }
}

struct HttpRequest {
    method: String,
    path: String,
    query: String,
    host: Option<String>,
    origin: Option<String>,
    body: Vec<u8>,
}

async fn read_http_request(stream: &mut TcpStream) -> Result<HttpRequest, ()> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let header_end;

    loop {
        let n = tokio::time::timeout(std::time::Duration::from_secs(5), stream.read(&mut chunk))
            .await
            .map_err(|_| ())?
            .map_err(|_| ())?;
        if n == 0 {
            return Err(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find_header_end(&buf) {
            header_end = pos;
            break;
        }
        if buf.len() > 64 * 1024 {
            return Err(());
        }
    }

    let head_str = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = head_str.lines();
    let req_line = lines.next().ok_or(())?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next().ok_or(())?.to_string();
    let raw_target = parts.next().ok_or(())?;
    let (path_s, query_s) = match raw_target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (raw_target, ""),
    };
    let path = path_s.to_string();
    let query = query_s.to_string();

    let mut content_len = 0usize;
    let mut host = None;
    let mut origin = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            let val = v.trim();
            match kl.as_str() {
                "content-length" => content_len = val.parse::<usize>().unwrap_or(0),
                "host" => host = Some(val.to_string()),
                "origin" => origin = Some(val.to_string()),
                _ => {}
            }
        }
    }
    if content_len > MAX_BODY_BYTES {
        return Err(());
    }

    let body_start = header_end + 4;
    let mut body = Vec::with_capacity(content_len);
    if buf.len() > body_start {
        body.extend_from_slice(&buf[body_start..]);
    }
    while body.len() < content_len {
        let n = tokio::time::timeout(std::time::Duration::from_secs(10), stream.read(&mut chunk))
            .await
            .map_err(|_| ())?
            .map_err(|_| ())?;
        if n == 0 {
            break;
        }
        let need = (content_len - body.len()).min(n);
        body.extend_from_slice(&chunk[..need]);
    }
    body.truncate(content_len);

    Ok(HttpRequest {
        method,
        path,
        query,
        host,
        origin,
        body,
    })
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn is_valid_local_host(host: Option<&str>) -> bool {
    let Some(h) = host else {
        return true;
    };
    let h = h.to_ascii_lowercase();
    h == "127.0.0.1"
        || h.starts_with("127.0.0.1:")
        || h == "localhost"
        || h.starts_with("localhost:")
}

fn is_valid_local_origin(origin: Option<&str>) -> bool {
    let Some(o) = origin else {
        return true;
    };
    let o = o.to_ascii_lowercase();
    o.starts_with("http://127.0.0.1:")
        || o.starts_with("http://localhost:")
        || o == "http://127.0.0.1"
        || o == "http://localhost"
}

async fn write_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    content_type: &str,
    body: &[u8],
) {
    let header = format!(
        "HTTP/1.1 {} {}\r\n\
         Content-Type: {}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\n\
         X-Frame-Options: DENY\r\n\
         Connection: close\r\n\r\n",
        status,
        reason,
        content_type,
        body.len()
    );
    let _ = stream.write_all(header.as_bytes()).await;
    let _ = stream.write_all(body).await;
    let _ = stream.flush().await;
}

async fn write_json(stream: &mut TcpStream, status: u16, value: &Value) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "OK",
    };
    let bytes = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    write_response(
        stream,
        status,
        reason,
        "application/json; charset=utf-8",
        &bytes,
    )
    .await;
}

#[derive(Deserialize)]
struct LoraProbePayload {
    endpoint: Option<String>,
    api_key: Option<String>,
}

#[derive(Deserialize)]
struct ReviewDecisionPayload {
    decision: String,
}

#[derive(Deserialize)]
struct VfsWritePayload {
    path: String,
    contents: String,
}

#[derive(Deserialize)]
struct VfsPathPayload {
    path: String,
}

#[derive(Deserialize)]
struct VfsPatchPayload {
    patch: String,
}

#[derive(Deserialize)]
struct CanvasOpenPayload {
    id: Option<String>,
    title: Option<String>,
    width: Option<i32>,
    height: Option<i32>,
    background: Option<String>,
}

#[derive(Deserialize)]
struct FeedbackSubmitPayload {
    session_id: Option<String>,
    rating: Option<String>,
    note: String,
}

#[derive(Deserialize)]
struct UiActionPayload {
    action: String,
}

/// 返回给面板的设置：永远不带明文平台 Key。
fn public_settings(settings: &AppSettings) -> Value {
    let mut value = serde_json::to_value(settings).unwrap_or_else(|_| json!({}));
    value["platform_api_key"] = Value::Null;
    value
}

/// 当前实际生效的平台配置（Key 只给掩码）。
fn platform_info(settings: &AppSettings) -> Value {
    let env_url = sub2api::env_value(sub2api::ENV_PLATFORM_URL);
    let env_key = sub2api::env_value(sub2api::ENV_PLATFORM_KEY);
    let url_from_env = env_url.is_some();
    let key_from_env = env_key.is_some();
    let url = env_url
        .or_else(|| settings.platform_url.clone())
        .unwrap_or_else(|| sub2api::DEFAULT_PLATFORM_URL.to_string());
    let key_preview = env_key
        .or_else(|| settings.platform_api_key.clone())
        .map(|k| sub2api::mask_key(k.trim()));
    json!({
        "url": url,
        "url_from_env": url_from_env,
        "key_from_env": key_from_env,
        "key_preview": key_preview,
    })
}

/// 保存前校验面板提交的平台字段；留空表示使用默认地址 / 保留原 Key。
fn check_platform_fields(next: &mut AppSettings) -> Result<(), String> {
    if let Some(url) = next.platform_url.take().filter(|u| !u.trim().is_empty()) {
        next.platform_url = Some(sub2api::normalize_platform_url(&url)?);
    }
    if let Some(key) = next
        .platform_api_key
        .take()
        .filter(|k| !k.trim().is_empty())
    {
        next.platform_api_key = Some(sub2api::validate_api_key(&key)?);
    }
    Ok(())
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(percent_decode(v));
            }
        }
    }
    None
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

async fn handle_connection(mut stream: TcpStream, state: Arc<SharedAppState>) -> Result<(), ()> {
    let req = read_http_request(&mut stream).await?;

    if !is_valid_local_host(req.host.as_deref()) || !is_valid_local_origin(req.origin.as_deref()) {
        write_json(
            &mut stream,
            403,
            &json!({ "error": "Forbidden host/origin" }),
        )
        .await;
        return Ok(());
    }

    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/") | ("GET", "/management.html") | ("GET", "/index.html") => {
            write_response(
                &mut stream,
                200,
                "OK",
                "text/html; charset=utf-8",
                PANEL_HTML.as_bytes(),
            )
            .await;
        }
        ("GET", "/assets/logo/openmohangdive.svg") => {
            write_response(&mut stream, 200, "OK", "image/svg+xml", LOGO_SVG).await;
        }
        ("GET", "/assets/fonts/InterVariable.woff2") => {
            write_response(
                &mut stream,
                200,
                "OK",
                "font/woff2",
                ui::render::INTER_VARIABLE_WOFF2,
            )
            .await;
        }
        ("GET", "/assets/fonts/JetBrainsMono-Regular.ttf") => {
            write_response(
                &mut stream,
                200,
                "OK",
                "font/ttf",
                ui::render::JB_MONO_REGULAR_TTF,
            )
            .await;
        }
        ("GET", "/assets/fonts/JetBrainsMono-Medium.ttf") => {
            write_response(
                &mut stream,
                200,
                "OK",
                "font/ttf",
                ui::render::JB_MONO_MEDIUM_TTF,
            )
            .await;
        }
        ("GET", "/api/overview") => {
            let payload = {
                let store = state.store.lock().unwrap();
                let live = state.live.lock().unwrap().clone();
                let panel_url = state.panel_url();
                let vfs = state.vfs.lock().unwrap();
                json!({
                    "panel_url": panel_url,
                    "data_dir": store.data_dir().to_string_lossy(),
                    "live": live,
                    "settings": public_settings(&store.settings()),
                    "platform": platform_info(&store.settings()),
                    "pending_reviews": state.reviews.list_pending(),
                    "audit_history": state.reviews.list_history(),
                    "vfs_files": vfs.list_files(None),
                    "tasks": vfs.list_tasks(),
                    "working_title": vfs.working_title(),
                    "recent_sessions": vfs.recent_sessions(),
                    "feedback": vfs.list_feedback(),
                    "canvases": ui::canvas::canvas_manager().list_json()["canvases"],
                    "annotations": ui::overlay::overlay().summary(),
                })
            };
            write_json(&mut stream, 200, &payload).await;
        }
        ("POST", "/api/reviews/preview") => {
            let rev = build_preview_audit_review();
            let id = state.reviews.post_async_review(rev);
            write_json(
                &mut stream,
                200,
                &json!({ "id": id, "pending_reviews": state.reviews.list_pending() }),
            )
            .await;
        }
        ("POST", path) if path.starts_with("/api/reviews/") && path.ends_with("/decide") => {
            let id = &path["/api/reviews/".len()..path.len() - "/decide".len()];
            match serde_json::from_slice::<ReviewDecisionPayload>(&req.body) {
                Ok(p) => {
                    let dec = match p.decision.as_str() {
                        "approved_once" | "approve" | "allow" => AuditDecision::ApprovedOnce,
                        "approved_session" | "trust" => AuditDecision::ApprovedSession,
                        "alternative" => AuditDecision::AlternativeAccepted,
                        "cancelled" | "cancel" => AuditDecision::Cancelled,
                        _ => AuditDecision::Denied,
                    };
                    let ok = state.reviews.resolve(id, dec, "web_panel");
                    write_json(
                        &mut stream,
                        200,
                        &json!({
                            "resolved": ok,
                            "pending_reviews": state.reviews.list_pending(),
                            "audit_history": state.reviews.list_history(),
                        }),
                    )
                    .await;
                }
                Err(e) => write_json(&mut stream, 400, &json!({ "error": e.to_string() })).await,
            }
        }
        ("GET", "/api/vfs/read") => {
            let path = query_param(&req.query, "path").unwrap_or_default();
            let res = state.vfs.lock().unwrap().read_file(&path);
            match res {
                Ok(entry) => write_json(&mut stream, 200, &json!({ "file": entry })).await,
                Err(e) => write_json(&mut stream, 404, &json!({ "error": e })).await,
            }
        }
        ("POST", "/api/vfs/write") => match serde_json::from_slice::<VfsWritePayload>(&req.body) {
            Ok(p) => {
                let res = state.vfs.lock().unwrap().write_file(&p.path, p.contents);
                match res {
                    Ok(entry) => {
                        let files = state.vfs.lock().unwrap().list_files(None);
                        write_json(
                            &mut stream,
                            200,
                            &json!({ "file": entry, "vfs_files": files }),
                        )
                        .await;
                    }
                    Err(e) => write_json(&mut stream, 400, &json!({ "error": e })).await,
                }
            }
            Err(e) => write_json(&mut stream, 400, &json!({ "error": e.to_string() })).await,
        },
        ("POST", "/api/vfs/patch") => match serde_json::from_slice::<VfsPatchPayload>(&req.body) {
            Ok(p) => {
                let res = state.vfs.lock().unwrap().apply_patch(&p.patch);
                match res {
                    Ok(changes) => {
                        let files = state.vfs.lock().unwrap().list_files(None);
                        write_json(
                            &mut stream,
                            200,
                            &json!({ "changes": changes, "vfs_files": files }),
                        )
                        .await;
                    }
                    Err(e) => write_json(&mut stream, 400, &json!({ "error": e })).await,
                }
            }
            Err(e) => write_json(&mut stream, 400, &json!({ "error": e.to_string() })).await,
        },
        ("POST", "/api/vfs/delete") => match serde_json::from_slice::<VfsPathPayload>(&req.body) {
            Ok(p) => {
                let res = state.vfs.lock().unwrap().delete_file(&p.path);
                match res {
                    Ok(_) => {
                        let files = state.vfs.lock().unwrap().list_files(None);
                        write_json(
                            &mut stream,
                            200,
                            &json!({ "deleted": true, "vfs_files": files }),
                        )
                        .await;
                    }
                    Err(e) => write_json(&mut stream, 400, &json!({ "error": e })).await,
                }
            }
            Err(e) => write_json(&mut stream, 400, &json!({ "error": e.to_string() })).await,
        },
        ("POST", "/api/vfs/reset-memory") => {
            let res = state.vfs.lock().unwrap().reset_memory();
            match res {
                Ok(_) => {
                    let payload = {
                        let vfs = state.vfs.lock().unwrap();
                        json!({ "reset": true, "vfs_files": vfs.list_files(None), "tasks": vfs.list_tasks() })
                    };
                    write_json(&mut stream, 200, &payload).await;
                }
                Err(e) => write_json(&mut stream, 500, &json!({ "error": e })).await,
            }
        }
        ("POST", "/api/canvases/open") => {
            let p: CanvasOpenPayload =
                serde_json::from_slice(&req.body).unwrap_or(CanvasOpenPayload {
                    id: None,
                    title: None,
                    width: None,
                    height: None,
                    background: None,
                });
            let doc = ui::canvas::canvas_manager().open_or_update(
                p.id.as_deref(),
                p.title.as_deref(),
                p.width.unwrap_or(620),
                p.height.unwrap_or(440),
                p.background.as_deref(),
            );
            write_json(
                &mut stream,
                200,
                &json!({ "canvas": doc, "canvases": ui::canvas::canvas_manager().list_json()["canvases"] }),
            )
            .await;
        }
        (method, path) if path.starts_with("/api/canvases/") => {
            let rest = &path["/api/canvases/".len()..];
            let mut segs = rest.split('/');
            let cid = segs.next().unwrap_or("");
            let act = segs.next();
            match (method, act) {
                ("DELETE", None) => {
                    let ok = ui::canvas::canvas_manager().close_canvas(cid);
                    write_json(&mut stream, 200, &json!({ "closed": ok, "canvases": ui::canvas::canvas_manager().list_json()["canvases"] })).await;
                }
                ("POST", Some("clear")) => {
                    let ok = ui::canvas::canvas_manager().clear_canvas(cid);
                    write_json(&mut stream, 200, &json!({ "cleared": ok, "canvases": ui::canvas::canvas_manager().list_json()["canvases"] })).await;
                }
                ("POST", Some("save")) => {
                    match ui::canvas::canvas_manager().save_canvas_copy(cid) {
                        Ok(saved_path) => {
                            write_json(&mut stream, 200, &json!({ "path": saved_path })).await
                        }
                        Err(e) => write_json(&mut stream, 400, &json!({ "error": e })).await,
                    }
                }
                _ => {
                    write_json(
                        &mut stream,
                        404,
                        &json!({ "error": "Unknown canvas action" }),
                    )
                    .await
                }
            }
        }
        ("POST", "/api/annotations/clear") => {
            ui::overlay::overlay().clear_annotations();
            write_json(
                &mut stream,
                200,
                &json!({ "cleared": true, "annotations": ui::overlay::overlay().summary() }),
            )
            .await;
        }
        ("POST", "/api/feedback") => {
            match serde_json::from_slice::<FeedbackSubmitPayload>(&req.body) {
                Ok(p) => {
                    let res = state.vfs.lock().unwrap().submit_feedback(
                        p.session_id.unwrap_or_default(),
                        p.rating.unwrap_or_else(|| "good".to_string()),
                        p.note,
                    );
                    match res {
                        Ok(entry) => {
                            let list = state.vfs.lock().unwrap().list_feedback();
                            write_json(
                                &mut stream,
                                200,
                                &json!({ "entry": entry, "feedback": list }),
                            )
                            .await;
                        }
                        Err(e) => write_json(&mut stream, 400, &json!({ "error": e })).await,
                    }
                }
                Err(e) => write_json(&mut stream, 400, &json!({ "error": e.to_string() })).await,
            }
        }
        ("POST", "/api/ui/action") => match serde_json::from_slice::<UiActionPayload>(&req.body) {
            Ok(p) => {
                state.push_ui_action(p.action);
                write_json(&mut stream, 200, &json!({ "queued": true })).await;
            }
            Err(e) => write_json(&mut stream, 400, &json!({ "error": e.to_string() })).await,
        },
        ("POST", "/api/settings") => match serde_json::from_slice::<AppSettings>(&req.body) {
            Ok(mut next) => {
                if let Err(e) = check_platform_fields(&mut next) {
                    write_json(&mut stream, 400, &json!({ "error": e })).await;
                    return Ok(());
                }
                let res = state.store.lock().unwrap().update_settings(next);
                match res {
                    Ok(saved) => {
                        write_json(
                            &mut stream,
                            200,
                            &json!({
                                "settings": public_settings(&saved),
                                "platform": platform_info(&saved),
                            }),
                        )
                        .await
                    }
                    Err(e) => write_json(&mut stream, 500, &json!({ "error": e })).await,
                }
            }
            Err(e) => {
                write_json(
                    &mut stream,
                    400,
                    &json!({ "error": format!("Invalid settings JSON: {}", e) }),
                )
                .await;
            }
        },
        ("POST", "/api/lora/probe") => {
            let parsed: LoraProbePayload =
                serde_json::from_slice(&req.body).unwrap_or(LoraProbePayload {
                    endpoint: None,
                    api_key: None,
                });
            let (ep, key, px) = {
                let s = state.store.lock().unwrap().settings();
                let ep = parsed
                    .endpoint
                    .filter(|x| !x.trim().is_empty())
                    .or(s.lora_endpoint)
                    .unwrap_or_default();
                let key = parsed
                    .api_key
                    .filter(|x| !x.trim().is_empty())
                    .or(s.lora_api_key);
                (ep, key, s.proxy_override)
            };
            match lora::probe_lora_health(&ep, key.as_deref(), px.as_deref()).await {
                Ok(h) => write_json(&mut stream, 200, &json!({ "health": h })).await,
                Err(e) => write_json(&mut stream, 400, &json!({ "error": e })).await,
            }
        }
        ("GET", "/api/logs") => {
            let raw = std::fs::read_to_string(logx::log_path()).unwrap_or_default();
            let lines: Vec<&str> = raw.lines().rev().take(120).collect();
            let tail: String = lines.into_iter().rev().collect::<Vec<&str>>().join("\n");
            write_json(
                &mut stream,
                200,
                &json!({ "path": logx::log_path(), "tail": tail }),
            )
            .await;
        }
        _ => {
            write_json(&mut stream, 404, &json!({ "error": "Not Found" })).await;
        }
    }

    Ok(())
}
