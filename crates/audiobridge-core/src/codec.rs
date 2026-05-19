use anyhow::Result;
use crate::config::AudioConfig;

/// Opus 编码器封装
pub struct OpusEncoder {
    encoder: opus::Encoder,
}

impl OpusEncoder {
    pub fn new(config: &AudioConfig) -> Result<Self> {
        let channels = if config.channels == 1 {
            opus::Channels::Mono
        } else {
            opus::Channels::Stereo
        };
        let mut encoder = opus::Encoder::new(
            config.sample_rate,
            channels,
            opus::Application::Voip,
        )?;
        encoder.set_bitrate(opus::Bitrate::Bits(config.opus_bitrate as i32))?;
        Ok(Self {
            encoder,
        })
    }

    /// PCM 数据 → Opus 包
    pub fn encode(&mut self, pcm: &[i16]) -> Result<Vec<u8>> {
        let mut output = vec![0u8; 4000]; // Opus 最大包大小约 4000 bytes
        let len = self.encoder.encode(pcm, &mut output)?;
        output.truncate(len);
        Ok(output)
    }
}

/// Opus 解码器封装
pub struct OpusDecoder {
    decoder: opus::Decoder,
    frame_samples: usize,
    channels: u16,
}

impl OpusDecoder {
    pub fn new(config: &AudioConfig) -> Result<Self> {
        let channels = if config.channels == 1 {
            opus::Channels::Mono
        } else {
            opus::Channels::Stereo
        };
        let decoder = opus::Decoder::new(
            config.sample_rate,
            channels,
        )?;
        Ok(Self {
            decoder,
            frame_samples: config.frame_samples(),
            channels: config.channels,
        })
    }

    /// Opus 包 → PCM 数据
    pub fn decode(&mut self, packet: &[u8]) -> Result<Vec<i16>> {
        let mut output = vec![0i16; self.frame_samples * self.channels as usize];
        let len = self.decoder.decode(packet, &mut output, false)?;
        output.truncate(len * self.channels as usize);
        Ok(output)
    }

    /// 丢包隐藏 (Packet Loss Concealment)
    pub fn decode_plc(&mut self) -> Result<Vec<i16>> {
        let mut output = vec![0i16; self.frame_samples * self.channels as usize];
        let len = self.decoder.decode(&[], &mut output, true)?;
        output.truncate(len * self.channels as usize);
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_config() -> AudioConfig {
        AudioConfig::default()
    }

    fn generate_sine(freq: f32, sample_rate: u32, num_samples: usize) -> Vec<i16> {
        (0..num_samples)
            .map(|i| {
                let t = i as f32 / sample_rate as f32;
                let value = (2.0 * std::f32::consts::PI * freq * t).sin();
                (value * 32767.0) as i16
            })
            .collect()
    }

    #[test]
    fn opus_roundtrip_sine_wave() {
        let config = default_config();
        let mut enc = OpusEncoder::new(&config).unwrap();
        let mut dec = OpusDecoder::new(&config).unwrap();

        // Opus VoIP 模式 32kbps 对纯正弦波有 algorithmic delay 和模式失真，
        // 逐样本 SNR 不适合直接比对。这里验证功能正确性：
        // 1) 编码输出非空，2) 解码长度正确，3) 解码信号有能量（非静音）
        let num_frames = 5;
        for _ in 0..num_frames {
            let original = generate_sine(440.0, config.sample_rate, config.frame_samples());
            let encoded = enc.encode(&original).unwrap();
            let decoded = dec.decode(&encoded).unwrap();

            // 编码应产生小包（32kbps @ 20ms ≈ 80 bytes）
            assert!(!encoded.is_empty(), "Encoded output is empty");
            assert!(encoded.len() < 400, "Encoded packet too large: {} bytes", encoded.len());

            // 解码长度应匹配
            assert_eq!(decoded.len(), original.len(), "Decoded length mismatch");

            // 解码信号应有能量（非静音）
            let max_amp = decoded.iter().map(|&s| s.unsigned_abs()).max().unwrap_or(0);
            assert!(max_amp > 100, "Decoded signal too quiet, max amplitude {}", max_amp);
        }
    }

    #[test]
    fn opus_roundtrip_silence() {
        let config = default_config();
        let mut enc = OpusEncoder::new(&config).unwrap();
        let mut dec = OpusDecoder::new(&config).unwrap();

        let original = vec![0i16; config.frame_samples()];
        let encoded = enc.encode(&original).unwrap();
        let decoded = dec.decode(&encoded).unwrap();

        // 静音帧解码后应该接近零
        let max_amp = decoded.iter().map(|&s| s.unsigned_abs()).max().unwrap_or(0);
        assert!(max_amp < 500, "Silence decoded with amplitude {}", max_amp);
    }

    #[test]
    fn opus_plc_produces_output() {
        let config = default_config();
        let mut enc = OpusEncoder::new(&config).unwrap();
        let mut dec = OpusDecoder::new(&config).unwrap();

        // 先编码一帧，让解码器有状态
        let sine = generate_sine(440.0, config.sample_rate, config.frame_samples());
        let encoded = enc.encode(&sine).unwrap();
        dec.decode(&encoded).unwrap();

        // PLC 应该产生一帧数据
        let plc_output = dec.decode_plc().unwrap();
        assert_eq!(plc_output.len(), config.frame_samples());
    }

    #[test]
    fn encoded_packet_is_small() {
        let config = default_config();
        let mut enc = OpusEncoder::new(&config).unwrap();

        let sine = generate_sine(440.0, config.sample_rate, config.frame_samples());
        let encoded = enc.encode(&sine).unwrap();

        // 32kbps Opus @ 20ms ≈ 80 bytes
        assert!(encoded.len() < 400, "Encoded packet too large: {} bytes", encoded.len());
    }

    #[test]
    fn multiple_frames_roundtrip() {
        let config = default_config();
        let mut enc = OpusEncoder::new(&config).unwrap();
        let mut dec = OpusDecoder::new(&config).unwrap();

        // 连续编码/解码多帧
        for i in 0..5 {
            let freq = 220.0 * (i + 1) as f32;
            let original = generate_sine(freq, config.sample_rate, config.frame_samples());
            let encoded = enc.encode(&original).unwrap();
            let decoded = dec.decode(&encoded).unwrap();
            assert_eq!(decoded.len(), original.len());
        }
    }
}