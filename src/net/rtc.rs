//! 基于 webrtc-rs 的 WebRTC 会话：H.264 画面、Opus 语音，以及编号 0 的预协商指令通道。
//!
//! [`RtcPeer`] 有两个后端：
//! - [`DirectRtcPeer`]：直连，供 sub2api 平台和未提供中继的自定义端点使用；
//! - `CompatRtcPeer`：只走 TURN 中继，供提供中继的自定义端点使用。
//!
//! 直连后端的网络任务跑在 [`DirectRtcPeer`] 自带的运行时里，对外只提供同步接口，
//! 因此采集线程、麦克风线程和会话循环都可以直接调用，不必关心异步细节。
//!
//! 编解码参数、指令通道和轨道写入方式参考 freefall（MIT，见 THIRD_PARTY_NOTICES.md）。

use crate::core::logx;
use bytes::Bytes;
use opendive_rust_media_transport::compat_rtc::CompatRtcPeer;
pub use opendive_rust_media_transport::compat_rtc::{
    RtcEvent, RtcShared, RtcStats, RustRtcConfig, TurnLease,
};
use opus::{Application, Channels, Encoder};
use rtc::data_channel::RTCDataChannelInit;
use rtc::interceptor::{PacerBuilder, Slot};
use rtc::media::Sample;
use rtc::media_stream::MediaStreamTrack;
use rtc::peer_connection::configuration::media_engine::{MIME_TYPE_H264, MIME_TYPE_OPUS};
use rtc::peer_connection::configuration::setting_engine::SctpMaxMessageSize;
use rtc::rtp_transceiver::rtp_sender::{
    RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters, RTCRtpEncodingParameters,
    RtpCodecKind,
};
use rtc::rtp_transceiver::{RTCRtpTransceiverDirection, RTCRtpTransceiverInit};
use rtc::statistics::StatsSelector;
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use webrtc::data_channel::{DataChannel, DataChannelEvent};
use webrtc::media_stream::track_local::static_sample::TrackLocalStaticSample;
use webrtc::media_stream::track_local::TrackLocal;
use webrtc::media_stream::track_remote::{TrackRemote, TrackRemoteEvent};
use webrtc::peer_connection::{
    register_default_interceptors, MediaEngine, PeerConnection, PeerConnectionBuilder,
    PeerConnectionEventHandler, RTCIceGatheringState, RTCPeerConnectionState,
    RTCSessionDescription, Registry, SettingEngineBuilder,
};
use webrtc::rtp_transceiver::RtpSender;

/// 通配地址会按网卡逐个绑定；没有 IPv6 时只会跳过对应的一项。
const ANY_ADDRS: [&str; 2] = ["0.0.0.0:0", "[::]:0"];
/// 建立本地端点、应用应答等一次性操作的最长等待时间
const CALL_TIMEOUT: Duration = Duration::from_secs(5);
/// 结束会话时，等待剩余消息发出并通知对端的最长时间
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);
/// 统计与关键帧请求的刷新间隔
const STATS_INTERVAL: Duration = Duration::from_millis(200);

/// 发送平滑速率。编码码率上限为 3 Mbps，留出余量，让关键帧在约 0.1 秒内分批发完，
/// 而不是一次性涌出导致丢包。
const PACING_BPS: f64 = 15_000_000.0;
/// 每批最多放行约 20 ms 的数据量，与 Windows 定时器精度相当
const PACING_BURST_BITS: f64 = PACING_BPS * 0.02;

const SAMPLES_PER_FRAME: usize = 960;
const AUDIO_FRAME: Duration = Duration::from_millis(20);
/// 超过该时长没有麦克风数据就改发静音，使对端能判断一句话已经说完
const AUDIO_GAP: Duration = Duration::from_millis(100);
const MAX_OPUS_BYTES: usize = 4000;
/// 排队上限：约 0.5 秒语音、约 4 秒画面（8 fps）
const AUDIO_QUEUE: usize = 25;
const VIDEO_QUEUE: usize = 32;

/// SDP 里的媒体流名称
const STREAM_ID: &str = "OpenMohangDive";

type Peer = Arc<dyn PeerConnection>;

/// 直连后端的状态：对外公开的部分沿用两个后端共用的 [`RtcShared`]。
struct DirectState {
    shared: Arc<RtcShared>,
    keyframe_requested: AtomicBool,
    frames_sent: AtomicU64,
}

impl DirectState {
    fn connected(&self) -> bool {
        self.shared.pc_connected.load(Ordering::SeqCst)
    }

    fn mark_closed(&self) {
        self.shared.dc_open.store(false, Ordering::SeqCst);
        if !self.shared.closed.swap(true, Ordering::SeqCst) {
            self.shared.emit(RtcEvent::DataChannelClosed);
        }
    }
}

struct Handler(Arc<DirectState>);

#[async_trait::async_trait]
impl PeerConnectionEventHandler for Handler {
    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        if state == RTCIceGatheringState::Complete {
            self.0.shared.gather_done.store(true, Ordering::SeqCst);
        }
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        logx::info("RTC", &format!("Connection state: {}", state));
        self.0
            .shared
            .pc_connected
            .store(state == RTCPeerConnectionState::Connected, Ordering::SeqCst);
        if matches!(
            state,
            RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed
        ) {
            self.0.mark_closed();
        }
    }

    async fn on_track(&self, track: Arc<dyn TrackRemote>) {
        // 客户端不播放对端声音，但仍要取走数据，避免队列积压
        tokio::spawn(async move {
            while !matches!(track.poll().await, Some(TrackRemoteEvent::OnEnded) | None) {}
        });
    }
}

fn opus_codec() -> RTCRtpCodec {
    RTCRtpCodec {
        mime_type: MIME_TYPE_OPUS.into(),
        clock_rate: 48_000,
        channels: 2,
        sdp_fmtp_line: "minptime=10;useinbandfec=1".into(),
        rtcp_feedback: vec![],
    }
}

/// Baseline 3.1，与 ffmpeg 的编码参数一致
fn h264_codec() -> RTCRtpCodec {
    RTCRtpCodec {
        mime_type: MIME_TYPE_H264.into(),
        clock_rate: 90_000,
        channels: 0,
        sdp_fmtp_line: "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f"
            .into(),
        rtcp_feedback: vec![],
    }
}

/// 对应建连请求里的 `transport.dcid = 0`
fn command_channel() -> RTCDataChannelInit {
    RTCDataChannelInit {
        negotiated: Some(0),
        ordered: true,
        ..Default::default()
    }
}

async fn build_peer(
    handler: Arc<dyn PeerConnectionEventHandler>,
    udp_addrs: &[&str],
    loopback: bool,
) -> webrtc::error::Result<Peer> {
    let mut media = MediaEngine::default();
    for (kind, payload_type, rtp_codec) in [
        (RtpCodecKind::Audio, 111, opus_codec()),
        (RtpCodecKind::Video, 102, h264_codec()),
    ] {
        media.register_codec(
            RTCRtpCodecParameters {
                rtp_codec,
                payload_type,
            },
            kind,
        )?;
    }
    let registry = register_default_interceptors(Registry::new(), &mut media)?.with(
        Slot::Pacer,
        PacerBuilder::new()
            .with_target_bitrate(PACING_BPS)
            .with_burst_bits(PACING_BURST_BITS)
            .build(),
    );
    let settings = SettingEngineBuilder::new()
        .with_sctp_max_message_size(SctpMaxMessageSize::Bounded(
            SctpMaxMessageSize::MAX_MESSAGE_SIZE,
        ))
        .with_include_loopback_candidate(loopback)
        .build();
    let pc = PeerConnectionBuilder::<String>::new()
        .with_media_engine(media)
        .with_interceptor_registry(registry)
        .with_setting_engine(settings)
        .with_handler(handler)
        .with_udp_addrs(udp_addrs.iter().map(|a| a.to_string()).collect())
        .build()
        .await?;
    Ok(Arc::new(pc))
}

/// 一条本地轨道，写入的是已编码的数据
struct SampleTrack {
    id: &'static str,
    ssrc: u32,
    track: Arc<TrackLocalStaticSample>,
    sender: Arc<dyn RtpSender>,
    payload_type: Option<u8>,
    failing: bool,
}

impl SampleTrack {
    async fn add(
        pc: &Peer,
        codec: RTCRtpCodec,
        kind: RtpCodecKind,
        id: &'static str,
        direction: RTCRtpTransceiverDirection,
    ) -> Result<Self, String> {
        let ssrc = uuid::Uuid::new_v4().as_fields().0;
        let encoding = RTCRtpEncodingParameters {
            rtp_coding_parameters: RTCRtpCodingParameters {
                ssrc: Some(ssrc),
                ..Default::default()
            },
            codec,
            ..Default::default()
        };
        let media = MediaStreamTrack::new(
            STREAM_ID.to_string(),
            id.to_string(),
            id.to_string(),
            kind,
            vec![encoding],
        );
        let track = Arc::new(
            TrackLocalStaticSample::new(Instant::now(), media)
                .map_err(|e| format!("create {} track: {}", id, e))?,
        );
        let init = RTCRtpTransceiverInit {
            direction,
            streams: vec![],
            send_encodings: vec![],
        };
        let sender = pc
            .add_transceiver_from_track(Arc::clone(&track) as Arc<dyn TrackLocal>, Some(init))
            .await
            .map_err(|e| format!("add {} track: {}", id, e))?
            .sender()
            .await
            .map_err(|e| format!("get {} sender: {}", id, e))?
            .ok_or_else(|| format!("{} transceiver has no sender", id))?;
        Ok(Self {
            id,
            ssrc,
            track,
            sender,
            payload_type: None,
            failing: false,
        })
    }

    async fn try_write(&mut self, data: Bytes, duration: Duration) -> Result<(), String> {
        let payload_type = match self.payload_type {
            Some(pt) => pt,
            None => {
                let params = self
                    .sender
                    .get_parameters()
                    .await
                    .map_err(|e| e.to_string())?;
                let codec = params.rtp_parameters.codecs.first();
                let pt = codec.ok_or("no negotiated codec")?.payload_type;
                *self.payload_type.insert(pt)
            }
        };
        let sample = Sample {
            data,
            duration,
            ..Sample::new(Instant::now())
        };
        self.track
            .write_sample(self.ssrc, payload_type, &sample, &[])
            .await
            // 库的错误文本会附带整个媒体包，不能写进日志
            .map_err(|_| "connection is closing or refused the packet".to_string())
    }

    /// 返回是否成功；连续失败只记录第一次，避免刷屏。
    async fn write(&mut self, data: Bytes, duration: Duration) -> bool {
        match self.try_write(data, duration).await {
            Ok(()) => {
                self.failing = false;
                true
            }
            Err(e) => {
                if !self.failing {
                    logx::warn("RTC", &format!("Sending {} failed: {}", self.id, e));
                }
                self.failing = true;
                false
            }
        }
    }
}

struct VideoFrame {
    data: Bytes,
    at: Instant,
}

async fn run_video(
    mut track: SampleTrack,
    mut rx: mpsc::Receiver<VideoFrame>,
    state: Arc<DirectState>,
) {
    let mut last = None;
    while let Some(frame) = rx.recv().await {
        let elapsed = last.map_or(Duration::ZERO, |t| frame.at.duration_since(t));
        last = Some(frame.at);
        if track
            .write(frame.data, elapsed.max(Duration::from_millis(1)))
            .await
        {
            state.frames_sent.fetch_add(1, Ordering::Relaxed);
        }
    }
}

async fn send_pcm(track: &mut SampleTrack, encoder: &mut Encoder, pcm: &[i16]) {
    match encoder.encode_vec(pcm, MAX_OPUS_BYTES) {
        Ok(data) => {
            track.write(Bytes::from(data), AUDIO_FRAME).await;
        }
        Err(e) => logx::warn("RTC", &format!("Opus encoding failed: {}", e)),
    }
}

async fn run_audio(
    mut track: SampleTrack,
    mut encoder: Encoder,
    mut rx: mpsc::Receiver<Vec<i16>>,
    state: Arc<DirectState>,
) {
    let silence = [0i16; SAMPLES_PER_FRAME];
    let mut due = tokio::time::Instant::now() + AUDIO_GAP;
    let mut silent = false;
    loop {
        tokio::select! {
            biased;
            pcm = rx.recv() => {
                let Some(pcm) = pcm else { break };
                for frame in pcm.as_chunks::<SAMPLES_PER_FRAME>().0 {
                    send_pcm(&mut track, &mut encoder, frame).await;
                }
                silent = false;
                due = tokio::time::Instant::now() + AUDIO_GAP;
            }
            _ = tokio::time::sleep_until(due) => {
                // 首次进入静音时补齐刚才空出的时段，使时间戳与实际时间保持一致
                let missing = if silent { 1 } else { AUDIO_GAP.as_millis() / AUDIO_FRAME.as_millis() };
                if state.connected() {
                    for _ in 0..missing {
                        send_pcm(&mut track, &mut encoder, &silence).await;
                    }
                }
                silent = true;
                // 系统休眠等长时间停顿之后不追赶
                due = (due + AUDIO_FRAME).max(tokio::time::Instant::now() - AUDIO_GAP);
            }
        }
    }
}

async fn run_channel_events(dc: Arc<dyn DataChannel>, state: Arc<DirectState>) {
    while let Some(event) = dc.poll().await {
        match event {
            DataChannelEvent::OnOpen => state.shared.dc_open.store(true, Ordering::SeqCst),
            DataChannelEvent::OnMessage(msg) => state.shared.emit(RtcEvent::DataMessage(
                String::from_utf8_lossy(&msg.data).into_owned(),
            )),
            DataChannelEvent::OnError => logx::warn("RTC", "Data channel error"),
            DataChannelEvent::OnClose => break,
            _ => {}
        }
    }
    state.mark_closed();
}

async fn run_channel_sender(dc: Arc<dyn DataChannel>, mut rx: mpsc::UnboundedReceiver<String>) {
    while let Some(text) = rx.recv().await {
        if let Err(e) = dc.send_text(&text).await {
            logx::warn(
                "RTC",
                &format!("Sending data channel message failed: {}", e),
            );
        }
    }
}

async fn run_stats(pc: Peer, state: Arc<DirectState>) {
    let mut keyframe_requests = 0;
    while !state.shared.closed.load(Ordering::SeqCst) {
        tokio::time::sleep(STATS_INTERVAL).await;
        if !state.connected() {
            continue;
        }
        let report = pc.get_stats(Instant::now(), StatsSelector::None).await;
        let mut stats = RtcStats {
            frames_sent: state.frames_sent.load(Ordering::Relaxed),
            ..Default::default()
        };
        let mut requests = 0;
        for stream in report.outbound_rtp_streams() {
            stats.bytes_sent += stream.sent_rtp_stream_stats.bytes_sent;
            stats.packets_sent += stream.sent_rtp_stream_stats.packets_sent;
            requests += stream.pli_count + stream.fir_count;
        }
        stats.rtt_ms = report
            .candidate_pairs()
            .filter(|pair| pair.nominated)
            .map(|pair| pair.current_round_trip_time * 1000.0)
            .fold(0.0, f64::max);
        if requests > keyframe_requests {
            state.keyframe_requested.store(true, Ordering::SeqCst);
        }
        keyframe_requests = requests;
        if let Ok(mut out) = state.shared.stats.lock() {
            *out = stats;
        }
    }
}

/// 在自带的运行时里执行，并同步等待结果。调用方可能处于另一个异步运行时，
/// 不能使用 `block_on`。
fn wait_on<T: Send + 'static>(
    rt: &Runtime,
    what: &str,
    fut: impl Future<Output = Result<T, String>> + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    rt.spawn(async move {
        let _ = tx.send(fut.await);
    });
    match rx.recv_timeout(CALL_TIMEOUT) {
        Ok(res) => res.map_err(|e| format!("Failed {}: {}", what, e)),
        Err(_) => Err(format!("Failed {}: no response", what)),
    }
}

/// 直连后端：本机与对端直接收发 UDP，不经过中继。
pub struct DirectRtcPeer {
    rt: Option<Runtime>,
    pc: Peer,
    state: Arc<DirectState>,
    video_tx: mpsc::Sender<VideoFrame>,
    /// 丢过帧之后，后续画面要等到下一个关键帧才能正确解码
    needs_keyframe: AtomicBool,
    audio_tx: mpsc::Sender<Vec<i16>>,
    json: Option<(mpsc::UnboundedSender<String>, JoinHandle<()>)>,
}

impl DirectRtcPeer {
    pub fn new() -> Result<(Self, mpsc::UnboundedReceiver<RtcEvent>), String> {
        Self::with_network(&ANY_ADDRS, false)
    }

    fn with_network(
        udp_addrs: &'static [&'static str],
        loopback: bool,
    ) -> Result<(Self, mpsc::UnboundedReceiver<RtcEvent>), String> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("rtc")
            .enable_all()
            .build()
            .map_err(|e| format!("Failed starting WebRTC: {}", e))?;
        let (tx, rx) = mpsc::unbounded_channel();
        let state = Arc::new(DirectState {
            shared: Arc::new(RtcShared::new(tx)),
            keyframe_requested: AtomicBool::new(false),
            frames_sent: AtomicU64::new(0),
        });
        let (video_tx, video_rx) = mpsc::channel(VIDEO_QUEUE);
        let (audio_tx, audio_rx) = mpsc::channel(AUDIO_QUEUE);
        let (json_tx, json_rx) = mpsc::unbounded_channel();

        let st = state.clone();
        let setup = async move {
            let pc = build_peer(Arc::new(Handler(st.clone())), udp_addrs, loopback)
                .await
                .map_err(|e| e.to_string())?;
            let audio = SampleTrack::add(
                &pc,
                opus_codec(),
                RtpCodecKind::Audio,
                "audio",
                RTCRtpTransceiverDirection::Sendrecv,
            )
            .await?;
            let video = SampleTrack::add(
                &pc,
                h264_codec(),
                RtpCodecKind::Video,
                "screen",
                RTCRtpTransceiverDirection::Sendonly,
            )
            .await?;
            let encoder = Encoder::new(48_000, Channels::Mono, Application::Voip)
                .map_err(|e| format!("create Opus encoder: {}", e))?;
            let dc = pc
                .create_data_channel("", Some(command_channel()))
                .await
                .map_err(|e| format!("create data channel: {}", e))?;
            let offer = pc.create_offer(None).await.map_err(|e| e.to_string())?;
            pc.set_local_description(offer)
                .await
                .map_err(|e| e.to_string())?;

            tokio::spawn(run_channel_events(dc.clone(), st.clone()));
            tokio::spawn(run_video(video, video_rx, st.clone()));
            tokio::spawn(run_audio(audio, encoder, audio_rx, st.clone()));
            tokio::spawn(run_stats(pc.clone(), st));
            let sender = tokio::spawn(run_channel_sender(dc, json_rx));
            Ok((pc, sender))
        };
        let (pc, sender) = match wait_on(&rt, "starting WebRTC", setup) {
            Ok(v) => v,
            Err(e) => {
                rt.shutdown_background();
                return Err(e);
            }
        };
        Ok((
            Self {
                rt: Some(rt),
                pc,
                state,
                video_tx,
                needs_keyframe: AtomicBool::new(true),
                audio_tx,
                json: Some((json_tx, sender)),
            },
            rx,
        ))
    }

    fn wait<T: Send + 'static>(
        &self,
        what: &str,
        fut: impl Future<Output = Result<T, String>> + Send + 'static,
    ) -> Result<T, String> {
        let rt = self.rt.as_ref().ok_or("WebRTC already closed")?;
        wait_on(rt, what, fut)
    }

    pub fn shared(&self) -> &Arc<RtcShared> {
        &self.state.shared
    }

    /// 当前的本地描述，包含截至此刻收集到的候选地址。
    pub fn offer_sdp(&self) -> Result<String, String> {
        let pc = self.pc.clone();
        self.wait("producing SDP offer", async move {
            let desc = pc.local_description().await;
            Ok(desc.ok_or("missing local description")?.sdp)
        })
    }

    pub fn set_answer_sdp(&self, sdp: &str) -> Result<(), String> {
        if !has_udp_candidate(sdp) {
            logx::warn(
                "RTC",
                "Remote SDP lists no UDP candidate; connecting will likely fail",
            );
        }
        let pc = self.pc.clone();
        let sdp = sdp.to_string();
        self.wait("applying remote SDP", async move {
            let answer = RTCSessionDescription::answer(sdp).map_err(|e| e.to_string())?;
            pc.set_remote_description(answer)
                .await
                .map_err(|e| e.to_string())
        })
    }

    /// 推送一帧 Annex B 格式的 H.264；`hdr` 是 SPS/PPS，可以为空。
    pub fn push_video(&self, hdr: &[u8], body: &[u8], is_keyframe: bool) {
        if !self.state.connected() {
            self.needs_keyframe.store(true, Ordering::SeqCst);
            return;
        }
        if self.needs_keyframe.load(Ordering::SeqCst) && !is_keyframe {
            return;
        }
        let frame = VideoFrame {
            data: Bytes::from([hdr, body].concat()),
            at: Instant::now(),
        };
        let dropped = self.video_tx.try_send(frame).is_err();
        if dropped {
            logx::warn("RTC", "Video queue is full; waiting for the next keyframe");
        }
        self.needs_keyframe.store(dropped, Ordering::SeqCst);
    }

    /// 对端是否请求过关键帧；读取后清除。
    pub fn take_keyframe_request(&self) -> bool {
        self.state.keyframe_requested.swap(false, Ordering::SeqCst)
    }

    pub fn audio_ready(&self) -> bool {
        self.state.connected()
    }

    /// 推送 48 kHz 单声道 PCM16，长度须为 20 ms（960 个采样）的整数倍，最多 200 ms。
    pub fn push_audio_pcm16_48k_mono(&self, samples: &[i16]) -> bool {
        is_valid_audio_sample_count(samples.len())
            && self.state.connected()
            && self.audio_tx.try_send(samples.to_vec()).is_ok()
    }

    /// 按调用顺序发送；返回 `false` 表示通道不可用，消息没有发出。
    pub fn send_json(&self, text: &str) -> bool {
        self.state.shared.dc_open.load(Ordering::SeqCst)
            && self
                .json
                .as_ref()
                .is_some_and(|(tx, _)| tx.send(text.to_string()).is_ok())
    }

    /// 最近一次统计，每 0.2 秒刷新。
    pub fn stats(&self) -> RtcStats {
        self.state.shared.stats.lock().map(|g| *g).unwrap_or_default()
    }
}

impl Drop for DirectRtcPeer {
    fn drop(&mut self) {
        self.state.shared.close_notifications();
        // 先停掉语音发送，避免关闭过程中继续写入
        self.state.shared.pc_connected.store(false, Ordering::SeqCst);
        let Some(rt) = self.rt.take() else { return };
        let sender = self.json.take().map(|(_, task)| task);
        let pc = self.pc.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        rt.spawn(async move {
            if let Some(task) = sender {
                // 发送端已释放，任务发完剩余消息就会结束；再留一点时间让数据离开网卡
                let _ = tokio::time::timeout(CLOSE_TIMEOUT / 2, task).await;
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            let _ = tx.send(pc.close().await.map_err(|e| e.to_string()));
        });
        match rx.recv_timeout(CLOSE_TIMEOUT) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => logx::warn("RTC", &format!("Closing WebRTC failed: {}", e)),
            Err(_) => logx::warn("RTC", "Closing WebRTC timed out"),
        }
        rt.shutdown_background();
    }
}

pub enum RtcPeer { Direct(DirectRtcPeer), Rust(CompatRtcPeer) }
impl RtcPeer{
    pub fn new()->Result<(Self,mpsc::UnboundedReceiver<RtcEvent>),String>{DirectRtcPeer::new().map(|(p,r)|(Self::Direct(p),r))}
    pub fn new_rust(lease:TurnLease)->Result<(Self,mpsc::UnboundedReceiver<RtcEvent>),String>{
        let dll=std::env::current_exe().map_err(|_|"Cannot resolve executable directory".to_owned())?.parent().ok_or_else(||"Missing executable directory".to_owned())?.join("libopus-0-c2bd8d81f45bd5e3c5a21a9271c4ffdb.dll");
        CompatRtcPeer::new(RustRtcConfig{turn:lease,opus_dll:dll,opus_sha256:"c2bd8d81f45bd5e3c5a21a9271c4ffdb70e22ff08e2d9bc5028b98575392f871".to_owned()}).map(|(p,r)|(Self::Rust(p),r))
    }
    pub fn is_rust(&self)->bool{matches!(self,Self::Rust(_))}
    pub fn close_for_retry(&self)->bool{match self{Self::Rust(p)=>p.close_for_retry(),Self::Direct(_)=>false}}
    pub fn shared(&self)->&Arc<RtcShared>{match self{Self::Direct(p)=>p.shared(),Self::Rust(p)=>p.shared()}}
    pub fn offer_sdp(&self)->Result<String,String>{match self{Self::Direct(p)=>p.offer_sdp(),Self::Rust(p)=>p.offer_sdp()}}
    pub fn set_answer_sdp(&self,s:&str)->Result<(),String>{match self{Self::Direct(p)=>p.set_answer_sdp(s),Self::Rust(p)=>p.set_answer_sdp(s)}}
    pub fn configure_video(&self,w:i32,h:i32)->bool{match self{Self::Direct(_)=>true,Self::Rust(p)=>p.configure_video(w,h)}}
    pub fn push_video(&self,hdr:&[u8],body:&[u8],w:i32,h:i32,key:bool){match self{Self::Direct(p)=>p.push_video(hdr,body,key),Self::Rust(p)=>{let _=p.push_video_checked(hdr,body,w,h,key,Instant::now());}}}
    pub fn push_video_checked(&self,hdr:&[u8],body:&[u8],w:i32,h:i32,key:bool,at:Instant)->bool{match self{Self::Direct(p)=>{p.push_video(hdr,body,key);true},Self::Rust(p)=>p.push_video_checked(hdr,body,w,h,key,at).is_ok()}}
    pub fn submit_native_video(&self,hdr:&[u8],body:&[u8],w:i32,h:i32,key:bool,at:Instant)->Option<opendive_rust_media_transport::compat_rtc::VideoPending>{match self{Self::Direct(_)=>None,Self::Rust(p)=>p.submit_video(hdr,body,w,h,key,at).ok()}}
    pub fn native_inspect_timing_bounds(&self)->Option<(std::time::Duration,std::time::Duration,std::time::Duration)>{match self{Self::Direct(_)=>None,Self::Rust(p)=>Some(p.inspect_timing_bounds())}}
    pub fn native_video_rate_percent(&self)->u64{match self{Self::Direct(_)=>100,Self::Rust(p)=>p.video_rate_percent()}}
    pub fn set_native_video_codec_rate(&self,bps:u64){if let Self::Rust(p)=self{p.set_video_codec_rate(bps);}}
    pub fn video_transport_stats(&self)->Option<opendive_rust_media_transport::compat_rtc::VideoTransportStats>{match self{Self::Direct(_)=>None,Self::Rust(p)=>Some(p.video_transport_stats())}}
    pub fn push_video_receipt(&self,hdr:&[u8],body:&[u8],w:i32,h:i32,key:bool,at:Instant)->Option<opendive_rust_media_transport::compat_rtc::VideoReceipt>{match self{Self::Direct(_)=>None,Self::Rust(p)=>p.push_video_checked(hdr,body,w,h,key,at).ok()}}
    pub fn take_keyframe_request(&self)->bool{match self{Self::Direct(p)=>p.take_keyframe_request(),Self::Rust(p)=>p.take_keyframe_request()}}
    pub fn audio_ready(&self)->bool{match self{Self::Direct(p)=>p.audio_ready(),Self::Rust(p)=>p.audio_ready()}}
    pub fn push_audio_pcm16_48k_mono(&self,s:&[i16])->bool{match self{Self::Direct(p)=>p.push_audio_pcm16_48k_mono(s),Self::Rust(p)=>p.push_audio_pcm16_48k_mono(s)}}
    pub fn send_json(&self,s:&str)->bool{match self{Self::Direct(p)=>p.send_json(s),Self::Rust(p)=>p.send_json(s)}}
    pub fn request_stats(&self){match self{Self::Direct(_)=>{},Self::Rust(p)=>p.request_stats()}}
    pub fn stats(&self)->RtcStats{match self{Self::Direct(p)=>p.stats(),Self::Rust(p)=>p.stats()}}
    pub fn control_transport_stats(&self)->Option<opendive_rust_media_transport::compat_rtc::ControlTransportStats>{match self{Self::Direct(_)=>None,Self::Rust(p)=>Some(p.control_transport_stats())}}
    pub fn audio_transport_stats(&self)->Option<opendive_rust_media_transport::compat_rtc::AudioTransportStats>{match self{Self::Direct(_)=>None,Self::Rust(p)=>Some(p.audio_transport_stats())}}
}

pub fn is_valid_audio_sample_count(num_samples: usize) -> bool {
    (960..=9600).contains(&num_samples) && num_samples.is_multiple_of(SAMPLES_PER_FRAME)
}

/// `a=candidate:<foundation> <component> <transport> …`
fn has_udp_candidate(sdp: &str) -> bool {
    sdp.lines()
        .filter_map(|l| l.trim().strip_prefix("a=candidate:"))
        .filter_map(|l| l.split_ascii_whitespace().nth(2))
        .any(|transport| transport.eq_ignore_ascii_case("udp"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtc::rtcp::payload_feedbacks::picture_loss_indication::PictureLossIndication;

    const LOOPBACK: [&str; 1] = ["127.0.0.1:0"];
    const SPS_PPS: [u8; 14] = [0, 0, 0, 1, 0x67, 0x42, 0xe0, 0x1f, 0, 0, 0, 1, 0x68, 0xce];

    /// 模拟服务端，记录收到的媒体包并可回发关键帧请求。
    struct Service {
        gathered: AtomicBool,
        audio_packets: AtomicU64,
        idr_packets: AtomicU64,
        slice_packets: AtomicU64,
        request_keyframe: AtomicBool,
    }

    struct ServiceHandler(Arc<Service>);

    #[async_trait::async_trait]
    impl PeerConnectionEventHandler for ServiceHandler {
        async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
            if state == RTCIceGatheringState::Complete {
                self.0.gathered.store(true, Ordering::SeqCst);
            }
        }

        async fn on_track(&self, track: Arc<dyn TrackRemote>) {
            let service = self.0.clone();
            tokio::spawn(async move {
                let is_audio = track.kind().await == RtpCodecKind::Audio;
                while let Some(event) = track.poll().await {
                    let TrackRemoteEvent::OnRtpPacket(packet) = event else {
                        continue;
                    };
                    if is_audio {
                        service.audio_packets.fetch_add(1, Ordering::SeqCst);
                        continue;
                    }
                    // FU-A（28）分片的真实类型在第二个字节
                    let kind = match packet.payload.first().map(|b| b & 0x1f) {
                        Some(28) => packet.payload.get(1).map(|b| b & 0x1f),
                        other => other,
                    };
                    match kind {
                        Some(5) => service.idr_packets.fetch_add(1, Ordering::SeqCst),
                        Some(1) => service.slice_packets.fetch_add(1, Ordering::SeqCst),
                        _ => 0,
                    };
                    if service.request_keyframe.swap(false, Ordering::SeqCst) {
                        let pli = PictureLossIndication {
                            sender_ssrc: 0,
                            media_ssrc: packet.header.ssrc,
                        };
                        track.write_rtcp(vec![Box::new(pli)]).await.unwrap();
                    }
                }
            });
        }
    }

    async fn until(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "timed out: {what}"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    fn annexb(nal_header: u8, len: usize) -> Vec<u8> {
        let mut nal = vec![0, 0, 0, 1, nal_header];
        nal.resize(5 + len, 0xab);
        nal
    }

    async fn connect(peer: &DirectRtcPeer) -> (Peer, Arc<dyn DataChannel>, Arc<Service>) {
        let service = Arc::new(Service {
            gathered: AtomicBool::new(false),
            audio_packets: AtomicU64::new(0),
            idr_packets: AtomicU64::new(0),
            slice_packets: AtomicU64::new(0),
            request_keyframe: AtomicBool::new(false),
        });
        until("client gathering", || {
            peer.shared().gather_done.load(Ordering::SeqCst)
        })
        .await;
        let pc = build_peer(Arc::new(ServiceHandler(service.clone())), &LOOPBACK, true)
            .await
            .unwrap();
        let dc = pc
            .create_data_channel("", Some(command_channel()))
            .await
            .unwrap();
        let offer = RTCSessionDescription::offer(peer.offer_sdp().unwrap()).unwrap();
        pc.set_remote_description(offer).await.unwrap();
        let answer = pc.create_answer(None).await.unwrap();
        pc.set_local_description(answer).await.unwrap();
        until("service gathering", || {
            service.gathered.load(Ordering::SeqCst)
        })
        .await;
        let answer = pc.local_description().await.unwrap().sdp;
        assert!(has_udp_candidate(&answer));
        peer.set_answer_sdp(&answer).unwrap();
        (pc, dc, service)
    }

    async fn next_text(dc: &Arc<dyn DataChannel>) -> Option<String> {
        loop {
            match tokio::time::timeout(Duration::from_secs(10), dc.poll())
                .await
                .expect("timed out waiting for the client's message")?
            {
                DataChannelEvent::OnMessage(m) => {
                    return Some(String::from_utf8(m.data.to_vec()).unwrap())
                }
                DataChannelEvent::OnClose => return None,
                _ => {}
            }
        }
    }

    /// 与正式环境相同：在异步运行时里创建、使用并释放。
    #[tokio::test]
    async fn test_loopback_session() {
        let (peer, mut rx) = DirectRtcPeer::with_network(&LOOPBACK, true).unwrap();
        // 连接建立之前不收任何数据
        assert!(!peer.send_json("{}") && !peer.audio_ready());
        assert!(!peer.push_audio_pcm16_48k_mono(&[0; 960]));

        let (pc, dc, service) = connect(&peer).await;
        while !matches!(dc.poll().await, Some(DataChannelEvent::OnOpen)) {}
        // 超过 64 KB 的消息也要能完整收到
        let created = format!(
            r#"{{"type":"session.created","pad":"{}"}}"#,
            "x".repeat(100_000)
        );
        dc.send_text(&created).await.unwrap();
        let event = tokio::time::timeout(Duration::from_secs(10), rx.recv()).await;
        assert!(matches!(event, Ok(Some(RtcEvent::DataMessage(text))) if text == created));

        until("client channel", || peer.send_json("first")).await;
        assert_eq!(next_text(&dc).await.as_deref(), Some("first"));

        // 首个关键帧之前的画面无法解码，不发送
        peer.push_video(&[], &annexb(0x41, 100), false);
        assert!(!peer.take_keyframe_request());
        peer.push_video(&SPS_PPS, &annexb(0x65, 150_000), true);
        until("whole keyframe", || {
            service.idr_packets.load(Ordering::SeqCst) >= 150_000 / 1200
        })
        .await;
        assert_eq!(service.slice_packets.load(Ordering::SeqCst), 0);
        service.request_keyframe.store(true, Ordering::SeqCst);
        peer.push_video(&[], &annexb(0x41, 100), false);
        until("P-frame", || {
            service.slice_packets.load(Ordering::SeqCst) == 1
        })
        .await;
        until("keyframe request", || peer.take_keyframe_request()).await;
        assert!(!peer.take_keyframe_request());

        // 没有麦克风数据时持续发送静音
        let before = service.audio_packets.load(Ordering::SeqCst);
        until("silence", || {
            service.audio_packets.load(Ordering::SeqCst) > before + 5
        })
        .await;
        assert!(peer.push_audio_pcm16_48k_mono(&[1000; 1920]));
        assert!(!peer.push_audio_pcm16_48k_mono(&[0; 480]));

        until("stats", || peer.stats().frames_sent == 2).await;
        let stats = peer.stats();
        assert!(
            stats.bytes_sent > 150_000 && stats.packets_sent > 100,
            "{stats:?}"
        );

        // 释放前最后一条消息必须送达，随后服务端应立即得知会话结束
        assert!(peer.send_json("last"));
        let closing = Instant::now();
        drop(peer);
        assert!(closing.elapsed() < CLOSE_TIMEOUT);
        assert_eq!(next_text(&dc).await.as_deref(), Some("last"));
        assert_eq!(next_text(&dc).await, None);
        pc.close().await.unwrap();
    }

    #[tokio::test]
    async fn test_remote_close_is_reported_once() {
        let (peer, mut rx) = DirectRtcPeer::with_network(&LOOPBACK, true).unwrap();
        let (pc, dc, _service) = connect(&peer).await;
        while !matches!(dc.poll().await, Some(DataChannelEvent::OnOpen)) {}
        until("client channel", || peer.send_json("{}")).await;
        pc.close().await.unwrap();
        let event = tokio::time::timeout(Duration::from_secs(10), rx.recv()).await;
        assert!(matches!(event, Ok(Some(RtcEvent::DataChannelClosed))));
        assert!(peer.shared().closed.load(Ordering::SeqCst));
        assert!(!peer.send_json("{}"));
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn test_offer_matches_service_contract() {
        let (peer, _rx) = DirectRtcPeer::new().unwrap();
        let sdp = peer.offer_sdp().unwrap();
        assert!(sdp.starts_with("v=0"));
        for expected in [
            "opus/48000/2",
            "H264/90000",
            "packetization-mode=1;profile-level-id=42e01f",
            "nack pli",
            "a=max-message-size:262144",
            "webrtc-datachannel",
        ] {
            assert!(sdp.contains(expected), "missing {expected} in\n{sdp}");
        }
        // 监听 TCP 会触发 Windows 防火墙弹窗
        assert!(!sdp.contains(" tcp "), "{sdp}");
        assert!(peer.set_answer_sdp("not an SDP").is_err());
    }

    #[test]
    fn test_audio_sample_count() {
        for (count, valid) in [
            (0, false),
            (480, false),
            (960, true),
            (1920, true),
            (9600, true),
            (10560, false),
        ] {
            assert_eq!(is_valid_audio_sample_count(count), valid, "{count}");
        }
    }

    #[test]
    fn test_has_udp_candidate() {
        let udp = "a=candidate:1 1 UDP 2130706431 192.0.2.1 5000 typ host";
        let tcp = "a=candidate:udp 1 tcp 1518280447 192.0.2.1 443 typ host tcptype passive";
        assert!(has_udp_candidate(&format!("v=0\r\n{tcp}\r\n{udp}\r\n")));
        assert!(!has_udp_candidate(&format!("v=0\r\n{tcp}\r\n")));
        assert!(!has_udp_candidate(""));
    }
}
