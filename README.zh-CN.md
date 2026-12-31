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

[English](README.md) | **简体中文**

**OpenMohangDive**（程序名 `OpenMohangDive.exe`）是一款用纯 Rust 编写的高性能 **Windows 桌面**客户端，使用 Skydive 实时屏幕视觉与语音计算机操控（Computer-Use）协议。现已完整对齐官方 `Skydive.exe` 全量工具与原生弹窗体系 —— 内置**三层高危操作审核弹窗**（`confirm` 确认门 + 屏幕目标瞄准环、Guardian 安全审查卡片、本地高危守卫）、**全屏透明 `DrawingScene` / `RasterInk` 标注层**、**交互式 `.skydivecanvas` 画布窗**、**本地沙箱 VFS 与 `TaskNotes` / `Feedback` 原生弹窗**、**内嵌开源类苹果字体**（**Inter v4.1** + **Noto Sans SC** + **JetBrains Mono**），以及 **Skydive Flight Deck 本地控制中心**。通过 sub2api 平台接入，只需平台地址和 API Key。

---

## 界面预览（Screenshots）

### Skydive Flight Deck 本地控制中心
<p align="center">
  <img src="docs/screenshots/panel-dark-audit.png" alt="OpenMohangDive Skydive Flight Deck 控制中心" width="96%" />
</p>

### 原生高危操作安全审核弹窗（暗夜黑曜石 & 浅瓷柔雾双主题）
<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/screenshots/audit-modal-dark.png" alt="高危操作审核弹窗（暗色）" width="100%" /><br/>
      <sub><b>暗夜黑曜石玻璃（Dark）</b> — Tab 放行 · Esc 拦截取消</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/screenshots/audit-modal-light.png" alt="高危操作审核弹窗（浅色）" width="100%" /><br/>
      <sub><b>浅瓷柔雾玻璃（Light）</b> — 联动屏幕坐标脉冲瞄准环</sub>
    </td>
  </tr>
</table>

### 原生置顶悬浮胶囊、`TaskPill` 与 Guardian 安全拦截 `NoticePill`
<table>
  <tr>
    <td width="33%" align="center">
      <img src="docs/screenshots/capsule-dark-live.png" alt="悬浮胶囊运行态与 TaskPill" width="100%" /><br/>
      <sub><b>运行态 TaskPill</b> · 底部流光条 + 笔记入口</sub>
    </td>
    <td width="33%" align="center">
      <img src="docs/screenshots/capsule-dark-safety.png" alt="Guardian 安全拦截 NoticePill" width="100%" /><br/>
      <sub><b>安全拦截 NoticePill</b> · 红标已拦截 + 一键审核</sub>
    </td>
    <td width="33%" align="center">
      <img src="docs/screenshots/capsule-light-idle.png" alt="浅色主题悬浮胶囊" width="100%" /><br/>
      <sub><b>浅瓷主题胶囊</b> · Inter + 思源黑体混排</sub>
    </td>
  </tr>
</table>

> **平台支持说明（Platform Support）**  
> **OpenMohangDive 目前仅支持 Windows（Windows 10 / 11 x64）平台**，暂不支持 macOS 与 Linux 客户端。原因在于桌面采集、键鼠输入执行、置顶悬浮窗渲染直接基于原生 Win32 API（GDI / `PrintWindow` / `WaveIn` / `SendInput` / `UpdateLayeredWindow`）。核心 Rust 协议模块（平台接入、信令层、`computer.commands` 聚合器与本地 Web 面板）已保持平台解耦设计，便于未来扩展跨平台后端。

> **为什么需要 OpenMohangDive？**  
> 官方 Windows 版 `Skydive.exe` 存在若干已知网络层问题（启动时剥离代理环境变量、底层 `FoundationNetworking` + Windows Schannel 忽略系统代理并容易在代理/TUN 环境下触发 TLS 重协商失败、无重试且吞掉全部报错仅显示 `Couldn't connect to Skydive`、无本地诊断日志）。OpenMohangDive 使用 `rustls` + `HTTP/2` 重写了信令层与全套交互客户端，在代理和 TUN 环境下也能稳定、低延迟地建连。

---

## 核心特性

- **三层高危操作安全审核弹窗与防误操作门控**
  - **服务端 `computer.confirm`（ClickPause 确认门）**：在屏幕目标 `(X, Y)` 渲染脉冲倒计时瞄准环并弹出磨砂玻璃审核卡片；支持 `Tab` 立即放行（`continued`）、倒计时自动继续（`elapsed`）或严格显式审核模式（`confirm_explicit`）、`Esc` / `confirm.cancel` 秒级拦截（`cancelled`）。
  - **服务端 `computer.safety.started` / `finished`（Guardian 安全审查）**：彻底替代简陋系统弹窗，审核中显示蓝盾 `NoticePill`，拦截时展示暗炭底红标 `已拦截` 胶囊并弹出定制审核卡片（支持一键采纳安全替代方案）。
  - **可配置本地高危守卫（`high_risk` / `strict` / `server_only`）**：自动识别 `Shift+Delete`、`Alt+F4`、`Ctrl+Shift+Delete`、`Win+R`、危险终端命令（`rm -rf` / `format` / `diskpart` / `reg delete` 等）及支付/卸载敏感上下文，提供「放行继续」「拦截取消」「本轮信任」，与 Web 控制台实时双向联动并持久化审计日志。
- **完整对齐官方 Skydive 工具链与原生弹窗体系**
  - **全屏透明标注层（`DrawingScene` & `RasterInk`）**：支持 `box` / `fill` / `rect` / `line` / `platter` / `circle` / `arc` / `polyline` / `label` / `ink`（`pen..pen7` / `bg` / `text1` / `eraser` 与流式预览）/ `annotations.clear` / `angle` / 点击波纹，默认入画（`WDA_NONE`）供模型视觉自检。
  - **交互式 `.skydivecanvas` 画布窗**：完整对齐 `canvas` 与 `canvas.list`，支持手绘批注、清空及 `.skydivecanvas` + PNG 导出。
  - **本地沙箱 VFS、`VFSPatch` 与原生工具弹窗**：支持 `preferences.md` / `memory.md` / `task<N>/notes.md` 沙箱存储与原子 `*** Begin Patch` 补丁、`task.activate` / `task.dismiss` / `task.finish`、`computer.label.updated`、`tool.call` → `tool.result.submit`，内置原生置顶 **TaskNotes** 编辑器弹窗、**Feedback** 诊断反馈弹窗、右键快捷菜单、系统托盘、全局呼出热键（默认 `Ctrl+Alt+Space`）与合成提示音。
- **双主题磨砂玻璃 UI 与内嵌开源类苹果字体**
  - 纯 Rust 2D SDF 预乘 ARGB 渲染（`UpdateLayeredWindow`），支持 **Midnight Obsidian（暗夜黑曜石）** 与 **Porcelain Mist（浅瓷柔雾）** 双主题，自绘 6 瓣 Blossom 旋转光球、底部 `SubmissionGlow` 流光、内联推理档位芯片（`Low`/`Med`/`High`/`XHi`）与 4 柱动态语音波形，自动 `WDA_EXCLUDEFROMCAPTURE` 截屏隐身。
  - 直接内嵌 SIL OFL 1.1 开源字体 **Inter v4.1**（对标 Apple SF Pro）与 **JetBrains Mono**（对标 SF Mono），Win32 通过 `AddFontMemResourceEx` 内存加载并结合基线对齐双字体引擎配对开源 **Noto Sans SC（思源黑体）**，Web 端离线提供 `/assets/fonts/`，100% 无外网依赖。
- **内置 6 标签 Web 控制中心（Skydive Flight Deck）**
  - 默认监听 `http://127.0.0.1:17891`，集成「总览与高危审核 / 平台接入 / 任务笔记与 VFS / 画布与屏幕标注 / 安全策略与设置 / 反馈与诊断日志」六大面板。
  - 在面板中填写 sub2api 平台地址与 API Key，Key 只以掩码显示。
- **高可靠 `rustls` HTTP/2 信令与低延迟音视频流**
  - 自动读取环境变量及 Windows WinINet 系统代理，支持 IPv4 强制直连、150 ms 代理探测、3.5 s 快速故障切换与 `Bearer` 令牌自动脱敏。
  - 原生 Win32 GDI / `PrintWindow` 采集 → 低延迟 H.264 与 48 kHz 单声道 PCM16 FIFO 音频推流 → 内置纯 Rust WebRTC（`webrtc-rs`，语音为 Opus），完整支持 RTCP PLI、`inspect` 帧栅栏与流式 `computer.commands` 执行。

---

## sub2api 平台接入

OpenMohangDive 接入 sub2api 只需要两项：**平台地址**和 **API Key**。对接的 sub2api 须提供 `POST /realtime/sd` 接口。客户端只持有平台 API Key，不接触上游账号。

建连走 HTTPS，画面、语音和指令走 UDP，两者都要能通。

### 配置

地址和 Key 各自按“环境变量 → `settings.json` → 默认值”的顺序取值。

| 配置 | `settings.json` 字段 | 环境变量 | 默认值 |
| --- | --- | --- | --- |
| 平台地址 | `platform_url` | `OPENMOHANGDIVE_PLATFORM_URL` | `https://mohang.cc` |
| API Key | `platform_api_key` | `OPENMOHANGDIVE_PLATFORM_KEY` | 无，必须填写 |
| 模型 | `model` | 无 | `sd-fast` |
| 推理强度 | `reasoning` | 无 | `low` |
| 网络代理 | `proxy_override` | 无 | 自动检测；填 `direct` 强制直连 |

`settings.json` 位于 `%APPDATA%\OpenMohangDive\`，设置了 `OPENMOHANGDIVE_HOME` 时改用该目录。API Key 也可以在浮窗里填写（点击滑块图标，粘贴后按回车），或在 Web 管理面板的「平台接入」页填写。

浮窗启动时先检查 API Key，再检查麦克风授权：

- 没有 API Key 时，输入框会直接变成 Key 填写框，粘贴后按回车保存。保存之前，下方一直显示「去获取」按钮，点击打开平台网站；已输入的任务会保留。Web 面板也会自动跳到「平台接入」页。
- 麦克风被 Windows 隐私设置禁止时会提示，点「去设置」直接打开系统设置页；点 × 跳过后仍可打字使用。

- 地址必须是 `https`，只有本机地址（`127.0.0.1`、`localhost`、`[::1]`）可以用 `http`。
- 地址末尾的 `/` 或 `/v1` 会自动去掉；不能带用户名、密码、查询参数或 `#`。
- API Key 只能包含可见的英文字符，中间不能有空格。
- API Key 以明文保存在 `settings.json`，不要把该文件发给别人。

### 建连行为

- 每次开始会话发送一次请求，`Authorization: Bearer <平台 API Key>`。
- 单次请求最长等待 30 秒，响应体上限 1 MiB，不跟随重定向。
- 只有连不上平台时才换线路重试；请求发出后超时或中断不会自动重试，避免重复创建会话。
- 应用 answer 后 8 秒内须收到 `session.created`。

### 错误提示

| 状态码 | 界面提示 |
| --- | --- |
| 401 | 平台 API Key 无效，请点击设置按钮重新填写 |
| 402 | 平台余额不足，请充值后重试 |
| 403 | 平台拒绝访问：余额不足或分组未开放 |
| 404 | 平台地址不对，或平台未开放此功能 |
| 429 | 平台繁忙或已达并发上限，请稍后重试 |
| 503 | 平台的实时会话服务暂不可用 |
| 其他 5xx | 平台连接上游失败，请稍后重试 |
| 其他 | 平台未接受此请求，详情见日志 |

### 本地 Web 管理面板

默认地址 `http://127.0.0.1:17891`。在浮窗上单击右键选择「打开 Web 管理控制台」，或使用命令行：

- `OpenMohangDive.exe --panel`：启动浮窗的同时在浏览器打开面板。
- `OpenMohangDive.exe --panel-only`：仅运行面板（不启动浮窗）。
- `OpenMohangDive.exe --panel-port <PORT>`：自定义端口（默认 `17891`，被占用时回退到其他回环端口）。

面板只监听 `127.0.0.1`，校验 `Host` / `Origin` 请求头，接口永远不返回明文 API Key。

> 从 OpenDive 或 MohangDive 升级：环境变量前缀改为 `OPENMOHANGDIVE_`（旧的 `MOHANGDIVE_` 不再生效），配置目录改为 `%APPDATA%\OpenMohangDive\`，旧目录里的设置、笔记和录像不会自动迁移。旧的 `%APPDATA%\OpenDive\accounts.json` 含账号令牌，不再使用，可自行删除。

---

## 目录结构

```text
OpenMohangDive/
├── build.rs                   # 写入程序图标、版本信息与 Common Controls v6 声明
├── Cargo.toml
├── LICENSE
├── README.md                  # 英文说明文档（默认）
├── README.zh-CN.md            # 简体中文说明文档
├── assets/
│   ├── logo/                  # 程序 logo（ico / svg / png）
│   └── fonts/                 # 内嵌 SIL OFL 1.1 Inter v4.1 与 JetBrains Mono 开源字体
├── crates/                    # 本地媒体传输与 H.264 编解码辅助 crate
├── docs/
│   └── screenshots/           # 界面与高危审核弹窗预览截图
├── scripts/
│   ├── fetch_ffmpeg.ps1       # 下载并校验随发布包附带的 ffmpeg
│   └── e2e_workbench.py       # 原生 Win32 端到端闭环验证工作台
└── src/
    ├── main.rs                # CLI 参数解析、界面预览参数与 GUI / Headless / Panel-Only 入口
    ├── core/
    │   ├── logx.rs            # 自动脱敏（Bearer Redaction）的 UTF-8 日志器
    │   ├── proxy.rs           # 环境变量与 Windows WinINet 注册表代理探测
    │   ├── recorder.rs        # Debug 全生命周期异步录制器（H.264 / WAV / JSONL）
    │   ├── safety.rs          # 三层高危操作审核引擎与 ReviewBroker 跨线程协调器
    │   ├── settings.rs        # AppSettings、数据目录与进程内共享状态
    │   ├── session.rs         # 异步会话编排（WebRTC / 音视频 / 指令 / 安全审查 / 工具回传）
    │   └── vfs.rs             # 本地沙箱 VFS、原子 VFSPatch 补丁引擎、任务与反馈归档
    ├── net/
    │   ├── lora.rs            # 可选自定义网关健康检查与桥接支持
    │   ├── rtc.rs             # 基于 webrtc-rs 的 WebRTC 会话（直连与 TURN 中继）
    │   ├── sub2api.rs         # 平台接入：配置解析、地址/Key 校验、建连与错误提示
    │   └── signaling.rs       # rustls HTTP/2 信令客户端、快速故障切换与完整扩展能力声明
    ├── media/
    │   ├── audio.rs           # 48 kHz 单声道 PCM16 FIFO 麦克风实时推流
    │   ├── capture.rs         # 桌面/窗口采集 + H.264 管道 + PNG 导出
    │   ├── frame_authority.rs # 精确帧栅栏与 inspect 观测同步
    │   └── source_roi.rs      # ROI 与画面裁剪坐标映射
    ├── input/
    │   ├── protocol.rs        # computer.commands 流式聚合器与 NTP 结果构造
    │   ├── keymap.rs          # Windows 虚拟键映射与 SendInput / 子窗口命中
    │   ├── pointer_guard.rs   # 指针安全与焦点保护守卫
    │   └── executor.rs        # 全量 Skydive 指令执行引擎（键鼠/确认门/标注/墨迹/画布/VFS）
    ├── platform/
    │   └── win32.rs           # 零冗余 Win32 FFI 声明（菜单/热键/托盘/内存字体/GDI）
    ├── ui/
    │   ├── mod.rs             # 双主题磨砂悬浮胶囊、NoticePill/TaskPill、右键菜单与托盘
    │   ├── render.rs          # 纯 Rust 2D SDF 光栅化与 Inter + 思源黑体双字体混排引擎
    │   ├── review_modal.rs    # 自绘磨砂玻璃高危操作审核与 ClickPause 确认弹窗
    │   ├── overlay.rs         # 全屏透明 DrawingScene / RasterInk 标注层与目标瞄准环
    │   ├── canvas.rs          # 交互式 .skydivecanvas 浮动协作画布窗
    │   └── popups.rs          # 原生 Win32 TaskNotes（VFS 记忆编辑）与 Feedback 反馈弹窗
    └── web/
        ├── mod.rs             # 127.0.0.1 HTTP/1.1 控制中心后端与离线字体静态路由
        └── panel.html         # 6 标签「Skydive Flight Deck」单页 Web 控制中心
```

---

## 平台支持与运行环境（Platform Support & Requirements）

### 平台支持（Platform Support）

- **当前支持**：**仅支持 Windows（Windows 10 / 11 x64）**。
- **暂不支持**：**macOS 与 Linux 客户端尚未支持**。当前桌面采集、音频输入、键鼠注入、透明置顶浮窗均直接调用 Win32 API；核心 Rust 业务逻辑与 Skydive 协议层已按模块清晰解耦，保留了未来接入跨平台媒体/输入后端的扩展空间。

### 运行环境要求（Requirements）

1. **操作系统**：Windows 10 / 11（64 位 x64）。
2. **平台接入**：一个提供 `POST /realtime/sd` 的 sub2api 平台地址及其 API Key。
3. **FFmpeg**：发布的 zip 压缩包已附带，无需安装。使用单文件版或自行编译时，需将 `ffmpeg.exe` 放在程序同目录、加入 `PATH`，或通过 `FFMPEG_PATH` 指定路径。

WebRTC 已内置，无需安装 OpenAI Codex 桌面版。连接平台时音视频只走 UDP，请在防火墙和代理中放行出站 UDP。

---

## 下载预编译发行版（推荐）

无需安装 Rust 工具链，直接前往 **[GitHub Releases](https://github.com/TeetotalFrank/OpenMohangDive/releases/latest)** 下载 CI 自动编译发布的 Windows x64 绿色发行版：

1. 下载 **`OpenMohangDive-<version>-windows-x64.zip`**（推荐，已附带 ffmpeg），并**全部解压**。也可下载 **`OpenMohangDive-windows-x64.exe`**（单文件版，不含 ffmpeg，需自行安装）。
2. 双击 `OpenMohangDive.exe` 即可启动置顶磨砂悬浮胶囊（点击右侧滑块图标填写平台 API Key；右键浮窗打开工具菜单与本地控制中心）。
3. 可选使用同页面附带的 `SHA256SUMS.txt` 校验文件完整性。

> 每次推送 `v*` 标签（或在 Actions 中手动触发）时，GitHub Actions（[`.github/workflows/release.yml`](.github/workflows/release.yml)）会自动在 `windows-latest` 上完成单元测试、Release 编译、打包与发布。

---

## 从源码编译与测试

已在 Rust `stable-x86_64-pc-windows-msvc` 工具链下完成验证。编译内置的 Opus 编码器还需要 Visual Studio C++ 生成工具，以及 `PATH` 中的 CMake；安装了 CMake 组件的 Visual Studio，其「x64 Native Tools Command Prompt」已同时提供两者。

```powershell
# 代码格式与静态检查（零警告）
cargo fmt --check
cargo clippy --all-targets -- -D warnings

# 运行单元测试
cargo test

# 编译优化后的单文件发布版（内置离线开源字体）
cargo build --release

# 下载并校验 ffmpeg，放到程序同目录（已安装 ffmpeg 可跳过）
powershell -ExecutionPolicy Bypass -File scripts\fetch_ffmpeg.ps1 -OutDir target\release
```

编译产物位于 `target\release\OpenMohangDive.exe`。

---

## 使用说明

### 1. 浮窗交互模式（默认）

直接双击运行 `target\release\OpenMohangDive.exe`：

| 操作 | 功能 |
| --- | --- |
| 输入任务后按 **Enter** 或点击深色圆形按钮 | 启动实时屏幕 + 语音会话 |
| 会话运行中继续输入文字并按 **Enter** | 发送实时纠偏指令（`input.text.append`） |
| 点击麦克风按钮 | 随时切换开麦 / 静音（实时音量脉冲反馈） |
| 点击滑块图标 | 填写平台 API Key：粘贴后按回车保存，按 Esc 取消（还没有 Key 时只清空输入） |
| 右键浮窗 | 打开菜单（含 Web 管理面板，默认 `http://127.0.0.1:17891`） |
| 按 **Esc** | 清空输入框；输入框为空时停止当前会话 |
| 拖动胶囊空白区域 | 自由移动置顶浮窗位置 |
| 点击 `Retry` 按钮 | 使用原任务重试连接 |
| **双击底部状态栏** | 用记事本打开完整运行日志 `OpenMohangDive.log` |
| 点击右上角 `×` | 停止会话并退出程序 |

### 2. 独立管理面板与无头命令行模式（Panel-Only & Headless CLI）

```powershell
# 仅启动本地 Web 管理面板并在浏览器打开（不启动浮窗）
.\target\release\OpenMohangDive.exe --panel-only --panel --panel-port 17891

# 无头自动化执行任务
.\target\release\OpenMohangDive.exe --headless --prompt "打开记事本并输入 Hello" --timeout 30
```

常用参数：

```text
--panel                    启动时自动在浏览器打开内置 Web 管理面板
--panel-only               仅运行本地 Web 管理面板（不启动浮窗）
--panel-port <PORT>        指定管理面板本机端口（默认: 17891）
--headless                 无浮窗模式运行并在结束时输出 JSON 统计摘要
--prompt <TEXT>            初始任务指令
--model <MODEL>            覆盖模型名称（默认读取面板配置: sd-fast）
--reasoning <LEVEL>        推理强度 low | medium | high（默认: low）
--fps <N>                  推流帧率 1..30（默认: 8）
--window-title <TITLE>     绑定指定 Win32 窗口（PrintWindow 模式）
--proof-file <PATH>        监测到 JSON 中 verified=true 时自动收尾
--save-frame <PATH.png>    保存结束时的最后一帧截图
--timeout <SECS>           无头模式或 panel-only 模式最大运行时长（秒）
--no-mic                   禁用麦克风采集
--debug                    开启 Debug 全生命周期录制（保存 H.264 推流视频、48 kHz WAV 音频与完整 JSONL 交互）
--debug-dir <DIR>          自定义 Debug 录制保存目录（自动开启 --debug）
--log <PATH>               自定义日志文件路径
-h, --help                 显示命令行帮助信息
```

### 3. Debug 全生命周期录制模式（Debug Recording Mode）

支持通过命令行参数 `--debug` / `--debug-dir <DIR>`，或在内置 Web 管理面板「会话与网络参数」中勾选 **开启 Debug 全生命周期录制** 启用。录制完全在独立后台线程异步落盘，零阻塞实时推流与键鼠执行，单次会话自动生成独立目录 `session_<YYYYMMDD_HHMMSS>_<id>/`：

| 文件 | 说明 |
| --- | --- |
| `manifest.json` | 会话元数据（模型、FPS、视频帧与物理屏几何尺寸、起止时间戳、媒体统计与结束摘要，**绝不包含 Token 凭证**） |
| `events.jsonl` | 按单调毫秒 `t_ms`、NTP 时间戳与 `video_frame_idx` 对齐的完整事件流（信令摘要、全量原始 `rtc.recv`/`rtc.send` JSON、每条 `cmd.exec` 前后光标与结果、`audio.sync`、定期 RTT 统计） |
| `video.h264` | 实际推送至 WebRTC 的原始 Annex-B H.264 码流（零重复编码，体积小且与远端所见完全一致） |
| `video_frames.jsonl` | 逐帧精确时间戳与字节偏移索引（`frame_idx`、`t_ms`、`ntp_ms`、`byte_offset`、`is_idr`、`pli_replay`） |
| `audio.wav` | 与会话时间轴严格对齐的标准 48 kHz 单声道 16-bit PCM WAV 录音（静音时段自动填零，可直接播放或供音频模型加载） |

```powershell
# 命令行开启 Debug 录制
.\target\release\OpenMohangDive.exe --debug --debug-dir D:\openmohangdive_recordings

# 使用 FFmpeg 将录制结果无损封装为可直接播放的 MP4（含音轨）
ffmpeg -r 8 -i video.h264 -i audio.wav -c:v copy -c:a aac -shortest session.mp4
```

### 4. 端到端闭环测试工作台

仓库自带原生 Win32 交互式验证工作台 [scripts/e2e_workbench.py](scripts/e2e_workbench.py)，可自动验证「点击生成随机码 → 识别屏幕动态文本 → 逐字符键入 → 点击提交校验」完整闭环：

```powershell
# 终端 1：启动验证工作台
python scripts\e2e_workbench.py

# 终端 2：运行 OpenMohangDive 自动完成校验
.\target\release\OpenMohangDive.exe --headless --no-mic `
  --window-title "Skydive E2E Verification Workbench" `
  --proof-file scripts\skydive_e2e_proof.json `
  --timeout 55 `
  --prompt "Click [1] GENERATE CODE, read the generated SKY-XXXX code, type it into the white input box, click [2] SUBMIT, and stop once VERIFIED PASSED appears."
```

---

## 常见问题排查

- **提示缺少 `ffmpeg.exe`**：请下载 zip 压缩包并全部解压，不要在压缩包里直接双击运行，也不要单独移动 `OpenMohangDive.exe`。使用单文件版时，请安装 FFmpeg（如 `winget install Gyan.FFmpeg`）并确保其在 `PATH` 中，或设置 `FFMPEG_PATH`。
- **提示 API Key 无效、余额不足或平台繁忙**：见上文「错误提示」表；服务端返回的原始错误信息记录在日志里。
- **提示“音视频通道不通”**：建连请求已成功但 UDP 不通，请关闭代理的 TUN 模式，或在防火墙放行出站 UDP。
- **查看详细网络与指令日志**：直接双击浮窗底部状态栏、在管理面板底部展开「本地脱敏诊断日志」，或查看可执行文件同目录的 `OpenMohangDive.log`（所有 `Bearer` 令牌已自动脱敏）。

---

## 社区致谢

本项目基于 **[MARYCOMPLEX/OpenDive](https://github.com/MARYCOMPLEX/OpenDive)** 开发，感谢原作者的开源工作。

本项目在网络排障思路、客户端协议分析与分享实践上获得了 **[Linux DO 社区](https://linux.do/)** 的启发与支持。诚挚认可并推荐真诚、友善、团结、专业的技术交流社区 —— **[Linux DO](https://linux.do/)**。

---

## 免责声明与许可

- 本项目为社区独立开发的第三方实验性客户端，与 OpenAI 无任何官方关联；请仅在本人合法授权的账号与设备上使用，并遵守所接入平台及 OpenAI 的服务条款。
- 本项目基于 [MIT License](LICENSE) 开源；内嵌的开源字体（**Inter v4.1** 与 **JetBrains Mono**）遵循 **SIL Open Font License 1.1**（见 [assets/fonts/OFL-Inter.txt](assets/fonts/OFL-Inter.txt)）。发布包附带的 `ffmpeg.exe` 是独立程序，遵循 GPL v3。其他第三方许可见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
