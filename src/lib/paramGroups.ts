/**
 * 参数 Schema 的分组与取值逻辑。
 *
 * 与后端 `ParamDef::effective` 保持同样的语义：空串/null 视为未设置，回落到默认值。
 * 这里只服务于"预览"和"表单回填"，最终命令仍以 Rust 侧构建结果为准。
 */

import type { ParamDef } from "./types";

export interface ParamGroup {
  name: string;
  defs: ParamDef[];
}

const FALLBACK_GROUP = "其他";

/** 按 Schema 声明顺序分组，组序也按首次出现顺序，保证界面稳定。 */
export function groupParams(defs: ParamDef[]): ParamGroup[] {
  const order: string[] = [];
  const buckets = new Map<string, ParamDef[]>();
  for (const def of defs) {
    const name = def.group?.trim() || FALLBACK_GROUP;
    let bucket = buckets.get(name);
    if (!bucket) {
      bucket = [];
      buckets.set(name, bucket);
      order.push(name);
    }
    bucket.push(def);
  }
  return order.map((name) => ({ name, defs: buckets.get(name) ?? [] }));
}

function isBlank(value: unknown): boolean {
  if (value === null || value === undefined) return true;
  return typeof value === "string" && value.trim() === "";
}

/** 用户值优先，空值回落到默认值。 */
export function effectiveValue(def: ParamDef, values: Record<string, unknown>): unknown {
  const raw = values[def.key];
  if (!isBlank(raw)) return raw;
  return isBlank(def.default) ? null : def.default;
}

/** 新建预设时的初始参数集合。来源为模型的参数不预填，交给模型选择。 */
export function defaultValues(defs: ParamDef[]): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const def of defs) {
    if (def.source === "model") continue;
    if (!isBlank(def.default)) out[def.key] = def.default;
  }
  return out;
}

/** 找出承接模型路径的参数，UI 用它提示"模型将注入到哪个参数"。 */
export function modelParamKeys(defs: ParamDef[]): string[] {
  return defs.filter((d) => d.source === "model").map((d) => d.key);
}

/**
 * 是否为 Basalt 引擎的 Schema。
 *
 * 与 Rust 侧 `params::is_basalt` 保持同一判据：靠模板独有的参数识别，
 * 而不是再加一个引擎类型字段。
 */
export function isBasaltSchema(defs: ParamDef[]): boolean {
  return defs.some((d) => d.key === "--mmap-experts" || d.key === "--drafter");
}
