import { api, errorText } from "../lib/api";
import { appStore } from "../lib/appState";
import { useStoreValue } from "../lib/store";
import { toast } from "../lib/toast";

/**
 * 「打开 WebUI」按钮。
 *
 * 地址由后端从引擎日志里发现（`listening on http://…`），没出现之前按钮保持禁用，
 * 避免用户点了之后浏览器打开一个还没起来的端口。
 */
export function WebUiButton() {
  const { webui } = useStoreValue(appStore);

  async function open() {
    if (!webui) return;
    try {
      await api.openExternal(webui);
    } catch (error) {
      toast(`打开 WebUI 失败：${errorText(error)}`, "error");
    }
  }

  return (
    <button
      type="button"
      className="btn"
      onClick={open}
      disabled={!webui}
      title={webui ?? "引擎打印 listening on http… 后可用"}
    >
      打开 WebUI
    </button>
  );
}
