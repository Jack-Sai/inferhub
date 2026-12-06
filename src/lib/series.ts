/**
 * 监控序列的容量控制与图表数据整形。
 */

import type { HardwareSample, ThroughputSample } from "./types";

/** 1Hz 采样下约保留两分钟窗口，足够看出趋势又不撑爆内存。 */
export const SAMPLE_WINDOW = 120;

/** 追加元素并保持窗口上限，返回新数组（不原地修改，避免引用被外部共享）。 */
export function appendCapped<T>(list: readonly T[], item: T, limit: number): T[] {
  if (limit <= 0) return [];
  if (list.length < limit) return [...list, item];
  return [...list.slice(list.length - limit + 1), item];
}

function ratioPercent(used: number, total: number): number {
  if (!Number.isFinite(total) || total <= 0) return 0;
  const ratio = (used / total) * 100;
  return Math.min(100, Math.max(0, ratio));
}

export interface HardwareSeries {
  /** uPlot 的 x 轴统一用秒 */
  ts: number[];
  cpu: number[];
  memPercent: number[];
  gpu: Array<number | null>;
  vramPercent: Array<number | null>;
  /** 是否存在任何 GPU 数据，用于决定是否渲染 GPU 图表 */
  hasGpu: boolean;
}

export function toHardwareSeries(samples: readonly HardwareSample[]): HardwareSeries {
  const series: HardwareSeries = {
    ts: [],
    cpu: [],
    memPercent: [],
    gpu: [],
    vramPercent: [],
    hasGpu: false,
  };
  for (const sample of samples) {
    series.ts.push(sample.tsMs / 1000);
    series.cpu.push(Number.isFinite(sample.cpuPercent) ? sample.cpuPercent : 0);
    series.memPercent.push(ratioPercent(sample.memUsedBytes, sample.memTotalBytes));
    if (sample.gpu) {
      series.hasGpu = true;
      series.gpu.push(sample.gpu.utilizationPercent);
      series.vramPercent.push(ratioPercent(sample.gpu.vramUsedBytes, sample.gpu.vramTotalBytes));
    } else {
      // null 让折线断开，而不是掉到 0 造成假的"显卡空闲"
      series.gpu.push(null);
      series.vramPercent.push(null);
    }
  }
  return series;
}

export interface ThroughputSeries {
  ts: number[];
  tps: Array<number | null>;
}

export function toThroughputSeries(samples: readonly ThroughputSample[]): ThroughputSeries {
  return {
    ts: samples.map((s) => s.tsMs / 1000),
    tps: samples.map((s) => s.tokensPerSecond),
  };
}
