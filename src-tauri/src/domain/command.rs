//! 命令行构建。
//!
//! 执行阶段只使用 `CommandSpec.args`（数组传参），彻底避免字符串拼接带来的
//! 注入与转义问题；字符串形态仅用于 UI 预览，展示时才做引号处理。

use std::collections::BTreeMap;

use serde_json::Value;

use super::params::{ParamKind, ParamSource};
use super::Engine;

/// 一次启动所需的完整命令描述。
#[derive(Debug, Clone, PartialEq)]
pub struct CommandSpec {
    pub program: String,
    pub args: Vec<String>,
    pub working_dir: String,
    pub env: BTreeMap<String, String>,
}

impl CommandSpec {
    /// 供 UI 预览的命令行文本。含空格或 shell 元字符的参数按双引号包裹。
    pub fn preview(&self) -> String {
        let mut out = quote(&self.program);
        for arg in &self.args {
            out.push(' ');
            out.push_str(&quote(arg));
        }
        out
    }
}

/// 按 Schema 顺序拼装参数数组。
///
/// 顺序固定为 Schema 声明顺序，同一个预设每次预览结果一致，便于用户核对。
pub fn build(
    engine: &Engine,
    model_path: Option<&str>,
    values: &BTreeMap<String, Value>,
) -> Result<CommandSpec, String> {
    if engine.executable.trim().is_empty() {
        return Err("引擎可执行文件路径为空".into());
    }
    if engine.working_dir.trim().is_empty() {
        return Err("工作目录为空：多数引擎依赖相对路径查找资源，必须显式指定".into());
    }

    let (program, mut args) = match engine.interpreter.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        // 解释器场景：解释器是 program，引擎脚本作为第一个参数
        Some(interp) => (interp.to_string(), vec![engine.executable.clone()]),
        None => (engine.executable.clone(), Vec::new()),
    };

    for def in &engine.params {
        if def.source == ParamSource::Model {
            if let Some(path) = model_path.map(str::trim).filter(|p| !p.is_empty()) {
                args.push(def.key.clone());
                args.push(path.to_string());
            }
            // 未选模型时跳过该参数，而不是拼出空值
            continue;
        }

        let Some(value) = def.effective(values) else {
            continue;
        };

        match def.kind {
            ParamKind::Boolean => {
                if is_truthy(value) {
                    args.push(def.key.clone());
                }
            }
            ParamKind::Integer => {
                if let Some(text) = format_integer(value) {
                    args.push(def.key.clone());
                    args.push(text);
                }
            }
            ParamKind::Number => {
                if let Some(text) = format_number(value) {
                    args.push(def.key.clone());
                    args.push(text);
                }
            }
            ParamKind::String | ParamKind::Enum | ParamKind::Path => {
                args.push(def.key.clone());
                args.push(as_text(value));
            }
        }
    }

    Ok(CommandSpec {
        program,
        args,
        working_dir: engine.working_dir.clone(),
        env: engine.env.clone(),
    })
}

fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => matches!(s.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "on"),
        _ => false,
    }
}

fn format_integer(value: &Value) -> Option<String> {
    match value {
        Value::Number(n) => Some(
            n.as_i64()
                .map(|i| i.to_string())
                .or_else(|| n.as_f64().map(|f| (f.round() as i64).to_string()))
                .unwrap_or_else(|| n.to_string()),
        ),
        Value::String(s) => {
            let t = s.trim();
            t.parse::<i64>().ok().map(|i| i.to_string()).or_else(|| t.parse::<f64>().ok().map(|f| (f.round() as i64).to_string()))
        }
        _ => None,
    }
}

fn format_number(value: &Value) -> Option<String> {
    match value {
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) => s.trim().parse::<f64>().ok().map(|f| f.to_string()),
        _ => None,
    }
}

fn as_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// 预览用引号处理。只影响展示，不参与执行。
fn quote(raw: &str) -> String {
    if raw.is_empty() {
        return "\"\"".to_string();
    }
    let needs = raw
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '&' | '|' | '<' | '>' | '^' | '(' | ')'));
    if !needs {
        return raw.to_string();
    }
    format!("\"{}\"", raw.replace('"', "\\\""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::params::{llama_cpp_preset, ParamSource, PathKind};

    fn engine_with(params: Vec<crate::domain::params::ParamDef>) -> Engine {
        Engine {
            id: 1,
            name: "llama".into(),
            executable: "C:\\Program Files\\llama\\llama-server.exe".into(),
            working_dir: "C:\\Program Files\\llama".into(),
            interpreter: None,
            env: BTreeMap::new(),
            params,
            created_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    fn bool_def() -> crate::domain::params::ParamDef {
        crate::domain::params::ParamDef {
            key: "--mlock".into(),
            label: "锁定内存".into(),
            kind: ParamKind::Boolean,
            default: Some(Value::Bool(true)),
            group: "基础设置".into(),
            description: None,
            options: vec![],
            min: None,
            max: None,
            step: None,
            path_kind: None,
            source: ParamSource::Cli,
        }
    }

    #[test]
    fn 布尔参数为真时只输出开关名() {
        let engine = engine_with(vec![bool_def()]);
        let spec = build(&engine, None, &BTreeMap::new()).unwrap();
        assert_eq!(spec.args, vec!["--mlock".to_string()]);
        // 布尔开关不应拼出 "--mlock true"
        assert!(!spec.args.contains(&"true".to_string()), "布尔开关不能带值");
    }

    #[test]
    fn 布尔参数显式为假时完全不出现在命令里() {
        let engine = engine_with(vec![bool_def()]);
        let mut values = BTreeMap::new();
        values.insert("--mlock".to_string(), Value::Bool(false));
        let spec = build(&engine, None, &values).unwrap();
        assert!(spec.args.is_empty(), "false 不应产生任何参数，实际：{:?}", spec.args);
    }

    #[test]
    fn 参数顺序与_schema_声明顺序一致() {
        let engine = engine_with(llama_cpp_preset());
        let spec = build(&engine, Some("/models/a.gguf"), &BTreeMap::new()).unwrap();
        let order: Vec<&str> = spec.args.iter().filter(|a| a.starts_with('-')).map(|s| s.as_str()).collect();
        assert_eq!(
            order,
            vec![
                "-m",
                "--host",
                "--port",
                "-c",
                "-ngl",
                "-t",
                "-b",
                "--jinja",
                "--mmap",
                "--temp",
                "--top-p",
                "--top-k",
                "--repeat-penalty",
                "-ctk",
                "-ctv"
            ]
        );
    }

    #[test]
    fn 模板默认值能拼出_llama_server_的典型命令() {
        // 对应用户日常手写的：llama-server.exe -m <model> -c 8192 -ngl 99 --port 8080
        let engine = engine_with(llama_cpp_preset());
        let spec = build(&engine, Some("D:\\models\\qwen2.5-7b-q4_k_m.gguf"), &BTreeMap::new()).unwrap();
        let joined = spec.args.join(" ");
        assert!(joined.contains("-m D:\\models\\qwen2.5-7b-q4_k_m.gguf"), "模型参数拼接错误：{joined}");
        assert!(joined.contains("-c 8192"), "上下文默认值应为 8192：{joined}");
        assert!(joined.contains("-ngl 99"), "GPU 层数默认值应为 99：{joined}");
        assert!(joined.contains("--port 8080"), "端口默认值应为 8080：{joined}");
        assert_eq!(spec.working_dir, engine.working_dir, "必须带上工作目录");
    }

    #[test]
    fn basalt_预设能拼出带_python_与_mtp_草稿的命令() {
        use crate::domain::params::basalt_preset;
        let mut engine = engine_with(basalt_preset());
        engine.working_dir = "D:\\basalt".into();

        let spec = build(&engine, Some("D:\\models\\qwen.basalt"), &BTreeMap::new()).unwrap();
        let joined = spec.args.join(" ");

        assert!(joined.contains("--model D:\\models\\qwen.basalt"), "模型路径必须注入：{joined}");
        assert!(joined.contains("--drafter mtp"), "默认草稿方式为 mtp：{joined}");
        assert!(joined.contains("--kv f16"), "KV 缓存默认 f16：{joined}");
        assert!(joined.contains("--python python"), "必须带上 Python 解释器：{joined}");
        // 专家权重映射默认开启，所以开关名必须出现
        assert!(spec.args.iter().any(|a| a == "--mmap-experts"));
        assert_eq!(spec.working_dir, "D:\\basalt", "启动必须使用 Basalt 的工作目录");
    }

    #[test]
    fn 模型路径注入到来源为模型的参数且保持整体一个参数() {
        let engine = engine_with(llama_cpp_preset());
        let model = "D:\\我的 模型\\qwen q4.gguf";
        let spec = build(&engine, Some(model), &BTreeMap::new()).unwrap();
        let idx = spec.args.iter().position(|a| a == "-m").unwrap();
        assert_eq!(spec.args[idx + 1], model, "含空格与中文的路径必须原样作为单个参数");
        // 预览时才加引号
        assert!(spec.preview().contains("\"D:\\我的 模型\\qwen q4.gguf\""));
    }

    #[test]
    fn 未选择模型时不输出空的模型参数() {
        let engine = engine_with(llama_cpp_preset());
        let spec = build(&engine, None, &BTreeMap::new()).unwrap();
        assert!(!spec.args.contains(&"-m".to_string()));
        assert!(!spec.args.contains(&"".to_string()));
    }

    #[test]
    fn 整数参数不会输出浮点尾巴() {
        let engine = engine_with(llama_cpp_preset());
        let mut values = BTreeMap::new();
        values.insert("--port".to_string(), Value::from(8080.0));
        let spec = build(&engine, None, &values).unwrap();
        let idx = spec.args.iter().position(|a| a == "--port").unwrap();
        assert_eq!(spec.args[idx + 1], "8080", "整数不能渲染成 8080.0");
    }

    #[test]
    fn 有解释器时解释器作为程序且脚本为其首个参数() {
        let mut engine = engine_with(vec![]);
        engine.interpreter = Some("python".into());
        let spec = build(&engine, None, &BTreeMap::new()).unwrap();
        assert_eq!(spec.program, "python");
        assert_eq!(spec.args, vec![engine.executable.clone()]);
    }

    #[test]
    fn 工作目录为空时必须拒绝构建() {
        let mut engine = engine_with(vec![]);
        engine.working_dir = "  ".into();
        let err = build(&engine, None, &BTreeMap::new()).unwrap_err();
        assert!(err.contains("工作目录"), "空工作目录必须报错，实际：{err}");
    }

    #[test]
    fn 用户输入不会拆成多个参数() {
        // 注入尝试只能停留在一个参数内部，不会变成独立 token
        let def = crate::domain::params::ParamDef {
            key: "--template".into(),
            label: "模板".into(),
            kind: ParamKind::String,
            default: None,
            group: "基础设置".into(),
            description: None,
            options: vec![],
            min: None,
            max: None,
            step: None,
            path_kind: None,
            source: ParamSource::Cli,
        };
        let engine = engine_with(vec![def]);
        let mut values = BTreeMap::new();
        values.insert("--template".to_string(), Value::from("x & del /f /q C:\\"));
        let spec = build(&engine, None, &values).unwrap();
        assert_eq!(spec.args.len(), 2, "恶意字符串必须保持为单个参数");
        assert_eq!(spec.args[1], "x & del /f /q C:\\");
    }

    #[test]
    fn 路径参数缺少_path_kind_时_schema_校验失败() {
        let def = crate::domain::params::ParamDef {
            key: "--lora".into(),
            label: "LoRA".into(),
            kind: ParamKind::Path,
            default: None,
            group: "基础设置".into(),
            description: None,
            options: vec![],
            min: None,
            max: None,
            step: None,
            path_kind: None,
            source: ParamSource::Cli,
        };
        let raw = serde_json::to_string(&vec![def]).unwrap();
        assert!(super::super::params::parse_schema(&raw).is_err());
        let _ = PathKind::File;
    }
}
