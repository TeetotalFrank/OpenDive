<p align="center">
  <img src="assets/logo/openmohangdive.png" alt="OpenMohangDive logo" width="112" />
</p>

# OpenMohangDive

[![GitHub](https://img.shields.io/badge/GitHub-TeetotalFrank%2FOpenMohangDive-181717.svg?logo=github)](https://github.com/TeetotalFrank/OpenMohangDive)
[![CI](https://github.com/TeetotalFrank/OpenMohangDive/actions/workflows/ci.yml/badge.svg)](https://github.com/TeetotalFrank/OpenMohangDive/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/TeetotalFrank/OpenMohangDive?label=Release&color=0284c7)](https://github.com/TeetotalFrank/OpenMohangDive/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-2021-orange.svg)](https://www.rust-lang.org/)
[![Platform: Windows x64 only](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64%20Only-0078D6.svg)](https://www.microsoft.com/windows)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)
[![Linux DO](https://img.shields.io/badge/Community-Linux%20DO-2563EB.svg)](https://linux.do/)

**English** | [简体中文](README.zh-CN.md)

**OpenMohangDive** (binary: `OpenMohangDive.exe`) is a high-performance **Windows desktop** client written in pure Rust for the Skydive real-time screen-vision and voice computer-use protocol. It achieves full feature parity with official `Skydive.exe` — including **native High-Risk Operation Audit Modals** (`confirm` ClickPause + target reticle ring, Guardian safety approval, and local high-risk action guard), **full-screen `DrawingScene` / `RasterInk` overlays**, **interactive `.skydivecanvas` windows**, **local sandboxed VFS & `TaskNotes` / `Feedback` popups**, **bundled open-source Apple-like typography** (**Inter v4.1** + **Noto Sans SC** + **JetBrains Mono**), and a built-in **"Skydive Flight Deck" Web Control Center**. It connects through a sub2api platform with just a platform URL and API key.

---

## Interface & Showcase

### Web Control Center — Skydive Flight Deck
<p align="center">
  <img src="docs/screenshots/panel-dark-audit.png" alt="OpenMohangDive Skydive Flight Deck Web Control Center" width="96%" />
</p>

### Native High-Risk Operation Audit Modals (Dark Obsidian & Light Porcelain)
<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/screenshots/audit-modal-dark.png" alt="High-Risk Operation Audit Modal (Dark Theme)" width="100%" /><br/>
      <sub><b>Midnight Obsidian Glass (Dark)</b> — Tab to Approve · Esc to Cancel</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/screenshots/audit-modal-light.png" alt="High-Risk Operation Audit Modal (Light Theme)" width="100%" /><br/>
      <sub><b>Porcelain Mist Glass (Light)</b> — Paired with On-Screen Target Reticle</sub>
    </td>
  </tr>
</table>

### Native Floating Capsule, `TaskPill` & Guardian `NoticePill`
<table>
  <tr>
    <td width="33%" align="center">
      <img src="docs/screenshots/capsule-dark-live.png" alt="Floating Capsule Live TaskPill" width="100%" /><br/>
      <sub><b>Live TaskPill</b> + SubmissionGlow &amp; Notes</sub>
    </td>
    <td width="33%" align="center">
      <img src="docs/screenshots/capsule-dark-safety.png" alt="Guardian Safety Blocked NoticePill" width="100%" /><br/>
      <sub><b>Safety NoticePill</b> (Blocked Verdict + Audit)</sub>
    </td>
    <td width="33%" align="center">
      <img src="docs/screenshots/capsule-light-idle.png" alt="Floating Capsule Light Theme" width="100%" /><br/>
      <sub><b>Porcelain Light Theme</b> (Inter + Noto Sans SC)</sub>
    </td>
  </tr>
</table>

> **Platform Support**  
> **OpenMohangDive currently supports Windows (Windows 10 / 11 x64) only.** macOS and Linux clients are not supported yet, because desktop capture, mouse/keyboard injection, and always-on-top floating pill rendering rely directly on native Win32 APIs (GDI / `PrintWindow` / `WaveIn` / `SendInput` / `UpdateLayeredWindow`). Core Rust modules (platform access, signaling, `computer.commands` aggregator, and local Web panel) are kept platform-decoupled for future cross-platform backends.

> **Why OpenMohangDive?**  
> The official Windows `Skydive.exe` has several known networking issues: it strips proxy environment variables on startup, its `FoundationNetworking` + Windows Schannel stack ignores system proxies and frequently fails TLS renegotiation under proxy/TUN setups, it has no retry logic and swallows errors behind a generic `Couldn't connect to Skydive` message, and it writes no local diagnostic logs. OpenMohangDive rewrites the signaling layer and interactive client on top of `rustls` + `HTTP/2`, so sessions connect reliably with low latency behind proxies and TUN setups.

---

## Key Features

- **Three-Layer High-Risk Operation Audit & Safety Gate**
  - **Server `computer.confirm` (ClickPause)**: Renders a pulsing radial countdown target ring at the exact screen `(X, Y)` coordinate alongside a frosted-glass native audit card; supports `Tab` to continue (`continued`), countdown expiry (`elapsed`) or strict explicit approval (`confirm_explicit`), and `Esc` / `confirm.cancel` to abort (`cancelled`).
  - **Server `computer.safety.started` / `finished` (Guardian Review)**: Displays a live checking shield pill and a dark charcoal blocked `NoticePill` with a bold red `Blocked` badge plus a custom review modal supporting safe alternative acceptance.
  - **Configurable Local High-Risk Guard (`high_risk` / `strict` / `server_only`)**: Intercepts irreversible actions (`Shift+Delete`, `Alt+F4`, `Ctrl+Shift+Delete`, `Win+R`, destructive shell commands like `rm -rf` / `format` / `diskpart` / `reg delete`, and sensitive payment/uninstall contexts) with Allow Once, Trust This Session, or Deny, synchronized live with the Web Control Center and recorded in the Audit Log.
- **Full Official Skydive Tool & Native Popup Parity**
  - **Full-Screen Transparent Overlay (`DrawingScene` & `RasterInk`)**: Supports `box`, `fill`, `rect`, `line`, `platter`, `circle`, `arc`, `polyline`, `label`, `ink` (`pen..pen7` / `bg` / `text1` / `eraser` with streaming `begin`/`delta` previews), `annotations.clear`, `angle`, and click ripples; capture-visible (`WDA_NONE`) so the model can visually verify its own annotations.
  - **Interactive `.skydivecanvas` Windows**: Full `canvas` and `canvas.list` protocol support with freehand user drawing, clear, and `.skydivecanvas` + PNG export.
  - **Local Sandboxed VFS, `VFSPatch` & Native Popups**: Manages `preferences.md`, `memory.md`, and `task<N>/notes.md` with atomic `*** Begin Patch` patching, `task.activate` / `task.dismiss` / `task.finish` lifecycle, `computer.label.updated`, `tool.call` → `tool.result.submit`, native always-on-top **TaskNotes** editor popup, **Feedback** diagnostics popup, context menu, system tray, global launcher hotkey (`Ctrl+Alt+Space`), and synthesized chime feedback.
- **Dual-Theme Glassmorphism & Bundled Open-Source Apple-Like Typography**
  - Pure Rust 2D SDF premultiplied-ARGB frosted glass rendering (`UpdateLayeredWindow`) in **Midnight Obsidian (Dark)** and **Porcelain Mist (Light)** themes with an animated 6-petal Skydive Blossom orb, bottom `SubmissionGlow`, inline reasoning effort chip (`Low`/`Med`/`High`/`XHi`), 4-bar voice waveform, and automatic `WDA_EXCLUDEFROMCAPTURE` capture exclusion.
  - Bundles SIL OFL 1.1 **Inter v4.1** (open-source counterpart to Apple SF Pro) and **JetBrains Mono** directly inside `OpenMohangDive.exe` via Win32 `AddFontMemResourceEx` and local `/assets/fonts/` routes, paired with baseline-aligned **Noto Sans SC** (PingFang-like open-source CJK) for 100% offline macOS-grade typography.
- **Built-in Local Web Control Center ("Skydive Flight Deck")**
  - Pure Rust embedded server listening on `http://127.0.0.1:17891` with 6 tabs: Overview & High-Risk Audit, Platform, VFS Memory & Task Notes, Canvas & Screen Annotations, Safety Policy & Settings, and Feedback & Diagnostic Logs.
  - Set the sub2api platform URL and API key in the panel; the key is only ever shown masked.
- **Reliable `rustls` HTTP/2 Signaling & Low-Latency Real-Time A/V**
  - Automatically reads `HTTPS_PROXY` / `ALL_PROXY` / `HTTP_PROXY` and Windows WinINet proxy settings with IPv4 direct binding, 150 ms local proxy probing, 3.5 s fast failover, and automatic `Bearer` token redaction.
  - Native Win32 GDI / `PrintWindow` capture → zero-latency H.264 + 48 kHz mono PCM16 FIFO `WaveIn` / WASAPI audio → built-in pure-Rust WebRTC (`webrtc-rs`) with Opus voice, with full RTCP PLI, `inspect` fences, and streaming `computer.commands` execution.

---

## sub2api Platform Access

OpenMohangDive needs only two things to connect: a **platform URL** and an **API key**. The sub2api deployment must expose `POST /realtime/sd`. The client holds only the platform API key and never touches upstream accounts.

The bootstrap runs over HTTPS; video, audio and commands run over UDP. Both must be reachable.

### Configuration

URL and key are each resolved as environment variable → `settings.json` → default.

| Setting | `settings.json` field | Environment variable | Default |
| --- | --- | --- | --- |
| Platform URL | `platform_url` | `OPENMOHANGDIVE_PLATFORM_URL` | `https://mohang.cc` |
| API key | `platform_api_key` | `OPENMOHANGDIVE_PLATFORM_KEY` | none, required |
| Model | `model` | none | `sd-fast` |
| Reasoning effort | `reasoning` | none | `low` |
| Proxy | `proxy_override` | none | auto-detect; `direct` forces a direct connection |

`settings.json` lives in `%APPDATA%\OpenMohangDive\` (or `OPENMOHANGDIVE_HOME`). You can also enter the key in the floating pill (click the sliders icon, paste, press Enter) or on the **Platform** tab of the Web panel.

On launch the pill checks the API key first, then microphone access:

- If there is no API key, the input box becomes the key field: paste the key and press Enter. Until a key is saved, a button below it stays visible and opens the platform website. Text you already typed is kept. The Web panel also jumps to the **Platform** tab.
- If Windows privacy settings block the microphone, the pill says so and its button opens the system settings page. Dismiss it with × to keep using text input.

- The URL must be `https`; `http` is allowed only for `127.0.0.1`, `localhost` and `[::1]`.
- A trailing `/` or `/v1` is stripped. Credentials, query strings and `#` are rejected.
- The API key may contain only visible ASCII characters, with no inner spaces.
- The API key is stored in plain text in `settings.json`; do not share that file.

### Connection behaviour

- One request per session, authenticated with `Authorization: Bearer <platform API key>`.
- 30 s timeout, 1 MiB response limit, redirects are not followed.
- Another network route is tried only when the platform cannot be reached; a request that was sent and then timed out or broke is not retried, to avoid creating duplicate sessions.
- `session.created` must arrive within 8 s after the answer is applied.

### Error messages (shown in Chinese)

| Status | Meaning |
| --- | --- |
| 401 | Invalid platform API key; enter it again |
| 402 | Insufficient platform balance |
| 403 | Access denied: insufficient balance or group not enabled |
| 404 | Wrong platform URL, or the feature is not enabled |
| 429 | Platform busy or concurrency limit reached |
| 503 | Realtime session service unavailable |
| other 5xx | The platform failed to reach its upstream |
| other | Request not accepted; see the log |

### Local Web Panel

Served at `http://127.0.0.1:17891`. Right-click the pill and open the Web console, or use the command line:

- `OpenMohangDive.exe --panel`: start the pill and open the panel in the browser.
- `OpenMohangDive.exe --panel-only`: run only the panel.
- `OpenMohangDive.exe --panel-port <PORT>`: custom port (default `17891`, falls back to a free loopback port).

The panel binds to `127.0.0.1` only, validates the `Host` / `Origin` headers, and never returns the plaintext API key.

> Upgrading from OpenDive or MohangDive: environment variables now use the `OPENMOHANGDIVE_` prefix (the old `MOHANGDIVE_` ones are ignored) and the data directory is now `%APPDATA%\OpenMohangDive\`; settings, notes and recordings in the old directory are not migrated. The old `%APPDATA%\OpenDive\accounts.json` contains account tokens, is no longer used, and can be deleted.

---

## Project Structure

```text
OpenMohangDive/
├── build.rs                   # Embeds the app icon, version info & Common Controls v6 manifest
├── Cargo.toml
├── LICENSE
├── README.md                  # English documentation (default)
├── README.zh-CN.md            # Simplified Chinese documentation
├── assets/
│   ├── logo/                  # App logo (ico / svg / png)
│   └── fonts/                 # Bundled SIL OFL 1.1 Inter v4.1 & JetBrains Mono fonts
├── crates/                    # Workspace media transport & H.264 review helper crates
├── docs/
│   └── screenshots/           # UI & high-risk audit showcase screenshots
├── scripts/
│   ├── fetch_ffmpeg.ps1       # Downloads and verifies the ffmpeg shipped in the release ZIP
│   └── e2e_workbench.py       # Native Win32 end-to-end verification workbench
└── src/
    ├── main.rs                # CLI parser, preview flags & GUI / Headless / Panel-Only entry points
    ├── core/
    │   ├── logx.rs            # UTF-8 logger with automatic Bearer token redaction
    │   ├── proxy.rs           # Env var and Windows WinINet registry proxy detection
    │   ├── recorder.rs        # Full-lifecycle async Debug recorder (H.264 / WAV / JSONL)
    │   ├── safety.rs          # Three-layer High-Risk Action Audit Engine & ReviewBroker
    │   ├── settings.rs        # AppSettings, data directory and shared process state
    │   ├── session.rs         # Async session orchestrator (WebRTC / A/V / commands / safety / tools)
    │   └── vfs.rs             # Local sandboxed VFS, atomic VFSPatch applier, tasks & feedback store
    ├── net/
    │   ├── lora.rs            # Optional LoRA / custom gateway health & bridge support
    │   ├── rtc.rs             # WebRTC peers based on webrtc-rs (direct & TURN relay)
    │   ├── sub2api.rs         # Platform access: config, URL/key validation, bootstrap & errors
    │   └── signaling.rs       # rustls HTTP/2 signaling client with fast failover & bootstrap extensions
    ├── media/
    │   ├── audio.rs           # 48 kHz mono PCM16 FIFO live microphone streamer
    │   ├── capture.rs         # Desktop/window capture + H.264 encoder pipe + PNG export
    │   ├── frame_authority.rs # Exact-frame fence & inspect observation coordination
    │   └── source_roi.rs      # ROI / frame crop coordinate utilities
    ├── input/
    │   ├── protocol.rs        # Streaming computer.commands aggregator and NTP result builder
    │   ├── keymap.rs          # Windows virtual-key mapping and SendInput / child-window hit testing
    │   ├── pointer_guard.rs   # Pointer safety and focus preservation guard
    │   └── executor.rs        # Full Skydive command engine (input, confirm, drawing, ink, canvas, VFS)
    ├── platform/
    │   └── win32.rs           # Zero-bloat Win32 FFI bindings (menus, hotkeys, tray, fonts, GDI)
    ├── ui/
    │   ├── mod.rs             # Dual-theme floating capsule, NoticePill/TaskPill, context menu & tray
    │   ├── render.rs          # Pure Rust 2D SDF glass rasterizer & Inter+Noto Sans SC dual-font engine
    │   ├── review_modal.rs    # Custom frosted-glass High-Risk Audit & ClickPause review modal
    │   ├── overlay.rs         # Full-screen transparent DrawingScene, RasterInk & confirm reticle overlay
    │   ├── canvas.rs          # Interactive .skydivecanvas floating workspace windows
    │   └── popups.rs          # Native Win32 TaskNotes (VFS editor) and Feedback diagnostics popups
    └── web/
        ├── mod.rs             # Loopback HTTP/1.1 API server + offline font asset routes
        └── panel.html         # 6-tab "Skydive Flight Deck" Web Control Center
```

---

## Platform Support & Requirements

### Platform Support

- **Supported**: **Windows 10 / 11 (x64) only**.
- **Not yet supported**: **macOS and Linux clients**. Desktop capture, audio input, input injection, and transparent always-on-top rendering call Win32 APIs directly. The core Rust logic and Skydive protocol layer remain cleanly decoupled for future cross-platform media/input backends.

### Requirements

1. **OS**: Windows 10 / 11 (64-bit x64).
2. **Platform access**: a sub2api platform URL that serves `POST /realtime/sd`, plus its API key.
3. **FFmpeg**: included in the release ZIP, nothing to install. For the standalone executable or your own build, put `ffmpeg.exe` next to `OpenMohangDive.exe`, add it to `PATH`, or set `FFMPEG_PATH`.

WebRTC is built in; OpenAI Codex Desktop is not required. Platform audio and video use UDP only, so allow outbound UDP in your firewall and proxy.

---

## Download Prebuilt Release (Recommended)

No Rust toolchain required — grab the latest CI-built Windows x64 binary directly from **[GitHub Releases](https://github.com/TeetotalFrank/OpenMohangDive/releases/latest)**:

1. Download **`OpenMohangDive-<version>-windows-x64.zip`** (recommended, includes ffmpeg) and **extract everything**. **`OpenMohangDive-windows-x64.exe`** is the single-file version without ffmpeg, which you then install yourself.
2. Double-click `OpenMohangDive.exe` to launch the always-on-top floating capsule (click the sliders icon to enter the platform API key; right-click for tools and the local Web panel).
3. Verify file integrity optionally via the accompanying `SHA256SUMS.txt`.

> Releases are automatically built, tested, and published by GitHub Actions ([`.github/workflows/release.yml`](.github/workflows/release.yml)) on every `v*` tag push.

---

## Build & Test (From Source)

Verified with the Rust `stable-x86_64-pc-windows-msvc` toolchain. Compiling the bundled Opus encoder also requires the Visual Studio C++ build tools and CMake on `PATH`; if Visual Studio includes the CMake component, its "x64 Native Tools Command Prompt" provides both.

```powershell
# Formatting and static checks (zero warnings)
cargo fmt --check
cargo clippy --all-targets -- -D warnings

# Run unit tests
cargo test

# Build optimized single-file release binary (includes bundled offline fonts)
cargo build --release

# Download and verify ffmpeg next to the binary (skip if ffmpeg is already installed)
powershell -ExecutionPolicy Bypass -File scripts\fetch_ffmpeg.ps1 -OutDir target\release
```

The release executable is written to `target\release\OpenMohangDive.exe`.

---

## Usage

### 1. Floating Pill Mode (Default)

Double-click `target\release\OpenMohangDive.exe`:

| Action | Description |
| --- | --- |
| Type a task and press **Enter** (or click the dark round button) | Start a live screen + voice session |
| Type and press **Enter** while a session is running | Send a live steering instruction (`input.text.append`) |
| Click the microphone button | Toggle mic / mute (with real-time volume pulse) |
| Click the sliders icon | Enter the platform API key: paste, press Enter to save, Esc to cancel (with no key saved yet, Esc only clears the field) |
| Right-click the pill | Open the menu (includes the Web panel, `http://127.0.0.1:17891` by default) |
| Press **Esc** | Clear the input box; stop the active session if empty |
| Drag any blank area of the pill | Reposition the always-on-top floating pill |
| Click `Retry` | Reconnect with the same task prompt |
| **Double-click the bottom status bar** | Open the full diagnostic log `OpenMohangDive.log` in Notepad |
| Click `×` in the top-right corner | Stop the session and exit |

### 2. Panel-Only & Headless CLI Mode

```powershell
# Run only the local Web management panel and open it in the browser
.\target\release\OpenMohangDive.exe --panel-only --panel --panel-port 17891

# Run a headless automated task
.\target\release\OpenMohangDive.exe --headless --prompt "Open Notepad and type Hello" --timeout 30
```

Common flags:

```text
--panel                    Automatically open the built-in Web panel in the browser on startup
--panel-only               Run only the local Web management panel (no floating pill)
--panel-port <PORT>        Local port for the Web panel (default: 17891)
--headless                 Run without the floating pill and print a JSON summary on exit
--prompt <TEXT>            Initial task prompt
--model <MODEL>            Override model name (default from panel config: sd-fast)
--reasoning <LEVEL>        Reasoning effort: low | medium | high (default: low)
--fps <N>                  Video streaming FPS 1..30 (default: 8)
--window-title <TITLE>     Bind to a specific Win32 window (PrintWindow capture mode)
--proof-file <PATH>        Auto-stop once this JSON file reports verified=true
--save-frame <PATH.png>    Save the final captured frame on exit
--timeout <SECS>           Maximum runtime in seconds for headless or panel-only mode
--no-mic                   Disable microphone capture
--debug                    Enable full-lifecycle Debug recording (H.264, 48 kHz WAV & JSONL trace)
--debug-dir <DIR>          Custom output directory for Debug recordings (implies --debug)
--log <PATH>               Custom log file path
-h, --help                 Print CLI help
```

### 3. Debug Recording Mode

Enable full-lifecycle recording via `--debug` / `--debug-dir <DIR>`, or by toggling **Debug Recording** under **Session & Network Settings** in the Web panel. Recording writes asynchronously on a dedicated background thread with zero blocking on live streaming or input execution, creating a per-session directory `session_<YYYYMMDD_HHMMSS>_<id>/`:

| File | Description |
| --- | --- |
| `manifest.json` | Session metadata (model, FPS, video/screen geometry, timestamps, media stats, exit summary — **never contains tokens**) |
| `events.jsonl` | Timeline aligned by monotonic `t_ms`, NTP timestamps, and `video_frame_idx` (signaling summaries, raw `rtc.recv`/`rtc.send` JSON, cursor & results before/after every `cmd.exec`, `audio.sync`, periodic RTT stats) |
| `video.h264` | Exact Annex-B H.264 bitstream pushed to WebRTC (zero re-encoding, compact, identical to what the remote model sees) |
| `video_frames.jsonl` | Per-frame timestamp and byte-offset index (`frame_idx`, `t_ms`, `ntp_ms`, `byte_offset`, `is_idr`, `pli_replay`) |
| `audio.wav` | Standard 48 kHz mono 16-bit PCM WAV strictly aligned to the session timeline (zero-padded during silence, playable or ready for audio models) |

```powershell
# Enable Debug recording from the CLI
.\target\release\OpenMohangDive.exe --debug --debug-dir D:\openmohangdive_recordings

# Losslessly mux the recording into a playable MP4 with audio using FFmpeg
ffmpeg -r 8 -i video.h264 -i audio.wav -c:v copy -c:a aac -shortest session.mp4
```

### 4. End-to-End Verification Workbench

The repository includes a native Win32 interactive workbench at [scripts/e2e_workbench.py](scripts/e2e_workbench.py) to verify the full closed loop (*click generate → read dynamic text → type character by character → click submit & verify*):

```powershell
# Terminal 1: start the verification workbench
python scripts\e2e_workbench.py

# Terminal 2: run OpenMohangDive to complete verification automatically
.\target\release\OpenMohangDive.exe --headless --no-mic `
  --window-title "Skydive E2E Verification Workbench" `
  --proof-file scripts\skydive_e2e_proof.json `
  --timeout 55 `
  --prompt "Click [1] GENERATE CODE, read the generated SKY-XXXX code, type it into the white input box, click [2] SUBMIT, and stop once VERIFIED PASSED appears."
```

---

## Troubleshooting

- **`ffmpeg.exe` is missing**: download the ZIP and extract everything. Do not run the program from inside the ZIP or move `OpenMohangDive.exe` on its own. For the standalone executable, install FFmpeg (e.g., `winget install Gyan.FFmpeg`) and ensure it is on `PATH`, or set `FFMPEG_PATH`.
- **Invalid key, insufficient balance or platform busy**: see the error table above; the server's original error text is written to the log.
- **"Audio/video channel blocked"**: the bootstrap succeeded but UDP is not reachable. Turn off the proxy's TUN mode or allow outbound UDP in the firewall.
- **Inspect detailed network and command logs**: Double-click the bottom status bar of the floating pill, expand the redacted diagnostic log section at the bottom of the Web panel, or open `OpenMohangDive.log` next to `OpenMohangDive.exe` (all `Bearer` tokens are redacted automatically).

---

## Acknowledgements

This project is built on **[MARYCOMPLEX/OpenDive](https://github.com/MARYCOMPLEX/OpenDive)**. Many thanks to the original author for the open-source work.

Inspired and supported by discussions on network troubleshooting, protocol analysis, and engineering sharing in the **[Linux DO community](https://linux.do/)**.

---

## Disclaimer & License

- OpenMohangDive is an independent, community-developed experimental third-party client and is not affiliated with OpenAI. Use it only with accounts and devices you are authorized to access, and comply with the terms of the platform you connect to and of OpenAI.
- Released under the [MIT License](LICENSE). Bundled open-source fonts (**Inter v4.1** and **JetBrains Mono**) are licensed under the **SIL Open Font License 1.1** (see [assets/fonts/OFL-Inter.txt](assets/fonts/OFL-Inter.txt)). The `ffmpeg.exe` in the release ZIP is a separate program under GPL v3. Other third-party licenses are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
