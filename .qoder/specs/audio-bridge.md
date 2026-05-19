# AudioBridge 项目实施方案

## Context

**问题**：开发者在 Windows 上通过 Jump Desktop 远程连接 macOS 进行语音助手项目开发。远程桌面可以传画面但不能完整处理音频 — 需要将 Windows 麦克风转发到 macOS 虚拟麦克风，同时将 macOS 系统音频回传到 Windows 播放。

**约束**：
- Windows 机器只做控制机，不安装开发环境（全部开发在 macOS 完成，交叉编译出 Windows 二进制）
- 最大化自动化测试，最终只做验收测试（不上真机调试）
- 两端都需要桌面 GUI 应用进行配置和管理

**已确认的技术决策**：

| 决策项 | 选择 |
|--------|------|
| macOS 虚拟音频设备 | BlackHole (GPL-3.0) |
| macOS 最低版本 | 14.4+ (可用 Core Audio Process Taps) |
| 音频编码 | Opus (低延迟, 32kbps 语音质量) |
| 开发语言 | Rust |
| GUI 框架 | Tauri (web 前端 + Rust 后端) |
| Windows 交叉编译 | mingw-w64 + `x86_64-pc-windows-gnu` target |

---

## 系统架构总览

### 架构模式：Client-Server + Tauri

macOS 和 Windows 运行同一个 Tauri 应用，根据用户选择运行在 **Server** 或 **Client** 模式：

```
┌─────────────────────────────────┐     ┌─────────────────────────────────┐
│         Windows (Client)        │     │          macOS (Server)         │
│                                 │     │                                 │
│  ┌───────────┐                  │     │                  ┌───────────┐  │
│  │ WASAPI    │──┐               │     │               ┌──│ BlackHole │  │
│  │ Mic       │  │  Opus/UDP     │     │  Opus/UDP    │  │ (virtual  │  │
│  │ Capture   │  ├───────────────┼─────┼──────────────┤  │  mic in)  │  │
│  └───────────┘  │               │     │               │  └───────────┘  │
│                 │  mic_forward  │     │  mic_forward   │                 │
│                 │  (W → M)      │     │  (W → M)       │                 │
│                 │               │     │               │                 │
│  ┌───────────┐  │               │     │               │  ┌───────────┐  │
│  │ WASAPI    │◄─┘  Opus/UDP     │     │  Opus/UDP     └──│ Process   │  │
│  │ Playback  │◄────────────────┼─────┼──────────────────│  Taps     │  │
│  └───────────┘                  │     │                  │(14.4+)    │  │
│                audio_return     │     │  audio_return    └───────────┘  │
│                (M → W)          │     │  (M → W)                        │
│                                 │     │                                 │
│            TCP Control ◄────────┼─────┼── TCP Control                   │
└─────────────────────────────────┘     └─────────────────────────────────┘
```

### 两条音频流

| 流名称 | 方向 | 源 → 目标 | 用途 |
|--------|------|----------|------|
| `mic_forward` | W→M | Windows 物理麦克风 → macOS BlackHole 虚拟输入 | 语音助手接收用户语音 |
| `audio_return` | M→W | macOS 系统音频 → Windows 扬声器 | 开发者听到助手响应 |

---

## 统一音频参数

```
Sample Rate:  48000 Hz
Channels:     1 (mono)
Frame Size:   20ms (960 samples)
Bit Depth:    16-bit signed integer (S16LE)
Opus Mode:    OPUS_APPLICATION_VOIP
Opus Bitrate: 32000 bps
```

---

## 网络协议

### 数据包格式 (UDP)

每个音频流独占一个 UDP socket。每个包 = 一个 Opus 帧 (20ms 音频)。

```
 Offset  Size   Field
 ─────────────────────────
 [0..2)   u16    sequence_number (Big Endian)
 [2..N)   [u8]   opus_frame
```

### 控制协议 (TCP)

JSON-Lines 格式 (每行一个 JSON 对象，换行符分隔)。

**握手流程：**

```
1. Client → Server:  HELLO    {"type":"hello","version":1,"streams":["mic_forward"]}
2. Server → Client:  ACK      {"type":"hello_ack","version":1,"streams":["audio_return"],"udp_port_base":9000}
3. Server → Client:  START    {"type":"start","streams":[
                                   {"name":"mic_forward","udp_port":9000},
                                   {"name":"audio_return","udp_port":9001}
                               ],"audio":{"sample_rate":48000,"channels":1,"frame_ms":20}}
   (此时音频流开始传输)
```

**运行时消息：**
- `{"type":"ping"}` / `{"type":"pong"}` — 心跳 (5秒间隔)
- `{"type":"mute","stream":"mic_forward"}` / `{"type":"unmute","stream":"mic_forward"}`
- `{"type":"error","message":"..."}`  — 服务端错误通知

---

## 项目结构

```
AudioBridge/
├── Cargo.toml                      # workspace root
├── .cargo/
│   └── config.toml                 # 交叉编译配置 (mingw linker)
│
├── crates/
│   ├── audiobridge-core/           # 核心库: 纯逻辑，无 GUI 依赖，完全可测
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs              # crate root, re-exports
│   │       ├── audio.rs            # 音频 I/O trait 抽象 (mockable)
│   │       ├── codec.rs            # Opus 编解码封装
│   │       ├── protocol.rs         # 控制协议消息类型 (serde)
│   │       ├── packet.rs           # UDP 数据包格式定义
│   │       ├── transport.rs        # TCP 控制通道 + UDP 数据通道
│   │       ├── pipeline.rs         # 音频流 pipeline (MicForward, AudioReturn)
│   │       ├── jitter.rs           # Jitter buffer 实现
│   │       └── config.rs           # 配置结构体和加载
│   │
│   └── audiobridge-app/            # Tauri 桌面应用
│       ├── Cargo.toml              # 依赖 audiobridge-core + tauri
│       ├── tauri.conf.json
│       ├── build.rs
│       ├── icons/                  # 应用图标 (所有尺寸)
│       ├── src/
│       │   ├── main.rs             # Tauri 入口
│       │   ├── commands.rs         # Tauri IPC 命令 (前端调用的后端函数)
│       │   ├── app.rs              # 应用状态 (Server/Client 角色)
│       │   └── menu.rs             # 系统托盘菜单
│       └── ui/                     # Web 前端
│           ├── index.html
│           ├── styles.css
│           ├── app.js              # 前端交互逻辑
│           └── components/         # UI 组件
│               ├── server-view.js
│               ├── client-view.js
│               ├── device-selector.js
│               └── log-viewer.js
│
├── tests/
│   ├── integration/                # 集成测试 (使用 mocks 或 localhost)
│   │   ├── loopback.rs             # 本地回环: capture → encode → decode → playback
│   │   └── protocol.rs             # TCP 握手 + UDP 传输
│   └── common/
│       └── mod.rs                  # 测试工具: mock audio, pre-recorded PCM
│
└── scripts/
    └── setup-macos.sh              # macOS: 安装 BlackHole, 权限配置, Multi-Output 设备
```

### 关键 Crate 依赖

**audiobridge-core:**
```toml
[dependencies]
cpal = "0.15"
opus = "0.3"
tokio = { version = "1", features = ["net", "sync", "macros", "rt-multi-thread"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
tracing = "0.1"
anyhow = "1"
thiserror = "1"

[dev-dependencies]
tokio-test = "0.4"
```

**audiobridge-app:**
```toml
[dependencies]
audiobridge-core = { path = "../audiobridge-core" }
tauri = { version = "2", features = ["tray-icon"] }
tauri-plugin-shell = "2"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
tokio = { version = "1", features = ["full"] }
tracing = "0.1"
tracing-subscriber = "0.3"
```

### 交叉编译配置

`.cargo/config.toml`:
```toml
[target.x86_64-pc-windows-gnu]
linker = "x86_64-w64-mingw32-gcc"
```

macOS 环境准备:
```bash
brew install mingw-w64
rustup target add x86_64-pc-windows-gnu
```

构建 Windows 版本:
```bash
cargo build --release --target x86_64-pc-windows-gnu -p audiobridge-app
```

---

## 核心模块设计

### `audiobridge-core::audio` — 可 Mock 的音频抽象层

使用 trait 隔离平台差异，支持 mock 替换，实现自动化测试。

```rust
/// 音频设备信息
pub struct DeviceInfo {
    pub name: String,
    pub is_default: bool,
}

/// 音频配置
pub struct AudioConfig {
    pub sample_rate: u32,
    pub channels: u16,
    pub frame_samples: usize,  // 每帧采样数 (48000 * 0.02 = 960)
}

/// 音频捕获 trait (mockable)
pub trait AudioCapture: Send {
    /// 启动捕获，每帧通过回调输出 PCM 数据
    fn start(&mut self, on_frame: Box<dyn Fn(Vec<i16>) + Send>) -> Result<()>;
    fn stop(&mut self);
}

/// 音频播放 trait (mockable)
pub trait AudioPlayback: Send {
    /// 将一帧 PCM 数据送入播放缓冲
    fn push_frame(&mut self, samples: &[i16]) -> Result<()>;
}

/// 真实实现: 基于 cpal
pub struct CpalCapture { /* cpal input stream */ }
impl AudioCapture for CpalCapture { /* ... */ }

pub struct CpalPlayback { /* cpal output stream */ }
impl AudioPlayback for CpalPlayback { /* ... */ }

/// Mock 实现: 用于测试
#[cfg(test)]
pub struct MockCapture {
    frames: Vec<Vec<i16>>,  // 预设的测试音频帧
}
#[cfg(test)]
impl AudioCapture for MockCapture { /* 按序输出预设帧 */ }

#[cfg(test)]
pub struct MockPlayback {
    recorded: Vec<Vec<i16>>,  // 记录所有播放的帧
}
#[cfg(test)]
impl AudioPlayback for MockPlayback { /* 记录帧以便断言 */ }

/// 设备枚举 (非 trait, 直接调用 cpal)
pub fn list_input_devices() -> Vec<DeviceInfo>;
pub fn list_output_devices() -> Vec<DeviceInfo>;
```

### `audiobridge-core::codec` — Opus 编解码

```rust
pub struct OpusEncoder { /* opus::Encoder */ }
impl OpusEncoder {
    pub fn new(config: &AudioConfig) -> Result<Self>;
    /// PCM (960 samples) → Opus packet
    pub fn encode(&mut self, pcm: &[i16]) -> Result<Vec<u8>>;
}

pub struct OpusDecoder { /* opus::Decoder */ }
impl OpusDecoder {
    pub fn new(config: &AudioConfig) -> Result<Self>;
    /// Opus packet → PCM (960 samples)
    pub fn decode(&mut self, packet: &[u8]) -> Result<Vec<i16>>;
    /// 丢包隐藏: 基于上一帧预测当前帧
    pub fn decode_plc(&mut self) -> Result<Vec<i16>>;
}
```

### `audiobridge-core::protocol` — 控制消息

```rust
#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(tag = "type")]
pub enum ControlMessage {
    Hello { version: u32, streams: Vec<String> },
    HelloAck { version: u32, streams: Vec<String>, udp_port_base: u16 },
    Start { streams: Vec<StreamInfo>, audio: AudioConfigData },
    Ping,
    Pong,
    Mute { stream: String },
    Unmute { stream: String },
    Error { message: String },
    Bye,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub struct StreamInfo {
    pub name: String,
    pub udp_port: u16,
}
```

### `audiobridge-core::pipeline` — 音频流组装

Pipeline 不直接依赖 cpal，而是依赖 trait。构造时注入具体实现。

```rust
pub struct MicForwardPipeline<C: AudioCapture> {
    capture: C,
    encoder: OpusEncoder,
    sender: UdpSender,
}
impl<C: AudioCapture> MicForwardPipeline<C> {
    pub async fn run(&mut self) -> Result<()>;
}

pub struct AudioReturnPipeline<P: AudioPlayback> {
    receiver: UdpReceiver,
    decoder: OpusDecoder,
    jitter: JitterBuffer,
    playback: P,
}
impl<P: AudioPlayback> AudioReturnPipeline<P> {
    pub async fn run(&mut self) -> Result<()>;
}
```

### `audiobridge-core::jitter` — Jitter Buffer

```rust
pub struct JitterBuffer {
    buffer: VecDeque<Option<Vec<u8>>>,
    capacity: usize,
    next_seq: u16,
}
impl JitterBuffer {
    pub fn new(frame_count: usize) -> Self;  // 建议 3 帧 = 60ms
    pub fn push(&mut self, seq: u16, data: Vec<u8>);
    pub fn pop(&mut self) -> Option<Vec<u8>>;  // None = 丢包, 调用方应做 PLC
}
```

---

## macOS 特殊处理

### Process Taps (系统音频捕获, macOS 14.4+)

这个部分不能用 `cpal`，需要直接调用 Core Audio FFI。通过条件编译实现：

```rust
#[cfg(target_os = "macos")]
pub struct SystemAudioCapture { /* AudioHardwareCreateProcessTap */ }
#[cfg(target_os = "macos")]
impl AudioCapture for SystemAudioCapture { /* ... */ }
```

- 调用 `AudioHardwareCreateProcessTap` 创建系统级 audio tap
- 需要在 Info.plist 中声明 `NSAudioCaptureUsageDescription`
- 参考实现: `insidegui/AudioCap` (BSD-2-Clause)

### BlackHole 安装

- 用户需预先安装 BlackHole: `brew install blackhole-2ch`
- `scripts/setup-macos.sh` 自动化安装、验证、创建 Multi-Output 设备

### Multi-Output 聚合设备

用户需要同时听系统声音 + 转发给 Windows 时，脚本创建 Multi-Output 设备：
- 包含: 物理输出 + BlackHole
- 设为默认输出: 系统音频同时到扬声器 + BlackHole (供 Process Taps 捕获)

---

## GUI 设计 (Tauri)

### 布局

应用启动后自动检测角色：
- **未配置**: 提示用户选择 Server 或 Client 模式
- **已配置**: 恢复上次配置

#### Server 视图 (macOS)

```
┌──────────────────────────────────────────────────┐
│  AudioBridge Server                     [— □ ×] │
│                                                  │
│  Status: ● Connected — 1 client                  │
│                                                  │
│  ── Network ──────────────────────────────────── │
│  Listen Address ┌──────────┐  Port ┌──────┐     │
│                 │ 0.0.0.0  │       │ 8080 │     │
│                 └──────────┘       └──────┘     │
│  UDP Port Base  ┌──────┐                        │
│                 │ 9000 │                        │
│                 └──────┘                        │
│                                                  │
│  ── Streams ──────────────────────────────────── │
│  ☑ Mic Forward    (Windows Mic → Virtual Mic)   │
│  ☑ Audio Return   (Mac Audio → Windows)         │
│                                                  │
│  ── Devices ──────────────────────────────────── │
│  Virtual Mic ┌───────────────────┐              │
│              │ BlackHole 2ch  ▼  │              │
│              └───────────────────┘              │
│                                                  │
│  Audio: 48kHz Mono · Opus 32kbps                │
│                                                  │
│  ┌──────────────┐  ┌────────┐                   │
│  │ ▶ Start      │  │  Stop  │                   │
│  └──────────────┘  └────────┘                   │
│                                                  │
│  ── Log ──────────────────────────────────────── │
│  [12:30:01] Server listening on :8080            │
│  [12:30:05] Client connected: 192.168.1.100     │
│  [12:30:05] Stream started: mic_forward          │
│  [12:30:05] Stream started: audio_return         │
│  ─────────────────────────────────────────────── │
└──────────────────────────────────────────────────┘
```

#### Client 视图 (Windows)

```
┌──────────────────────────────────────────────────┐
│  AudioBridge Client                     [— □ ×] │
│                                                  │
│  Status: ● Connected to 192.168.1.50             │
│                                                  │
│  ── Network ──────────────────────────────────── │
│  Server ┌───────────────┐  Port ┌──────┐        │
│         │ 192.168.1.50  │       │ 8080 │        │
│         └───────────────┘       └──────┘        │
│                                                  │
│  ── Streams ──────────────────────────────────── │
│  ☑ Mic Forward    (Mic → Virtual Mic)           │
│  ☑ Audio Return   (Mac Audio → Speaker)         │
│                                                  │
│  ── Devices ──────────────────────────────────── │
│  Microphone ┌───────────────────┐               │
│             │ Default Input  ▼  │               │
│             └───────────────────┘               │
│  Speaker    ┌───────────────────┐               │
│             │ Default Output ▼  │               │
│             └───────────────────┘               │
│                                                  │
│  Audio: 48kHz Mono · Opus 32kbps                │
│                                                  │
│  ┌──────────────┐  ┌───────────┐                │
│  │ ▶ Connect    │  │Disconnect │                │
│  └──────────────┘  └───────────┘                │
│                                                  │
│  ── Log ──────────────────────────────────────── │
│  [12:30:03] Connected to 192.168.1.50:8080      │
│  [12:30:03] Negotiated: mic_forward, audio_return│
│  ─────────────────────────────────────────────── │
└──────────────────────────────────────────────────┘
```

### Tauri 前后端通信

前端 (JS) 通过 Tauri IPC 调用后端 (Rust):

```javascript
// 获取可用的输入设备列表
const devices = await invoke('list_input_devices');

// 启动服务器
await invoke('start_server', {
  listenAddr: '0.0.0.0:8080',
  udpPortBase: 9000,
  config: { /* audio, streams, devices */ }
});

// 连接服务器
await invoke('connect_to_server', {
  serverAddr: '192.168.1.50:8080',
  config: { /* audio, streams, devices */ }
});

// 监听状态变化 (后端推送)
listen('status_update', (event) => {
  console.log(event.payload); // { state: 'connected', clientIp: '...' }
});
```

---

## 测试策略

### 测试金字塔

```
         ┌─────────┐
         │ 验收测试 │  ← 唯一的手动测试 (真机 Win↔Mac)
         ├─────────┤
         │ 集成测试 │  ← localhost 环境, 真实 Opus + 网络
         ├─────────┤
         │ 单元测试 │  ← 无外部依赖, Mock audio, 低至毫秒级
         └─────────┘
```

### 单元测试 (在 macOS 上运行, `#[cfg(test)]`)

每个核心模块都有内联单元测试，完全不依赖硬件：

| 模块 | 测试内容 | Mock 依赖 |
|------|---------|----------|
| `protocol` | 序列化/反序列化所有消息类型, 无效 JSON 处理 | 无 |
| `packet` | UDP 包编码/解码, sequence number 环绕 (65535→0) | 无 |
| `codec` | Opus 编解码往返: 正弦波/静音 → encode → decode, 对比 SNR | 无 |
| `jitter` | 按序到达/乱序/丢包/重复包/缓冲区满 | 无 |
| `config` | JSON 解析, 默认值, 验证逻辑 | 无 |
| `transport` | TCP 握手协议, Ping/Pong 超时 | tokio::test, localhost socket |
| `pipeline` | 完整 pipeline 用 Mock audio + localhost UDP | MockCapture, MockPlayback |

示例:
```rust
#[test]
fn opus_roundtrip_sine_wave() {
    let config = AudioConfig::default();
    let mut enc = OpusEncoder::new(&config).unwrap();
    let mut dec = OpusDecoder::new(&config).unwrap();

    let original = generate_sine(440.0, config.sample_rate, config.frame_samples);
    let encoded = enc.encode(&original).unwrap();
    let decoded = dec.decode(&encoded).unwrap();

    let snr = compute_snr(&original, &decoded);
    assert!(snr > 30.0, "SNR {}dB too low, audio degraded", snr);
}

#[test]
fn jitter_buffer_lost_packet_returns_none() {
    let mut jb = JitterBuffer::new(3);
    jb.push(1, vec![1, 2, 3]);      // seq 1 先到
    assert!(jb.pop().is_none());     // 等 seq 0 → 丢包
    assert_eq!(jb.pop().unwrap(), vec![1, 2, 3]); // seq 1 正常
}
```

### 集成测试 (在 macOS 上运行, `tests/integration/`)

使用真实的 Opus + localhost UDP/TCP，不需要真实音频硬件：

| 测试 | 内容 |
|------|------|
| `loopback_mic_to_speaker` | 使用 MockCapture (预录 PCM) → 真实 Opus → MockPlayback, 验证音频可还原 |
| `tcp_handshake` | 启动测试 server → client 连接 → 完成握手 → 验证 START 消息 |
| `udp_stream` | Server 和 Client 在同一进程, 启动 UDP 发送/接收, 验证 packet 序列 |
| `reconnection` | 模拟 TCP 断开 → client auto-reconnect → 验证握手重发 |

### 验收测试 (仅一次, 真机 Win↔Mac)

在开发完成后执行，不纳入日常开发循环：

1. macOS 安装 BlackHole, 运行 setup 脚本
2. 交叉编译 Windows 二进制, 拷贝到 Windows
3. 两端启动应用, macOS 选 Server, Windows 选 Client
4. 验证: Windows 麦克风 → macOS BlackHole (macOS 录音软件可捕获)
5. 验证: macOS 播放音频 → Windows 扬声器
6. Tailscale 连接验证

---

## 开发环境

### 全部在 macOS 完成

```
brew install mingw-w64          # Windows 交叉编译
brew install blackhole-2ch      # 虚拟音频设备
rustup target add x86_64-pc-windows-gnu

# 开发运行 (macOS, 自动 HMR):
cd crates/audiobridge-app
cargo tauri dev

# 单元/集成测试 (macOS):
cargo test --workspace

# 构建 macOS 应用:
cargo tauri build --target aarch64-apple-darwin

# 构建 Windows 应用:
cargo tauri build --target x86_64-pc-windows-gnu
```

### CI 建议 (可选)

GitHub Actions 可同时构建两个平台的 release:
- macOS: `macos-latest` runner, 直接构建
- Windows: `windows-latest` runner, 构建 .msi/.exe (避免交叉编译复杂性)

---

## 实施阶段

### Phase 1: 项目骨架 + 核心接口
- Cargo workspace 创建 (`audiobridge-core`, `audiobridge-app`)
- `audiobridge-core`: `config`, `audio` trait 定义 (含 Mock 实现), `protocol` 类型
- `audiobridge-app`: Tauri 脚手架, 空白 UI, 模式选择页面
- **产物**: 可在 macOS 上 `cargo test` 通过, `cargo tauri dev` 看到 UI

### Phase 2: 音频编解码 + 单元测试
- `audiobridge-core::codec`: Opus encoder/decoder + roundtrip 测试
- `audiobridge-core::jitter`: Jitter buffer + 乱序/丢包测试
- `audiobridge-core::packet`: UDP 包格式 + 测试
- **产物**: `cargo test` 覆盖 codec/jitter/packet 模块

### Phase 3: 网络传输 + 集成测试
- `audiobridge-core::transport`: TCP 控制通道 + UDP 数据通道
- `audiobridge-core::pipeline`: MicForward + AudioReturn pipeline (依赖 trait, 可 mock)
- 集成测试: TCP 握手, UDP pipeline 用 mock audio + localhost
- **产物**: 在 macOS 单机上 mock 打通完整 pipeline

### Phase 4: 平台音频实现
- `audiobridge-core::audio`: `CpalCapture`, `CpalPlayback` (真实实现)
- `audiobridge-core::audio`: `SystemAudioCapture` (macOS Process Taps, `#[cfg]`)
- 在 macOS 上本地回环测试: 真实 mic → Opus → decode → 真实 speaker
- **产物**: macOS 单机音频回环验证通过

### Phase 5: Tauri GUI
- `audiobridge-app::commands`: Tauri IPC 命令桥接 core 库
- `audiobridge-app::app`: 应用状态管理 (Server/Client role, 启动/停止)
- `ui/`: 完整前端: Server 视图 / Client 视图 / 设备选择器 / 日志
- 配置持久化 (localStorage 或 Tauri store plugin)
- **产物**: 完整可用的 GUI 应用 (macOS)

### Phase 6: 跨平台 + 验收
- `.cargo/config.toml` 交叉编译配置
- `scripts/setup-macos.sh` 一键环境脚本
- 交叉编译 Windows 二进制
- 真机验收测试 (Win↔Mac)
- **产物**: macOS + Windows 可运行应用

---

## 技术风险 & 缓解

| 风险 | 影响 | 缓解方案 |
|------|------|----------|
| cpal/opus 交叉编译 Windows 兼容性 | Windows 二进制编译失败或运行时崩溃 | Phase 5 即尝试交叉编译; 若失败回退到 CI (GitHub Actions Windows runner) |
| Process Taps API 行为不明确 | macOS 系统音频捕获困难 | 参考 `insidegui/AudioCap` BSD-2 实现; Phase 4 独立验证 |
| Tauri v2 在交叉编译下的表现 | 打包/签名问题 | 使用 Tauri v2 stable; 必要时仅交叉编译 core + 轻量 GUI, 完整 Tauri 由 CI 构建 |
| Opus 库在 Windows 上链接问题 | Windows 运行时缺少 libopus.dll | `opus` crate 支持静态链接 (bundled); 确保 `Cargo.toml` 中启用 static feature |
| Mock audio 与真实行为差异 | 集成测试通过但真机有问题 | Phase 4 用真实 cpal 做本地回环, 覆盖真实音频路径 |

---

## 验证方案

### 自动化 (每次提交, macOS)
```bash
cargo test --workspace                    # 所有单元 + 集成测试
cargo clippy --workspace -- -D warnings   # Lint 检查
cargo build --release -p audiobridge-app  # macOS 构建
cargo build --release --target x86_64-pc-windows-gnu -p audiobridge-core  # 交叉编译核心库
```

### 本地回环 (Phase 4 完成后, macOS)
1. 启动 Tauri app, 选择 Server 模式
2. 在同一机器上启动第二个实例, 选择 Client 模式, 连接 localhost
3. 麦克风说话 → 验证能从同机器的播放设备听到 (本地回环)
4. 播放系统音频 → 验证能通过本地回环听到

### 验收 (Phase 6, Win↔Mac 真机)
1. macOS `scripts/setup-macos.sh` → 安装 BlackHole + 创建 Multi-Output
2. Windows 拷贝编译好的 .exe
3. 两端启动 → macOS 选 Server, Windows 输入 macOS IP → Connect
4. Windows 说话 → macOS 录音软件 (QuickTime/Audacity) 选 BlackHole 输入 → 验证能录到
5. macOS 播放音频 → Windows 扬声器验证能听到
6. 两端切换 Tailscale IP → 重新测试
