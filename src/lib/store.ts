/**
 * 极简 store：用 `useSyncExternalStore` 订阅整体状态。
 *
 * 刻意不提供 selector：选择器返回新对象会让 `Object.is` 永远不相等，进而无限重渲染
 * （项目里踩过的坑）。状态只在真正变化时整体替换，组件自行解构需要的字段。
 */

import { useSyncExternalStore } from "react";

export interface Store<T> {
  get(): T;
  set(updater: T | ((prev: T) => T)): void;
  subscribe(listener: () => void): () => void;
}

export function createStore<T>(initial: T): Store<T> {
  let state = initial;
  const listeners = new Set<() => void>();

  return {
    get: () => state,
    set: (updater) => {
      const next = typeof updater === "function" ? (updater as (prev: T) => T)(state) : updater;
      if (Object.is(next, state)) return;
      state = next;
      for (const listener of listeners) listener();
    },
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}

export function useStoreValue<T>(store: Store<T>): T {
  return useSyncExternalStore(store.subscribe, store.get, store.get);
}
