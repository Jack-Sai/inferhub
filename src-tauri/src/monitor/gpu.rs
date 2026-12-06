//! GPU 采集：优先走 NVML，驱动或显卡缺失时静默降级为"无 GPU 数据"。
//!
//! 降级是 PRD 的硬要求：没有独显的机器也必须能正常使用资源管理与启动功能，
//! 相关图表自动隐藏，而不是报错。

use nvml_wrapper::Nvml;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuSample {
    pub name: String,
    pub utilization_percent: f32,
    pub vram_used_bytes: u64,
    pub vram_total_bytes: u64,
}

pub struct GpuProbe {
    nvml: Option<Nvml>,
}

impl GpuProbe {
    pub fn new() -> Self {
        // 无 NVIDIA 驱动 / 非 Windows 环境时这里会失败，属于预期路径
        Self { nvml: Nvml::init().ok() }
    }

    pub fn available(&self) -> bool {
        self.nvml.is_some()
    }

    /// 读取 0 号卡。任何一步失败都返回 None，不让监控循环中断。
    pub fn sample(&self) -> Option<GpuSample> {
        let nvml = self.nvml.as_ref()?;
        let device = nvml.device_by_index(0).ok()?;
        let memory = device.memory_info().ok()?;
        let utilization = device.utilization_rates().ok()?;
        let name = device.name().unwrap_or_else(|_| "GPU 0".to_string());

        Some(GpuSample {
            name,
            utilization_percent: utilization.gpu as f32,
            vram_used_bytes: memory.used,
            vram_total_bytes: memory.total,
        })
    }
}

impl Default for GpuProbe {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 无显卡环境下构造与采样都不应恐慌() {
        // CI 与开发机可能没有 NVIDIA 卡，这里只验证降级路径安全
        let probe = GpuProbe::new();
        let sample = probe.sample();
        if !probe.available() {
            assert!(sample.is_none(), "NVML 不可用时必须返回 None 而不是假数据");
        }
    }
}
