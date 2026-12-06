import { describe, expect, it } from "vitest";

import { formatEnv, parseEnv } from "./env";

describe("parseEnv", () => {
  it("解析 KEY=VALUE 并忽略空行与注释", () => {
    const env = parseEnv(["# 注释", "", "CUDA_VISIBLE_DEVICES=0", "  OMP_NUM_THREADS=8  "].join("\n"));
    expect(env).toEqual({ CUDA_VISIBLE_DEVICES: "0", OMP_NUM_THREADS: "8" });
  });

  it("值中允许出现等号", () => {
    expect(parseEnv("TOKEN=a=b=c")).toEqual({ TOKEN: "a=b=c" });
  });

  it("缺少等号或键为空的行被跳过", () => {
    expect(parseEnv("BROKEN\n=value\nOK=1")).toEqual({ OK: "1" });
  });

  it("兼容 Windows 换行", () => {
    expect(parseEnv("A=1\r\nB=2")).toEqual({ A: "1", B: "2" });
  });
});

describe("formatEnv", () => {
  it("与 parseEnv 往返一致", () => {
    const env = { A: "1", B: "two words" };
    expect(parseEnv(formatEnv(env))).toEqual(env);
  });
});
