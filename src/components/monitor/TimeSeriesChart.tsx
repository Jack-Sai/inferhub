import { useEffect, useRef } from "react";
import uPlot from "uplot";

import { CHART_AXIS, CHART_GRID } from "../../lib/palette";
import { formatClock } from "../../lib/format";

export interface ChartSeries {
  label: string;
  color: string;
  values: Array<number | null>;
}

/**
 * 刻度文案。吞吐图的 yMax 常常很小（空闲时只有 2），直接四舍五入会出现
 * 「2 2 1 1 0」这种重复刻度，所以小数值保留小数。
 */
function formatTick(value: number): string {
  if (!Number.isFinite(value)) return "—";
  const abs = Math.abs(value);
  if (abs >= 10) return String(Math.round(value));
  if (abs >= 1) return String(Math.round(value * 10) / 10);
  return String(Math.round(value * 100) / 100);
}

interface Props {
  series: ChartSeries[];
  ts: number[];
  height?: number;
  /** y 轴上限，百分比图固定 100，吞吐图传实际峰值 */
  yMax?: number;
  unit?: string;
}

/**
 * uPlot 封装：单 Canvas、命令式 API，生命周期由本组件接管。
 *
 * 序列数量在建图时固定（数据里用 null 断线），所以只需在挂载时创建一次图表，
 * 之后全部走 setData，避免每秒重建 Canvas。
 */
export function TimeSeriesChart({ series, ts, height = 132, yMax = 100, unit = "%" }: Props) {
  const hostRef = useRef<HTMLDivElement>(null);
  const chartRef = useRef<uPlot | null>(null);
  const seriesRef = useRef(series);

  seriesRef.current = series;

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    const specs = seriesRef.current;

    const options: uPlot.Options = {
      width: host.clientWidth || 480,
      height,
      padding: [8, 6, 0, 0],
      legend: { show: false },
      cursor: { show: false, x: false, y: false, drag: { x: false, y: false } },
      scales: { x: { time: true }, y: { range: [0, yMax] } },
      axes: [
        {
          stroke: CHART_AXIS,
          size: 42,
          font: "10px monospace",
          ticks: { show: false },
          grid: { stroke: CHART_GRID },
          values: (_u, vals) => vals.map((v) => formatClock(v * 1000)),
        },
        {
          stroke: CHART_AXIS,
          size: 40,
          font: "10px monospace",
          ticks: { show: false },
          grid: { stroke: CHART_GRID },
          values: (_u, vals) => vals.map((v) => `${formatTick(v)}${unit}`),
        },
      ],
      series: [
        { label: "时间" },
        ...specs.map((spec) => ({
          label: spec.label,
          stroke: spec.color,
          width: 1.6,
          // 面积填充约 10%，过重会盖住网格线
          fill: `${spec.color}1a`,
          points: { show: false },
        })),
      ],
    };

    const chart = new uPlot(options, [ts, ...series.map((s) => s.values)] as uPlot.AlignedData, host);
    chartRef.current = chart;

    const observer = new ResizeObserver(() => {
      const width = host.clientWidth;
      if (width > 0) chart.setSize({ width, height });
    });
    observer.observe(host);

    return () => {
      observer.disconnect();
      chart.destroy();
      chartRef.current = null;
    };
    // 只建一次：height/unit/yMax 变化由上层重挂载处理
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    chartRef.current?.setData([ts, ...series.map((s) => s.values)] as uPlot.AlignedData);
  }, [ts, series]);

  return <div className="chart-host" ref={hostRef} style={{ height }} />;
}
