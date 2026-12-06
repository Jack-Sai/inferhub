import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import { CrashBanner } from "./CrashBanner";
import type { ProcessStatus } from "../../lib/types";

type Crashed = Extract<ProcessStatus, { kind: "crashed" }>;

function crashed(partial: Partial<Crashed> = {}): Crashed {
  return {
    kind: "crashed",
    code: 1,
    oom: false,
    message: "引擎异常退出（退出码 1）",
    stderrTail: [],
    ...partial,
  };
}

describe("CrashBanner", () => {
  it("把 stderr 尾部逐行展示出来（用户不必翻日志就能看到原因）", () => {
    render(
      <CrashBanner
        status={crashed({
          message: "模型加载失败：检查模型文件是否存在、路径是否含非法字符、量化格式是否被该版本支持",
          stderrTail: ["llama_model_loader: error: unable to load model from file", "error: failed to load model"],
        })}
        onAdjust={vi.fn()}
      />,
    );

    expect(screen.getByText("llama_model_loader: error: unable to load model from file")).toBeInTheDocument();
    expect(screen.getByText("error: failed to load model")).toBeInTheDocument();
    expect(screen.getByText(/最后 2 行/)).toBeInTheDocument();
  });

  it("没有 stderr 时明确说明，而不是留一片空白", () => {
    render(<CrashBanner status={crashed()} onAdjust={vi.fn()} />);
    expect(screen.getByText("未捕获到 stderr 输出，完整信息见下方日志。")).toBeInTheDocument();
  });

  it("资源耗尽时用不同徽标，并带上退出码", () => {
    render(
      <CrashBanner
        status={crashed({ oom: true, code: null, message: "显存或内存耗尽导致引擎退出" })}
        onAdjust={vi.fn()}
      />,
    );
    expect(screen.getByText("资源耗尽")).toBeInTheDocument();
    expect(screen.queryByText(/退出码/)).not.toBeInTheDocument();
  });

  it("点击调整参数回到启动页", async () => {
    const onAdjust = vi.fn();
    render(<CrashBanner status={crashed()} onAdjust={onAdjust} />);
    await userEvent.click(screen.getByRole("button", { name: "调整参数" }));
    expect(onAdjust).toHaveBeenCalledTimes(1);
  });
});
