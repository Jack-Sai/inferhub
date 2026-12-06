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
| `inferhub://webui` | `string \| null`（WebUI 地址） | 地址出现/消失时，仅变化才推 |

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

### 3.1 模型批量导入

「导入文件夹」递归扫描所选目录（深度上限 12，避免误选盘符根扫穿磁盘），只收 `.gguf`：

1. **分片合并**：`xxx-00001-of-00003.gguf` 这类分片按「同目录 + 去掉分片后缀的名字」归为一组，只登记一条，`path` 指向第 1 片（引擎按它自动加载其余分片），`size_bytes` 取各片之和——否则模型库里会出现三个体积只有 1/3 的假模型。
2. **整批一个事务**：几千个文件只刷一次盘；中途失败不会留下半套登记。
3. **重复导入幂等**：`path` 上有 UNIQUE 约束，用 `INSERT OR IGNORE` 把"已存在"变成可统计的 `skipped`，而不是让整批因为一条重复而回滚。
4. 名称、大小、量化类型全部取自文件系统与文件名，不信用户输入。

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
| `--jinja` | 使用模型自带对话模板 | 开 | 工具调用依赖它 |
| `--mmap` | 内存映射加载 | 开 | 关掉会显著抬高内存峰值 |
| `--temp` / `--top-p` / `--top-k` / `--repeat-penalty` | 采样 | `0.8` / `0.95` / `40` / `1.1` | 数值型，UI 用滑块 + 数字框 |
| `-ctk` / `-ctv` | K / V 缓存量化 | `f16` / `f16` | 枚举：`f16` / `q8_0` / `q4_0` |
| `--mtp` | 多 token 预测 | 关 | **预留**：并非所有构建都认识，默认关闭 |

拼装结果示例（也是测试里钉住的行为）：

```
llama-server.exe -m D:\models\qwen2.5-7b-q4_k_m.gguf --host 127.0.0.1 --port 8080 -c 8192 -ngl 99 -t 8 -b 512 --jinja --mmap --temp 0.8 --top-p 0.95 --top-k 40 --repeat-penalty 1.1 -ctk f16 -ctv f16
```

`working_dir` 原样传给子进程，模型路径与引擎自身的相对资源（如 `*.dll`）才能按预期解析。

**刻意不内置 `-fa`（Flash Attention）**：旧版是纯开关，新版要求带值 `on|off|auto`。同一份 Schema 无法同时兼容两种语义，强行内置会让用户在升级 llama.cpp 后莫名启动失败。需要时按自己安装的版本手动加一行即可。

### 4.2 内置 Basalt 模板

Basalt 的差异集中在显存/专家权重与 Python 运行时：

| 参数 | 含义 | 默认 | 备注 |
| --- | --- | --- | --- |
| `--model` | 模型路径 | — | 来源为 `model`，支持 `.basalt` / `.gguf` |
| `--host` / `--port` | 监听 | `127.0.0.1` / `8080` | 与 llama.cpp 同义，端口预检与 WebUI 按钮依赖它 |
| `--kv` | KV 缓存精度 | `f16` | 枚举：`f16` / `q8_0` / `q4_0` |
| `--mmap-experts` | MoE 专家权重内存映射 | 开 | 降低启动内存峰值 |
| `--drafter` | 草稿方式 | `mtp` | 枚举：`none` / `mtp` |
| `--python` | Python 解释器 | `python` | 启动前 `resolve_program` 校验，找不到直接阻断 |

Basalt 的识别不靠"引擎名字"，而是 `params::is_basalt`：Schema 中出现 `--mmap-experts` 或 `--drafter` 即判定为 Basalt。这样用户改名、换语言都不影响判定，前端 `isBasaltSchema` 用同一判据。

**工作目录对 Basalt 是硬要求**：它从该目录加载 Python 环境与运行时资源，缺了必然起不来。三道关卡：`db::engines::validate` 拒绝保存、`preflight` 阻断启动、`CommandSpec.working_dir` 原样传给子进程。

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

### 5.2 WebUI 地址发现

引擎不会主动告诉外面"我起来了"，但它一定会打印监听地址。与其猜端口、反复探活，不如从它自己的日志里读。

| 环节 | 做法 |
| --- | --- |
| 解析 | `webui::parse_listening_url` 匹配 `listening (on\|at) [:] http(s)://…`，大小写不敏感 |
| 清洗 | 去掉行尾 `,.;)]>"'` 等标点（Basalt 会写成 `listening on: http://127.0.0.1:8080 .`） |
| 通配归位 | `0.0.0.0` / `[::]` 改写成 `127.0.0.1`，否则浏览器打不开 |
| 去抖 | `Inner.webui` 记住上次值，**只在变化时**发 `inferhub://webui`，避免刷屏 |
| 失效 | 启动时与停止/退出/崩溃后一律清空并发 `WebUi(None)`，按钮随之变灰 |

只监听 **stdout**：stderr 是诊断通道，在里面找地址容易撞上"failed to listen"之类的反例。

「打开 WebUI」不是把地址丢给 shell 就完事。`opener` 先做白名单校验——只放行 `http`/`https`、必须有主机名、不含空白与控制字符——再分派到平台命令：

| 平台 | 命令 |
| --- | --- |
| Windows | `rundll32 url.dll,FileProtocolHandler <url>` |
| macOS | `open <url>` |
| Linux | `xdg-open <url>` |

Windows 上**不用** `cmd /C start`：`cmd` 会把 `&` 当成命令分隔符重新解析，带查询串的地址会被截断甚至执行半截命令。

## 6. 吞吐与 TTFT 解析

`metrics.rs` 逐行扫描 stdout。llama.cpp 与 Basalt 的日志格式不同，用两条正则 + 优先级兜住：

| 目标 | 匹配 |
| --- | --- |
| 生成吞吐（主） | 数字 + `tok/s` / `tokens/s` / `tokens per second` / `t/s`（大小写不敏感，斜杠两侧允许空格） |
| 生成吞吐（基准行） | `tg128 42.30 t/s` —— **先**用这条，取 `tg`（text generation）而非 `pp`（prompt processing） |
| 首 token 延迟 | `prompt eval time = 1234 ms` 及 `prompt eval time = ... ms per token, ...` |

两套日志的实际形态：

| 引擎 | 采样行 |
| --- | --- |
| llama.cpp | `slot release: id 0 \| task -1 \| tokens: 128 \| 42.30 tokens per second` |
| Basalt | `[basalt] decode 42.30 tok/s \| prefill 512.00 tok/s` |

三处关键取舍：

1. `prompt eval time` 行同时含毫秒与一个"tokens per second"（那是 prefill 速度，动辄几千），若一起进生成曲线会把图表顶穿。因此该行**提前返回**，只产出 `ttft_ms`、`tokens_per_second = None`。
2. `128 runs ( 15.62 ms per token, 64.02 tokens per second)` 里的 `ms per token` 不会被误当成吞吐——正则要求数字后紧跟 `tok`/`t` 单位。
3. 基准行 `pp512 512.00 t/s, tg128 42.30 t/s` 一行里有两个数。若只用通用正则，拿到的是**第一个**匹配，也就是 prefill，曲线会凭空高出十倍。所以 `BENCH_TG` 先跑，命中就用它。

## 7. 前端性能约束

| 风险 | 处理 |
| --- | --- |
| 日志万行/秒 | 事件先进 ref 队列，120ms 批量刷入 state；列表固定行高 + 只渲染可视窗口 |
| 1Hz 采样导致整树重渲染 | 采样写入独立 `latestSampleStore`，只有顶栏与监控页订阅 |
| 图表重建 | uPlot 只创建一次，后续 `setData`；序列数量固定，缺数据用 `null` 断线 |
| 选择器返回新对象 | store 只提供整体订阅，不给 selector，规避 `Object.is` 恒不等的无限渲染 |

## 8. 平台差异与降级

| 能力 | 缺失时的行为 |
| --- | --- |
| NVML / NVIDIA 设备 | `gpu = null`，GPU 图表与指标显示"未检测到"，其余功能正常 |
| sysinfo 初始化失败 | 采样返回 0 值，监控降级但可用 |
| 解释器路径 | 裸命令名按 `PATH` + `PATHEXT` 解析，失败在预检阶段阻断并给建议 |

## 9. 端到端手工验证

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

## 10. 已知限制

1. 仅采集 0 号 GPU，多卡场景需要扩展。
2. 「日志落盘路径」设置项尚未实现写文件，目前只保留内存环形缓冲（5000 行）。
3. 只提供浅色主题；设置里的「跟随系统」目前仍按浅色渲染，深色主题尚未实现。
4. Windows 下控制台程序的"优雅退出"能力取决于程序自身对 `taskkill` 的响应，实际多数情况会走到 5 秒后的强杀。
5. 批量导入只扫 `.gguf`。`.basalt` 是单文件，走「浏览」逐个添加更合适，不做通配扫描。
6. 批量导入不解析 GGUF 头，参数量与量化格式不认识——名字和大小直接取文件系统，界面上不显示这两列。
7. `--mtp` 只在 Schema 里占位（默认关闭），Basalt 侧用 `--drafter mtp` 表达同一意图。两者语义尚不统一，等上游参数定稿再对齐。

## 11. 视觉规范（Windows 11 浅色）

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

## 12. 踩坑记录

这些坑都实际踩过，且都不太会从代码里一眼看出来：

| 现象 | 根因 | 处理 |
| --- | --- | --- |
| 应用整个崩掉，`0xc0000409` / `STATUS_STACK_BUFFER_OVERRUN` | 同步命令跑在 WebView2 IPC 线程，没有 Tokio reactor，里层 `spawn` panic 跨 COM 边界无法 unwind | 会 spawn 的命令一律声明为 `async fn`；监控采样同理 |
| 主题改浅色后，下拉框的小箭头凭空消失 | 用 `background` 简写覆盖 `background-color`，把 `background-image` 里的箭头一起重置了 | 只改 `background-color`，不碰简写 |
| 图表 Y 轴刻度显示 `2 2 1 1 0` | uPlot 默认固定小数位，`yMax=2` 时四舍五入撞车 | `formatTick` 按量级切整数 / 一位 / 两位小数 |
| 图表颜色改 token 后不生效 | Canvas 读不到 CSS 自定义属性 | 数据色单独收进 `src/lib/palette.ts` 的字面量，与令牌成对维护 |
| 崩溃时丢失最后几行 stderr | `child.wait()` 可能早于管道排空 | `wait` 返回后先等读取任务收尾（上限 800ms）再取尾巴 |
| 停不掉的子进程占着显存 | 只杀直接子进程，Python / 引擎的孙进程还活着 | Windows 走 `taskkill /T` 杀整棵树，应用退出时同步强杀 |
| 分片模型被导成一堆条目 | `-00001-of-00002` 每片都当成独立模型 | 按「父目录 + 基础名」分组，大小累加，路径取第 1 片 |
| 批量导入重跑后数量翻倍 | 没有幂等约束 | `path` 列 UNIQUE + `INSERT OR IGNORE`，重复的计入 `skipped` |
| 吞吐曲线莫名尖峰 | 基准行里 `pp` 与 `tg` 并存，取到了 prefill | `BENCH_TG` 先跑，命中优先 |
| `http://…?a=1&b=2` 打开后只剩前半截 | `cmd /C start` 把 `&` 当成了命令分隔符 | 改用 `rundll32 url.dll,FileProtocolHandler` |

