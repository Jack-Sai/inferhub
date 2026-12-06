import { useEffect, useState } from "react";

import { api, errorText } from "../lib/api";
import { actions, appStore } from "../lib/appState";
import { copyText } from "../lib/clipboard";
import { formatDateTime } from "../lib/format";
import { useStoreValue } from "../lib/store";
import { toast } from "../lib/toast";
import type { AppInfo, LaunchRecord } from "../lib/types";

const STATUS_TEXT: Record<string, string> = {
  running: "运行中",
  exited: "正常退出",
  crashed: "异常退出",
  oom: "资源耗尽",
};

/** 旧版本存过 "dark"，当前只有浅色主题，统一归一到浅色，避免下拉框显示空白 */
function normalizeTheme(stored: string | undefined): string {
  return stored === "system" ? "system" : "light";
}

export default function SettingsPage() {
  const { settings, profiles } = useStoreValue(appStore);
  const [theme, setTheme] = useState(() => normalizeTheme(settings["ui.theme"]));
  const [defaultPort, setDefaultPort] = useState(settings["launch.defaultPort"] ?? "8080");
  const [logPath, setLogPath] = useState(settings["log.path"] ?? "");
  const [history, setHistory] = useState<LaunchRecord[]>([]);
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    setTheme(normalizeTheme(settings["ui.theme"]));
    setDefaultPort(settings["launch.defaultPort"] ?? "8080");
    setLogPath(settings["log.path"] ?? "");
  }, [settings]);

  useEffect(() => {
    void api
      .listLaunchHistory(20)
      .then(setHistory)
      .catch(() => setHistory([]));
  }, []);

  useEffect(() => {
    // 拿不到也不该影响设置页，安静降级成占位符
    void api
      .appInfo()
      .then(setInfo)
      .catch(() => setInfo(null));
  }, []);

  async function copyDbPath() {
    if (!info?.dbPath) return;
    const ok = await copyText(info.dbPath);
    toast(ok ? "数据库路径已复制" : "复制失败，请手动选中路径", ok ? "info" : "warn");
  }

  async function openRepository() {
    if (!info?.repository) return;
    try {
      await api.openExternal(info.repository);
    } catch (error) {
      toast(errorText(error), "error");
    }
  }

  async function save() {
    setBusy(true);
    try {
      await Promise.all([
        api.setSetting("ui.theme", theme),
        api.setSetting("launch.defaultPort", defaultPort),
        api.setSetting("log.path", logPath),
      ]);
      await actions.refreshSettings();
      toast("设置已保存");
    } catch (error) {
      toast(errorText(error), "error");
    } finally {
      setBusy(false);
    }
  }

  function profileName(id: number | null): string {
    if (id === null) return "—";
    return profiles.find((p) => p.id === id)?.name ?? `#${id}`;
  }

  return (
    <div className="stack">
      <div className="page-head">
        <div>
          <h1 className="page-title">设置</h1>
          <p className="page-desc">偏好项保存在本地 SQLite，不会上传到任何服务器。</p>
        </div>
      </div>

      <div className="card">
        <div className="card-head">
          <span className="card-title">偏好</span>
          <span className="card-hint">改动后需保存</span>
        </div>
        <div className="card-body">
          <div className="form-grid">
            <label className="field">
              <span className="field-label">
                主题
                <span className="field-hint">当前版本仅提供浅色</span>
              </span>
              <select className="select" value={theme} onChange={(e) => setTheme(e.currentTarget.value)}>
                <option value="light">浅色（Windows 11）</option>
                <option value="system">跟随系统</option>
              </select>
            </label>
            <label className="field">
              <span className="field-label">
                默认端口
                <span className="field-hint">新建预设时的初始值</span>
              </span>
              <input
                className="input mono"
                type="number"
                min={1}
                max={65535}
                value={defaultPort}
                onChange={(e) => setDefaultPort(e.currentTarget.value)}
              />
            </label>
            <label className="field span-2">
              <span className="field-label">
                日志落盘路径
                <span className="field-hint">留空表示只保留内存缓冲</span>
              </span>
              <input
                className="input mono"
                value={logPath}
                onChange={(e) => setLogPath(e.currentTarget.value)}
                placeholder="D:\\logs\\inferhub"
              />
            </label>
          </div>
          <div className="row" style={{ marginTop: 14 }}>
            <div className="spacer" />
            <button type="button" className="btn btn-primary" onClick={save} disabled={busy}>
              {busy ? "保存中…" : "保存设置"}
            </button>
          </div>
        </div>
      </div>

      <div className="card">
        <div className="card-head">
          <span className="card-title">启动历史</span>
          <span className="card-hint">最近 20 次</span>
        </div>
        <div className="card-body flush">
          {history.length === 0 ? (
            <div className="empty">还没有启动记录。</div>
          ) : (
            <table className="table">
              <thead>
                <tr>
                  <th>预设</th>
                  <th>开始</th>
                  <th>结束</th>
                  <th>状态</th>
                  <th>退出码</th>
                </tr>
              </thead>
              <tbody>
                {history.map((record) => (
                  <tr key={record.id}>
                    <td>{profileName(record.profileId)}</td>
                    <td className="mono">{formatDateTime(record.startedAt)}</td>
                    <td className="mono">{record.endedAt ? formatDateTime(record.endedAt) : "—"}</td>
                    <td>
                      <span
                        className={
                          record.status === "exited"
                            ? "badge badge-ok"
                            : record.status === "running"
                              ? "badge badge-accent"
                              : "badge badge-fail"
                        }
                      >
                        {STATUS_TEXT[record.status] ?? record.status}
                      </span>
                    </td>
                    <td className="mono">{record.exitCode ?? "—"}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      </div>
      <div className="card">
        <div className="card-head">
          <span className="card-title">关于</span>
          <span className="card-hint">本地运行 · 无遥测</span>
        </div>
        <div className="card-body">
          <dl className="about-grid">
            <div className="about-row">
              <dt className="about-key">版本</dt>
              <dd className="about-value mono">{info?.version ?? "—"}</dd>
            </div>
            <div className="about-row">
              <dt className="about-key">许可协议</dt>
              <dd className="about-value">{info?.license ?? "MIT"}</dd>
            </div>
            <div className="about-row">
              <dt className="about-key">仓库</dt>
              <dd className="about-value">
                <button type="button" className="link" onClick={openRepository} disabled={!info}>
                  {(info?.repository ?? "https://github.com/Jack-Sai/inferhub").replace("https://", "")}
                </button>
              </dd>
            </div>
            <div className="about-row">
              <dt className="about-key">数据库</dt>
              <dd className="about-value about-path">
                <code className="mono ellipsis" title={info?.dbPath ?? ""}>
                  {info?.dbPath ?? "—"}
                </code>
                <button type="button" className="btn btn-sm" onClick={copyDbPath} disabled={!info?.dbPath}>
                  复制
                </button>
              </dd>
            </div>
          </dl>
        </div>
      </div>
    </div>
  );
}
