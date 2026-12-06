//! 硬件监控服务。
//!
//! 采样按需启停：只有监控页面订阅时才跑采集循环，避免后台常驻占用 CPU
//! （PRD 要求空闲 CPU < 1%）。默认 1Hz，落在 1-2Hz 区间内。

pub mod gpu;
pub mod sys;

use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use serde::Serialize;
use tokio::runtime::Handle;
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

/// 同步预检复用的探针。
///
/// 预检命令是同步的，跑在主线程上；每次都新建探针会重新初始化 NVML，
/// 在无驱动的机器上要几百毫秒，直接表现为界面卡顿。这里只初始化一次。
static PREFLIGHT_PROBE: LazyLock<Mutex<(sys::SystemProbe, gpu::GpuProbe)>> =
    LazyLock::new(|| Mutex::new((sys::SystemProbe::new(), gpu::GpuProbe::new())));

impl MonitorService {
    pub fn new(on_sample: OnSample) -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            handle: Mutex::new(None),
            on_sample,
        }
    }

    /// 幂等启动：重复调用不会产生第二个采集循环。
    ///
    /// 必须显式取运行时句柄再 spawn：Tauri 的同步命令跑在主线程（WebView2 的
    /// IPC 回调线程），那里没有 reactor，直接 `tokio::spawn` 会 panic；而该 panic
    /// 跨越 `extern "system"` 边界无法 unwind，进程会以 0xc0000409 直接中止。
    /// 因此这里返回错误而不是 panic，由命令层决定怎么提示用户。
    pub fn start(&self, interval: Duration) -> Result<(), String> {
        if self.running.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let runtime = match Handle::try_current() {
            Ok(handle) => handle,
            Err(_) => {
                // 回滚状态，否则下次调用会误认为已在运行
                self.running.store(false, Ordering::SeqCst);
                return Err("启动监控失败：当前线程没有 Tokio 运行时上下文".to_string());
            }
        };
        let on_sample = self.on_sample.clone();
        let running = self.running.clone();
        let handle = runtime.spawn(async move {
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
        Ok(())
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
        let mut probe = PREFLIGHT_PROBE.lock();
        let (system, gpu) = &mut *probe;
        let cm = system.sample();
        HardwareSample {
            ts_ms: chrono::Utc::now().timestamp_millis(),
            cpu_percent: cm.cpu_percent,
            mem_used_bytes: cm.mem_used_bytes,
            mem_total_bytes: cm.mem_total_bytes,
            gpu: gpu.sample(),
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

        service.start(Duration::from_millis(60)).unwrap();
        service.start(Duration::from_millis(60)).unwrap();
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
        service.start(Duration::from_millis(50)).unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        service.stop();
        let after_stop = count.load(Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(count.load(Ordering::SeqCst), after_stop, "停止后不应再有采样");
        assert!(!service.is_running());
    }

    #[test]
    fn 无运行时上下文调用启动应返回错误而不是崩溃() {
        // 复现 Tauri 同步命令的处境：普通线程没有 reactor。
        // 修复前这里会 panic，且 panic 跨 FFI 边界会直接把进程 abort 掉。
        let service = MonitorService::new(Arc::new(|_| {}));
        let err = service.start(Duration::from_millis(50)).unwrap_err();
        assert!(err.contains("运行时"), "错误信息应说明缺少运行时上下文，实际：{err}");
        assert!(!service.is_running(), "失败后不能停留在运行态，否则下次调用会被误判为已启动");
    }

    #[test]
    fn 在_tauri_运行时内启动监控应成功() {
        // 与上一用例互补：Tauri 的 async 命令跑在它自己的 runtime 上，
        // 这里用同一个 runtime 验证 start 能正常拿到句柄并 spawn。
        let service = MonitorService::new(Arc::new(|_| {}));
        tauri::async_runtime::block_on(async { service.start(Duration::from_millis(50)) }).unwrap();
        assert!(service.is_running());
        service.stop();
    }

    #[test]
    fn 同步采样给出合理的内存数值() {
        let service = MonitorService::new(Arc::new(|_| {}));
        let sample = service.sample_once();
        assert!(sample.mem_total_bytes > 0);
        assert!(sample.mem_used_bytes <= sample.mem_total_bytes);
    }
}
