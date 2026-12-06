/**
 * 应用级状态与数据动作。
 *
 * 只放"跨页面共享"的数据：资源列表、当前进程状态、设置。日志与高频采样数据
 * 留在各自组件内部，避免每秒多次触发整棵树重渲染。
 */

import { api, errorText } from "./api";
import { createStore } from "./store";
import { toast } from "./toast";
import type { Engine, Model, PageKey, PreflightReport, ProcessStatus, Profile } from "./types";

export interface AppState {
  page: PageKey;
  engines: Engine[];
  models: Model[];
  profiles: Profile[];
  settings: Record<string, string>;
  status: ProcessStatus;
  /** 从引擎日志发现的 WebUI 地址；null 表示尚未监听或进程已结束 */
  webui: string | null;
  /** 首屏数据是否已就绪 */
  ready: boolean;
  /** 当前选中用于启动的预设 */
  activeProfileId: number | null;
  preflight: PreflightReport | null;
}

export const appStore = createStore<AppState>({
  page: "resources",
  engines: [],
  models: [],
  profiles: [],
  settings: {},
  status: { kind: "idle" },
  webui: null,
  ready: false,
  activeProfileId: null,
  preflight: null,
});

function patch(partial: Partial<AppState>): void {
  appStore.set((state) => ({ ...state, ...partial }));
}

export const actions = {
  setPage(page: PageKey): void {
    patch({ page });
  },

  setStatus(status: ProcessStatus): void {
    // 进程结束后 WebUI 一定不可用；后端也会推 WebUi(None)，这里兜住事件顺序
    const ended = status.kind === "idle" || status.kind === "exited" || status.kind === "crashed";
    patch(ended ? { status, webui: null } : { status });
  },

  setWebUi(url: string | null): void {
    patch({ webui: url });
  },

  setActiveProfile(id: number | null): void {
    patch({ activeProfileId: id, preflight: null });
  },

  setPreflight(report: PreflightReport | null): void {
    patch({ preflight: report });
  },

  async refreshEngines(): Promise<void> {
    try {
      patch({ engines: await api.listEngines() });
    } catch (error) {
      toast(`读取引擎列表失败：${errorText(error)}`, "error");
    }
  },

  async refreshModels(): Promise<void> {
    try {
      patch({ models: await api.listModels() });
    } catch (error) {
      toast(`读取模型列表失败：${errorText(error)}`, "error");
    }
  },

  async refreshProfiles(): Promise<void> {
    try {
      const profiles = await api.listProfiles();
      const { activeProfileId } = appStore.get();
      const stillExists = profiles.some((p) => p.id === activeProfileId);
      patch({ profiles, activeProfileId: stillExists ? activeProfileId : (profiles[0]?.id ?? null) });
    } catch (error) {
      toast(`读取预设失败：${errorText(error)}`, "error");
    }
  },

  async refreshSettings(): Promise<void> {
    try {
      patch({ settings: await api.getSettings() });
    } catch (error) {
      toast(`读取设置失败：${errorText(error)}`, "error");
    }
  },

  async bootstrap(): Promise<void> {
    try {
      const [engines, models, profiles, settings, status] = await Promise.all([
        api.listEngines(),
        api.listModels(),
        api.listProfiles(),
        api.getSettings(),
        api.processStatus(),
      ]);
      patch({
        engines,
        models,
        profiles,
        settings,
        status,
        ready: true,
        activeProfileId: profiles[0]?.id ?? null,
      });
    } catch (error) {
      patch({ ready: true });
      toast(`初始化失败：${errorText(error)}`, "error");
    }
  },
};
