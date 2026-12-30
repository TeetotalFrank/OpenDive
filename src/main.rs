//! OpenMohangDive: High-performance Rust Windows client for Skydive-protocol realtime desktop control.
//!
//! Architecture:
//! - `core/`     : Settings & shared state, logging, proxy detection, safety review, session orchestrator
//! - `net/`      : sub2api platform bootstrap, `rustls` HTTP/2 signaling with fast IPv4/proxy failover + pure-Rust WebRTC peers (`webrtc-rs`, Opus)
//! - `media/`    : Desktop/PrintWindow H.264 video capture pipeline + 48 kHz mono PCM16 FIFO microphone streamer
//! - `input/`    : Streaming `computer.commands` accumulator + Win32 `SendInput`/`PostMessageW` executor
//! - `platform/` : Minimal zero-bloat Win32 FFI bindings
//! - `ui/`       : Always-on-top SDF anti-aliased floating pill UI with native Win32 `EDIT` IME
//! - `web/`      : Zero-dependency embedded local Web Management Panel (`127.0.0.1`)

mod core;
mod input;
mod media;
mod net;
mod platform;
mod ui;
mod web;

use core::logx;
use core::session::{self, SessionConfig, UiEvent};
use core::settings::SharedAppState;
use platform::win32;
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::Arc;
use tokio::sync::mpsc;

#[derive(Default)]
struct CliArgs {
    headless: bool,
    panel: bool,
    panel_only: bool,
    panel_port: Option<u16>,
    prompt: String,
    model: Option<String>,
    reasoning: Option<String>,
    fps: Option<u32>,
    window_title: Option<String>,
    proof_file: Option<String>,
    save_frame: Option<String>,
    timeout_secs: Option<u64>,
    no_mic: bool,
    debug_mode: bool,
    debug_dir: Option<String>,
    backend_mode: Option<String>,
    lora_url: Option<String>,
    lora_key: Option<String>,
    max_steps: Option<u32>,
    audio_file: Option<String>,
    log_path: Option<String>,
    smoke_ui_ms: Option<u64>,
    ui_screenshot: Option<String>,
    preview_error: Option<String>,
    preview_state: Option<String>,
    preview_theme: Option<String>,
    preview_audit_screenshot: Option<String>,
    help: bool,
}

fn parse_args() -> CliArgs {
    let mut a = CliArgs::default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => a.help = true,
            "--headless" => a.headless = true,
            "--panel" => a.panel = true,
            "--panel-only" => a.panel_only = true,
            "--no-mic" => a.no_mic = true,
            "--debug" => a.debug_mode = true,
            "--debug-dir" => {
                if let Some(v) = args.get(i + 1) {
                    a.debug_mode = true;
                    a.debug_dir = Some(v.clone());
                    i += 1;
                }
            }
            "--backend" => {
                if let Some(v) = args.get(i + 1) {
                    a.backend_mode = Some(v.clone());
                    i += 1;
                }
            }
            "--lora-url" => {
                if let Some(v) = args.get(i + 1) {
                    if a.backend_mode.is_none() {
                        a.backend_mode = Some("webrtc_lora".to_string());
                    }
                    a.lora_url = Some(v.clone());
                    i += 1;
                }
            }
            "--webrtc-url" | "--signaling-url" => {
                if let Some(v) = args.get(i + 1) {
                    a.backend_mode = Some("webrtc_lora".to_string());
                    a.lora_url = Some(v.clone());
                    i += 1;
                }
            }
            "--lora-key" => {
                if let Some(v) = args.get(i + 1) {
                    a.lora_key = Some(v.clone());
                    i += 1;
                }
            }
            "--max-steps" => {
                if let Some(v) = args.get(i + 1) {
                    a.max_steps = v.parse::<u32>().ok();
                    i += 1;
                }
            }
            "--audio-file" => {
                if let Some(v) = args.get(i + 1) {
                    a.audio_file = Some(v.clone());
                    i += 1;
                }
            }
            "--panel-port" => {
                if let Some(v) = args.get(i + 1) {
                    a.panel_port = v.parse::<u16>().ok();
                    i += 1;
                }
            }
            "--prompt" => {
                if let Some(v) = args.get(i + 1) {
                    a.prompt = v.clone();
                    i += 1;
                }
            }
            "--model" => {
                if let Some(v) = args.get(i + 1) {
                    a.model = Some(v.clone());
                    i += 1;
                }
            }
            "--reasoning" => {
                if let Some(v) = args.get(i + 1) {
                    a.reasoning = Some(v.clone());
                    i += 1;
                }
            }
            "--fps" => {
                if let Some(v) = args.get(i + 1) {
                    a.fps = v.parse::<u32>().ok();
                    i += 1;
                }
            }
            "--window-title" => {
                if let Some(v) = args.get(i + 1) {
                    a.window_title = Some(v.clone());
                    i += 1;
                }
            }
            "--proof-file" => {
                if let Some(v) = args.get(i + 1) {
                    a.proof_file = Some(v.clone());
                    i += 1;
                }
            }
            "--save-frame" => {
                if let Some(v) = args.get(i + 1) {
                    a.save_frame = Some(v.clone());
                    i += 1;
                }
            }
            "--timeout" => {
                if let Some(v) = args.get(i + 1) {
                    a.timeout_secs = v.parse::<u64>().ok();
                    i += 1;
                }
            }
            "--log" => {
                if let Some(v) = args.get(i + 1) {
                    a.log_path = Some(v.clone());
                    i += 1;
                }
            }
            "--smoke-ui" => {
                if let Some(v) = args.get(i + 1) {
                    a.smoke_ui_ms = v.parse::<u64>().ok();
                    i += 1;
                }
            }
            "--ui-screenshot" => {
                if let Some(v) = args.get(i + 1) {
                    a.ui_screenshot = Some(v.clone());
                    i += 1;
                }
            }
            "--preview-error" => {
                if let Some(v) = args.get(i + 1) {
                    a.preview_error = Some(v.clone());
                    i += 1;
                }
            }
            "--preview-state" => {
                if let Some(v) = args.get(i + 1) {
                    a.preview_state = Some(v.clone());
                    i += 1;
                }
            }
            "--preview-theme" => {
                if let Some(v) = args.get(i + 1) {
                    a.preview_theme = Some(v.clone());
                    i += 1;
                }
            }
            "--preview-audit-screenshot" => {
                if let Some(v) = args.get(i + 1) {
                    a.preview_audit_screenshot = Some(v.clone());
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    a
}

fn print_help() {
    println!(
        "OpenMohangDive — Skydive-protocol realtime desktop client (sub2api platform)\n\
         \n\
         USAGE:\n\
           OpenMohangDive.exe [OPTIONS]\n\
         \n\
         OPTIONS:\n\
           --panel                    Open local Web Management Panel in browser on launch\n\
           --panel-only               Run only the local Web Management Panel (no floating pill)\n\
           --panel-port <PORT>        Preferred local port for management panel (default: 17891)\n\
           --headless                 Run without floating UI and print JSON summary\n\
           --prompt <TEXT>            Initial prompt/task instruction\n\
           --model <MODEL>            Override model name (default from panel settings: sd-fast)\n\
           --reasoning <LEVEL>        low | medium | high\n\
           --fps <N>                  Video stream frame rate (1..30)\n\
           --window-title <TITLE>     Target a specific Win32 window (PrintWindow mode)\n\
           --proof-file <PATH>        Stop after JSON file contains verified=true\n\
           --save-frame <PATH.png>    Save final captured frame PNG\n\
           --timeout <SECS>           Max session duration in headless / panel-only mode\n\
           --no-mic                   Disable microphone audio streaming\n\
           --debug                    Enable full-lifecycle debug recording (H.264 + WAV + JSONL)\n\
           --debug-dir <DIR>          Custom output directory for debug recordings (implies --debug)\n\
           --backend <MODE>           platform | webrtc_lora | custom_lora (default from panel settings)\n\
           --lora-url <URL>           Custom G4 LoRA server base URL (implies --backend custom_lora)\n\
           --lora-key <KEY>           Bearer API key for custom LoRA server\n\
           --max-steps <N>            Max visual control steps in custom_lora mode (default: 20)\n\
           --log <PATH>               Custom log file path\n\
           --smoke-ui <MS>            Open floating pill UI and auto-close after MS\n\
           --ui-screenshot <PATH.png> Save rendered UI pill screenshot\n\
           --preview-error <TEXT>     Show error status pill preview in UI mode\n\
           -h, --help                 Show this help message\n\
         \n\
         ENVIRONMENT:\n\
           OPENMOHANGDIVE_PLATFORM_URL    sub2api platform URL (default: https://mohang.cc)\n\
           OPENMOHANGDIVE_PLATFORM_KEY    sub2api platform API key\n\
           OPENMOHANGDIVE_HOME            Custom data directory"
    );
}

fn main() {
    let args = parse_args();
    if args.help {
        print_help();
        return;
    }

    // A private console from Explorer can obscure and own focus instead of the user's app.
    if !args.headless && !args.panel_only && args.smoke_ui_ms.is_none() {
        #[link(name="kernel32")] extern "system" {
            fn GetConsoleProcessList(ids:*mut u32, count:u32)->u32;
            fn FreeConsole()->i32;
            fn GetStdHandle(id:u32)->*mut std::ffi::c_void;
            fn SetStdHandle(id:u32, handle:*mut std::ffi::c_void)->i32;
            fn GetHandleInformation(handle:*mut std::ffi::c_void, flags:*mut u32)->i32;
        }
        let mut ids=[0u32;2];
        unsafe {if GetConsoleProcessList(ids.as_mut_ptr(),2)==1 && ids[0]==std::process::id(){
            FreeConsole();
            // 控制台句柄随之失效但仍留在标准输入输出里，启动子进程（浏览器、ffmpeg、记事本）时
            // 会报“句柄无效”。这里只清掉失效的句柄，重定向到文件或管道的保持不变。
            for id in [-10i32,-11,-12] {
                let mut flags=0;
                if GetHandleInformation(GetStdHandle(id as u32),&mut flags)==0 {
                    SetStdHandle(id as u32,std::ptr::null_mut());
                }
            }
        }}
    }
    logx::init(args.log_path.as_deref());
    let shared = Arc::new(SharedAppState::load_or_init());

    if let Some(ref audit_path) = args.preview_audit_screenshot {
        let rev = core::safety::build_preview_audit_review();
        let theme = args.preview_theme.as_deref().unwrap_or("dark");
        match ui::review_modal::save_review_modal_preview_png(&rev, theme, audit_path) {
            Ok(_) => {
                println!("Saved audit modal preview -> {}", audit_path);
                return;
            }
            Err(e) => {
                eprintln!("Failed saving audit preview: {}", e);
                std::process::exit(1);
            }
        }
    }

    if args.panel_only {
        let code = run_panel_only(args, shared);
        std::process::exit(code);
    }

    if args.headless {
        let code = run_headless(args, shared);
        std::process::exit(code);
    }

    let exit_code = ui::run_floating_ui(
        ui::UiOptions {
            model: args.model,
            reasoning: args.reasoning,
            fps: args.fps.map(|f| f.clamp(1, 30)),
            force_no_mic: args.no_mic,
            initial_prompt: args.prompt,
            window_title: args.window_title,
            smoke_ui_ms: args.smoke_ui_ms,
            ui_screenshot: args.ui_screenshot,
            preview_error: args.preview_error,
            preview_state: args.preview_state,
            preview_theme: args.preview_theme,
            open_panel_on_start: args.panel,
            panel_port: args.panel_port,
            debug_mode: args.debug_mode,
            debug_dir: args.debug_dir,
            backend_mode: args.backend_mode,
            lora_endpoint: args.lora_url,
            lora_api_key: args.lora_key,
            lora_max_steps: args.max_steps,
        },
        shared,
    );
    std::process::exit(exit_code);
}

fn run_panel_only(args: CliArgs, shared: Arc<SharedAppState>) -> i32 {
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Failed starting Tokio runtime: {}", e);
            return 1;
        }
    };
    let port = args
        .panel_port
        .unwrap_or_else(|| shared.store.lock().unwrap().settings().panel_port);
    rt.block_on(async move {
        match web::start_panel_server(shared, port).await {
            Ok(url) => {
                println!("PANEL_URL={}", url);
                if args.panel {
                    web::open_in_browser(&url);
                }
                if let Some(secs) = args.timeout_secs {
                    tokio::time::sleep(std::time::Duration::from_secs(secs)).await;
                } else {
                    std::future::pending::<()>().await;
                }
                0
            }
            Err(e) => {
                eprintln!("{}", e);
                1
            }
        }
    })
}

fn run_headless(args: CliArgs, shared: Arc<SharedAppState>) -> i32 {
    win32::enable_dpi_awareness();
    let settings = shared.store.lock().unwrap().settings();
    let cfg = SessionConfig {
        prompt: args.prompt,
        model: args.model.unwrap_or(settings.model),
        reasoning: args.reasoning.unwrap_or(settings.reasoning),
        fps: args.fps.unwrap_or(settings.fps).clamp(1, 30),
        width: 1280,
        height: 720,
        window_title: args.window_title,
        proof_file: args.proof_file,
        save_frame: args.save_frame,
        timeout_secs: args.timeout_secs.or(Some(60)),
        enable_mic: !args.no_mic && settings.enable_mic,
        proxy_override: settings.proxy_override,
        debug_mode: args.debug_mode || settings.debug_mode,
        debug_dir: args.debug_dir.or(settings.debug_dir),
        backend_mode: args.backend_mode.unwrap_or(settings.backend_mode),
        lora_endpoint: args.lora_url.or(settings.lora_endpoint),
        lora_api_key: args.lora_key.or(settings.lora_api_key),
        lora_max_steps: args.max_steps.unwrap_or(settings.lora_max_steps),
        lora_step_delay_ms: settings.lora_step_delay_ms,
        audio_file: args.audio_file,
        interactive: false,
    };

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Failed starting Tokio runtime: {}", e);
            return 1;
        }
    };

    let stop_flag = Arc::new(AtomicBool::new(false));
    let mic_enabled = Arc::new(AtomicBool::new(cfg.enable_mic));
    let mic_level = Arc::new(AtomicU32::new(0.0f32.to_bits()));
    let (_steer_tx, steer_rx) = mpsc::unbounded_channel();
    let (ui_tx, mut ui_rx) = mpsc::unbounded_channel();

    let logger = std::thread::spawn(move || {
        while let Some(ev) = ui_rx.blocking_recv() {
            match ev {
                UiEvent::Connecting(s) => logx::info("STATE", &format!("Connecting: {}", s)),
                UiEvent::Live { session_id, status } => {
                    logx::info("STATE", &format!("Live id={} ({})", session_id, status))
                }
                UiEvent::TaskLabel(lbl) => logx::info("TASK", &lbl),
                UiEvent::SafetyChecking(on) => {
                    if on {
                        logx::info("SAFETY", "Checking action for safety…");
                    }
                }
                UiEvent::SafetyBlocked(msg) => logx::warn("SAFETY", &msg),
                UiEvent::ActionUpdate(a) => logx::info("ACTION", &a),
                UiEvent::AiMessage(m) => logx::info("AI", &m),
                UiEvent::TerminalNotice{message,received}=>{
                    logx::info("STATE",&message);
                    received.store(true,std::sync::atomic::Ordering::Release);
                }
                UiEvent::Stats {
                    rtt_ms,
                    frames_sent,
                    bytes_sent,
                } => logx::info(
                    "STATS",
                    &format!(
                        "frames_sent={} bytes={} rtt={:.1}ms",
                        frames_sent, bytes_sent, rtt_ms
                    ),
                ),
                UiEvent::Finished(s) => logx::info("STATE", &format!("Finished: {}", s)),
                UiEvent::Error(e) => logx::error("STATE", &format!("Error: {}", e)),
            }
        }
    });

    let summary = rt.block_on(session::run_session(
        cfg,
        shared,
        stop_flag,
        mic_enabled,
        mic_level,
        steer_rx,
        ui_tx,
    ));
    let _ = logger.join();

    let json_summary = serde_json::json!({
        "session_id": summary.session_id,
        "elapsed_s": (summary.elapsed_s * 100.0).round() / 100.0,
        "frames_pushed": summary.frames_pushed,
        "keyframes_pushed": summary.keyframes_pushed,
        "pli_requests": summary.pli_requests,
        "rtc_frames_sent": summary.rtc_stats.frames_sent,
        "rtc_bytes_sent": summary.rtc_stats.bytes_sent,
        "rtc_rtt_ms": (summary.rtc_stats.rtt_ms * 10.0).round() / 10.0,
        "commands_executed": summary.commands_executed,
        "finished": summary.finished,
        "error": summary.error,
        "debug_record_dir": summary.debug_record_dir,
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&json_summary).unwrap_or_default()
    );

    if summary.error.is_some() {
        1
    } else {
        0
    }
}
