use anyhow::Result;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

/// 音频设备信息
#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub name: String,
    pub is_default: bool,
}

/// 音频捕获 trait (mockable)
///
/// 注意: 不要求 Send，因为 cpal::Stream 在 macOS 上不是 Send。
/// Pipeline 通过在独立线程中运行来处理线程安全。
pub trait AudioCapture {
    /// 启动捕获，每帧通过回调输出 PCM 数据
    /// 回调要求 Send，因为 cpal 的音频回调在独立线程中运行
    fn start(&mut self, on_frame: Box<dyn Fn(Vec<i16>) + Send>) -> Result<()>;
    /// 停止捕获
    fn stop(&mut self);
}

/// 音频播放 trait (mockable)
pub trait AudioPlayback {
    /// 将一帧 PCM 数据送入播放缓冲
    fn push_frame(&mut self, samples: &[i16]) -> Result<()>;
}

/// 列出可用的输入设备
pub fn list_input_devices() -> Vec<DeviceInfo> {
    let host = cpal::default_host();
    let default_name = host
        .default_input_device()
        .and_then(|d| d.name().ok());
    match host.input_devices() {
        Ok(iter) => iter
            .filter_map(|d| {
                let name = d.name().ok()?;
                Some(DeviceInfo {
                    is_default: default_name.as_ref() == Some(&name),
                    name,
                })
            })
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// 列出可用的输出设备
pub fn list_output_devices() -> Vec<DeviceInfo> {
    let host = cpal::default_host();
    let default_name = host
        .default_output_device()
        .and_then(|d| d.name().ok());
    match host.output_devices() {
        Ok(iter) => iter
            .filter_map(|d| {
                let name = d.name().ok()?;
                Some(DeviceInfo {
                    is_default: default_name.as_ref() == Some(&name),
                    name,
                })
            })
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// 基于 cpal 的真实音频捕获实现
pub struct CpalCapture {
    device_name: String,
    sample_rate: u32,
    channels: u16,
    frame_samples: usize,
    stream: Option<cpal::Stream>,
}

impl CpalCapture {
    pub fn new(device_name: &str, sample_rate: u32, channels: u16, frame_samples: usize) -> Result<Self> {
        Ok(Self {
            device_name: device_name.to_string(),
            sample_rate,
            channels,
            frame_samples,
            stream: None,
        })
    }

    fn find_device(&self) -> Result<cpal::Device> {
        let host = cpal::default_host();
        if self.device_name == "default" {
            host.default_input_device()
                .ok_or_else(|| anyhow::anyhow!("No default input device"))
        } else {
            host.input_devices()?
                .find(|d| d.name().map(|n| n == self.device_name).unwrap_or(false))
                .ok_or_else(|| anyhow::anyhow!("Input device '{}' not found", self.device_name))
        }
    }
}

impl AudioCapture for CpalCapture {
    fn start(&mut self, on_frame: Box<dyn Fn(Vec<i16>) + Send>) -> Result<()> {
        let device = self.find_device()?;
        let config = cpal::StreamConfig {
            sample_rate: cpal::SampleRate(self.sample_rate),
            channels: self.channels,
            buffer_size: cpal::BufferSize::Default,
        };

        let frame_samples = self.frame_samples;
        let channels = self.channels;
        let mut buffer: Vec<i16> = Vec::with_capacity(frame_samples * channels as usize);

        let stream = device.build_input_stream(
            &config,
            move |data: &[f32], _: &cpal::InputCallbackInfo| {
                for &sample in data {
                    let scaled = (sample * 32767.0).clamp(-32768.0, 32767.0);
                    buffer.push(scaled as i16);
                }
                while buffer.len() >= frame_samples * channels as usize {
                    let frame: Vec<i16> = buffer.drain(..frame_samples * channels as usize).collect();
                    on_frame(frame);
                }
            },
            |err| tracing::error!("Audio capture error: {}", err),
            None,
        )?;
        stream.play()?;
        self.stream = Some(stream);
        Ok(())
    }

    fn stop(&mut self) {
        self.stream = None;
    }
}

/// 基于 cpal 的真实音频播放实现
pub struct CpalPlayback {
    device_name: String,
    sample_rate: u32,
    channels: u16,
    stream: Option<cpal::Stream>,
}

impl CpalPlayback {
    pub fn new(device_name: &str, sample_rate: u32, channels: u16) -> Result<Self> {
        Ok(Self {
            device_name: device_name.to_string(),
            sample_rate,
            channels,
            stream: None,
        })
    }

    fn find_device(&self) -> Result<cpal::Device> {
        let host = cpal::default_host();
        if self.device_name == "default" {
            host.default_output_device()
                .ok_or_else(|| anyhow::anyhow!("No default output device"))
        } else {
            host.output_devices()?
                .find(|d| d.name().map(|n| n == self.device_name).unwrap_or(false))
                .ok_or_else(|| anyhow::anyhow!("Output device '{}' not found", self.device_name))
        }
    }
}

impl AudioPlayback for CpalPlayback {
    fn push_frame(&mut self, _samples: &[i16]) -> Result<()> {
        if self.stream.is_none() {
            let device = self.find_device()?;
            let config = cpal::StreamConfig {
                sample_rate: cpal::SampleRate(self.sample_rate),
                channels: self.channels,
                buffer_size: cpal::BufferSize::Default,
            };
            let stream = device.build_output_stream(
                &config,
                move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    data.fill(0.0);
                },
                |err| tracing::error!("Audio playback error: {}", err),
                None,
            )?;
            stream.play()?;
            self.stream = Some(stream);
        }
        // TODO: Phase 4 实现 ring buffer 的真实 push 逻辑
        Ok(())
    }
}

// ============================================================================
// Mock 实现 (用于测试)
// ============================================================================

#[cfg(test)]
pub mod mock {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// Mock 音频捕获: 按序输出预设帧
    pub struct MockCapture {
        pub frames: Vec<Vec<i16>>,
    }

    impl MockCapture {
        pub fn new(frames: Vec<Vec<i16>>) -> Self {
            Self { frames }
        }

        /// 生成正弦波测试帧
        pub fn sine_wave(freq: f32, sample_rate: u32, frame_samples: usize, num_frames: usize) -> Self {
            let mut frames = Vec::with_capacity(num_frames);
            for frame_idx in 0..num_frames {
                let mut frame = Vec::with_capacity(frame_samples);
                for i in 0..frame_samples {
                    let t = (frame_idx * frame_samples + i) as f32 / sample_rate as f32;
                    let value = (2.0 * std::f32::consts::PI * freq * t).sin();
                    frame.push((value * 32767.0) as i16);
                }
                frames.push(frame);
            }
            Self { frames }
        }

        /// 生成静音帧
        pub fn silence(frame_samples: usize, num_frames: usize) -> Self {
            Self {
                frames: vec![vec![0i16; frame_samples]; num_frames],
            }
        }
    }

    impl AudioCapture for MockCapture {
        fn start(&mut self, on_frame: Box<dyn Fn(Vec<i16>) + Send>) -> Result<()> {
            for frame in &self.frames {
                on_frame(frame.clone());
            }
            Ok(())
        }

        fn stop(&mut self) {}
    }

    /// Mock 音频播放: 记录所有接收的帧
    #[derive(Debug)]
    pub struct MockPlayback {
        pub recorded: Arc<Mutex<Vec<Vec<i16>>>>,
    }

    impl MockPlayback {
        pub fn new() -> Self {
            Self {
                recorded: Arc::new(Mutex::new(Vec::new())),
            }
        }

        pub fn get_recorded(&self) -> Vec<Vec<i16>> {
            self.recorded.lock().unwrap().clone()
        }
    }

    impl AudioPlayback for MockPlayback {
        fn push_frame(&mut self, samples: &[i16]) -> Result<()> {
            self.recorded.lock().unwrap().push(samples.to_vec());
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::mock::*;
    use super::{AudioCapture, AudioPlayback};
    use std::sync::{Arc, Mutex};

    #[test]
    fn mock_capture_outputs_frames() {
        let frames = vec![vec![1, 2, 3], vec![4, 5, 6]];
        let mut capture = MockCapture::new(frames.clone());
        let output: Arc<Mutex<Vec<Vec<i16>>>> = Arc::new(Mutex::new(Vec::new()));
        let output_clone = output.clone();
        capture
            .start(Box::new(move |frame| {
                output_clone.lock().unwrap().push(frame);
            }))
            .unwrap();
        assert_eq!(*output.lock().unwrap(), frames);
    }

    #[test]
    fn mock_playback_records_frames() {
        let mut playback = MockPlayback::new();
        playback.push_frame(&[1, 2, 3]).unwrap();
        playback.push_frame(&[4, 5, 6]).unwrap();
        assert_eq!(playback.get_recorded(), vec![vec![1, 2, 3], vec![4, 5, 6]]);
    }

    #[test]
    fn sine_wave_generation() {
        let capture = MockCapture::sine_wave(440.0, 48000, 960, 3);
        assert_eq!(capture.frames.len(), 3);
        assert_eq!(capture.frames[0].len(), 960);
        assert!(capture.frames[0].iter().any(|&s| s != 0));
    }

    #[test]
    fn silence_generation() {
        let capture = MockCapture::silence(960, 5);
        assert_eq!(capture.frames.len(), 5);
        assert!(capture.frames.iter().all(|f| f.iter().all(|&s| s == 0)));
    }
}