//! 子进程托管。
//!
//! 设计要点：
//! - 子进程句柄归 `wait` 任务独占，避免"停止"和"等待退出"争锁；
//! - 停止流程先请求优雅退出，超时后强杀整棵进程树；
//! - 事件通过注入的闭包上抛，本层不依赖 Tauri，便于单测。

pub mod logbuf;
pub mod tree;

pub use logbuf::{LogBuffer, LogLine, StreamKind};

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::time::sleep;

use crate::domain::command::CommandSpec;
use crate::domain::ProcessStatus;
use crate::error::{AppError, Result};
use crate::metrics::{self, ThroughputSample};
use crate::webui;

/// 单行日志上限。超长行按字符截断，避免 UI 被单行拖死。
const MAX_LINE_CHARS: usize = 4000;

pub type OnEvent = Arc<dyn Fn(ProcessEvent) + Send + Sync>;

#[derive(Debug, Clone)]
pub enum ProcessEvent {
    Log(LogLine),
    Status(ProcessStatus),
    Metrics(ThroughputSample),
    /// WebUI 地址变化（`None` 表示进程结束或尚未监听）。只在变化时上报，避免刷屏。
    WebUi(Option<String>),
    /// 进程结束后的一次性事件，供上层落库。
    Finished {
        launch_id: Option<i64>,
        code: Option<i32>,
        oom: bool,
        status_label: &'static str,
    },
}

struct State {
    status: ProcessStatus,
    pid: Option<u32>,
    started_at: Option<Instant>,
    launch_id: Option<i64>,
}

struct Inner {
    state: Mutex<State>,
    /// `wait` 任务结束后置 false，作为"进程是否已退出"的唯一事实来源。
    alive: AtomicBool,
    /// stderr 中是否命中过内存/显存耗尽特征。
    oom_hint: AtomicBool,
    /// 最近若干行 stderr。崩溃时取尾部给前端，用户不必翻日志就能看到原因。
    stderr_tail: Mutex<VecDeque<String>>,
    /// 从日志里发现的 WebUI 地址。`None` 表示还没开始监听或进程已退出。
    webui: Mutex<Option<String>>,
    on_event: OnEvent,
    stop_timeout: Duration,
}

/// stderr 环形缓冲容量。只留够定位问题的量，不占内存。
const STDERR_TAIL_CAPACITY: usize = 16;
/// 崩溃时向上报的 stderr 行数。
const STDERR_REPORT_LINES: usize = 5;

pub struct ProcessManager {
    inner: Arc<Inner>,
}

impl ProcessManager {
    pub fn new(on_event: OnEvent) -> Self {
        Self::with_stop_timeout(on_event, Duration::from_secs(5))
    }

    /// PRD 要求停止操作 5 秒内彻底终结，这里允许测试注入更短的超时。
    pub fn with_stop_timeout(on_event: OnEvent, stop_timeout: Duration) -> Self {
        Self {
            inner: Arc::new(Inner {
                state: Mutex::new(State {
                    status: ProcessStatus::Idle,
                    pid: None,
                    started_at: None,
                    launch_id: None,
                }),
                alive: AtomicBool::new(false),
                oom_hint: AtomicBool::new(false),
                stderr_tail: Mutex::new(VecDeque::with_capacity(STDERR_TAIL_CAPACITY)),
                webui: Mutex::new(None),
                on_event,
                stop_timeout,
            }),
        }
    }

    pub fn status(&self) -> ProcessStatus {
        self.inner.state.lock().status.clone()
    }

    pub fn is_running(&self) -> bool {
        matches!(
            self.inner.state.lock().status,
            ProcessStatus::Starting | ProcessStatus::Running { .. } | ProcessStatus::Stopping { .. }
        )
    }

    fn publish(&self, status: ProcessStatus) {
        {
            let mut state = self.inner.state.lock();
            state.status = status.clone();
        }
        (self.inner.on_event)(ProcessEvent::Status(status));
    }

    /// 拉起进程并接管其输出。成功后立即返回，退出由后台任务异步处理。
    pub async fn start(&self, spec: &CommandSpec, launch_id: Option<i64>) -> Result<()> {
        // 与监控同理：没有 reactor 时 `tokio::spawn` 会 panic，
        // 而跨 FFI 边界的 panic 会变成进程中止（0xc0000409），必须提前拦下。
        if tokio::runtime::Handle::try_current().is_err() {
            return Err(AppError::Process("进程托管需要在 Tokio 运行时上下文中调用".into()));
        }
        if self.is_running() {
            return Err(AppError::Process("已有推理进程在运行，请先停止".into()));
        }
        self.publish(ProcessStatus::Starting);

        let mut cmd = Command::new(&spec.program);
        cmd.args(&spec.args)
            .current_dir(&spec.working_dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(false);
        if !spec.env.is_empty() {
            cmd.envs(&spec.env);
        }
        // 推理引擎是控制台程序，不隐藏会弹出黑窗
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.as_std_mut().creation_flags(0x0800_0000);
        }

        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(err) => {
                self.publish(ProcessStatus::Idle);
                return Err(AppError::Process(format!("拉起进程失败：{err}")));
            }
        };

        let pid = child.id().ok_or_else(|| AppError::Process("无法获取子进程 ID".into()))?;
        self.inner.alive.store(true, Ordering::SeqCst);
        self.inner.oom_hint.store(false, Ordering::SeqCst);
        // 上一次运行留下的 stderr 与 WebUI 地址不能算到这一次头上
        self.inner.stderr_tail.lock().clear();
        *self.inner.webui.lock() = None;
        (self.inner.on_event)(ProcessEvent::WebUi(None));
        {
            let mut state = self.inner.state.lock();
            state.pid = Some(pid);
            state.started_at = Some(Instant::now());
            state.launch_id = launch_id;
        }
        self.publish(ProcessStatus::Running {
            pid,
            since_ms: chrono::Utc::now().timestamp_millis(),
        });

        let mut readers = Vec::new();
        if let Some(pipe) = child.stdout.take() {
            readers.push(spawn_reader(self.inner.clone(), pipe, StreamKind::Stdout));
        }
        if let Some(pipe) = child.stderr.take() {
            readers.push(spawn_reader(self.inner.clone(), pipe, StreamKind::Stderr));
        }
        spawn_waiter(self.inner.clone(), child, readers);
        Ok(())
    }

    /// 请求停止。先优雅，超时强杀。返回时进程树已被终结（或已交由强杀）。
    pub async fn stop(&self) -> Result<()> {
        let pid = {
            let mut state = self.inner.state.lock();
            match state.status {
                ProcessStatus::Running { pid, .. } => {
                    state.status = ProcessStatus::Stopping { pid };
                    pid
                }
                _ => return Err(AppError::Process("当前没有运行中的进程".into())),
            }
        };
        (self.inner.on_event)(ProcessEvent::Status(ProcessStatus::Stopping { pid }));

        tree::terminate_soft(pid);
        if wait_until_dead(&self.inner, self.inner.stop_timeout).await {
            return Ok(());
        }

        // 优雅退出失败：强杀整棵树，再给 wait 任务一点时间回收
        tree::terminate_hard(pid);
        let _ = wait_until_dead(&self.inner, Duration::from_secs(2)).await;
        Ok(())
    }

    /// 应用退出时调用。同步强杀，不依赖运行时是否还活着。
    pub fn shutdown_blocking(&self) {
        let pid = self.inner.state.lock().pid;
        if let Some(pid) = pid {
            tree::terminate_hard(pid);
            self.inner.alive.store(false, Ordering::SeqCst);
        }
    }
}

async fn wait_until_dead(inner: &Arc<Inner>, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if !inner.alive.load(Ordering::SeqCst) {
            return true;
        }
        sleep(Duration::from_millis(80)).await;
    }
    !inner.alive.load(Ordering::SeqCst)
}

fn spawn_reader<R>(inner: Arc<Inner>, pipe: R, stream: StreamKind) -> tokio::task::JoinHandle<()>
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let mut lines = BufReader::new(pipe).lines();
        // 输出结束（Ok(None)）与读取失败（Err）都意味着没有更多数据可读
        while let Ok(Some(raw)) = lines.next_line().await {
            let text = truncate_chars(&raw, MAX_LINE_CHARS);
            if stream == StreamKind::Stderr {
                if looks_like_oom(&text) {
                    inner.oom_hint.store(true, Ordering::SeqCst);
                }
                // 记尾巴用于崩溃诊断，超出容量丢最旧的
                let mut tail = inner.stderr_tail.lock();
                if tail.len() >= STDERR_TAIL_CAPACITY {
                    tail.pop_front();
                }
                tail.push_back(text.clone());
            }
            let ts_ms = chrono::Utc::now().timestamp_millis();
            (inner.on_event)(ProcessEvent::Log(LogLine {
                ts_ms,
                stream,
                text: text.clone(),
            }));
            if stream == StreamKind::Stdout
                && let Some(url) = webui::parse_listening_url(&text)
            {
                // 只在地址变化时上报：同一行可能被多个引擎重复打印
                let mut current = inner.webui.lock();
                if current.as_deref() != Some(url.as_str()) {
                    *current = Some(url.clone());
                    drop(current);
                    (inner.on_event)(ProcessEvent::WebUi(Some(url)));
                }
            }
            if let Some(sample) = metrics::parse_line(&text, ts_ms) {
                (inner.on_event)(ProcessEvent::Metrics(sample));
            }
        }
    })
}

fn spawn_waiter(inner: Arc<Inner>, mut child: Child, readers: Vec<tokio::task::JoinHandle<()>>) {
    let started = Instant::now();
    tokio::spawn(async move {
        let exit = child.wait().await;
        inner.alive.store(false, Ordering::SeqCst);

        // 进程已退出，但管道里可能还有没读完的数据；崩溃原因往往就在最后几行，
        // 必须等 reader 收尾后再取 stderr 尾巴，否则诊断信息会丢。
        for reader in readers {
            let _ = tokio::time::timeout(Duration::from_millis(800), reader).await;
        }

        let code = match exit {
            Ok(status) => status.code(),
            Err(_) => None,
        };
        let duration_ms = started.elapsed().as_millis() as i64;
        let oom = code.is_some_and(|c| c != 0) && inner.oom_hint.load(Ordering::SeqCst);

        let stderr_tail = collect_stderr_tail(&inner);

        let (status, label) = if code.is_none() || code == Some(0) {
            (ProcessStatus::Exited { code, duration_ms }, "exited")
        } else {
            // 报错信息优先级：OOM 最具体，其次是 stderr 能推断出的原因，
            // 都推断不出来时才退回干巴巴的退出码
            let message = if oom {
                "显存或内存耗尽导致引擎退出，建议降低上下文长度或 GPU 卸载层数".to_string()
            } else if let Some(hint) = classify_crash(&stderr_tail) {
                hint.to_string()
            } else {
                format!("引擎异常退出（退出码 {}）", code.unwrap_or(-1))
            };
            (
                ProcessStatus::Crashed {
                    code,
                    oom,
                    message,
                    stderr_tail,
                },
                if oom { "oom" } else { "crashed" },
            )
        };

        let launch_id = {
            let mut state = inner.state.lock();
            let launch_id = state.launch_id;
            state.status = status.clone();
            state.pid = None;
            state.started_at = None;
            state.launch_id = None;
            launch_id
        };

        (inner.on_event)(ProcessEvent::Status(status));
        // 进程没了 WebUI 也就不存在，前端按钮要跟着熄灭
        *inner.webui.lock() = None;
        (inner.on_event)(ProcessEvent::WebUi(None));
        (inner.on_event)(ProcessEvent::Finished {
            launch_id,
            code,
            oom,
            status_label: label,
        });
    });
}

/// 取 stderr 尾巴，恢复成时间正序，跳过空行。
fn collect_stderr_tail(inner: &Arc<Inner>) -> Vec<String> {
    let tail = inner.stderr_tail.lock();
    let mut lines: Vec<String> = tail
        .iter()
        .rev()
        .filter(|line| !line.trim().is_empty())
        .take(STDERR_REPORT_LINES)
        .map(|line| line.trim().to_string())
        .collect();
    lines.reverse();
    lines
}

/// 从 stderr 尾部推断崩溃原因，给出比"退出码 1"更有用的提示。
///
/// 匹配的是 llama.cpp / vLLM 的常见报错措辞，识别不出来就返回 None 走兜底文案。
pub fn classify_crash(lines: &[String]) -> Option<&'static str> {
    let joined = lines.join("\n").to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|needle| joined.contains(needle));

    if has(&[
        "failed to load model",
        "unable to load model",
        "error loading model",
        "failed to open model",
        "no such file",
    ]) {
        Some("模型加载失败：检查模型文件是否存在、路径是否含非法字符、量化格式是否被该版本支持")
    } else if has(&["address already in use", "failed to bind", "couldn't bind", "bind failed"]) {
        Some("端口被占用：换一个端口，或先结束占用该端口的进程")
    } else if has(&["unknown argument", "invalid argument", "unrecognized argument", "error: invalid"]) {
        Some("参数错误：该引擎版本不认识这些参数，检查参数 Schema 与引擎版本是否匹配")
    } else if has(&["no usable gpu", "cuda error", "out of memory"]) {
        Some("GPU 不可用：把 GPU 卸载层数改为 0，或检查显卡驱动")
    } else {
        None
    }
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    text.chars().take(max).collect()
}

/// 显存/内存耗尽的常见特征串，命中即视为 OOM 崩溃。
pub fn looks_like_oom(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.contains("out of memory")
        || lower.contains("oom-kill")
        || lower.contains("cuda error: out of memory")
        || lower.contains("failed to allocate")
        || lower.contains("not enough memory")
        || lower.contains("insufficient memory")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::mpsc;

    fn collecting_manager(timeout: Duration) -> (ProcessManager, mpsc::Receiver<ProcessEvent>) {
        let (tx, rx) = mpsc::channel();
        // Sender 不是 Sync，用 Mutex 包裹才能塞进要求 Send + Sync 的回调
        let tx = std::sync::Mutex::new(tx);
        let on_event: OnEvent = Arc::new(move |ev| {
            if let Ok(guard) = tx.lock() {
                let _ = guard.send(ev);
            }
        });
        (ProcessManager::with_stop_timeout(on_event, timeout), rx)
    }

    /// 用当前测试可执行文件自身作为"引擎"，模拟一个会持续输出的子进程。
    fn long_running_spec() -> CommandSpec {
        #[cfg(windows)]
        let (program, args) = (
            "powershell".to_string(),
            vec![
                "-NoProfile".to_string(),
                "-Command".to_string(),
                "Write-Output '12.5 tok/s'; Start-Sleep -Seconds 30".to_string(),
            ],
        );
        #[cfg(not(windows))]
        let (program, args) = (
            "sh".to_string(),
            vec!["-c".to_string(), "echo '12.5 tok/s'; sleep 30".to_string()],
        );
        CommandSpec {
            program,
            args,
            working_dir: std::env::temp_dir().to_string_lossy().to_string(),
            env: BTreeMap::new(),
        }
    }

    fn short_spec(exit_code: i32, text: &str) -> CommandSpec {
        #[cfg(windows)]
        let (program, args) = (
            "powershell".to_string(),
            vec![
                "-NoProfile".to_string(),
                "-Command".to_string(),
                format!("Write-Output '{text}'; exit {exit_code}"),
            ],
        );
        #[cfg(not(windows))]
        let (program, args) = (
            "sh".to_string(),
            vec!["-c".to_string(), format!("echo '{text}'; exit {exit_code}")],
        );
        CommandSpec {
            program,
            args,
            working_dir: std::env::temp_dir().to_string_lossy().to_string(),
            env: BTreeMap::new(),
        }
    }

    fn drain_until<F: Fn(&ProcessEvent) -> bool>(rx: &mpsc::Receiver<ProcessEvent>, limit_ms: u64, pred: F) -> bool {
        let deadline = Instant::now() + Duration::from_millis(limit_ms);
        while Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(ev) => {
                    if pred(&ev) {
                        return true;
                    }
                }
                Err(_) => continue,
            }
        }
        false
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn 启动后状态进入_running_并能读到输出与吞吐() {
        let (manager, rx) = collecting_manager(Duration::from_secs(5));
        manager.start(&long_running_spec(), Some(7)).await.unwrap();
        assert!(matches!(manager.status(), ProcessStatus::Running { .. }));

        let got_log = drain_until(&rx, 8000, |ev| matches!(ev, ProcessEvent::Log(l) if l.text.contains("tok/s")));
        assert!(got_log, "必须能读到子进程标准输出");
        let got_metric = drain_until(&rx, 3000, |ev| matches!(ev, ProcessEvent::Metrics(m) if m.tokens_per_second.is_some()));
        assert!(got_metric, "输出中的 tok/s 应被解析成指标");

        manager.stop().await.unwrap();
        manager.shutdown_blocking();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn 日志里出现监听地址时上报_webui_并在退出后清空() {
        let (manager, rx) = collecting_manager(Duration::from_secs(3));
        let spec = short_spec(0, "server is listening on http://127.0.0.1:18080 - starting server");
        manager.start(&spec, None).await.unwrap();

        let got_url = drain_until(&rx, 8000, |ev| {
            matches!(ev, ProcessEvent::WebUi(Some(url)) if url == "http://127.0.0.1:18080")
        });
        assert!(got_url, "监听行必须解析出 WebUI 地址");

        // 进程退出后地址失效，必须再推一次 None，否则前端按钮会一直亮着
        let cleared = drain_until(&rx, 8000, |ev| matches!(ev, ProcessEvent::WebUi(None)));
        assert!(cleared, "进程结束后必须清空 WebUI 地址");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn 停止请求能在超时窗口内终结进程() {
        let (manager, _rx) = collecting_manager(Duration::from_secs(3));
        manager.start(&long_running_spec(), None).await.unwrap();
        let started = Instant::now();
        manager.stop().await.unwrap();
        assert!(started.elapsed() < Duration::from_secs(6), "停止耗时必须受控，实际 {:?}", started.elapsed());
        assert!(!manager.is_running(), "停止后不应仍处于运行态");
    }

    /// 写一行 stderr 后以 1 退出，模拟引擎启动失败。
    fn failing_spec(stderr_text: &str) -> CommandSpec {
        #[cfg(windows)]
        let (program, args) = (
            "powershell".to_string(),
            vec![
                "-NoProfile".to_string(),
                "-Command".to_string(),
                format!("[Console]::Error.WriteLine('{stderr_text}'); exit 1"),
            ],
        );
        #[cfg(not(windows))]
        let (program, args) = (
            "sh".to_string(),
            vec!["-c".to_string(), format!("echo '{stderr_text}' >&2; exit 1")],
        );
        CommandSpec {
            program,
            args,
            working_dir: std::env::temp_dir().to_string_lossy().to_string(),
            env: BTreeMap::new(),
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn 非零退出码被识别为崩溃并带上退出码() {
        let (manager, rx) = collecting_manager(Duration::from_secs(3));
        manager.start(&short_spec(3, "boom"), None).await.unwrap();
        let crashed = drain_until(&rx, 15000, |ev| matches!(ev, ProcessEvent::Status(ProcessStatus::Crashed { code: Some(3), .. })));
        assert!(crashed, "退出码 3 应上报为崩溃");
        assert!(matches!(manager.status(), ProcessStatus::Crashed { .. }));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn 崩溃时把_stderr_尾巴与可读原因一起上报() {
        let (manager, rx) = collecting_manager(Duration::from_secs(3));
        manager
            .start(&failing_spec("error: unable to load model from file"), None)
            .await
            .unwrap();

        let crashed = drain_until(&rx, 15000, |ev| matches!(ev, ProcessEvent::Status(ProcessStatus::Crashed { .. })));
        assert!(crashed, "崩溃状态必须上报");

        match manager.status() {
            ProcessStatus::Crashed {
                message, stderr_tail, ..
            } => {
                assert!(message.contains("模型加载失败"), "应把退出码翻译成可读原因，实际：{message}");
                assert!(
                    stderr_tail.iter().any(|line| line.contains("unable to load model")),
                    "必须把 stderr 原文带给前端，实际：{stderr_tail:?}"
                );
            }
            other => panic!("应为崩溃状态，实际 {other:?}"),
        }
    }

    #[test]
    fn 崩溃原因分类覆盖常见报错() {
        let classify = |line: &str| classify_crash(&[line.to_string()]);
        assert!(classify("error: unable to load model from file").unwrap().contains("模型加载失败"));
        assert!(classify("error: failed to bind socket: Address already in use")
            .unwrap()
            .contains("端口"));
        assert!(classify("error: unknown argument: -foo").unwrap().contains("参数"));
        assert!(classify("no usable GPU found").unwrap().contains("GPU"));
        assert_eq!(classify("something weird happened"), None, "识别不出时不应瞎猜");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn 正常退出上报_exited_且带耗时() {
        let (manager, rx) = collecting_manager(Duration::from_secs(3));
        manager.start(&short_spec(0, "done"), None).await.unwrap();
        let exited = drain_until(&rx, 15000, |ev| matches!(ev, ProcessEvent::Status(ProcessStatus::Exited { code: Some(0), .. })));
        assert!(exited, "退出码 0 应上报为正常退出");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn 重复启动会被拒绝而不是产生两个进程() {
        let (manager, _rx) = collecting_manager(Duration::from_secs(3));
        manager.start(&long_running_spec(), None).await.unwrap();
        let err = manager.start(&short_spec(0, "x"), None).await.unwrap_err();
        assert!(err.to_string().contains("已有"), "实际：{err}");
        manager.stop().await.unwrap();
        manager.shutdown_blocking();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn 未运行时停止应报错而不是静默成功() {
        let (manager, _rx) = collecting_manager(Duration::from_secs(1));
        assert!(manager.stop().await.is_err());
    }

    #[test]
    fn oom_特征识别覆盖常见写法() {
        assert!(looks_like_oom("CUDA error: out of memory"));
        assert!(looks_like_oom("ggml_backend_cuda_buffer_type_alloc_buffer: failed to allocate 1234 MiB"));
        assert!(looks_like_oom("Killed process 123 (llama-server): OUT OF MEMORY"));
        assert!(!looks_like_oom("llama_model_loader: loaded meta data"));
    }
}
