import { effectiveValue, groupParams } from "../../lib/paramGroups";
import { pickDirectory, pickModelFile } from "../../lib/dialog";
import { toast } from "../../lib/toast";
import type { ParamDef, PathKind } from "../../lib/types";

interface ControlProps {
  def: ParamDef;
  value: unknown;
  /** 当前预设选中的模型路径，用于"来源为模型"的参数行 */
  modelPath: string | null;
  onChange: (key: string, value: unknown) => void;
}

function NumberControl({ def, value, onChange }: Omit<ControlProps, "modelPath">) {
  const step = def.step ?? (def.kind === "integer" ? 1 : 0.1);
  const numeric = typeof value === "number" ? value : Number(value);
  const safe = Number.isFinite(numeric) ? numeric : 0;
  const hasRange = def.min !== null && def.max !== null;

  function commit(raw: string) {
    const parsed = Number(raw);
    if (!Number.isFinite(parsed)) return;
    onChange(def.key, def.kind === "integer" ? Math.round(parsed) : parsed);
  }

  const numberInput = (
    <input
      className="input"
      type="number"
      step={step}
      min={def.min ?? undefined}
      max={def.max ?? undefined}
      value={safe}
      onChange={(e) => commit(e.currentTarget.value)}
      aria-label={def.label}
    />
  );

  if (!hasRange) return numberInput;

  return (
    <div className="slider-row">
      <input
        type="range"
        min={def.min ?? 0}
        max={def.max ?? 100}
        step={step}
        value={safe}
        onChange={(e) => commit(e.currentTarget.value)}
        aria-label={`${def.label} 滑块`}
      />
      {numberInput}
    </div>
  );
}

function PathControl({ def, value, onChange }: Omit<ControlProps, "modelPath">) {
  async function browse() {
    try {
      const picked =
        (def.pathKind as PathKind | null) === "dir" ? await pickDirectory(`选择${def.label}`) : await pickModelFile(`选择${def.label}`);
      if (picked) onChange(def.key, picked);
    } catch (error) {
      toast(`选择路径失败：${String(error)}`, "error");
    }
  }

  return (
    <div className="input-with-btn">
      <input
        className="input mono"
        value={String(value ?? "")}
        onChange={(e) => onChange(def.key, e.currentTarget.value)}
        aria-label={def.label}
      />
      <button type="button" className="btn btn-sm" onClick={browse}>
        选择
      </button>
    </div>
  );
}

function ParamControl({ def, value, modelPath, onChange }: ControlProps) {
  if (def.source === "model") {
    return (
      <div className="mono" style={{ color: "var(--text-dim)", fontSize: 11.5, wordBreak: "break-all" }}>
        {modelPath ?? "未选择模型"}
      </div>
    );
  }

  switch (def.kind) {
    case "boolean":
      return (
        <button
          type="button"
          role="switch"
          aria-checked={value === true}
          aria-label={def.label}
          className="switch"
          onClick={() => onChange(def.key, value !== true)}
        />
      );
    case "enum":
      return (
        <select
          className="select"
          value={String(value ?? "")}
          onChange={(e) => onChange(def.key, e.currentTarget.value)}
          aria-label={def.label}
        >
          {def.options.map((option) => (
            <option key={option} value={option}>
              {option}
            </option>
          ))}
        </select>
      );
    case "integer":
    case "number":
      return <NumberControl def={def} value={value} onChange={onChange} />;
    case "path":
      return <PathControl def={def} value={value} onChange={onChange} />;
    default:
      return (
        <input
          className="input"
          value={String(value ?? "")}
          onChange={(e) => onChange(def.key, e.currentTarget.value)}
          aria-label={def.label}
        />
      );
  }
}

interface FormProps {
  defs: ParamDef[];
  values: Record<string, unknown>;
  modelPath: string | null;
  onChange: (key: string, value: unknown) => void;
}

export function ParamForm({ defs, values, modelPath, onChange }: FormProps) {
  if (defs.length === 0) {
    return (
      <div className="empty">
        该引擎还没有参数 Schema。到「资源」页编辑引擎，或先「载入 llama.cpp 模板」。
      </div>
    );
  }

  const groups = groupParams(defs);

  return (
    <div className="param-groups">
      {groups.map((group) => (
        <section className="param-group" key={group.name}>
          <header className="param-group-head">
            <span>{group.name}</span>
            <span style={{ fontWeight: 400 }}>{group.defs.length} 项</span>
          </header>
          {group.defs.map((def) => (
            <div className="param-row" key={def.key}>
              <div className="param-meta">
                <div className="param-label">
                  {def.label}
                  <code className="param-key">{def.key}</code>
                </div>
                {def.description ? <div className="param-desc">{def.description}</div> : null}
              </div>
              <ParamControl def={def} value={effectiveValue(def, values)} modelPath={modelPath} onChange={onChange} />
            </div>
          ))}
        </section>
      ))}
    </div>
  );
}
