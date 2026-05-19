use crate::audio::AudioCapture;
use crate::audio::AudioPlayback;
use crate::codec::OpusDecoder;
use crate::codec::OpusEncoder;
use crate::jitter::JitterBuffer;
use crate::packet::AudioPacket;
use anyhow::Result;
use std::net::UdpSocket;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};

/// 麦克风转发 Pipeline: 捕获 → Opus 编码 → UDP 发送
///
/// 泛型 C 允许注入真实 CpalCapture 或 MockCapture
pub struct MicForwardPipeline<C: AudioCapture> {
    capture: C,
    encoder: Option<OpusEncoder>,
    target_addr: String,
    seq_counter: Arc<AtomicU16>,
}

impl<C: AudioCapture> MicForwardPipeline<C> {
    pub fn new(capture: C, encoder: OpusEncoder, target_addr: String) -> Self {
        Self {
            capture,
            encoder: Some(encoder),
            target_addr,
            seq_counter: Arc::new(AtomicU16::new(0)),
        }
    }

    /// 运行 pipeline（阻塞式，在独立线程中调用）
    pub fn run(&mut self) -> Result<()> {
        let target_addr = self.target_addr.clone();
        let socket = UdpSocket::bind("0.0.0.0:0")?;
        let seq = self.seq_counter.clone();

        let encoder = Mutex::new(self.encoder.take().expect("encoder already consumed"));

        self.capture.start(Box::new(move |pcm_frame: Vec<i16>| {
            if let Ok(encoded) = encoder.lock().unwrap().encode(&pcm_frame) {
                let seq_num = seq.fetch_add(1, Ordering::Relaxed);
                let packet = AudioPacket {
                    sequence: seq_num,
                    payload: encoded,
                };
                let data = packet.encode();
                if let Err(e) = socket.send_to(&data, &target_addr) {
                    tracing::warn!("UDP send error: {}", e);
                }
            }
        }))?;

        Ok(())
    }
}

/// 音频回传 Pipeline: UDP 接收 → Jitter Buffer → Opus 解码 → 播放
///
/// 泛型 P 允许注入真实 CpalPlayback 或 MockPlayback
pub struct AudioReturnPipeline<P: AudioPlayback> {
    playback: P,
    decoder: OpusDecoder,
    listen_port: u16,
    jitter_buffer_size: usize,
}

impl<P: AudioPlayback> AudioReturnPipeline<P> {
    pub fn new(
        playback: P,
        decoder: OpusDecoder,
        listen_port: u16,
        jitter_buffer_size: usize,
    ) -> Self {
        Self {
            playback,
            decoder,
            listen_port,
            jitter_buffer_size,
        }
    }

    /// 运行 pipeline（阻塞式，在独立线程中调用）
    pub fn run(&mut self) -> Result<()> {
        let socket = UdpSocket::bind(format!("0.0.0.0:{}", self.listen_port))?;
        let mut jitter = JitterBuffer::new(self.jitter_buffer_size);
        let mut buf = [0u8; 4096];

        loop {
            match socket.recv_from(&mut buf) {
                Ok((len, _addr)) => {
                    if let Ok(packet) = AudioPacket::decode(&buf[..len]) {
                        jitter.push(packet.sequence, packet.payload);

                        while let result @ crate::jitter::JitterBufferResult::Data(_) =
                            jitter.pop()
                        {
                            if let crate::jitter::JitterBufferResult::Data(data) = result {
                                if let Ok(pcm) = self.decoder.decode(&data) {
                                    if let Err(e) = self.playback.push_frame(&pcm) {
                                        tracing::warn!("Playback error: {}", e);
                                    }
                                }
                            }
                        }

                        // 处理丢包 (PLC)
                        if let crate::jitter::JitterBufferResult::Lost = jitter.pop() {
                            if let Ok(pcm) = self.decoder.decode_plc() {
                                if let Err(e) = self.playback.push_frame(&pcm) {
                                    tracing::warn!("Playback PLC error: {}", e);
                                }
                            }
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!("UDP receive error: {}", e);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::audio::mock::*;
    use crate::codec::{OpusDecoder, OpusEncoder};
    use crate::config::AudioConfig;
    use crate::pipeline::{MicForwardPipeline, AudioReturnPipeline};

    #[test]
    fn mic_forward_pipeline_constructs() {
        let config = AudioConfig::default();
        let capture = MockCapture::silence(config.frame_samples(), 10);
        let encoder = OpusEncoder::new(&config).unwrap();
        let pipeline = MicForwardPipeline::new(capture, encoder, "127.0.0.1:9000".to_string());
        assert_eq!(pipeline.target_addr, "127.0.0.1:9000");
        assert!(pipeline.encoder.is_some());
    }

    #[test]
    fn audio_return_pipeline_constructs() {
        let config = AudioConfig::default();
        let playback = MockPlayback::new();
        let decoder = OpusDecoder::new(&config).unwrap();
        let pipeline = AudioReturnPipeline::new(playback, decoder, 9001, 3);
        assert_eq!(pipeline.listen_port, 9001);
    }
}