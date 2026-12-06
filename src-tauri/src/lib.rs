//! InferHub 应用装配：数据库、进程托管、监控与前端事件桥。

pub mod commands;
pub mod db;
pub mod domain;
pub mod error;
pub mod metrics;
pub mod monitor;
pub mod opener;
pub mod preflight;
pub mod process;
pub mod webui;

use std::sync::Arc;

use tauri::{Emitter, Manager};

use commands::AppState;
use db::Db;
use monitor::{HardwareSample, MonitorService};
use process::{LogBuffer, OnEvent, ProcessEvent, ProcessManager};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let handle = app.handle().clone();
            let data_dir = app.path().app_data_dir()?;
            let db_path = data_dir.join("inferhub.db");
            let db = Arc::new(Db::open(&db_path)?);
            let logs = Arc::new(LogBuffer::default());

            // 进程事件出口：日志入环形缓冲、状态与指标推给前端、结束事件落库
            let on_process_event: OnEvent = {
                let handle = handle.clone();
                let logs = logs.clone();
                let db = db.clone();
                Arc::new(move |event: ProcessEvent| match event {
                    ProcessEvent::Log(line) => {
                        // 先入缓冲再推送：前端切页回来能拿到完整历史
                        logs.push(line.clone());
                        let _ = handle.emit("inferhub://log", &line);
                    }
                    ProcessEvent::Status(status) => {
                        let _ = handle.emit("inferhub://process", &status);
                    }
                    ProcessEvent::Metrics(sample) => {
                        let _ = handle.emit("inferhub://metrics", &sample);
                    }
                    ProcessEvent::WebUi(url) => {
                        // 地址变化才上报，前端据此点亮/熄灭「打开 WebUI」
                        let _ = handle.emit("inferhub://webui", &url);
                    }
                    ProcessEvent::Finished {
                        launch_id,
                        code,
                        oom: _,
                        status_label,
                    } => {
                        if let Some(id) = launch_id {
                            // 历史写入失败不影响主流程
                            let _ = db::history::finish(&db, id, code, status_label);
                        }
                    }
                })
            };

            let on_sample = {
                let handle = handle.clone();
                Arc::new(move |sample: HardwareSample| {
                    let _ = handle.emit("inferhub://hardware", &sample);
                })
            };

            app.manage(AppState {
                db,
                db_path,
                processes: ProcessManager::new(on_process_event),
                monitor: MonitorService::new(on_sample),
                logs,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_engines,
            commands::save_engine,
            commands::delete_engine,
            commands::list_models,
            commands::import_model,
            commands::import_model_folder,
            commands::delete_model,
            commands::list_profiles,
            commands::save_profile,
            commands::delete_profile,
            commands::list_launch_history,
            commands::get_settings,
            commands::set_setting,
            commands::param_preset,
            commands::basalt_param_preset,
            commands::app_info,
            commands::open_external,
            commands::preview_command,
            commands::run_preflight,
            commands::hardware_snapshot,
            commands::start_process,
            commands::stop_process,
            commands::process_status,
            commands::log_snapshot,
            commands::clear_logs,
            commands::start_monitor,
            commands::stop_monitor,
        ])
        .build(tauri::generate_context!())
        .expect("初始化 Tauri 应用失败");

    app.run(|app_handle, event| {
        // 防僵尸进程：退出前把托管的子进程树一并终结，避免显存被长期占用
        if matches!(
            event,
            tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit
        ) && let Some(state) = app_handle.try_state::<AppState>()
        {
            state.processes.shutdown_blocking();
            state.monitor.stop();
        }
    });
}
