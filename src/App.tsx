import { useEffect } from "react";

import { Sidebar, TopBar } from "./components/Layout";
import { ToastStack } from "./components/ToastStack";
import { api, errorText, onHardware, onMetrics, onProcessStatus, onWebUi } from "./lib/api";
import { actions, appStore } from "./lib/appState";
import { latestSampleStore, latestThroughputStore } from "./lib/live";
import { useStoreValue } from "./lib/store";
import { toast } from "./lib/toast";
import LaunchPage from "./pages/LaunchPage";
import MonitorPage from "./pages/MonitorPage";
import ResourcesPage from "./pages/ResourcesPage";
import SettingsPage from "./pages/SettingsPage";

export default function App() {
  const { page } = useStoreValue(appStore);

  useEffect(() => {
    let disposed = false;
    const unlisteners: Array<() => void> = [];

    void (async () => {
      await actions.bootstrap();
      if (disposed) return;
      try {
        unlisteners.push(await onProcessStatus(actions.setStatus));
        unlisteners.push(await onHardware((sample) => latestSampleStore.set(sample)));
        unlisteners.push(await onMetrics((sample) => latestThroughputStore.set(sample)));
        // WebUI 地址出现/消失都只发生一两次，放进全局状态而不另开 store
        unlisteners.push(await onWebUi(actions.setWebUi));
        // 顶栏需要全局资源概览，所以采样常驻（1Hz，开销可忽略）
        await api.startMonitor();
      } catch (error) {
        if (!disposed) toast(`监听实时数据失败：${errorText(error)}`, "error");
      }
    })();

    return () => {
      disposed = true;
      for (const off of unlisteners) off();
    };
  }, []);

  return (
    <div className="shell">
      <Sidebar page={page} onSelect={actions.setPage} />
      <div className="workspace">
        <TopBar />
        <main className="content">
          {page === "resources" ? <ResourcesPage /> : null}
          {page === "launch" ? <LaunchPage /> : null}
          {page === "monitor" ? <MonitorPage /> : null}
          {page === "settings" ? <SettingsPage /> : null}
        </main>
      </div>
      <ToastStack />
    </div>
  );
}
