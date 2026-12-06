import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { LogTerminal } from "./LogTerminal";
import type { LogLine } from "../../lib/types";

const mocks = vi.hoisted(() => ({
  logSnapshot: vi.fn(),
  onLog: vi.fn(),
  clearLogs: vi.fn(),
}));

vi.mock("../../lib/api", () => ({
  api: {
    logSnapshot: mocks.logSnapshot,
    clearLogs: mocks.clearLogs,
  },
  onLog: mocks.onLog,
}));

function line(index: number, text = `line ${index}`): LogLine {
  return { tsMs: 1_700_000_000_000 + index, stream: "stdout", text };
}

beforeEach(() => {
  mocks.logSnapshot.mockResolvedValue({ lines: [], dropped: 0 });
  mocks.onLog.mockResolvedValue(() => {});
  mocks.clearLogs.mockResolvedValue(undefined);
});

describe("LogTerminal", () => {
  it("挂载后加载历史快照并渲染", async () => {
    mocks.logSnapshot.mockResolvedValue({ lines: [line(1, "hello engine")], dropped: 0 });
    render(<LogTerminal />);
    expect(await screen.findByText("hello engine")).toBeInTheDocument();
  });

  it("关键字过滤只保留匹配行", async () => {
    mocks.logSnapshot.mockResolvedValue({
      lines: [line(1, "prompt processed"), line(2, "eval time 12.5 tok/s")],
      dropped: 0,
    });
    render(<LogTerminal />);
    await screen.findByText("prompt processed");

    await userEvent.type(screen.getByRole("textbox", { name: "日志过滤" }), "tok/s");

    await waitFor(() => {
      expect(screen.queryByText("prompt processed")).not.toBeInTheDocument();
    });
    expect(screen.getByText(/eval time/)).toBeInTheDocument();
  });

  it("大量日志只渲染可视窗口内的行（虚拟滚动）", async () => {
    const lines = Array.from({ length: 2000 }, (_, i) => line(i));
    mocks.logSnapshot.mockResolvedValue({ lines, dropped: 0 });
    const { container } = render(<LogTerminal />);

    await waitFor(() => {
      expect(container.querySelectorAll(".log-line").length).toBeGreaterThan(0);
    });

    expect(container.querySelectorAll(".log-line").length).toBeLessThan(60);
    // 容器高度按总行数撑开，滚动条才正确
    const sizer = container.querySelector(".log-sizer") as HTMLElement;
    expect(sizer.style.height).toBe(`${2000 * 20}px`);
  });

  it("清空后回到空态提示", async () => {
    mocks.logSnapshot.mockResolvedValue({ lines: [line(1, "will be cleared")], dropped: 0 });
    render(<LogTerminal />);
    await screen.findByText("will be cleared");

    await userEvent.click(screen.getByRole("button", { name: "清空" }));

    await waitFor(() => {
      expect(screen.getByText(/暂无日志/)).toBeInTheDocument();
    });
    expect(mocks.clearLogs).toHaveBeenCalled();
  });
});
