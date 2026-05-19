use anyhow::Result;

/// UDP 音频数据包
///
/// 格式:
///   [0..2)   u16 BE   sequence_number
///   [2..N)   [u8]     opus_frame
#[derive(Debug, Clone, PartialEq)]
pub struct AudioPacket {
    pub sequence: u16,
    pub payload: Vec<u8>,
}

impl AudioPacket {
    /// 编码为字节流
    pub fn encode(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(2 + self.payload.len());
        buf.extend_from_slice(&self.sequence.to_be_bytes());
        buf.extend_from_slice(&self.payload);
        buf
    }

    /// 从字节流解码
    pub fn decode(data: &[u8]) -> Result<Self> {
        if data.len() < 2 {
            anyhow::bail!("Packet too short: {} bytes, need at least 2", data.len());
        }
        let sequence = u16::from_be_bytes([data[0], data[1]]);
        let payload = data[2..].to_vec();
        Ok(Self { sequence, payload })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_decode_roundtrip() {
        let packet = AudioPacket {
            sequence: 42,
            payload: vec![0xDE, 0xAD, 0xBE, 0xEF],
        };
        let encoded = packet.encode();
        let decoded = AudioPacket::decode(&encoded).unwrap();
        assert_eq!(packet, decoded);
    }

    #[test]
    fn sequence_number_zero() {
        let packet = AudioPacket {
            sequence: 0,
            payload: vec![1, 2, 3],
        };
        let encoded = packet.encode();
        let decoded = AudioPacket::decode(&encoded).unwrap();
        assert_eq!(decoded.sequence, 0);
    }

    #[test]
    fn sequence_number_max() {
        let packet = AudioPacket {
            sequence: 65535,
            payload: vec![1, 2, 3],
        };
        let encoded = packet.encode();
        let decoded = AudioPacket::decode(&encoded).unwrap();
        assert_eq!(decoded.sequence, 65535);
    }

    #[test]
    fn sequence_number_wraparound() {
        // 测试 65535 → 0 的环绕
        let p1 = AudioPacket {
            sequence: 65535,
            payload: vec![1],
        };
        let p2 = AudioPacket {
            sequence: 0,
            payload: vec![2],
        };
        assert_eq!(p1.sequence.wrapping_add(1), p2.sequence);
    }

    #[test]
    fn empty_payload() {
        let packet = AudioPacket {
            sequence: 100,
            payload: vec![],
        };
        let encoded = packet.encode();
        let decoded = AudioPacket::decode(&encoded).unwrap();
        assert_eq!(packet, decoded);
        assert_eq!(encoded.len(), 2); // 仅 sequence header
    }

    #[test]
    fn decode_too_short() {
        let result = AudioPacket::decode(&[0x00]);
        assert!(result.is_err());
    }

    #[test]
    fn decode_empty() {
        let result = AudioPacket::decode(&[]);
        assert!(result.is_err());
    }

    #[test]
    fn encode_byte_layout() {
        let packet = AudioPacket {
            sequence: 0x1234,
            payload: vec![0xAB],
        };
        let encoded = packet.encode();
        // BE: 0x12, 0x34, 0xAB
        assert_eq!(encoded, vec![0x12, 0x34, 0xAB]);
    }
}