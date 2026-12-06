import ReactDOM from "react-dom/client";

import App from "./App";
import "./styles/app.css";
import "uplot/dist/uPlot.min.css";

// 刻意不启用 StrictMode：开发模式下 effect 会执行两次，
// 导致 Tauri 事件被重复订阅、日志出现重复行。
const container = document.getElementById("root");
if (!container) throw new Error("未找到根节点 #root");

ReactDOM.createRoot(container).render(<App />);
