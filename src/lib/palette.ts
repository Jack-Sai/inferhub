/**
 * 图表配色与坐标轴墨色。
 *
 * Canvas 取不到 CSS 变量，所以这里必须写具体色值；与 `styles/app.css` 里的
 * `--cpu/--mem/--gpu/--vram/--tps` 令牌保持一致，改动时两边同步。
 * 选色原则：白底上清晰可辨、彼此可分，但不使用荧光色。
 */
export const CHART_COLOR = {
  cpu: "#2b88d8",
  mem: "#0d9488",
  gpu: "#f59e0b",
  vram: "#8b5cf6",
  tps: "#db2777",
} as const;

/** 坐标轴文字（gray-400） */
export const CHART_AXIS = "#9ca3af";

/** 网格线：几乎不可见的一层灰，只提供读数参照，不与折线争视觉 */
export const CHART_GRID = "rgba(17, 24, 39, 0.06)";
