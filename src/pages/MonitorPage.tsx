import { useEffect, useMemo, useState } from "react";

import { LogTerminal } from "../components/monitor/LogTerminal";
import { TimeSeriesChart } from "../components/monitor/TimeSeriesChart";
import { actions, appStore } from "../lib/appState";
import { formatBytes, formatPercent, formatThroughput } from "../lib/format";
import { latestSampleStore, latestThroughputStore } from "../lib/live";
import { SAMPLE_WINDOW, appendCapped, toHardwareSeries, toThroughputSeries } from "../lib/series";
import { describeStatus } from "../lib/status";
import { useStoreValue } from "../lib/store";
import type { HardwareSample, ThroughputSample } from "../lib/types";

export default function MonitorPage() {
  const { status, profiles, activeProfileId } = useStoreValue(appStore);
  const latest = useStoreValue(latestSampleStore);
  const latestThroughput = useStoreValue(latestThroughputStore);

  const [samples, setSamples] = useState<HardwareSample[]>([]);
  const [throughputs, setThroughputs] = useState<ThroughputSample[]>([]);

  // 复用全局已订阅的采样流，避免同一事件被注册两次
  useEffect(() => {
    if (!latest) return;
    setSamples((prev) => appendCapped(prev, latest, SAMPLE_WINDOW));
  }, [latest]);

  useEffect(() => {
    if (!latestThroughput) return;
    setThroughputs((prev) => appendCapped(prev, latestThroughput, SAMPLE_WINDOW));
  }, [latestThroughput]);

  const series = useMemo(() => toHardwareSeries(samples), [samples]);
  const tps = useMemo(() => toThroughputSeries(throughputs), [throughputs]);

  const current = samples.length > 0 ? samples[samples.length - 1] : latest;
  const view = describeStatus(status);
  const profile = profiles.find((p) => p.id === activeProfileId) ?? null;
  const lastTtft = [...throughputs].reverse().find((item) => item.ttftMs !== null)?.ttftMs ?? null;
  const tpsPeak = Math.max(1, ...tps.tps.map((value) => value ?? 0));
  const memPercent =
    current && current.memTotalBytes > 0 ? (current.memUsedBytes / current.memTotalBytes) * 100 : 0;

  return (
    <div className="stack">
      <div className="page-head">
        <div>
          <h1 className="page-title">运行监控</h1>
          <p className="page-desc">1Hz 采样硬件指标；日志与吞吐指标来自引擎标准输出。</p>
        </div>
        <div className="page-actions">
          <span className="proc-pill">
            <span className={`dot ${view.tone}`} />
            {view.label}
            {profile ? <span style={{ color: "var(--text-faint)" }}>· {profile.name}</span> : null}
          </span>
        </div>
      </div>

      {status.kind === "crashed" ? (
        <div
          className="card"
          style={{ borderColor: "rgba(248, 113, 113, 0.45)", background: "rgba(248, 113, 113, 0.06)" }}
        >
          <div className="card-body row" style={{ alignItems: "flex-start", gap: 12 }}>
            <span className="badge badge-fail">{status.oom ? "资源耗尽" : "异常退出"}</span>
            <div style={{ flex: 1, minWidth: 0 }}>
              <div style={{ fontSize: 12.5 }}>{status.message}</div>
              <div className="check-suggestion">
                建议：降低上下文长度或 GPU 卸载层数后重试；显存不足时也可改用更小的量化版本。
              </div>
            </div>
            <button type="button" className="btn btn-sm" onClick={() => actions.setPage("launch")}>
              调整参数
            </button>
          </div>
        </div>
      ) : null}

      <div className="metric-row">
        <div className="metric">
          <div className="metric-label">
            <span className="metric-swatch" style={{ background: "var(--cpu)" }} />
            CPU
          </div>
          <div className="metric-value cpu">{current ? formatPercent(current.cpuPercent, 1) : "—"}</div>
          <div className="metric-sub">全核平均</div>
        </div>
        <div className="metric">
          <div className="metric-label">
            <span className="metric-swatch" style={{ background: "var(--mem)" }} />
            内存
          </div>
          <div className="metric-value mem">{current ? formatPercent(memPercent, 1) : "—"}</div>
          <div className="metric-sub">
            {current ? `${formatBytes(current.memUsedBytes)} / ${formatBytes(current.memTotalBytes)}` : "—"}
          </div>
        </div>
        <div className="metric">
          <div className="metric-label">
            <span className="metric-swatch" style={{ background: "var(--gpu)" }} />
            GPU
          </div>
          <div className="metric-value gpu">
            {current?.gpu ? formatPercent(current.gpu.utilizationPercent) : "—"}
          </div>
          <div className="metric-sub">{current?.gpu ? current.gpu.name : "未检测到 NVIDIA 设备"}</div>
        </div>
        <div className="metric">
          <div className="metric-label">
            <span className="metric-swatch" style={{ background: "var(--vram)" }} />
            显存
          </div>
          <div className="metric-value vram">
            {current?.gpu && current.gpu.vramTotalBytes > 0
              ? formatPercent((current.gpu.vramUsedBytes / current.gpu.vramTotalBytes) * 100, 1)
              : "—"}
          </div>
          <div className="metric-sub">
            {current?.gpu
              ? `${formatBytes(current.gpu.vramUsedBytes)} / ${formatBytes(current.gpu.vramTotalBytes)}`
              : "—"}
          </div>
        </div>
        <div className="metric">
          <div className="metric-label">
            <span className="metric-swatch" style={{ background: "var(--tps)" }} />
            吞吐
          </div>
          <div className="metric-value tps">{formatThroughput(latestThroughput?.tokensPerSecond ?? null)}</div>
          <div className="metric-sub">
            tok/s{lastTtft !== null ? ` · TTFT ${Math.round(lastTtft)} ms` : ""}
          </div>
        </div>
      </div>

      <div className="chart-stack">
        <div className="chart-box">
          <div className="chart-head">
            <span className="metric-swatch" style={{ background: "var(--cpu)" }} />
            CPU
            <span className="metric-swatch" style={{ background: "var(--mem)" }} />
            内存
            <span style={{ marginLeft: "auto" }}>最近 {SAMPLE_WINDOW} 个采样点</span>
          </div>
          <TimeSeriesChart
            ts={series.ts}
            series={[
              { label: "CPU", color: "#38bdf8", values: series.cpu },
              { label: "内存", color: "#2dd4bf", values: series.memPercent },
            ]}
          />
        </div>

        {series.hasGpu ? (
          <div className="chart-box">
            <div className="chart-head">
              <span className="metric-swatch" style={{ background: "var(--gpu)" }} />
              GPU 利用率
              <span className="metric-swatch" style={{ background: "var(--vram)" }} />
              显存占用
            </div>
            <TimeSeriesChart
              ts={series.ts}
              series={[
                { label: "GPU", color: "#fb923c", values: series.gpu },
                { label: "显存", color: "#a78bfa", values: series.vramPercent },
              ]}
            />
          </div>
        ) : null}

        <div className="chart-box">
          <div className="chart-head">
            <span className="metric-swatch" style={{ background: "var(--tps)" }} />
            生成吞吐 (tok/s)
            {tps.ts.length === 0 ? <span style={{ marginLeft: "auto" }}>等待引擎输出速度指标</span> : null}
          </div>
          <TimeSeriesChart
            ts={tps.ts}
            series={[{ label: "tok/s", color: "#f472b6", values: tps.tps }]}
            yMax={Math.ceil(tpsPeak * 1.25)}
            unit=""
          />
        </div>
      </div>

      <div className="card">
        <div className="card-head">
          <span className="card-title">日志</span>
          <span className="card-hint">stderr 标红，error / warning 标黄</span>
        </div>
        <div className="card-body flush">
          <LogTerminal />
        </div>
      </div>
    </div>
  );
}
