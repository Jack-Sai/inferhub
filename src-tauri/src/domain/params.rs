//! 参数 Schema：用 JSON 描述引擎的 CLI 参数，UI 据此生成分组表单。

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ParamKind {
    String,
    Integer,
    Number,
    Boolean,
    /// 枚举：取值必须落在 `options` 内，UI 渲染成下拉框。
    Enum,
    /// 文件或目录路径，UI 提供选择器。
    Path,
}

/// 参数取值来源。`Model` 表示该参数由所选模型路径填充，而不是用户手填。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ParamSource {
    #[default]
    Cli,
    Model,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PathKind {
    File,
    Dir,
}

fn default_group() -> String {
    "基础设置".to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParamDef {
    /// CLI 参数名，如 `--ctx-size`。
    pub key: String,
    pub label: String,
    pub kind: ParamKind,
    #[serde(default)]
    pub default: Option<Value>,
    #[serde(default = "default_group")]
    pub group: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub step: Option<f64>,
    /// `kind = path` 时指明选文件还是选目录。
    #[serde(default)]
    pub path_kind: Option<PathKind>,
    #[serde(default)]
    pub source: ParamSource,
}

impl ParamDef {
    /// 取实际生效的值：用户填的值优先，缺省回落到 Schema 默认值。
    pub fn effective<'a>(&'a self, values: &'a std::collections::BTreeMap<String, Value>) -> Option<&'a Value> {
        match values.get(&self.key) {
            Some(v) if !is_blank(v) => Some(v),
            _ => self.default.as_ref().filter(|v| !is_blank(v)),
        }
    }
}

/// 空串与 null 都视为"未设置"，避免拼出 `--model ""` 这类无效参数。
fn is_blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        _ => false,
    }
}

/// 解析并校验 Schema。重复 key 会让命令里出现互相覆盖的参数，直接拒绝。
pub fn parse_schema(raw: &str) -> Result<Vec<ParamDef>, String> {
    let defs: Vec<ParamDef> = serde_json::from_str(raw).map_err(|e| format!("参数 Schema 解析失败：{e}"))?;
    let mut seen = std::collections::HashSet::new();
    for def in &defs {
        if def.key.trim().is_empty() {
            return Err("参数 key 不能为空".to_string());
        }
        if !seen.insert(def.key.as_str()) {
            return Err(format!("参数 key 重复：{}", def.key));
        }
        if def.kind == ParamKind::Enum && def.options.is_empty() {
            return Err(format!("枚举参数 {} 缺少 options", def.key));
        }
        if matches!(def.kind, ParamKind::Path) && def.source == ParamSource::Cli && def.path_kind.is_none() {
            return Err(format!("路径参数 {} 需要指明 pathKind", def.key));
        }
    }
    Ok(defs)
}

/// 内置的 llama.cpp (`llama-server`) 参数模板。
///
/// 参数名一律用 llama.cpp 的短形式（`-m` / `-c` / `-ngl`），与官方文档和社区启动
/// 脚本一致，便于用户对照自己的命令。长参数名写在 `label` 与 `description` 里。
///
/// 刻意不内置 `-fa`：新版 llama.cpp 需要 `-fa on|off|auto` 带值，旧版是纯开关，
/// 按布尔值拼装必然在其中一侧报错，交给用户按自己的版本添加。
pub fn llama_cpp_preset() -> Vec<ParamDef> {
    let def = |key: &str, label: &str, kind: ParamKind, group: &str, default: Option<Value>| ParamDef {
        key: key.to_string(),
        label: label.to_string(),
        kind,
        default,
        group: group.to_string(),
        description: None,
        options: vec![],
        min: None,
        max: None,
        step: None,
        path_kind: None,
        source: ParamSource::Cli,
    };

    vec![
        ParamDef {
            source: ParamSource::Model,
            path_kind: Some(PathKind::File),
            description: Some("由所选模型自动填充，对应 --model".to_string()),
            ..def("-m", "模型路径", ParamKind::Path, "基础设置", None)
        },
        ParamDef {
            description: Some("监听地址，0.0.0.0 允许局域网访问".to_string()),
            ..def("--host", "监听地址", ParamKind::String, "基础设置", Some(Value::from("127.0.0.1")))
        },
        ParamDef {
            description: Some("启动前会检测该端口是否被占用".to_string()),
            min: Some(1.0),
            max: Some(65535.0),
            step: Some(1.0),
            ..def("--port", "监听端口", ParamKind::Integer, "基础设置", Some(Value::from(8080)))
        },
        ParamDef {
            description: Some("上下文窗口大小，对应 --ctx-size".to_string()),
            min: Some(512.0),
            max: Some(1048576.0),
            step: Some(512.0),
            ..def("-c", "上下文长度", ParamKind::Integer, "基础设置", Some(Value::from(8192)))
        },
        ParamDef {
            description: Some(
                "卸载到 GPU 的层数，对应 --n-gpu-layers；无可用 GPU 时 llama.cpp 会自动忽略".to_string(),
            ),
            min: Some(0.0),
            max: Some(999.0),
            step: Some(1.0),
            ..def("-ngl", "GPU 卸载层数", ParamKind::Integer, "显存卸载", Some(Value::from(99)))
        },
        ParamDef {
            min: Some(1.0),
            max: Some(256.0),
            step: Some(1.0),
            ..def("-t", "线程数", ParamKind::Integer, "并发调度", Some(Value::from(8)))
        },
        ParamDef {
            min: Some(1.0),
            max: Some(8192.0),
            step: Some(1.0),
            ..def("-b", "批大小", ParamKind::Integer, "并发调度", Some(Value::from(512)))
        },
        ParamDef {
            description: Some("使用模型自带的 Jinja 对话模板，工具调用依赖它".to_string()),
            ..def("--jinja", "Jinja 模板", ParamKind::Boolean, "对话模板", Some(Value::from(true)))
        },
        ParamDef {
            description: Some("内存映射加载模型，关闭后走普通读盘（内存占用更高）".to_string()),
            ..def("--mmap", "内存映射", ParamKind::Boolean, "内存与映射", Some(Value::from(true)))
        },
        ParamDef {
            min: Some(0.0),
            max: Some(2.0),
            step: Some(0.05),
            ..def("--temp", "温度", ParamKind::Number, "采样", Some(Value::from(0.8)))
        },
        ParamDef {
            min: Some(0.0),
            max: Some(1.0),
            step: Some(0.01),
            ..def("--top-p", "Top-P", ParamKind::Number, "采样", Some(Value::from(0.95)))
        },
        ParamDef {
            min: Some(0.0),
            max: Some(200.0),
            step: Some(1.0),
            ..def("--top-k", "Top-K", ParamKind::Integer, "采样", Some(Value::from(40)))
        },
        ParamDef {
            min: Some(0.0),
            max: Some(2.0),
            step: Some(0.01),
            ..def("--repeat-penalty", "重复惩罚", ParamKind::Number, "采样", Some(Value::from(1.1)))
        },
        ParamDef {
            options: vec!["f16".into(), "q8_0".into(), "q4_0".into()],
            ..def("-ctk", "K 缓存类型", ParamKind::Enum, "KV 缓存", Some(Value::from("f16")))
        },
        ParamDef {
            options: vec!["f16".into(), "q8_0".into(), "q4_0".into()],
            ..def("-ctv", "V 缓存类型", ParamKind::Enum, "KV 缓存", Some(Value::from("f16")))
        },
        ParamDef {
            // 预留：并非所有 llama.cpp 构建都支持，默认关闭，避免用户一升级就启动失败
            description: Some("预留：多 token 预测（MTP）。当前版本可能不支持，开启前请确认".to_string()),
            ..def("--mtp", "MTP 预留开关", ParamKind::Boolean, "高级（预留）", Some(Value::from(false)))
        },
    ]
}

/// Basalt 后端的参数模板。
///
/// 与 llama.cpp 的差别集中在显存/专家权重与 Python 运行时：`--mmap-experts` 控制 MoE
/// 专家权重的内存映射，`--drafter mtp` 启用 MTP 草稿，`--python` 指定运行环境。
/// 刻意保留 `--host` / `--port`：端口预检与 WebUI 按钮都依赖这两个参数。
pub fn basalt_preset() -> Vec<ParamDef> {
    let def = |key: &str, label: &str, kind: ParamKind, group: &str, default: Option<Value>| ParamDef {
        key: key.to_string(),
        label: label.to_string(),
        kind,
        default,
        group: group.to_string(),
        description: None,
        options: vec![],
        min: None,
        max: None,
        step: None,
        path_kind: None,
        source: ParamSource::Cli,
    };

    vec![
        ParamDef {
            source: ParamSource::Model,
            path_kind: Some(PathKind::File),
            description: Some("由所选模型自动填充，支持 .basalt 与 .gguf".to_string()),
            ..def("--model", "模型路径", ParamKind::Path, "基础设置", None)
        },
        ParamDef {
            description: Some("监听地址，0.0.0.0 允许局域网访问".to_string()),
            ..def("--host", "监听地址", ParamKind::String, "基础设置", Some(Value::from("127.0.0.1")))
        },
        ParamDef {
            description: Some("启动前会检测该端口是否被占用".to_string()),
            min: Some(1.0),
            max: Some(65535.0),
            step: Some(1.0),
            ..def("--port", "监听端口", ParamKind::Integer, "基础设置", Some(Value::from(8080)))
        },
        ParamDef {
            description: Some("KV 缓存精度，降低可省显存但可能影响长上下文质量".to_string()),
            options: vec!["f16".into(), "q8_0".into(), "q4_0".into()],
            ..def("--kv", "KV 缓存精度", ParamKind::Enum, "显存与专家", Some(Value::from("f16")))
        },
        ParamDef {
            description: Some("MoE 专家权重使用内存映射加载，显著降低启动内存峰值".to_string()),
            ..def(
                "--mmap-experts",
                "专家权重映射",
                ParamKind::Boolean,
                "显存与专家",
                Some(Value::from(true)),
            )
        },
        ParamDef {
            description: Some("草稿方式；mtp 使用多 token 预测加速解码".to_string()),
            options: vec!["none".into(), "mtp".into()],
            ..def("--drafter", "草稿方式", ParamKind::Enum, "解码加速", Some(Value::from("mtp")))
        },
        ParamDef {
            description: Some("Python 解释器路径或 PATH 中的命令名（如 python）；启动前会校验".to_string()),
            ..def("--python", "Python 解释器", ParamKind::String, "运行环境", Some(Value::from("python")))
        },
    ]
}

/// 是否为 Basalt 引擎：靠模板独有的参数识别，避免再引入一个引擎类型字段。
pub fn is_basalt(defs: &[ParamDef]) -> bool {
    defs.iter().any(|d| d.key == "--mmap-experts" || d.key == "--drafter")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_解析应拒绝重复参数名() {
        let raw = r#"[
            {"key":"--port","label":"端口","kind":"integer"},
            {"key":"--port","label":"端口2","kind":"integer"}
        ]"#;
        let err = parse_schema(raw).unwrap_err();
        assert!(err.contains("重复"), "重复 key 必须被拒绝，实际：{err}");
    }

    #[test]
    fn 枚举参数缺少选项时应报错() {
        let raw = r#"[{"key":"--cache","label":"缓存","kind":"enum"}]"#;
        assert!(parse_schema(raw).is_err(), "enum 无 options 无法渲染下拉框，应当拒绝");
    }

    #[test]
    fn 内置模板可被自身校验通过() {
        for preset in [llama_cpp_preset(), basalt_preset()] {
            let raw = serde_json::to_string(&preset).unwrap();
            parse_schema(&raw).expect("内置模板必须自洽");
        }
        let defs = parse_schema(&serde_json::to_string(&llama_cpp_preset()).unwrap()).unwrap();
        assert_eq!(defs.len(), 16);
        // 模型参数必须来自模型选择，而不是用户手填
        let model = defs.iter().find(|d| d.key == "-m").unwrap();
        assert_eq!(model.source, ParamSource::Model);
        assert_eq!(model.path_kind, Some(PathKind::File));
    }

    #[test]
    fn 内置模板覆盖_llama_cpp_的关键参数() {
        let keys: Vec<String> = llama_cpp_preset().into_iter().map(|d| d.key).collect();
        for required in ["-m", "-c", "-ngl", "--port"] {
            assert!(keys.contains(&required.to_string()), "模板缺少关键参数 {required}，实际：{keys:?}");
        }
        // 端口默认值必须是 llama.cpp 的惯例端口，否则用户每次都要手改
        let port = llama_cpp_preset().into_iter().find(|d| d.key == "--port").unwrap();
        assert_eq!(port.default, Some(Value::from(8080)));
    }

    #[test]
    fn 采样与模板类参数带上了合理默认值() {
        let preset = llama_cpp_preset();
        let get = |key: &str| preset.iter().find(|d| d.key == key).cloned().unwrap();

        // 布尔开关默认必须为 true，false 时根本不会出现在命令行里
        assert_eq!(get("--jinja").default, Some(Value::from(true)), "Jinja 默认应开启");
        assert_eq!(get("--mmap").default, Some(Value::from(true)), "内存映射默认应开启");

        assert_eq!(get("--temp").default, Some(Value::from(0.8)));
        assert_eq!(get("--top-p").default, Some(Value::from(0.95)));
        assert_eq!(get("--top-k").default, Some(Value::from(40)));
        assert_eq!(get("--repeat-penalty").default, Some(Value::from(1.1)));

        // 预留参数默认关闭：并非所有构建都认识它，开着会让启动直接失败
        assert_eq!(get("--mtp").default, Some(Value::from(false)));
    }

    #[test]
    fn basalt_模板包含专属参数且能识别出引擎类型() {
        let preset = basalt_preset();
        let keys: Vec<&str> = preset.iter().map(|d| d.key.as_str()).collect();
        for required in ["--kv", "--mmap-experts", "--drafter", "--python"] {
            assert!(keys.contains(&required), "Basalt 模板缺少 {required}，实际：{keys:?}");
        }

        let drafter = preset.iter().find(|d| d.key == "--drafter").unwrap();
        assert_eq!(drafter.default, Some(Value::from("mtp")), "默认使用 MTP 草稿");
        assert!(drafter.options.contains(&"mtp".to_string()));

        assert!(is_basalt(&preset), "Basalt 模板必须被识别");
        assert!(!is_basalt(&llama_cpp_preset()), "llama.cpp 模板不能被误判为 Basalt");
    }

    #[test]
    fn 用户值优先于默认值且空串回落到默认() {
        let def = ParamDef {
            key: "--threads".into(),
            label: "线程".into(),
            kind: ParamKind::Integer,
            default: Some(Value::from(8)),
            group: "并发调度".into(),
            description: None,
            options: vec![],
            min: None,
            max: None,
            step: None,
            path_kind: None,
            source: ParamSource::Cli,
        };
        let mut values = std::collections::BTreeMap::new();
        values.insert("--threads".to_string(), Value::from(16));
        assert_eq!(def.effective(&values), Some(&Value::from(16)));

        values.insert("--threads".to_string(), Value::from(""));
        assert_eq!(def.effective(&values), Some(&Value::from(8)), "空串应回落到默认值");
    }
}
