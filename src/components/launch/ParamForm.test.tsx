import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import { ParamForm } from "./ParamForm";
import type { ParamDef } from "../../lib/types";

// 路径选择依赖 Tauri 对话框，组件测试里不需要真实调用
vi.mock("../../lib/dialog", () => ({
  pickDirectory: vi.fn().mockResolvedValue(null),
  pickModelFile: vi.fn().mockResolvedValue(null),
}));

function def(partial: Partial<ParamDef> & { key: string; label: string }): ParamDef {
  return {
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

describe("ParamForm", () => {
  it("布尔参数渲染为开关，且状态来自默认值", () => {
    render(
      <ParamForm
        defs={[def({ key: "--flash-attn", label: "Flash Attention", kind: "boolean", default: true })]}
        values={{}}
        modelPath={null}
        onChange={vi.fn()}
      />,
    );
    expect(screen.getByRole("switch", { name: "Flash Attention" })).toHaveAttribute("aria-checked", "true");
  });

  it("点击开关回传取反后的值（不能回传字符串）", async () => {
    const onChange = vi.fn();
    render(
      <ParamForm
        defs={[def({ key: "--flash-attn", label: "Flash Attention", kind: "boolean", default: true })]}
        values={{}}
        modelPath={null}
        onChange={onChange}
      />,
    );

    await userEvent.click(screen.getByRole("switch", { name: "Flash Attention" }));

    expect(onChange).toHaveBeenCalledWith("--flash-attn", false);
  });

  it("枚举参数渲染为下拉框并可切换", async () => {
    const onChange = vi.fn();
    render(
      <ParamForm
        defs={[
          def({
            key: "--cache-type-k",
            label: "K 缓存类型",
            kind: "enum",
            options: ["f16", "q8_0"],
            default: "f16",
          }),
        ]}
        values={{}}
        modelPath={null}
        onChange={onChange}
      />,
    );

    await userEvent.selectOptions(screen.getByRole("combobox", { name: "K 缓存类型" }), "q8_0");

    expect(onChange).toHaveBeenCalledWith("--cache-type-k", "q8_0");
  });

  it("带范围的整数参数提供滑块，并保持整数", async () => {
    const onChange = vi.fn();
    const { container } = render(
      <ParamForm
        defs={[
          def({
            key: "--ctx-size",
            label: "上下文长度",
            kind: "integer",
            default: 4096,
            min: 512,
            max: 8192,
            step: 512,
          }),
        ]}
        values={{}}
        modelPath={null}
        onChange={onChange}
      />,
    );

    const slider = container.querySelector('input[type="range"]');
    expect(slider).not.toBeNull();
    expect(slider).toHaveValue("4096");
  });

  it("来源为模型的参数显示路径且不可编辑", () => {
    render(
      <ParamForm
        defs={[def({ key: "--model", label: "模型文件", kind: "path", source: "model" })]}
        values={{}}
        modelPath="D:/models/qwen.gguf"
        onChange={vi.fn()}
      />,
    );

    expect(screen.getByText("D:/models/qwen.gguf")).toBeInTheDocument();
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(screen.queryByRole("button", { name: "选择" })).toBeNull();
  });

  it("参数按分组渲染，组标题出现在表单里", () => {
    render(
      <ParamForm
        defs={[
          def({ key: "--port", label: "端口", group: "基础设置" }),
          def({ key: "--cache", label: "缓存", group: "KV 缓存" }),
        ]}
        values={{}}
        modelPath={null}
        onChange={vi.fn()}
      />,
    );

    expect(screen.getByText("基础设置")).toBeInTheDocument();
    expect(screen.getByText("KV 缓存")).toBeInTheDocument();
  });

  it("没有参数时给出可操作的提示", () => {
    render(<ParamForm defs={[]} values={{}} modelPath={null} onChange={vi.fn()} />);
    expect(screen.getByText(/参数 Schema/)).toBeInTheDocument();
  });
});
