use std::collections::VecDeque;

/// 固定大小 Jitter Buffer
///
/// 用于对接收到的音频包重排序和丢包处理。
/// 适合局域网环境（jitter 极小），后续可扩展为自适应版本。
pub struct JitterBuffer {
    /// 缓冲槽位，每个槽位可能为空（丢包）或有数据
    buffer: VecDeque<Option<(u16, Vec<u8>)>>,
    /// 缓冲容量（帧数）
    capacity: usize,
    /// 期望的下一个 sequence number
    next_seq: u16,
    /// 是否已同步（收到第一个包后开始）
    synced: bool,
}

impl JitterBuffer {
    /// 创建指定容量的 jitter buffer
    ///
    /// `frame_count`: 缓冲帧数，建议 3（= 60ms @ 20ms/帧）
    pub fn new(frame_count: usize) -> Self {
        Self {
            buffer: VecDeque::with_capacity(frame_count),
            capacity: frame_count,
            next_seq: 0,
            synced: false,
        }
    }

    /// 将接收到的包插入缓冲
    ///
    /// 如果是第一个包，以此包的 sequence number 同步。
    /// 后续包按 sequence number 插入正确位置。
    pub fn push(&mut self, seq: u16, data: Vec<u8>) {
        if !self.synced {
            // 首包同步
            self.next_seq = seq;
            self.synced = true;
            self.buffer.push_back(Some((seq, data)));
            return;
        }

        // 计算与期望序列的偏移
        let offset = seq.wrapping_sub(self.next_seq) as i32;

        if offset < 0 {
            // 旧包（迟到），丢弃
            tracing::debug!("Discarding late packet seq={}", seq);
            return;
        }

        if offset == 0 {
            // 正好是期望的包
            self.buffer.push_back(Some((seq, data)));
        } else if (offset as usize) < self.capacity {
            // 未来的包，在中间插入空位
            while self.buffer.len() < offset as usize {
                self.buffer.push_back(None);
            }
            // 如果该位置已有数据，替换
            if self.buffer.len() == offset as usize {
                self.buffer.push_back(Some((seq, data)));
            } else if let Some(slot) = self.buffer.get_mut(offset as usize) {
                *slot = Some((seq, data));
            }
        } else {
            // 偏移太大（超出缓冲容量），重置同步
            tracing::warn!("Large sequence gap detected (offset={}), resyncing", offset);
            self.buffer.clear();
            self.next_seq = seq;
            self.buffer.push_back(Some((seq, data)));
        }

        // 限制缓冲大小
        while self.buffer.len() > self.capacity {
            self.buffer.pop_front();
        }
    }

    /// 取出下一个期望的帧
    ///
    /// 返回 `Some(data)` 表示有数据，`None` 表示丢包（调用方应做 PLC），
    /// 返回 `Err` 表示缓冲区空且未同步。
    pub fn pop(&mut self) -> JitterBufferResult {
        if !self.synced {
            return JitterBufferResult::NotSynced;
        }

        if self.buffer.is_empty() {
            return JitterBufferResult::NotSynced;
        }

        let slot = self.buffer.pop_front();

        match slot {
            Some(Some((seq, data))) => {
                // 如果是期望的序列号，更新 next_seq
                if seq == self.next_seq {
                    self.next_seq = self.next_seq.wrapping_add(1);
                } else if seq.wrapping_sub(self.next_seq) < self.capacity as u16 {
                    // 序列号在合理范围内，更新 next_seq
                    self.next_seq = seq.wrapping_add(1);
                }
                JitterBufferResult::Data(data)
            }
            Some(None) => {
                // 空槽位 = 丢包
                self.next_seq = self.next_seq.wrapping_add(1);
                JitterBufferResult::Lost
            }
            None => JitterBufferResult::NotSynced,
        }
    }

    /// 当前缓冲区中的帧数
    pub fn len(&self) -> usize {
        self.buffer.len()
    }

    /// 缓冲区是否为空
    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    /// 是否已同步
    pub fn is_synced(&self) -> bool {
        self.synced
    }
}

/// Jitter buffer pop 结果
#[derive(Debug, PartialEq)]
pub enum JitterBufferResult {
    /// 有数据
    Data(Vec<u8>),
    /// 丢包（调用方应做 PLC）
    Lost,
    /// 未同步或缓冲区空
    NotSynced,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_order_delivery() {
        let mut jb = JitterBuffer::new(3);
        jb.push(0, vec![1]);
        jb.push(1, vec![2]);
        jb.push(2, vec![3]);

        assert_eq!(jb.pop(), JitterBufferResult::Data(vec![1]));
        assert_eq!(jb.pop(), JitterBufferResult::Data(vec![2]));
        assert_eq!(jb.pop(), JitterBufferResult::Data(vec![3]));
    }

    #[test]
    fn out_of_order_reorder() {
        let mut jb = JitterBuffer::new(5);
        // 现实场景：seq 0 先到，seq 2 在 seq 1 之前到达（轻微乱序）
        jb.push(0, vec![1]);
        jb.push(2, vec![3]);
        jb.push(1, vec![2]);

        assert_eq!(jb.pop(), JitterBufferResult::Data(vec![1]));
        assert_eq!(jb.pop(), JitterBufferResult::Data(vec![2]));
        assert_eq!(jb.pop(), JitterBufferResult::Data(vec![3]));
    }

    #[test]
    fn lost_packet_detected() {
        let mut jb = JitterBuffer::new(3);
        jb.push(0, vec![1]);
        // seq 1 丢失
        jb.push(2, vec![3]);

        assert_eq!(jb.pop(), JitterBufferResult::Data(vec![1]));
        assert_eq!(jb.pop(), JitterBufferResult::Lost); // seq 1 缺失
        assert_eq!(jb.pop(), JitterBufferResult::Data(vec![3]));
    }

    #[test]
    fn not_synced_before_first_packet() {
        let mut jb = JitterBuffer::new(3);
        assert_eq!(jb.pop(), JitterBufferResult::NotSynced);
    }

    #[test]
    fn syncs_on_first_packet() {
        let mut jb = JitterBuffer::new(3);
        jb.push(42, vec![1]); // 从 seq 42 开始
        let result = jb.pop();
        assert_eq!(result, JitterBufferResult::Data(vec![1]));
    }

    #[test]
    fn late_packet_discarded() {
        let mut jb = JitterBuffer::new(3);
        jb.push(5, vec![1]); // 同步到 seq 5
        jb.pop(); // 消费 seq 5, next_seq = 6
        jb.push(4, vec![2]); // 旧包, 应丢弃
        // 不应该有 seq 4 的数据
    }

    #[test]
    fn sequence_wraparound() {
        let mut jb = JitterBuffer::new(5);
        // 从 65534 开始
        jb.push(65534, vec![1]);
        jb.push(65535, vec![2]);
        jb.push(0, vec![3]); // 环绕

        assert_eq!(jb.pop(), JitterBufferResult::Data(vec![1]));
        assert_eq!(jb.pop(), JitterBufferResult::Data(vec![2]));
        assert_eq!(jb.pop(), JitterBufferResult::Data(vec![3]));
    }

    #[test]
    fn buffer_capacity_limit() {
        let mut jb = JitterBuffer::new(3);
        jb.push(0, vec![1]);
        jb.push(1, vec![2]);
        jb.push(2, vec![3]);
        jb.push(3, vec![4]); // 应该挤掉旧的

        // 缓冲不应超过 capacity
        assert!(jb.len() <= 3);
    }

    #[test]
    fn large_gap_resyncs() {
        let mut jb = JitterBuffer::new(3);
        jb.push(0, vec![1]);
        jb.push(100, vec![2]); // 偏移 100, 远超 capacity

        // 应该重新同步到 seq 100
        let result = jb.pop();
        // 重新同步后，seq 100 应该是第一个输出
        match result {
            JitterBufferResult::Data(data) => assert_eq!(data, vec![2]),
            _ => panic!("Expected data after resync"),
        }
    }

    #[test]
    fn empty_buffer_after_drain() {
        let mut jb = JitterBuffer::new(3);
        jb.push(0, vec![1]);
        jb.pop();
        // 缓冲耗尽后应返回 NotSynced（无更多数据可取）
        assert_eq!(jb.pop(), JitterBufferResult::NotSynced);
    }
}