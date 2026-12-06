/**
 * 轻量 toast 队列。只用模块级 store + 一个渲染组件，不引入通知库。
 */

import { createStore } from "./store";

export type ToastLevel = "info" | "warn" | "error";

export interface ToastItem {
  id: number;
  text: string;
  level: ToastLevel;
}

export const toastStore = createStore<{ items: ToastItem[] }>({ items: [] });

let seq = 0;
const TIMEOUT_MS = 6000;

export function toast(text: string, level: ToastLevel = "info"): number {
  const id = ++seq;
  toastStore.set((state) => ({ items: [...state.items, { id, text, level }] }));
  // 自动消失，避免堆积遮挡界面
  window.setTimeout(() => dismissToast(id), TIMEOUT_MS);
  return id;
}

export function dismissToast(id: number): void {
  toastStore.set((state) => ({ items: state.items.filter((item) => item.id !== id) }));
}
