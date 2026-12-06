import { appStore } from "../lib/appState";
import { formatBytes, formatPercent, formatThroughput } from "../lib/format";
import { latestSampleStore, latestThroughputStore } from "../lib/live";
import { describeStatus } from "../lib/status";
import { useStoreValue } from "../lib/store";
import type { PageKey } from "../lib/types";

const NAV_ITEMS: ReadonlyArray<{ key: PageKey; label: string; glyph: string }> = [
  { key: "resources", label: "资源", glyph: "▤" },
  { key: "launch", label: "启动", glyph: "▶" },
  { key: "monitor", label: "监控", glyph: "◔" },
  { key: "settings", label: "设置", glyph: "⚙" },
];

export const PAGE_TITLES: Record<PageKey, string> = {
  resources: "资源管理",
  launch: "启动配置",
  monitor: "运行监控",
  settings: "设置",
};

export function Sidebar({ page, onSelect }: { page: PageKey; onSelect: (page: PageKey) => void }) {
  return (
    <aside className="sidebar">
      <div className="brand">
        <div className="brand-mark" aria-hidden="true" />
        <div className="brand-text">
          <div className="brand-name">InferHub</div>
          <div className="brand-sub">local inference</div>
        </div>
      </div>
      <nav className="nav" aria-label="主导航">
        {NAV_ITEMS.map((item) => (
          <button
            key={item.key}
            type="button"
            className={item.key === page ? "nav-item active" : "nav-item"}
            aria-current={item.key === page ? "page" : undefined}
            onClick={() => onSelect(item.key)}
          >
            <span className="nav-glyph" aria-hidden="true">
              {item.glyph}
            </span>
            <span className="nav-label">{item.label}</span>
          </button>
        ))}
      </nav>
      <div className="sidebar-foot">
        <span>本地托管 · 无遥测</span>
        <span>MIT License</span>
      </div>
    </aside>
  );
}

export function TopBar() {
  const { status, page } = useStoreValue(appStore);
  const sample = useStoreValue(latestSampleStore);
  const throughput = useStoreValue(latestThroughputStore);
  const view = describeStatus(status);

  return (
    <header className="topbar">
      <span className="topbar-title">{PAGE_TITLES[page]}</span>

      <div className="topbar-metrics">
        <span className="topbar-metric">
          CPU
          <b>{sample ? formatPercent(sample.cpuPercent) : "—"}</b>
        </span>
        <span className="topbar-metric">
          内存
          <b>{sample && sample.memTotalBytes > 0 ? formatBytes(sample.memUsedBytes) : "—"}</b>
        </span>
        <span className="topbar-metric">
          吞吐
          <b>{formatThroughput(throughput?.tokensPerSecond ?? null)}</b>
          <span style={{ fontSize: 10 }}>tok/s</span>
        </span>
        <span className="proc-pill">
          <span className={`dot ${view.tone}`} aria-hidden="true" />
          {view.label}
          {view.detail ? <span style={{ color: "var(--text-faint)" }}>· {view.detail}</span> : null}
        </span>
      </div>
    </header>
  );
}
