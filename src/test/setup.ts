import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { afterEach, beforeEach } from "vitest";

// jsdom 没有 ResizeObserver，日志虚拟滚动与图表都依赖它
class ResizeObserverStub {
  observe(): void {}
  unobserve(): void {}
  disconnect(): void {}
}

if (typeof globalThis.ResizeObserver === "undefined") {
  globalThis.ResizeObserver = ResizeObserverStub as unknown as typeof ResizeObserver;
}

// 未开启 vitest globals 时 RTL 不会自动清理，必须手动卸载，否则跨用例会残留 DOM
afterEach(() => {
  cleanup();
});

// 同一测试文件内 jsdom 的 localStorage 是共享的，必须逐用例清理，
// 否则上一个用例写入的偏好会影响下一个用例。
beforeEach(() => {
  window.localStorage.clear();
});
