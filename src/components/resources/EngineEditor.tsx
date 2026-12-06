import { useState } from "react";

import { api, errorText } from "../../lib/api";
import { actions } from "../../lib/appState";
import { pickDirectory, pickExecutable } from "../../lib/dialog";
import { formatEnv, parseEnv } from "../../lib/env";
import { toast } from "../../lib/toast";
import type { Engine, EngineDraft, ParamDef } from "../../lib/types";

interface Props {
  /** null 表示新建 */
  engine: Engine | null;
  onSaved: () => void;
  onCancel: () => void;
}

export function EngineEditor({ engine, onSaved, onCancel }: Props) {
  const [name, setName] = useState(engine?.name ?? "");
  const [executable, setExecutable] = useState(engine?.executable ?? "");
  const [workingDir, setWorkingDir] = useState(engine?.workingDir ?? "");
  const [interpreter, setInterpreter] = useState(engine?.interpreter ?? "");
  const [envText, setEnvText] = useState(() => formatEnv(engine?.env ?? {}));
  const [schemaText, setSchemaText] = useState(() => JSON.stringify(engine?.params ?? [], null, 2));
  const [schemaError, setSchemaError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  async function chooseExecutable() {
    try {
      const picked = await pickExecutable();
      if (picked) setExecutable(picked);
    } catch (error) {
      toast(`选择文件失败：${errorText(error)}`, "error");
    }
  }

  async function chooseWorkingDir() {
    try {
      const picked = await pickDirectory("选择引擎工作目录");
      if (picked) setWorkingDir(picked);
    } catch (error) {
      toast(`选择目录失败：${errorText(error)}`, "error");
    }
  }

  async function loadPreset() {
    try {
      const preset = await api.paramPreset();
      setSchemaText(JSON.stringify(preset, null, 2));
      setSchemaError(null);
    } catch (error) {
      toast(`载入模板失败：${errorText(error)}`, "error");
    }
  }

  async function save() {
    let params: ParamDef[];
    try {
      const parsed: unknown = JSON.parse(schemaText);
      if (!Array.isArray(parsed)) throw new Error("schema 必须是数组");
      params = parsed as ParamDef[];
    } catch {
      setSchemaError("参数 Schema 不是合法的 JSON 数组，请检查括号与逗号");
      return;
    }
    setSchemaError(null);

    setSaving(true);
    try {
      const draft: EngineDraft = {
        name,
        executable,
        workingDir,
        interpreter: interpreter.trim() ? interpreter.trim() : null,
        env: parseEnv(envText),
        params,
      };
      await api.saveEngine(engine?.id ?? null, draft);
      toast(engine ? "引擎配置已更新" : "引擎已添加");
      await actions.refreshEngines();
      onSaved();
    } catch (error) {
      toast(errorText(error), "error");
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="card">
      <div className="card-head">
        <span className="card-title">{engine ? `编辑引擎 · ${engine.name}` : "添加引擎"}</span>
        <span className="card-hint">工作目录为必填项：引擎常按相对路径查找资源</span>
      </div>
      <div className="card-body stack">
        <div className="form-grid">
          <label className="field">
            <span className="field-label">引擎名称</span>
            <input
              className="input"
              value={name}
              onChange={(e) => setName(e.currentTarget.value)}
              placeholder="如 llama.cpp"
            />
          </label>

          <label className="field">
            <span className="field-label">解释器（可选）</span>
            <input
              className="input mono"
              value={interpreter}
              onChange={(e) => setInterpreter(e.currentTarget.value)}
              placeholder="python / node，不填则直接执行引擎"
            />
          </label>

          <div className="field span-2">
            <span className="field-label">可执行文件</span>
            <div className="input-with-btn">
              <input
                className="input mono"
                value={executable}
                onChange={(e) => setExecutable(e.currentTarget.value)}
                placeholder="C:\\engines\\llama-server.exe"
              />
              <button type="button" className="btn" onClick={chooseExecutable}>
                选择
              </button>
            </div>
          </div>

          <div className="field span-2">
            <span className="field-label">工作目录</span>
            <div className="input-with-btn">
              <input
                className="input mono"
                value={workingDir}
                onChange={(e) => setWorkingDir(e.currentTarget.value)}
                placeholder="引擎所在目录"
              />
              <button type="button" className="btn" onClick={chooseWorkingDir}>
                选择
              </button>
            </div>
          </div>

          <label className="field span-2">
            <span className="field-label">
              环境变量
              <span className="field-hint">每行一个 KEY=VALUE，仅对该子进程生效</span>
            </span>
            <textarea
              className="textarea mono"
              rows={3}
              value={envText}
              onChange={(e) => setEnvText(e.currentTarget.value)}
              placeholder="CUDA_VISIBLE_DEVICES=0"
            />
          </label>

          <div className="field span-2">
            <span className="field-label">
              参数 Schema (JSON)
              <span className="field-hint">描述 CLI 参数的类型、默认值与分组</span>
            </span>
            <textarea
              className="textarea mono"
              rows={10}
              value={schemaText}
              onChange={(e) => {
                setSchemaText(e.currentTarget.value);
                setSchemaError(null);
              }}
            />
            {schemaError ? <span className="check-suggestion">{schemaError}</span> : null}
          </div>
        </div>

        <div className="row">
          <button type="button" className="btn" onClick={loadPreset}>
            载入 llama.cpp 模板
          </button>
          <div className="spacer" />
          <button type="button" className="btn btn-ghost" onClick={onCancel} disabled={saving}>
            取消
          </button>
          <button type="button" className="btn btn-primary" onClick={save} disabled={saving}>
            {saving ? "保存中…" : "保存"}
          </button>
        </div>
      </div>
    </div>
  );
}
