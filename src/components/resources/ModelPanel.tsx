import { useState } from "react";

import { api, errorText } from "../../lib/api";
import { actions, appStore } from "../../lib/appState";
import { pickDirectory, pickModelFile } from "../../lib/dialog";
import { formatBytes } from "../../lib/format";
import { useStoreValue } from "../../lib/store";
import { toast } from "../../lib/toast";

export function ModelPanel() {
  const { models } = useStoreValue(appStore);
  const [engineKind, setEngineKind] = useState("");
  const [busy, setBusy] = useState(false);

  async function importOne() {
    setBusy(true);
    try {
      const path = await pickModelFile();
      if (!path) return;
      const model = await api.importModel({
        name: "",
        path,
        engineKind: engineKind.trim() ? engineKind.trim() : null,
      });
      // 元数据以文件系统为准，这里回显出来让用户确认
      toast(`已导入 ${model.name}（${model.format.toUpperCase()}${model.quant ? ` · ${model.quant}` : ""}）`);
      await actions.refreshModels();
    } catch (error) {
      toast(errorText(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function importFolder() {
    setBusy(true);
    try {
      const dir = await pickDirectory("选择包含 .gguf 的文件夹");
      if (!dir) return;
      const result = await api.importModelFolder(dir, engineKind.trim() ? engineKind.trim() : null);
      if (result.imported.length === 0) {
        toast(
          result.skipped > 0 ? `目录里的 ${result.skipped} 个模型都已导入过` : "该目录及其子目录没有找到 .gguf 文件",
          "warn",
        );
      } else {
        const extra = result.skipped > 0 ? `，跳过 ${result.skipped} 个已存在` : "";
        toast(`已导入 ${result.imported.length} 个模型${extra}`);
      }
      await actions.refreshModels();
    } catch (error) {
      toast(errorText(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function remove(id: number, name: string) {
    if (!window.confirm(`确定移除模型「${name}」？只删除登记信息，不会动磁盘上的文件。`)) return;
    try {
      await api.deleteModel(id);
      await Promise.all([actions.refreshModels(), actions.refreshProfiles()]);
      toast("模型已移除");
    } catch (error) {
      toast(errorText(error), "error");
    }
  }

  return (
    <div className="card">
      <div className="card-head">
        <span className="card-title">
          模型 <span className="card-hint">{models.length} 个</span>
        </span>
        <div className="row">
          <input
            className="input"
            style={{ height: 28, width: 132 }}
            value={engineKind}
            onChange={(e) => setEngineKind(e.currentTarget.value)}
            placeholder="引擎标签"
            aria-label="导入时的引擎标签"
          />
          <button type="button" className="btn btn-sm" onClick={importOne} disabled={busy}>
            {busy ? "导入中…" : "导入模型"}
          </button>
          <button
            type="button"
            className="btn btn-sm"
            onClick={importFolder}
            disabled={busy}
            title="递归扫描所选目录下的 .gguf，自动合并分片并整批入库"
          >
            导入文件夹
          </button>
        </div>
      </div>
      <div className="card-body flush">
        {models.length === 0 ? (
          <div className="empty">
            还没有导入模型。点击右上角「导入模型」选择本地 GGUF / safetensors / .basalt 文件，或用「导入文件夹」批量扫描。
          </div>
        ) : (
          <table className="table">
            <thead>
              <tr>
                <th>名称</th>
                <th>格式</th>
                <th>量化</th>
                <th>大小</th>
                <th>标签</th>
                <th style={{ width: 64 }}>操作</th>
              </tr>
            </thead>
            <tbody>
              {models.map((model) => (
                <tr key={model.id}>
                  <td>
                    <div className="ellipsis" title={model.path}>
                      {model.name}
                    </div>
                    <div className="mono ellipsis" style={{ color: "var(--text-faint)" }} title={model.path}>
                      {model.path}
                    </div>
                  </td>
                  <td>
                    <span className="badge badge-muted">{model.format.toUpperCase()}</span>
                  </td>
                  <td>{model.quant ? <span className="badge badge-accent">{model.quant}</span> : "—"}</td>
                  <td className="mono">{formatBytes(model.sizeBytes)}</td>
                  <td>{model.engineKind ?? "—"}</td>
                  <td>
                    <button
                      type="button"
                      className="btn btn-sm btn-danger"
                      onClick={() => remove(model.id, model.name)}
                    >
                      移除
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>
    </div>
  );
}
