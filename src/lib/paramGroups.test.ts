import { describe, expect, it } from "vitest";

import { defaultValues, effectiveValue, groupParams, isBasaltSchema, modelParamKeys } from "./paramGroups";
import type { ParamDef } from "./types";

function def(partial: Partial<ParamDef> & { key: string }): ParamDef {
  return {
    label: partial.key,
    kind: "string",
    default: null,
    group: "基础设置",
    description: null,
    options: [],
    min: null,
    max: null,
    step: null,
    pathKind: null,
    source: "cli",
    ...partial,
  };
}

describe("groupParams", () => {
  it("按首次出现顺序分组，不重排声明顺序", () => {
    const groups = groupParams([
      def({ key: "--a", group: "基础设置" }),
      def({ key: "--b", group: "KV 缓存" }),
      def({ key: "--c", group: "基础设置" }),
    ]);
    expect(groups.map((g) => g.name)).toEqual(["基础设置", "KV 缓存"]);
    expect(groups[0].defs.map((d) => d.key)).toEqual(["--a", "--c"]);
  });

  it("分组名为空时归入「其他」", () => {
    const groups = groupParams([def({ key: "--x", group: "  " })]);
    expect(groups[0].name).toBe("其他");
  });
});

describe("effectiveValue", () => {
  it("用户填了值就优先用用户值", () => {
    const d = def({ key: "--threads", default: 8 });
    expect(effectiveValue(d, { "--threads": 16 })).toBe(16);
  });

  it("空串与 null 视为未设置并回落到默认值", () => {
    const d = def({ key: "--threads", default: 8 });
    expect(effectiveValue(d, { "--threads": "" })).toBe(8);
    expect(effectiveValue(d, { "--threads": null })).toBe(8);
  });

  it("既无用户值也无默认值时返回 null", () => {
    const d = def({ key: "--host" });
    expect(effectiveValue(d, {})).toBeNull();
  });

  it("布尔 false 是有效值，不能回落到默认 true", () => {
    const d = def({ key: "--flash-attn", kind: "boolean", default: true });
    expect(effectiveValue(d, { "--flash-attn": false })).toBe(false);
  });
});

describe("defaultValues", () => {
  it("跳过来源为模型的参数，避免把占位符写进预设", () => {
    const values = defaultValues([
      def({ key: "--model", source: "model" }),
      def({ key: "--port", kind: "integer", default: 8080 }),
    ]);
    expect(values).toEqual({ "--port": 8080 });
    expect(Object.keys(values)).not.toContain("--model");
  });

  it("默认值为 null 的参数不写入", () => {
    expect(defaultValues([def({ key: "--host" })])).toEqual({});
  });
});

describe("modelParamKeys", () => {
  it("只返回承接模型路径的参数名", () => {
    const keys = modelParamKeys([
      def({ key: "--model", source: "model" }),
      def({ key: "--port" }),
    ]);
    expect(keys).toEqual(["--model"]);
  });
});

describe("isBasaltSchema", () => {
  it("按专属参数识别 Basalt，而不是靠引擎名字", () => {
    // 与 Rust 侧 is_basalt 同一判据：改名/换语言都不影响识别
    expect(isBasaltSchema([def({ key: "--mmap-experts" }), def({ key: "--port" })])).toBe(true);
    expect(isBasaltSchema([def({ key: "--drafter" })])).toBe(true);
  });

  it("llama.cpp 模板不会被误判", () => {
    expect(isBasaltSchema([def({ key: "-m" }), def({ key: "--jinja" }), def({ key: "--mmap" })])).toBe(false);
    expect(isBasaltSchema([])).toBe(false);
  });
});
