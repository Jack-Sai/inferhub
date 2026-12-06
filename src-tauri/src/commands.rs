//! Tauri 命令层：把领域/持久化/进程能力暴露给前端。
//!
//! 这一层只做编排与校验，不承载业务规则，便于前端行为与单测各自演进。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use tauri::State;

use crate::db::{self, Db};
use crate::domain::command::{self, CommandSpec};
use crate::domain::{Engine, EngineDraft, LaunchPlan, Model, ModelDraft, Profile, ProfileDraft, ProcessStatus};
use crate::error::{AppError, Result};
use crate::monitor::{HardwareSample, MonitorService};
use crate::preflight::{self, Environment, PreflightReport};
use crate::process::{LogBuffer, LogLine, ProcessManager};

pub const MONITOR_INTERVAL: Duration = Duration::from_millis(1000);
/// 项目仓库地址，关于页展示与跳转都用它。
pub const REPOSITORY: &str = "https://github.com/Jack-Sai/inferhub";

pub struct AppState {
    pub db: Arc<Db>,
    /// 数据库真实路径，关于页要展示给用户（排障时第一时间要看它）
    pub db_path: PathBuf,
    pub processes: ProcessManager,
    pub monitor: MonitorService,
    pub logs: Arc<LogBuffer>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    pub license: &'static str,
    pub repository: &'static str,
    pub db_path: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogSnapshot {
    pub lines: Vec<LogLine>,
    pub dropped: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchOutcome {
    pub status: ProcessStatus,
    pub command: String,
}

// ---------- 资源管理 ----------

#[tauri::command]
pub fn list_engines(state: State<'_, AppState>) -> Result<Vec<Engine>> {
    db::engines::list(&state.db)
}

#[tauri::command]
pub fn save_engine(state: State<'_, AppState>, id: Option<i64>, draft: EngineDraft) -> Result<Engine> {
    db::engines::upsert(&state.db, id, &draft)
}

#[tauri::command]
pub fn delete_engine(state: State<'_, AppState>, id: i64) -> Result<()> {
    db::engines::delete(&state.db, id)
}

#[tauri::command]
pub fn list_models(state: State<'_, AppState>) -> Result<Vec<Model>> {
    db::models::list(&state.db)
}

#[tauri::command]
pub fn import_model(state: State<'_, AppState>, draft: ModelDraft) -> Result<Model> {
    db::models::import(&state.db, &draft)
}

/// 批量导入一个目录下的全部 `.gguf`（递归、自动合并分片）。
#[tauri::command]
pub fn import_model_folder(
    state: State<'_, AppState>,
    dir: String,
    engine_kind: Option<String>,
) -> Result<db::models::BulkImportResult> {
    db::models::bulk_import(&state.db, &dir, engine_kind.as_deref())
}

#[tauri::command]
pub fn delete_model(state: State<'_, AppState>, id: i64) -> Result<()> {
    db::models::delete(&state.db, id)
}

#[tauri::command]
pub fn list_profiles(state: State<'_, AppState>) -> Result<Vec<Profile>> {
    db::profiles::list(&state.db)
}

#[tauri::command]
pub fn save_profile(state: State<'_, AppState>, id: Option<i64>, draft: ProfileDraft) -> Result<Profile> {
    db::profiles::upsert(&state.db, id, &draft)
}

#[tauri::command]
pub fn delete_profile(state: State<'_, AppState>, id: i64) -> Result<()> {
    db::profiles::delete(&state.db, id)
}

#[tauri::command]
pub fn list_launch_history(state: State<'_, AppState>, limit: Option<usize>) -> Result<Vec<db::history::LaunchRecord>> {
    db::history::recent(&state.db, limit.unwrap_or(20))
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<BTreeMap<String, String>> {
    db::settings::all(&state.db)
}

#[tauri::command]
pub fn set_setting(state: State<'_, AppState>, key: String, value: String) -> Result<()> {
    db::settings::set(&state.db, &key, &value)
}

/// 内置的 llama.cpp 参数模板，前端"使用模板"按钮直接取用。
#[tauri::command]
pub fn param_preset() -> Vec<crate::domain::params::ParamDef> {
    crate::domain::params::llama_cpp_preset()
}

/// 内置的 Basalt 参数模板。
#[tauri::command]
pub fn basalt_param_preset() -> Vec<crate::domain::params::ParamDef> {
    crate::domain::params::basalt_preset()
}

/// 关于页所需信息。版本取自打包元数据，避免前端与 Cargo.toml 各写一份。
#[tauri::command]
pub fn app_info(app: tauri::AppHandle, state: State<'_, AppState>) -> AppInfo {
    AppInfo {
        version: app.package_info().version.to_string(),
        license: "MIT",
        repository: REPOSITORY,
        db_path: state.db_path.to_string_lossy().to_string(),
    }
}

/// 用系统默认浏览器打开链接。地址来自引擎日志，必须先过白名单校验。
#[tauri::command]
pub fn open_external(url: String) -> Result<()> {
    crate::opener::open(&url)
}

// ---------- 启动前编排 ----------

struct Prepared {
    plan: LaunchPlan,
    spec: CommandSpec,
}

/// `overrides` 用于"参数已改动但尚未保存"时的即时预览，避免为了看一眼命令就先写库。
fn prepare(
    db: &Db,
    profile_id: i64,
    overrides: Option<&BTreeMap<String, Value>>,
) -> Result<Prepared> {
    let profile = db::profiles::get(db, profile_id)?;
    let engine = db::engines::get(db, profile.engine_id)?;
    let model_path = match profile.model_id {
        Some(id) => Some(db::models::get(db, id)?.path),
        None => None,
    };
    let params = match overrides {
        Some(values) => values.clone(),
        None => profile.params,
    };
    let spec = command::build(&engine, model_path.as_deref(), &params).map_err(AppError::Invalid)?;
    Ok(Prepared {
        plan: LaunchPlan {
            profile_id,
            engine,
            model_path,
            params,
        },
        spec,
    })
}

#[tauri::command]
pub fn preview_command(
    state: State<'_, AppState>,
    profile_id: i64,
    params: Option<BTreeMap<String, Value>>,
) -> Result<String> {
    Ok(prepare(&state.db, profile_id, params.as_ref())?.spec.preview())
}

#[tauri::command]
pub fn run_preflight(
    state: State<'_, AppState>,
    profile_id: i64,
    params: Option<BTreeMap<String, Value>>,
) -> Result<PreflightReport> {
    let prepared = prepare(&state.db, profile_id, params.as_ref())?;
    let sample = state.monitor.sample_once();
    let env = Environment {
        available_memory_bytes: sample.mem_total_bytes.saturating_sub(sample.mem_used_bytes),
        gpu_available: sample.gpu.is_some(),
    };
    Ok(preflight::run(
        &prepared.plan.engine,
        prepared.plan.model_path.as_deref(),
        &prepared.plan.params,
        env,
    ))
}

/// 硬件快照，供首屏在没有采样循环时也有数据。
#[tauri::command]
pub fn hardware_snapshot(state: State<'_, AppState>) -> HardwareSample {
    state.monitor.sample_once()
}

// ---------- 进程控制 ----------

#[tauri::command]
pub async fn start_process(state: State<'_, AppState>, profile_id: i64) -> Result<LaunchOutcome> {
    // 启动一律使用已保存的参数：与用户看到的命令预览保持一致
    let prepared = prepare(&state.db, profile_id, None)?;

    // 预检必须在这里再跑一遍：前端可能绕过检查直接触发启动
    let sample = state.monitor.sample_once();
    let env = Environment {
        available_memory_bytes: sample.mem_total_bytes.saturating_sub(sample.mem_used_bytes),
        gpu_available: sample.gpu.is_some(),
    };
    let report = preflight::run(
        &prepared.plan.engine,
        prepared.plan.model_path.as_deref(),
        &prepared.plan.params,
        env,
    );
    if !report.ok {
        return Err(AppError::Preflight(report.blocking_reason()));
    }

    let launch_id = db::history::start(&state.db, Some(profile_id), Some(prepared.plan.engine.id))?;
    // 历史记录失败不应阻断启动，但插入失败时没有 id 可回填，直接放弃该条记录
    state.processes.start(&prepared.spec, Some(launch_id)).await?;

    Ok(LaunchOutcome {
        status: state.processes.status(),
        command: prepared.spec.preview(),
    })
}

#[tauri::command]
pub async fn stop_process(state: State<'_, AppState>) -> Result<ProcessStatus> {
    state.processes.stop().await?;
    Ok(state.processes.status())
}

#[tauri::command]
pub fn process_status(state: State<'_, AppState>) -> ProcessStatus {
    state.processes.status()
}

// ---------- 日志与监控 ----------

#[tauri::command]
pub fn log_snapshot(state: State<'_, AppState>) -> LogSnapshot {
    LogSnapshot {
        lines: state.logs.snapshot(),
        dropped: state.logs.dropped(),
    }
}

#[tauri::command]
pub fn clear_logs(state: State<'_, AppState>) {
    state.logs.clear();
}

/// 必须是 async 命令：同步命令跑在主线程（WebView2 的 IPC 回调线程），
/// 那里没有 Tokio reactor，进入采样循环的 spawn 会 panic 并导致进程中止。
#[tauri::command]
pub async fn start_monitor(state: State<'_, AppState>) -> Result<()> {
    state.monitor.start(MONITOR_INTERVAL).map_err(AppError::Invalid)
}

#[tauri::command]
pub fn stop_monitor(state: State<'_, AppState>) {
    state.monitor.stop();
}
