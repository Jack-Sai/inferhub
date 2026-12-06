import { useCallback, useEffect, useState } from "react";

import { PreflightPanel } from "../components/launch/PreflightPanel";
import { ParamForm } from "../components/launch/ParamForm";
import { WebUiButton } from "../components/WebUiButton";
import { api, errorText } from "../lib/api";
import { actions, appStore } from "../lib/appState";
import { defaultValues } from "../lib/paramGroups";
import { describeStatus } from "../lib/status";
import { useStoreValue } from "../lib/store";
import { toast } from "../lib/toast";

export default function LaunchPage() {
  const { profiles, engines, models, activeProfileId, status, preflight } = useStoreValue(appStore);

  const profile = profiles.find((p) => p.id === activeProfileId) ?? null;
  const model = models.find((m) => m.id === profile?.modelId) ?? null;

  const [creating, setCreating] = useState(false);
  const [name, setName] = useState("");
  const [engineId, setEngineId] = useState<number | null>(null);
  const [modelId, setModelId] = useState<number | null>(null);
  const [values, setValues] = useState<Record<string, unknown>>({});
  const [command, setCommand] = useState("");
  const [busy, setBusy] = useState(false);
  const [dirty, setDirty] = useState(false);

  const engine = engines.find((e) => e.id === (creating ? engineId : profile?.engineId)) ?? null;
  const editingProfileId = creating ? null : (profile?.id ?? null);
  const view = describeStatus(status);

  // 切换预设时重置编辑态
  useEffect(() => {
    if (creating) return;
    if (!profile) {
      setName("");
      setEngineId(null);
      setModelId(null);
      setValues({});
      return;
    }
    setName(profile.name);
    setEngineId(profile.engineId);
    setModelId(profile.modelId);
    setValues(profile.params);
    setDirty(false);
    // 只跟随预设切换重置，不用整个 profile 对象：列表刷新会换新引用，
    // 那样会把用户正在编辑、尚未保存的参数冲掉。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [profile?.id, creating]);

  // 预览走防抖：每敲一个字都调一次后端没有意义
  useEffect(() => {
    if (editingProfileId === null) {
      setCommand("");
      return;
    }
    let cancelled = false;
    const timer = window.setTimeout(() => {
      api
        .previewCommand(editingProfileId, values)
        .then((text) => {
          if (!cancelled) setCommand(text);
        })
        .catch(() => {
          if (!cancelled) setCommand("");
        });
    }, 150);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [editingProfileId, values]);

  const handleParamChange = useCallback((key: string, value: unknown) => {
    setValues((prev) => ({ ...prev, [key]: value }));
    setDirty(true);
  }, []);

  function handleEngineChange(nextId: number) {
    setEngineId(nextId);
    const next = engines.find((e) => e.id === nextId);
    // 换引擎意味着参数 Schema 换了，旧值大多无意义，用新 Schema 的默认值重建
    setValues(next ? defaultValues(next.params) : {});
    setDirty(true);
    actions.setActiveProfile(null);
  }

  async function persist(): Promise<boolean> {
    if (engineId === null) {
      toast("请先选择一个引擎", "warn");
      return false;
    }
    try {
      const saved = await api.saveProfile(editingProfileId, {
        name: name.trim() || "未命名预设",
        engineId,
        modelId,
        params: values,
      });
      await actions.refreshProfiles();
      actions.setActiveProfile(saved.id);
      setCreating(false);
      setDirty(false);
      return true;
    } catch (error) {
      toast(errorText(error), "error");
      return false;
    }
  }

  async function handleSave() {
    setBusy(true);
    try {
      if (await persist()) toast("预设已保存");
    } finally {
      setBusy(false);
    }
  }

  async function handlePreflight() {
    if (!profile) return;
    setBusy(true);
    try {
      if (dirty && !(await persist())) return;
      const report = await api.runPreflight(profile.id, values);
      actions.setPreflight(report);
      toast(report.ok ? "预检通过，可以启动" : "预检发现阻断项，请先处理", report.ok ? "info" : "warn");
    } catch (error) {
      toast(errorText(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function handleStart() {
    if (!profile) return;
    setBusy(true);
    try {
      // 先落库再启动：保证实际命令与预览一致
      if (dirty && !(await persist())) return;
      const report = await api.runPreflight(profile.id, values);
      actions.setPreflight(report);
      if (!report.ok) {
        const reasons = report.checks.filter((c) => c.level === "fail").map((c) => c.label);
        toast(`预检未通过：${reasons.join("、")}`, "error");
        return;
      }
      const outcome = await api.startProcess(profile.id);
      actions.setStatus(outcome.status);
      toast("引擎已启动，切换到「监控」查看日志");
    } catch (error) {
      toast(errorText(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function handleStop() {
    setBusy(true);
    try {
      const next = await api.stopProcess();
      actions.setStatus(next);
      toast("已发送停止请求");
    } catch (error) {
      toast(errorText(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function handleDelete() {
    if (!profile) return;
    if (!window.confirm(`确定删除预设「${profile.name}」？`)) return;
    try {
      await api.deleteProfile(profile.id);
      await actions.refreshProfiles();
      toast("预设已删除");
    } catch (error) {
      toast(errorText(error), "error");
    }
  }

  if (engines.length === 0) {
    return (
      <div className="card">
        <div className="empty">
          还没有可用的引擎。先到「资源」页添加引擎，再回来创建启动预设。
          <div style={{ marginTop: 12 }}>
            <button type="button" className="btn btn-primary" onClick={() => actions.setPage("resources")}>
              前往资源页
            </button>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className="stack">
      <div className="page-head">
        <div>
          <h1 className="page-title">启动配置</h1>
          <p className="page-desc">参数改动即时反映到命令预览；启动前自动预检端口、依赖与资源余量。</p>
        </div>
        <div className="page-actions">
          <span className="proc-pill">
            <span className={`dot ${view.tone}`} />
            {view.label}
            {view.detail ? <span style={{ color: "var(--text-faint)" }}>· {view.detail}</span> : null}
          </span>
          <WebUiButton />
        </div>
      </div>

      <div className="card">
        <div className="card-head">
          <span className="card-title">预设</span>
          <div className="row">
            <select
              className="select"
              style={{ width: 200 }}
              value={editingProfileId ?? ""}
              onChange={(e) => {
                const next = Number(e.currentTarget.value);
                if (Number.isFinite(next) && next > 0) {
                  setCreating(false);
                  actions.setActiveProfile(next);
                }
              }}
              aria-label="选择预设"
            >
              {profiles.length === 0 ? <option value="">（无预设）</option> : null}
              {profiles.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.name}
                </option>
              ))}
            </select>
            <button
              type="button"
              className="btn"
              onClick={() => {
                setCreating(true);
                setName("");
                setEngineId(engines[0]?.id ?? null);
                setModelId(null);
                setValues(engines[0] ? defaultValues(engines[0].params) : {});
                setDirty(true);
              }}
            >
              新建
            </button>
            {profile && !creating ? (
              <button type="button" className="btn btn-danger" onClick={handleDelete} disabled={busy}>
                删除
              </button>
            ) : null}
          </div>
        </div>
        <div className="card-body">
          <div className="form-grid">
            <label className="field">
              <span className="field-label">预设名称</span>
              <input className="input" value={name} onChange={(e) => setName(e.currentTarget.value)} placeholder="如 日常对话" />
            </label>
            <label className="field">
              <span className="field-label">引擎</span>
              <select
                className="select"
                value={engineId ?? ""}
                onChange={(e) => handleEngineChange(Number(e.currentTarget.value))}
              >
                <option value="">请选择</option>
                {engines.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.name}
                  </option>
                ))}
              </select>
            </label>
            <label className="field">
              <span className="field-label">
                模型
                <span className="field-hint">将填入来源为模型的参数</span>
              </span>
              <select
                className="select"
                value={modelId ?? ""}
                onChange={(e) => {
                  const raw = e.currentTarget.value;
                  setModelId(raw ? Number(raw) : null);
                  setDirty(true);
                }}
              >
                <option value="">不指定</option>
                {models.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.name}
                    {item.quant ? ` · ${item.quant}` : ""}
                  </option>
                ))}
              </select>
            </label>
            <div className="field field-end">
              <span className="field-hint">
                {dirty ? "有未保存的改动，启动时会自动保存" : "参数已与数据库一致"}
              </span>
              <button type="button" className="btn btn-primary" onClick={handleSave} disabled={busy}>
                保存预设
              </button>
            </div>
          </div>
        </div>
      </div>

      <div className="launch-grid">
        <div className="card">
          <div className="card-head">
            <span className="card-title">
              参数
              <span className="card-hint">{engine ? engine.name : "未选择引擎"}</span>
            </span>
          </div>
          <div className="card-body">
            {engine ? (
              <ParamForm
                defs={engine.params}
                values={values}
                modelPath={model?.path ?? null}
                onChange={handleParamChange}
              />
            ) : (
              <div className="empty">选择引擎后显示参数表单。</div>
            )}
          </div>
        </div>

        <div className="stack">
          <div className="card">
            <div className="card-head">
              <span className="card-title">命令预览</span>
              <span className="card-hint">只读 · 执行时使用参数数组</span>
            </div>
            <div className="card-body">
              <div className="command-preview">
                <span className="prompt">$</span>
                {command || "（等待参数就绪）"}
              </div>
              <div className="row" style={{ marginTop: 12 }}>
                <button
                  type="button"
                  className="btn btn-primary"
                  onClick={handleStart}
                  disabled={busy || !view.canStart || !profile}
                >
                  启动
                </button>
                <button
                  type="button"
                  className="btn btn-danger"
                  onClick={handleStop}
                  disabled={busy || !view.canStop}
                >
                  停止
                </button>
                <button type="button" className="btn" onClick={handlePreflight} disabled={busy || !profile}>
                  运行预检
                </button>
              </div>
            </div>
          </div>

          <div className="card">
            <div className="card-head">
              <span className="card-title">启动前检查</span>
              <span className="card-hint">
                {preflight ? (preflight.ok ? "可以启动" : "存在阻断项") : "未运行"}
              </span>
            </div>
            <div className="card-body">
              <PreflightPanel report={preflight} />
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
