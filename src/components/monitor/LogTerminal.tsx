import { useEffect, useMemo, useRef, useState } from "react";

import { api, onLog } from "../../lib/api";
import { formatClock } from "../../lib/format";
import type { LogLine } from "../../lib/types";

/** 固定行高是虚拟滚动的前提，改动需同步 .log-line 的 CSS */
const ROW_HEIGHT = 20;
const MAX_LINES = 5000;
const OVERSCAN = 8;
/** 日志批量刷新的节拍：逐行 setState 在万行/秒下会直接卡死 UI */
const FLUSH_MS = 120;

function lineClass(line: LogLine): string {
  if (line.stream === "stderr") return "log-line log-stderr";
  const lower = line.text.toLowerCase();
  if (lower.includes("error") || lower.includes("warning") || lower.includes("warn:")) {
    return "log-line log-warn";
  }
  return "log-line";
}

function highlight(text: string, keyword: string) {
  if (!keyword) return text;
  const index = text.toLowerCase().indexOf(keyword.toLowerCase());
  if (index < 0) return text;
  return (
    <>
      {text.slice(0, index)}
      <mark className="log-highlight">{text.slice(index, index + keyword.length)}</mark>
      {text.slice(index + keyword.length)}
    </>
  );
}

export function LogTerminal() {
  const [lines, setLines] = useState<LogLine[]>([]);
  const [dropped, setDropped] = useState(0);
  const [keyword, setKeyword] = useState("");
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(340);
  const [stickBottom, setStickBottom] = useState(true);

  const pending = useRef<LogLine[]>([]);
  const viewportRef = useRef<HTMLDivElement>(null);

  // 初始快照 + 事件订阅 + 批量刷新
  useEffect(() => {
    let cancelled = false;
    let off: (() => void) | null = null;

    void api
      .logSnapshot()
      .then((snapshot) => {
        if (cancelled) return;
        setLines(snapshot.lines);
        setDropped(snapshot.dropped);
      })
      .catch(() => {
        /* 首次快照失败不影响后续实时日志 */
      });

    void onLog((line) => {
      pending.current.push(line);
    }).then((unlisten) => {
      if (cancelled) unlisten();
      else off = unlisten;
    });

    const timer = window.setInterval(() => {
      if (pending.current.length === 0) return;
      const batch = pending.current;
      pending.current = [];
      setLines((prev) => {
        const merged = [...prev, ...batch];
        return merged.length > MAX_LINES ? merged.slice(merged.length - MAX_LINES) : merged;
      });
    }, FLUSH_MS);

    return () => {
      cancelled = true;
      off?.();
      window.clearInterval(timer);
    };
  }, []);

  // 视口高度变化时重新计算渲染窗口
  useEffect(() => {
    const element = viewportRef.current;
    if (!element) return;
    setViewportHeight(element.clientHeight);
    const observer = new ResizeObserver(() => setViewportHeight(element.clientHeight));
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  // 粘底时自动滚动到最新一行
  useEffect(() => {
    if (!stickBottom) return;
    const element = viewportRef.current;
    if (element) element.scrollTop = element.scrollHeight;
  }, [lines, stickBottom, keyword]);

  const filtered = useMemo(() => {
    const kw = keyword.trim().toLowerCase();
    if (!kw) return lines;
    return lines.filter((line) => line.text.toLowerCase().includes(kw));
  }, [lines, keyword]);

  const startIndex = Math.max(0, Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN);
  const endIndex = Math.min(
    filtered.length,
    Math.ceil((scrollTop + viewportHeight) / ROW_HEIGHT) + OVERSCAN,
  );
  const visible = filtered.slice(startIndex, endIndex);
  const kw = keyword.trim();

  async function clear() {
    try {
      await api.clearLogs();
      pending.current = [];
      setLines([]);
      setDropped(0);
    } catch {
      /* 清空失败无副作用，忽略 */
    }
  }

  return (
    <div>
      <div className="log-toolbar">
        <input
          className="input"
          value={keyword}
          onChange={(e) => setKeyword(e.currentTarget.value)}
          placeholder="过滤关键字…"
          aria-label="日志过滤"
        />
        <span className="card-hint">{filtered.length} 行</span>
        <div className="spacer" />
        <button type="button" className="btn btn-sm btn-ghost" onClick={clear}>
          清空
        </button>
      </div>

      <div
        className="log-viewport"
        ref={viewportRef}
        onScroll={(e) => {
          const element = e.currentTarget;
          setScrollTop(element.scrollTop);
          const atBottom = element.scrollHeight - element.scrollTop - element.clientHeight < 8;
          setStickBottom(atBottom);
        }}
      >
        {filtered.length === 0 ? (
          <div className="empty">{lines.length === 0 ? "暂无日志。启动引擎后这里会实时滚动输出。" : "没有匹配的行。"}</div>
        ) : (
          <div className="log-sizer" style={{ height: filtered.length * ROW_HEIGHT }}>
            <div className="log-window" style={{ top: startIndex * ROW_HEIGHT }}>
              {visible.map((line, index) => (
                <div className={lineClass(line)} key={startIndex + index}>
                  <span className="log-time">{formatClock(line.tsMs)}</span>
                  <span className="log-text">{highlight(line.text, kw)}</span>
                </div>
              ))}
            </div>
          </div>
        )}
      </div>

      <div className="log-foot">
        <span>共 {filtered.length} 行</span>
        {dropped > 0 ? <span>· 已省略 {dropped} 行早期日志</span> : null}
        <div className="spacer" />
        <span>{stickBottom ? "已锁定最新" : "向上翻看中（回到底部恢复跟随）"}</span>
      </div>
    </div>
  );
}
