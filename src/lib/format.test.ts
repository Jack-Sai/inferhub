import { describe, expect, it } from "vitest";

import { formatBytes, formatClock, formatDuration, formatPercent, formatThroughput } from "./format";

describe("formatBytes", () => {
  it("按 1024 进制换算并保留一位小数", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(1023)).toBe("1023 B");
    expect(formatBytes(1024)).toBe("1.0 KiB");
    expect(formatBytes(1536)).toBe("1.5 KiB");
    expect(formatBytes(6 * 1024 ** 3)).toBe("6.0 GiB");
  });

  it("数值超过 100 时不再显示小数", () => {
    expect(formatBytes(150 * 1024)).toBe("150 KiB");
  });

  it("非法输入显示占位符而不是 NaN", () => {
    expect(formatBytes(-1)).toBe("—");
    expect(formatBytes(Number.NaN)).toBe("—");
  });
});

describe("formatDuration", () => {
  it("秒级不带补零", () => {
    expect(formatDuration(12_000)).toBe("12s");
  });

  it("分钟级补零到秒", () => {
    expect(formatDuration(65_000)).toBe("1m 05s");
  });

  it("小时级切换单位", () => {
    expect(formatDuration(3_720_000)).toBe("1h 02m");
  });
});

describe("formatPercent / formatThroughput", () => {
  it("百分比默认取整，可指定小数位", () => {
    expect(formatPercent(37.62)).toBe("38%");
    expect(formatPercent(37.62, 1)).toBe("37.6%");
  });

  it("吞吐缺失时显示占位符，大于 100 取整", () => {
    expect(formatThroughput(null)).toBe("—");
    expect(formatThroughput(12.345)).toBe("12.3");
    expect(formatThroughput(123.4)).toBe("123");
  });
});

describe("formatClock", () => {
  it("输出 HH:MM:SS 且补零", () => {
    const ts = new Date(2026, 0, 2, 3, 4, 5).getTime();
    expect(formatClock(ts)).toBe("03:04:05");
  });
});
