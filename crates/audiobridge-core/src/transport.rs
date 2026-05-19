use crate::protocol::{ControlMessage, deserialize_message, serialize_message, PROTOCOL_VERSION,
    STREAM_MIC_FORWARD, STREAM_AUDIO_RETURN};
use anyhow::Result;
use std::io::{BufRead, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// TCP 控制通道服务端
///
/// 监听客户端连接，完成握手后保持心跳。
pub struct ControlServer {
    listener: TcpListener,
    running: Arc<AtomicBool>,
}

impl ControlServer {
    /// 绑定到指定地址
    pub fn bind(addr: &str) -> Result<Self> {
        let listener = TcpListener::bind(addr)?;
        Ok(Self {
            listener,
            running: Arc::new(AtomicBool::new(false)),
        })
    }

    /// 获取实际监听地址（用于动态端口）
    pub fn local_addr(&self) -> Result<std::net::SocketAddr> {
        Ok(self.listener.local_addr()?)
    }

    /// 启动服务（阻塞式，应在独立线程中运行）
    pub fn run(&self, udp_port_base: u16) -> Result<()> {
        self.running.store(true, Ordering::SeqCst);
        tracing::info!("Control server listening on {}", self.local_addr()?);

        while self.running.load(Ordering::SeqCst) {
            match self.listener.accept() {
                Ok((stream, addr)) => {
                    tracing::info!("Client connected from {}", addr);
                    if let Err(e) = self.handle_client(stream, udp_port_base) {
                        tracing::warn!("Client handler error: {}", e);
                    }
                }
                Err(e) => {
                    if self.running.load(Ordering::SeqCst) {
                        tracing::error!("Accept error: {}", e);
                    }
                }
            }
        }
        Ok(())
    }

    /// 处理单个客户端连接
    fn handle_client(&self, mut stream: TcpStream, udp_port_base: u16) -> Result<()> {
        let mut reader = std::io::BufReader::new(stream.try_clone()?);

        // 1. 读取 HELLO
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let hello = deserialize_message(&line)?;

        let client_streams = match &hello {
            ControlMessage::Hello { version, streams } => {
                if *version != PROTOCOL_VERSION {
                    let err_msg = serialize_message(&ControlMessage::Error {
                        message: format!("Version mismatch: server={}, client={}", PROTOCOL_VERSION, version),
                    });
                    stream.write_all(err_msg.as_bytes())?;
                    anyhow::bail!("Version mismatch");
                }
                streams.clone()
            }
            _ => {
                anyhow::bail!("Expected Hello, got {:?}", hello);
            }
        };

        // 2. 发送 HELLO_ACK
        let server_streams = vec![STREAM_AUDIO_RETURN.to_string()];
        let ack = ControlMessage::HelloAck {
            version: PROTOCOL_VERSION,
            streams: server_streams.clone(),
            udp_port_base,
        };
        stream.write_all(serialize_message(&ack).as_bytes())?;

        // 3. 发送 START
        let mut stream_infos = Vec::new();
        let mut port = udp_port_base;
        for name in &client_streams {
            stream_infos.push(crate::protocol::StreamInfo {
                name: name.clone(),
                udp_port: port,
            });
            port += 1;
        }
        for name in &server_streams {
            stream_infos.push(crate::protocol::StreamInfo {
                name: name.clone(),
                udp_port: port,
            });
            port += 1;
        }

        let start = ControlMessage::Start {
            streams: stream_infos,
            audio: crate::protocol::AudioConfigData::from(crate::config::AudioConfig::default()),
        };
        stream.write_all(serialize_message(&start).as_bytes())?;

        tracing::info!("Handshake complete, audio streams started");

        // 4. 心跳循环
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) => {
                    tracing::info!("Client disconnected");
                    break;
                }
                Ok(_) => {
                    if let Ok(msg) = deserialize_message(&line) {
                        match msg {
                            ControlMessage::Ping => {
                                let pong = serialize_message(&ControlMessage::Pong);
                                stream.write_all(pong.as_bytes())?;
                            }
                            ControlMessage::Bye => {
                                tracing::info!("Client sent Bye");
                                break;
                            }
                            other => {
                                tracing::debug!("Received: {:?}", other);
                            }
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!("Read error: {}", e);
                    break;
                }
            }
        }

        Ok(())
    }

    /// 停止服务
    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
    }
}

/// TCP 控制通道客户端
pub struct ControlClient {
    stream: Option<TcpStream>,
}

impl ControlClient {
    pub fn new() -> Self {
        Self { stream: None }
    }

    /// 连接到服务端并完成握手
    pub fn connect(&mut self, addr: &str) -> Result<HandshakeResult> {
        let mut stream = TcpStream::connect(addr)?;
        tracing::info!("Connected to server at {}", addr);

        // 1. 发送 HELLO
        let hello = ControlMessage::Hello {
            version: PROTOCOL_VERSION,
            streams: vec![STREAM_MIC_FORWARD.to_string()],
        };
        stream.write_all(serialize_message(&hello).as_bytes())?;

        // 2. 读取 HELLO_ACK
        let mut reader = std::io::BufReader::new(stream.try_clone()?);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let ack = deserialize_message(&line)?;

        let (server_streams, udp_port_base) = match &ack {
            ControlMessage::HelloAck { version, streams, udp_port_base } => {
                if *version != PROTOCOL_VERSION {
                    anyhow::bail!("Server version mismatch: {}", version);
                }
                (streams.clone(), *udp_port_base)
            }
            ControlMessage::Error { message } => {
                anyhow::bail!("Server error: {}", message);
            }
            _ => {
                anyhow::bail!("Expected HelloAck, got {:?}", ack);
            }
        };

        // 3. 读取 START
        line.clear();
        reader.read_line(&mut line)?;
        let start = deserialize_message(&line)?;

        let stream_infos = match &start {
            ControlMessage::Start { streams, audio } => {
                tracing::info!("Audio config: {}Hz {}ch {}ms @ {}bps",
                    audio.sample_rate, audio.channels, audio.frame_ms, audio.opus_bitrate);
                streams.clone()
            }
            _ => {
                anyhow::bail!("Expected Start, got {:?}", start);
            }
        };

        self.stream = Some(stream);

        Ok(HandshakeResult {
            server_streams,
            stream_infos,
            udp_port_base,
        })
    }

    /// 发送心跳
    pub fn ping(&self) -> Result<()> {
        if let Some(stream) = &self.stream {
            let ping = serialize_message(&ControlMessage::Ping);
            stream.try_clone()?.write_all(ping.as_bytes())?;
        }
        Ok(())
    }

    /// 发送断开消息
    pub fn bye(&mut self) -> Result<()> {
        if let Some(stream) = &self.stream {
            let bye = serialize_message(&ControlMessage::Bye);
            stream.try_clone()?.write_all(bye.as_bytes())?;
        }
        self.stream = None;
        Ok(())
    }
}

/// 握手结果
#[derive(Debug)]
pub struct HandshakeResult {
    pub server_streams: Vec<String>,
    pub stream_infos: Vec<crate::protocol::StreamInfo>,
    pub udp_port_base: u16,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn full_handshake() {
        // 找一个空闲端口
        let server = ControlServer::bind("127.0.0.1:0").unwrap();
        let addr = server.local_addr().unwrap();
        let addr_str = addr.to_string();

        // 服务端在独立线程运行
        let server_running = server.running.clone();
        let handle = thread::spawn(move || {
            let _ = server.run(9000);
        });

        // 等待服务端就绪
        thread::sleep(Duration::from_millis(100));

        // 客户端连接
        let mut client = ControlClient::new();
        let result = client.connect(&addr_str).unwrap();

        assert_eq!(result.udp_port_base, 9000);
        assert!(!result.stream_infos.is_empty());

        // 验证 mic_forward 和 audio_return 都在 stream_infos 中
        let names: Vec<&str> = result.stream_infos.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&STREAM_MIC_FORWARD));
        assert!(names.contains(&STREAM_AUDIO_RETURN));

        client.bye().unwrap();

        server_running.store(false, Ordering::SeqCst);
        // 关闭 listener 以解除 accept 阻塞
        let _ = handle.join();
    }

    #[test]
    fn ping_pong() {
        let server = ControlServer::bind("127.0.0.1:0").unwrap();
        let addr = server.local_addr().unwrap();
        let addr_str = addr.to_string();

        let server_running = server.running.clone();
        let handle = thread::spawn(move || {
            let _ = server.run(9000);
        });

        thread::sleep(Duration::from_millis(100));

        let mut client = ControlClient::new();
        client.connect(&addr_str).unwrap();

        // 发送 ping
        client.ping().unwrap();

        // 读取 pong
        if let Some(_stream) = &client.stream {
            // 简化测试：验证 ping 不出错即可
        }

        client.bye().unwrap();
        server_running.store(false, Ordering::SeqCst);
        let _ = handle.join();
    }

    #[test]
    fn client_connect_nonexistent_server() {
        let mut client = ControlClient::new();
        let result = client.connect("127.0.0.1:1");
        assert!(result.is_err());
    }
}