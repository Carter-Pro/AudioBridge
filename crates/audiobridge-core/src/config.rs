use serde::{Deserialize, Serialize};

/// 应用配置
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    /// 网络配置
    pub network: NetworkConfig,
    /// 音频配置
    pub audio: AudioConfig,
    /// 流开关
    pub streams: StreamsConfig,
    /// 设备配置
    pub devices: DevicesConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            network: NetworkConfig::default(),
            audio: AudioConfig::default(),
            streams: StreamsConfig::default(),
            devices: DevicesConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkConfig {
    /// 服务器监听地址 (Server 模式)
    pub listen_addr: String,
    /// TCP 端口
    pub tcp_port: u16,
    /// UDP 端口起始值
    pub udp_port_base: u16,
    /// 远端服务器地址 (Client 模式)
    pub server_addr: String,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            listen_addr: "0.0.0.0".to_string(),
            tcp_port: 8080,
            udp_port_base: 9000,
            server_addr: "192.168.1.50".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioConfig {
    /// 采样率 (Hz)
    pub sample_rate: u32,
    /// 通道数
    pub channels: u16,
    /// 每帧时长 (ms)
    pub frame_ms: u32,
    /// Opus 比特率 (bps)
    pub opus_bitrate: u32,
}

impl AudioConfig {
    /// 每帧采样数 = sample_rate * frame_ms / 1000
    pub fn frame_samples(&self) -> usize {
        (self.sample_rate as usize * self.frame_ms as usize) / 1000
    }
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            sample_rate: 48000,
            channels: 1,
            frame_ms: 20,
            opus_bitrate: 32000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamsConfig {
    /// 麦克风转发开关
    pub mic_forward: bool,
    /// 音频回传开关
    pub audio_return: bool,
}

impl Default for StreamsConfig {
    fn default() -> Self {
        Self {
            mic_forward: true,
            audio_return: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DevicesConfig {
    /// 麦克风捕获设备名称
    pub mic_capture: String,
    /// 音频播放设备名称
    pub playback: String,
    /// macOS: 虚拟麦克风设备名称 (BlackHole)
    pub virtual_mic: String,
}

impl Default for DevicesConfig {
    fn default() -> Self {
        Self {
            mic_capture: "default".to_string(),
            playback: "default".to_string(),
            virtual_mic: "BlackHole 2ch".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid() {
        let config = AppConfig::default();
        assert_eq!(config.audio.sample_rate, 48000);
        assert_eq!(config.audio.channels, 1);
        assert_eq!(config.audio.frame_ms, 20);
        assert_eq!(config.audio.frame_samples(), 960);
        assert_eq!(config.network.tcp_port, 8080);
        assert!(config.streams.mic_forward);
        assert!(config.streams.audio_return);
    }

    #[test]
    fn config_serialization_roundtrip() {
        let config = AppConfig::default();
        let json = serde_json::to_string(&config).unwrap();
        let parsed: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(config.audio.sample_rate, parsed.audio.sample_rate);
        assert_eq!(config.audio.frame_samples(), parsed.audio.frame_samples());
    }

    #[test]
    fn frame_samples_calculation() {
        let config = AudioConfig {
            sample_rate: 48000,
            channels: 1,
            frame_ms: 20,
            opus_bitrate: 32000,
        };
        assert_eq!(config.frame_samples(), 960);
    }
}