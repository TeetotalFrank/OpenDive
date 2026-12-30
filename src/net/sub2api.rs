//! sub2api 平台接入：配置解析、地址与 Key 校验、`POST /realtime/sd` 建连和错误提示。
//!
//! 客户端只持有平台 API Key，不接触任何上游账号。

use crate::core::logx;
use crate::core::settings::AppSettings;
use crate::net::signaling::{self, SignalingAnswer};
use reqwest::Url;
use serde_json::Value;
use std::time::{Duration, Instant};

pub const DEFAULT_PLATFORM_URL: &str = "https://mohang.cc";
pub const ENV_PLATFORM_URL: &str = "OPENMOHANGDIVE_PLATFORM_URL";
pub const ENV_PLATFORM_KEY: &str = "OPENMOHANGDIVE_PLATFORM_KEY";
/// 应用 answer 后必须在此时间内收到 `session.created`。
pub const SESSION_CREATED_TIMEOUT: Duration = Duration::from_secs(8);

const REQUEST_TIMEOUT_SECS: u64 = 30;
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
const USER_AGENT: &str = concat!("OpenMohangDive/", env!("CARGO_PKG_VERSION"));

pub const MSG_HTTPS_REQUIRED: &str = "平台地址必须使用 https";
pub const MSG_BAD_URL: &str = "平台地址格式不正确";
pub const MSG_URL_EXTRAS: &str = "平台地址不能带用户名、密码、查询参数或 #";
pub const MSG_KEY_MISSING: &str = "尚未填写平台 API Key，请点击设置按钮填写";
pub const MSG_KEY_CHARS: &str = "API Key 只能包含可见的英文字符，中间不能有空格";
pub const MSG_CONNECT: &str = "连不上平台，请检查平台地址和网络";
pub const MSG_TIMEOUT: &str = "平台响应超时，请稍后重试";
pub const MSG_LOST: &str = "与平台的连接中断，请重试";
pub const MSG_MEDIA_BLOCKED: &str = "音视频通道不通：请关闭代理的 TUN 模式或放行 UDP";
const MSG_NOT_ACCEPTED: &str = "平台未接受此请求，详情见日志";

/// 不实现 `Debug`，避免 Key 被误打进日志。
#[derive(Clone)]
pub struct PlatformConfig {
    pub base_url: String,
    pub api_key: String,
}

impl PlatformConfig {
    /// 用于界面与日志的主机名（含非默认端口）。
    pub fn host_label(&self) -> String {
        Url::parse(&self.base_url)
            .ok()
            .and_then(|u| {
                let host = u.host_str()?.to_string();
                Some(match u.port() {
                    Some(p) => format!("{}:{}", host, p),
                    None => host,
                })
            })
            .unwrap_or_else(|| "platform".to_string())
    }
}

fn is_loopback(url: &Url) -> bool {
    matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
}

/// 校验平台地址并去掉末尾的 `/` 或 `/v1`。
pub fn normalize_platform_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("https://") && !lower.starts_with("http://") {
        return Err(MSG_HTTPS_REQUIRED.to_string());
    }
    let mut url = Url::parse(trimmed).map_err(|_| MSG_BAD_URL.to_string())?;
    if url.scheme() == "http" && !is_loopback(&url) {
        return Err(MSG_HTTPS_REQUIRED.to_string());
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(MSG_URL_EXTRAS.to_string());
    }
    let path = url.path().trim_end_matches('/');
    let path = path
        .strip_suffix("/v1")
        .unwrap_or(path)
        .trim_end_matches('/')
        .to_string();
    url.set_path(&path);
    Ok(url.as_str().trim_end_matches('/').to_string())
}

/// 校验 API Key：仅允许可见 ASCII 字符（首尾空白自动去掉）。
pub fn validate_api_key(raw: &str) -> Result<String, String> {
    let key = raw.trim();
    if key.is_empty() {
        return Err(MSG_KEY_MISSING.to_string());
    }
    if !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(MSG_KEY_CHARS.to_string());
    }
    Ok(key.to_string())
}

/// Key 的掩码展示，绝不返回完整值。
pub fn mask_key(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.len() <= 12 {
        return "***".to_string();
    }
    let head: String = chars[..6].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{}…{}", head, tail)
}

pub fn env_value(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

/// 按“环境变量 → `settings.json` → 默认值”解析平台配置。
pub fn resolve(settings: &AppSettings) -> Result<PlatformConfig, String> {
    resolve_from(
        env_value(ENV_PLATFORM_URL),
        env_value(ENV_PLATFORM_KEY),
        settings,
    )
}

/// 平台网站地址，用户在那里获取 API Key。
pub fn site_url(settings: &AppSettings) -> Result<String, String> {
    base_url_from(env_value(ENV_PLATFORM_URL), settings)
}

/// 还没有可用的平台 API Key，需要用户填写。环境变量里的 Key 不能在界面上修改，因此不算缺少。
pub fn needs_api_key(settings: &AppSettings) -> bool {
    needs_api_key_from(env_value(ENV_PLATFORM_KEY), settings)
}

fn needs_api_key_from(env_key: Option<String>, settings: &AppSettings) -> bool {
    env_key.is_none()
        && validate_api_key(settings.platform_api_key.as_deref().unwrap_or_default()).is_err()
}

fn base_url_from(env_url: Option<String>, settings: &AppSettings) -> Result<String, String> {
    let url = env_url
        .or_else(|| {
            settings
                .platform_url
                .clone()
                .filter(|v| !v.trim().is_empty())
        })
        .unwrap_or_else(|| DEFAULT_PLATFORM_URL.to_string());
    normalize_platform_url(&url)
}

fn resolve_from(
    env_url: Option<String>,
    env_key: Option<String>,
    settings: &AppSettings,
) -> Result<PlatformConfig, String> {
    let base_url = base_url_from(env_url, settings)?;
    let key = env_key
        .or_else(|| settings.platform_api_key.clone())
        .unwrap_or_default();
    Ok(PlatformConfig {
        base_url,
        api_key: validate_api_key(&key)?,
    })
}

/// 非 2xx 状态码对应的界面提示。
pub fn status_message(code: u16) -> &'static str {
    match code {
        401 => "平台 API Key 无效，请点击设置按钮重新填写",
        402 => "平台余额不足，请充值后重试",
        403 => "平台拒绝访问：余额不足或分组未开放",
        404 => "平台地址不对，或平台未开放此功能",
        429 => "平台繁忙或已达并发上限，请稍后重试",
        503 => "平台的实时会话服务暂不可用",
        500..=599 => "平台连接上游失败，请稍后重试",
        _ => MSG_NOT_ACCEPTED,
    }
}

/// 读取响应体，超过上限或传输失败时返回对应提示。
async fn read_bounded(mut resp: reqwest::Response) -> Result<String, String> {
    let mut body = Vec::new();
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                if chunk.len() > MAX_RESPONSE_BYTES - body.len() {
                    logx::warn("HTTP", "Platform response body exceeds 1 MiB");
                    return Err(MSG_NOT_ACCEPTED.to_string());
                }
                body.extend_from_slice(&chunk);
            }
            Ok(None) => return Ok(String::from_utf8_lossy(&body).into_owned()),
            Err(e) => {
                logx::warn(
                    "HTTP",
                    &format!(
                        "Platform response read failed: {}",
                        signaling::format_error_chain(&e)
                    ),
                );
                return Err(if e.is_timeout() {
                    MSG_TIMEOUT.to_string()
                } else {
                    MSG_LOST.to_string()
                });
            }
        }
    }
}

fn parse_answer(body: &str) -> Option<SignalingAnswer> {
    let parsed: Value = serde_json::from_str(body).ok()?;
    let sdp = parsed["transport"]["sdp"]
        .as_str()
        .filter(|s| !s.is_empty())?
        .to_string();
    let session_id = parsed["session"]["id"].as_str().map(str::to_string);
    Some(SignalingAnswer { sdp, session_id })
}

/// 向平台发送一次建连请求。
///
/// 只有连不上平台时才换线路重试；请求发出后的超时或中断不重试，避免重复创建会话。
pub async fn exchange_offer(
    cfg: &PlatformConfig,
    prompt: &str,
    offer_sdp: &str,
    model: &str,
    reasoning: &str,
    proxy_override: Option<&str>,
) -> Result<SignalingAnswer, String> {
    let endpoint = format!("{}/realtime/sd", cfg.base_url);
    let mut payload = signaling::build_bootstrap_payload(prompt, offer_sdp, model, reasoning);
    // 平台上游会逐项校验能力声明，多出 ink 预览或 annotations.clear 时，
    // 连上后只回 “Invalid value for session.computer.…” 而不创建会话
    let computer = &mut payload["session"]["computer"];
    computer["previews"] = serde_json::json!(["label_text"]);
    computer["command_extensions"] = serde_json::json!(["confirm"]);
    // 本机地址不走代理
    let loopback = Url::parse(&cfg.base_url).is_ok_and(|u| is_loopback(&u));
    let routes = signaling::build_route_plan(if loopback {
        Some("direct")
    } else {
        proxy_override
    });

    let t0 = Instant::now();
    let mut last_err = MSG_CONNECT.to_string();

    for (idx, (label, px_url, conn_s, _tot_s, h1_only)) in routes.into_iter().enumerate() {
        let client = match signaling::http_client_builder(
            px_url.as_deref(),
            conn_s,
            REQUEST_TIMEOUT_SECS,
            h1_only,
        )
        .and_then(|b| {
            b.redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .build()
                .map_err(|e| format!("Failed building rustls HTTP client: {}", e))
        }) {
            Ok(c) => c,
            Err(e) => {
                logx::warn("HTTP", &e);
                continue;
            }
        };

        let sent = client
            .post(&endpoint)
            .bearer_auth(&cfg.api_key)
            .header("User-Agent", USER_AGENT)
            .json(&payload)
            .send()
            .await;

        let resp = match sent {
            Ok(r) => r,
            Err(e) => {
                logx::warn(
                    "HTTP",
                    &format!(
                        "Platform attempt {} ({}) failed: {}",
                        idx + 1,
                        label,
                        signaling::format_error_chain(&e)
                    ),
                );
                if e.is_connect() {
                    last_err = MSG_CONNECT.to_string();
                    tokio::time::sleep(Duration::from_millis(250 * (idx as u64 + 1))).await;
                    continue;
                }
                return Err(if e.is_timeout() {
                    MSG_TIMEOUT.to_string()
                } else {
                    MSG_LOST.to_string()
                });
            }
        };

        let status = resp.status();
        logx::info(
            "HTTP",
            &format!(
                "Platform -> HTTP {} ({:?}, route={}, {} ms)",
                status.as_u16(),
                resp.version(),
                label,
                t0.elapsed().as_millis()
            ),
        );
        let body = read_bounded(resp).await;

        if !status.is_success() {
            let detail = body
                .map(|b| signaling::extract_error_message(&b))
                .unwrap_or_default()
                // 服务端若回显了 Key，写日志前抹掉
                .replace(&cfg.api_key, "[REDACTED]");
            logx::warn(
                "HTTP",
                &format!("Platform error {}: {}", status.as_u16(), detail),
            );
            return Err(status_message(status.as_u16()).to_string());
        }

        return parse_answer(&body?).ok_or_else(|| {
            logx::error("HTTP", "Platform response missing transport.sdp");
            MSG_NOT_ACCEPTED.to_string()
        });
    }

    Err(last_err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn url_is_normalized() {
        for (raw, want) in [
            ("https://mohang.cc", "https://mohang.cc"),
            (" https://mohang.cc/ ", "https://mohang.cc"),
            ("https://mohang.cc/v1", "https://mohang.cc"),
            ("https://mohang.cc/v1/", "https://mohang.cc"),
            (
                "https://example.invalid/api/v1",
                "https://example.invalid/api",
            ),
            ("https://v1", "https://v1"),
            ("http://127.0.0.1:8080", "http://127.0.0.1:8080"),
            ("http://localhost:8080/v1", "http://localhost:8080"),
            ("http://[::1]:8080", "http://[::1]:8080"),
        ] {
            assert_eq!(normalize_platform_url(raw).as_deref(), Ok(want), "{raw}");
        }
    }

    #[test]
    fn unsafe_url_is_rejected() {
        for raw in [
            "http://example.invalid",
            "example.invalid",
            "ftp://example.invalid",
        ] {
            assert_eq!(
                normalize_platform_url(raw),
                Err(MSG_HTTPS_REQUIRED.to_string()),
                "{raw}"
            );
        }
        for raw in [
            "https://user@example.invalid",
            "https://u:p@example.invalid",
            "https://example.invalid?x=1",
            "https://example.invalid/#x",
        ] {
            assert_eq!(
                normalize_platform_url(raw),
                Err(MSG_URL_EXTRAS.to_string()),
                "{raw}"
            );
        }
    }

    #[test]
    fn api_key_rules() {
        assert_eq!(validate_api_key("  sk-abc_1  ").as_deref(), Ok("sk-abc_1"));
        assert_eq!(validate_api_key("   "), Err(MSG_KEY_MISSING.to_string()));
        for bad in ["sk a", "sk-中文", "sk-\u{7}"] {
            assert_eq!(validate_api_key(bad), Err(MSG_KEY_CHARS.to_string()));
        }
    }

    #[test]
    fn env_beats_settings_beats_default() {
        let mut s = AppSettings::default();
        assert!(resolve_from(None, None, &s).is_err());
        s.platform_api_key = Some("sk-file".to_string());
        let c = resolve_from(None, None, &s).unwrap();
        assert_eq!(
            (c.base_url.as_str(), c.api_key.as_str()),
            (DEFAULT_PLATFORM_URL, "sk-file")
        );
        s.platform_url = Some("https://file.invalid".to_string());
        assert_eq!(
            resolve_from(None, None, &s).unwrap().base_url,
            "https://file.invalid"
        );
        let c = resolve_from(
            Some("https://env.invalid".to_string()),
            Some("sk-env".to_string()),
            &s,
        )
        .unwrap();
        assert_eq!(
            (c.base_url.as_str(), c.api_key.as_str()),
            ("https://env.invalid", "sk-env")
        );
        assert_eq!(c.host_label(), "env.invalid");
    }

    #[test]
    fn missing_or_unusable_key_must_be_filled_in() {
        let mut s = AppSettings::default();
        assert!(needs_api_key_from(None, &s));
        assert!(!needs_api_key_from(Some("sk-env".to_string()), &s));
        s.platform_api_key = Some("sk 1".to_string());
        assert!(needs_api_key_from(None, &s));
        s.platform_api_key = Some("sk-file".to_string());
        assert!(!needs_api_key_from(None, &s));
    }

    #[test]
    fn key_page_follows_the_configured_platform() {
        let mut s = AppSettings::default();
        assert_eq!(base_url_from(None, &s).as_deref(), Ok(DEFAULT_PLATFORM_URL));
        s.platform_url = Some("https://a.invalid/v1".to_string());
        assert_eq!(base_url_from(None, &s).as_deref(), Ok("https://a.invalid"));
        s.platform_url = Some("file:///C:/x.exe".to_string());
        assert!(base_url_from(None, &s).is_err());
    }

    #[test]
    fn mask_key_never_leaks_full_value() {
        let masked = mask_key("sk-abcdefghijklmnop1234");
        assert_eq!(masked, "sk-abc…1234");
        assert_eq!(mask_key("short"), "***");
    }

    #[test]
    fn status_messages_match_contract() {
        assert!(status_message(401).starts_with("平台 API Key 无效"));
        assert!(status_message(402).starts_with("平台余额不足"));
        assert!(status_message(403).starts_with("平台拒绝访问"));
        assert!(status_message(404).starts_with("平台地址不对"));
        assert!(status_message(429).starts_with("平台繁忙"));
        assert!(status_message(503).starts_with("平台的实时会话服务"));
        assert!(status_message(502).starts_with("平台连接上游失败"));
        assert_eq!(status_message(400), MSG_NOT_ACCEPTED);
        assert_eq!(status_message(302), MSG_NOT_ACCEPTED);
    }

    /// 单次应答的本机假平台，返回 (配置, 收到的请求)。
    async fn fake_platform(response: String) -> (PlatformConfig, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let cfg = PlatformConfig {
            base_url: format!("http://{}", listener.local_addr().unwrap()),
            api_key: "sk-local-test-only".to_string(),
        };
        let seen = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut req = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = s.read(&mut chunk).await.unwrap();
                req.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&req);
                let complete = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                    head.lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|v| v.trim().parse::<usize>().ok())
                        })
                        .is_some_and(|len| body.len() >= len)
                });
                if n == 0 || complete {
                    break;
                }
            }
            let _ = s.write_all(response.as_bytes()).await;
            let _ = s.shutdown().await;
            String::from_utf8_lossy(&req).into_owned()
        });
        (cfg, seen)
    }

    fn http(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    async fn run(cfg: &PlatformConfig) -> Result<SignalingAnswer, String> {
        exchange_offer(cfg, "hi", "v=0\r\n", "sd-fast", "low", None).await
    }

    #[tokio::test]
    async fn success_sends_bearer_key_and_reads_answer() {
        let (cfg, seen) = fake_platform(http(
            "201 Created",
            r#"{"session":{"id":"s1"},"transport":{"sdp":"answer"}}"#,
        ))
        .await;
        let ans = run(&cfg).await.unwrap();
        assert_eq!(
            (ans.sdp.as_str(), ans.session_id.as_deref()),
            ("answer", Some("s1"))
        );
        let req = seen.await.unwrap().to_ascii_lowercase();
        assert!(req.starts_with("post /realtime/sd http/1.1"));
        assert!(req.contains("authorization: bearer sk-local-test-only"));
        assert!(req.contains("user-agent: openmohangdive/"));
        assert!(req.contains("content-type: application/json"));
        assert!(req.contains(r#""previews":["label_text"]"#));
        assert!(req.contains(r#""command_extensions":["confirm"]"#));
    }

    #[tokio::test]
    async fn http_errors_redirects_and_bad_bodies_are_reported() {
        for (status, body, want) in [
            (
                "401 Unauthorized",
                r#"{"error":{"message":"bad key"}}"#,
                status_message(401),
            ),
            ("302 Found\r\nLocation: /elsewhere", "", MSG_NOT_ACCEPTED),
            ("200 OK", r#"{"session":{"id":"s1"}}"#, MSG_NOT_ACCEPTED),
        ] {
            let (cfg, _) = fake_platform(http(status, body)).await;
            assert_eq!(run(&cfg).await.err().as_deref(), Some(want), "{status}");
        }
    }

    #[tokio::test]
    async fn oversized_response_is_rejected() {
        let huge = "x".repeat(MAX_RESPONSE_BYTES + 1);
        let (cfg, _) = fake_platform(http("200 OK", &huge)).await;
        assert_eq!(run(&cfg).await.err().as_deref(), Some(MSG_NOT_ACCEPTED));
    }

    #[tokio::test]
    async fn refused_connection_is_reported_as_unreachable() {
        let port = {
            let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
            l.local_addr().unwrap().port()
        };
        let cfg = PlatformConfig {
            base_url: format!("http://127.0.0.1:{port}"),
            api_key: "sk-local-test-only".to_string(),
        };
        assert_eq!(run(&cfg).await.err().as_deref(), Some(MSG_CONNECT));
    }

    /// 使用本机已保存的平台配置真实建连，收到 `session.created` 即结束；不采集屏幕，不执行指令。
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "需要已保存的平台 API Key 和外网"]
    async fn live_platform_creates_session() {
        use crate::net::rtc::{RtcEvent, RtcPeer};
        use std::sync::atomic::Ordering;

        let settings = crate::core::settings::SettingsStore::load_or_init().settings();
        let cfg = resolve(&settings).unwrap();
        let (peer, mut events) = RtcPeer::new().unwrap();
        let t0 = Instant::now();
        while !peer.shared().gather_done.load(Ordering::SeqCst)
            && t0.elapsed() < Duration::from_millis(1500)
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let answer = exchange_offer(
            &cfg,
            "",
            &peer.offer_sdp().unwrap(),
            &settings.model,
            &settings.reasoning,
            settings.proxy_override.as_deref(),
        )
        .await
        .unwrap();
        peer.set_answer_sdp(&answer.sdp).unwrap();
        let first = tokio::time::timeout(SESSION_CREATED_TIMEOUT, async {
            loop {
                match events.recv().await {
                    Some(RtcEvent::DataMessage(text)) => {
                        let v: Value = serde_json::from_str(&text).unwrap();
                        if matches!(v["type"].as_str(), Some("session.created" | "error")) {
                            return v;
                        }
                    }
                    other => panic!("channel ended early: {other:?}"),
                }
            }
        })
        .await
        .expect("timed out waiting for session.created");
        assert_eq!(first["type"], "session.created", "{}", first["error"]["message"]);
    }
}
