/**
 * IPC 封装。组件只依赖这一层，测试时直接 mock 本模块而不必关心 Tauri 细节。
 */

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

import type {
  AppInfo,
  BulkImportResult,
  Engine,
  EngineDraft,
  HardwareSample,
  LaunchOutcome,
  LaunchRecord,
  LogLine,
  LogSnapshot,
  Model,
  ParamDef,
  PreflightReport,
  ProcessStatus,
  Profile,
  ProfileDraft,
  ThroughputSample,
} from "./types";

export const EVENT = {
  log: "inferhub://log",
  process: "inferhub://process",
  hardware: "inferhub://hardware",
  metrics: "inferhub://metrics",
  webui: "inferhub://webui",
} as const;

export const api = {
  listEngines: () => invoke<Engine[]>("list_engines"),
  saveEngine: (id: number | null, draft: EngineDraft) => invoke<Engine>("save_engine", { id, draft }),
  deleteEngine: (id: number) => invoke<void>("delete_engine", { id }),

  listModels: () => invoke<Model[]>("list_models"),
  importModel: (draft: { name: string; path: string; engineKind: string | null }) =>
    invoke<Model>("import_model", { draft }),
  importModelFolder: (dir: string, engineKind: string | null) =>
    invoke<BulkImportResult>("import_model_folder", { dir, engineKind }),
  deleteModel: (id: number) => invoke<void>("delete_model", { id }),

  listProfiles: () => invoke<Profile[]>("list_profiles"),
  saveProfile: (id: number | null, draft: ProfileDraft) => invoke<Profile>("save_profile", { id, draft }),
  deleteProfile: (id: number) => invoke<void>("delete_profile", { id }),

  listLaunchHistory: (limit = 20) => invoke<LaunchRecord[]>("list_launch_history", { limit }),
  getSettings: () => invoke<Record<string, string>>("get_settings"),
  setSetting: (key: string, value: string) => invoke<void>("set_setting", { key, value }),
  paramPreset: () => invoke<ParamDef[]>("param_preset"),
  basaltPreset: () => invoke<ParamDef[]>("basalt_param_preset"),

  appInfo: () => invoke<AppInfo>("app_info"),
  openExternal: (url: string) => invoke<void>("open_external", { url }),

  previewCommand: (profileId: number, params: Record<string, unknown> | null = null) =>
    invoke<string>("preview_command", { profileId, params }),
  runPreflight: (profileId: number, params: Record<string, unknown> | null = null) =>
    invoke<PreflightReport>("run_preflight", { profileId, params }),
  hardwareSnapshot: () => invoke<HardwareSample>("hardware_snapshot"),

  startProcess: (profileId: number) => invoke<LaunchOutcome>("start_process", { profileId }),
  stopProcess: () => invoke<ProcessStatus>("stop_process"),
  processStatus: () => invoke<ProcessStatus>("process_status"),

  logSnapshot: () => invoke<LogSnapshot>("log_snapshot"),
  clearLogs: () => invoke<void>("clear_logs"),
  startMonitor: () => invoke<void>("start_monitor"),
  stopMonitor: () => invoke<void>("stop_monitor"),
};

export function onLog(cb: (line: LogLine) => void): Promise<UnlistenFn> {
  return listen<LogLine>(EVENT.log, (event) => cb(event.payload));
}

export function onProcessStatus(cb: (status: ProcessStatus) => void): Promise<UnlistenFn> {
  return listen<ProcessStatus>(EVENT.process, (event) => cb(event.payload));
}

export function onHardware(cb: (sample: HardwareSample) => void): Promise<UnlistenFn> {
  return listen<HardwareSample>(EVENT.hardware, (event) => cb(event.payload));
}

export function onMetrics(cb: (sample: ThroughputSample) => void): Promise<UnlistenFn> {
  return listen<ThroughputSample>(EVENT.metrics, (event) => cb(event.payload));
}

/** WebUI 地址变化事件：`null` 表示进程结束或尚未开始监听。 */
export function onWebUi(cb: (url: string | null) => void): Promise<UnlistenFn> {
  return listen<string | null>(EVENT.webui, (event) => cb(event.payload));
}

/** 把后端抛出的错误统一转成可展示文本。 */
export function errorText(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return String(error);
}
