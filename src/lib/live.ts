/**
 * 全局实时数据：顶部状态栏只关心"最新一帧"，不需要历史序列。
 *
 * 单独成 store 是为了把 1Hz 的重渲染限制在顶栏，而不是扩散到整棵组件树。
 */

import { createStore } from "./store";
import type { HardwareSample, ThroughputSample } from "./types";

export const latestSampleStore = createStore<HardwareSample | null>(null);
export const latestThroughputStore = createStore<ThroughputSample | null>(null);
