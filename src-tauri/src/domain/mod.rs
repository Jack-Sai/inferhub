//! 领域层：实体定义、参数 Schema 与命令行构建。
//!
//! 这一层不依赖 Tauri 与数据库，是纯逻辑，便于单测覆盖参数拼接这类易错环节。

pub mod command;
pub mod params;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use params::ParamDef;

/// 推理引擎注册项。
///
/// `working_dir` 是必填字段：多数引擎会按相对路径查找 tokenizer、模板等资源，
/// 只给可执行文件绝对路径在跨目录启动时会失败。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Engine {
    pub id: i64,
    pub name: String,
    pub executable: String,
    pub working_dir: String,
    /// 可选的解释器（Python / Node 等），存在时以 `interpreter <executable>` 形式拉起。
    pub interpreter: Option<String>,
    pub env: BTreeMap<String, String>,
    pub params: Vec<ParamDef>,
    pub created_at: String,
}

/// 新建引擎时的入参（尚无 id）。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineDraft {
    pub name: String,
    pub executable: String,
    pub working_dir: String,
    #[serde(default)]
    pub interpreter: Option<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub params: Vec<ParamDef>,
}

/// 模型文件注册项。元数据在导入时由文件系统读取并落库。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: i64,
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    /// 容器格式，如 gguf / safetensors / strata。
    pub format: String,
    /// 量化类型，如 Q4_K_M；无法识别时为 None。
    pub quant: Option<String>,
    /// 归属的引擎类型标签，用于按引擎筛选模型。
    pub engine_kind: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDraft {
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub engine_kind: Option<String>,
}

/// 启动预设：引擎 + 模型 + 一组参数值。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: i64,
    pub name: String,
    pub engine_id: i64,
    pub model_id: Option<i64>,
    pub params: BTreeMap<String, Value>,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileDraft {
    pub name: String,
    pub engine_id: i64,
    #[serde(default)]
    pub model_id: Option<i64>,
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
}

/// 进程生命周期状态。UI 用它驱动状态灯与按钮可用性。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ProcessStatus {
    #[default]
    Idle,
    Starting,
    Running {
        pid: u32,
        since_ms: i64,
    },
    Stopping {
        pid: u32,
    },
    Exited {
        code: Option<i32>,
        duration_ms: i64,
    },
    /// 非 0 退出。`oom` 表示日志中命中显存/内存耗尽特征。
    Crashed {
        code: Option<i32>,
        oom: bool,
        message: String,
        /// 崩溃前最后几行 stderr。前端直接展示，用户不用翻日志就能看到原因
        /// （比如 `error: unable to load model from file`）。
        stderr_tail: Vec<String>,
    },
}

/// 一次启动请求：由预设展开成引擎定义 + 模型路径 + 参数值。
#[derive(Debug, Clone)]
pub struct LaunchPlan {
    pub profile_id: i64,
    pub engine: Engine,
    pub model_path: Option<String>,
    pub params: BTreeMap<String, Value>,
}
