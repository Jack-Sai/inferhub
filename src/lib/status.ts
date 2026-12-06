/**
 * 进程状态的展示映射。文案与样式类集中在一处，避免各页面口径不一致。
 */

import type { ProcessStatus } from "./types";

export type StatusTone = "idle" | "running" | "starting" | "stopping" | "crashed" | "exited";

export interface StatusView {
  tone: StatusTone;
  label: string;
  detail: string;
  /** 是否允许点"启动" */
  canStart: boolean;
  /** 是否允许点"停止" */
  canStop: boolean;
}

export function describeStatus(status: ProcessStatus): StatusView {
  switch (status.kind) {
    case "idle":
      return { tone: "idle", label: "未运行", detail: "等待启动", canStart: true, canStop: false };
    case "starting":
      return { tone: "starting", label: "启动中", detail: "正在拉起进程", canStart: false, canStop: false };
    case "running":
      return { tone: "running", label: "运行中", detail: `PID ${status.pid}`, canStart: false, canStop: true };
    case "stopping":
      return { tone: "stopping", label: "停止中", detail: `PID ${status.pid}`, canStart: false, canStop: false };
    case "exited":
      return {
        tone: "exited",
        label: "已退出",
        detail: status.code === null ? "正常结束" : `退出码 ${status.code}`,
        canStart: true,
        canStop: false,
      };
    case "crashed":
      return {
        tone: "crashed",
        label: status.oom ? "资源耗尽" : "异常退出",
        detail: status.message,
        canStart: true,
        canStop: false,
      };
  }
}
