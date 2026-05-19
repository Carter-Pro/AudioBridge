use crate::config::AudioConfig;
use serde::{Deserialize, Serialize};

/// TCP 控制协议消息
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type")]
pub enum ControlMessage {
    /// 客户端握手
    Hello {
        version: u32,
        streams: Vec<String>,
    },
    /// 服务端握手应答
    HelloAck {
        version: u32,
        streams: Vec<String>,
        udp_port_base: u16,
    },
    /// 服务端通知开始传输
    Start {
        streams: Vec<StreamInfo>,
        audio: AudioConfigData,
    },
    /// 心跳
    Ping,
    /// 心跳应答
    Pong,
    /// 静音指定流
    Mute { stream: String },
    /// 解除静音
    Unmute { stream: String },
    /// 错误通知
    Error { message: String },
    /// 优雅断开
    Bye,
}

/// 流信息
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StreamInfo {
    pub name: String,
    pub udp_port: u16,
}

/// 音频配置数据 (用于协议传输, 与 AudioConfig 分离以控制序列化格式)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AudioConfigData {
    pub sample_rate: u32,
    pub channels: u16,
    pub frame_ms: u32,
    pub opus_bitrate: u32,
}

impl From<AudioConfig> for AudioConfigData {
    fn from(config: AudioConfig) -> Self {
        Self {
            sample_rate: config.sample_rate,
            channels: config.channels,
            frame_ms: config.frame_ms,
            opus_bitrate: config.opus_bitrate,
        }
    }
}

impl From<AudioConfigData> for AudioConfig {
    fn from(data: AudioConfigData) -> Self {
        Self {
            sample_rate: data.sample_rate,
            channels: data.channels,
            frame_ms: data.frame_ms,
            opus_bitrate: data.opus_bitrate,
        }
    }
}

/// 协议版本
pub const PROTOCOL_VERSION: u32 = 1;

/// 流名称常量
pub const STREAM_MIC_FORWARD: &str = "mic_forward";
pub const STREAM_AUDIO_RETURN: &str = "audio_return";

/// 将控制消息序列化为 JSON-Lines 格式 (带换行符)
pub fn serialize_message(msg: &ControlMessage) -> String {
    serde_json::to_string(msg).unwrap() + "\n"
}

/// 从 JSON-Lines 格式反序列化控制消息
pub fn deserialize_message(line: &str) -> anyhow::Result<ControlMessage> {
    let trimmed = line.trim_end_matches('\n').trim();
    serde_json::from_str(trimmed).map_err(|e| anyhow::anyhow!("Protocol parse error: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_serialization_roundtrip() {
        let msg = ControlMessage::Hello {
            version: PROTOCOL_VERSION,
            streams: vec![STREAM_MIC_FORWARD.to_string()],
        };
        let json = serialize_message(&msg);
        let parsed = deserialize_message(&json).unwrap();
        assert_eq!(msg, parsed);
    }

    #[test]
    fn hello_ack_roundtrip() {
        let msg = ControlMessage::HelloAck {
            version: PROTOCOL_VERSION,
            streams: vec![STREAM_AUDIO_RETURN.to_string()],
            udp_port_base: 9000,
        };
        let json = serialize_message(&msg);
        let parsed = deserialize_message(&json).unwrap();
        assert_eq!(msg, parsed);
    }

    #[test]
    fn start_message_roundtrip() {
        let msg = ControlMessage::Start {
            streams: vec![
                StreamInfo {
                    name: STREAM_MIC_FORWARD.to_string(),
                    udp_port: 9000,
                },
                StreamInfo {
                    name: STREAM_AUDIO_RETURN.to_string(),
                    udp_port: 9001,
                },
            ],
            audio: AudioConfigData {
                sample_rate: 48000,
                channels: 1,
                frame_ms: 20,
                opus_bitrate: 32000,
            },
        };
        let json = serialize_message(&msg);
        let parsed = deserialize_message(&json).unwrap();
        assert_eq!(msg, parsed);
    }

    #[test]
    fn ping_pong_roundtrip() {
        assert_eq!(
            deserialize_message(&serialize_message(&ControlMessage::Ping)).unwrap(),
            ControlMessage::Ping
        );
        assert_eq!(
            deserialize_message(&serialize_message(&ControlMessage::Pong)).unwrap(),
            ControlMessage::Pong
        );
    }

    #[test]
    fn mute_unmute_roundtrip() {
        let mute = ControlMessage::Mute {
            stream: "mic_forward".to_string(),
        };
        let unmute = ControlMessage::Unmute {
            stream: "mic_forward".to_string(),
        };
        assert_eq!(
            deserialize_message(&serialize_message(&mute)).unwrap(),
            mute
        );
        assert_eq!(
            deserialize_message(&serialize_message(&unmute)).unwrap(),
            unmute
        );
    }

    #[test]
    fn error_message_roundtrip() {
        let msg = ControlMessage::Error {
            message: "device not found".to_string(),
        };
        let json = serialize_message(&msg);
        let parsed = deserialize_message(&json).unwrap();
        assert_eq!(msg, parsed);
    }

    #[test]
    fn bye_roundtrip() {
        let msg = ControlMessage::Bye;
        assert_eq!(
            deserialize_message(&serialize_message(&msg)).unwrap(),
            msg
        );
    }

    #[test]
    fn deserialize_invalid_json() {
        let result = deserialize_message("not json at all");
        assert!(result.is_err());
    }

    #[test]
    fn deserialize_unknown_type() {
        let result = deserialize_message("{\"type\":\"unknown\"}");
        assert!(result.is_err());
    }

    #[test]
    fn audio_config_data_conversion() {
        let config = AudioConfig::default();
        let data: AudioConfigData = config.clone().into();
        assert_eq!(data.sample_rate, 48000);
        let back: AudioConfig = data.into();
        assert_eq!(back.sample_rate, config.sample_rate);
    }

    #[test]
    fn serialize_message_has_newline() {
        let msg = ControlMessage::Ping;
        let serialized = serialize_message(&msg);
        assert!(serialized.ends_with('\n'));
    }

    #[test]
    fn deserialize_message_handles_trailing_newline() {
        let msg = ControlMessage::Ping;
        let serialized = serialize_message(&msg);
        let parsed = deserialize_message(&serialized).unwrap();
        assert_eq!(msg, parsed);
    }
}