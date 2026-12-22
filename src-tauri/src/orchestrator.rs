use crate::cli_runner::{execute_cli_task, hidden_command, simulate_step_execution};
use crate::db::HubDb;
use crate::handoff::{compose_prompt, split_summary, write_handoff_file, write_journal};
use crate::models::{ConnectionMode, HandoffPacket, PlatformKind, TaskNode, TaskStatus};
use crate::router::{classify_error_for_failover, select_candidate_accounts};
use crate::sandbox::FileLeaseManager;
use crate::webview_hub::{
    auto_send_prompt, collect_attachments, hibernate_account_webview, wake_isolated_webview,
    watch_reply,
};
use chrono::Utc;
use notify::{Config, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{Notify, Semaphore};

#[derive(Clone)]
pub struct PendingWebWatch {
    pub run_id: String,
    pub task_id: String,
    pub step_key: String,
    pub account_id: String,
    pub workspace_dir: PathBuf,
    pub since: SystemTime,
    /// Lời nhắc có dặn tên file (vd `anh-1.png`): bước chỉ nhận file mang tên đó
    pub named: bool,
}

pub struct HubEngine {
    pub db: Arc<HubDb>,
    pub file_leases: FileLeaseManager,
    pub worker_semaphore: Arc<Semaphore>,
    pub max_parallel: usize,
    pub active_cli_workers: Arc<AtomicUsize>,
    pub scheduler_wakeup: Arc<Notify>,
    pub active_web_watches: Arc<Mutex<HashMap<String, PendingWebWatch>>>,
    _watcher_guard: Mutex<Option<RecommendedWatcher>>,
    /// Mỗi phiên chỉ được có 1 vòng lập lịch, tránh chạy trùng 1 bước
    active_drivers: Mutex<HashSet<String>>,
    /// Giữ trong lúc kiểm tra và nhận ngăn web, để 2 phiên không cùng lúc chiếm 1 tài khoản
    web_claim: Mutex<()>,
}

impl HubEngine {
    pub fn new(db: Arc<HubDb>, max_parallel: usize) -> Arc<Self> {
        let engine = Arc::new(Self {
            db,
            file_leases: FileLeaseManager::new(),
            worker_semaphore: Arc::new(Semaphore::new(max_parallel)),
            max_parallel,
            active_cli_workers: Arc::new(AtomicUsize::new(0)),
            scheduler_wakeup: Arc::new(Notify::new()),
            active_web_watches: Arc::new(Mutex::new(HashMap::new())),
            _watcher_guard: Mutex::new(None),
            active_drivers: Mutex::new(HashSet::new()),
            web_claim: Mutex::new(()),
        });
        engine
    }

    /// Khởi động bộ theo dõi thư mục Tải xuống (Downloads) của Windows để tự động thu gom file nhạc/media từ Suno/Muse ngay khi tải xong.
    pub fn start_downloads_watcher(self: &Arc<Self>, app: AppHandle) {
        let Some(downloads_dir) = dirs::download_dir() else {
            return;
        };
        if !downloads_dir.exists() {
            return;
        }

        let eng_clone = Arc::clone(self);
        let app_clone = app.clone();
        let watcher_res = RecommendedWatcher::new(
            move |res: Result<notify::Event, notify::Error>| {
                if let Ok(event) = res {
                    if matches!(event.kind, EventKind::Create(_) | EventKind::Modify(_)) {
                        for path in event.paths {
                            eng_clone.try_capture_downloaded_file(&app_clone, &path);
                        }
                    }
                }
            },
            Config::default(),
        );

        if let Ok(mut watcher) = watcher_res {
            if watcher
                .watch(&downloads_dir, RecursiveMode::NonRecursive)
                .is_ok()
            {
                if let Ok(mut guard) = self._watcher_guard.lock() {
                    *guard = Some(watcher);
                }
            }
        }
    }

    fn try_capture_downloaded_file(&self, app: &AppHandle, path: &Path) {
        if !path.is_file() {
            return;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            return;
        };
        let ext_lower = ext.to_lowercase();
        // Bỏ qua các file đang tải dở của trình duyệt (.crdownload, .tmp, .part)
        if matches!(ext_lower.as_str(), "crdownload" | "tmp" | "part") {
            return;
        }
        if !matches!(
            ext_lower.as_str(),
            "mp3" | "wav" | "flac" | "m4a" | "ogg" | "mp4" | "mov" | "webm" | "zip"
                | "png" | "jpg" | "jpeg" | "webp" | "gif"
        ) {
            return;
        }
        // Đảm bảo file có dung lượng > 0 byte
        if std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) == 0 {
            return;
        }

        let active_watch = {
            let map = match self.active_web_watches.lock() {
                Ok(m) => m,
                Err(_) => return,
            };
            let created = std::fs::metadata(path).and_then(|m| m.created()).ok();
            let stem = path.file_stem().and_then(|n| n.to_str()).unwrap_or_default();
            pick_watch(map.values(), stem, created).cloned()
        };

        let Some(watch) = active_watch else {
            return;
        };
        let collect = self
            .db
            .get_run(&watch.run_id)
            .ok()
            .flatten()
            .and_then(|run| run.tasks.into_iter().find(|t| t.id == watch.task_id))
            .is_some_and(|t| t.collect_downloads);
        let orig_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("output.bin");
        let media_dir = watch.workspace_dir.join("media");
        let _ = std::fs::create_dir_all(&media_dir);
        let dest_name = format!("{}_{}", watch.step_key, orig_name);
        let dest_path = media_dir.join(&dest_name);

        // Chép trước, nhận bước sau: file vừa xuất hiện có thể còn bị chương trình khác khoá
        // (đang ghi dở). Chép hỏng thì bước vẫn được canh tiếp, sự kiện ghi sau sẽ thử lại.
        if !copy_when_ready(path, &dest_path) {
            return;
        }
        let rel_saved = format!("media/{dest_name}");
        if collect {
            self.add_collected_file(app, &watch, rel_saved, &dest_path);
            return;
        }
        // Bước thường: nhận đúng 1 file rồi xong; ai nhận trước thì bước đó thuộc về người đó
        let claimed = self
            .active_web_watches
            .lock()
            .map(|mut map| map.remove(&watch.task_id).is_some())
            .unwrap_or(false);
        if !claimed {
            return;
        }
        let _ = self.complete_web_step_internal(
            app,
            &watch.run_id,
            &watch.task_id,
            None,
            Some(rel_saved),
            true,
        );
    }

    /// Gom thêm 1 file vào bước đang chờ; bước chỉ xong khi người dùng bấm Hoàn tất.
    fn add_collected_file(
        &self,
        app: &AppHandle,
        watch: &PendingWebWatch,
        rel: String,
        abs: &Path,
    ) {
        let Ok(Some(run)) = self.db.get_run(&watch.run_id) else {
            return;
        };
        let Some(mut task) = run.tasks.into_iter().find(|t| t.id == watch.task_id) else {
            return;
        };
        let abs = abs.to_string_lossy().to_string();
        if task.status != TaskStatus::WaitingWeb || task.output_files.contains(&abs) {
            return;
        }
        task.output_files.push(abs);
        task.handoff
            .get_or_insert_with(HandoffPacket::default)
            .artifacts
            .push(rel);
        let _ = self.db.update_task(&task);
        let _ = app.emit("hub-state-changed", &task.run_id);
    }

    pub fn launch_run(
        self: &Arc<Self>,
        app: AppHandle,
        run_id: String,
        simulate_failover_demo: bool,
    ) {
        let is_new = self
            .active_drivers
            .lock()
            .map(|mut set| set.insert(run_id.clone()))
            .unwrap_or(false);
        if !is_new {
            return;
        }
        let eng = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            Arc::clone(&eng)
                .drive_dag_loop(app, run_id.clone(), simulate_failover_demo)
                .await;
            if let Ok(mut set) = eng.active_drivers.lock() {
                set.remove(&run_id);
            }
        });
    }

    async fn drive_dag_loop(
        self: Arc<Self>,
        app: AppHandle,
        run_id: String,
        mut simulate_failover_once: bool,
    ) {
        let mut in_flight: HashSet<String> = HashSet::new();
        let (done_tx, mut done_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let mut journaled: Vec<TaskStatus> = Vec::new();

        loop {
            let Some(run) = self.db.get_run(&run_id).ok().flatten() else {
                break;
            };
            if run.status == "cancelled" {
                break;
            }

            let states: Vec<TaskStatus> = run.tasks.iter().map(|t| t.status).collect();
            if states != journaled {
                journaled = states;
                write_journal(&run);
            }

            let all_finished = run
                .tasks
                .iter()
                .all(|t| matches!(t.status, TaskStatus::Done | TaskStatus::Failed));
            if all_finished && in_flight.is_empty() {
                let any_failed = run.tasks.iter().any(|t| t.status == TaskStatus::Failed);
                let final_st = if any_failed { "failed" } else { "completed" };
                let _ = self.db.update_run_status(&run_id, final_st);
                let _ = app.emit("hub-state-changed", &run_id);
                break;
            }

            let done_keys: HashSet<String> = run
                .tasks
                .iter()
                .filter(|t| t.status == TaskStatus::Done)
                .map(|t| t.step_key.clone())
                .collect();

            let failed_keys: HashSet<String> = run
                .tasks
                .iter()
                .filter(|t| t.status == TaskStatus::Failed)
                .map(|t| t.step_key.clone())
                .collect();

            // Hủy các bước phía sau nếu bước phụ thuộc bị lỗi hoàn toàn
            for mut task in run.tasks.clone() {
                if task.status == TaskStatus::Pending
                    && task.depends_on.iter().any(|d| failed_keys.contains(d))
                {
                    task.status = TaskStatus::Failed;
                    task.error_note = Some("Bỏ qua do bước phụ thuộc phía trước bị lỗi.".into());
                    let _ = self.db.update_task(&task);
                    let _ = app.emit("hub-state-changed", &run_id);
                }
            }

            // Lọc các đầu việc đủ điều kiện chạy song song trong DAG
            let ready_tasks: Vec<TaskNode> = run
                .tasks
                .iter()
                .filter(|t| {
                    t.status == TaskStatus::Pending
                        && !in_flight.contains(&t.id)
                        && t.depends_on.iter().all(|dep| done_keys.contains(dep))
                })
                .cloned()
                .collect();

            for task in ready_tasks {
                in_flight.insert(task.id.clone());
                let upstream_context = build_compact_upstream_handoff(&run.tasks, &task);
                let trigger_demo_fail = if simulate_failover_once {
                    simulate_failover_once = false;
                    true
                } else {
                    false
                };

                let eng_worker = Arc::clone(&self);
                let app_worker = app.clone();
                let tx = done_tx.clone();
                let goal = run.goal.clone();
                let ws_dir = PathBuf::from(&run.workspace_dir);
                let dry_run = run.dry_run;

                tauri::async_runtime::spawn(async move {
                    eng_worker
                        .execute_single_node(
                            &app_worker,
                            task.clone(),
                            &goal,
                            &ws_dir,
                            &upstream_context,
                            dry_run,
                            trigger_demo_fail,
                        )
                        .await;
                    let _ = tx.send(task.id);
                });
            }

            tokio::select! {
                Some(finished_id) = done_rx.recv() => {
                    in_flight.remove(&finished_id);
                }
                _ = self.scheduler_wakeup.notified() => {}
                _ = tokio::time::sleep(std::time::Duration::from_millis(800)) => {}
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn execute_single_node(
        &self,
        app: &AppHandle,
        mut task: TaskNode,
        goal: &str,
        workspace_dir: &Path,
        upstream_handoff: &HandoffPacket,
        dry_run: bool,
        mut simulate_fail_first_candidate: bool,
    ) {
        let _permit = match self.worker_semaphore.acquire().await {
            Ok(p) => p,
            Err(_) => return,
        };

        let mut tried_ids = HashSet::new();
        let mut previous_failed_label: Option<(String, String)> = None;
        let main_account_id = task.assigned_account_id.clone();
        let all_tasks = self
            .db
            .get_run(&task.run_id)
            .ok()
            .flatten()
            .map(|run| run.tasks)
            .unwrap_or_default();

        loop {
            if self.is_cancelled(&task.run_id) {
                return;
            }
            let accounts = self.db.list_accounts().unwrap_or_default();
            let now = Utc::now().timestamp();
            let candidates = select_candidate_accounts(
                &task.preferred_platforms,
                &accounts,
                now,
                &tried_ids,
                // Bước được chạy lệnh trên máy chỉ làm được bằng CLI: không lấy ngăn web làm phao
                task.expects_download || task.allow_commands,
            );

            // tài khoản chính được chọn trước nếu đang dùng được, không thì theo thứ tự ưu tiên
            let pick = candidates
                .iter()
                .position(|a| Some(&a.id) == main_account_id.as_ref())
                .unwrap_or(0);
            let Some(chosen) = candidates.into_iter().nth(pick) else {
                task.status = TaskStatus::Failed;
                task.error_note = Some(
                    "Không còn tài khoản khả dụng nào trong chuỗi dự phòng (tất cả đang tắt hoặc đang chờ hồi lượt)."
                        .into(),
                );
                let _ = self.db.update_task(&task);
                let _ = app.emit("hub-state-changed", &task.run_id);
                return;
            };

            if let Some((from_lbl, reason)) = previous_failed_label.take() {
                if let Ok(ev) = self.db.record_failover(
                    &task.run_id,
                    &task.title,
                    &from_lbl,
                    &chosen.label,
                    &reason,
                ) {
                    let _ = app.emit("hub-failover", &ev);
                }
            }

            tried_ids.insert(chosen.id.clone());
            task.assigned_account_id = Some(chosen.id.clone());
            task.assigned_account_label = Some(chosen.label.clone());
            task.assigned_mode = Some(chosen.mode);
            task.error_note = None;
            let can_read_files = chosen.mode == ConnectionMode::Cli
                && matches!(chosen.platform, PlatformKind::Claude | PlatformKind::ChatGpt);
            task.prompt_payload = compose_prompt(
                workspace_dir,
                &task,
                &all_tasks,
                upstream_handoff,
                can_read_files,
            );

            // Chế độ Diễn Tập (Dry-Run) xử lý mượt cho cả bước CLI và bước Suno/Muse để kiểm thử toàn luồng
            if dry_run {
                task.status = TaskStatus::Running;
                let _ = self.db.update_task(&task);
                let _ = app.emit("hub-state-changed", &task.run_id);

                let fail_now = simulate_fail_first_candidate;
                simulate_fail_first_candidate = false;

                let simulated =
                    simulate_step_execution(&task.step_key, goal, &chosen, fail_now).await;
                match simulated {
                    Ok(pkt) => {
                        let file = task
                            .target_file
                            .clone()
                            .unwrap_or_else(|| format!("{}-demo.md", task.step_key));
                        let rel_file = format!("_dien-tap/{file}");
                        self.save_step_result(app, task, workspace_dir, Some(rel_file), pkt)
                            .await;
                        return;
                    }
                    Err(err_msg) => {
                        let decision = classify_error_for_failover(&err_msg);
                        previous_failed_label = Some((
                            chosen.label.clone(),
                            format!("[Diễn tập] {}", decision.human_reason),
                        ));
                        continue;
                    }
                }
            }

            // Chế độ Thực Thi Thật
            match chosen.mode {
                ConnectionMode::Cli => {
                    task.status = TaskStatus::Running;
                    let _ = self.db.update_task(&task);
                    let _ = app.emit("hub-state-changed", &task.run_id);

                    self.active_cli_workers.fetch_add(1, Ordering::SeqCst);
                    let cancelled = self.wait_until_cancelled(task.run_id.clone());
                    let res =
                        execute_cli_task(
                        &chosen,
                        workspace_dir,
                        &task.prompt_payload,
                        task.allow_commands,
                        cancelled,
                    )
                            .await;
                    self.active_cli_workers.fetch_sub(1, Ordering::SeqCst);

                    if self.is_cancelled(&task.run_id) {
                        return;
                    }

                    match res {
                        Ok(pkt) => {
                            if let Some(note) = stop_note(&pkt.main_content, workspace_dir) {
                                task.status = TaskStatus::Failed;
                                task.error_note = Some(note);
                                let _ = self.db.update_task(&task);
                                let _ = app.emit("hub-state-changed", &task.run_id);
                                return;
                            }
                            let rel_file = task.target_file.clone();
                            self.save_step_result(app, task, workspace_dir, rel_file, pkt)
                                .await;
                            return;
                        }
                        Err(err_msg) => {
                            let decision = classify_error_for_failover(&err_msg);
                            let _ = self.db.set_account_cooldown(
                                &chosen.id,
                                decision.cooldown_secs,
                                &decision.human_reason,
                            );
                            previous_failed_label =
                                Some((chosen.label.clone(), decision.human_reason));
                            continue;
                        }
                    }
                }
                ConnectionMode::WebIsolated => {
                    let claim = self.web_claim.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(other) = web_account_busy(&self.db, &task.run_id, &chosen.id) {
                        drop(claim);
                        // Trả bước về hàng chờ, vòng lập lịch sẽ thử lại; không giữ chỗ chạy của bước khác
                        let note = format!("Đang chờ phiên \"{other}\" dùng xong {}.", chosen.label);
                        if let Some(mut waiting) = all_tasks.iter().find(|t| t.id == task.id).cloned() {
                            if waiting.error_note.as_ref() != Some(&note) {
                                waiting.error_note = Some(note);
                                let _ = self.db.update_task(&waiting);
                                let _ = app.emit("hub-state-changed", &task.run_id);
                            }
                        }
                        // Vòng lập lịch gọi lại ngay khi hàm này trả về: phải nghỉ ở đây, không thì quay liên tục
                        drop(_permit);
                        tokio::time::sleep(Duration::from_secs(3)).await;
                        return;
                    }
                    // Lưu sẵn dữ liệu bàn giao từ bước trước vào task.handoff để hiển thị Thanh Dán Nhanh 1 Chạm!
                    task.handoff = Some(upstream_handoff.clone());
                    task.status = TaskStatus::WaitingWeb;
                    let _ = self.db.update_task(&task);
                    drop(claim);
                    if let Err(e) = write_handoff_file(workspace_dir, &task) {
                        eprintln!("{e}");
                    }

                    // Đánh thức đúng Ngăn WebView cô lập của tài khoản này!
                    match wake_isolated_webview(app, &chosen, Some(&task.title)) {
                        Ok(_) => {
                            // Bước web không chờ file, không cần dán kết quả (vd Muse đăng bài): gửi xong là xong
                            let finish_on_sent = !task.expects_download && task.target_file.is_none();
                            // Lời nhắc dặn trả lời có ===HET=== (vd Muse viết & đăng): chờ đọc câu trả lời rồi mới chấm xong/lỗi
                            let wait_reply = task.prompt_payload.contains("===HET===");
                            let (run_id, task_id) = (task.run_id.clone(), task.id.clone());
                            let (acc_id, prompt) = (chosen.id.clone(), task.prompt_payload.clone());
                            let note = format!("Đã tự gửi lệnh cho {}.", chosen.label);
                            auto_send_prompt(
                                app,
                                &chosen.id,
                                &task.id,
                                &task.prompt_payload,
                                task.expects_download,
                                collect_attachments(
                                    workspace_dir,
                                    // Lời nhắc của chính bước (mẫu quy trình) cũng được ghi DINH-KEM cố định
                                    &format!(
                                        "{}\n{}\n{}",
                                        task.prompt_payload,
                                        upstream_handoff.main_content,
                                        upstream_handoff.summary
                                    ),
                                ),
                                move |app: &AppHandle| {
                                    if finish_on_sent && wait_reply {
                                        watch_reply(app, &acc_id, &task_id.clone(), &prompt, move |app, res| {
                                            let engine = app.state::<crate::AppState>().engine.clone();
                                            let _ = match res {
                                                Ok(reply) => engine.complete_web_step_internal(
                                                    app, &run_id, &task_id, Some(reply), None, false,
                                                ),
                                                Err(reply) => engine.fail_web_step_internal(
                                                    app,
                                                    &run_id,
                                                    &task_id,
                                                    format!("Trả lời: {}", reply.chars().take(600).collect::<String>()),
                                                ),
                                            };
                                        });
                                    } else if finish_on_sent {
                                        let engine = app.state::<crate::AppState>().engine.clone();
                                        let _ = engine.complete_web_step_internal(
                                            app,
                                            &run_id,
                                            &task_id,
                                            Some(note),
                                            None,
                                            false,
                                        );
                                    }
                                },
                            );
                        }
                        Err(e) => {
                            task.error_note = Some(e);
                            let _ = self.db.update_task(&task);
                        }
                    }

                    // Đăng ký theo dõi tự động bắt file tải xuống (ví dụ nhạc .mp3 từ Suno / Muse)
                    // Chỉ bước chờ tải file mới được canh Downloads, tránh gom nhầm file cá nhân
                    if task.expects_download {
                        if let Ok(mut map) = self.active_web_watches.lock() {
                            map.insert(
                                task.id.clone(),
                                PendingWebWatch {
                                    run_id: task.run_id.clone(),
                                    task_id: task.id.clone(),
                                    step_key: task.step_key.clone(),
                                    account_id: chosen.id.clone(),
                                    workspace_dir: workspace_dir.to_path_buf(),
                                    since: SystemTime::now(),
                                    named: prompt_names_file(&task.prompt_payload, &task.step_key),
                                },
                            );
                        }
                    }

                    let _ = app.emit("hub-state-changed", &task.run_id);
                    return;
                }
            }
        }
    }

    /// Có bước nào (của phiên đang chạy) đang chờ trên ngăn web của tài khoản này không.
    pub fn account_has_waiting_web_task(&self, account_id: &str) -> bool {
        self.db.running_run_ids().unwrap_or_default().iter().any(|run_id| {
            matches!(self.db.get_run(run_id), Ok(Some(run)) if run.tasks.iter().any(|t| {
                t.status == TaskStatus::WaitingWeb
                    && t.assigned_account_id.as_deref() == Some(account_id)
            }))
        })
    }

    fn is_cancelled(&self, run_id: &str) -> bool {
        matches!(self.db.get_run(run_id), Ok(Some(run)) if run.status == "cancelled")
    }

    async fn wait_until_cancelled(&self, run_id: String) {
        while !self.is_cancelled(&run_id) {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    /// Ghi file kết quả; ghi lỗi thì bước báo lỗi thay vì "hoàn thành" mà không có file.
    async fn save_step_result(
        &self,
        app: &AppHandle,
        mut task: TaskNode,
        workspace_dir: &Path,
        rel_file: Option<String>,
        mut pkt: HandoffPacket,
    ) {
        task.status = TaskStatus::Done;
        if let Some(rel) = rel_file {
            match self
                .file_leases
                .write_guarded(workspace_dir, &rel, &pkt.main_content)
                .await
            {
                Ok(saved) => {
                    pkt.artifacts.push(rel);
                    task.output_files.push(saved.to_string_lossy().to_string());
                }
                Err(e) => {
                    task.status = TaskStatus::Failed;
                    task.error_note = Some(format!("Không ghi được file kết quả: {e}"));
                }
            }
        }
        task.handoff = Some(pkt);
        let _ = self.db.update_task(&task);
        let _ = app.emit("hub-state-changed", &task.run_id);
    }

    /// Dừng phiên: đánh dấu hủy (CLI đang chạy tự bị diệt), bỏ canh file và đóng Ngăn Web.
    pub fn cancel_run(&self, app: &AppHandle, run_id: &str) -> Result<(), String> {
        self.db.update_run_status(run_id, "cancelled")?;
        if let Ok(mut map) = self.active_web_watches.lock() {
            map.retain(|_, w| w.run_id != run_id);
        }
        if let Some(run) = self.db.get_run(run_id)? {
            for task in run.tasks {
                if task.status == TaskStatus::WaitingWeb {
                    if let Some(acc_id) = &task.assigned_account_id {
                        // Phiên khác đang dùng chung ngăn web này thì để yên
                        if !self.account_has_waiting_web_task(acc_id) {
                            hibernate_account_webview(app, acc_id);
                        }
                    }
                }
            }
        }
        let _ = app.emit("hub-state-changed", run_id);
        Ok(())
    }

    /// Chạy tiếp: giữ nguyên bước đã xong, làm lại từ chỗ lỗi hoặc bị dừng.
    pub fn resume_run(self: &Arc<Self>, app: AppHandle, run_id: &str) -> Result<(), String> {
        let Some(run) = self.db.get_run(run_id)? else {
            return Err("Không tìm thấy phiên chạy".into());
        };
        if run.status != "failed" && run.status != "cancelled" {
            return Err("Chỉ chạy tiếp được phiên bị lỗi hoặc đã dừng".into());
        }
        if self
            .active_drivers
            .lock()
            .map_err(|e| e.to_string())?
            .contains(run_id)
        {
            return Err("Phiên đang dừng dở, hãy bấm lại sau vài giây".into());
        }
        for mut task in run.tasks {
            if task.status == TaskStatus::Done {
                continue;
            }
            task.status = TaskStatus::Pending;
            task.assigned_account_label = None;
            task.assigned_mode = None;
            task.handoff = None;
            task.error_note = None;
            self.db.update_task(&task)?;
        }
        self.db.update_run_status(run_id, "running")?;
        let _ = app.emit("hub-state-changed", run_id);
        self.launch_run(app, run_id.to_string(), false);
        Ok(())
    }

    /// Chép CHÍNH FILE vào clipboard (Ctrl+V trong ô chat để đính kèm), hoặc mở thư mục để kéo thả.
    pub fn share_handoff_file(
        &self,
        run_id: &str,
        task_id: &str,
        action: &str,
    ) -> Result<String, String> {
        let Some(run) = self.db.get_run(run_id)? else {
            return Err("Không tìm thấy phiên chạy".into());
        };
        let Some(task) = run
            .tasks
            .iter()
            .find(|t| t.id == task_id && t.status == TaskStatus::WaitingWeb)
        else {
            return Err("Bước này không còn chờ kết quả".into());
        };
        let file = write_handoff_file(Path::new(&run.workspace_dir), task)?;
        // Explorer và Set-Clipboard không nhận đường dẫn dạng \\?\
        let file = file.to_string_lossy().replace(r"\\?\UNC\", r"\\").replace(r"\\?\", "");

        if action == "show" {
            let mut cmd = std::process::Command::new("explorer.exe");
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                cmd.raw_arg(format!("/select,\"{file}\""));
            }
            cmd.spawn()
                .map_err(|e| format!("Không mở được thư mục: {e}"))?;
        } else {
            let status = hidden_command("powershell.exe")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "Set-Clipboard -LiteralPath $env:HUB_FILE",
                ])
                .env("HUB_FILE", &file)
                .status()
                .map_err(|e| format!("Không chép được file: {e}"))?;
            if !status.success() {
                return Err("Không chép được file vào bộ nhớ tạm".into());
            }
        }
        Ok(file)
    }

    /// Sau khi mở lại app: bước đang chạy dở báo lỗi, bước chờ tải file được canh tiếp.
    pub fn recover_interrupted_runs(self: &Arc<Self>, app: AppHandle) {
        for run_id in self.db.running_run_ids().unwrap_or_default() {
            let Ok(Some(run)) = self.db.get_run(&run_id) else {
                continue;
            };
            let workspace_dir = PathBuf::from(&run.workspace_dir);
            for mut task in run.tasks {
                if task.status == TaskStatus::Running {
                    task.status = TaskStatus::Failed;
                    task.error_note = Some(
                        "Phần mềm bị đóng khi bước này đang chạy. Hãy giao việc lại.".into(),
                    );
                    let _ = self.db.update_task(&task);
                } else if task.status == TaskStatus::WaitingWeb && task.expects_download {
                    if let Ok(mut map) = self.active_web_watches.lock() {
                        map.insert(
                            task.id.clone(),
                            PendingWebWatch {
                                run_id: run_id.clone(),
                                task_id: task.id.clone(),
                                step_key: task.step_key.clone(),
                                account_id: task.assigned_account_id.clone().unwrap_or_default(),
                                workspace_dir: workspace_dir.clone(),
                                since: SystemTime::now(),
                                named: prompt_names_file(&task.prompt_payload, &task.step_key),
                            },
                        );
                    }
                }
            }
            self.launch_run(app.clone(), run_id, false);
        }
    }

    /// Hoàn tất 1 bước Ngăn Web (tự động khi File Watcher bắt được file nhạc tải về, hoặc khi người dùng bấm Xác nhận trên Thanh Bàn Giao).
    pub fn complete_web_step_internal(
        &self,
        app: &AppHandle,
        run_id: &str,
        task_id: &str,
        notes_or_content: Option<String>,
        captured_rel_file: Option<String>,
        auto_hibernate: bool,
    ) -> Result<(), String> {
        let Some(run) = self.db.get_run(run_id)? else {
            return Err("Không tìm thấy phiên chạy".into());
        };
        let Some(mut task) = run.tasks.into_iter().find(|t| t.id == task_id) else {
            return Err("Không tìm thấy công việc".into());
        };
        if run.status != "running" || task.status != TaskStatus::WaitingWeb {
            return Err("Bước này không còn chờ kết quả".into());
        }
        let has_text = notes_or_content
            .as_deref()
            .is_some_and(|t| !t.trim().is_empty());
        if !task.expects_download && !has_text {
            return Err("Hãy dán kết quả từ Web vào ô trước khi hoàn tất bước này".into());
        }
        if let Ok(mut map) = self.active_web_watches.lock() {
            map.remove(task_id);
        }

        let ws_dir = PathBuf::from(&run.workspace_dir);
        let mut pkt = task.handoff.clone().unwrap_or_default();

        if let Some(text) = notes_or_content {
            if !text.trim().is_empty() {
                let (body, summary) = split_summary(text.trim());
                pkt.main_content = body.to_string();
                pkt.summary = if summary.is_empty() {
                    body.lines().next().unwrap_or_default().chars().take(110).collect()
                } else {
                    summary
                };
                if let Some(rel) = task.target_file.clone() {
                    let target = crate::sandbox::resolve_jailed_path(&ws_dir, &rel)?;
                    crate::sandbox::backup_if_exists(&target)?;
                    std::fs::write(&target, body.as_bytes())
                        .map_err(|e| format!("Không ghi được file kết quả: {e}"))?;
                    task.output_files.push(target.to_string_lossy().to_string());
                    pkt.artifacts.push(rel);
                }
            }
        }

        if !has_text {
            pkt.summary = match &captured_rel_file {
                Some(file) => format!("Đã tải về file {file}"),
                None if !task.output_files.is_empty() => format!(
                    "Đã gom {} file tải về: {}",
                    task.output_files.len(),
                    pkt.artifacts
                        .iter()
                        .filter(|a| a.starts_with("media/"))
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                None => "Người dùng xác nhận đã làm xong trên Web".into(),
            };
        }

        if let Some(rel_media) = captured_rel_file {
            pkt.artifacts.push(rel_media.clone());
            task.output_files
                .push(ws_dir.join(&rel_media).to_string_lossy().to_string());
        }

        // Ngủ đông sau vài giây, và chỉ khi không bước nào khác đang chờ trên cùng tài khoản:
        // bước kế tiếp (vd. ảnh 2 của Muse) thường mở lại đúng cửa sổ này ngay sau khi bước này xong,
        // đóng ngay lúc đó sẽ đóng nhầm cửa sổ của bước kế tiếp.
        if auto_hibernate {
            if let Some(acc_id) = task.assigned_account_id.clone() {
                let app2 = app.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(8)).await;
                    let engine = app2.state::<crate::AppState>().engine.clone();
                    if !engine.account_has_waiting_web_task(&acc_id) {
                        hibernate_account_webview(&app2, &acc_id);
                    }
                });
            }
        }

        task.handoff = Some(pkt);
        task.status = TaskStatus::Done;
        self.db.update_task(&task)?;

        self.scheduler_wakeup.notify_waiters();
        let _ = app.emit("hub-state-changed", run_id);
        Ok(())
    }

    /// Ngăn Web trả lời báo lỗi (vd Muse: CHROME CHUA KET NOI, THIEU ANH): đánh dấu bước lỗi để lượt chạy báo Lỗi.
    pub fn fail_web_step_internal(
        &self,
        app: &AppHandle,
        run_id: &str,
        task_id: &str,
        note: String,
    ) -> Result<(), String> {
        let Some(run) = self.db.get_run(run_id)? else {
            return Err("Không tìm thấy phiên chạy".into());
        };
        let Some(mut task) = run.tasks.into_iter().find(|t| t.id == task_id) else {
            return Err("Không tìm thấy công việc".into());
        };
        if run.status != "running" || task.status != TaskStatus::WaitingWeb {
            return Err("Bước này không còn chờ kết quả".into());
        }
        task.status = TaskStatus::Failed;
        task.error_note = Some(note);
        self.db.update_task(&task)?;
        self.scheduler_wakeup.notify_waiters();
        let _ = app.emit("hub-state-changed", run_id);
        Ok(())
    }

    /// Khi người dùng thấy tài khoản trên Ngăn Web báo "Hết lượt dùng", bấm 1 nút để ngủ đông nick cũ và tự chuyển sang nick dự phòng kế tiếp!
    pub fn report_web_account_exhausted_and_switch(
        self: &Arc<Self>,
        app: &AppHandle,
        run_id: &str,
        task_id: &str,
    ) -> Result<(), String> {
        if let Ok(mut map) = self.active_web_watches.lock() {
            map.remove(task_id);
        }

        let Some(run) = self.db.get_run(run_id)? else {
            return Err("Không tìm thấy phiên chạy".into());
        };
        let Some(mut task) = run.tasks.into_iter().find(|t| t.id == task_id) else {
            return Err("Không tìm thấy công việc".into());
        };

        let old_label = task
            .assigned_account_label
            .clone()
            .unwrap_or_else(|| "Tài khoản Web trước".into());

        if let Some(acc_id) = &task.assigned_account_id {
            hibernate_account_webview(app, acc_id);
            self.db.set_account_cooldown(
                acc_id,
                1800,
                "Người dùng báo hết lượt trên giao diện Web (Tạm nghỉ 30 phút)",
            )?;
        }

        // Chuyển task về Pending để bộ lập lịch DAG tự động chọn ngay tài khoản dự phòng kế tiếp!
        let accounts = self.db.list_accounts()?;
        let next_candidates = select_candidate_accounts(
            &task.preferred_platforms,
            &accounts,
            Utc::now().timestamp(),
            &HashSet::new(),
            task.expects_download || task.allow_commands,
        );

        if let Some(next_acc) = next_candidates.first() {
            let ev = self.db.record_failover(
                run_id,
                &task.title,
                &old_label,
                &next_acc.label,
                "Báo hết lượt trên Ngăn Web -> Tự động đánh thức tài khoản dự phòng",
            )?;
            let _ = app.emit("hub-failover", &ev);
        }

        task.status = TaskStatus::Pending;
        task.assigned_account_id = None;
        task.assigned_account_label = None;
        self.db.update_task(&task)?;

        // Đảm bảo vòng lặp DAG chạy tiếp tục
        self.launch_run(app.clone(), run_id.to_string(), false);
        let _ = app.emit("hub-state-changed", run_id);
        Ok(())
    }
}

/// Chữ thường, gạch dưới và khoảng trắng thành gạch nối: `anh_1` và `Anh-1` là một.
fn norm_name(s: &str) -> String {
    s.trim().to_lowercase().replace(['_', ' '], "-")
}

/// File tải về mang tên của bước: `anh-1`, `anh-1-2` (bản chép trùng tên), `anh-1 (1)`.
fn name_matches(stem: &str, step_key: &str) -> bool {
    let stem = norm_name(stem);
    stem.strip_prefix(&norm_name(step_key)).is_some_and(|rest| {
        rest.is_empty()
            || rest.strip_prefix('-').is_some_and(|n| {
                let n = n.trim_start_matches('(').trim_end_matches(')');
                !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())
            })
    })
}

/// Phần việc gốc của lời nhắc có dặn đặt tên file theo mã bước không (bỏ phần bàn giao phía sau).
fn prompt_names_file(prompt: &str, step_key: &str) -> bool {
    let own = prompt.split("--- DỮ LIỆU BÀN GIAO").next().unwrap_or_default();
    let name = norm_name(step_key);
    norm_name(own).contains(&format!("đặt-tên-{name}."))
}

/// Bước nhận file: trùng tên trước; không có thì bước chờ lâu nhất trong số bước không dặn tên.
fn pick_watch<'a>(
    watches: impl Iterator<Item = &'a PendingWebWatch>,
    stem: &str,
    created: Option<SystemTime>,
) -> Option<&'a PendingWebWatch> {
    watches
        .filter(|w| created.map_or(true, |c| c + Duration::from_secs(2) >= w.since))
        .map(|w| (!name_matches(stem, &w.step_key), w))
        .filter(|(other_name, w)| !(*other_name && w.named))
        .min_by_key(|(other_name, w)| (*other_name, w.since))
        .map(|(_, w)| w)
}

/// Tên phiên KHÁC đang chờ trên ngăn web của tài khoản này.
fn web_account_busy(db: &HubDb, run_id: &str, account_id: &str) -> Option<String> {
    let ids = db.running_run_ids().unwrap_or_default();
    ids.iter().filter(|id| *id != run_id).find_map(|id| {
        let run = db.get_run(id).ok().flatten()?;
        run.tasks
            .iter()
            .any(|t| {
                t.status == TaskStatus::WaitingWeb
                    && t.assigned_account_id.as_deref() == Some(account_id)
            })
            .then_some(run.preset_name)
    })
}

/// AI trả lời bằng mã dừng ở dòng đầu: bước tính là lỗi để cả phiên dừng, không chạy tiếp các bước sau.
fn stop_note(answer: &str, workspace_dir: &Path) -> Option<String> {
    let first = answer.trim().lines().next()?;
    match first.trim_matches(|c: char| !c.is_alphanumeric()) {
        "SAI THU MUC" => Some(format!(
            "SAI THU MUC: quy trình này không chạy được trong thư mục {}. Chọn đúng thư mục rồi giao việc lại.",
            workspace_dir.display()
        )),
        "HET_TU_KHOA" => Some("HET_TU_KHOA: danh sách từ khoá đã hết hàng trống, không có bài để viết.".into()),
        _ => None,
    }
}

fn build_compact_upstream_handoff(all_tasks: &[TaskNode], current: &TaskNode) -> HandoffPacket {
    if current.depends_on.is_empty() {
        return HandoffPacket::default();
    }

    let mut summaries = Vec::new();
    let mut contents = Vec::new();
    let mut artifacts = Vec::new();
    let mut latest_title = String::new();
    let mut latest_style = String::new();

    for dep_key in &current.depends_on {
        if let Some(dep_task) = all_tasks.iter().find(|t| &t.step_key == dep_key) {
            if let Some(h) = &dep_task.handoff {
                if !h.title_suggestion.is_empty() {
                    latest_title = h.title_suggestion.clone();
                }
                if !h.style_tags.is_empty() {
                    latest_style = h.style_tags.clone();
                }
                summaries.push(format!("[{}] {}", dep_task.title, h.summary));
                contents.push(h.main_content.clone());
                artifacts.extend(h.artifacts.clone());
            }
        }
    }

    HandoffPacket {
        summary: summaries.join(" | "),
        title_suggestion: latest_title,
        style_tags: latest_style,
        main_content: contents.join("\n\n---\n\n"),
        artifacts,
    }
}

/// Chép file tải về khi nó đã ghi xong: dung lượng đứng yên giữa hai lần đo và bản chép đủ dung lượng.
/// Thử vài lần (file vừa xuất hiện có thể còn bị trình duyệt / chương trình khác khoá).
fn copy_when_ready(src: &Path, dest: &Path) -> bool {
    for _ in 0..6 {
        let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        let before = size(src);
        std::thread::sleep(Duration::from_millis(400));
        if before == 0 || size(src) != before {
            continue;
        }
        if std::fs::copy(src, dest).map(|n| n == before).unwrap_or(false) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::WorkflowPreset;

    fn watch(run: &str, key: &str, age_secs: u64, named: bool) -> PendingWebWatch {
        PendingWebWatch {
            run_id: run.into(),
            task_id: format!("{run}-{key}"),
            step_key: key.into(),
            account_id: "muse".into(),
            workspace_dir: PathBuf::new(),
            since: SystemTime::now() - Duration::from_secs(age_secs),
            named,
        }
    }

    fn picked(ws: &[PendingWebWatch], stem: &str) -> Option<String> {
        pick_watch(ws.iter(), stem, Some(SystemTime::now())).map(|w| w.task_id.clone())
    }

    #[test]
    fn file_goes_to_the_step_it_is_named_after() {
        // Lỗi ngày 22/12/2026: phiên treo từ hôm trước ở anh_1 giành thumbnail của phiên mới
        let ws = [watch("cu", "anh_1", 86_400, true), watch("moi", "thumbnail", 40, true)];
        assert_eq!(picked(&ws, "thumbnail-2").as_deref(), Some("moi-thumbnail"));
        assert_eq!(picked(&ws, "anh-1 (1)").as_deref(), Some("cu-anh_1"));
        assert_eq!(picked(&ws, "anh-chup-rieng"), None);
        // Bước không dặn tên (nhạc Suno, ảnh Gemini) vẫn nhận file tên bất kỳ, lâu nhất trước
        let ws = [watch("a", "suno_audio", 90, false), watch("b", "ve_hinh", 30, false), watch("c", "anh_1", 99, true)];
        assert_eq!(picked(&ws, "bai hat").as_deref(), Some("a-suno_audio"));
        // File có từ trước khi bước bắt đầu chờ thì không nhận
        assert!(pick_watch(ws.iter(), "anh-1", Some(SystemTime::now() - Duration::from_secs(500))).is_none());
    }

    #[test]
    fn name_rules() {
        for ok in ["anh-1", "anh_1", "Anh-1-2", "anh-1 (3)"] {
            assert!(name_matches(ok, "anh_1"), "{ok}");
        }
        for bad in ["anh-10", "anh-2", "anh-1-crm", "anh", "x-anh-1"] {
            assert!(!name_matches(bad, "anh_1"), "{bad}");
        }
        assert!(prompt_names_file("tải lên Drive, đặt tên anh-1.png. Chỉ 1 file", "anh_1"));
        assert!(!prompt_names_file("Vẽ một ảnh vuông", "ve_hinh"));
        assert!(!prompt_names_file("Vẽ ảnh\n\n--- DỮ LIỆU BÀN GIAO\nđặt tên anh-1.png", "anh_1"));
    }

    #[test]
    fn stop_codes_fail_the_step() {
        let dir = Path::new("D:/x");
        assert!(stop_note("SAI THU MUC", dir).is_some_and(|n| n.contains("D:/x")));
        assert!(stop_note("**HET_TU_KHOA**\n", dir).is_some());
        assert!(stop_note("THU MUC: bai/a\nnếu hết thì HET_TU_KHOA", dir).is_none());
        assert!(stop_note("", dir).is_none());
    }

    #[test]
    fn only_one_run_waits_on_a_web_account() {
        let dir = std::env::temp_dir().join(format!("hub-busy-{}", uuid::Uuid::new_v4()));
        let db = HubDb::open(dir.clone()).unwrap();
        let preset: WorkflowPreset = db.list_presets().unwrap().remove(0);
        let new_run = |goal: &str| db.create_run(goal, Path::new("D:/x"), &preset, false).unwrap();
        let (a, b) = (new_run("a"), new_run("b"));
        assert!(web_account_busy(&db, &b.id, "muse").is_none());
        let mut t = a.tasks[0].clone();
        t.status = TaskStatus::WaitingWeb;
        t.assigned_account_id = Some("muse".into());
        db.update_task(&t).unwrap();
        db.update_run_status(&a.id, "running").unwrap();
        assert_eq!(web_account_busy(&db, &b.id, "muse"), Some(a.preset_name.clone()));
        assert!(web_account_busy(&db, &b.id, "gemini").is_none());
        assert!(web_account_busy(&db, &a.id, "muse").is_none());
        db.update_run_status(&a.id, "cancelled").unwrap();
        assert!(web_account_busy(&db, &b.id, "muse").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
