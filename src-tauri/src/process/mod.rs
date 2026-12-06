//! 子进程托管。
//!
//! 设计要点：
//! - 子进程句柄归 `wait` 任务独占，避免"停止"和"等待退出"争锁；
//! - 停止流程先请求优雅退出，超时后强杀整棵进程树；
//! - 事件通过注入的闭包上抛，本层不依赖 Tauri，便于单测。

pub mod logbuf;
pub mod tree;

pub use logbuf::{LogBuffer, LogLine, StreamKind};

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

/// 单行日志上限。超长行按字符截断，避免 UI 被单行拖死。
const MAX_LINE_CHARS: usize = 4000;

pub type OnEvent = Arc<dyn Fn(ProcessEvent) + Send + Sync>;

#[derive(Debug, Clone)]
pub enum ProcessEvent {
    Log(LogLine),
    Status(ProcessStatus),
    Metrics(ThroughputSample),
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
    on_event: OnEvent,
    stop_timeout: Duration,
}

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

        if let Some(pipe) = child.stdout.take() {
            spawn_reader(self.inner.clone(), pipe, StreamKind::Stdout);
        }
        if let Some(pipe) = child.stderr.take() {
            spawn_reader(self.inner.clone(), pipe, StreamKind::Stderr);
        }
        spawn_waiter(self.inner.clone(), child);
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

fn spawn_reader<R>(inner: Arc<Inner>, pipe: R, stream: StreamKind)
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let mut lines = BufReader::new(pipe).lines();
        loop {
            match lines.next_line().await {
                Ok(Some(raw)) => {
                    let text = truncate_chars(&raw, MAX_LINE_CHARS);
                    if stream == StreamKind::Stderr && looks_like_oom(&text) {
                        inner.oom_hint.store(true, Ordering::SeqCst);
                    }
                    let ts_ms = chrono::Utc::now().timestamp_millis();
                    (inner.on_event)(ProcessEvent::Log(LogLine {
                        ts_ms,
                        stream,
                        text: text.clone(),
                    }));
                    if let Some(sample) = metrics::parse_line(&text, ts_ms) {
                        (inner.on_event)(ProcessEvent::Metrics(sample));
                    }
                }
                // 输出结束或读取失败都意味着没有更多数据可读
                Ok(None) | Err(_) => break,
            }
        }
    });
}

fn spawn_waiter(inner: Arc<Inner>, mut child: Child) {
    let started = Instant::now();
    tokio::spawn(async move {
        let exit = child.wait().await;
        inner.alive.store(false, Ordering::SeqCst);

        let code = match exit {
            Ok(status) => status.code(),
            Err(_) => None,
        };
        let duration_ms = started.elapsed().as_millis() as i64;
        let oom = code.is_some_and(|c| c != 0) && inner.oom_hint.load(Ordering::SeqCst);

        let (status, label) = if code.is_none() || code == Some(0) {
            (ProcessStatus::Exited { code, duration_ms }, "exited")
        } else if oom {
            (
                ProcessStatus::Crashed {
                    code,
                    oom: true,
                    message: "显存或内存耗尽导致引擎退出，建议降低上下文长度或 GPU 卸载层数".into(),
                },
                "oom",
            )
        } else {
            (
                ProcessStatus::Crashed {
                    code,
                    oom: false,
                    message: format!("引擎异常退出（退出码 {}）", code.unwrap_or(-1)),
                },
                "crashed",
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
        (inner.on_event)(ProcessEvent::Finished {
            launch_id,
            code,
            oom,
            status_label: label,
        });
    });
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
    async fn 停止请求能在超时窗口内终结进程() {
        let (manager, _rx) = collecting_manager(Duration::from_secs(3));
        manager.start(&long_running_spec(), None).await.unwrap();
        let started = Instant::now();
        manager.stop().await.unwrap();
        assert!(started.elapsed() < Duration::from_secs(6), "停止耗时必须受控，实际 {:?}", started.elapsed());
        assert!(!manager.is_running(), "停止后不应仍处于运行态");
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
