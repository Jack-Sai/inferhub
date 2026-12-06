//! 系统级采集：CPU 使用率与物理内存。

use sysinfo::System;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CpuMemSample {
    pub cpu_percent: f32,
    pub mem_used_bytes: u64,
    pub mem_total_bytes: u64,
}

pub struct SystemProbe {
    /// 初始化失败时为 None：监控能力降级，但主功能不受影响。
    sys: Option<System>,
}

impl SystemProbe {
    pub fn new() -> Self {
        let mut sys = System::new().ok();
        if let Some(sys) = sys.as_mut() {
            // CPU 使用率是区间差值：先刷一次建立基线，否则首次读数恒为 0
            sys.refresh_cpu_usage();
            sys.refresh_memory();
        }
        Self { sys }
    }

    /// 采样一次。调用间隔应不小于 200ms（sysinfo 的最小更新间隔）。
    pub fn sample(&mut self) -> CpuMemSample {
        let Some(sys) = self.sys.as_mut() else {
            return CpuMemSample {
                cpu_percent: 0.0,
                mem_used_bytes: 0,
                mem_total_bytes: 0,
            };
        };
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        CpuMemSample {
            cpu_percent: sys.global_cpu_usage(),
            mem_used_bytes: sys.used_memory(),
            mem_total_bytes: sys.total_memory(),
        }
    }

    /// 可用内存，供启动预检判断余量。
    pub fn available_memory_bytes(&mut self) -> u64 {
        match self.sys.as_mut() {
            Some(sys) => {
                sys.refresh_memory();
                sys.available_memory()
            }
            None => 0,
        }
    }
}

impl Default for SystemProbe {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn 采样出的内存总量应为正数且在合理范围() {
        let mut probe = SystemProbe::new();
        std::thread::sleep(Duration::from_millis(220));
        let sample = probe.sample();
        assert!(sample.mem_total_bytes > 0, "内存总量必须大于 0");
        assert!(
            sample.mem_used_bytes <= sample.mem_total_bytes,
            "已用内存不应超过总量：{} > {}",
            sample.mem_used_bytes,
            sample.mem_total_bytes
        );
        assert!((0.0..=100.0).contains(&sample.cpu_percent), "CPU 百分比应在 0-100：{}", sample.cpu_percent);
    }

    #[test]
    fn 可用内存不超过总量() {
        let mut probe = SystemProbe::new();
        let available = probe.available_memory_bytes();
        let sample = probe.sample();
        assert!(available <= sample.mem_total_bytes);
    }
}
