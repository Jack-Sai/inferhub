import { describe, expect, it, vi } from "vitest";

import { createStore } from "./store";

describe("createStore", () => {
  it("set 之后读取到新值并通知订阅者", () => {
    const store = createStore({ count: 0 });
    const listener = vi.fn();
    store.subscribe(listener);

    store.set({ count: 1 });

    expect(store.get().count).toBe(1);
    expect(listener).toHaveBeenCalledTimes(1);
  });

  it("支持函数式更新", () => {
    const store = createStore({ count: 1 });
    store.set((prev) => ({ count: prev.count + 1 }));
    expect(store.get().count).toBe(2);
  });

  it("新值与旧值引用相同时不通知，避免无意义渲染", () => {
    const initial = { count: 0 };
    const store = createStore(initial);
    const listener = vi.fn();
    store.subscribe(listener);

    store.set(initial);

    expect(listener).not.toHaveBeenCalled();
  });

  it("取消订阅后不再收到通知", () => {
    const store = createStore({ count: 0 });
    const listener = vi.fn();
    const unsubscribe = store.subscribe(listener);

    unsubscribe();
    store.set({ count: 1 });

    expect(listener).not.toHaveBeenCalled();
  });

  it("多个订阅者都会收到通知", () => {
    const store = createStore(0);
    const a = vi.fn();
    const b = vi.fn();
    store.subscribe(a);
    store.subscribe(b);

    store.set(1);

    expect(a).toHaveBeenCalledTimes(1);
    expect(b).toHaveBeenCalledTimes(1);
  });
});
