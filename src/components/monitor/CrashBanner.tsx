import type { ProcessStatus } from "../../lib/types";

type Crashed = Extract<ProcessStatus, { kind: "crashed" }>;

/**
 * 崩溃横幅：把后端推断出的原因和 stderr 原文一起摊在用户面前。
 *
 * 单独抽成组件是为了可测——MonitorPage 依赖 uPlot 与采样流，不好在 jsdom 里
 * 直接跑；而"崩溃了该怎么提示用户"恰恰是最需要回归保护的一段。
 */
export function CrashBanner({ status, onAdjust }: { status: Crashed; onAdjust: () => void }) {
  const hasStderr = status.stderrTail.length > 0;

  return (
    <div className="card crash-banner" role="alert">
      <div className="card-body crash-body">
        <span className="badge badge-fail">{status.oom ? "资源耗尽" : "异常退出"}</span>
        <div className="crash-main">
          <div className="crash-title">
            <span>{status.message}</span>
            {status.code !== null ? <span className="crash-code">退出码 {status.code}</span> : null}
          </div>

          {hasStderr ? (
            <div className="crash-stderr" aria-label="引擎 stderr 尾部">
              {status.stderrTail.map((line, index) => (
                <div className="crash-stderr-line" key={`${index}-${line}`}>
                  {line}
                </div>
              ))}
            </div>
          ) : null}

          <div className="crash-note">
            {hasStderr
              ? `以上为引擎 stderr 最后 ${status.stderrTail.length} 行，完整输出见下方日志。`
              : "未捕获到 stderr 输出，完整信息见下方日志。"}
          </div>
        </div>
        <button type="button" className="btn btn-sm" onClick={onAdjust}>
          调整参数
        </button>
      </div>
    </div>
  );
}
