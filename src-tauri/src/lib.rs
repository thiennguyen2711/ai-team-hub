pub mod cli_runner;
pub mod db;
pub mod handoff;
pub mod models;
pub mod orchestrator;
pub mod router;
pub mod sandbox;
pub mod webview_hub;

use cli_runner::{detect_installed_clis, open_isolated_cli_login_terminal};
use db::HubDb;
use models::{
    AccountProfile, CliDetectionStatus, ConnectionMode, FailoverEvent, NewAccountInput,
    ResourceSnapshot, Schedule, WorkflowPreset, WorkflowRun,
};
use orchestrator::HubEngine;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use sysinfo::{Pid, ProcessesToUpdate, System};
use tauri::{AppHandle, Emitter, Manager, State};
use webview_hub::{
    hibernate_account_webview, hibernate_all_webviews, list_awake_webview_labels,
    wake_isolated_webview,
};

pub struct AppState {
    pub db: Arc<HubDb>,
    pub engine: Arc<HubEngine>,
}

#[tauri::command]
fn get_accounts(state: State<'_, AppState>) -> Result<Vec<AccountProfile>, String> {
    state.db.list_accounts()
}

#[tauri::command]
fn add_account(
    state: State<'_, AppState>,
    input: NewAccountInput,
) -> Result<AccountProfile, String> {
    state.db.add_account(input)
}

#[tauri::command]
fn toggle_account_mode(
    state: State<'_, AppState>,
    id: String,
    mode: ConnectionMode,
) -> Result<(), String> {
    state.db.toggle_account_mode(&id, mode)
}

#[tauri::command]
fn toggle_account_enabled(
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> Result<(), String> {
    state.db.toggle_account_enabled(&id, enabled)
}

#[tauri::command]
fn delete_account(app: AppHandle, state: State<'_, AppState>, id: String) -> Result<(), String> {
    hibernate_account_webview(&app, &id);
    state.db.delete_account(&id)
}

#[tauri::command]
fn clear_cooldown(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.db.clear_account_cooldown(&id)
}

// async: tạo WebView trong lệnh đồng bộ sẽ treo cứng (deadlock) trên Windows
#[tauri::command]
async fn open_account_login(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<String, String> {
    let accounts = state.db.list_accounts()?;
    let acc = accounts
        .into_iter()
        .find(|a| a.id == id)
        .ok_or_else(|| "Không tìm thấy hồ sơ tài khoản".to_string())?;

    match acc.mode {
        ConnectionMode::Cli => {
            open_isolated_cli_login_terminal(&acc)?;
            Ok(format!("Đã mở Terminal đăng nhập cô lập cho `{}`", acc.label))
        }
        ConnectionMode::WebIsolated => {
            let lbl = wake_isolated_webview(&app, &acc, Some("Đăng nhập 1 lần"))?;
            Ok(format!("Đã mở Ngăn Web cô lập `{lbl}`"))
        }
    }
}

#[tauri::command]
async fn wake_web_account(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<String, String> {
    let accounts = state.db.list_accounts()?;
    let acc = accounts
        .into_iter()
        .find(|a| a.id == id)
        .ok_or_else(|| "Không tìm thấy tài khoản".to_string())?;
    wake_isolated_webview(&app, &acc, None)
}

#[tauri::command]
fn hibernate_web_account(app: AppHandle, id: String) -> Result<bool, String> {
    Ok(hibernate_account_webview(&app, &id))
}

#[tauri::command]
fn hibernate_all_web(app: AppHandle) -> Result<usize, String> {
    Ok(hibernate_all_webviews(&app))
}

#[tauri::command]
fn detect_clis() -> Vec<CliDetectionStatus> {
    detect_installed_clis()
}

#[tauri::command]
fn get_presets(state: State<'_, AppState>) -> Result<Vec<WorkflowPreset>, String> {
    state.db.list_presets()
}

#[tauri::command]
fn save_custom_preset(state: State<'_, AppState>, preset: WorkflowPreset) -> Result<(), String> {
    preset.validate()?;
    state.db.save_preset(&preset)
}

#[tauri::command]
fn delete_preset(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.db.delete_preset(&id)
}

#[tauri::command]
fn get_default_workspace() -> Result<String, String> {
    let base = dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("C:\\Projects"));
    let target = base.join("AI-Team-Outputs");
    std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
    Ok(target.to_string_lossy().to_string())
}

#[tauri::command]
fn start_workflow(
    app: AppHandle,
    state: State<'_, AppState>,
    goal: String,
    workspace_dir: String,
    preset_id: String,
    dry_run: bool,
    simulate_failover: bool,
) -> Result<WorkflowRun, String> {
    launch_workflow(
        app,
        &state,
        &goal,
        &workspace_dir,
        &preset_id,
        dry_run,
        simulate_failover,
    )
}

fn launch_workflow(
    app: AppHandle,
    state: &AppState,
    goal: &str,
    workspace_dir: &str,
    preset_id: &str,
    dry_run: bool,
    simulate_failover: bool,
) -> Result<WorkflowRun, String> {
    if goal.trim().is_empty() {
        return Err("Vui lòng nhập mục tiêu / đề bài cần giao cho đội ngũ AI.".into());
    }
    let ws_path = PathBuf::from(workspace_dir.trim());
    std::fs::create_dir_all(&ws_path)
        .map_err(|e| format!("Không thể mở hoặc tạo thư mục dự án: {e}"))?;

    let presets = state.db.list_presets()?;
    let preset = presets
        .into_iter()
        .find(|p| p.id == preset_id)
        .ok_or_else(|| "Không tìm thấy quy trình mẫu đã chọn".to_string())?;
    preset.validate()?;

    let run = state.db.create_run(goal.trim(), &ws_path, &preset, dry_run)?;
    state
        .engine
        .launch_run(app, run.id.clone(), simulate_failover);
    Ok(run)
}

#[tauri::command]
fn get_schedules(state: State<'_, AppState>) -> Result<Vec<Schedule>, String> {
    state.db.list_schedules()
}

#[tauri::command]
fn add_schedule(state: State<'_, AppState>, schedule: Schedule) -> Result<(), String> {
    schedule.validate(chrono::Utc::now().timestamp())?;
    if !state
        .db
        .list_presets()?
        .iter()
        .any(|p| p.id == schedule.preset_id)
    {
        return Err("Không tìm thấy quy trình đã chọn".into());
    }
    state.db.add_schedule(&schedule)
}

#[tauri::command]
fn delete_schedule(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.db.delete_schedule(&id)
}

fn run_due_schedules(app: &AppHandle) {
    let state = app.state::<AppState>();
    let now = chrono::Utc::now().timestamp();
    let mut changed = false;
    for mut s in state.db.list_schedules().unwrap_or_default() {
        if s.runs_left <= 0 || s.next_run_at > now {
            continue;
        }
        if state
            .db
            .has_running_run_in(&s.workspace_dir)
            .unwrap_or(true)
        {
            s.last_note = Some("Đang chờ phiên trước trong thư mục này chạy xong".into());
        } else {
            let stamp = chrono::Local::now().format("%H:%M %d/%m");
            let result = launch_workflow(
                app.clone(),
                &state,
                &s.goal,
                &s.workspace_dir,
                &s.preset_id,
                s.dry_run,
                false,
            );
            s.last_note = Some(match result {
                Ok(_) => format!("Đã chạy lúc {stamp}"),
                Err(e) => format!("Lỗi lúc {stamp}: {e}"),
            });
            s.advance(now);
        }
        let _ = state.db.update_schedule(&s);
        changed = true;
    }
    if changed {
        let _ = app.emit("hub-state-changed", "schedules");
    }
}

#[tauri::command]
fn get_latest_run(state: State<'_, AppState>) -> Result<Option<WorkflowRun>, String> {
    state.db.latest_run()
}

/// Mọi phiên đang chạy, kể cả phiên cũ không còn hiện trên bảng.
#[tauri::command]
fn get_running_runs(state: State<'_, AppState>) -> Result<Vec<WorkflowRun>, String> {
    let ids = state.db.running_run_ids()?;
    Ok(ids.iter().filter_map(|id| state.db.get_run(id).ok().flatten()).collect())
}

#[tauri::command]
fn get_run_by_id(state: State<'_, AppState>, run_id: String) -> Result<Option<WorkflowRun>, String> {
    state.db.get_run(&run_id)
}

#[tauri::command]
fn cancel_run(app: AppHandle, state: State<'_, AppState>, run_id: String) -> Result<(), String> {
    state.engine.cancel_run(&app, &run_id)
}

#[tauri::command]
fn complete_web_step(
    app: AppHandle,
    state: State<'_, AppState>,
    run_id: String,
    task_id: String,
    notes: Option<String>,
    hibernate: bool,
) -> Result<(), String> {
    state
        .engine
        .complete_web_step_internal(&app, &run_id, &task_id, notes, None, hibernate)
}

#[tauri::command]
fn switch_exhausted_web_account(
    app: AppHandle,
    state: State<'_, AppState>,
    run_id: String,
    task_id: String,
) -> Result<(), String> {
    state
        .engine
        .report_web_account_exhausted_and_switch(&app, &run_id, &task_id)
}

#[tauri::command]
fn resume_run(app: AppHandle, state: State<'_, AppState>, run_id: String) -> Result<(), String> {
    state.engine.resume_run(app, &run_id)
}

#[tauri::command]
fn share_handoff_file(
    state: State<'_, AppState>,
    run_id: String,
    task_id: String,
    action: String,
) -> Result<String, String> {
    state
        .engine
        .share_handoff_file(&run_id, &task_id, &action)
}

#[tauri::command]
fn get_failover_events(state: State<'_, AppState>) -> Result<Vec<FailoverEvent>, String> {
    state.db.list_failover_events()
}

#[tauri::command]
fn get_resource_snapshot(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ResourceSnapshot, String> {
    let pid = Pid::from_u32(std::process::id());
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
    let ram_bytes = sys.process(pid).map(|p| p.memory()).unwrap_or(0);
    let app_ram_mb = ((ram_bytes as f64) / (1024.0 * 1024.0) * 10.0).round() / 10.0;

    let awake_labels = list_awake_webview_labels(&app);
    let failovers = state.db.list_failover_events().map(|v| v.len()).unwrap_or(0);

    Ok(ResourceSnapshot {
        app_ram_mb,
        active_cli_workers: state.engine.active_cli_workers.load(Ordering::SeqCst),
        awake_webviews: awake_labels.len(),
        awake_webview_labels: awake_labels,
        total_failovers: failovers,
        max_parallel_workers: state.engine.max_parallel,
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let base_data_dir = dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("AITeamHub");

    let db = Arc::new(
        HubDb::open(base_data_dir).expect("Không thể khởi tạo cơ sở dữ liệu cục bộ SQLite"),
    );
    let engine = HubEngine::new(Arc::clone(&db), 3);

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup({
            let engine_for_setup = Arc::clone(&engine);
            move |app| {
                engine_for_setup.start_downloads_watcher(app.handle().clone());
                engine_for_setup.recover_interrupted_runs(app.handle().clone());
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    loop {
                        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                        run_due_schedules(&handle);
                    }
                });
                Ok(())
            }
        })
        .manage(AppState { db, engine })
        .invoke_handler(tauri::generate_handler![
            get_accounts,
            add_account,
            toggle_account_mode,
            toggle_account_enabled,
            delete_account,
            clear_cooldown,
            open_account_login,
            wake_web_account,
            hibernate_web_account,
            hibernate_all_web,
            detect_clis,
            get_presets,
            save_custom_preset,
            delete_preset,
            get_default_workspace,
            start_workflow,
            get_schedules,
            add_schedule,
            delete_schedule,
            get_latest_run,
            get_run_by_id,
            get_running_runs,
            cancel_run,
            complete_web_step,
            switch_exhausted_web_account,
            resume_run,
            share_handoff_file,
            get_failover_events,
            get_resource_snapshot,
        ])
        .run(tauri::generate_context!())
        .expect("Lỗi khởi chạy ứng dụng AI Team Hub");
}
