import type { CheckLevel, PreflightReport } from "../../lib/types";

const LEVEL_TEXT: Record<CheckLevel, string> = { pass: "通过", warn: "警告", fail: "阻断" };
const LEVEL_CLASS: Record<CheckLevel, string> = {
  pass: "badge badge-ok",
  warn: "badge badge-warn",
  fail: "badge badge-fail",
};

export function PreflightPanel({ report }: { report: PreflightReport | null }) {
  if (!report) {
    return <div className="empty">尚未运行预检。启动前会自动检查端口、依赖与资源余量。</div>;
  }

  return (
    <div className="check-list">
      {report.checks.map((check) => (
        <div className="check-item" key={check.id}>
          <span className={LEVEL_CLASS[check.level]}>{LEVEL_TEXT[check.level]}</span>
          <div className="check-body">
            <div className="check-label">{check.label}</div>
            <div className="check-detail">{check.detail}</div>
            {check.suggestion ? <div className="check-suggestion">建议：{check.suggestion}</div> : null}
          </div>
        </div>
      ))}
    </div>
  );
}
