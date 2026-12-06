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

### 4.1 内置 llama.cpp 模板

「资源」页的「载入 llama.cpp 模板」写入的是一套**短参数**（llama.cpp 官方示例普遍用短名，且长名在不同版本间偶有改名）：

| 参数 | 含义 | 默认 | 备注 |
| --- | --- | --- | --- |
| `-m` | 模型路径 | — | 来源为 `model`，`path_kind = file` |
| `--host` | 监听地址 | `127.0.0.1` | 只在本机暴露，避免误开放到局域网 |
| `--port` | 端口 | `8080` | 预检按 key 以 `port` 结尾识别端口冲突 |
| `-c` | 上下文长度 | `8192` | |
| `-ngl` | GPU 卸载层数 | `99` | 预检按 `-ngl` 识别"需要 GPU" |
| `-t` | 线程数 | `8` | |
| `-b` | 批大小 | `512` | |
| `-ctk` / `-ctv` | K / V 缓存量化 | `f16` / `f16` | 枚举：`f16` / `q8_0` / `q4_0` |

拼装结果示例（也是测试里钉住的行为）：

```
llama-server.exe -m D:\models\qwen2.5-7b-q4_k_m.gguf --host 127.0.0.1 --port 8080 -c 8192 -ngl 99 -t 8 -b 512 -ctk f16 -ctv f16
```

`working_dir` 原样传给子进程，模型路径与引擎自身的相对资源（如 `*.dll`）才能按预期解析。

**刻意不内置 `-fa`（Flash Attention）**：旧版是纯开关，新版要求带值 `on|off|auto`。同一份 Schema 无法同时兼容两种语义，强行内置会让用户在升级 llama.cpp 后莫名启动失败。需要时按自己安装的版本手动加一行即可。

## 5. 进程生命周期

- 子进程句柄归 `wait` 任务独占，停止逻辑只持有 PID，避免争锁。
- 停止：请求优雅退出 → 每 80ms 检查存活 → 超过 5s 强杀整棵进程树。
- Windows 没有 POSIX 信号，`terminate_soft` 用 `taskkill /T`（请求终止树），失败再 `/F`；Unix 用 `SIGINT` 只发给子进程，不波及自身进程组。
- 应用退出（`RunEvent::ExitRequested` / `Exit`）调用 `shutdown_blocking`，同步强杀，防止显存被残留进程长期占用。
- OOM 识别：stderr 命中 `out of memory` / `failed to allocate` 等特征，退出码非 0 时标记为 `oom`，UI 给出降低上下文或卸载层数的建议。

### 5.1 崩溃诊断

非 0 退出时，光有一个退出码没有意义，用户需要知道"到底哪里错了"。

1. `spawn_reader` 在按行推送日志的同时，把 stderr 再抄一份进 `stderr_tail` 环形缓冲（容量 16 行）。
2. `spawn_waiter` 在 `child.wait()` 返回后**先等读取任务把管道读空**（上限 800ms），再取尾巴。否则进程退出可能早于管道排空，崩溃原因刚好落在那几行上就会丢。
3. `classify_crash` 在拼接后的 stderr 里匹配常见措辞，翻成人话：

| 匹配特征 | 上报原因 |
| --- | --- |
| `failed to load model` / `no such file` | 模型加载失败：检查路径、非法字符、量化格式兼容性 |
| `address already in use` / `failed to bind` | 端口被占用：换端口或先结束占用进程 |
| `unknown argument` / `invalid argument` | 参数错误：该参数不被当前版本支持 |
| `no usable GPU` / `cuda error` / `out of memory` | GPU 不可用：驱动、显存或卸载层数 |

4. `ProcessStatus::Crashed` 携带 `stderrTail`，前端 `CrashBanner` 把原文逐行高亮展示在横幅里，用户不必翻日志就能看到 `error: unable to load model from file`。

## 6. 吞吐与 TTFT 解析

`metrics.rs` 逐行扫描 stdout，只用 `regex` + `LazyLock` 编译一次：

| 目标 | 匹配 |
| --- | --- |
| 生成吞吐 | 数字 + `tok/s` / `tokens/s` / `tokens per second` / `t/s`（大小写不敏感） |
| 首 token 延迟 | `prompt eval time = 1234 ms` 及 `prompt eval time = ... ms per token, ...` |

关键取舍：`prompt eval time` 行同时含毫秒与一个"tokens per second"（那是 prefill 速度，动辄几千），若一起进生成曲线会把图表顶穿。因此该行**提前返回**，只产出 `ttft_ms`、`tokens_per_second = None`。

`128 runs ( 15.62 ms per token, 64.02 tokens per second)` 里的 `ms per token` 也不会被误当成吞吐——正则要求数字后紧跟 `tok`/`t` 单位。

## 7. 前端性能约束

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
   注意不要用「载入 llama.cpp 模板」——那份模板里 `-m` 来源是模型，未导入模型时预检会直接阻断启动。
4. 「启动」页新建预设 → 保存 → 启动。

它会每秒打印一行带 `tok/s` 的日志，每 5 行打印一次 TTFT，每 11 行打印一条 warning。可据此检查：

- 终端里的日志滚动、过滤、级别高亮；
- 吞吐曲线是否随输出变化；
- 停止按钮的收敛时间（Windows 下对 Python 进程通常走满 5 秒超时后强杀，属预期）；
- 关闭应用后是否有残留进程（任务管理器里搜 `python`）。

## 9. 已知限制

1. 仅采集 0 号 GPU，多卡场景需要扩展。
2. 「日志落盘路径」设置项尚未实现写文件，目前只保留内存环形缓冲（5000 行）。
3. 只提供浅色主题；设置里的「跟随系统」目前仍按浅色渲染，深色主题尚未实现。
4. Windows 下控制台程序的"优雅退出"能力取决于程序自身对 `taskkill` 的响应，实际多数情况会走到 5 秒后的强杀。

## 10. 视觉规范（Windows 11 浅色）

所有颜色、圆角、阴影都收在 `src/styles/app.css` 的 `:root` 令牌里，组件只引用令牌，不写裸色值。

| 令牌 | 值 | 用途 |
| --- | --- | --- |
| `--bg-app` | `#f9fafb` | 应用主背景 |
| `--bg-sidebar` | `#f3f4f6` | 侧边栏，与主背景形成轻微对比 |
| `--bg-panel` | `#ffffff` | 卡片 / 面板 / 图表容器 |
| `--bg-panel-2` | `#f9fafb` | 表头、工具条等次级面 |
| `--bg-sunken` | `#f3f4f6` | 输入框 / 下拉框底色 |
| `--border` | `#e5e7eb` | 统一描边 |
| `--divider` | `#f3f4f6` | 表格行、参数行的分隔线 |
| `--text` / `--text-dim` / `--text-faint` | `#111827` / `#4b5563` / `#9ca3af` | 主 / 次 / 弱文字，最深只到 gray-900 |
| `--accent` | `#0067c0` | 系统蓝：主按钮、选中态、聚焦环 |
| `--radius-sm` / `--radius` / `--radius-lg` | 6 / 8 / 10 px | 控件 / 小卡 / 卡片 |
| `--shadow-sm` | `0 1px 2px rgba(16,24,40,.05)` | 卡面与按钮的极轻投影 |

约定：

1. 层次靠「底色 → 白卡 → 1px 描边 → 极轻阴影」叠出来，不用粗边框与纯黑背景。
2. 输入类控件默认灰底无阴影，聚焦时底色转白 + 蓝色描边 + `0 0 0 3px` 光环（`--focus-ring`）。
3. 破坏性操作（删除 / 移除）平时是普通文字色，悬停才染红，避免一直抢夺注意力。
4. 数据配色（CPU 天蓝 / 内存薄荷 / GPU 暖橙 / 显存紫 / 吞吐玫红）定义在 CSS 令牌与
   `src/lib/palette.ts` 两处，Canvas 取不到 CSS 变量，改动需同步；图表网格线透明度 6%，
   面积填充 10%，都不与折线争视觉。
5. 交互过渡 200ms 颜色渐变 + 按下 `scale(0.96)`；`prefers-reduced-motion` 下全部关闭。

