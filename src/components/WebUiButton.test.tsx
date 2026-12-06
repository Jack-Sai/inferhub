import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { WebUiButton } from "./WebUiButton";
import { actions, appStore } from "../lib/appState";

const mocks = vi.hoisted(() => ({
  openExternal: vi.fn(),
}));

vi.mock("../lib/api", () => ({
  api: { openExternal: mocks.openExternal },
  errorText: (error: unknown) => String(error),
}));

beforeEach(() => {
  actions.setWebUi(null);
  mocks.openExternal.mockReset();
  mocks.openExternal.mockResolvedValue(undefined);
});

describe("WebUiButton", () => {
  it("没有发现 WebUI 地址时保持禁用", () => {
    render(<WebUiButton />);
    const button = screen.getByRole("button", { name: "打开 WebUI" });
    expect(button).toBeDisabled();
    // 禁用原因要能通过 title 看到，否则用户不知道在等什么
    expect(button).toHaveAttribute("title", expect.stringContaining("listening on"));
  });

  it("日志出现监听地址后点亮并唤起浏览器", async () => {
    actions.setWebUi("http://127.0.0.1:8080");
    render(<WebUiButton />);
    const button = screen.getByRole("button", { name: "打开 WebUI" });
    expect(button).toBeEnabled();

    await userEvent.click(button);
    await waitFor(() => expect(mocks.openExternal).toHaveBeenCalledWith("http://127.0.0.1:8080"));
  });

  it("进程结束后地址清空，按钮回到禁用态", async () => {
    actions.setWebUi("http://127.0.0.1:8080");
    render(<WebUiButton />);
    expect(screen.getByRole("button", { name: "打开 WebUI" })).toBeEnabled();

    actions.setStatus({ kind: "exited", code: 0, durationMs: 1000 });
    await waitFor(() => expect(screen.getByRole("button", { name: "打开 WebUI" })).toBeDisabled());
    expect(appStore.get().webui).toBeNull();
  });
});
