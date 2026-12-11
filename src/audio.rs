//! PipeWire virtual microphone (`VoxMote Remote Mic`) manager and low-latency PCM feeder.
//!
//! Creates a dedicated PipeWire null-sink (`priority.session=0`, never steals default output)
//! paired with a `module-remap-source` named `voxmote-remote-mic` (`Audio/Source`, 16 kHz mono s16le).
//!
//! v2 latency & anti-clipping improvements:
//! - Pre-warms `pw-play` immediately on `AudioCommand::PrepareStream` (before the first BLE PCM frame).
//! - Uses a 220 ms `PreRollRingBuffer` with a 90 ms onset buffer & 5 ms click-free linear fade-in
//!   so opening syllables are never swallowed while `pw-play` and `fcitx5-wetypex`'s `pw-record` attach.
//! - Completely event-driven when idle (zero periodic wakeups when no audio is streaming).

use anyhow::{bail, Context, Result};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio::process::{Child, Command};
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

use crate::atvv::adpcm::compute_levels;
use crate::state::{AppState, AudioCommand, LiveEvent};

pub const VIRTUAL_SINK_NAME: &str = "voxmote-remote-sink";
pub const VIRTUAL_SOURCE_NAME: &str = "voxmote-remote-mic";
pub const VIRTUAL_SOURCE_DESC: &str = "VoxMote Remote Mic";

pub const SAMPLE_RATE_HZ: u32 = 16_000;
/// Total ring buffer capacity (220 ms @ 16 kHz = 3,520 samples).
pub const PRE_ROLL_CAPACITY_MS: u32 = 220;
/// Short onset accumulation window (90 ms @ 16 kHz = 1,440 samples) to cover PipeWire stream attach.
pub const ONSET_HOLD_MS: u32 = 90;
/// Linear fade-in ramp length (5 ms @ 16 kHz = 80 samples) to prevent onset click/pop.
pub const FADE_IN_SAMPLES: usize = 80;
/// Keep `pw-play` warm for back-to-back voice turns, then release cleanly to return PipeWire to SUSPENDED.
const PW_PLAY_IDLE_CLOSE: Duration = Duration::from_secs(15);
const LEVEL_IDLE_TIMEOUT: Duration = Duration::from_millis(550);

/// Fixed-capacity circular PCM pre-roll buffer (zero heap reallocations during streaming).
#[derive(Debug, Clone)]
pub struct PreRollRingBuffer {
    buf: Vec<i16>,
    head: usize,
    len: usize,
}

impl PreRollRingBuffer {
    pub fn with_capacity(capacity_samples: usize) -> Self {
        let cap = capacity_samples.max(1);
        Self {
            buf: vec![0; cap],
            head: 0,
            len: 0,
        }
    }

    pub fn for_millis(ms: u32, sample_rate: u32) -> Self {
        let samples = ((sample_rate as u64) * (ms as u64) / 1000) as usize;
        Self::with_capacity(samples)
    }

    #[cfg(test)]
    pub fn capacity(&self) -> usize {
        self.buf.len()
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    /// Push PCM samples into the ring buffer, overwriting the oldest samples if full.
    pub fn push_slice(&mut self, samples: &[i16]) {
        if samples.is_empty() {
            return;
        }
        let cap = self.buf.len();
        if samples.len() >= cap {
            let tail = &samples[samples.len() - cap..];
            self.buf.copy_from_slice(tail);
            self.head = 0;
            self.len = cap;
            return;
        }
        for &s in samples {
            let write_idx = (self.head + self.len) % cap;
            self.buf[write_idx] = s;
            if self.len < cap {
                self.len += 1;
            } else {
                self.head = (self.head + 1) % cap;
            }
        }
    }

    /// Drain buffered samples in chronological order, applying a short linear fade-in ramp
    /// when `apply_fade_in` is true to prevent DC-step clicks.
    pub fn drain_samples(&mut self, apply_fade_in: bool, fade_samples: usize) -> Vec<i16> {
        let mut out = Vec::with_capacity(self.len);
        if self.len == 0 {
            return out;
        }
        let cap = self.buf.len();
        let first_part = (cap - self.head).min(self.len);
        out.extend_from_slice(&self.buf[self.head..self.head + first_part]);
        if self.len > first_part {
            out.extend_from_slice(&self.buf[..self.len - first_part]);
        }
        self.clear();

        if apply_fade_in && fade_samples > 0 {
            let n = fade_samples.min(out.len());
            for (i, sample) in out.iter_mut().take(n).enumerate() {
                let scale = (i as f32) / (n as f32);
                *sample = ((*sample as f32) * scale).round() as i16;
            }
        }
        out
    }
}

#[derive(Debug, Default)]
pub struct VirtualMicModules {
    pub sink_module_id: Option<String>,
    pub source_module_id: Option<String>,
}

/// Remove any stale VoxMote PipeWire/Pulse modules from previous runs.
pub async fn cleanup_stale_modules() {
    let Ok(out) = Command::new("pactl")
        .args(["list", "short", "modules"])
        .output()
        .await
    else {
        return;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut ids = Vec::new();
    for line in text.lines() {
        if line.contains(VIRTUAL_SOURCE_NAME) || line.contains(VIRTUAL_SINK_NAME) {
            if let Some(id) = line.split_whitespace().next() {
                ids.push(id.to_string());
            }
        }
    }
    ids.reverse();
    for id in ids {
        let _ = Command::new("pactl")
            .args(["unload-module", &id])
            .status()
            .await;
    }
}

/// Create the `voxmote-remote-sink` + `voxmote-remote-mic` PipeWire virtual microphone.
pub async fn setup_virtual_mic() -> Result<VirtualMicModules> {
    cleanup_stale_modules().await;

    let sink_out = Command::new("pactl")
        .args([
            "load-module",
            "module-null-sink",
            &format!("sink_name={VIRTUAL_SINK_NAME}"),
            "media.class=Audio/Sink",
            "format=s16le",
            "rate=16000",
            "channels=1",
            "sink_properties=device.description=\"VoxMote_Remote_Sink\" node.description=\"VoxMote Remote Sink\" priority.session=0 priority.driver=0",
        ])
        .output()
        .await
        .context("执行 pactl load-module module-null-sink 失败")?;

    if !sink_out.status.success() {
        let err = String::from_utf8_lossy(&sink_out.stderr);
        bail!("创建 PipeWire 虚拟 Sink 失败: {err}");
    }
    let sink_id = String::from_utf8_lossy(&sink_out.stdout).trim().to_string();

    let src_out = Command::new("pactl")
        .args([
            "load-module",
            "module-remap-source",
            &format!("master={VIRTUAL_SINK_NAME}.monitor"),
            &format!("source_name={VIRTUAL_SOURCE_NAME}"),
            "format=s16le",
            "rate=16000",
            "channels=1",
            "source_properties=device.description=\"VoxMote_Remote_Mic\" node.description=\"VoxMote Remote Mic\" priority.session=50",
        ])
        .output()
        .await
        .context("执行 pactl load-module module-remap-source 失败")?;

    if !src_out.status.success() {
        let err = String::from_utf8_lossy(&src_out.stderr);
        let _ = Command::new("pactl")
            .args(["unload-module", &sink_id])
            .status()
            .await;
        bail!("创建 PipeWire 虚拟麦克风源失败: {err}");
    }
    let src_id = String::from_utf8_lossy(&src_out.stdout).trim().to_string();

    info!(
        sink_id = %sink_id,
        source_id = %src_id,
        source = VIRTUAL_SOURCE_NAME,
        pre_roll_ms = PRE_ROLL_CAPACITY_MS,
        "PipeWire 虚拟麦克风已就绪 (VoxMote Remote Mic, 16kHz Mono)"
    );

    Ok(VirtualMicModules {
        sink_module_id: Some(sink_id),
        source_module_id: Some(src_id),
    })
}

pub async fn teardown_virtual_mic(mods: &VirtualMicModules) {
    if let Some(ref id) = mods.source_module_id {
        let _ = Command::new("pactl")
            .args(["unload-module", id])
            .status()
            .await;
    }
    if let Some(ref id) = mods.sink_module_id {
        let _ = Command::new("pactl")
            .args(["unload-module", id])
            .status()
            .await;
    }
}

fn spawn_pw_play() -> Result<Child> {
    let child = Command::new("pw-play")
        .args([
            "--raw",
            "--rate",
            "16000",
            "--channels",
            "1",
            "--format",
            "s16",
            "--latency",
            "20ms",
            "--properties",
            "application.name=VoxMote node.name=voxmote-atvv-feeder node.dont-move=true",
            "--target",
            VIRTUAL_SINK_NAME,
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .context("启动 pw-play 音频推流进程失败")?;
    Ok(child)
}

fn ensure_pw_play(player: &mut Option<Child>) -> Result<()> {
    let need_spawn = match player.as_mut() {
        Some(c) => c.try_wait().ok().flatten().is_some(),
        None => true,
    };
    if need_spawn {
        *player = Some(spawn_pw_play()?);
        debug!("pw-play 音频推流管线已就绪");
    }
    Ok(())
}

async fn write_pcm_to_player(player: &mut Option<Child>, samples: &[i16]) {
    if samples.is_empty() {
        return;
    }
    if let Err(e) = ensure_pw_play(player) {
        warn!("启动 pw-play 失败: {e:#}");
        return;
    }
    let mut bytes = Vec::with_capacity(samples.len() * 2);
    for &s in samples {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    if let Some(child) = player.as_mut() {
        if let Some(stdin) = child.stdin.as_mut() {
            if let Err(e) = stdin.write_all(&bytes).await {
                warn!("写入 pw-play 失败，将自动重建: {e}");
                let _ = child.kill().await;
                *player = None;
            }
        }
    }
}

/// Runs the event-driven virtual microphone manager & pre-roll PCM streaming loop.
pub async fn run_audio_task(
    state: Arc<AppState>,
    mut cmd_rx: mpsc::Receiver<AudioCommand>,
    mut pcm_rx: mpsc::Receiver<Vec<i16>>,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) {
    let mut modules = match setup_virtual_mic().await {
        Ok(m) => {
            let mut a = state.audio.write().await;
            a.virtual_mic_ready = true;
            a.last_error = None;
            state.emit(LiveEvent::StatusChanged);
            Some(m)
        }
        Err(e) => {
            warn!("初始化 PipeWire 虚拟麦克风失败: {e:#}");
            let mut a = state.audio.write().await;
            a.virtual_mic_ready = false;
            a.last_error = Some(e.to_string());
            state.emit(LiveEvent::StatusChanged);
            None
        }
    };

    let onset_target_samples = ((SAMPLE_RATE_HZ as u64) * (ONSET_HOLD_MS as u64) / 1000) as usize;
    let mut pre_roll = PreRollRingBuffer::for_millis(PRE_ROLL_CAPACITY_MS, SAMPLE_RATE_HZ);
    let mut buffering_onset = false;
    let mut onset_started_at: Option<Instant> = None;
    let mut need_fade_in = true;

    let mut player: Option<Child> = None;
    let mut streaming_active = false;
    let mut last_pcm_at: Option<Instant> = None;

    loop {
        // Conditional futures: zero wakeups when idle and healthy!
        let retry_fut = async {
            if modules.is_none() {
                tokio::time::sleep(Duration::from_secs(10)).await;
            } else {
                std::future::pending::<()>().await;
            }
        };

        let onset_flush_fut = async {
            match (buffering_onset, onset_started_at) {
                (true, Some(t0)) if !pre_roll.is_empty() => {
                    let deadline = t0 + Duration::from_millis(ONSET_HOLD_MS as u64 + 25);
                    let remain = deadline.saturating_duration_since(Instant::now());
                    tokio::time::sleep(remain).await;
                }
                _ => std::future::pending::<()>().await,
            }
        };

        let level_idle_fut = async {
            match (streaming_active, last_pcm_at) {
                (true, Some(ts)) => {
                    let deadline = ts + LEVEL_IDLE_TIMEOUT;
                    let remain = deadline.saturating_duration_since(Instant::now());
                    tokio::time::sleep(remain).await;
                }
                _ => std::future::pending::<()>().await,
            }
        };

        let player_idle_fut = async {
            match (player.is_some(), streaming_active, last_pcm_at) {
                (true, false, Some(ts)) => {
                    let deadline = ts + PW_PLAY_IDLE_CLOSE;
                    let remain = deadline.saturating_duration_since(Instant::now());
                    tokio::time::sleep(remain).await;
                }
                (true, false, None) => {
                    tokio::time::sleep(PW_PLAY_IDLE_CLOSE).await;
                }
                _ => std::future::pending::<()>().await,
            }
        };

        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            _ = retry_fut => {
                if let Ok(m) = setup_virtual_mic().await {
                    modules = Some(m);
                    let mut a = state.audio.write().await;
                    a.virtual_mic_ready = true;
                    a.last_error = None;
                    state.emit(LiveEvent::StatusChanged);
                }
            }
            _ = onset_flush_fut => {
                if modules.is_some() && !pre_roll.is_empty() {
                    let flushed = pre_roll.drain_samples(need_fade_in, FADE_IN_SAMPLES);
                    need_fade_in = false;
                    buffering_onset = false;
                    onset_started_at = None;
                    write_pcm_to_player(&mut player, &flushed).await;
                } else {
                    buffering_onset = false;
                    onset_started_at = None;
                }
            }
            _ = level_idle_fut => {
                streaming_active = false;
                buffering_onset = false;
                onset_started_at = None;
                need_fade_in = true;
                if !pre_roll.is_empty() && modules.is_some() {
                    let flushed = pre_roll.drain_samples(true, FADE_IN_SAMPLES);
                    write_pcm_to_player(&mut player, &flushed).await;
                }
                {
                    let mut a = state.audio.write().await;
                    a.streaming_pcm = false;
                    a.rms = 0.0;
                    a.peak = 0.0;
                }
                state.emit(LiveEvent::AudioLevel {
                    rms: 0.0,
                    peak: 0.0,
                    streaming: false,
                });
            }
            _ = player_idle_fut => {
                if let Some(mut child) = player.take() {
                    let _ = child.kill().await;
                    debug!("已释放空闲 pw-play 推流进程");
                }
            }
            Some(cmd) = cmd_rx.recv() => {
                match cmd {
                    AudioCommand::PrepareStream => {
                        pre_roll.clear();
                        buffering_onset = true;
                        onset_started_at = Some(Instant::now());
                        need_fade_in = true;
                        if modules.is_some() {
                            if let Err(e) = ensure_pw_play(&mut player) {
                                warn!("预热 pw-play 失败: {e:#}");
                            }
                        }
                    }
                    AudioCommand::EndStream => {
                        if modules.is_some() && !pre_roll.is_empty() {
                            let flushed = pre_roll.drain_samples(need_fade_in, FADE_IN_SAMPLES);
                            write_pcm_to_player(&mut player, &flushed).await;
                        }
                        pre_roll.clear();
                        buffering_onset = false;
                        onset_started_at = None;
                        need_fade_in = true;
                    }
                }
            }
            Some(samples) = pcm_rx.recv() => {
                if samples.is_empty() {
                    continue;
                }
                let now = Instant::now();
                let is_fresh_burst = !streaming_active;
                streaming_active = true;
                last_pcm_at = Some(now);

                let (rms, peak) = compute_levels(&samples);
                {
                    let mut a = state.audio.write().await;
                    a.streaming_pcm = true;
                    a.rms = rms;
                    a.peak = peak;
                    a.frames_decoded += 1;
                }
                state.emit(LiveEvent::AudioLevel {
                    rms,
                    peak,
                    streaming: true,
                });

                if modules.is_none() {
                    continue;
                }

                // If a burst arrived without an explicit PrepareStream, arm onset pre-roll cleanly.
                if is_fresh_burst && !buffering_onset && onset_started_at.is_none() {
                    buffering_onset = true;
                    onset_started_at = Some(now);
                    need_fade_in = true;
                    let _ = ensure_pw_play(&mut player);
                }

                if buffering_onset {
                    pre_roll.push_slice(&samples);
                    let elapsed_ready = onset_started_at
                        .is_some_and(|t0| t0.elapsed() >= Duration::from_millis(ONSET_HOLD_MS as u64));
                    if pre_roll.len() >= onset_target_samples || elapsed_ready {
                        let flushed = pre_roll.drain_samples(need_fade_in, FADE_IN_SAMPLES);
                        need_fade_in = false;
                        buffering_onset = false;
                        onset_started_at = None;
                        write_pcm_to_player(&mut player, &flushed).await;
                    }
                } else {
                    write_pcm_to_player(&mut player, &samples).await;
                }
            }
        }
    }

    if let Some(mut child) = player.take() {
        let _ = child.kill().await;
    }
    if let Some(mods) = modules.take() {
        teardown_virtual_mic(&mods).await;
    }
    info!("PipeWire 虚拟麦克风已清理退出");
}

/// Record `duration_secs` (clamped 1..=6) from `VoxMote Remote Mic` and return a standard WAV payload
/// along with measured RMS/peak levels, for Web UI mic diagnostics & playback.
pub async fn record_test_wav(duration_secs: u64) -> Result<(Vec<u8>, f32, f32)> {
    let secs = duration_secs.clamp(1, 6);
    let target_bytes = (secs as usize) * (SAMPLE_RATE_HZ as usize) * 2;

    let mut child = Command::new("pw-record")
        .args([
            "--raw",
            "--rate",
            "16000",
            "--channels",
            "1",
            "--format",
            "s16",
            "--latency",
            "20ms",
            "--target",
            VIRTUAL_SOURCE_NAME,
            "-",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .context("启动 pw-record 测试录音失败")?;

    let mut stdout = child.stdout.take().context("无法获取 pw-record 输出")?;
    let mut pcm = Vec::with_capacity(target_bytes);
    let mut buf = [0u8; 4096];

    let deadline = tokio::time::Instant::now()
        + Duration::from_secs(secs)
        + Duration::from_millis(300);
    loop {
        if pcm.len() >= target_bytes {
            break;
        }
        let remain = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remain.is_zero() {
            break;
        }
        match tokio::time::timeout(remain, tokio::io::AsyncReadExt::read(&mut stdout, &mut buf)).await {
            Ok(Ok(0)) => break,
            Ok(Ok(n)) => {
                let take = n.min(target_bytes - pcm.len());
                pcm.extend_from_slice(&buf[..take]);
            }
            Ok(Err(_)) | Err(_) => break,
        }
    }
    let _ = child.kill().await;

    if pcm.len() % 2 == 1 {
        pcm.pop();
    }
    let samples: Vec<i16> = pcm
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| i16::from_le_bytes(c))
        .collect();
    let (rms, peak) = compute_levels(&samples);
    let wav = build_wav_16k_mono(&pcm);
    Ok((wav, rms, peak))
}

/// Wrap raw 16 kHz mono s16le PCM into a standard RIFF/WAVE file.
pub fn build_wav_16k_mono(pcm_le: &[u8]) -> Vec<u8> {
    let data_len = pcm_le.len() as u32;
    let file_len = 36 + data_len;
    let mut wav = Vec::with_capacity(44 + pcm_le.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&file_len.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&SAMPLE_RATE_HZ.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE_HZ * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.extend_from_slice(pcm_le);
    wav
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_wav_header() {
        let wav = build_wav_16k_mono(&[0u8; 320]);
        assert_eq!(wav.len(), 44 + 320);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(
            u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]),
            16000
        );
        assert_eq!(
            u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]),
            320
        );
    }

    #[test]
    fn test_pre_roll_ring_buffer_capacity_and_wraparound() {
        let rb_ms = PreRollRingBuffer::for_millis(PRE_ROLL_CAPACITY_MS, SAMPLE_RATE_HZ);
        assert_eq!(rb_ms.capacity(), 3520);

        let mut rb = PreRollRingBuffer::with_capacity(5);
        rb.push_slice(&[1, 2, 3]);
        assert_eq!(rb.len(), 3);
        rb.push_slice(&[4, 5, 6, 7]);
        assert_eq!(rb.len(), 5);
        assert_eq!(rb.drain_samples(false, 0), vec![3, 4, 5, 6, 7]);
        assert!(rb.is_empty());

        // Pushing a slice larger than capacity keeps the newest tail
        rb.push_slice(&[10, 11, 12, 13, 14, 15, 16]);
        assert_eq!(rb.drain_samples(false, 0), vec![12, 13, 14, 15, 16]);
    }

    #[test]
    fn test_pre_roll_fade_in_prevents_dc_step_pop() {
        let mut rb = PreRollRingBuffer::with_capacity(10);
        rb.push_slice(&[1000; 8]);
        let drained = rb.drain_samples(true, 4);
        assert_eq!(drained.len(), 8);
        assert_eq!(drained[0], 0);
        assert_eq!(drained[1], 250);
        assert_eq!(drained[2], 500);
        assert_eq!(drained[3], 750);
        assert_eq!(drained[4], 1000);
        assert_eq!(drained[7], 1000);
    }
}
