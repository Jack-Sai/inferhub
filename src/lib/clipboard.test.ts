import { afterEach, describe, expect, it, vi } from "vitest";

import { copyText } from "./clipboard";

/** navigator.clipboard 在 jsdom 里不存在，需要按用例注入 */
function stubClipboard(writeText: () => Promise<void>): void {
  Object.defineProperty(navigator, "clipboard", {
    value: { writeText },
    configurable: true,
  });
}

afterEach(() => {
  // 同一测试文件内 navigator 是共享的，必须逐个用例清理
  Object.defineProperty(navigator, "clipboard", { value: undefined, configurable: true });
  vi.restoreAllMocks();
});

describe("copyText", () => {
  it("优先使用 Clipboard API 并回传成功", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    stubClipboard(writeText);

    await expect(copyText("D:\\data\\inferhub.db")).resolves.toBe(true);
    expect(writeText).toHaveBeenCalledWith("D:\\data\\inferhub.db");
  });

  it("Clipboard API 被拒时回落到 execCommand", async () => {
    stubClipboard(() => Promise.reject(new Error("NotAllowedError")));
    const exec = vi.fn().mockReturnValue(true);
    Object.defineProperty(document, "execCommand", { value: exec, configurable: true });

    await expect(copyText("fallback")).resolves.toBe(true);
    expect(exec).toHaveBeenCalledWith("copy");
    // 回落用的临时节点必须清理干净，否则会残留在页面上
    expect(document.querySelector("textarea")).toBeNull();
  });

  it("两种方式都失败时返回 false，不抛异常", async () => {
    stubClipboard(() => Promise.reject(new Error("denied")));
    Object.defineProperty(document, "execCommand", { value: () => false, configurable: true });

    await expect(copyText("x")).resolves.toBe(false);
  });
});
