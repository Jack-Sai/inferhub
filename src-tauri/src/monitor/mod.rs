//! 硬件监控服务。
//!
//! 采样按需启停：只有监控页面订阅时才跑采集循环，避免后台常驻占用 CPU
//! （PRD 要求空闲 CPU < 1%）。默认 1Hz，落在 1-2Hz 区间内。

pub mod gpu;
pub mod sys;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use serde::Serialize;
use tokio::task::JoinHandle;
use tokio::time::MissedTickBehavior;

use gpu::GpuSample;

/// 一次硬件快照。`gpu` 为 None 表示当前设备没有可用 GPU 数据，前端隐藏相关图表。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareSample {
    pub ts_ms: i64,
    pub cpu_percent: f32,
    pub mem_used_bytes: u64,
    pub mem_total_bytes: u64,
    pub gpu: Option<GpuSample>,
}

pub type OnSample = Arc<dyn Fn(HardwareSample) + Send + Sync>;

pub struct MonitorService {
    running: Arc<AtomicBool>,
    handle: Mutex<Option<JoinHandle<()>>>,
    on_sample: OnSample,
}

impl MonitorService {
    pub fn new(on_sample: OnSample) -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            handle: Mutex::new(None),
            on_sample,
        }
    }

    /// 幂等启动：重复调用不会产生第二个采集循环。
    pub fn start(&self, interval: Duration) {
        if self.running.swap(true, Ordering::SeqCst) {
            return;
        }
        let on_sample = self.on_sample.clone();
        let running = self.running.clone();
        let handle = tokio::spawn(async move {
            let mut probe = sys::SystemProbe::new();
            let mut ticker = tokio::time::interval(interval);
            // 采集慢于间隔时不要补跑积压的 tick，避免堆积
            ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);

            // 首个采样只带 CPU/内存：GPU 探测（加载 NVML）在无驱动的机器上可能耗时较久，
            // 放到首帧之后做，避免监控页刚打开时一片空白。
            ticker.tick().await;
            let cm = probe.sample();
            on_sample(HardwareSample {
                ts_ms: chrono::Utc::now().timestamp_millis(),
                cpu_percent: cm.cpu_percent,
                mem_used_bytes: cm.mem_used_bytes,
                mem_total_bytes: cm.mem_total_bytes,
                gpu: None,
            });

            let gpu = gpu::GpuProbe::new();

            while running.load(Ordering::SeqCst) {
                ticker.tick().await;
                let cm = probe.sample();
                let sample = HardwareSample {
                    ts_ms: chrono::Utc::now().timestamp_millis(),
                    cpu_percent: cm.cpu_percent,
                    mem_used_bytes: cm.mem_used_bytes,
                    mem_total_bytes: cm.mem_total_bytes,
                    gpu: gpu.sample(),
                };
                on_sample(sample);
            }
        });
        *self.handle.lock() = Some(handle);
    }

    pub fn stop(&self) {
        if !self.running.swap(false, Ordering::SeqCst) {
            return;
        }
        if let Some(handle) = self.handle.lock().take() {
            handle.abort();
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    /// 同步采样一次，供启动预检评估资源余量。
    pub fn sample_once(&self) -> HardwareSample {
        let mut probe = sys::SystemProbe::new();
        let cm = probe.sample();
        HardwareSample {
            ts_ms: chrono::Utc::now().timestamp_millis(),
            cpu_percent: cm.cpu_percent,
            mem_used_bytes: cm.mem_used_bytes,
            mem_total_bytes: cm.mem_total_bytes,
            gpu: gpu::GpuProbe::new().sample(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn 启动后能收到采样且重复启动不会开启第二个循环() {
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        let service = MonitorService::new(Arc::new(move |_sample| {
            c.fetch_add(1, Ordering::SeqCst);
        }));

        service.start(Duration::from_millis(60));
        service.start(Duration::from_millis(60));
        assert!(service.is_running());

        tokio::time::sleep(Duration::from_millis(1200)).await;
        service.stop();

        let samples = count.load(Ordering::SeqCst);
        // 单循环 1200ms/60ms ≈ 20 次；若启了两个循环会接近翻倍
        assert!(samples >= 2, "至少应有两次采样，实际 {samples}");
        assert!(samples <= 30, "采样次数异常偏高，可能启动了多个循环：{samples}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn 停止后不再产生采样() {
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        let service = MonitorService::new(Arc::new(move |_| {
            c.fetch_add(1, Ordering::SeqCst);
        }));
        service.start(Duration::from_millis(50));
        tokio::time::sleep(Duration::from_millis(200)).await;
        service.stop();
        let after_stop = count.load(Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(count.load(Ordering::SeqCst), after_stop, "停止后不应再有采样");
        assert!(!service.is_running());
    }

    #[test]
    fn 同步采样给出合理的内存数值() {
        let service = MonitorService::new(Arc::new(|_| {}));
        let sample = service.sample_once();
        assert!(sample.mem_total_bytes > 0);
        assert!(sample.mem_used_bytes <= sample.mem_total_bytes);
    }
}
