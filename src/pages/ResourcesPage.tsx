import { useState } from "react";

import { EngineEditor } from "../components/resources/EngineEditor";
import { ModelPanel } from "../components/resources/ModelPanel";
import { api, errorText } from "../lib/api";
import { actions, appStore } from "../lib/appState";
import { useStoreValue } from "../lib/store";
import { toast } from "../lib/toast";
import type { Engine } from "../lib/types";

export default function ResourcesPage() {
  const { engines, profiles } = useStoreValue(appStore);
  const [editing, setEditing] = useState<{ engine: Engine | null } | null>(null);

  async function remove(engine: Engine) {
    const related = profiles.filter((p) => p.engineId === engine.id).length;
    const extra = related > 0 ? `\n关联的 ${related} 个启动预设也会被删除。` : "";
    if (!window.confirm(`确定删除引擎「${engine.name}」？${extra}`)) return;
    try {
      await api.deleteEngine(engine.id);
      await Promise.all([actions.refreshEngines(), actions.refreshProfiles()]);
      toast("引擎已删除");
    } catch (error) {
      toast(errorText(error), "error");
    }
  }

  return (
    <div className="stack">
      <div className="page-head">
        <div>
          <h1 className="page-title">资源管理</h1>
          <p className="page-desc">登记本地引擎与模型文件。InferHub 只做登记与调度，不下载、不转换任何模型。</p>
        </div>
        <div className="page-actions">
          <button type="button" className="btn btn-primary" onClick={() => setEditing({ engine: null })}>
            添加引擎
          </button>
        </div>
      </div>

      {editing ? (
        <EngineEditor
          engine={editing.engine}
          onSaved={() => setEditing(null)}
          onCancel={() => setEditing(null)}
        />
      ) : null}

      <div className="card">
        <div className="card-head">
          <span className="card-title">
            引擎 <span className="card-hint">{engines.length} 个</span>
          </span>
          <span className="card-hint">可执行文件 + 工作目录 + 参数 Schema</span>
        </div>
        <div className="card-body flush">
          {engines.length === 0 ? (
            <div className="empty">还没有登记引擎。点击「添加引擎」，选择 llama.cpp 等引擎的可执行文件。</div>
          ) : (
            <table className="table">
              <thead>
                <tr>
                  <th>名称</th>
                  <th>可执行文件</th>
                  <th>工作目录</th>
                  <th>参数</th>
                  <th style={{ width: 130 }}>操作</th>
                </tr>
              </thead>
              <tbody>
                {engines.map((engine) => (
                  <tr key={engine.id}>
                    <td>
                      <div>{engine.name}</div>
                      {engine.interpreter ? (
                        <div className="mono" style={{ color: "var(--text-faint)" }}>
                          解释器 {engine.interpreter}
                        </div>
                      ) : null}
                    </td>
                    <td className="mono ellipsis" title={engine.executable}>
                      {engine.executable}
                    </td>
                    <td className="mono ellipsis" title={engine.workingDir}>
                      {engine.workingDir}
                    </td>
                    <td>{engine.params.length} 项</td>
                    <td>
                      <div className="row">
                        <button
                          type="button"
                          className="btn btn-sm"
                          onClick={() => setEditing({ engine })}
                        >
                          编辑
                        </button>
                        <button type="button" className="btn btn-sm btn-danger" onClick={() => remove(engine)}>
                          删除
                        </button>
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      </div>

      <ModelPanel />
    </div>
  );
}
