//! HTTP client for self-hosted OpenMohangDive Qwen3-Omni-30B-A3B LoRA server (`/health`, `/v1/models`, `/v1/opendive/act`).

use crate::core::logx;
use crate::net::signaling;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

#[derive(Clone)]
struct CachedLoraClient {
    cache_key: String,
    label: String,
    client: reqwest::Client,
}

static LORA_CLIENT_CACHE: OnceLock<Mutex<Option<CachedLoraClient>>> = OnceLock::new();

fn get_cached_client(cache_key: &str) -> Option<(String, reqwest::Client)> {
    let lock = LORA_CLIENT_CACHE.get_or_init(|| Mutex::new(None));
    let guard = lock.lock().ok()?;
    guard
        .as_ref()
        .filter(|c| c.cache_key == cache_key)
        .map(|c| (c.label.clone(), c.client.clone()))
}

fn save_cached_client(cache_key: &str, label: &str, client: reqwest::Client) {
    let lock = LORA_CLIENT_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = Some(CachedLoraClient {
            cache_key: cache_key.to_string(),
            label: label.to_string(),
            client,
        });
    }
}

fn clear_cached_client(cache_key: &str) {
    let lock = LORA_CLIENT_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        if guard.as_ref().map(|c| c.cache_key.as_str()) == Some(cache_key) {
            *guard = None;
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct LoraHealth {
    pub status: String,
    pub model: String,
    pub base: String,
    pub lora_merged: bool,
    pub vram_allocated_gb: f64,
    pub load_sec: f64,
    pub rtt_ms: f64,
    pub auth_ok: bool,
}

#[derive(Clone, Debug)]
pub struct LoraActResponse {
    pub model: String,
    pub transcript: String,
    pub assistant_reply: String,
    pub task_done: bool,
    pub stop_requested: bool,
    pub raw_dsl: String,
    pub commands: Vec<Value>,
    pub latency_ms: f64,
    pub tps: f64,
    pub rtt_ms: f64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
}

/// Zero-dependency RFC 4648 standard Base64 encoder.
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i + 3 <= input.len() {
        let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8) | (input[i + 2] as u32);
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        out.push(TABLE[(n & 0x3F) as usize] as char);
        i += 3;
    }
    let rem = input.len() - i;
    if rem == 1 {
        let n = (input[i] as u32) << 16;
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push('=');
        out.push('=');
    } else if rem == 2 {
        let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8);
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        out.push('=');
    }
    out
}

pub async fn probe_lora_health(
    endpoint: &str,
    api_key: Option<&str>,
    proxy_override: Option<&str>,
) -> Result<LoraHealth, String> {
    let base = endpoint
        .trim()
        .trim_end_matches('/')
        .trim_end_matches("/realtime/sd")
        .trim_end_matches("/v1/opendive/act")
        .trim_end_matches('/');
    if base.is_empty() {
        return Err("LoRA endpoint URL is empty".to_string());
    }
    let health_url = format!("{}/health", base);
    let models_url = format!("{}/v1/models", base);
    let cache_key = format!("{}|{}", base, proxy_override.unwrap_or("auto"));
    let plan = signaling::build_route_plan(proxy_override);
    let mut last_err = "Failed connecting to LoRA endpoint".to_string();

    for (label, proxy_url, conn_s, _tot_s, h1) in plan {
        // Build with 90s request timeout so the warm keep-alive client can be reused across all /act steps
        let client = match signaling::build_http_client(proxy_url.as_deref(), conn_s, 90, h1) {
            Ok(c) => c,
            Err(e) => {
                last_err = e;
                continue;
            }
        };
        let t0 = Instant::now();
        match client
            .get(&health_url)
            .header("User-Agent", "OpenMohangDive/0.1")
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                let rtt_ms = t0.elapsed().as_secs_f64() * 1000.0;
                let v: Value = resp
                    .json()
                    .await
                    .map_err(|e| format!("Invalid /health JSON: {}", e))?;

                // Verify API key against /v1/models
                let mut req_m = client.get(&models_url).header("User-Agent", "OpenMohangDive/0.1");
                if let Some(k) = api_key.map(str::trim).filter(|s| !s.is_empty()) {
                    req_m = req_m.header("Authorization", format!("Bearer {}", k));
                }
                let auth_ok = match req_m.send().await {
                    Ok(rm) => {
                        if rm.status().as_u16() == 401 {
                            return Err(
                                "LoRA /v1/models returned HTTP 401 (check API Key)".to_string()
                            );
                        }
                        rm.status().is_success()
                    }
                    Err(e) => return Err(format!("LoRA /v1/models check failed: {}", e)),
                };

                save_cached_client(&cache_key, label, client);

                logx::info(
                    "LORA",
                    &format!(
                        "Health OK via {} ({:.0}ms): model={} vram={:.2}GiB",
                        label,
                        rtt_ms,
                        v.get("model").and_then(|x| x.as_str()).unwrap_or("unknown"),
                        v.get("vram_allocated_gb")
                            .and_then(|x| x.as_f64())
                            .unwrap_or(0.0)
                    ),
                );
                return Ok(LoraHealth {
                    status: v
                        .get("status")
                        .and_then(|x| x.as_str())
                        .unwrap_or("ok")
                        .to_string(),
                    model: v
                        .get("model")
                        .and_then(|x| x.as_str())
                        .unwrap_or("opendive-lora")
                        .to_string(),
                    base: v
                        .get("base")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    lora_merged: v
                        .get("lora_merged")
                        .and_then(|x| x.as_bool())
                        .unwrap_or(false),
                    vram_allocated_gb: v
                        .get("vram_allocated_gb")
                        .and_then(|x| x.as_f64())
                        .unwrap_or(0.0),
                    load_sec: v.get("load_sec").and_then(|x| x.as_f64()).unwrap_or(0.0),
                    rtt_ms,
                    auth_ok,
                });
            }
            Ok(resp) => {
                last_err = format!("GET /health HTTP {}", resp.status());
            }
            Err(e) => {
                last_err = format!("route {} failed: {}", label, e);
            }
        }
    }

    Err(last_err)
}

#[allow(clippy::too_many_arguments)]
pub async fn call_opendive_act(
    endpoint: &str,
    api_key: Option<&str>,
    proxy_override: Option<&str>,
    image_data_url: &str,
    audio_wav_b64: Option<&str>,
    instruction: &str,
    frame_w: i32,
    frame_h: i32,
    max_new_tokens: u32,
) -> Result<LoraActResponse, String> {
    let base = endpoint.trim().trim_end_matches('/');
    let url = format!("{}/v1/opendive/act", base);
    let mut body = json!({
        "image_base64": image_data_url,
        "instruction": instruction,
        "frame_w": frame_w,
        "frame_h": frame_h,
        "max_new_tokens": max_new_tokens,
    });
    if let Some(aud) = audio_wav_b64.filter(|s| !s.is_empty()) {
        body["audio_base64"] = Value::String(aud.to_string());
    }

    let cache_key = format!("{}|{}", base, proxy_override.unwrap_or("auto"));
    let mut candidates: Vec<(String, reqwest::Client, bool)> = Vec::new();
    if let Some((lbl, cached)) = get_cached_client(&cache_key) {
        candidates.push((lbl, cached, true));
    } else {
        for (label, proxy_url, conn_s, _tot_s, h1) in signaling::build_route_plan(proxy_override) {
            if let Ok(c) = signaling::build_http_client(proxy_url.as_deref(), conn_s, 90, h1) {
                candidates.push((label.to_string(), c, false));
            }
        }
    }

    let mut last_err = "Failed calling /v1/opendive/act".to_string();
    let mut idx = 0usize;
    while idx < candidates.len() {
        let (label, client, was_cached) = candidates[idx].clone();
        idx += 1;
        let mut req = client
            .post(&url)
            .header("User-Agent", "OpenMohangDive/0.1")
            .json(&body);
        if let Some(k) = api_key.map(str::trim).filter(|s| !s.is_empty()) {
            req = req.header("Authorization", format!("Bearer {}", k));
        }
        let t0 = Instant::now();
        match req.send().await {
            Ok(resp) => {
                let status = resp.status();
                let rtt_ms = t0.elapsed().as_secs_f64() * 1000.0;
                let text = resp.text().await.unwrap_or_default();
                if status.as_u16() == 401 {
                    return Err(
                        "LoRA API returned HTTP 401 Unauthorized (check API Key)".to_string()
                    );
                }
                if !status.is_success() {
                    last_err = format!(
                        "HTTP {} via {}: {}",
                        status,
                        label,
                        &text[..text.len().min(200)]
                    );
                    if status.is_client_error() {
                        return Err(last_err);
                    }
                    if was_cached {
                        clear_cached_client(&cache_key);
                        for (lbl2, px2, cs2, _ts2, h1_2) in
                            signaling::build_route_plan(proxy_override)
                        {
                            if let Ok(c2) =
                                signaling::build_http_client(px2.as_deref(), cs2, 90, h1_2)
                            {
                                candidates.push((lbl2.to_string(), c2, false));
                            }
                        }
                    }
                    continue;
                }
                if !was_cached {
                    save_cached_client(&cache_key, &label, client);
                }
                let v: Value = serde_json::from_str(&text)
                    .map_err(|e| format!("Invalid /v1/opendive/act JSON: {}", e))?;
                let commands = v
                    .get("commands")
                    .and_then(|c| c.as_array())
                    .cloned()
                    .unwrap_or_default();
                return Ok(LoraActResponse {
                    model: v
                        .get("model")
                        .and_then(|x| x.as_str())
                        .unwrap_or("opendive-lora")
                        .to_string(),
                    transcript: v
                        .get("transcript")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    assistant_reply: v
                        .get("assistant_reply")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    task_done: v
                        .get("task_done")
                        .and_then(|x| x.as_bool())
                        .unwrap_or(false),
                    stop_requested: v
                        .get("stop_requested")
                        .and_then(|x| x.as_bool())
                        .unwrap_or(false),
                    raw_dsl: v
                        .get("raw_dsl")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    commands,
                    latency_ms: v
                        .get("latency_ms")
                        .and_then(|x| x.as_f64())
                        .unwrap_or(rtt_ms),
                    tps: v.get("tps").and_then(|x| x.as_f64()).unwrap_or(0.0),
                    rtt_ms,
                    prompt_tokens: v
                        .get("usage")
                        .and_then(|u| u.get("prompt_tokens"))
                        .and_then(|x| x.as_u64())
                        .unwrap_or(0),
                    completion_tokens: v
                        .get("usage")
                        .and_then(|u| u.get("completion_tokens"))
                        .and_then(|x| x.as_u64())
                        .unwrap_or(0),
                });
            }
            Err(e) => {
                last_err = format!("route {} failed: {}", label, e);
                if was_cached {
                    clear_cached_client(&cache_key);
                    for (lbl2, px2, cs2, _ts2, h1_2) in signaling::build_route_plan(proxy_override)
                    {
                        if let Ok(c2) = signaling::build_http_client(px2.as_deref(), cs2, 90, h1_2)
                        {
                            candidates.push((lbl2.to_string(), c2, false));
                        }
                    }
                }
            }
        }
    }

    Err(last_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_base64_encode_rfc4648() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }
}
