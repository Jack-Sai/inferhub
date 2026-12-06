/**
 * 复制文本到剪贴板。
 *
 * 优先走 Clipboard API；Tauri 的 WebView 在非安全上下文或权限被拒时会失败，
 * 所以保留 execCommand 回落——关于页复制数据库路径是排障动作，不能因为权限弹窗失效。
 */
export async function copyText(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    /* 权限被拒或非安全上下文，走回落 */
  }
  return fallbackCopy(text);
}

function fallbackCopy(text: string): boolean {
  try {
    const area = document.createElement("textarea");
    area.value = text;
    area.setAttribute("readonly", "");
    // 放在视口外，避免复制时页面跳动
    area.style.position = "fixed";
    area.style.top = "-1000px";
    document.body.appendChild(area);
    area.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(area);
    return ok;
  } catch {
    return false;
  }
}
