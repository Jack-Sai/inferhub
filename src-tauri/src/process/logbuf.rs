//! 日志环形缓冲。
//!
//! 前端切页回来需要回填历史，所以日志不能只靠事件推送。缓冲区有上限，
//! 防止长时间运行把内存吃穿（PRD 要求空闲内存 < 200MB）。

use std::collections::VecDeque;

use parking_lot::Mutex;
use serde::Serialize;

pub const DEFAULT_CAPACITY: usize = 5000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StreamKind {
    Stdout,
    Stderr,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    pub ts_ms: i64,
    pub stream: StreamKind,
    pub text: String,
}

#[derive(Debug, Default)]
struct Ring {
    lines: VecDeque<LogLine>,
    capacity: usize,
    dropped: u64,
}

pub struct LogBuffer {
    ring: Mutex<Ring>,
}

impl LogBuffer {
    pub fn new(capacity: usize) -> Self {
        Self {
            ring: Mutex::new(Ring {
                lines: VecDeque::with_capacity(capacity.min(1024)),
                capacity: capacity.max(1),
                dropped: 0,
            }),
        }
    }

    pub fn push(&self, line: LogLine) {
        let mut ring = self.ring.lock();
        while ring.lines.len() >= ring.capacity {
            ring.lines.pop_front();
            ring.dropped += 1;
        }
        ring.lines.push_back(line);
    }

    pub fn snapshot(&self) -> Vec<LogLine> {
        self.ring.lock().lines.iter().cloned().collect()
    }

    pub fn clear(&self) {
        let mut ring = self.ring.lock();
        ring.lines.clear();
        ring.dropped = 0;
    }

    /// 因容量上限被丢弃的行数，UI 可据此提示"已省略 N 行"。
    pub fn dropped(&self) -> u64 {
        self.ring.lock().dropped
    }

    pub fn len(&self) -> usize {
        self.ring.lock().lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Default for LogBuffer {
    fn default() -> Self {
        Self::new(DEFAULT_CAPACITY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(i: usize) -> LogLine {
        LogLine {
            ts_ms: i as i64,
            stream: StreamKind::Stdout,
            text: format!("line {i}"),
        }
    }

    #[test]
    fn 超出容量时丢弃最旧的行并计数() {
        let buf = LogBuffer::new(3);
        for i in 0..5 {
            buf.push(line(i));
        }
        let snap = buf.snapshot();
        assert_eq!(snap.len(), 3);
        assert_eq!(snap[0].text, "line 2", "应保留最新的三行");
        assert_eq!(buf.dropped(), 2);
    }

    #[test]
    fn 清空后计数一并归零() {
        let buf = LogBuffer::new(2);
        for i in 0..4 {
            buf.push(line(i));
        }
        buf.clear();
        assert!(buf.is_empty());
        assert_eq!(buf.dropped(), 0);
    }
}
