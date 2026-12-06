/**
 * 与 Rust 侧 serde 结构一一对应的类型。
 * 字段名遵循 camelCase（后端统一 `#[serde(rename_all = "camelCase")]`）。
 */

export type ParamKind = "string" | "integer" | "number" | "boolean" | "enum" | "path";
export type ParamSource = "cli" | "model";
export type PathKind = "file" | "dir";

export interface ParamDef {
  /** CLI 参数名，如 `--ctx-size` */
  key: string;
  label: string;
  kind: ParamKind;
  default: unknown;
  group: string;
  description: string | null;
  options: string[];
  min: number | null;
  max: number | null;
  step: number | null;
  pathKind: PathKind | null;
  source: ParamSource;
}

export interface Engine {
  id: number;
  name: string;
  executable: string;
  workingDir: string;
  interpreter: string | null;
  env: Record<string, string>;
  params: ParamDef[];
  createdAt: string;
}

export interface EngineDraft {
  name: string;
  executable: string;
  workingDir: string;
  interpreter: string | null;
  env: Record<string, string>;
  params: ParamDef[];
}

export interface Model {
  id: number;
  name: string;
  path: string;
  sizeBytes: number;
  format: string;
  quant: string | null;
  engineKind: string | null;
  createdAt: string;
}

export interface Profile {
  id: number;
  name: string;
  engineId: number;
  modelId: number | null;
  params: Record<string, unknown>;
  createdAt: string;
}

export interface ProfileDraft {
  name: string;
  engineId: number;
  modelId: number | null;
  params: Record<string, unknown>;
}

export type ProcessStatus =
  | { kind: "idle" }
  | { kind: "starting" }
  | { kind: "running"; pid: number; sinceMs: number }
  | { kind: "stopping"; pid: number }
  | { kind: "exited"; code: number | null; durationMs: number }
  | {
      kind: "crashed";
      code: number | null;
      oom: boolean;
      message: string;
      /** 崩溃前最后几行 stderr，前端高亮展示，避免用户翻日志找原因 */
      stderrTail: string[];
    };

export type StreamKind = "stdout" | "stderr";

export interface LogLine {
  tsMs: number;
  stream: StreamKind;
  text: string;
}

export interface GpuSample {
  name: string;
  utilizationPercent: number;
  vramUsedBytes: number;
  vramTotalBytes: number;
}

export interface HardwareSample {
  tsMs: number;
  cpuPercent: number;
  memUsedBytes: number;
  memTotalBytes: number;
  /** 无 NVIDIA 设备时为 null，相关图表自动隐藏 */
  gpu: GpuSample | null;
}

export interface ThroughputSample {
  tsMs: number;
  tokensPerSecond: number | null;
  ttftMs: number | null;
  source: string;
}

export type CheckLevel = "pass" | "warn" | "fail";

export interface CheckResult {
  id: string;
  label: string;
  level: CheckLevel;
  detail: string;
  suggestion: string | null;
}

export interface PreflightReport {
  ok: boolean;
  checks: CheckResult[];
}

export interface LaunchOutcome {
  status: ProcessStatus;
  command: string;
}

export interface LogSnapshot {
  lines: LogLine[];
  dropped: number;
}

export interface LaunchRecord {
  id: number;
  profileId: number | null;
  engineId: number | null;
  startedAt: string;
  endedAt: string | null;
  exitCode: number | null;
  status: string;
}

/** 批量导入结果：导入成功的条目 + 因已存在而跳过的数量 */
export interface BulkImportResult {
  imported: Model[];
  skipped: number;
}

/** 关于页信息。版本来自打包元数据，路径是数据库真实位置 */
export interface AppInfo {
  version: string;
  license: string;
  repository: string;
  dbPath: string;
}

export type PageKey = "resources" | "launch" | "monitor" | "settings";
