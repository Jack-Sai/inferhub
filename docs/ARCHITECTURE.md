# InferHub 架构说明

本文记录代码结构、模块边界与关键技术取舍。改动 Schema、命令契约或进程语义时必须同步更新。

## 1. 分层

```
┌─────────────────────────────────────────────┐
│ 前端 (React)                                 │
│  pages / components ── lib/api.ts (IPC 封装) │
└───────────────────┬─────────────────────────┘
                    │ invoke / listen
┌───────────────────▼─────────────────────────┐
│ Tauri 命令层  commands.rs                    │
│  编排：读库 → 构建命令 → 预检 → 拉起进程      │
└───────────────────┬─────────────────────────┘
        ┌───────────┼────────────┬────────────┐
        ▼           ▼            ▼            ▼
    domain/       db/        process/     monitor/
  纯逻辑可测   SQLite+WAL   tokio 子进程  sysinfo+NVML
                                │
                          metrics.rs（正则解析）
                          preflight.rs（启动前检查）
```

约束：`domain/`、`metrics.rs`、`preflight.rs` 不依赖 Tauri，可脱离应用单测；`process/`、`monitor/` 只依赖注入的回调，不直接持有 `AppHandle`。跨层回调必须是 `Fn + Send + Sync`，才能跨 `.await` 与线程边界。

## 2. 事件契约

后端通过 `app.emit` 推送，前端用 `@tauri-apps/api/event` 订阅。事件名统一 `inferhub://` 前缀。

| 事件 | payload | 频率 |
| --- | --- | --- |
| `inferhub://log` | `{ tsMs, stream: "stdout"｜"stderr", text }` | 按行（受缓冲上限约束） |
| `inferhub://process` | `ProcessStatus`（`kind` 标签联合） | 状态变化时 |
| `inferhub://hardware` | `{ tsMs, cpuPercent, memUsedBytes, memTotalBytes, gpu }` | 1Hz |
| `inferhub://metrics` | `{ tsMs, tokensPerSecond, ttftMs, source }` | 命中日志行时 |

关于 PRD 提到的 WebSocket / SSE：在 Tauri 桌面端，IPC 事件通道本身就是服务端推送模型，不存在 HTTP 轮询，因此用它替代 SSE，无需额外起本地 WebSocket 服务（少一个端口、少一层故障面）。

## 3. 数据模型

| 表 | 作用 | 关键约束 |
| --- | --- | --- |
| `engines` | 引擎登记 | `name` 唯一；`working_dir` 非空；参数 Schema 存 JSON |
| `models` | 模型登记 | `path` 唯一；大小与量化类型导入时从文件系统读取 |
| `profiles` | 启动预设 | 关联 `engines`（级联删除）、`models`（置空） |
| `app_settings` | 偏好键值 | `key` 主键，`ON CONFLICT` 覆盖 |
| `launch_history` | 启动记录 | 启动时插入 `running`，结束时回填退出码 |

迁移用 `PRAGMA user_version` 递增，整段 SQL 包在事务里执行。连接启用 `journal_mode=WAL`、`foreign_keys=ON`、`busy_timeout=5000`。

## 4. 命令行构建

`domain/command.rs` 是唯一权威：

1. 有解释器时 `program = interpreter`，引擎脚本作为首个参数；否则 `program = executable`。
2. 按 Schema **声明顺序**遍历参数，保证每次预览一致。
3. 布尔值 `true` 只输出开关名，`false` 完全不输出；空串 / `null` 跳过。
4. 来源为 `model` 的参数由所选模型路径填充，未选模型时跳过而非拼空值。
5. 产出 `CommandSpec { program, args: Vec<String>, ... }`，执行时只走数组；字符串形态仅在 `preview()` 里做引号处理，供人看。

安全边界：任何用户输入都只能落在单个 `args` 元素内部，不会变成新的 token。

## 5. 进程生命周期

- 子进程句柄归 `wait` 任务独占，停止逻辑只持有 PID，避免争锁。
- 停止：请求优雅退出 → 每 80ms 检查存活 → 超过 5s 强杀整棵进程树。
- Windows 没有 POSIX 信号，`terminate_soft` 用 `taskkill /T`（请求终止树），失败再 `/F`；Unix 用 `SIGINT` 只发给子进程，不波及自身进程组。
- 应用退出（`RunEvent::ExitRequested` / `Exit`）调用 `shutdown_blocking`，同步强杀，防止显存被残留进程长期占用。
- OOM 识别：stderr 命中 `out of memory` / `failed to allocate` 等特征，退出码非 0 时标记为 `oom`，UI 给出降低上下文或卸载层数的建议。

## 6. 前端性能约束

| 风险 | 处理 |
| --- | --- |
| 日志万行/秒 | 事件先进 ref 队列，120ms 批量刷入 state；列表固定行高 + 只渲染可视窗口 |
| 1Hz 采样导致整树重渲染 | 采样写入独立 `latestSampleStore`，只有顶栏与监控页订阅 |
| 图表重建 | uPlot 只创建一次，后续 `setData`；序列数量固定，缺数据用 `null` 断线 |
| 选择器返回新对象 | store 只提供整体订阅，不给 selector，规避 `Object.is` 恒不等的无限渲染 |

## 7. 平台差异与降级

| 能力 | 缺失时的行为 |
| --- | --- |
| NVML / NVIDIA 设备 | `gpu = null`，GPU 图表与指标显示"未检测到"，其余功能正常 |
| sysinfo 初始化失败 | 采样返回 0 值，监控降级但可用 |
| 解释器路径 | 裸命令名按 `PATH` + `PATHEXT` 解析，失败在预检阶段阻断并给建议 |

## 8. 端到端手工验证

不装真引擎也能验证全链路。仓库自带假引擎 `scripts/mock-engine.py`：

1. 启动 `pnpm tauri dev`。
2. 「资源」页添加引擎：
   - 名称随意（如 `mock`）；
   - **可执行文件**选 `scripts/mock-engine.py`；
   - **解释器**填 `python`（或 python 的绝对路径）；
   - **工作目录**选仓库的 `scripts` 目录。
3. 把参数 Schema 换成 `scripts/mock-engine.schema.json` 的内容。
   注意不要用「载入 llama.cpp 模板」——那份模板里 `--model` 来源是模型，未导入模型时预检会直接阻断启动。
4. 「启动」页新建预设 → 保存 → 启动。

它会每秒打印一行带 `tok/s` 的日志，每 5 行打印一次 TTFT，每 11 行打印一条 warning。可据此检查：

- 终端里的日志滚动、过滤、级别高亮；
- 吞吐曲线是否随输出变化；
- 停止按钮的收敛时间（Windows 下对 Python 进程通常走满 5 秒超时后强杀，属预期）；
- 关闭应用后是否有残留进程（任务管理器里搜 `python`）。

## 9. 已知限制

1. 仅采集 0 号 GPU，多卡场景需要扩展。
2. 「日志落盘路径」设置项尚未实现写文件，目前只保留内存环形缓冲（5000 行）。
3. 主题设置只存偏好，尚未实现浅色主题样式。
4. Windows 下控制台程序的"优雅退出"能力取决于程序自身对 `taskkill` 的响应，实际多数情况会走到 5 秒后的强杀。
