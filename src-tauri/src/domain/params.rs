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

/// 内置的 llama.cpp 参数模板：新建引擎时可直接采用，省去手写 Schema。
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
            description: Some("由所选模型自动填充".to_string()),
            ..def("--model", "模型文件", ParamKind::Path, "基础设置", None)
        },
        ParamDef {
            description: Some("本地 API 监听端口，启动前会做占用检测".to_string()),
            min: Some(1.0),
            max: Some(65535.0),
            step: Some(1.0),
            ..def("--port", "监听端口", ParamKind::Integer, "基础设置", Some(Value::from(8080)))
        },
        ParamDef {
            description: Some("监听地址，0.0.0.0 允许局域网访问".to_string()),
            ..def("--host", "监听地址", ParamKind::String, "基础设置", Some(Value::from("127.0.0.1")))
        },
        ParamDef {
            min: Some(512.0),
            max: Some(1048576.0),
            step: Some(512.0),
            ..def("--ctx-size", "上下文长度", ParamKind::Integer, "基础设置", Some(Value::from(4096)))
        },
        ParamDef {
            min: Some(1.0),
            max: Some(64.0),
            step: Some(1.0),
            ..def("--n-gpu-layers", "GPU 卸载层数", ParamKind::Integer, "显存卸载", Some(Value::from(0)))
        },
        ParamDef {
            min: Some(1.0),
            max: Some(64.0),
            step: Some(1.0),
            ..def("--threads", "线程数", ParamKind::Integer, "并发调度", Some(Value::from(8)))
        },
        ParamDef {
            min: Some(1.0),
            max: Some(512.0),
            step: Some(1.0),
            ..def("--batch-size", "批大小", ParamKind::Integer, "并发调度", Some(Value::from(512)))
        },
        ParamDef {
            ..def("--flash-attn", "Flash Attention", ParamKind::Boolean, "KV 缓存", Some(Value::from(true)))
        },
        ParamDef {
            options: vec![
                "f16".into(),
                "q8_0".into(),
                "q4_0".into(),
            ],
            ..def("--cache-type-k", "K 缓存类型", ParamKind::Enum, "KV 缓存", Some(Value::from("f16")))
        },
        ParamDef {
            options: vec![
                "f16".into(),
                "q8_0".into(),
                "q4_0".into(),
            ],
            ..def("--cache-type-v", "V 缓存类型", ParamKind::Enum, "KV 缓存", Some(Value::from("f16")))
        },
    ]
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
        let raw = serde_json::to_string(&llama_cpp_preset()).unwrap();
        let defs = parse_schema(&raw).expect("内置模板必须自洽");
        assert_eq!(defs.len(), 10);
        // 模型参数必须来自模型选择，而不是用户手填
        let model = defs.iter().find(|d| d.key == "--model").unwrap();
        assert_eq!(model.source, ParamSource::Model);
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
