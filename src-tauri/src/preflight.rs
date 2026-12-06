//! 启动前预检。
//!
//! 检查项全部是"能在启动前发现的问题"：路径、端口、资源余量。任何一项 Fail
//! 都阻断启动；Warn 只提示，允许用户继续。

use std::collections::BTreeMap;
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::domain::params::is_basalt;
use crate::domain::Engine;

/// 可用内存低于该值时给出警告（2 GiB）。
pub const MIN_FREE_MEMORY_BYTES: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CheckLevel {
    Pass,
    Warn,
    Fail,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckResult {
    pub id: String,
    pub label: String,
    pub level: CheckLevel,
    pub detail: String,
    pub suggestion: Option<String>,
}

impl CheckResult {
    fn pass(id: &str, label: &str, detail: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            level: CheckLevel::Pass,
            detail: detail.into(),
            suggestion: None,
        }
    }

    fn warn(id: &str, label: &str, detail: impl Into<String>, suggestion: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            level: CheckLevel::Warn,
            detail: detail.into(),
            suggestion: Some(suggestion.into()),
        }
    }

    fn fail(id: &str, label: &str, detail: impl Into<String>, suggestion: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            level: CheckLevel::Fail,
            detail: detail.into(),
            suggestion: Some(suggestion.into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreflightReport {
    /// 没有任何 Fail 才允许启动
    pub ok: bool,
    pub checks: Vec<CheckResult>,
}

impl PreflightReport {
    /// 阻断原因摘要，供错误提示使用。
    pub fn blocking_reason(&self) -> String {
        self.checks
            .iter()
            .filter(|c| c.level == CheckLevel::Fail)
            .map(|c| format!("{}：{}", c.label, c.detail))
            .collect::<Vec<_>>()
            .join("；")
    }
}

/// 预检所需的环境快照。由调用方采集后传入，方便单测注入极端值。
#[derive(Debug, Clone, Copy)]
pub struct Environment {
    pub available_memory_bytes: u64,
    pub gpu_available: bool,
}

pub fn run(engine: &Engine, model_path: Option<&str>, values: &BTreeMap<String, Value>, env: Environment) -> PreflightReport {
    let mut checks = Vec::new();

    // 1. 可执行文件
    checks.push(check_executable(engine));

    // 2. 工作目录
    checks.push(check_working_dir(engine));

    // 3. Basalt：Python 环境（只有配置了 `--python` 参数才检查）
    if let Some(check) = check_python(engine, values) {
        checks.push(check);
    }

    // 4. 模型文件（Schema 中存在来源为模型的参数时才有意义）
    if engine.params.iter().any(|p| p.source == crate::domain::params::ParamSource::Model) {
        checks.push(check_model(model_path));
    }

    // 5. 端口占用
    if let Some(port) = detect_port(values, engine) {
        checks.push(check_port(port));
    }

    // 6. 内存余量
    checks.push(check_memory(env.available_memory_bytes));

    // 7. GPU 卸载层数与设备是否匹配
    checks.push(check_gpu(engine, values, env.gpu_available));

    let ok = checks.iter().all(|c| c.level != CheckLevel::Fail);
    PreflightReport { ok, checks }
}

fn check_executable(engine: &Engine) -> CheckResult {
    if engine.executable.trim().is_empty() {
        return CheckResult::fail("executable", "可执行文件", "未配置引擎可执行文件路径", "在引擎设置里选择引擎二进制文件");
    }
    if let Some(interp) = engine.interpreter.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty())
        && resolve_program(interp).is_none()
    {
        return CheckResult::fail(
            "interpreter",
            "解释器",
            format!("找不到解释器：{interp}"),
            "检查解释器路径，或填写绝对路径",
        );
    }
    match resolve_program(&engine.executable) {
        Some(path) => CheckResult::pass("executable", "可执行文件", format!("已找到 {}", path.display())),
        None => CheckResult::fail(
            "executable",
            "可执行文件",
            format!("文件不存在：{}", engine.executable),
            "确认引擎是否被移动或删除，重新选择路径",
        ),
    }
}

fn check_working_dir(engine: &Engine) -> CheckResult {
    let dir = engine.working_dir.trim();
    if dir.is_empty() {
        // Basalt 靠工作目录找 Python 环境与运行时资源，缺了必然起不来
        return if is_basalt(&engine.params) {
            CheckResult::fail(
                "working_dir",
                "工作目录",
                "Basalt 引擎必须填写工作目录",
                "选择 Basalt 所在目录，它会从该目录加载 Python 环境与运行时资源",
            )
        } else {
            CheckResult::fail("working_dir", "工作目录", "未配置工作目录", "指定引擎所在目录，避免相对路径资源找不到")
        };
    }
    let path = Path::new(dir);
    if !path.is_dir() {
        return CheckResult::fail(
            "working_dir",
            "工作目录",
            format!("目录不存在：{dir}"),
            "重新选择引擎所在目录",
        );
    }
    CheckResult::pass("working_dir", "工作目录", dir.to_string())
}

/// Basalt 的 `--python`：配置了就必须能解析到，否则启动后才失败更难排查。
fn check_python(engine: &Engine, values: &BTreeMap<String, Value>) -> Option<CheckResult> {
    let def = engine.params.iter().find(|p| p.key.eq_ignore_ascii_case("--python"))?;
    let raw = match def.effective(values) {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(other) => other.to_string(),
        None => String::new(),
    };
    if raw.trim().is_empty() {
        return Some(CheckResult::fail(
            "python",
            "Python 环境",
            "未配置 Python 解释器",
            "填写解释器路径，或写 PATH 中的命令名（如 python）",
        ));
    }
    match resolve_program(&raw) {
        Some(path) => Some(CheckResult::pass("python", "Python 环境", format!("已找到 {}", path.display()))),
        None => Some(CheckResult::fail(
            "python",
            "Python 环境",
            format!("找不到 Python 解释器：{raw}"),
            "检查路径是否被移动，或改为 PATH 中的命令名",
        )),
    }
}

fn check_model(model_path: Option<&str>) -> CheckResult {
    let Some(raw) = model_path.map(str::trim).filter(|s| !s.is_empty()) else {
        return CheckResult::fail("model", "模型文件", "尚未选择模型", "在预设里选择一个模型，或先到资源页导入");
    };
    if Path::new(raw).is_file() {
        CheckResult::pass("model", "模型文件", raw.to_string())
    } else {
        CheckResult::fail("model", "模型文件", format!("文件不存在：{raw}"), "模型文件可能被移动，请重新导入")
    }
}

/// 从参数中找端口。约定 key 以 `port` 结尾，覆盖 `--port` / `--api-port` 等写法。
pub fn detect_port(values: &BTreeMap<String, Value>, engine: &Engine) -> Option<u16> {
    for def in &engine.params {
        if !def.key.to_ascii_lowercase().ends_with("port") {
            continue;
        }
        let raw = def.effective(values)?;
        let port = match raw {
            Value::Number(n) => n.as_u64(),
            Value::String(s) => s.trim().parse::<u64>().ok(),
            _ => None,
        }?;
        if (1..=65535).contains(&port) {
            return Some(port as u16);
        }
    }
    None
}

pub fn is_port_free(port: u16) -> bool {
    // 绑定成功即视为空闲；监听套接字在 drop 时释放
    TcpListener::bind(("127.0.0.1", port)).is_ok()
}

fn check_port(port: u16) -> CheckResult {
    if is_port_free(port) {
        CheckResult::pass("port", "端口", format!("{port} 可用"))
    } else {
        CheckResult::fail(
            "port",
            "端口",
            format!("端口 {port} 已被占用"),
            "在参数里换一个端口，或结束占用该端口的进程",
        )
    }
}

fn check_memory(available: u64) -> CheckResult {
    if available >= MIN_FREE_MEMORY_BYTES {
        CheckResult::pass("memory", "可用内存", format!("{} GiB 可用", available / 1024 / 1024 / 1024))
    } else {
        CheckResult::warn(
            "memory",
            "可用内存",
            format!("仅剩 {} MiB 可用，加载大模型可能失败", available / 1024 / 1024),
            "关闭占用内存的程序，或降低上下文长度",
        )
    }
}

fn check_gpu(engine: &Engine, values: &BTreeMap<String, Value>, gpu_available: bool) -> CheckResult {
    if gpu_available {
        return CheckResult::pass("gpu", "GPU", "已检测到可用 GPU");
    }
    let wants_gpu = engine
        .params
        .iter()
        .filter(|p| {
            let key = p.key.to_ascii_lowercase();
            // llama.cpp 用 `-ngl` 表示卸载层数，名字里没有 "gpu"，必须单独覆盖
            key.contains("gpu") || key.contains("vram") || key.ends_with("-ngl") || key.contains("gpu-layers")
        })
        .filter_map(|p| p.effective(values))
        .any(|v| v.as_i64().unwrap_or(0) > 0);
    if wants_gpu {
        CheckResult::warn(
            "gpu",
            "GPU",
            "配置了 GPU 卸载但未检测到可用的 NVIDIA 设备",
            "将 GPU 层数设为 0 改用 CPU，或检查显卡驱动",
        )
    } else {
        CheckResult::pass("gpu", "GPU", "未使用 GPU，纯 CPU 推理")
    }
}

/// 解析可执行文件：绝对路径直接判断文件，裸命令按 PATH 搜索。
pub fn resolve_program(name: &str) -> Option<PathBuf> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let candidate = Path::new(name);
    let has_sep = name.contains('/') || name.contains('\\');
    if has_sep || candidate.is_absolute() {
        return candidate.is_file().then(|| candidate.to_path_buf());
    }

    let path_var = std::env::var_os("PATH")?;
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".into())
            .split(';')
            .map(|s| s.to_ascii_lowercase())
            .collect()
    } else {
        vec![String::new()]
    };

    for dir in std::env::split_paths(&path_var) {
        for ext in &exts {
            let full = dir.join(format!("{name}{ext}"));
            if full.is_file() {
                return Some(full);
            }
        }
        // 无扩展名也可执行（Unix 或已带后缀）
        let direct = dir.join(name);
        if direct.is_file() {
            return Some(direct);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::params::llama_cpp_preset;
    use crate::domain::Engine;

    fn engine() -> Engine {
        Engine {
            id: 1,
            name: "llama".into(),
            // 用一个必然存在的可执行文件，测试不依赖具体引擎安装
            executable: std::env::current_exe().unwrap().to_string_lossy().to_string(),
            working_dir: std::env::temp_dir().to_string_lossy().to_string(),
            interpreter: None,
            env: BTreeMap::new(),
            params: llama_cpp_preset(),
            created_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    fn health_env() -> Environment {
        Environment {
            available_memory_bytes: 32 * 1024 * 1024 * 1024,
            gpu_available: true,
        }
    }

    #[test]
    fn 全部条件满足时预检通过() {
        let model = std::env::temp_dir().join(format!("pf-ok-{}.gguf", std::process::id()));
        std::fs::write(&model, b"x").unwrap();
        let port = 40000 + (std::process::id() % 1000) as u16;
        let mut values = BTreeMap::new();
        values.insert("--port".to_string(), Value::from(port));

        let report = run(&engine(), Some(model.to_string_lossy().as_ref()), &values, health_env());
        assert!(report.ok, "应通过，失败项：{:?}", report.blocking_reason());
        assert!(report.checks.iter().all(|c| c.level != CheckLevel::Fail));
        let _ = std::fs::remove_file(&model);
    }

    #[test]
    fn 端口被占用时阻断启动() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut values = BTreeMap::new();
        values.insert("--port".to_string(), Value::from(port));

        let report = run(&engine(), None, &values, health_env());
        let port_check = report.checks.iter().find(|c| c.id == "port").unwrap();
        assert_eq!(port_check.level, CheckLevel::Fail, "占用端口必须阻断");
        assert!(!report.ok);
    }

    #[test]
    fn 可执行文件不存在时阻断并给出建议() {
        let mut e = engine();
        e.executable = "E:/no/such/engine.exe".into();
        let report = run(&e, None, &BTreeMap::new(), health_env());
        let check = report.checks.iter().find(|c| c.id == "executable").unwrap();
        assert_eq!(check.level, CheckLevel::Fail);
        assert!(check.suggestion.is_some(), "阻断项必须给出可操作建议");
    }

    #[test]
    fn 工作目录不存在时阻断() {
        let mut e = engine();
        e.working_dir = "E:/no/such/dir".into();
        let report = run(&e, None, &BTreeMap::new(), health_env());
        assert_eq!(report.checks.iter().find(|c| c.id == "working_dir").unwrap().level, CheckLevel::Fail);
    }

    fn basalt_engine() -> Engine {
        Engine {
            name: "basalt".into(),
            params: crate::domain::params::basalt_preset(),
            ..engine()
        }
    }

    #[test]
    fn basalt_的_python_路径无效时阻断() {
        let mut values = BTreeMap::new();
        values.insert("--python".to_string(), Value::from("E:/no/such/python.exe"));
        let report = run(&basalt_engine(), None, &values, health_env());
        let check = report.checks.iter().find(|c| c.id == "python").expect("Basalt 必须校验 Python");
        assert_eq!(check.level, CheckLevel::Fail, "解释器找不到就不能放行");
        assert!(check.suggestion.is_some(), "阻断项必须给出可操作建议");
    }

    #[test]
    fn basalt_的_python_路径存在时通过() {
        let exe = std::env::current_exe().unwrap();
        let mut values = BTreeMap::new();
        values.insert("--python".to_string(), Value::from(exe.to_string_lossy().to_string()));
        let report = run(&basalt_engine(), None, &values, health_env());
        let check = report.checks.iter().find(|c| c.id == "python").unwrap();
        assert_eq!(check.level, CheckLevel::Pass);
    }

    #[test]
    fn basalt_缺少工作目录时给出针对性提示() {
        let mut e = basalt_engine();
        e.working_dir = "  ".into();
        let report = run(&e, None, &BTreeMap::new(), health_env());
        let check = report.checks.iter().find(|c| c.id == "working_dir").unwrap();
        assert_eq!(check.level, CheckLevel::Fail);
        assert!(check.detail.contains("Basalt"), "Basalt 的工作目录要求要写在提示里：{}", check.detail);
    }

    #[test]
    fn 没有_python_参数的引擎不做_python_检查() {
        let report = run(&engine(), None, &BTreeMap::new(), health_env());
        assert!(
            !report.checks.iter().any(|c| c.id == "python"),
            "llama.cpp 模板不该出现 Python 检查项"
        );
    }

    #[test]
    fn 已配置模型参数但未选模型时阻断() {
        let report = run(&engine(), None, &BTreeMap::new(), health_env());
        let check = report.checks.iter().find(|c| c.id == "model").unwrap();
        assert_eq!(check.level, CheckLevel::Fail, "llama.cpp 预设要求模型");
    }

    #[test]
    fn 内存不足只警告不阻断() {
        let model = std::env::temp_dir().join(format!("pf-mem-{}.gguf", std::process::id()));
        std::fs::write(&model, b"x").unwrap();
        // 端口显式指定为随机空闲值，避免 8080 被本机其他服务占用而误判为阻断
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let mut values = BTreeMap::new();
        values.insert("--port".to_string(), Value::from(port));

        let env = Environment {
            available_memory_bytes: 512 * 1024 * 1024,
            gpu_available: true,
        };
        let report = run(&engine(), Some(model.to_string_lossy().as_ref()), &values, env);
        let check = report.checks.iter().find(|c| c.id == "memory").unwrap();
        assert_eq!(check.level, CheckLevel::Warn);
        assert!(report.ok, "内存不足应允许用户自行决定，不阻断：{}", report.blocking_reason());
        let _ = std::fs::remove_file(&model);
    }

    #[test]
    fn 无_gpu_但要求卸载层数时给出警告() {
        let env = Environment {
            available_memory_bytes: 16 * 1024 * 1024 * 1024,
            gpu_available: false,
        };
        let mut values = BTreeMap::new();
        values.insert("--n-gpu-layers".to_string(), Value::from(32));
        let report = run(&engine(), None, &values, env);
        let check = report.checks.iter().find(|c| c.id == "gpu").unwrap();
        assert_eq!(check.level, CheckLevel::Warn);
    }

    #[test]
    fn llama_cpp_的短参数_ngl_也能触发_gpu_检查() {
        // 参数名是 `-ngl`，字符串里没有 "gpu"，靠 key 白名单容易漏掉
        let env = Environment {
            available_memory_bytes: 16 * 1024 * 1024 * 1024,
            gpu_available: false,
        };
        // 模板默认 -ngl 99，即使不传任何值也应识别为"要求使用 GPU"
        let report = run(&engine(), None, &BTreeMap::new(), env);
        let check = report.checks.iter().find(|c| c.id == "gpu").unwrap();
        assert_eq!(check.level, CheckLevel::Warn, "默认 -ngl 99 且无 GPU 时必须提示");
    }

    #[test]
    fn 端口从参数中按_port_后缀识别() {
        let e = engine();
        let mut values = BTreeMap::new();
        values.insert("--port".to_string(), Value::from(12345));
        assert_eq!(detect_port(&values, &e), Some(12345));

        values.insert("--port".to_string(), Value::from(0));
        assert_eq!(detect_port(&values, &e), None, "端口 0 不是合法监听端口");
    }

    #[test]
    fn 裸命令名能通过_path_解析() {
        // 各平台都一定有 PATH；这里只验证不 panic 且未命中返回 None
        let resolved = resolve_program("definitely-not-a-real-binary-xyz");
        assert!(resolved.is_none());
    }
}
