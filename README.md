# InferHub

本地推理引擎与模型的一站式集成管理与调度平台。把命令行调参变成图形化配置、一键启动与实时监控，本身不包含任何推理逻辑。

## 技术栈

| 层 | 选型 |
| --- | --- |
| 壳与后端 | Tauri 2 + Rust（tokio 进程托管、rusqlite） |
| 前端 | React 19 + TypeScript + Vite |
| 图表 | uPlot（单 Canvas 时间序列） |
| 数据 | SQLite（WAL 模式） |

## 功能

- **资源管理**：注册本地引擎（必填工作目录、可选解释器）与模型文件，自动读取大小与量化类型。
- **参数编排**：用 JSON Schema 描述引擎参数，UI 自动生成分组表单，启动前展示完整命令行。
- **进程托管**：启动前预检（端口占用 / 依赖路径 / 资源余量），优雅停止（超时强杀），应用退出时清理子进程树。
- **运行态监控**：1Hz 硬件采样（CPU / 内存 / GPU 显存），日志流式渲染与检索，正则解析 tok/s 吞吐指标。

## 开发

```bash
pnpm install          # 安装前端依赖
pnpm tauri dev        # 启动桌面应用（开发模式）
```

三条门禁，改代码后必须全绿：

```bash
cargo test --lib --manifest-path src-tauri/Cargo.toml
pnpm test
npx tsc --noEmit
```

## 目录结构

```
src-tauri/src/
  domain/     实体与参数 Schema、命令构建（纯逻辑，可单测）
  db/         SQLite 迁移与各实体仓储
  process/    子进程生命周期、日志流、优雅停止
  monitor/    硬件采样（sysinfo + NVML，缺失时降级）
  metrics.rs  吞吐指标正则解析
  preflight.rs 启动前检查
  commands.rs Tauri 命令层与事件推送
src/
  lib/        IPC 封装、轻量 store、格式化工具
  components/ 布局、资源、启动、监控、日志
  pages/      资源 / 启动 / 监控 / 设置
docs/
  ARCHITECTURE.md
```

## 许可

MIT，见 [LICENSE](LICENSE)。
