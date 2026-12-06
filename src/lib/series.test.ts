import { describe, expect, it } from "vitest";

import { appendCapped, toHardwareSeries, toThroughputSeries } from "./series";
import type { HardwareSample, ThroughputSample } from "./types";

function sample(partial: Partial<HardwareSample> = {}): HardwareSample {
  return {
    tsMs: 1_700_000_000_000,
    cpuPercent: 12,
    memUsedBytes: 4 * 1024 ** 3,
    memTotalBytes: 16 * 1024 ** 3,
    gpu: null,
    ...partial,
  };
}

describe("appendCapped", () => {
  it("未达上限时追加到末尾", () => {
    expect(appendCapped([1, 2], 3, 5)).toEqual([1, 2, 3]);
  });

  it("达到上限时丢弃最旧的一项", () => {
    expect(appendCapped([1, 2, 3], 4, 3)).toEqual([2, 3, 4]);
  });

  it("不原地修改入参", () => {
    const source = [1, 2];
    const next = appendCapped(source, 3, 5);
    expect(source).toEqual([1, 2]);
    expect(next).not.toBe(source);
  });

  it("上限为 0 时返回空数组", () => {
    expect(appendCapped([1, 2], 3, 0)).toEqual([]);
  });
});

describe("toHardwareSeries", () => {
  it("x 轴换算成秒", () => {
    const series = toHardwareSeries([sample({ tsMs: 1_700_000_000_000 })]);
    expect(series.ts).toEqual([1_700_000_000]);
  });

  it("内存占用换算成百分比", () => {
    const series = toHardwareSeries([sample()]);
    expect(series.memPercent[0]).toBeCloseTo(25, 5);
  });

  it("无 GPU 时填充 null 让折线断开，而不是掉到 0", () => {
    const series = toHardwareSeries([sample({ gpu: null })]);
    expect(series.hasGpu).toBe(false);
    expect(series.gpu).toEqual([null]);
    expect(series.vramPercent).toEqual([null]);
  });

  it("有 GPU 时输出利用率与显存百分比", () => {
    const series = toHardwareSeries([
      sample({
        gpu: { name: "RTX", utilizationPercent: 64, vramUsedBytes: 8 * 1024 ** 3, vramTotalBytes: 16 * 1024 ** 3 },
      }),
    ]);
    expect(series.hasGpu).toBe(true);
    expect(series.gpu).toEqual([64]);
    expect(series.vramPercent[0]).toBeCloseTo(50, 5);
  });

  it("总量为 0 时不产生 NaN", () => {
    const series = toHardwareSeries([sample({ memTotalBytes: 0 })]);
    expect(series.memPercent).toEqual([0]);
    expect(Number.isNaN(series.memPercent[0])).toBe(false);
  });
});

describe("toThroughputSeries", () => {
  it("保留 null 值以表示该次解析没有命中吞吐", () => {
    const input: ThroughputSample[] = [
      { tsMs: 1000, tokensPerSecond: 42.5, ttftMs: null, source: "a" },
      { tsMs: 2000, tokensPerSecond: null, ttftMs: 90, source: "b" },
    ];
    expect(toThroughputSeries(input)).toEqual({ ts: [1, 2], tps: [42.5, null] });
  });
});
