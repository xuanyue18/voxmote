//! Android TV Voice over BLE (ATVV) v0.4 and v1.0 wire protocol implementation.
//!
//! Reference GATT UUIDs:
//! - Service: `AB5E0001-5A21-4F05-BC7D-AF01F617B664`
//! - TX (Host -> Remote command): `AB5E0002-5A21-4F05-BC7D-AF01F617B664`
//! - RX (Remote -> Host audio): `AB5E0003-5A21-4F05-BC7D-AF01F617B664`
//! - CTL (Remote -> Host control): `AB5E0004-5A21-4F05-BC7D-AF01F617B664`

use anyhow::{bail, Result};
use num_enum::{IntoPrimitive, TryFromPrimitive};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::adpcm::AdpcmDecoder;

pub const ATVV_SERVICE_UUID: Uuid = Uuid::from_u128(0xAB5E0001_5A21_4F05_BC7D_AF01F617B664);
pub const ATVV_TX_CHAR_UUID: Uuid = Uuid::from_u128(0xAB5E0002_5A21_4F05_BC7D_AF01F617B664);
pub const ATVV_RX_CHAR_UUID: Uuid = Uuid::from_u128(0xAB5E0003_5A21_4F05_BC7D_AF01F617B664);
pub const ATVV_CTL_CHAR_UUID: Uuid = Uuid::from_u128(0xAB5E0004_5A21_4F05_BC7D_AF01F617B664);

/// Standard BLE Battery Service / Battery Level characteristic.
pub const BATTERY_SERVICE_UUID: Uuid = Uuid::from_u128(0x0000180F_0000_1000_8000_00805F9B34FB);
pub const BATTERY_LEVEL_CHAR_UUID: Uuid = Uuid::from_u128(0x00002A19_0000_1000_8000_00805F9B34FB);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProtocolVersion {
    V0_4,
    V1_0,
}

impl std::fmt::Display for ProtocolVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::V0_4 => write!(f, "v0.4"),
            Self::V1_0 => write!(f, "v1.0"),
        }
    }
}

impl ProtocolVersion {
    pub fn wire_value(self) -> u16 {
        match self {
            Self::V0_4 => 0x0004,
            Self::V1_0 => 0x0100,
        }
    }

    pub fn from_wire(val: u16) -> Option<Self> {
        match val {
            0x0004 => Some(Self::V0_4),
            0x0100 => Some(Self::V1_0),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, IntoPrimitive)]
#[repr(u8)]
pub enum TxOpcode {
    GetCaps = 0x0A,
    MicOpen = 0x0C,
    MicClose = 0x0D,
    MicExtend = 0x0E,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, TryFromPrimitive)]
#[repr(u8)]
pub enum CtlOpcode {
    AudioStop = 0x00,
    AudioStart = 0x04,
    StartSearch = 0x08,
    AudioSync = 0x0A,
    CapsResp = 0x0B,
    MicOpenError = 0x0C,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, TryFromPrimitive, IntoPrimitive, Serialize, Deserialize)]
#[repr(u8)]
pub enum Codec {
    Adpcm8kHz = 0x01,
    Adpcm16kHz = 0x02,
}

impl Codec {
    pub fn sample_rate(self) -> u32 {
        match self {
            Self::Adpcm8kHz => 8000,
            Self::Adpcm16kHz => 16000,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Adpcm8kHz => "ADPCM 8 kHz",
            Self::Adpcm16kHz => "ADPCM 16 kHz",
        }
    }
}

bitflags::bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Codecs: u8 {
        const ADPCM_8KHZ  = 0x01;
        const ADPCM_16KHZ = 0x02;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, TryFromPrimitive, IntoPrimitive, Serialize, Deserialize)]
#[repr(u8)]
pub enum InteractionModel {
    OnRequest = 0x00,
    PressToTalk = 0x01,
    HoldToTalk = 0x03,
}

impl std::fmt::Display for InteractionModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OnRequest => write!(f, "OnRequest"),
            Self::PressToTalk => write!(f, "PressToTalk"),
            Self::HoldToTalk => write!(f, "HoldToTalk"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, TryFromPrimitive)]
#[repr(u8)]
pub enum AudioStartReason {
    MicOpen = 0x00,
    Ptt = 0x01,
    Htt = 0x03,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioStopReason {
    MicClose,
    HttButtonRelease,
    Timeout,
    Other(u8),
}

impl From<u8> for AudioStopReason {
    fn from(v: u8) -> Self {
        match v {
            0x00 => Self::MicClose,
            0x02 => Self::HttButtonRelease,
            0x04 => Self::Timeout,
            other => Self::Other(other),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    pub version: ProtocolVersion,
    pub codecs: Codecs,
    pub interaction_model: InteractionModel,
    pub audio_frame_size: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioSyncData {
    FrameNum {
        seq: u16,
    },
    Full {
        codec: Codec,
        seq: u16,
        predictor: i16,
        step_index: u8,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CtlEvent {
    AudioStop {
        reason: AudioStopReason,
    },
    AudioStart {
        reason: AudioStartReason,
        codec: Codec,
        stream_id: u8,
    },
    StartSearch,
    AudioSync(AudioSyncData),
    CapsResp(Capabilities),
    MicOpenError(u16),
    Unknown(Vec<u8>),
}

#[derive(Debug, Clone)]
pub struct AudioFrame {
    #[allow(dead_code)]
    pub seq: u16,
    pub codec: Codec,
    pub samples: Vec<i16>,
}

/// Build `GET_CAPS` command advertising v1.0, ADPCM 8k+16k, and PTT|HTT interaction models.
pub fn build_get_caps_cmd() -> Vec<u8> {
    let ver = ProtocolVersion::V1_0.wire_value().to_be_bytes();
    let codecs = (Codecs::ADPCM_8KHZ | Codecs::ADPCM_16KHZ).bits();
    let interaction_models = 0x03; // PTT | HTT (OnRequest always implied)
    vec![
        u8::from(TxOpcode::GetCaps),
        ver[0],
        ver[1],
        0x00,
        codecs,
        interaction_models,
    ]
}

/// Parse `CAPS_RESP` notification (auto-detecting v0.4 vs v1.0 layout).
pub fn parse_caps_resp(data: &[u8]) -> Option<Capabilities> {
    if data.len() < 3 {
        return None;
    }
    if CtlOpcode::try_from(data[0]).ok()? != CtlOpcode::CapsResp {
        return None;
    }
    let version_wire = u16::from_be_bytes([data[1], data[2]]);
    match ProtocolVersion::from_wire(version_wire) {
        Some(ProtocolVersion::V0_4) => {
            // v0.4: [opcode(1), ver(2), codecs(2), frame_size(2), bytes_per_char(2)]
            if data.len() < 9 {
                return None;
            }
            let codecs = Codecs::from_bits_truncate(data[4]);
            let frame_size = u16::from_be_bytes([data[5], data[6]]);
            Some(Capabilities {
                version: ProtocolVersion::V0_4,
                codecs,
                interaction_model: InteractionModel::OnRequest,
                audio_frame_size: frame_size,
            })
        }
        Some(ProtocolVersion::V1_0) | None => {
            // v1.0 (or forward-compatible newer version):
            // [opcode(1), ver(2), codecs(1), interaction_model(1), frame_size(2)]
            if data.len() < 7 {
                return None;
            }
            let codecs = Codecs::from_bits_truncate(data[3]);
            let interaction_model =
                InteractionModel::try_from(data[4]).unwrap_or(InteractionModel::OnRequest);
            let frame_size = u16::from_be_bytes([data[5], data[6]]);
            Some(Capabilities {
                version: ProtocolVersion::V1_0,
                codecs,
                interaction_model,
                audio_frame_size: frame_size,
            })
        }
    }
}

pub fn negotiate_codec(remote_codecs: Codecs) -> Result<Codec> {
    let ours = Codecs::ADPCM_8KHZ | Codecs::ADPCM_16KHZ;
    let common = remote_codecs & ours;
    if common.contains(Codecs::ADPCM_16KHZ) {
        Ok(Codec::Adpcm16kHz)
    } else if common.contains(Codecs::ADPCM_8KHZ) {
        Ok(Codec::Adpcm8kHz)
    } else {
        bail!("无共同支持的 ATVV 编解码器: remote={remote_codecs:?}")
    }
}

/// Unified ATVV protocol handler supporting both v0.4 (headered frames) and v1.0 (headerless frames + AUDIO_SYNC).
pub struct AtvvProtocol {
    pub caps: Capabilities,
    pub codec: Codec,
    decoder: AdpcmDecoder,
    frame_seq: u16,
    /// Reassembly buffer when BLE notifications split a single ATVV audio frame across chunks.
    rx_buf: Vec<u8>,
}

const V04_HEADER_SIZE: usize = 6;

impl AtvvProtocol {
    pub fn from_caps(caps: Capabilities) -> Result<Self> {
        let codec = negotiate_codec(caps.codecs)?;
        Ok(Self {
            caps,
            codec,
            decoder: AdpcmDecoder::new(),
            frame_seq: 0,
            rx_buf: Vec::with_capacity(caps.audio_frame_size as usize),
        })
    }

    /// Fallback constructor when remote skips `CAPS_RESP` (assumes v0.4 134-byte ADPCM 8kHz).
    pub fn fallback_v04() -> Self {
        Self {
            caps: Capabilities {
                version: ProtocolVersion::V0_4,
                codecs: Codecs::ADPCM_8KHZ,
                interaction_model: InteractionModel::OnRequest,
                audio_frame_size: 134,
            },
            codec: Codec::Adpcm8kHz,
            decoder: AdpcmDecoder::new(),
            frame_seq: 0,
            rx_buf: Vec::with_capacity(134),
        }
    }

    pub fn reset_stream(&mut self) {
        self.decoder = AdpcmDecoder::new();
        self.frame_seq = 0;
        self.rx_buf.clear();
    }

    pub fn mic_open_cmd(&self) -> Vec<u8> {
        match self.caps.version {
            ProtocolVersion::V0_4 => vec![u8::from(TxOpcode::MicOpen), 0x00, u8::from(self.codec)],
            ProtocolVersion::V1_0 => vec![u8::from(TxOpcode::MicOpen), 0x00], // Playback mode
        }
    }

    pub fn mic_close_cmd(&self, stream_id: u8) -> Vec<u8> {
        match self.caps.version {
            ProtocolVersion::V0_4 => vec![u8::from(TxOpcode::MicClose)],
            ProtocolVersion::V1_0 => vec![u8::from(TxOpcode::MicClose), stream_id],
        }
    }

    pub fn keepalive_cmd(&self, stream_id: u8) -> Vec<u8> {
        match self.caps.version {
            ProtocolVersion::V0_4 => self.mic_open_cmd(),
            ProtocolVersion::V1_0 => vec![u8::from(TxOpcode::MicExtend), stream_id],
        }
    }

    pub fn parse_ctl(&self, data: &[u8]) -> CtlEvent {
        if data.is_empty() {
            return CtlEvent::Unknown(vec![]);
        }
        let opcode = match CtlOpcode::try_from(data[0]) {
            Ok(op) => op,
            Err(_) => return CtlEvent::Unknown(data.to_vec()),
        };

        match (self.caps.version, opcode) {
            (ProtocolVersion::V0_4, CtlOpcode::AudioStop) => CtlEvent::AudioStop {
                reason: AudioStopReason::MicClose,
            },
            (ProtocolVersion::V1_0, CtlOpcode::AudioStop) => {
                let reason = data
                    .get(1)
                    .copied()
                    .map(AudioStopReason::from)
                    .unwrap_or(AudioStopReason::MicClose);
                CtlEvent::AudioStop { reason }
            }
            (ProtocolVersion::V0_4, CtlOpcode::AudioStart) => CtlEvent::AudioStart {
                reason: AudioStartReason::MicOpen,
                codec: self.codec,
                stream_id: 0x00,
            },
            (ProtocolVersion::V1_0, CtlOpcode::AudioStart) => {
                if data.len() >= 4 {
                    let reason =
                        AudioStartReason::try_from(data[1]).unwrap_or(AudioStartReason::MicOpen);
                    let codec = Codec::try_from(data[2]).unwrap_or(self.codec);
                    let stream_id = data[3];
                    CtlEvent::AudioStart {
                        reason,
                        codec,
                        stream_id,
                    }
                } else {
                    CtlEvent::Unknown(data.to_vec())
                }
            }
            (_, CtlOpcode::StartSearch) => CtlEvent::StartSearch,
            (ProtocolVersion::V0_4, CtlOpcode::AudioSync) => {
                if data.len() >= 3 {
                    let seq = u16::from_be_bytes([data[1], data[2]]);
                    CtlEvent::AudioSync(AudioSyncData::FrameNum { seq })
                } else {
                    CtlEvent::Unknown(data.to_vec())
                }
            }
            (ProtocolVersion::V1_0, CtlOpcode::AudioSync) => {
                if data.len() >= 7 {
                    let codec = Codec::try_from(data[1]).unwrap_or(self.codec);
                    let seq = u16::from_be_bytes([data[2], data[3]]);
                    let predictor = i16::from_be_bytes([data[4], data[5]]);
                    let step_index = data[6];
                    CtlEvent::AudioSync(AudioSyncData::Full {
                        codec,
                        seq,
                        predictor,
                        step_index,
                    })
                } else {
                    CtlEvent::Unknown(data.to_vec())
                }
            }
            (_, CtlOpcode::CapsResp) => match parse_caps_resp(data) {
                Some(caps) => CtlEvent::CapsResp(caps),
                None => CtlEvent::Unknown(data.to_vec()),
            },
            (_, CtlOpcode::MicOpenError) => {
                if data.len() >= 3 {
                    CtlEvent::MicOpenError(u16::from_be_bytes([data[1], data[2]]))
                } else {
                    CtlEvent::Unknown(data.to_vec())
                }
            }
        }
    }

    pub fn on_audio_sync(&mut self, sync: &AudioSyncData) {
        match sync {
            AudioSyncData::FrameNum { seq } => {
                self.frame_seq = *seq;
            }
            AudioSyncData::Full {
                codec,
                seq,
                predictor,
                step_index,
            } => {
                self.codec = *codec;
                self.frame_seq = *seq;
                self.decoder.reset(*predictor, *step_index);
            }
        }
    }

    /// Feed an RX BLE notification chunk and decode any completed ATVV audio frame(s).
    /// - v1.0: headerless ADPCM stream; decode each notification immediately with zero buffering delay
    ///   (handles any BLE MTU chunk size, e.g. 20 / 160 / 244 / 247 bytes, and aligns cleanly with AUDIO_SYNC).
    /// - v0.4: headered frames (6-byte header + ADPCM payload); reassembles chunks to `audio_frame_size`.
    pub fn decode_rx_chunk(&mut self, chunk: &[u8]) -> Vec<AudioFrame> {
        let mut frames = Vec::new();
        if chunk.is_empty() {
            return frames;
        }

        if self.caps.version == ProtocolVersion::V1_0 {
            if let Some(frame) = self.decode_complete_frame(chunk) {
                frames.push(frame);
            }
            return frames;
        }

        let expected = self.caps.audio_frame_size as usize;
        if expected == 0 {
            return frames;
        }

        // v0.4 fast path: exact frame notification
        if self.rx_buf.is_empty() && chunk.len() == expected {
            if let Some(frame) = self.decode_complete_frame(chunk) {
                frames.push(frame);
            }
            return frames;
        }

        // v0.4 reassembly path for smaller BLE ATT MTU chunks
        self.rx_buf.extend_from_slice(chunk);
        while self.rx_buf.len() >= expected {
            let raw: Vec<u8> = self.rx_buf.drain(..expected).collect();
            if let Some(frame) = self.decode_complete_frame(&raw) {
                frames.push(frame);
            }
        }
        frames
    }

    fn decode_complete_frame(&mut self, data: &[u8]) -> Option<AudioFrame> {
        match self.caps.version {
            ProtocolVersion::V0_4 => {
                if data.len() < V04_HEADER_SIZE {
                    return None;
                }
                let seq = u16::from_be_bytes([data[0], data[1]]);
                // data[2] is reserved padding
                let predictor = i16::from_be_bytes([data[3], data[4]]);
                let step_index = data[5];
                self.decoder.reset(predictor, step_index);
                let mut samples = Vec::with_capacity(1 + (data.len() - V04_HEADER_SIZE) * 2);
                samples.push(predictor);
                samples.extend(self.decoder.decode_bytes(&data[V04_HEADER_SIZE..]));
                Some(AudioFrame {
                    seq,
                    codec: self.codec,
                    samples,
                })
            }
            ProtocolVersion::V1_0 => {
                let samples = self.decoder.decode_bytes(data);
                let seq = self.frame_seq;
                self.frame_seq = self.frame_seq.wrapping_add(1);
                Some(AudioFrame {
                    seq,
                    codec: self.codec,
                    samples,
                })
            }
        }
    }

    /// Returns whether a `START_SEARCH` event while already streaming should be ignored.
    /// Chromecast G9N9N (HoldToTalk) re-sends `START_SEARCH` right after `AUDIO_START`;
    /// treating it as a stop toggle would immediately kill the stream!
    pub fn should_ignore_start_search_while_streaming(&self) -> bool {
        self.caps.interaction_model == InteractionModel::HoldToTalk
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_get_caps_cmd_format() {
        let cmd = build_get_caps_cmd();
        assert_eq!(cmd, vec![0x0A, 0x01, 0x00, 0x00, 0x03, 0x03]);
    }

    #[test]
    fn test_parse_caps_resp_v04_and_decode_frame() {
        // v0.4: opcode=0x0B, ver=0x0004, codecs=0x0001 (8kHz), frame=134 (0x0086), bpc=20
        let raw = [0x0B, 0x00, 0x04, 0x00, 0x01, 0x00, 0x86, 0x00, 0x14];
        let caps = parse_caps_resp(&raw).unwrap();
        assert_eq!(caps.version, ProtocolVersion::V0_4);
        assert_eq!(caps.audio_frame_size, 134);
        assert_eq!(caps.interaction_model, InteractionModel::OnRequest);

        let mut proto = AtvvProtocol::from_caps(caps).unwrap();
        assert_eq!(proto.codec, Codec::Adpcm8kHz);
        assert_eq!(proto.mic_open_cmd(), vec![0x0C, 0x00, 0x01]);
        assert_eq!(proto.mic_close_cmd(0), vec![0x0D]);

        let mut frame = [0u8; 134];
        frame[0] = 0x00;
        frame[1] = 0x05; // seq = 5
        frame[3] = 0x01;
        frame[4] = 0x00; // predictor = 256
        frame[5] = 0x02; // step_index = 2
        // Feed in 20-byte MTU fragments to verify reassembly
        let mut decoded = Vec::new();
        for chunk in frame.chunks(20) {
            decoded.extend(proto.decode_rx_chunk(chunk));
        }
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].seq, 5);
        assert_eq!(decoded[0].samples.len(), 257); // 1 predictor + 128 * 2
        assert_eq!(decoded[0].samples[0], 256);
    }

    #[test]
    fn test_parse_caps_resp_v10_g9n9n_htt() {
        // Chromecast G9N9N negotiates v1.0, ADPCM 16kHz (0x02), HoldToTalk (0x03), 160-byte frames (0x00A0)
        let raw = [0x0B, 0x01, 0x00, 0x02, 0x03, 0x00, 0xA0];
        let caps = parse_caps_resp(&raw).unwrap();
        assert_eq!(caps.version, ProtocolVersion::V1_0);
        assert_eq!(caps.interaction_model, InteractionModel::HoldToTalk);
        assert_eq!(caps.audio_frame_size, 160);

        let mut proto = AtvvProtocol::from_caps(caps).unwrap();
        assert_eq!(proto.codec, Codec::Adpcm16kHz);
        assert!(proto.should_ignore_start_search_while_streaming());
        assert_eq!(proto.mic_open_cmd(), vec![0x0C, 0x00]);
        assert_eq!(proto.mic_close_cmd(0x01), vec![0x0D, 0x01]);
        assert_eq!(proto.keepalive_cmd(0x01), vec![0x0E, 0x01]);

        // AUDIO_START: opcode=0x04, reason=HTT(0x03), codec=16k(0x02), stream_id=0x01
        let start = proto.parse_ctl(&[0x04, 0x03, 0x02, 0x01]);
        assert_eq!(
            start,
            CtlEvent::AudioStart {
                reason: AudioStartReason::Htt,
                codec: Codec::Adpcm16kHz,
                stream_id: 0x01
            }
        );

        // AUDIO_SYNC resets decoder state
        let sync = proto.parse_ctl(&[0x0A, 0x02, 0x00, 0x0A, 0x00, 0x50, 0x05]);
        if let CtlEvent::AudioSync(s) = sync {
            proto.on_audio_sync(&s);
        } else {
            panic!("expected AudioSync");
        }

        // Headerless 160-byte frame produces 320 samples
        let frames = proto.decode_rx_chunk(&[0x12u8; 160]);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].seq, 10);
        assert_eq!(frames[0].samples.len(), 320);

        // AUDIO_STOP with HttButtonRelease (0x02)
        let stop = proto.parse_ctl(&[0x00, 0x02]);
        assert_eq!(
            stop,
            CtlEvent::AudioStop {
                reason: AudioStopReason::HttButtonRelease
            }
        );
    }
}
